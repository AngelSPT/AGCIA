//! Watch: inotify (notify) NO recursivo, un watch solo por cada directorio que devuelve `ignore`
//! (así no se registran node_modules/target ignorados y no se agota `max_user_watches`).
//! Los directorios nuevos se añaden al vuelo aplicando las reglas de ignore de la raíz y de los
//! `.gitignore` anidados; los eventos de rutas ignoradas se filtran.
//! Limitaciones v1: un directorio renombrado deja de emitir eventos de sus hijos (no se
//! re-registra); los nombres no UTF-8 llegan con U+FFFD (`to_string_lossy`).
use crate::{send, Out};
use agm_proto::*;
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use notify::{event::ModifyKind, EventKind, RecursiveMode, Watcher as _};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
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

/// Reglas de ignore para rutas bajo `root`: `.gitignore` de cada directorio ancestro (el más
/// profundo gana) y `.git/info/exclude` de la raíz; `.git` siempre se ignora.
pub struct Filter {
    root: PathBuf,
    cache: Mutex<HashMap<PathBuf, Option<Gitignore>>>,
}

impl Filter {
    pub fn new(root: &Path) -> Self {
        Self { root: root.to_path_buf(), cache: Mutex::new(HashMap::new()) }
    }
    /// Invalida las reglas cacheadas (cambió algún `.gitignore`).
    pub fn reset(&self) {
        self.cache.lock().unwrap().clear();
    }
    fn matcher(&self, dir: &Path) -> Option<Gitignore> {
        let mut c = self.cache.lock().unwrap();
        c.entry(dir.to_path_buf())
            .or_insert_with(|| {
                let mut b = GitignoreBuilder::new(dir);
                let mut any = b.add(dir.join(".gitignore")).is_none() && dir.join(".gitignore").is_file();
                if dir == self.root {
                    any |= b.add(dir.join(".git/info/exclude")).is_none() && dir.join(".git/info/exclude").is_file();
                }
                if any { b.build().ok() } else { None }
            })
            .clone()
    }
    /// ¿Está `path` (o alguno de sus ancestros bajo la raíz) ignorado?
    pub fn is_ignored(&self, path: &Path, is_dir: bool) -> bool {
        let Ok(rel) = path.strip_prefix(&self.root) else { return false };
        let comps: Vec<_> = rel.components().collect();
        let mut cur = self.root.clone();
        let mut matchers: Vec<Gitignore> = self.matcher(&cur).into_iter().collect();
        for (i, c) in comps.iter().enumerate() {
            cur.push(c);
            if c.as_os_str() == ".git" {
                return true;
            }
            let dir = i + 1 < comps.len() || is_dir;
            // El .gitignore más profundo manda: Ignore/Whitelist del primero que decida.
            for m in matchers.iter().rev() {
                let r = m.matched(&cur, dir);
                if r.is_ignore() {
                    return true;
                }
                if r.is_whitelist() {
                    break;
                }
            }
            if dir {
                matchers.extend(self.matcher(&cur));
            }
        }
        false
    }
}

/// Registra el árbol inicial (mismo criterio que ListTree); devuelve cuántos watches añadió.
fn watch_root(w: &mut notify::RecommendedWatcher, dir: &Path) -> usize {
    let mut n = 0;
    for e in crate::tree::walker(&dir.to_string_lossy(), true).flatten() {
        if e.file_type().is_some_and(|t| t.is_dir()) && w.watch(e.path(), RecursiveMode::NonRecursive).is_ok() {
            n += 1;
        }
    }
    n
}

/// Registra un directorio nuevo y sus subdirectorios no ignorados; devuelve las entradas ya
/// existentes (para emitir `create` de lo creado antes de que el watch estuviera activo).
fn watch_new_dir(w: &mut notify::RecommendedWatcher, f: &Filter, dir: &Path, found: &mut Vec<PathBuf>) {
    if f.is_ignored(dir, true) || w.watch(dir, RecursiveMode::NonRecursive).is_err() {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let is_dir = e.file_type().is_ok_and(|t| t.is_dir()); // symlinks no se siguen
        let p = e.path();
        if f.is_ignored(&p, is_dir) {
            continue;
        }
        found.push(p.clone());
        if is_dir {
            watch_new_dir(w, f, &p, found);
        }
    }
}

impl Watcher {
    pub fn start(out: Out, id: u32, path: &str) -> Option<Watcher> {
        let root = Path::new(path);
        if !root.is_dir() {
            return None;
        }
        let filter = Arc::new(Filter::new(root));
        let cell: Arc<Mutex<Option<notify::RecommendedWatcher>>> = Arc::new(Mutex::new(None));
        let (tx, rx) = std::sync::mpsc::channel::<PathBuf>();
        let (cell2, filter2, out2) = (cell.clone(), filter.clone(), out.clone());
        std::thread::spawn(move || {
            // Termina cuando se suelta el notify::Watcher (cae `tx`).
            while let Ok(dir) = rx.recv() {
                let mut found = vec![];
                if let Some(w) = cell2.lock().unwrap().as_mut() {
                    watch_new_dir(w, &filter2, &dir, &mut found);
                }
                if !found.is_empty() {
                    let paths = found.iter().map(|p| p.to_string_lossy().into_owned()).collect();
                    let fe = FsEvent { kind: "create".into(), paths };
                    send(&out2, FS_EVENT, id, &serde_json::to_vec(&fe).unwrap());
                }
            }
        });
        let filter3 = filter.clone();
        let w = notify::recommended_watcher(move |r: notify::Result<notify::Event>| {
            let Ok(ev) = r else { return };
            if matches!(ev.kind, EventKind::Access(_)) {
                return;
            }
            if ev.paths.iter().any(|p| p.file_name().is_some_and(|n| n == ".gitignore")) {
                filter3.reset();
            }
            let removed = matches!(ev.kind, EventKind::Remove(_));
            let kept: Vec<&PathBuf> = ev.paths.iter().filter(|p| !(filter3.is_ignored(p, p.is_dir()) || (removed && filter3.is_ignored(p, true)))).collect();
            if kept.is_empty() {
                return;
            }
            if matches!(ev.kind, EventKind::Create(_)) {
                // Directorio nuevo: se vigila desde otro hilo (watch() desde el hilo de eventos
                // de notify se bloquea).
                for p in kept.iter().filter(|p| p.is_dir()) {
                    let _ = tx.send((*p).clone());
                }
            }
            let paths = kept.iter().map(|p| p.to_string_lossy().into_owned()).collect();
            let fe = FsEvent { kind: kind_name(&ev.kind).into(), paths };
            send(&out, FS_EVENT, id, &serde_json::to_vec(&fe).unwrap());
        })
        .ok()?;
        let mut w = w;
        if watch_root(&mut w, root) == 0 {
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
