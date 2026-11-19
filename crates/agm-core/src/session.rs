//! Sesión de terminal headless: PTY + emulador + hilo lector bajo lock + canal de eventos tipado.
//! Instrumentación NFR-2/3: reloj monotónico (en Windows `Instant` es QueryPerformanceCounter); se mide la latencia
//! "última escritura a la PTY → primer byte de salida" y se acumulan muestras.
use crate::pty::{Command, Event, OnData, OnExit, SharedPty};
use crate::term::{Listener, TermState};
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
    tx: Sender<Event>,
}

impl TermSession {
    pub fn open(cols: u16, rows: u16, opener: Box<Opener>) -> std::io::Result<Self> {
        let (tx, events) = channel();
        let shared = Arc::new(Shared {
            base: Instant::now(),
            pending_write: AtomicU64::new(0),
            samples: Mutex::new(Vec::new()),
            wake_pending: AtomicBool::new(false),
            tx,
        });
        let listener = Listener::default();
        let slot = listener.pty.clone();
        let term = Arc::new(Mutex::new(TermState::new(cols, rows, listener)));

        let (t2, s2) = (term.clone(), shared.clone());
        let on_data: OnData = Box::new(move |bytes| {
            let now = s2.base.elapsed().as_nanos() as u64 + 1;
            let w = s2.pending_write.swap(0, Ordering::AcqRel);
            if w != 0 {
                s2.samples.lock().unwrap().push(now.saturating_sub(w));
            }
            t2.lock().unwrap().advance(bytes);
            if !s2.wake_pending.swap(true, Ordering::AcqRel) {
                let _ = s2.tx.send(Event::Wakeup);
            }
        });
        let s3 = shared.clone();
        let on_exit: OnExit = Box::new(move |code| {
            let _ = s3.tx.send(Event::Exit(code));
        });
        let pty = opener(on_data, on_exit)?;
        let _ = slot.set(pty.clone());
        Ok(TermSession { pty, term, events, shared })
    }

    /// Aplica un `Command` de la UI.
    pub fn send(&self, c: Command) {
        match c {
            Command::Input(b) => self.write(&b),
            Command::Resize { cols, rows } => {
                self.term.lock().unwrap().resize(cols, rows);
                self.pty.resize(cols, rows);
            }
            Command::Close => self.pty.close(),
        }
    }

    pub fn write(&self, data: &[u8]) {
        let now = self.shared.base.elapsed().as_nanos() as u64 + 1;
        let _ = self.shared.pending_write.compare_exchange(0, now, Ordering::AcqRel, Ordering::Acquire);
        self.pty.write(data);
    }

    /// La UI llama a esto al procesar un `Wakeup`, para que lleguen nuevos.
    pub fn ack_wakeup(&self) {
        self.shared.wake_pending.store(false, Ordering::Release);
    }

    /// Latencias (ns) escritura→eco acumuladas desde la última llamada.
    pub fn take_latency_samples(&self) -> Vec<u64> {
        std::mem::take(&mut *self.shared.samples.lock().unwrap())
    }

    pub fn screen_text(&self) -> String {
        self.term.lock().unwrap().screen_text()
    }
    pub fn is_alt_screen(&self) -> bool {
        self.term.lock().unwrap().is_alt_screen()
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
