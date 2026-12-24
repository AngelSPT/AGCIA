//! Cola de escritura hacia una PTY (story 91, FR-75 R3, S208): la UI nunca bloquea al escribir.
//!
//! Un hilo escritor por PTY hace el `write_all` (puede bloquearse si el hijo no drena la entrada); quien escribe solo encola:
//! - Teclado/respuestas del emulador ([`WriteQueue::push_key`]): como mucho `KEY_CAP` bytes en cola; si no caben se DESCARTAN y
//!   se anota una línea de log (ocurre solo ante una PTY que no drena). Nunca bloquea.
//! - Pegado ([`WriteQueue::try_push_paste`] y [`WriteQueue::push_paste`]): hasta `PASTE_CAP` bytes en cola. `try_` no bloquea
//!   (rechaza); `push_paste` bloquea al EMISOR del pegado (backpressure, hilo de fondo) hasta que haya hueco: no se pierde nada.
//! - Los prompts comparten el límite de pegado y reciben confirmación al terminar la escritura (story 174).
//! - [`WriteQueue::close`] vacía la cola y despierta a todos; el hilo escritor termina.
use std::collections::VecDeque;
use std::io::Write;
use std::sync::{Arc, Condvar, Mutex};

use crate::diag::LockOk;

/// Tope de bytes de teclado en cola.
pub const KEY_CAP: usize = 64 * 1024;
/// Tope de bytes de pegado en cola.
pub const PASTE_CAP: usize = 1024 * 1024;
/// Trozo con el que un pegado grande se entrega con backpressure.
pub const PASTE_CHUNK: usize = 64 * 1024;

static GLOBAL_LOG: std::sync::OnceLock<Box<dyn Fn(String) + Send + Sync>> =
    std::sync::OnceLock::new();
/// Registra el destino de las líneas de log de las colas de producción (la app lo apunta a `agm.log`).
pub fn set_log(f: impl Fn(String) + Send + Sync + 'static) {
    let _ = GLOBAL_LOG.set(Box::new(f));
}
/// Cola con el log global (`set_log`; sin él, stderr).
pub fn global_queue() -> Arc<WriteQueue> {
    WriteQueue::new(|m| match GLOBAL_LOG.get() {
        Some(f) => f(m),
        None => eprintln!("agm: {m}"),
    })
}

enum Kind {
    Key,
    Paste,
    Prompt(Box<dyn FnOnce(bool) + Send>),
    Remote(crate::pty::InputLease, Box<dyn FnOnce(bool) + Send>),
}

#[derive(Default)]
struct State {
    q: VecDeque<(Kind, Vec<u8>)>,
    key_bytes: usize,
    paste_bytes: usize,
    closed: bool,
    writing: bool,
    dropped: u64,
}

pub struct WriteQueue {
    st: Mutex<State>,
    data: Condvar,
    space: Condvar,
    log: Box<dyn Fn(String) + Send + Sync>,
}

impl WriteQueue {
    pub fn new(log: impl Fn(String) + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(WriteQueue {
            st: Mutex::new(State::default()),
            data: Condvar::new(),
            space: Condvar::new(),
            log: Box::new(log),
        })
    }

    /// Encola teclado. `false` = descartado (cola llena o cerrada). Nunca bloquea.
    pub fn push_key(&self, d: &[u8]) -> bool {
        if d.is_empty() {
            return true;
        }
        let mut s = self.st.lock_ok();
        if s.closed {
            return false;
        }
        if s.key_bytes + d.len() > KEY_CAP {
            s.dropped += 1;
            let n = s.dropped;
            drop(s);
            // una línea por descarte «redondo» para no inundar el log ante un hijo que no drena
            if n.is_power_of_two() {
                (self.log)(format!(
                    "pty: cola de entrada llena ({KEY_CAP} B): se descartan {} B (descartes: {n}); el hijo no drena",
                    d.len()
                ));
            }
            return false;
        }
        s.key_bytes += d.len();
        s.q.push_back((Kind::Key, d.to_vec()));
        drop(s);
        self.data.notify_one();
        true
    }

    /// Encola un pegado ENTERO sin bloquear. `false` = no cabe ahora (o la cola está cerrada): nada se encola.
    pub fn try_push_paste(&self, d: &[u8]) -> bool {
        d.is_empty() || self.try_push_block(Kind::Paste, d)
    }

    /// Todo el prompt en un único bloque. Al rechazarlo no se invoca el callback.
    pub fn try_push_prompt(&self, d: &[u8], ack: Box<dyn FnOnce(bool) + Send>) -> bool {
        !d.is_empty() && self.try_push_block(Kind::Prompt(ack), d)
    }

    /// Remote input never waits behind another block or an active OS write.
    pub fn try_push_remote(
        &self,
        d: &[u8],
        lease: crate::pty::InputLease,
        ack: Box<dyn FnOnce(bool) + Send>,
    ) -> bool {
        let mut state = self.st.lock_ok();
        if state.closed
            || state.writing
            || !state.q.is_empty()
            || d.is_empty()
            || d.len() > 4096
            || !lease.valid()
        {
            return false;
        }
        state.paste_bytes += d.len();
        state.q.push_back((Kind::Remote(lease, ack), d.to_vec()));
        drop(state);
        self.data.notify_one();
        true
    }

    fn try_push_block(&self, kind: Kind, d: &[u8]) -> bool {
        let mut s = self.st.lock_ok();
        if s.closed || s.paste_bytes + d.len() > PASTE_CAP {
            return false;
        }
        s.paste_bytes += d.len();
        s.q.push_back((kind, d.to_vec()));
        drop(s);
        self.data.notify_one();
        true
    }

    /// Encola un pegado con backpressure: BLOQUEA al llamador hasta que cada trozo (≤ `PASTE_CHUNK`) quepa. No llamar desde la
    /// UI. `false` si la cola se cerró a medias.
    pub fn push_paste(&self, d: &[u8]) -> bool {
        for chunk in d.chunks(PASTE_CHUNK) {
            let mut s = self.st.lock_ok();
            while !s.closed && s.paste_bytes + chunk.len() > PASTE_CAP {
                s = self.space.wait(s).unwrap_or_else(|e| e.into_inner());
            }
            if s.closed {
                return false;
            }
            s.paste_bytes += chunk.len();
            s.q.push_back((Kind::Paste, chunk.to_vec()));
            drop(s);
            self.data.notify_one();
        }
        true
    }

    /// Cierra: vacía lo pendiente y despierta a escritor y emisores de pegado.
    pub fn close(&self) {
        let mut s = self.st.lock_ok();
        s.closed = true;
        let pending = std::mem::take(&mut s.q);
        s.key_bytes = 0;
        s.paste_bytes = 0;
        drop(s);
        self.data.notify_all();
        self.space.notify_all();
        // Un callback puede consultar esta misma cola. Nunca se invoca bajo el mutex.
        for (kind, _) in pending {
            if let Kind::Prompt(ack) | Kind::Remote(_, ack) = kind {
                ack(false);
            }
        }
    }

    pub fn is_closed(&self) -> bool {
        self.st.lock_ok().closed
    }

    /// Siguiente bloque (bloquea hasta que haya uno); `None` al cerrar.
    fn pop(&self) -> Option<(Kind, Vec<u8>)> {
        let mut s = self.st.lock_ok();
        loop {
            if s.closed {
                return None;
            }
            if let Some((k, b)) = s.q.pop_front() {
                // los bytes se descuentan AL SACAR de la cola, aunque el `write_all` posterior se bloquee
                match k {
                    Kind::Key => s.key_bytes -= b.len(),
                    Kind::Paste | Kind::Prompt(_) | Kind::Remote(_, _) => s.paste_bytes -= b.len(),
                }
                s.writing = true;
                drop(s);
                self.space.notify_all();
                return Some((k, b));
            }
            s = self.data.wait(s).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Lanza el hilo escritor: `write_all` de cada bloque en `w`; ante un error cierra la cola y termina.
    pub fn spawn_writer<W: Write + Send + 'static>(self: &Arc<Self>, mut w: W) {
        let q = self.clone();
        let writer = std::thread::Builder::new()
            .name("pty-writer".into())
            .spawn(move || {
                while let Some((kind, b)) = q.pop() {
                    let mut io_failed = false;
                    let written = if let Kind::Remote(lease, _) = &kind {
                        let mut remaining = b.as_slice();
                        while !remaining.is_empty() && lease.valid() && !q.is_closed() {
                            match w.write(remaining) {
                                Ok(0) => {
                                    io_failed = true;
                                    break;
                                }
                                Ok(n) => remaining = &remaining[n..],
                                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {
                                    continue
                                }
                                Err(_) => {
                                    io_failed = true;
                                    break;
                                }
                            }
                        }
                        remaining.is_empty() && lease.valid() && !q.is_closed()
                    } else {
                        let written = w.write_all(&b).is_ok();
                        io_failed = !written;
                        written
                    };
                    q.st.lock_ok().writing = false;
                    // Cancellation of remote input does not close a healthy local terminal.
                    if io_failed {
                        q.close();
                    }
                    if let Kind::Prompt(ack) | Kind::Remote(_, ack) = kind {
                        ack(written && !q.is_closed());
                    }
                    if io_failed {
                        break;
                    }
                }
            });
        if writer.is_err() {
            self.close();
        }
    }

    #[cfg(test)]
    fn queued(&self) -> (usize, usize) {
        let s = self.st.lock_ok();
        (s.key_bytes, s.paste_bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    /// Sumidero que no drena hasta que se abre la compuerta.
    struct Gate {
        open: Arc<AtomicBool>,
        got: Arc<Mutex<Vec<u8>>>,
    }
    impl Write for Gate {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            while !self.open.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(1));
            }
            self.got.lock_ok().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    type Gated = (Gate, Arc<AtomicBool>, Arc<Mutex<Vec<u8>>>);
    fn gate() -> Gated {
        let (open, got) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(Vec::new())),
        );
        (
            Gate {
                open: open.clone(),
                got: got.clone(),
            },
            open,
            got,
        )
    }

    struct Recording(Arc<Mutex<Vec<u8>>>);
    impl Write for Recording {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.0.lock_ok().extend_from_slice(data);
            Ok(data.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    fn lease(connection: &Arc<()>) -> crate::pty::InputLease {
        crate::pty::InputLease::new(
            Arc::downgrade(connection),
            Instant::now() + Duration::from_millis(500),
        )
    }
    #[test]
    fn remote_ack_requires_actual_write_and_disconnected_pending_input_is_discarded() {
        for disconnect in [false, true] {
            let queue = WriteQueue::new(|_| {});
            let connection = Arc::new(());
            let got = Arc::new(Mutex::new(Vec::new()));
            let (tx, rx) = std::sync::mpsc::channel();
            assert!(queue.try_push_remote(
                b"hello\r",
                lease(&connection),
                Box::new(move |ok| tx.send(ok).unwrap())
            ));
            assert!(rx.try_recv().is_err());
            if disconnect {
                drop(connection);
            }
            queue.spawn_writer(Recording(got.clone()));
            assert_eq!(
                rx.recv_timeout(Duration::from_secs(2)).unwrap(),
                !disconnect
            );
            assert_eq!(
                &*got.lock_ok(),
                if disconnect {
                    b"".as_slice()
                } else {
                    b"hello\r".as_slice()
                }
            );
            assert!(!queue.is_closed());
            queue.close();
        }
    }
    #[test]
    fn remote_rejects_queued_and_inflight_blocks_without_ack() {
        let queue = WriteQueue::new(|_| {});
        let connection = Arc::new(());
        assert!(queue.push_key(b"local"));
        assert!(!queue.try_push_remote(
            b"remote",
            lease(&connection),
            Box::new(|_| panic!("queued"))
        ));
        let (writer, open, got) = gate();
        queue.spawn_writer(writer);
        let end = Instant::now() + Duration::from_secs(2);
        while !queue.st.lock_ok().writing && Instant::now() < end {
            std::thread::yield_now();
        }
        assert!(queue.st.lock_ok().writing);
        assert!(!queue.try_push_remote(
            b"remote",
            lease(&connection),
            Box::new(|_| panic!("inflight"))
        ));
        open.store(true, Ordering::Release);
        while got.lock_ok().len() < 5 && Instant::now() < end {
            std::thread::yield_now();
        }
        assert_eq!(&*got.lock_ok(), b"local");
        queue.close();
    }
    #[test]
    fn remote_expiry_is_checked_at_admission_and_immediately_before_write() {
        let queue = WriteQueue::new(|_| {});
        let connection = Arc::new(());
        let expired = crate::pty::InputLease::new(
            Arc::downgrade(&connection),
            Instant::now() - Duration::from_millis(1),
        );
        assert!(!queue.try_push_remote(b"old", expired, Box::new(|_| panic!("expired"))));
        let deadline = Instant::now() + Duration::from_millis(100);
        let guard = crate::pty::InputLease::new(Arc::downgrade(&connection), deadline);
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(queue.try_push_remote(b"old", guard, Box::new(move |ok| tx.send(ok).unwrap())));
        std::thread::sleep(Duration::from_millis(120));
        let got = Arc::new(Mutex::new(Vec::new()));
        queue.spawn_writer(Recording(got.clone()));
        assert!(!rx.recv_timeout(Duration::from_secs(2)).unwrap());
        assert!(got.lock_ok().is_empty());
        queue.close();
    }
    #[test]
    fn remote_partial_write_rechecks_connection_before_remaining_bytes() {
        struct Disconnect {
            connection: Option<Arc<()>>,
            got: Arc<Mutex<Vec<u8>>>,
        }
        impl Write for Disconnect {
            fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
                self.got.lock_ok().push(data[0]);
                self.connection.take();
                Ok(1)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let queue = WriteQueue::new(|_| {});
        let connection = Arc::new(());
        let guard = lease(&connection);
        let got = Arc::new(Mutex::new(Vec::new()));
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(queue.try_push_remote(b"abc", guard, Box::new(move |ok| tx.send(ok).unwrap())));
        queue.spawn_writer(Disconnect {
            connection: Some(connection),
            got: got.clone(),
        });
        assert!(!rx.recv_timeout(Duration::from_secs(2)).unwrap());
        assert_eq!(&*got.lock_ok(), b"a");
        queue.close();
    }

    #[test]
    fn prompt_rechazado_no_encola_ni_confirma() {
        let q = WriteQueue::new(|_| {});
        assert!(!q.try_push_prompt(b"", Box::new(|_| panic!("vacío"))));
        assert!(q.try_push_paste(&vec![0; PASTE_CAP]));
        assert!(!q.try_push_prompt(b"uno\r", Box::new(|_| panic!("llena"))));
        assert_eq!(q.queued(), (0, PASTE_CAP));
        q.close();
        assert!(!q.try_push_prompt(b"dos\r", Box::new(|_| panic!("cerrada"))));
        assert_eq!(q.queued(), (0, 0));
    }

    #[test]
    fn cierre_informa_una_vez_por_prompt_descartado_fuera_del_cerrojo() {
        let q = WriteQueue::new(|_| {});
        let (tx, rx) = std::sync::mpsc::channel();
        for _ in 0..2 {
            let (tx, queue) = (tx.clone(), q.clone());
            assert!(q.try_push_prompt(
                b"uno\r",
                Box::new(move |ok| {
                    assert!(queue.is_closed());
                    tx.send(ok).unwrap();
                })
            ));
        }
        drop(tx);
        assert_eq!(q.queued(), (0, 8));
        q.close();
        q.close();
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [false, false]);
        assert_eq!(q.queued(), (0, 0));
    }

    #[test]
    fn prompt_solo_se_confirma_tras_escribir_todo_incluido_intro() {
        let q = WriteQueue::new(|_| {});
        let (g, open, got) = gate();
        let (tx, rx) = std::sync::mpsc::channel();
        let queue = q.clone();
        q.spawn_writer(g);
        assert!(q.try_push_prompt(
            b"uno\r",
            Box::new(move |ok| {
                assert!(!queue.is_closed());
                tx.send(ok).unwrap();
            })
        ));
        assert!(rx.try_recv().is_err());
        open.store(true, Ordering::Release);
        assert!(rx.recv_timeout(Duration::from_secs(2)).unwrap());
        assert_eq!(&*got.lock_ok(), b"uno\r");
        q.close();
    }

    #[test]
    fn escritura_parcial_no_confirma_ni_el_prompt_ni_los_pendientes() {
        struct Parcial(bool);
        impl Write for Parcial {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                if self.0 {
                    assert_eq!(b, b"\r");
                    Err(std::io::ErrorKind::BrokenPipe.into())
                } else {
                    self.0 = true;
                    Ok(b.len() - 1)
                }
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let q = WriteQueue::new(|_| {});
        let (tx, rx) = std::sync::mpsc::channel();
        for data in [b"uno\r", b"dos\r"] {
            let tx = tx.clone();
            assert!(q.try_push_prompt(data, Box::new(move |ok| tx.send(ok).unwrap())));
        }
        q.spawn_writer(Parcial(false));
        for _ in 0..2 {
            assert!(!rx.recv_timeout(Duration::from_secs(2)).unwrap());
        }
        assert!(q.is_closed());
        assert_eq!(q.queued(), (0, 0));
    }

    #[test]
    fn pty_que_no_drena_nunca_bloquea_y_descarta_con_log() {
        let logs = Arc::new(AtomicUsize::new(0));
        let l2 = logs.clone();
        let q = WriteQueue::new(move |_| {
            l2.fetch_add(1, Ordering::Relaxed);
        });
        let (g, _open, _got) = gate();
        q.spawn_writer(g);
        let mut max = Duration::ZERO;
        let mut dropped = 0;
        // 4 MiB de teclado contra un PTY parado: ninguna llamada espera
        for _ in 0..4096 {
            let t = Instant::now();
            if !q.push_key(&[b'x'; 1024]) {
                dropped += 1;
            }
            max = max.max(t.elapsed());
        }
        assert!(max < Duration::from_millis(16), "push_key bloqueó {max:?}");
        assert!(dropped > 3900, "debía descartar casi todo: {dropped}");
        assert!(logs.load(Ordering::Relaxed) >= 1, "sin línea de log");
        assert!(q.queued().0 <= KEY_CAP);
        q.close();
    }

    #[test]
    fn el_orden_se_conserva_y_todo_llega_al_drenar() {
        let q = WriteQueue::new(|_| {});
        let (g, open, got) = gate();
        q.spawn_writer(g);
        assert!(q.push_key(b"ab"));
        assert!(q.try_push_paste(b"CD"));
        assert!(q.push_key(b"ef"));
        open.store(true, Ordering::Release);
        let t = Instant::now();
        while got.lock_ok().len() < 6 && t.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(&*got.lock_ok(), b"abCDef");
        q.close();
    }

    #[test]
    fn pegado_grande_hace_backpressure_al_emisor_y_no_pierde_bytes() {
        let q = WriteQueue::new(|_| {});
        let (g, open, got) = gate();
        q.spawn_writer(g);
        let data: Vec<u8> = (0..3 * 1024 * 1024).map(|i| (i % 251) as u8).collect();
        // no cabe entero: la variante no bloqueante lo rechaza sin encolar nada
        assert!(!q.try_push_paste(&data));
        assert_eq!(q.queued(), (0, 0));
        let (q2, d2) = (q.clone(), data.clone());
        let h = std::thread::spawn(move || q2.push_paste(&d2));
        std::thread::sleep(Duration::from_millis(100));
        assert!(!h.is_finished(), "el emisor debía quedar esperando");
        // el teclado sigue sin esperar mientras el pegado ocupa la cola de pegado
        let t = Instant::now();
        assert!(q.push_key(b"\xff"));
        assert!(t.elapsed() < Duration::from_millis(16));
        open.store(true, Ordering::Release);
        assert!(h.join().unwrap());
        let t = Instant::now();
        while got.lock_ok().len() < data.len() + 1 && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(2));
        }
        let g = got.lock_ok();
        assert_eq!(g.len(), data.len() + 1);
        // quitada la «k» intercalada, el pegado llega íntegro y en orden
        // 0xFF no aparece en el patrón (valores < 251): quitado ese byte, el pegado llega íntegro y en orden
        let sin_k: Vec<u8> = g.iter().copied().filter(|&b| b != 0xFF).collect();
        assert_eq!(g.iter().filter(|&&b| b == 0xFF).count(), 1);
        assert!(sin_k == data, "el pegado se alteró");
        q.close();
    }

    #[test]
    fn cerrar_despierta_al_emisor_bloqueado_y_termina_el_hilo() {
        let q = WriteQueue::new(|_| {});
        let (g, _open, _got) = gate();
        q.spawn_writer(g);
        let (q2, d) = (q.clone(), vec![0u8; 3 * 1024 * 1024]);
        let h = std::thread::spawn(move || q2.push_paste(&d));
        std::thread::sleep(Duration::from_millis(50));
        q.close();
        assert!(!h.join().unwrap(), "debe volver false al cerrar");
        assert!(!q.push_key(b"x"), "cerrada: descarta");
        assert!(q.is_closed());
    }

    #[test]
    fn un_error_de_escritura_cierra_la_cola() {
        struct Rota;
        impl Write for Rota {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let q = WriteQueue::new(|_| {});
        q.spawn_writer(Rota);
        q.push_key(b"x");
        let t = Instant::now();
        while !q.is_closed() && t.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(q.is_closed());
    }
}
