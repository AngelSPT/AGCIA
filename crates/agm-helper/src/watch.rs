//! Watch: inotify (notify) NO recursivo, un watch solo por cada directorio que devuelve `ignore`
//! (así no se registran node_modules/target ignorados y no se agota `max_user_watches`).
//! Los directorios nuevos se añaden al vuelo; los borrados los libera notify/inotify.
use crate::{send, Out};
use agm_proto::*;
use notify::{event::ModifyKind, EventKind, RecursiveMode, Watcher as _};
use std::path::Path;
use std::sync::{Arc, Mutex};

pub struct Watcher {
    cell: Arc<Mutex<Option<notify::RecommendedWatcher>>>,
}

fn kind_name(k: &EventKind) -> &'static str {
    match k {
        EventKind::Create(_) => "create",
        EventKind::Modify(ModifyKind::Name(_)) => "rename",
        EventKind::Modify(_) => "modify",
        EventKind::Remove(_) => "remove",
        _ => "other",
    }
}

/// Registra `dir` y sus subdirectorios no ignorados; devuelve cuántos watches añadió.
fn watch_dirs(w: &mut notify::RecommendedWatcher, dir: &Path) -> usize {
    let mut n = 0;
    for e in crate::tree::walker(&dir.to_string_lossy(), true).flatten() {
        if e.file_type().is_some_and(|t| t.is_dir()) && w.watch(e.path(), RecursiveMode::NonRecursive).is_ok() {
            n += 1;
        }
    }
    n
}

impl Watcher {
    pub fn start(out: Out, id: u32, path: &str) -> Option<Watcher> {
        let cell: Arc<Mutex<Option<notify::RecommendedWatcher>>> = Arc::new(Mutex::new(None));
        let (tx, rx) = std::sync::mpsc::channel::<std::path::PathBuf>();
        let cell2 = cell.clone();
        std::thread::spawn(move || {
            // Termina cuando se suelta el notify::Watcher (cae `tx`).
            while let Ok(dir) = rx.recv() {
                if let Some(w) = cell2.lock().unwrap().as_mut() {
                    watch_dirs(w, &dir);
                }
            }
        });
        let w = notify::recommended_watcher(move |r: notify::Result<notify::Event>| {
            let Ok(ev) = r else { return };
            if matches!(ev.kind, EventKind::Access(_)) {
                return;
            }
            let paths: Vec<String> =
                ev.paths.iter().map(|p| p.to_string_lossy().into_owned()).filter(|p| !p.contains("/.git/") && !p.ends_with("/.git")).collect();
            if paths.is_empty() {
                return;
            }
            if matches!(ev.kind, EventKind::Create(_)) {
                // Directorio nuevo: se vigila desde otro hilo (watch() desde el hilo de eventos
                // de notify se bloquea).
                for p in ev.paths.iter().filter(|p| p.is_dir()) {
                    let _ = tx.send(p.clone());
                }
            }
            let fe = FsEvent { kind: kind_name(&ev.kind).into(), paths };
            send(&out, FS_EVENT, id, &serde_json::to_vec(&fe).unwrap());
        })
        .ok()?;
        let mut w = w;
        if watch_dirs(&mut w, Path::new(path)) == 0 {
            return None;
        }
        *cell.lock().unwrap() = Some(w);
        Some(Watcher { cell })
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        // Soltar el notify::Watcher cierra el inotify y termina el hilo auxiliar.
        *self.cell.lock().unwrap() = None;
    }
}
