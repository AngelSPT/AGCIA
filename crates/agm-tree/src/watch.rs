//! Vigilante del árbol por directorio (story 35, §8.4): un watch NO recursivo por cada directorio que devuelve
//! `ignore` (mismo criterio que el listado), compartido por `agm-helper::watch` (inotify) y por el árbol de Windows
//! en proceso (ReadDirectoryChangesW). El árbol vigila también los directorios ignorados por Git. Los
//! consumidores que piden el recorrido filtrado conservan la poda de esas ramas.
//!
//! * Directorios nuevos: se añaden al vuelo (y se devuelven como `create` los ya existentes en ellos).
//! * Cambio de `.gitignore`/`.git/info/exclude`: se reconstruye el conjunto (se quitan los directorios que pasan a
//!   ignorarse y se añaden los que dejan de estarlo) sin reiniciar; el evento sale con `rules = true`.
//! * Tope de directorios (`max_dirs`, 8000): por encima se pasa a modo degradado con aviso: solo se vigila la raíz
//!   (y `.git`) y un sondeo cada 3 s compara los nombres de las entradas de la raíz y de los directorios del primer nivel.
use crate::lockok::LockOk;
use crate::{is_rules_file, walker_with, Filter};
use notify::{event::ModifyKind, EventKind, RecommendedWatcher, RecursiveMode, Watcher as _};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Tope de directorios vigilados (architecture §8.4).
pub const MAX_DIRS: usize = 8000;
const POLL: Duration = Duration::from_secs(3);

/// Evento filtrado según el recorrido. `kind`: `create|remove|rename|modify|other|full` (`full` = relistar todo, solo
/// en modo degradado). `rules` = toca un fichero de reglas de ignore.
#[derive(Debug, Clone)]
pub struct WatchEvent {
    pub kind: &'static str,
    pub paths: Vec<PathBuf>,
    pub rules: bool,
    /// Solo toca `.git/HEAD|index`: señal para git, no cambia el árbol (el consumidor no debe relistar).
    pub git_only: bool,
}

pub type OnEvent = Arc<dyn Fn(WatchEvent) + Send + Sync>;
pub type OnWarn = Arc<dyn Fn(String) + Send + Sync>;

enum Cmd {
    New(PathBuf),
    Forget(PathBuf),
    Rebuild,
    /// Windows: pasar a watches por directorio (ráfaga en carpetas ignoradas) o volver al recursivo en la raíz.
    PerDir(bool),
}

struct Inner {
    w: Option<RecommendedWatcher>,
    dirs: HashSet<PathBuf>,
    degraded: bool,
    /// Windows: modo por directorio (sin recibir eventos de lo ignorado) en vez del recursivo en la raíz.
    perdir: bool,
}

/// Ráfaga de eventos ignorados que hace pasar al modo por directorio (Windows) y tiempo antes de volver al recursivo.
const BURST_EVENTS: u32 = 100;
const BURST_WINDOW: Duration = Duration::from_secs(1);
const PERDIR_HOLD: Duration = Duration::from_secs(60);

struct Shared {
    root: PathBuf,
    max: usize,
    /// Story 113: no descartar los eventos de entradas ignoradas de carpetas vigiladas (el árbol las muestra).
    show_ignored: bool,
    inner: Mutex<Inner>,
    degraded: AtomicBool,
    burst: Mutex<(std::time::Instant, u32)>,
    perdir_req: AtomicBool,
    stop: AtomicBool,
    on_event: OnEvent,
    on_warn: OnWarn,
}

pub struct TreeWatcher {
    shared: Arc<Shared>,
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

/// ¿`p` está dentro de `<raíz>/.git` (o es `.git`)? Con `show_ignored` es lo único que se sigue descartando.
fn in_git_dir(root: &Path, p: &Path) -> bool {
    p.strip_prefix(root)
        .is_ok_and(|r| r.components().any(|c| c.as_os_str() == ".git"))
}

/// El watch recursivo de Windows recibe también los eventos de repositorios
/// anidados. Solo los metadatos del proyecto abierto son señales de Git.
fn tree_event(root: &Path, p: &Path) -> bool {
    !in_git_dir(root, p)
        || p.strip_prefix(root).is_ok_and(|rel| {
            rel == Path::new(".git/HEAD")
                || rel == Path::new(".git/index")
                || rel == Path::new(".git/info/exclude")
        })
}

/// `.git/HEAD` o `.git/index` (cambian con commit, add, checkout...).
pub fn is_git_meta(p: &Path) -> bool {
    p.file_name().is_some_and(|n| n == "HEAD" || n == "index")
        && p.parent()
            .and_then(|d| d.file_name())
            .is_some_and(|n| n == ".git")
}

/// Mismo recorrido que el listado, hasta `max + 1` para detectar el exceso.
fn desired_dirs(root: &Path, max: usize, show_ignored: bool) -> (Vec<PathBuf>, bool) {
    let v: Vec<PathBuf> = walker_with(root, true, None, show_ignored)
        .flatten()
        .filter(|e| e.file_type().is_some_and(|t| t.is_dir()))
        .take(max + 1)
        .map(|e| e.into_path())
        .collect();
    let over = v.len() > max;
    (v, over)
}

/// `<raíz>/PROJECT-STATE.md` (story 32, QA 32 D2): su evento llega aunque esté en `.gitignore`.
pub fn is_state_file(root: &Path, p: &Path) -> bool {
    p.file_name().is_some_and(|n| n == "PROJECT-STATE.md") && p.parent() == Some(root)
}

fn plain_dir(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.is_dir())
}

fn git_dirs(root: &Path) -> impl Iterator<Item = PathBuf> {
    [root.join(".git"), root.join(".git/info")]
        .into_iter()
        .take_while(|d| plain_dir(d))
}

impl Shared {
    /// ¿Hay una sola vigilancia recursiva en la raíz? En Windows un handle abierto en un directorio impide
    /// renombrar sus ancestros (`Acceso denegado`), así que por defecto solo se vigila la raíz, de forma recursiva
    /// (cubre directorios nuevos y renombrados) y el filtro de ignorados va en el callback. Ese modo cuesta CPU en
    /// ráfagas sobre carpetas ignoradas (cada evento llega al proceso): al detectar una ráfaga se pasa a watches por
    /// directorio no ignorado (`perdir`, sin eventos de lo ignorado; no se pueden renombrar directorios con
    /// subdirectorios mientras dure) y se vuelve al recursivo tras `PERDIR_HOLD`.
    fn single_root(degraded: bool, perdir: bool) -> bool {
        cfg!(windows) && !degraded && !perdir
    }
    /// ¿Hace falta una llamada al SO para vigilar `d`?
    fn real(&self, d: &Path, single: bool) -> bool {
        !single || d == self.root
    }
    fn mode(single: bool) -> RecursiveMode {
        if single {
            RecursiveMode::Recursive
        } else {
            RecursiveMode::NonRecursive
        }
    }
    fn emit(&self, e: WatchEvent) {
        (self.on_event)(e);
    }

    /// Ajusta el conjunto vigilado al deseado (reconstrucción tras cambiar reglas o pasar el tope).
    fn rebuild(&self) {
        self.rebuild_with(None)
    }
    /// `perdir`: nuevo valor del modo por directorio (se aplica dentro, tras anotar el modo anterior).
    fn rebuild_with(&self, perdir: Option<bool>) {
        let (all, over) = desired_dirs(&self.root, self.max, self.show_ignored);
        let target: HashSet<PathBuf> = if over {
            std::iter::once(self.root.clone())
                .chain(git_dirs(&self.root))
                .collect()
        } else {
            all.into_iter().chain(git_dirs(&self.root)).collect()
        };
        let mut g = self.inner.lock_ok();
        let was = g.degraded;
        let was_single = Self::single_root(was, g.perdir);
        if let Some(p) = perdir {
            g.perdir = p;
        }
        g.degraded = over;
        let single = Self::single_root(over, g.perdir);
        let flip = was_single != single || was != over;
        self.degraded.store(over, Ordering::Relaxed);
        let Inner { w, dirs, .. } = &mut *g;
        let Some(w) = w.as_mut() else { return };
        // Al cambiar de modo se sueltan todos los watches (en Windows cambia el modo de la raíz).
        let old: Vec<PathBuf> = dirs
            .iter()
            .filter(|d| flip || !target.contains(*d))
            .cloned()
            .collect();
        for d in old {
            if self.real(&d, was_single) {
                let _ = w.unwatch(&d);
            }
            dirs.remove(&d);
        }
        for d in target {
            if !dirs.contains(&d)
                && (!self.real(&d, single) || w.watch(&d, Self::mode(single)).is_ok())
            {
                dirs.insert(d);
            }
        }
        drop(g);
        if over && !was {
            (self.on_warn)(format!(
                "más de {} directorios en {}: se vigila solo el primer nivel (sondeo cada {} s)",
                self.max,
                self.root.display(),
                POLL.as_secs()
            ));
        }
    }

    /// Registra un directorio nuevo y sus subdirectorios visibles; `found` = entradas ya existentes.
    fn add_tree(
        &self,
        w: &mut RecommendedWatcher,
        dirs: &mut HashSet<PathBuf>,
        single: bool,
        f: &Filter,
        dir: &Path,
        found: &mut Vec<PathBuf>,
    ) {
        if in_git_dir(&self.root, dir)
            || (!self.show_ignored && f.is_ignored(dir, true))
            || dirs.len() > self.max
            || !plain_dir(dir)
            || (self.real(dir, single) && w.watch(dir, RecursiveMode::NonRecursive).is_err())
        {
            return;
        }
        dirs.insert(dir.to_path_buf());
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let is_dir = e.file_type().is_ok_and(|t| t.is_dir()); // symlinks no se siguen
            let p = e.path();
            if e.file_name() == ".git" || (!self.show_ignored && f.is_ignored(&p, is_dir)) {
                continue;
            }
            found.push(p.clone());
            if is_dir {
                self.add_tree(w, dirs, single, f, &p, found);
            }
        }
    }
}

impl TreeWatcher {
    /// Arranca el vigilante de `root`. `Err` si no es un directorio o no se pudo vigilar nada.
    pub fn start(
        root: &Path,
        max_dirs: usize,
        on_event: OnEvent,
        on_warn: OnWarn,
    ) -> Result<TreeWatcher, String> {
        Self::start_with(root, max_dirs, false, on_event, on_warn)
    }

    /// Con `show_ignored` el árbol recibe también los eventos dentro de directorios
    /// ignorados por Git, tanto al iniciar como después de crear o mover carpetas.
    pub fn start_with(
        root: &Path,
        max_dirs: usize,
        show_ignored: bool,
        on_event: OnEvent,
        on_warn: OnWarn,
    ) -> Result<TreeWatcher, String> {
        if !root.is_dir() {
            return Err(format!("carpeta inexistente: {}", root.display()));
        }
        let filter = Arc::new(Filter::new(root));
        let shared = Arc::new(Shared {
            root: root.to_path_buf(),
            max: max_dirs,
            show_ignored,
            inner: Mutex::new(Inner {
                w: None,
                dirs: HashSet::new(),
                degraded: false,
                perdir: false,
            }),
            degraded: AtomicBool::new(false),
            burst: Mutex::new((std::time::Instant::now(), 0)),
            perdir_req: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            on_event,
            on_warn,
        });
        let (tx, rx) = channel::<Cmd>();
        let (sh, f2) = (shared.clone(), filter.clone());
        let tx2: Sender<Cmd> = tx.clone();
        let tx_poll = tx;
        let w = notify::recommended_watcher(move |r: notify::Result<notify::Event>| {
            let Ok(ev) = r else { return };
            if matches!(ev.kind, EventKind::Access(_)) {
                return;
            }
            // Cualquier evento (también `modify`) sobre un fichero de reglas se reenvía siempre: la app relista.
            let rules = ev
                .paths
                .iter()
                .any(|p| is_rules_file(p) && (!sh.show_ignored || tree_event(&sh.root, p)));
            // Descarte previo barato (sin stat): eventos de carpetas ignoradas (con el watch recursivo de Windows
            // llegan todos los de `node_modules`/`target`).
            if !sh.show_ignored
                && !rules
                && ev
                    .paths
                    .iter()
                    .all(|p| f2.parent_ignored(p) && !is_git_meta(p) && !is_state_file(&sh.root, p))
            {
                if cfg!(windows) && !sh.perdir_req.load(Ordering::Relaxed) {
                    let mut b = sh.burst.lock_ok();
                    if b.0.elapsed() > BURST_WINDOW {
                        *b = (std::time::Instant::now(), 0);
                    }
                    b.1 += 1;
                    if b.1 >= BURST_EVENTS && !sh.perdir_req.swap(true, Ordering::Relaxed) {
                        let _ = tx2.send(Cmd::PerDir(true));
                    }
                }
                return;
            }
            if rules {
                f2.reset();
                let _ = tx2.send(Cmd::Rebuild);
            }
            let removed = matches!(ev.kind, EventKind::Remove(_));
            let kept: Vec<PathBuf> = ev
                .paths
                .iter()
                .filter(|p| {
                    if sh.show_ignored {
                        return tree_event(&sh.root, p);
                    }
                    is_rules_file(p)
                        || is_git_meta(p)
                        || is_state_file(&sh.root, p)
                        || !(f2.is_ignored(p, p.is_dir()) || (removed && f2.is_ignored(p, true)))
                })
                .cloned()
                .collect();
            if kept.is_empty() {
                return;
            }
            // Altas y bajas de directorios: lo hace otro hilo (watch() desde el hilo de eventos de notify puede bloquear).
            // En Windows un directorio renombrado o borrado pierde su watch: se olvida el viejo y se registra el nuevo.
            match ev.kind {
                // inotify ya emitió From y To para este par. Volver a desmontar
                // la vigilancia del destino abre una ventana sin eventos.
                #[cfg(target_os = "linux")]
                EventKind::Modify(ModifyKind::Name(notify::event::RenameMode::Both)) => {}
                EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_)) => {
                    for p in &kept {
                        let _ = tx2.send(Cmd::Forget(p.clone()));
                    }
                    for p in kept.iter().filter(|p| plain_dir(p)) {
                        let _ = tx2.send(Cmd::New(p.clone()));
                    }
                }
                EventKind::Create(_) => {
                    for p in kept.iter().filter(|p| plain_dir(p)) {
                        let _ = tx2.send(Cmd::New(p.clone()));
                    }
                }
                _ => {}
            }
            // El `PROJECT-STATE.md` ignorado solo es señal (para el agf), como `.git/HEAD`: no cambia el árbol.
            let git_only = !rules
                && kept.iter().all(|p| {
                    is_git_meta(p)
                        || (!sh.show_ignored
                            && is_state_file(&sh.root, p)
                            && f2.is_ignored(p, false))
                });
            sh.emit(WatchEvent {
                kind: kind_name(&ev.kind),
                paths: kept,
                rules,
                git_only,
            });
        })
        .map_err(|e| e.to_string())?;
        shared.inner.lock_ok().w = Some(w);
        shared.rebuild();
        if shared.inner.lock_ok().dirs.is_empty() {
            return Err("no se pudo vigilar ningún directorio".into());
        }
        // Hilo de altas/bajas: termina cuando cae el último `tx` (al soltar el notify::Watcher).
        let (sh, f3) = (shared.clone(), filter);
        std::thread::spawn(move || {
            while let Ok(cmd) = rx.recv() {
                match cmd {
                    Cmd::Rebuild => sh.rebuild(),
                    Cmd::PerDir(on) => {
                        sh.perdir_req.store(on, Ordering::Relaxed);
                        sh.rebuild_with(Some(on));
                    }
                    Cmd::Forget(p) => {
                        let mut g = sh.inner.lock_ok();
                        let Inner {
                            w,
                            dirs,
                            degraded,
                            perdir,
                        } = &mut *g;
                        let single = Shared::single_root(*degraded, *perdir);
                        let gone: Vec<PathBuf> = dirs
                            .iter()
                            .filter(|d| d.starts_with(&p) && **d != sh.root)
                            .cloned()
                            .collect();
                        for d in gone {
                            if let Some(w) = w.as_mut() {
                                if sh.real(&d, single) {
                                    let _ = w.unwatch(&d);
                                }
                            }
                            dirs.remove(&d);
                        }
                    }
                    Cmd::New(d) => {
                        let mut found = vec![];
                        let over;
                        {
                            let mut g = sh.inner.lock_ok();
                            if g.degraded {
                                continue;
                            }
                            let single = Shared::single_root(g.degraded, g.perdir);
                            let Inner { w, dirs, .. } = &mut *g;
                            if let Some(w) = w.as_mut() {
                                sh.add_tree(w, dirs, single, &f3, &d, &mut found);
                            }
                            over = dirs.len() > sh.max;
                        }
                        if over {
                            sh.rebuild();
                        }
                        if !found.is_empty() {
                            sh.emit(WatchEvent {
                                kind: "create",
                                paths: found,
                                rules: false,
                                git_only: false,
                            });
                        }
                    }
                }
            }
        });
        // Sondeo del primer nivel (solo trabaja en modo degradado).
        let sh = shared.clone();
        std::thread::spawn(move || {
            // Huella de cada directorio del primer nivel: nombres de sus entradas (la fecha de modificación de un
            // directorio en Windows se actualiza con retraso y no es fiable).
            let sig = |dir: &Path| -> u64 {
                use std::hash::{Hash, Hasher};
                let mut names: Vec<_> = std::fs::read_dir(dir)
                    .map(|rd| rd.flatten().map(|e| e.file_name()).collect())
                    .unwrap_or_default();
                names.sort();
                let mut h = std::collections::hash_map::DefaultHasher::new();
                names.hash(&mut h);
                h.finish()
            };
            let mut seen: HashMap<PathBuf, u64> = HashMap::new();
            let mut perdir_since: Option<std::time::Instant> = None;
            while !sh.stop.load(Ordering::Relaxed) {
                std::thread::sleep(POLL);
                // Vuelta al watch recursivo de Windows tras un rato sin ráfaga (si sigue, saltará otra vez).
                if sh.perdir_req.load(Ordering::Relaxed) {
                    let t = *perdir_since.get_or_insert_with(std::time::Instant::now);
                    if t.elapsed() >= PERDIR_HOLD {
                        perdir_since = None;
                        let _ = tx_poll.send(Cmd::PerDir(false));
                    }
                } else {
                    perdir_since = None;
                }
                if !sh.degraded.load(Ordering::Relaxed) {
                    seen.clear();
                    continue;
                }
                let mut now: HashMap<PathBuf, u64> = HashMap::new();
                now.insert(sh.root.clone(), sig(&sh.root));
                if let Ok(rd) = std::fs::read_dir(&sh.root) {
                    for e in rd.flatten() {
                        if e.file_type().is_ok_and(|t| t.is_dir()) && e.file_name() != ".git" {
                            now.insert(e.path(), sig(&e.path()));
                        }
                    }
                }
                let changed = !seen.is_empty() && seen != now;
                seen = now;
                if changed {
                    sh.emit(WatchEvent {
                        kind: "full",
                        paths: vec![sh.root.clone()],
                        rules: false,
                        git_only: false,
                    });
                }
            }
        });
        Ok(TreeWatcher { shared })
    }

    /// Directorios vigilados ahora mismo (pruebas y diagnóstico).
    pub fn watched(&self) -> usize {
        self.shared.inner.lock_ok().dirs.len()
    }
    /// Windows: ¿está en modo por directorio (tras una ráfaga en carpetas ignoradas)?
    pub fn perdir(&self) -> bool {
        self.shared.inner.lock_ok().perdir
    }
    /// ¿Está en modo degradado (más directorios que el tope)?
    pub fn degraded(&self) -> bool {
        self.shared.degraded.load(Ordering::Relaxed)
    }
}

impl Drop for TreeWatcher {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        // Soltar el notify::Watcher cierra el inotify/handles y termina el hilo auxiliar.
        let mut g = self.shared.inner.lock_ok();
        g.w = None;
        g.dirs.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::mpsc::{Receiver, RecvTimeoutError};

    fn start(p: &Path, max: usize) -> (TreeWatcher, Receiver<WatchEvent>, Receiver<String>) {
        let (tx, rx) = channel();
        let (wtx, wrx) = channel();
        let tx = Mutex::new(tx);
        let wtx = Mutex::new(wtx);
        let w = TreeWatcher::start(
            p,
            max,
            Arc::new(move |e| drop(tx.lock().unwrap().send(e))),
            Arc::new(move |s| drop(wtx.lock().unwrap().send(s))),
        )
        .unwrap();
        (w, rx, wrx)
    }
    fn wait(rx: &Receiver<WatchEvent>, mut f: impl FnMut(&WatchEvent) -> bool) -> bool {
        let end = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            match rx.recv_timeout(end.saturating_duration_since(std::time::Instant::now())) {
                Ok(e) if f(&e) => return true,
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) | Err(_) => return false,
            }
        }
    }
    fn quiet(rx: &Receiver<WatchEvent>, ms: u64) -> Vec<WatchEvent> {
        let mut v = vec![];
        while let Ok(e) = rx.recv_timeout(Duration::from_millis(ms)) {
            v.push(e);
        }
        v
    }

    #[test]
    fn no_vigila_directorios_ignorados_y_ve_los_demas() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        fs::write(p.join(".gitignore"), "node_modules/\n").unwrap();
        fs::create_dir_all(p.join("node_modules/a/b")).unwrap();
        fs::create_dir_all(p.join("src")).unwrap();
        let (w, rx, _) = start(p, MAX_DIRS);
        assert_eq!(w.watched(), 2, "raíz y src; no node_modules");
        quiet(&rx, 100);
        for i in 0..200 {
            fs::write(p.join("node_modules/a/b").join(format!("f{i}")), "x").unwrap();
        }
        assert!(quiet(&rx, 300).is_empty(), "lo ignorado no genera eventos");
        fs::write(p.join("src/x.rs"), "").unwrap();
        assert!(wait(&rx, |e| e.kind == "create"
            && e.paths.iter().any(|q| q.ends_with("x.rs"))));
        fs::remove_file(p.join("src/x.rs")).unwrap();
        assert!(wait(&rx, |e| e.kind == "remove"
            && e.paths.iter().any(|q| q.ends_with("x.rs"))));
    }

    #[test]
    fn directorio_nuevo_se_vigila_y_se_devuelve_su_contenido() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        let (w, rx, _) = start(p, MAX_DIRS);
        fs::create_dir_all(p.join("n/m")).unwrap();
        fs::write(p.join("n/m/pre.txt"), "").unwrap();
        assert!(wait(&rx, |e| e.kind == "create"
            && e.paths.iter().any(|q| q.ends_with("pre.txt"))));
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(w.watched(), 3);
        fs::write(p.join("n/m/post.txt"), "").unwrap();
        assert!(wait(&rx, |e| e.kind == "create"
            && e.paths.iter().any(|q| q.ends_with("post.txt"))));
    }

    #[test]
    fn cambio_de_gitignore_ajusta_el_conjunto() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        fs::write(p.join(".gitignore"), "gen/\n").unwrap();
        fs::create_dir_all(p.join("gen")).unwrap();
        fs::create_dir_all(p.join("src")).unwrap();
        let (w, rx, _) = start(p, MAX_DIRS);
        assert_eq!(w.watched(), 2);
        // gen deja de estar ignorado, src pasa a estarlo
        fs::write(p.join(".gitignore"), "src/\n").unwrap();
        assert!(wait(&rx, |e| e.rules));
        std::thread::sleep(Duration::from_millis(400));
        quiet(&rx, 200);
        fs::write(p.join("gen/g.rs"), "").unwrap();
        assert!(
            wait(&rx, |e| e.paths.iter().any(|q| q.ends_with("g.rs"))),
            "gen ya se vigila"
        );
        quiet(&rx, 100);
        fs::write(p.join("src/s.rs"), "").unwrap();
        assert!(
            quiet(&rx, 400)
                .iter()
                .all(|e| !e.paths.iter().any(|q| q.ends_with("s.rs"))),
            "src ya no se vigila"
        );
        assert_eq!(w.watched(), 2);
    }

    #[test]
    fn tope_de_directorios_degrada_con_aviso_y_sondea_primer_nivel() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        for i in 0..6 {
            fs::create_dir_all(p.join(format!("d{i}/sub"))).unwrap();
        }
        let (w, rx, wrx) = start(p, 5);
        assert!(w.degraded());
        assert_eq!(w.watched(), 1, "solo la raíz");
        let msg = wrx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(msg.contains("primer nivel"), "{msg}");
        quiet(&rx, 100);
        std::thread::sleep(POLL + Duration::from_millis(300)); // primera pasada del sondeo
        fs::write(p.join("d3/otro.txt"), "").unwrap(); // cambia la fecha de d3 (profundidad 1, no vigilada)
        assert!(wait(&rx, |e| e.kind == "full"));
    }

    /// Windows: una ráfaga en una carpeta ignorada pasa a watches por directorio (CPU) y los directorios no
    /// ignorados siguen vigilados; el modo recursivo permite renombrar directorios con subdirectorios.
    #[cfg(windows)]
    #[test]
    fn windows_rafaga_ignorada_cambia_a_por_directorio() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        fs::write(p.join(".gitignore"), "node_modules/\n").unwrap();
        fs::create_dir_all(p.join("node_modules/a")).unwrap();
        fs::create_dir_all(p.join("src/sub")).unwrap();
        let (w, rx, _) = start(p, MAX_DIRS);
        assert!(!w.perdir());
        fs::rename(p.join("src"), p.join("src2"))
            .expect("rename con subdirectorios en modo recursivo");
        fs::rename(p.join("src2"), p.join("src")).unwrap();
        quiet(&rx, 300);
        for i in 0..1500 {
            fs::write(p.join("node_modules/a").join(format!("f{i}")), "x").unwrap();
        }
        let end = std::time::Instant::now() + Duration::from_secs(5);
        while !w.perdir() && std::time::Instant::now() < end {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(w.perdir());
        std::thread::sleep(Duration::from_millis(500));
        quiet(&rx, 300);
        fs::write(p.join("src/sub/n.rs"), "").unwrap();
        assert!(
            wait(&rx, |e| e.paths.iter().any(|q| q.ends_with("n.rs"))),
            "src/sub se sigue vigilando"
        );
    }
}
