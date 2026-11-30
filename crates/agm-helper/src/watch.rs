//! Watch: delega en `agm_tree::watch` (story 35): un watch inotify NO recursivo por cada directorio que devuelve
//! `ignore` (no se registran node_modules/target ignorados ni se agota `max_user_watches`), directorios nuevos al
//! vuelo, reconstrucción del conjunto al cambiar un `.gitignore` y tope de 8000 directorios (aviso por stderr y
//! sondeo del primer nivel). Los eventos de rutas ignoradas se filtran en el módulo compartido.
//! Los nombres no UTF-8 llegan con U+FFFD (`to_string_lossy`).
use crate::{send, Out};
use agm_proto::*;
use agm_tree::watch::{TreeWatcher, WatchEvent, MAX_DIRS};
use std::path::Path;
use std::sync::Arc;

pub struct Watcher {
    _w: TreeWatcher,
}

impl Watcher {
    pub fn start(out: Out, id: u32, path: &str, show_ignored: bool) -> Option<Watcher> {
        let on_event = Arc::new(move |e: WatchEvent| {
            let paths = e
                .paths
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            // Cambios de `.git/HEAD|index`: solo señal para git ("other" no relista el árbol en la app).
            let fe = FsEvent {
                kind: if e.git_only { "other" } else { e.kind }.into(),
                paths,
            };
            send(&out, FS_EVENT, id, &serde_json::to_vec(&fe).unwrap());
        });
        let on_warn = Arc::new(|m: String| eprintln!("agm-helper: watch: {m}"));
        TreeWatcher::start_with(Path::new(path), MAX_DIRS, show_ignored, on_event, on_warn)
            .ok()
            .map(|w| Watcher { _w: w })
    }
}
