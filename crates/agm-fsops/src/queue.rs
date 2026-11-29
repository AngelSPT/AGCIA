//! Cola FIFO de operaciones (story 46): un único hilo trabajador ejecuta las peticiones una a una, en orden de llegada,
//! fuera del hilo que las encola (UI o lector del helper). Cancelable (en cola o en curso) y sin coste en reposo
//! (el hilo duerme en `recv`; termina al soltar la cola).
use crate::{run, Opts};
use agm_proto::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};

/// Receptor de eventos: `(id de petición, FsResult)`; los de progreso llevan `done = false`, y el último `done = true`.
pub type Sink = Arc<dyn Fn(u32, FsResult) + Send + Sync>;

struct Job {
    id: u32,
    req: FsOpReq,
    cancel: Arc<AtomicBool>,
}

pub struct Queue {
    tx: Sender<Job>,
    cancels: Arc<Mutex<HashMap<u32, Arc<AtomicBool>>>>,
}

impl Queue {
    pub fn new(opts: Opts, sink: Sink) -> Queue {
        let (tx, rx) = channel::<Job>();
        let cancels: Arc<Mutex<HashMap<u32, Arc<AtomicBool>>>> = Arc::default();
        let map = cancels.clone();
        std::thread::Builder::new()
            .name("agm-fsops".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    let fin = if job.cancel.load(Ordering::Relaxed) {
                        FsResult {
                            done: true,
                            error: Some(FsError {
                                code: FS_CANCELLED.into(),
                                message: "cancelada antes de empezar".into(),
                                conflicts: vec![],
                            }),
                            ..Default::default()
                        }
                    } else {
                        let s = sink.clone();
                        let id = job.id;
                        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            run(&job.req, &opts, &job.cancel, &mut |p| {
                                s(
                                    id,
                                    FsResult {
                                        done: false,
                                        progress: Some(p),
                                        ..Default::default()
                                    },
                                )
                            })
                        }));
                        r.unwrap_or_else(|_| FsResult {
                            done: true,
                            error: Some(FsError {
                                code: FS_IO.into(),
                                message: "fallo interno del motor de archivos".into(),
                                conflicts: vec![],
                            }),
                            ..Default::default()
                        })
                    };
                    map.lock().unwrap().remove(&job.id);
                    sink(job.id, fin);
                }
            })
            .expect("hilo agm-fsops");
        Queue { tx, cancels }
    }

    /// Encola la petición `id`. Un id repetido en curso se rechaza (`false`).
    pub fn submit(&self, id: u32, req: FsOpReq) -> bool {
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut m = self.cancels.lock().unwrap();
            if m.contains_key(&id) {
                return false;
            }
            m.insert(id, cancel.clone());
        }
        self.tx.send(Job { id, req, cancel }).is_ok()
    }

    /// Cancela todo lo pendiente y espera (hasta `wait`) a que el trabajador deje de escribir: así un cierre del helper
    /// no deja temporales a medias. Devuelve `true` si quedó libre.
    pub fn shutdown(&self, wait: std::time::Duration) -> bool {
        for c in self.cancels.lock().unwrap().values() {
            c.store(true, Ordering::Relaxed);
        }
        let end = std::time::Instant::now() + wait;
        while !self.cancels.lock().unwrap().is_empty() {
            if std::time::Instant::now() >= end {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        true
    }

    /// Cancela la petición `id` (en cola o en curso). `false` si no existe o ya terminó.
    pub fn cancel(&self, id: u32) -> bool {
        match self.cancels.lock().unwrap().get(&id) {
            Some(c) => {
                c.store(true, Ordering::Relaxed);
                true
            }
            None => false,
        }
    }
}
