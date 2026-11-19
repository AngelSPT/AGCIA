//! Árbol de archivos de una pestaña (story 13, FR-5). Sin UI.
//!
//! * Carpetas WSL: `ListTree` + `Watch` del helper (un único helper por distro y sesión de app, A4/S18),
//!   compartido entre pestañas por [`HelperPool`].
//! * Carpetas de Windows (`C:\x`, S19): `ignore` + `notify` en proceso, sin helper.
//! En ambos casos el resultado es una lista plana en orden DFS de [`TreeEntry`] que respeta `.gitignore`
//! (excluye `.git`), y un hilo por árbol la republica entera cuando algo cambia (debounce ~40 ms).
//! El expandir/colapsar perezoso lo hace [`TreeModel`]: solo se materializan las filas visibles.
use crate::helper_client::{HelperClient, HelperError};
use agm_proto::{Msg, TreeEntry};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use notify::{EventKind, RecursiveMode, Watcher as _};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::ChildStdin;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Espera tras el último evento antes de relistar (agrupa ráfagas: `git checkout`, `pnpm install`).
const DEBOUNCE: Duration = Duration::from_millis(40);
/// Tope de espera desde el primer evento de una ráfaga.
const MAX_WAIT: Duration = Duration::from_millis(150);
/// Pausa entre reintentos si el helper no arranca o se cae.
const RETRY: Duration = Duration::from_secs(3);

/// Origen del árbol de una pestaña.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Root {
    /// Carpeta de Linux dentro de la distro: la lista el helper.
    Wsl { distro: String, path: String },
    /// Carpeta de Windows (`C:\x`): se lista en proceso.
    Local { path: String },
}

impl Root {
    /// Raíz del árbol de una pestaña: `origin` `C:\x` => Windows en proceso (S19); si no, `cwd` en WSL.
    /// `None` si no hay carpeta (cwd vacío = home por defecto).
    pub fn for_tab(distro: &str, cwd: &str, origin: &str) -> Option<Root> {
        let o = origin.trim();
        let b = o.as_bytes();
        if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
            return Some(Root::Local { path: o.to_string() });
        }
        if cwd.is_empty() {
            return None;
        }
        Some(Root::Wsl { distro: distro.to_string(), path: cwd.to_string() })
    }
    pub fn path(&self) -> &str {
        match self {
            Root::Wsl { path, .. } | Root::Local { path } => path,
        }
    }
    /// Ruta completa de una ruta relativa del árbol (`a/b.rs`) en el sistema de la raíz.
    pub fn join(&self, rel: &str) -> String {
        match self {
            Root::Wsl { path, .. } => format!("{}/{}", path.trim_end_matches('/'), rel),
            Root::Local { path } => format!("{}\\{}", path.trim_end_matches(['\\', '/']), rel.replace('/', "\\")),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Modelo: filas visibles con expandir/colapsar perezoso
// ---------------------------------------------------------------------------------------------

/// Una fila visible.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// Ruta relativa a la raíz, con `/`.
    pub path: String,
    pub name: String,
    pub depth: u16,
    pub is_dir: bool,
    pub expanded: bool,
}

#[derive(Default)]
pub struct TreeModel {
    entries: Vec<TreeEntry>,
    expanded: HashSet<String>,
    rows: Vec<Row>,
}

impl TreeModel {
    pub fn set_entries(&mut self, e: Vec<TreeEntry>) {
        self.entries = e;
        self.rebuild();
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }
    pub fn is_expanded(&self, path: &str) -> bool {
        self.expanded.contains(path)
    }
    /// Alterna una carpeta; devuelve `true` si cambió algo.
    pub fn toggle(&mut self, path: &str) -> bool {
        if !self.entries_has_dir(path) {
            return false;
        }
        if !self.expanded.remove(path) {
            self.expanded.insert(path.to_string());
        }
        self.rebuild();
        true
    }
    pub fn set_expanded(&mut self, path: &str, on: bool) -> bool {
        if !self.entries_has_dir(path) || self.expanded.contains(path) == on {
            return false;
        }
        self.toggle(path)
    }
    fn entries_has_dir(&self, path: &str) -> bool {
        self.rows.iter().any(|r| r.is_dir && r.path == path)
    }
    /// Recorre las entradas (DFS) y materializa solo las filas cuyas carpetas ancestro están expandidas.
    fn rebuild(&mut self) {
        let mut rows = Vec::new();
        let mut stack: Vec<&str> = Vec::new();
        // profundidad bajo la que se oculta todo (carpeta colapsada)
        let mut hide: Option<u16> = None;
        for e in &self.entries {
            stack.truncate(e.depth as usize);
            if let Some(h) = hide {
                if e.depth > h {
                    // oculta, pero hay que mantener la pila de nombres coherente
                    stack.push(&e.name);
                    continue;
                }
                hide = None;
            }
            stack.push(&e.name);
            let path = stack.join("/");
            let expanded = e.is_dir && self.expanded.contains(&path);
            if e.is_dir {
                if !expanded {
                    hide = Some(e.depth);
                }
            }
            rows.push(Row { path, name: e.name.clone(), depth: e.depth, is_dir: e.is_dir, expanded });
        }
        self.rows = rows;
    }
}

// ---------------------------------------------------------------------------------------------
// Listado en proceso (carpetas de Windows) y filtro de eventos
// ---------------------------------------------------------------------------------------------

fn walker(path: &Path) -> ignore::Walk {
    ignore::WalkBuilder::new(path)
        .hidden(false)
        .git_ignore(true)
        .git_global(false)
        .require_git(false)
        .sort_by_file_name(|a, b| a.cmp(b))
        .filter_entry(|e| e.file_name() != ".git")
        .build()
}

/// Mismo criterio que el helper (`agm-helper/src/tree.rs`): DFS ordenado, `.gitignore`, sin `.git`, sin seguir symlinks.
pub fn list_local(path: &Path) -> Vec<TreeEntry> {
    let mut v = Vec::new();
    for r in walker(path) {
        let Ok(e) = r else { continue };
        if e.depth() == 0 {
            continue;
        }
        v.push(TreeEntry { is_dir: e.file_type().is_some_and(|t| t.is_dir()), depth: (e.depth() - 1) as u16, name: e.file_name().to_string_lossy().into_owned() });
    }
    v
}

/// Hijos directos de `dir` (profundidad 0 en el resultado), con el mismo filtro y orden que `list_local`.
fn list_children(dir: &Path) -> Vec<TreeEntry> {
    let mut v = Vec::new();
    for r in ignore::WalkBuilder::new(dir)
        .hidden(false)
        .git_ignore(true)
        .git_global(false)
        .require_git(false)
        .max_depth(Some(1))
        .sort_by_file_name(|a, b| a.cmp(b))
        .filter_entry(|e| e.file_name() != ".git")
        .build()
    {
        let Ok(e) = r else { continue };
        if e.depth() == 0 {
            continue;
        }
        v.push(TreeEntry { is_dir: e.file_type().is_some_and(|t| t.is_dir()), depth: 0, name: e.file_name().to_string_lossy().into_owned() });
    }
    v
}

/// Refresco incremental en proceso: vuelve a leer solo los hijos directos de `dir` (carpeta bajo `root`) y
/// reutiliza los tramos de las subcarpetas que ya estaban; solo recorre enteras las carpetas nuevas. `false` si
/// `dir` no está en la lista (hay que relistar todo). El resultado es el mismo que un listado completo, porque
/// `ignore` aplica los `.gitignore` de los ancestros también al recorrer una subcarpeta.
pub fn splice_dir(entries: &mut Vec<TreeEntry>, root: &Path, dir: &Path) -> bool {
    let Ok(rel) = dir.strip_prefix(root) else { return false };
    let comps: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    // tramo [start, end) de los descendientes de `dir` y profundidad de sus hijos
    let (start, end, child_depth) = if comps.is_empty() {
        (0, entries.len(), 0u16)
    } else {
        let mut stack: Vec<&str> = Vec::new();
        let mut at = None;
        for (i, e) in entries.iter().enumerate() {
            stack.truncate(e.depth as usize);
            stack.push(&e.name);
            if e.is_dir && e.depth as usize + 1 == comps.len() && stack.iter().zip(&comps).all(|(a, b)| *a == b) {
                at = Some(i);
                break;
            }
        }
        let Some(i) = at else { return false };
        let d = entries[i].depth;
        let end = entries[i + 1..].iter().position(|e| e.depth <= d).map_or(entries.len(), |k| i + 1 + k);
        (i + 1, end, d + 1)
    };
    // subárboles antiguos por nombre de hijo directo
    let mut old: HashMap<&str, (usize, usize)> = HashMap::new();
    let mut k = start;
    while k < end {
        let e = &entries[k];
        let mut n = k + 1;
        while n < end && entries[n].depth > child_depth {
            n += 1;
        }
        old.insert(&e.name, (k, n));
        k = n;
    }
    let mut out: Vec<TreeEntry> = Vec::with_capacity(end - start);
    for c in list_children(dir) {
        let reuse = old.get(c.name.as_str()).filter(|(k, _)| entries[*k].is_dir == c.is_dir);
        match reuse {
            Some(&(a, b)) => out.extend_from_slice(&entries[a..b]),
            None => {
                let sub = (c.is_dir).then(|| list_local(&dir.join(&c.name)));
                out.push(TreeEntry { depth: child_depth, ..c });
                for mut e in sub.into_iter().flatten() {
                    e.depth += child_depth + 1;
                    out.push(e);
                }
            }
        }
    }
    entries.splice(start..end, out);
    true
}

/// Reglas de ignore para rutas bajo `root` (`.gitignore` de cada ancestro; `.git` siempre ignorado). Equivale al
/// `Filter` del helper; vive aquí porque el árbol de Windows no pasa por el helper.
pub struct Filter {
    root: PathBuf,
    cache: Mutex<HashMap<PathBuf, Option<Gitignore>>>,
}

impl Filter {
    pub fn new(root: &Path) -> Self {
        Self { root: root.to_path_buf(), cache: Mutex::new(HashMap::new()) }
    }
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

// ---------------------------------------------------------------------------------------------
// Helper compartido: uno por distro y sesión de app
// ---------------------------------------------------------------------------------------------

type Spawner = dyn Fn(&str) -> Result<HelperClient<ChildStdin>, HelperError> + Send + Sync;

struct Conn {
    client: Mutex<HelperClient<ChildStdin>>,
    routes: Mutex<HashMap<u32, Sender<Msg>>>,
    dead: std::sync::atomic::AtomicBool,
}

/// Un helper por distro, lanzado perezosamente en la primera pestaña WSL y reutilizado por todas (A4/S18).
/// Un hilo reparte las respuestas por id a quien hizo la petición.
pub struct HelperPool {
    spawn: Box<Spawner>,
    conns: Mutex<HashMap<String, Arc<Conn>>>,
    /// Cuántos helpers se han lanzado (verificación de A4/S18).
    spawned: std::sync::atomic::AtomicUsize,
}

impl HelperPool {
    /// Pool que lanza el helper real con `wsl.exe` (`HelperClient::spawn_wsl`).
    pub fn wsl() -> Arc<Self> {
        Self::with_spawner(Box::new(|d| HelperClient::spawn_wsl(Some(d), "agm")))
    }
    pub fn with_spawner(spawn: Box<Spawner>) -> Arc<Self> {
        Arc::new(Self { spawn, conns: Mutex::new(HashMap::new()), spawned: 0.into() })
    }
    pub fn spawned(&self) -> usize {
        self.spawned.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn conn(&self, distro: &str) -> Result<Arc<Conn>, HelperError> {
        let mut m = self.conns.lock().unwrap();
        if let Some(c) = m.get(distro) {
            if !c.dead.load(std::sync::atomic::Ordering::SeqCst) {
                return Ok(c.clone());
            }
        }
        let mut client = (self.spawn)(distro)?;
        self.spawned.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let rx = std::mem::replace(&mut client.rx, channel().1);
        let conn = Arc::new(Conn { client: Mutex::new(client), routes: Mutex::new(HashMap::new()), dead: false.into() });
        let c2 = conn.clone();
        std::thread::spawn(move || {
            while let Ok(msg) = rx.recv() {
                let id = match &msg {
                    Msg::TreeBatch { id, .. } | Msg::TreeDone { id, .. } | Msg::FsEvent { id, .. } | Msg::Error { id, .. } => *id,
                    _ => continue,
                };
                let routes = c2.routes.lock().unwrap();
                if let Some(tx) = routes.get(&id) {
                    let _ = tx.send(msg);
                }
            }
            // El helper murió: se marca y se avisa a todos los suscriptores (su `Sender` se suelta).
            c2.dead.store(true, std::sync::atomic::Ordering::SeqCst);
            c2.routes.lock().unwrap().clear();
        });
        m.insert(distro.to_string(), conn.clone());
        Ok(conn)
    }
}

impl Conn {
    /// Envía una petición y registra la ruta de sus respuestas ANTES de soltar el cerrojo de rutas, para que
    /// una respuesta rápida no se pierda.
    fn request(&self, tx: &Sender<Msg>, f: impl FnOnce(&mut HelperClient<ChildStdin>) -> std::io::Result<u32>) -> std::io::Result<u32> {
        let mut routes = self.routes.lock().unwrap();
        let id = f(&mut self.client.lock().unwrap())?;
        routes.insert(id, tx.clone());
        Ok(id)
    }
    fn forget(&self, id: u32) {
        self.routes.lock().unwrap().remove(&id);
    }
    fn unwatch(&self, id: u32) {
        self.forget(id);
        let _ = self.client.lock().unwrap().unwatch(id);
    }
}

// ---------------------------------------------------------------------------------------------
// Hilo de árbol
// ---------------------------------------------------------------------------------------------

/// Lo que recibe la UI.
#[derive(Debug, Clone, PartialEq)]
pub enum TreeMsg {
    /// Árbol completo. `refresh` = no es el primero (lo disparó un cambio); `ms` = duración del listado;
    /// `since_event_ms` = desde el primer evento de cambio hasta publicar (solo en refrescos).
    Snapshot { entries: Vec<TreeEntry>, ms: f64, refresh: bool, since_event_ms: f64 },
    Error(String),
}

/// Árbol en marcha. Al soltarlo se detienen el hilo, el `Watch` y el watcher en proceso.
pub struct TreeHandle {
    pub rx: Receiver<TreeMsg>,
    wake: Sender<Msg>,
}

impl Drop for TreeHandle {
    fn drop(&mut self) {
        let _ = self.wake.send(Msg::Unknown { ty: 0 }); // despierta el hilo para que salga
    }
}

/// Pone en marcha el árbol de `root`. `notify` se llama (desde otro hilo) cada vez que hay algo en `rx`.
pub fn spawn_tree(root: Root, pool: Arc<HelperPool>, notify: Arc<dyn Fn() + Send + Sync>) -> TreeHandle {
    let (out_tx, out_rx) = channel();
    let (tx, rx) = channel::<Msg>();
    let tx2 = tx.clone();
    std::thread::spawn(move || {
        let sink = Sink { tx: out_tx, notify };
        match root {
            Root::Local { path } => run_local(&path, tx2, rx, &sink),
            Root::Wsl { distro, path } => run_wsl(&pool, &distro, &path, tx2, rx, &sink),
        }
    });
    TreeHandle { rx: out_rx, wake: tx }
}

struct Sink {
    tx: Sender<TreeMsg>,
    notify: Arc<dyn Fn() + Send + Sync>,
}
impl Sink {
    /// `false` si la UI ya no escucha.
    fn send(&self, m: TreeMsg) -> bool {
        let ok = self.tx.send(m).is_ok();
        if ok {
            (self.notify)();
        }
        ok
    }
}

/// Estado de debounce compartido por ambos orígenes.
struct Debounce {
    first: Option<Instant>,
    last: Instant,
}
impl Debounce {
    fn new() -> Self {
        Self { first: None, last: Instant::now() }
    }
    fn hit(&mut self) {
        let now = Instant::now();
        self.first.get_or_insert(now);
        self.last = now;
    }
    /// Tiempo que falta para relistar; `None` si no hay nada pendiente.
    fn wait(&self) -> Option<Duration> {
        let f = self.first?;
        let due = (self.last + DEBOUNCE).min(f + MAX_WAIT);
        Some(due.saturating_duration_since(Instant::now()))
    }
}

fn is_stop(m: &Msg) -> bool {
    matches!(m, Msg::Unknown { ty: 0 })
}
fn changes_tree(kind: &str) -> bool {
    kind != "modify" && kind != "other"
}

fn run_local(path: &str, tx: Sender<Msg>, rx: Receiver<Msg>, sink: &Sink) {
    let root = PathBuf::from(path);
    if !root.is_dir() {
        sink.send(TreeMsg::Error(format!("carpeta inexistente: {path}")));
        return;
    }
    let filter = Arc::new(Filter::new(&root));
    let (f2, tx3) = (filter.clone(), tx.clone());
    let watcher = notify::recommended_watcher(move |r: notify::Result<notify::Event>| {
        let Ok(ev) = r else { return };
        let kind = match ev.kind {
            EventKind::Create(_) => "create",
            EventKind::Remove(_) => "remove",
            EventKind::Modify(notify::event::ModifyKind::Name(_)) => "rename",
            _ => return, // modify/access: el contenido de un fichero no cambia el árbol
        };
        let mut kind = kind;
        if ev.paths.iter().any(|p| p.file_name().is_some_and(|n| n == ".gitignore")) {
            f2.reset();
            kind = "full"; // cambian las reglas: relistado completo
        }
        let removed = kind == "remove";
        let kept: Vec<String> = ev.paths.iter().filter(|p| !(f2.is_ignored(p, p.is_dir()) || (removed && f2.is_ignored(p, true)))).map(|p| p.to_string_lossy().into_owned()).collect();
        if !kept.is_empty() {
            let _ = tx3.send(Msg::FsEvent { id: 0, event: agm_proto::FsEvent { kind: kind.into(), paths: kept } });
        }
    });
    let mut watcher = match watcher {
        Ok(w) => Some(w),
        Err(e) => {
            sink.send(TreeMsg::Error(format!("sin vigilancia de cambios: {e}")));
            None
        }
    };
    if let Some(w) = watcher.as_mut() {
        if let Err(e) = w.watch(&root, RecursiveMode::Recursive) {
            sink.send(TreeMsg::Error(format!("sin vigilancia de cambios: {e}")));
        }
    }
    let mut last: Option<Vec<TreeEntry>> = None;
    let mut deb = Debounce::new();
    let mut first_event: Option<Instant> = None;
    let mut refresh = false;
    // carpetas cuyo contenido cambió desde el último listado; `full` = relistar todo
    let mut dirty: HashSet<PathBuf> = HashSet::new();
    let mut full = true;
    loop {
        let t0 = Instant::now();
        let mut entries = last.clone().unwrap_or_default();
        if full || dirty.len() > 16 || !dirty.iter().all(|d| splice_dir(&mut entries, &root, d)) {
            entries = list_local(&root);
        }
        full = false;
        dirty.clear();
        let ms = t0.elapsed().as_secs_f64() * 1000.;
        if last.as_ref() != Some(&entries) {
            let since = first_event.map_or(0., |t| t.elapsed().as_secs_f64() * 1000.);
            last = Some(entries.clone());
            if !sink.send(TreeMsg::Snapshot { entries, ms, refresh, since_event_ms: since }) {
                return;
            }
        }
        refresh = true;
        first_event = None;
        deb.first = None;
        // espera de cambios
        loop {
            let m = match deb.wait() {
                None => match rx.recv() {
                    Ok(m) => m,
                    Err(_) => return,
                },
                Some(d) if d.is_zero() => break,
                Some(d) => match rx.recv_timeout(d) {
                    Ok(m) => m,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => break,
                    Err(_) => return,
                },
            };
            if is_stop(&m) {
                return;
            }
            if let Msg::FsEvent { event, .. } = m {
                first_event.get_or_insert_with(Instant::now);
                deb.hit();
                if event.kind == "full" {
                    full = true;
                }
                for p in &event.paths {
                    // el contenido de la carpeta que contiene la ruta cambió (si la ruta es una carpeta borrada, su padre)
                    if let Some(parent) = Path::new(p).parent() {
                        dirty.insert(parent.to_path_buf());
                    }
                }
            }
        }
    }
}

fn run_wsl(pool: &HelperPool, distro: &str, path: &str, tx: Sender<Msg>, rx: Receiver<Msg>, sink: &Sink) {
    let mut announced_err = false;
    'connect: loop {
        let conn = match pool.conn(distro) {
            Ok(c) => c,
            Err(e) => {
                if !announced_err {
                    sink.send(TreeMsg::Error(e.to_string()));
                    announced_err = true;
                }
                // reintento, atento a la parada
                match rx.recv_timeout(RETRY) {
                    Ok(m) if is_stop(&m) => return,
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                    _ => continue 'connect,
                }
            }
        };
        announced_err = false;
        let Ok(mut watch_id) = conn.request(&tx, |c| c.watch(path)) else {
            std::thread::sleep(RETRY);
            continue 'connect;
        };
        let mut list_id: Option<u32>;
        let mut acc: Vec<TreeEntry> = Vec::new();
        let mut last: Option<Vec<TreeEntry>> = None;
        let mut deb = Debounce::new();
        let mut first_event: Option<Instant> = None;
        let mut pending_since: Option<Instant> = None;
        let mut refresh = false;
        let mut need_rewatch = false;
        // primer listado
        match conn.request(&tx, |c| c.list_tree(path, true)) {
            Ok(id) => list_id = Some(id),
            Err(_) => {
                std::thread::sleep(RETRY);
                continue 'connect;
            }
        }
        let started = Instant::now();
        let mut list_started = started;
        loop {
            // ¿toca relistar?
            if list_id.is_none() {
                if let Some(d) = deb.wait() {
                    if d.is_zero() {
                        deb = Debounce::new();
                        pending_since = first_event.take();
                        acc.clear();
                        list_started = Instant::now();
                        if need_rewatch {
                            need_rewatch = false;
                            conn.unwatch(watch_id);
                            match conn.request(&tx, |c| c.watch(path)) {
                                Ok(id) => watch_id = id,
                                Err(_) => continue 'connect,
                            }
                        }
                        match conn.request(&tx, |c| c.list_tree(path, true)) {
                            Ok(id) => list_id = Some(id),
                            Err(_) => continue 'connect,
                        }
                    }
                }
            }
            let m = match (list_id, deb.wait()) {
                (None, Some(d)) if !d.is_zero() => match rx.recv_timeout(d) {
                    Ok(m) => m,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(_) => break,
                },
                (None, Some(_)) => continue,
                _ => match rx.recv() {
                    Ok(m) => m,
                    Err(_) => break,
                },
            };
            if is_stop(&m) {
                conn.unwatch(watch_id);
                if let Some(l) = list_id {
                    conn.forget(l);
                }
                return;
            }
            match m {
                Msg::TreeBatch { id, entries } if Some(id) == list_id => acc.extend(entries),
                Msg::TreeDone { id, .. } if Some(id) == list_id => {
                    conn.forget(id);
                    list_id = None;
                    let entries = std::mem::take(&mut acc);
                    if last.as_ref() != Some(&entries) {
                        let since = pending_since.map_or(0., |t| t.elapsed().as_secs_f64() * 1000.);
                        last = Some(entries.clone());
                        let ms = list_started.elapsed().as_secs_f64() * 1000.;
                        if !sink.send(TreeMsg::Snapshot { entries, ms, refresh, since_event_ms: since }) {
                            conn.unwatch(watch_id);
                            return;
                        }
                    }
                    refresh = true;
                    pending_since = None;
                }
                Msg::FsEvent { id, event } if id == watch_id => {
                    if changes_tree(&event.kind) {
                        first_event.get_or_insert_with(Instant::now);
                        deb.hit();
                        // El helper no re-registra un directorio renombrado (limitación v1): se renueva el Watch.
                        if event.kind == "rename" {
                            need_rewatch = true;
                        }
                    }
                }
                Msg::Error { id, message } if Some(id) == list_id || id == watch_id => {
                    sink.send(TreeMsg::Error(message));
                    if Some(id) == list_id {
                        list_id = None;
                    }
                }
                _ => {}
            }
        }
        // El helper se cayó: se avisa y se reintenta con uno nuevo.
        sink.send(TreeMsg::Error("el helper se desconectó; reintentando…".into()));
        match rx.recv_timeout(RETRY) {
            Ok(m) if is_stop(&m) => return,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn e(depth: u16, is_dir: bool, name: &str) -> TreeEntry {
        TreeEntry { is_dir, depth, name: name.into() }
    }

    fn sample() -> Vec<TreeEntry> {
        vec![e(0, true, "a"), e(1, false, "x.rs"), e(1, true, "b"), e(2, false, "y.rs"), e(0, false, "z.md")]
    }

    #[test]
    fn model_colapsado_solo_muestra_la_raiz() {
        let mut m = TreeModel::default();
        m.set_entries(sample());
        let names: Vec<_> = m.rows().iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["a", "z.md"]);
        assert_eq!(m.len(), 5);
    }

    #[test]
    fn model_expandir_perezoso_y_rutas() {
        let mut m = TreeModel::default();
        m.set_entries(sample());
        assert!(m.toggle("a"));
        let paths: Vec<_> = m.rows().iter().map(|r| r.path.as_str()).collect();
        assert_eq!(paths, ["a", "a/x.rs", "a/b", "z.md"]);
        assert!(m.toggle("a/b"));
        let paths: Vec<_> = m.rows().iter().map(|r| r.path.as_str()).collect();
        assert_eq!(paths, ["a", "a/x.rs", "a/b", "a/b/y.rs", "z.md"]);
        // colapsar el padre oculta los hijos pero recuerda `a/b` expandido
        assert!(m.toggle("a"));
        assert_eq!(m.rows().len(), 2);
        assert!(m.toggle("a"));
        assert_eq!(m.rows().len(), 5);
        // un fichero no se expande
        assert!(!m.toggle("z.md"));
    }

    #[test]
    fn model_conserva_expandido_tras_refresco() {
        let mut m = TreeModel::default();
        m.set_entries(sample());
        m.toggle("a");
        let mut n = sample();
        n.insert(2, e(1, false, "nuevo.rs"));
        m.set_entries(n);
        assert!(m.rows().iter().any(|r| r.path == "a/nuevo.rs"));
        assert!(m.is_expanded("a"));
    }

    #[test]
    fn model_nombres_hostiles() {
        let mut m = TreeModel::default();
        m.set_entries(vec![e(0, true, "$(touch pwn)"), e(1, false, "`id`; rm -rf *"), e(1, true, "a b\"c\\d"), e(2, false, "ñandú #(x)#{y}.rs"), e(0, false, "-rf")]);
        m.toggle("$(touch pwn)");
        m.toggle("$(touch pwn)/a b\"c\\d");
        let paths: Vec<_> = m.rows().iter().map(|r| r.path.clone()).collect();
        assert_eq!(paths, ["$(touch pwn)", "$(touch pwn)/`id`; rm -rf *", "$(touch pwn)/a b\"c\\d", "$(touch pwn)/a b\"c\\d/ñandú #(x)#{y}.rs", "-rf"]);
    }

    #[test]
    fn root_segun_origen() {
        assert_eq!(Root::for_tab("U", "/mnt/c/x", r"C:\x"), Some(Root::Local { path: r"C:\x".into() }));
        assert_eq!(Root::for_tab("U", "/home/a/p", "/home/a/p"), Some(Root::Wsl { distro: "U".into(), path: "/home/a/p".into() }));
        assert_eq!(Root::for_tab("U", "/home/a/p", r"\\wsl.localhost\U\home\a\p"), Some(Root::Wsl { distro: "U".into(), path: "/home/a/p".into() }));
        assert_eq!(Root::for_tab("U", "", ""), None);
        assert_eq!(Root::Local { path: r"C:\x\".into() }.join("a/b c"), r"C:\x\a\b c");
        assert_eq!(Root::Wsl { distro: "U".into(), path: "/h/".into() }.join("a/b"), "/h/a/b");
    }

    fn tmp() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn list_local_respeta_gitignore_y_nombres_hostiles() {
        let d = tmp();
        let p = d.path();
        fs::write(p.join(".gitignore"), "node_modules/\n*.log\n").unwrap();
        fs::create_dir_all(p.join("node_modules/dep")).unwrap();
        fs::write(p.join("node_modules/dep/i.js"), "").unwrap();
        fs::create_dir_all(p.join(".git")).unwrap();
        fs::write(p.join(".git/HEAD"), "").unwrap();
        fs::write(p.join("a.log"), "").unwrap();
        fs::create_dir_all(p.join("src")).unwrap();
        // en Windows `|` no es válido en nombres de fichero
        let hostile: Vec<&str> = ["main.rs", "con espacio.rs", "ñandú.rs", "$(touch pwn).rs", "`id`.rs", "a;b|c&d.rs", "#(x).rs", "q'uote.rs"].into_iter().filter(|n| !(cfg!(windows) && n.contains('|'))).collect();
        for n in &hostile {
            fs::write(p.join("src").join(n), "").unwrap();
        }
        let v = list_local(p);
        let names: Vec<_> = v.iter().map(|e| (e.depth, e.name.as_str())).collect();
        assert!(!names.iter().any(|(_, n)| *n == "node_modules" || *n == "a.log" || *n == ".git" || *n == "i.js"), "{names:?}");
        assert!(names.contains(&(0, ".gitignore")));
        for n in &hostile {
            assert!(names.contains(&(1, *n)), "falta {n}");
        }
        assert!(!p.join("pwn").exists());
    }

    fn collect_snapshot(h: &TreeHandle, refresh: bool) -> (Vec<TreeEntry>, f64, f64) {
        loop {
            match h.rx.recv_timeout(Duration::from_secs(10)).expect("sin snapshot") {
                TreeMsg::Snapshot { entries, ms, refresh: r, since_event_ms } if r == refresh => return (entries, ms, since_event_ms),
                TreeMsg::Snapshot { .. } => {}
                TreeMsg::Error(e) => panic!("{e}"),
            }
        }
    }

    #[test]
    fn splice_equivale_a_relistar() {
        let d = tmp();
        let p = d.path();
        fs::write(p.join(".gitignore"), "target/\n*.log\n").unwrap();
        for dir in ["a/b/c", "a/z", "m", "target/x"] {
            fs::create_dir_all(p.join(dir)).unwrap();
        }
        for f in ["a/1.rs", "a/b/2.rs", "a/b/c/3.rs", "m/4.rs", "top.rs", "target/x/5"] {
            fs::write(p.join(f), "").unwrap();
        }
        let mut v = list_local(p);
        // crear, borrar, crear dir con contenido, fichero ignorado, en varias profundidades
        fs::write(p.join("a/b/nuevo.rs"), "").unwrap();
        fs::remove_file(p.join("a/1.rs")).unwrap();
        fs::create_dir_all(p.join("a/z/n1/n2")).unwrap();
        fs::write(p.join("a/z/n1/n2/ñ $(x).rs"), "").unwrap();
        fs::write(p.join("a/b/c/x.log"), "").unwrap();
        for dir in ["a", "a/b", "a/z", "a/b/c"] {
            assert!(splice_dir(&mut v, p, &p.join(dir)), "{dir}");
        }
        assert_eq!(v, list_local(p));
        fs::remove_dir_all(p.join("a/b")).unwrap();
        assert!(splice_dir(&mut v, p, &p.join("a")));
        assert_eq!(v, list_local(p));
        // carpeta que ya no está en la lista: hay que relistar todo
        assert!(!splice_dir(&mut v, p, &p.join("a/b/c")));
        fs::write(p.join("raiz-nuevo.rs"), "").unwrap();
        fs::create_dir_all(p.join("dir-nuevo/h")).unwrap();
        fs::write(p.join("dir-nuevo/h/i.rs"), "").unwrap();
        fs::remove_file(p.join("top.rs")).unwrap();
        assert!(splice_dir(&mut v, p, p));
        assert_eq!(v, list_local(p));
    }

    #[test]
    fn local_se_refresca_al_crear_y_borrar() {
        let d = tmp();
        fs::create_dir_all(d.path().join("src")).unwrap();
        fs::write(d.path().join("src/a.rs"), "").unwrap();
        fs::write(d.path().join(".gitignore"), "target/\n").unwrap();
        let h = spawn_tree(Root::Local { path: d.path().to_string_lossy().into() }, HelperPool::with_spawner(Box::new(|_| unreachable!())), Arc::new(|| {}));
        let (first, _, _) = collect_snapshot(&h, false);
        assert!(first.iter().any(|e| e.name == "a.rs"));
        std::thread::sleep(Duration::from_millis(300));
        let t = Instant::now();
        fs::write(d.path().join("src/nuevo ñ.rs"), "").unwrap();
        let (v, _, _) = collect_snapshot(&h, true);
        assert!(v.iter().any(|e| e.name == "nuevo ñ.rs"));
        assert!(t.elapsed() < Duration::from_secs(1), "refresco {:?}", t.elapsed());
        // un dir ignorado nuevo no provoca republicación (el siguiente refresco es el del borrado)
        fs::create_dir_all(d.path().join("target/debug")).unwrap();
        fs::write(d.path().join("target/debug/x"), "").unwrap();
        std::thread::sleep(Duration::from_millis(300));
        fs::remove_file(d.path().join("src/nuevo ñ.rs")).unwrap();
        let (v, _, _) = collect_snapshot(&h, true);
        assert!(!v.iter().any(|e| e.name == "nuevo ñ.rs" || e.name == "target"));
        drop(h);
    }

    /// Helper real compilado en target/debug (si existe): árbol WSL por el pool, un solo helper para dos árboles.
    fn helper_bin() -> Option<String> {
        let bin = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/debug/agm-helper");
        std::path::Path::new(bin).exists().then(|| bin.to_string())
    }

    #[test]
    fn wsl_un_helper_para_dos_arboles_y_refresco() {
        let Some(bin) = helper_bin() else { return };
        let d1 = tmp();
        let d2 = tmp();
        fs::write(d1.path().join(".gitignore"), "ign/\n").unwrap();
        fs::create_dir_all(d1.path().join("ign")).unwrap();
        fs::write(d1.path().join("ign/x"), "").unwrap();
        fs::write(d1.path().join("$(touch pwn) `x`.rs"), "").unwrap();
        fs::write(d2.path().join("b.rs"), "").unwrap();
        let pool = HelperPool::with_spawner(Box::new(move |_| HelperClient::spawn_with(&bin, &["--stdio"], "test")));
        let mk = |d: &tempfile::TempDir| spawn_tree(Root::Wsl { distro: "X".into(), path: d.path().to_string_lossy().into() }, pool.clone(), Arc::new(|| {}));
        let (h1, h2) = (mk(&d1), mk(&d2));
        let (v1, _, _) = collect_snapshot(&h1, false);
        let (v2, _, _) = collect_snapshot(&h2, false);
        assert!(v1.iter().any(|e| e.name == "$(touch pwn) `x`.rs") && !v1.iter().any(|e| e.name == "ign" || e.name == "x"));
        assert!(v2.iter().any(|e| e.name == "b.rs"));
        assert_eq!(pool.spawned(), 1);
        std::thread::sleep(Duration::from_millis(300));
        let t = Instant::now();
        fs::write(d2.path().join("nuevo.rs"), "").unwrap();
        let (v, _, _) = collect_snapshot(&h2, true);
        assert!(v.iter().any(|e| e.name == "nuevo.rs"));
        assert!(t.elapsed() < Duration::from_secs(1), "refresco {:?}", t.elapsed());
        fs::remove_file(d2.path().join("nuevo.rs")).unwrap();
        let (v, _, _) = collect_snapshot(&h2, true);
        assert!(!v.iter().any(|e| e.name == "nuevo.rs"));
        drop(h1);
        drop(h2);
        assert_eq!(pool.spawned(), 1);
        assert!(!std::path::Path::new("pwn").exists());
    }

    #[test]
    fn wsl_ruta_inexistente_da_error() {
        let Some(bin) = helper_bin() else { return };
        let pool = HelperPool::with_spawner(Box::new(move |_| HelperClient::spawn_with(&bin, &["--stdio"], "test")));
        let h = spawn_tree(Root::Wsl { distro: "X".into(), path: "/no/existe/agm".into() }, pool, Arc::new(|| {}));
        match h.rx.recv_timeout(Duration::from_secs(5)).unwrap() {
            TreeMsg::Error(m) => assert!(m.contains("inexistente") || m.contains("existe"), "{m}"),
            o => panic!("{o:?}"),
        }
    }
}
