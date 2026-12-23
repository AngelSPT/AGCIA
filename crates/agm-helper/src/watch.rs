//! Vigilancia compartida con el listado del árbol. El explorador incluye
//! directorios ignorados por Git. Se conserva el recorrido filtrado para los
//! demás clientes, con el mismo límite de 8000 directorios en ambos modos.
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
