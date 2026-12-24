//! Sesión de terminal headless: PTY + emulador + hilo lector bajo lock + canal de eventos tipado.
//! Instrumentación NFR-2/3: reloj monotónico (en Windows `Instant` es QueryPerformanceCounter); se mide la latencia
//! "última escritura a la PTY → primer byte de salida" y se acumulan muestras.
use crate::diag::LockOk;
use crate::pty::{Command, Event, OnData, OnExit, SharedPty};
use crate::term::{Listener, TermState, ADVANCE_CHUNK};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Función que abre la PTY concreta (p. ej. `ConPty::open`) con los callbacks dados.
pub type Opener = dyn FnOnce(OnData, OnExit) -> std::io::Result<SharedPty>;

pub struct TermSession {
    pub pty: SharedPty,
    pub term: Arc<Mutex<TermState>>,
    pub events: Receiver<Event>,
    shared: Arc<Shared>,
}

struct Shared {
    base: Instant,
    /// ns desde `base` de la última escritura aún sin eco medido (0 = ninguna).
    pending_write: AtomicU64,
    samples: Mutex<Vec<u64>>,
    wake_pending: AtomicBool,
    /// ns desde `base` del último trozo de salida ya parseado en la rejilla (0 = ninguno).
    last_data: AtomicU64,
    /// bytes leídos de la PTY en total (benchmark de throughput)
    bytes_total: AtomicU64,
    /// Mayor tiempo (ns) que el lector retuvo el lock del terminal en un trozo (cota de la espera de `paint`; solo test-hooks).
    #[cfg(feature = "test-hooks")]
    max_hold_ns: AtomicU64,
    tx: Sender<Event>,
    /// Aviso a la UI (se llama desde el hilo lector al encolar un evento; debe ser barato y no bloquear).
    notify: Arc<dyn Fn() + Send + Sync>,
}

/// Límites de una PTY (el cast a `i16` de ConPTY no admite más de 32767).
pub const MAX_DIM: u16 = 32767;
pub fn clamp_dim(v: u16) -> u16 {
    v.clamp(1, MAX_DIM)
}

impl TermSession {
    pub fn open(cols: u16, rows: u16, opener: Box<Opener>) -> std::io::Result<Self> {
        Self::open_notify(cols, rows, Arc::new(|| {}), opener)
    }

    /// Como `open`, con un aviso que se invoca (desde el hilo lector) cada vez que se encola un `Wakeup` o un `Exit`.
    pub fn open_notify(
        cols: u16,
        rows: u16,
        notify: Arc<dyn Fn() + Send + Sync>,
        opener: Box<Opener>,
    ) -> std::io::Result<Self> {
        Self::open_with(cols, rows, None, notify, opener)
    }

    /// Como `open_notify`, con el historial de alacritty (`Some(0)` bajo tmux, story 91 P8; `None` = por defecto).
    pub fn open_with(
        cols: u16,
        rows: u16,
        history: Option<usize>,
        notify: Arc<dyn Fn() + Send + Sync>,
        opener: Box<Opener>,
    ) -> std::io::Result<Self> {
        let (cols, rows) = (clamp_dim(cols), clamp_dim(rows));
        let (tx, events) = channel();
        let shared = Arc::new(Shared {
            base: Instant::now(),
            pending_write: AtomicU64::new(0),
            samples: Mutex::new(Vec::new()),
            wake_pending: AtomicBool::new(false),
            last_data: AtomicU64::new(0),
            bytes_total: AtomicU64::new(0),
            #[cfg(feature = "test-hooks")]
            max_hold_ns: AtomicU64::new(0),
            tx,
            notify,
        });
        let listener = Listener::default();
        let slot = listener.pty.clone();
        let term = Arc::new(Mutex::new(TermState::with_history(
            cols, rows, listener, history,
        )));

        let (t2, s2) = (term.clone(), shared.clone());
        let on_data: OnData = Box::new(move |bytes| {
            let now = s2.base.elapsed().as_nanos() as u64 + 1;
            let w = s2.pending_write.swap(0, Ordering::AcqRel);
            if w != 0 {
                s2.samples.lock_ok().push(now.saturating_sub(w));
            }
            s2.bytes_total
                .fetch_add(bytes.len() as u64, Ordering::Relaxed);
            // P9: trozos ≤ ADVANCE_CHUNK soltando el lock entre ellos (la UI no espera a una ráfaga entera). El estado del
            // parser (vte) persiste entre llamadas: los cortes no parten secuencias.
            for chunk in bytes.chunks(ADVANCE_CHUNK) {
                #[cfg(feature = "test-hooks")]
                {
                    let mut g = t2.lock_ok();
                    let t = Instant::now();
                    g.advance(chunk);
                    s2.max_hold_ns
                        .fetch_max(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
                }
                #[cfg(not(feature = "test-hooks"))]
                t2.lock_ok().advance(chunk);
            }
            s2.last_data
                .store(s2.base.elapsed().as_nanos() as u64 + 1, Ordering::Release);
            if !s2.wake_pending.swap(true, Ordering::AcqRel) {
                let _ = s2.tx.send(Event::Wakeup);
                (s2.notify)();
            }
        });
        let s3 = shared.clone();
        let on_exit: OnExit = Box::new(move |code| {
            let _ = s3.tx.send(Event::Exit(code));
            (s3.notify)();
        });
        let pty = opener(on_data, on_exit)?;
        let _ = slot.set(pty.clone());
        Ok(TermSession {
            pty,
            term,
            events,
            shared,
        })
    }

    /// Aplica un `Command` de la UI.
    pub fn send(&self, c: Command) {
        match c {
            Command::Input(b) => self.write(&b),
            Command::Resize { cols, rows } => {
                let (cols, rows) = (clamp_dim(cols), clamp_dim(rows));
                self.term.lock_ok().resize(cols, rows);
                self.pty.resize(cols, rows);
            }
            Command::Close => self.pty.close(),
        }
    }

    fn mark_write(&self) {
        let now = self.shared.base.elapsed().as_nanos() as u64 + 1;
        let _ =
            self.shared
                .pending_write
                .compare_exchange(0, now, Ordering::AcqRel, Ordering::Acquire);
    }

    /// Entrada de teclado: encola y vuelve (nunca bloquea; ver `PtyIo::write`).
    pub fn write(&self, data: &[u8]) {
        self.mark_write();
        self.pty.write(data);
    }

    /// Pegado sin bloquear: `false` = no cabe en la cola ahora (usar `pty.write_paste` desde un hilo de fondo).
    pub fn try_write_paste(&self, data: &[u8]) -> bool {
        self.mark_write();
        self.pty.try_write_paste(data)
    }

    /// Encola sin bloquear. La confirmación de escritura llega por separado (ver `PtyIo::try_write_prompt`).
    pub fn try_write_prompt(&self, data: &[u8], ack: Box<dyn FnOnce(bool) + Send>) -> bool {
        self.mark_write();
        self.pty.try_write_prompt(data, ack)
    }

    pub fn try_write_remote(
        &self,
        data: &[u8],
        lease: crate::pty::InputLease,
        ack: Box<dyn FnOnce(bool) + Send>,
    ) -> bool {
        self.mark_write();
        self.pty.try_write_remote(data, lease, ack)
    }

    /// Instante del último trozo de salida ya parseado (para medir latencia eco -> pantalla).
    pub fn last_output_at(&self) -> Option<Instant> {
        match self.shared.last_data.load(Ordering::Acquire) {
            0 => None,
            ns => Some(self.shared.base + std::time::Duration::from_nanos(ns - 1)),
        }
    }

    /// Mayor retención (ns) del lock del terminal por el lector en un trozo de `advance`, y la pone a cero (test-hooks, story 91).
    #[cfg(feature = "test-hooks")]
    pub fn take_max_lock_hold_ns(&self) -> u64 {
        self.shared.max_hold_ns.swap(0, Ordering::Relaxed)
    }

    /// Bytes leídos de la PTY desde que se abrió la sesión.
    pub fn bytes_total(&self) -> u64 {
        self.shared.bytes_total.load(Ordering::Relaxed)
    }

    /// La UI debe llamar a esto ANTES de leer la rejilla al procesar un `Wakeup`: así, la salida que llegue
    /// mientras lee genera otro `Wakeup` y no se pierde ningún repintado (QA 04, obs. 2).
    pub fn ack_wakeup(&self) {
        self.shared.wake_pending.store(false, Ordering::Release);
    }

    /// Latencias (ns) escritura→eco acumuladas desde la última llamada.
    pub fn take_latency_samples(&self) -> Vec<u64> {
        std::mem::take(&mut *self.shared.samples.lock_ok())
    }

    pub fn screen_text(&self) -> String {
        self.term.lock_ok().screen_text()
    }
    pub fn is_alt_screen(&self) -> bool {
        self.term.lock_ok().is_alt_screen()
    }
    pub fn close(&self) {
        self.pty.close();
    }
}

impl Drop for TermSession {
    fn drop(&mut self) {
        self.pty.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Nop;
    impl crate::pty::PtyIo for Nop {
        fn write(&self, _: &[u8]) {}
        fn resize(&self, _: u16, _: u16) {}
        fn close(&self) {}
        fn exit_code(&self) -> Option<i64> {
            None
        }
    }

    #[test]
    fn pty_sin_recibo_no_acepta_prompts() {
        let s = TermSession::open_with(
            40,
            5,
            Some(0),
            Arc::new(|| {}),
            Box::new(|_, _| Ok(Arc::new(Nop) as SharedPty)),
        )
        .unwrap();
        assert!(!s.try_write_prompt(b"uno\r", Box::new(|_| panic!("rechazado"))));
    }

    /// Story 91 (P9): una ráfaga de 600 KiB entra por el lector en trozos y deja la rejilla como un `advance` único.
    #[test]
    fn rafaga_grande_se_trocea_sin_alterar_la_rejilla() {
        let slot: Arc<Mutex<Option<OnData>>> = Arc::new(Mutex::new(None));
        let s2 = slot.clone();
        let s = TermSession::open_with(
            40,
            5,
            Some(0),
            Arc::new(|| {}),
            Box::new(move |d, _e| {
                *s2.lock().unwrap() = Some(d);
                Ok(Arc::new(Nop) as SharedPty)
            }),
        )
        .unwrap();
        let mut blob = Vec::new();
        let mut i = 0;
        while blob.len() < 600 * 1024 {
            blob.extend_from_slice(format!("\x1b[3{}mñ {i}\x1b[0m\r\n", i % 8).as_bytes());
            i += 1;
        }
        blob.extend_from_slice(b"FIN");
        let mut whole = TermState::with_history(40, 5, Listener::default(), Some(0));
        whole.advance(&blob);
        let mut g = slot.lock().unwrap();
        (g.as_mut().unwrap())(&blob);
        assert_eq!(s.screen_text(), whole.screen_text());
        assert_eq!(s.bytes_total(), blob.len() as u64);
    }

    #[test]
    fn dimensiones_acotadas() {
        assert_eq!(clamp_dim(0), 1);
        assert_eq!(clamp_dim(40), 40);
        assert_eq!(clamp_dim(u16::MAX), MAX_DIM);
    }
}
