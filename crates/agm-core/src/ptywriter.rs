//! Cola de escritura hacia una PTY (story 91, FR-75 R3, S208): la UI nunca bloquea al escribir.
//!
//! Un hilo escritor por PTY hace el `write_all` (puede bloquearse si el hijo no drena la entrada); quien escribe solo encola:
//! - Teclado/respuestas del emulador ([`WriteQueue::push_key`]): como mucho `KEY_CAP` bytes en cola; si no caben se DESCARTAN y
//!   se anota una línea de log (ocurre solo ante una PTY que no drena). Nunca bloquea.
//! - Pegado ([`WriteQueue::try_push_paste`] y [`WriteQueue::push_paste`]): hasta `PASTE_CAP` bytes en cola. `try_` no bloquea
//!   (rechaza); `push_paste` bloquea al EMISOR del pegado (backpressure, hilo de fondo) hasta que haya hueco: no se pierde nada.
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Key,
    Paste,
}

#[derive(Default)]
struct State {
    q: VecDeque<(Kind, Vec<u8>)>,
    key_bytes: usize,
    paste_bytes: usize,
    closed: bool,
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
        if d.is_empty() {
            return true;
        }
        let mut s = self.st.lock_ok();
        if s.closed || s.paste_bytes + d.len() > PASTE_CAP {
            return false;
        }
        s.paste_bytes += d.len();
        s.q.push_back((Kind::Paste, d.to_vec()));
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
        s.q.clear();
        s.key_bytes = 0;
        s.paste_bytes = 0;
        drop(s);
        self.data.notify_all();
        self.space.notify_all();
    }

    pub fn is_closed(&self) -> bool {
        self.st.lock_ok().closed
    }

    /// Siguiente bloque (bloquea hasta que haya uno); `None` al cerrar.
    fn pop(&self) -> Option<Vec<u8>> {
        let mut s = self.st.lock_ok();
        loop {
            if s.closed {
                return None;
            }
            if let Some((k, b)) = s.q.pop_front() {
                // los bytes se descuentan AL SACAR de la cola, aunque el `write_all` posterior se bloquee
                match k {
                    Kind::Key => s.key_bytes -= b.len(),
                    Kind::Paste => s.paste_bytes -= b.len(),
                }
                drop(s);
                self.space.notify_all();
                return Some(b);
            }
            s = self.data.wait(s).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Lanza el hilo escritor: `write_all` de cada bloque en `w`; ante un error cierra la cola y termina.
    pub fn spawn_writer<W: Write + Send + 'static>(self: &Arc<Self>, mut w: W) {
        let q = self.clone();
        let _ = std::thread::Builder::new()
            .name("pty-writer".into())
            .spawn(move || {
                while let Some(b) = q.pop() {
                    if w.write_all(&b).is_err() {
                        break;
                    }
                }
                q.close();
            });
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
