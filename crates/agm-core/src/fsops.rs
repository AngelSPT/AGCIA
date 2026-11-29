//! Operaciones de archivo (story 46, FR-35, architecture §9.7) — núcleo SIN UI.
//! Mismo contrato en los dos lados: `FsOpReq` -> eventos `FsResult` (progreso ≤ 5/s y uno final con `done`).
//! - Windows local: `LocalFs` = cola FIFO del motor compartido (`agm-fsops`) con la papelera de Windows
//!   (`SHFileOperationW`, `FOF_ALLOWUNDO`) y nombres validados con las reglas de Windows.
//! - WSL: `HelperPool::fs_op` (tramas 0x0E/0x8E/0x0F al helper vivo, sin `wsl.exe` con argumentos interpolados;
//!   borrado definitivo). Un helper sin la feature `fsops` produce el error `unsupported` («reinstala el helper») y no
//!   se le envía ninguna trama desconocida.
//!
//! Para las stories 47–49 (UI, portapapeles de Windows, copia entre proyectos) este núcleo admite: origen externo
//! (Windows local: cualquier ruta absoluta; helper: `/mnt/<unidad>/…` o `allow_src`), WSL→Windows y Windows→WSL por
//! rutas `/mnt/<unidad>/…` (el helper copia desde ellas) o `\\wsl.localhost\…` (el motor local las lee), y WSL↔WSL
//! entre proyectos de la misma distro con `allow_src`.
use crate::diag::LockOk;
pub use agm_fsops::{display_path, valid_windows_name, Opts, Queue, Sink, PROGRESS_EVERY};
pub use agm_proto::{FsConflict, FsError, FsItem, FsOpKind, FsOpReq, FsProgress, FsResult};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::channel;
use std::sync::Arc;

/// Operaciones sobre el sistema de archivos local, en cola FIFO y fuera del hilo de UI.
pub struct LocalFs {
    q: Queue,
    next: AtomicU32,
}

impl LocalFs {
    /// Windows local: papelera, nombres de Windows, orígenes externos libres (portapapeles, Explorador).
    #[cfg(windows)]
    pub fn windows(sink: Sink) -> LocalFs {
        Self::new(Opts::windows_local(), sink)
    }
    pub fn new(opts: Opts, sink: Sink) -> LocalFs {
        LocalFs {
            q: Queue::new(opts, sink),
            next: AtomicU32::new(1),
        }
    }
    /// Encola la operación; los eventos llegan al `sink` con el id devuelto. Nunca bloquea.
    pub fn submit(&self, req: FsOpReq) -> u32 {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        self.q.submit(id, req);
        id
    }
    /// Cancela una operación en cola o en curso (termina con `cancelled`, dejando lo ya copiado).
    pub fn cancel(&self, id: u32) -> bool {
        self.q.cancel(id)
    }
    /// Cancela lo pendiente y espera ≤ `wait` a que el trabajador deje de escribir (cierre ordenado).
    pub fn shutdown(&self, wait: std::time::Duration) -> bool {
        self.q.shutdown(wait)
    }
}

/// Ejecuta una operación local y espera su resultado final (para llamadores que ya están en un hilo de fondo y para pruebas).
pub fn run_local(opts: Opts, req: FsOpReq) -> FsResult {
    let (tx, rx) = channel();
    let tx = std::sync::Mutex::new(tx);
    let fs = LocalFs::new(
        opts,
        Arc::new(move |_, r| {
            let _ = tx.lock_ok().send(r);
        }),
    );
    fs.submit(req);
    loop {
        match rx.recv() {
            Ok(r) if r.done => return r,
            Ok(_) => {}
            Err(_) => {
                return FsResult {
                    done: true,
                    error: Some(FsError {
                        code: agm_proto::FS_IO.into(),
                        message: "el motor de archivos terminó".into(),
                        conflicts: vec![],
                    }),
                    ..Default::default()
                }
            }
        }
    }
}

/// Mensaje legible de un fallo para mostrar al usuario (la UI de las stories siguientes lo reutiliza).
pub fn describe(e: &FsError) -> String {
    match e.code.as_str() {
        agm_proto::FS_CONFLICT if !e.conflicts.is_empty() => {
            format!("Ya existe en el destino: {}", e.conflicts.join(", "))
        }
        agm_proto::FS_CANCELLED => "Operación cancelada".into(),
        _ => e.message.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local() -> Opts {
        Opts {
            windows_names: cfg!(windows),
            any_src: true,
            trash: false,
        }
    }

    #[test]
    fn run_local_copia_y_devuelve_el_final() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("p");
        std::fs::create_dir_all(root.join("d")).unwrap();
        std::fs::write(root.join("a.txt"), "hola").unwrap();
        let r = run_local(
            local(),
            FsOpReq {
                op: FsOpKind::Copy,
                src: vec![root.join("a.txt").to_string_lossy().into()],
                dst: root.join("d").to_string_lossy().into(),
                conflict: FsConflict::Fail,
                root: root.to_string_lossy().into(),
                allow_src: vec![],
                permanent: false,
                keep_going: false,
            },
        );
        assert!(r.done && r.error.is_none(), "{:?}", r.error);
        assert_eq!(std::fs::read(root.join("d/a.txt")).unwrap(), b"hola");
    }

    #[test]
    fn describe_conflicto_lista_nombres() {
        let e = FsError {
            code: agm_proto::FS_CONFLICT.into(),
            message: "x".into(),
            conflicts: vec!["a".into(), "b".into()],
        };
        assert_eq!(describe(&e), "Ya existe en el destino: a, b");
    }

    #[cfg(windows)]
    #[test]
    fn papelera_de_windows_mueve_a_la_papelera() {
        let t = tempfile::Builder::new()
            .prefix("agm-fsops46-")
            .tempdir()
            .unwrap();
        let root = t.path().join("p");
        std::fs::create_dir_all(root.join("d")).unwrap();
        let f = root.join("d").join("agm46-papelera-unica.txt");
        std::fs::write(&f, "x").unwrap();
        let r = run_local(
            Opts::windows_local(),
            FsOpReq {
                op: FsOpKind::Delete,
                src: vec![
                    f.to_string_lossy().into(),
                    root.join("d").to_string_lossy().into(),
                ],
                dst: String::new(),
                conflict: FsConflict::Fail,
                root: root.to_string_lossy().into(),
                allow_src: vec![],
                permanent: false,
                keep_going: false,
            },
        );
        assert!(r.error.is_none(), "{:?}", r.error);
        assert!(!root.join("d").exists());
    }
}
