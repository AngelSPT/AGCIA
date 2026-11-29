//! Árbol de archivos de una pestaña (story 13, FR-5). Sin UI.
//!
//! * Carpetas WSL: `ListTree` + `Watch` del helper (un único helper por distro y sesión de app, A4/S18),
//!   compartido entre pestañas por [`HelperPool`].
//! * Carpetas de Windows (`C:\x`, S19): `ignore` + `notify` en proceso, sin helper.
//! En ambos casos el resultado es una lista plana en orden DFS de [`TreeEntry`] que respeta `.gitignore`
//! (excluye `.git`), y un hilo por árbol la republica entera cuando algo cambia (debounce ~40 ms).
//! El expandir/colapsar perezoso lo hace [`TreeModel`]: solo se materializan las filas visibles.
use crate::helper_client::{HelperClient, HelperError};
use agm_git::GitFail;
use agm_proto::{
    GitInfo, HookEvent, Msg, TreeEntry, WriteOk, CODE_CONFLICT, CODE_PERM, FEATURE_AGENTS,
    FEATURE_GIT, FEATURE_READ_FILE, FEATURE_WRITE_FILE,
};
use agm_tree::watch::{TreeWatcher, WatchEvent, MAX_DIRS};
use agm_tree::{is_rules_file, walker};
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
/// Backoff de reconexión al helper (si no arranca o se cae): 0,5 s, 1 s, 2 s… hasta el tope.
const BACKOFF_START: Duration = Duration::from_millis(500);
const BACKOFF_MAX: Duration = Duration::from_secs(8);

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
            return Some(Root::Local {
                path: o.to_string(),
            });
        }
        if cwd.is_empty() {
            return None;
        }
        Some(Root::Wsl {
            distro: distro.to_string(),
            path: cwd.to_string(),
        })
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
            Root::Local { path } => format!(
                "{}\\{}",
                path.trim_end_matches(['\\', '/']),
                rel.replace('/', "\\")
            ),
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
    /// Rutas relativas (con `/`) de TODOS los ficheros, también los de carpetas colapsadas (búsqueda Ctrl+P, story 14).
    pub fn file_paths(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut stack: Vec<&str> = Vec::new();
        for e in &self.entries {
            stack.truncate(e.depth as usize);
            stack.push(&e.name);
            if !e.is_dir {
                out.push(stack.join("/"));
            }
        }
        out
    }
    /// Story 76 (FR-62): de `wanted` (rutas relativas con `/`), las que siguen existiendo en las entradas, también dentro
    /// de carpetas colapsadas. Una sola pasada con pila de nombres (patrón de `file_paths`).
    pub fn paths_present(&self, wanted: &HashSet<String>) -> HashSet<String> {
        let mut out = HashSet::new();
        if wanted.is_empty() {
            return out;
        }
        let mut stack: Vec<&str> = Vec::new();
        for e in &self.entries {
            stack.truncate(e.depth as usize);
            stack.push(&e.name);
            let path = stack.join("/");
            if wanted.contains(&path) {
                out.insert(path);
            }
        }
        out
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
            rows.push(Row {
                path,
                name: e.name.clone(),
                depth: e.depth,
                is_dir: e.is_dir,
                expanded,
            });
        }
        self.rows = rows;
    }
}

// ---------------------------------------------------------------------------------------------
// Listado en proceso (carpetas de Windows) y filtro de eventos
// ---------------------------------------------------------------------------------------------

/// Mismo criterio que el helper (ambos usan `agm_tree::walker`): DFS ordenado, `.gitignore`, sin `.git`, sin seguir symlinks.
pub fn list_local(path: &Path) -> Vec<TreeEntry> {
    let mut v = Vec::new();
    for r in walker(path, true, None) {
        let Ok(e) = r else { continue };
        if e.depth() == 0 {
            continue;
        }
        v.push(TreeEntry {
            is_dir: e.file_type().is_some_and(|t| t.is_dir()),
            depth: (e.depth() - 1) as u16,
            name: e.file_name().to_string_lossy().into_owned(),
        });
    }
    agm_tree::order(&mut v);
    v
}

/// Hijos directos de `dir` (profundidad 0 en el resultado), con el mismo filtro y orden que `list_local`.
fn list_children(dir: &Path) -> Vec<TreeEntry> {
    let mut v = Vec::new();
    for r in walker(dir, true, Some(1)) {
        let Ok(e) = r else { continue };
        if e.depth() == 0 {
            continue;
        }
        v.push(TreeEntry {
            is_dir: e.file_type().is_some_and(|t| t.is_dir()),
            depth: 0,
            name: e.file_name().to_string_lossy().into_owned(),
        });
    }
    agm_tree::order(&mut v);
    v
}

/// Refresco incremental en proceso: vuelve a leer solo los hijos directos de `dir` (carpeta bajo `root`) y
/// reutiliza los tramos de las subcarpetas que ya estaban; solo recorre enteras las carpetas nuevas. `false` si
/// `dir` no está en la lista (hay que relistar todo). El resultado es el mismo que un listado completo, porque
/// `ignore` aplica los `.gitignore` de los ancestros también al recorrer una subcarpeta.
pub fn splice_dir(entries: &mut Vec<TreeEntry>, root: &Path, dir: &Path) -> bool {
    let Ok(rel) = dir.strip_prefix(root) else {
        return false;
    };
    let comps: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    // tramo [start, end) de los descendientes de `dir` y profundidad de sus hijos
    let (start, end, child_depth) = if comps.is_empty() {
        (0, entries.len(), 0u16)
    } else {
        let mut stack: Vec<&str> = Vec::new();
        let mut at = None;
        for (i, e) in entries.iter().enumerate() {
            stack.truncate(e.depth as usize);
            stack.push(&e.name);
            if e.is_dir
                && e.depth as usize + 1 == comps.len()
                && stack.iter().zip(&comps).all(|(a, b)| *a == b)
            {
                at = Some(i);
                break;
            }
        }
        let Some(i) = at else { return false };
        let d = entries[i].depth;
        let end = entries[i + 1..]
            .iter()
            .position(|e| e.depth <= d)
            .map_or(entries.len(), |k| i + 1 + k);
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
        let reuse = old
            .get(c.name.as_str())
            .filter(|(k, _)| entries[*k].is_dir == c.is_dir);
        match reuse {
            Some(&(a, b)) => out.extend_from_slice(&entries[a..b]),
            None => {
                let sub = (c.is_dir).then(|| list_local(&dir.join(&c.name)));
                out.push(TreeEntry {
                    depth: child_depth,
                    ..c
                });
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

// ---------------------------------------------------------------------------------------------
// Helper compartido: uno por distro y sesión de app
// ---------------------------------------------------------------------------------------------

/// `Msg::Unknown { ty }` que el pool envía a los suscriptores cuando su helper murió.
const HELPER_DIED: u8 = 1;

type Spawner = dyn Fn(&str) -> Result<HelperClient<ChildStdin>, HelperError> + Send + Sync;

struct Conn {
    /// Generación (nº de helpers lanzados hasta este, 1-based): identifica al helper que asignó los `seq` de los hooks.
    gen: usize,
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
    spawned: Arc<std::sync::atomic::AtomicUsize>,
    /// Quien recibe los hooks y los cambios de conexión (el driver del panel, story 29).
    hook_sink: Arc<Mutex<Option<HookSink>>>,
}

/// Lo que el pool cuenta de la conexión con el helper a quien escucha los hooks (story 29).
#[derive(Debug, Clone, PartialEq)]
pub enum PoolHook {
    /// Se lanzó un helper nuevo (primera conexión o reconexión): `hooks` = es el receptor del socket; `busy` = otro helper ya lo es (S34).
    Connected { hooks: bool, busy: bool },
    /// Un `HookEvent` del helper y la generación del helper que lo emitió (story 30: un `seq` solo vale en su helper).
    Event(HookEvent, usize),
    /// El helper actual murió (EOF).
    Down,
}
pub type HookSink = Arc<dyn Fn(PoolHook) + Send + Sync>;

impl HelperPool {
    /// Pool que lanza el helper real con `wsl.exe` (`HelperClient::spawn_wsl`).
    pub fn wsl() -> Arc<Self> {
        Self::with_spawner(Box::new(|d| HelperClient::spawn_wsl(Some(d), "agm")))
    }
    pub fn with_spawner(spawn: Box<Spawner>) -> Arc<Self> {
        Arc::new(Self {
            spawn,
            conns: Mutex::new(HashMap::new()),
            spawned: Arc::new(0.into()),
            hook_sink: Arc::new(Mutex::new(None)),
        })
    }
    /// Registra quien recibe los hooks (un solo suscriptor: el driver del panel). Los hooks que lleguen antes se pierden: la
    /// reconciliación (`on_connect`) cubre ese hueco.
    pub fn subscribe_hooks(&self, sink: HookSink) {
        *self.hook_sink.lock().unwrap() = Some(sink);
    }
    /// Asegura el helper de `distro` (lo lanza si hace falta) y dice si es el receptor de hooks. Bloqueante: hilo de fondo.
    pub fn ensure(&self, distro: &str) -> Result<(bool, bool), String> {
        let c = self.conn(distro).map_err(|e| e.to_string())?;
        let g = c.client.lock().unwrap();
        Ok((g.has_hooks(), g.hooks_busy()))
    }
    /// Story 30: entrega la decisión de un `PermissionRequest` SOLO al helper de la generación `gen` (el que asignó ese `seq`). Nunca lanza
    /// un helper nuevo ni usa otro: con un `seq` de otro helper se respondería otra petición. `Ok(true)` = la trama salió hacia el helper
    /// (el helper no confirma: una decisión tardía no tiene efecto); `Ok(false)`/`Err` = no se envió nada.
    pub fn decide(
        &self,
        distro: &str,
        gen: usize,
        seq: u64,
        decision: agm_proto::Decision,
        reason: Option<&str>,
    ) -> Result<bool, String> {
        let c = {
            let m = self.conns.lock().unwrap();
            m.get(distro)
                .cloned()
                .ok_or_else(|| "sin helper".to_string())?
        };
        if c.gen != gen || c.dead.load(std::sync::atomic::Ordering::SeqCst) {
            return Err("el helper que pidió el permiso ya no está".into());
        }
        let r = c.client.lock().unwrap().hook_decide(seq, decision, reason);
        r.map_err(|e| e.to_string())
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
        let gen = self
            .spawned
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        let (hooks, busy) = (client.has_hooks(), client.hooks_busy());
        let rx = std::mem::replace(&mut client.rx, channel().1);
        let conn = Arc::new(Conn {
            gen,
            client: Mutex::new(client),
            routes: Mutex::new(HashMap::new()),
            dead: false.into(),
        });
        let c2 = conn.clone();
        let sink = self.hook_sink.clone();
        let latest = self.spawned.clone();
        std::thread::spawn(move || {
            while let Ok(msg) = rx.recv() {
                if let Msg::HookEvent(ev) = &msg {
                    let f = sink.lock().unwrap().clone();
                    if let Some(f) = f {
                        f(PoolHook::Event(ev.clone(), gen));
                    }
                    continue;
                }
                let id = match &msg {
                    Msg::TreeBatch { id, .. }
                    | Msg::TreeDone { id, .. }
                    | Msg::FsEvent { id, .. }
                    | Msg::Error { id, .. }
                    | Msg::FileData { id, .. }
                    | Msg::WriteOk { id, .. }
                    | Msg::GitInfo { id, .. }
                    | Msg::AgentsData { id, .. }
                    | Msg::FsResult { id, .. }
                    | Msg::UsageData { id, .. }
                    | Msg::UsageProgress { id, .. }
                    | Msg::TmuxState { id, .. }
                    | Msg::StatData { id, .. } => *id,
                    _ => continue,
                };
                let routes = c2.routes.lock().unwrap();
                if let Some(tx) = routes.get(&id) {
                    let _ = tx.send(msg);
                }
            }
            // El helper murió (EOF o error de lectura): se marca y se AVISA explícitamente a cada suscriptor
            // (`Unknown{ty:1}`), porque los hilos de árbol conservan su propio `Sender` y `recv()` nunca fallaría.
            c2.dead.store(true, std::sync::atomic::Ordering::SeqCst);
            for (_, tx) in c2.routes.lock().unwrap().drain() {
                let _ = tx.send(Msg::Unknown { ty: HELPER_DIED });
            }
            // Solo el helper VIGENTE avisa de su caída (uno desplazado por una reconexión ya no cuenta).
            if latest.load(std::sync::atomic::Ordering::SeqCst) == gen {
                let f = sink.lock().unwrap().clone();
                if let Some(f) = f {
                    f(PoolHook::Down);
                }
            }
        });
        m.insert(distro.to_string(), conn.clone());
        drop(m);
        let f = self.hook_sink.lock().unwrap().clone();
        if let Some(f) = f {
            f(PoolHook::Connected { hooks, busy });
        }
        Ok(conn)
    }
}

impl HelperPool {
    /// Lee un fichero de la distro con el helper compartido (story 14; sin `wsl.exe` por lectura: ~ms en vez de
    /// ~190 ms). Bloqueante: llamar desde un hilo de fondo. Devuelve `(datos, truncado, tamaño total)`.
    pub fn read_file(
        &self,
        distro: &str,
        path: &str,
        max: u64,
    ) -> Result<(Vec<u8>, bool, u64), String> {
        self.read_file_code(distro, path, max).map_err(|(_, m)| m)
    }

    /// Como [`read_file`](Self::read_file) pero conserva el `code` del helper (`noent` = la ruta no existe; story 34, O5).
    pub fn read_file_code(
        &self,
        distro: &str,
        path: &str,
        max: u64,
    ) -> Result<(Vec<u8>, bool, u64), (Option<String>, String)> {
        let conn = self.conn(distro).map_err(|e| (None, e.to_string()))?;
        // Un helper anterior a la story 14 no declara `read_file` en su Hello: aviso inmediato, sin esperar.
        {
            let c = conn.client.lock().unwrap();
            if !c.features.iter().any(|f| f == FEATURE_READ_FILE) {
                return Err((None, format!("el helper instalado ({}) es anterior a la story 14 y no lee ficheros: reinstálalo con scripts/install-helper.sh", c.helper_version)));
            }
        }
        let (tx, rx) = channel();
        let id = conn
            .request(&tx, |c| c.read_file(path, max))
            .map_err(|e| (None, e.to_string()))?;
        // Un helper anterior a la 14 descarta el tipo sin responder: tope de espera y aviso claro.
        let r = loop {
            match rx.recv_timeout(Duration::from_secs(10)) {
                Ok(Msg::FileData { truncated, total, data, .. }) => break Ok((data, truncated, total)),
                Ok(Msg::Error { message, code, .. }) => break Err((code, message)),
                Ok(Msg::Unknown { ty }) if ty == HELPER_DIED => break Err((None, "el helper se desconectó".into())),
                Ok(_) => {}
                Err(_) => break Err((None, "el helper no respondió en 10 s (si persiste, reinstálalo con scripts/install-helper.sh)".into())),
            }
        };
        conn.forget(id);
        r
    }
}

impl HelperPool {
    /// Pregunta algo al helper de `distro` si declara `feature` (helper antiguo = `Err(Old)` al instante, sin emitir la
    /// trama: degradación con aviso, nunca bloqueo). Espera como mucho `wait`. Bloqueante: hilo de fondo.
    fn ask(
        &self,
        distro: &str,
        feature: &str,
        wait: Duration,
        send: impl FnOnce(&mut HelperClient<ChildStdin>) -> std::io::Result<u32>,
        mut take: impl FnMut(Msg) -> Option<Result<Vec<u8>, (Option<String>, String)>>,
    ) -> Result<Vec<u8>, Ask> {
        let conn = self.conn(distro).map_err(|e| Ask::Down(e.to_string()))?;
        {
            let c = conn.client.lock().unwrap();
            if !c.features.iter().any(|f| f == feature) {
                return Err(Ask::Old(format!("el helper instalado ({}) no soporta «{feature}»: reinstálalo con scripts/install-helper.sh", c.helper_version)));
            }
        }
        let (tx, rx) = channel();
        let id = conn
            .request(&tx, send)
            .map_err(|e| Ask::Down(e.to_string()))?;
        let end = Instant::now() + wait;
        let r = loop {
            match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(Msg::Unknown { ty }) if ty == HELPER_DIED => {
                    break Err(Ask::Down("el helper se desconectó".into()))
                }
                Ok(Msg::Error { message, code, .. }) => break Err(Ask::Remote(code, message)),
                Ok(m) => {
                    if let Some(r) = take(m) {
                        break r.map_err(|(c, m)| Ask::Remote(c, m));
                    }
                }
                Err(_) => {
                    break Err(Ask::Down(format!(
                        "el helper no respondió en {} s",
                        wait.as_secs()
                    )))
                }
            }
        };
        conn.forget(id);
        r
    }

    /// Estado de git de `root` (ruta Linux dentro de la distro) con el helper compartido (story 27).
    pub fn git_status(&self, distro: &str, root: &str) -> Result<GitInfo, GitFail> {
        let mut info = None;
        let r = self.ask(
            distro,
            FEATURE_GIT,
            Duration::from_secs(5),
            |c| c.git_status(root),
            |m| match m {
                Msg::GitInfo { info: i, .. } => {
                    info = Some(i);
                    Some(Ok(vec![]))
                }
                _ => None,
            },
        );
        match r {
            Ok(_) => info.ok_or_else(|| GitFail::Failed("respuesta vacía".into())),
            Err(Ask::Remote(code, m)) => Err(match code.as_deref() {
                Some("norepo") => GitFail::NoRepo,
                Some("nogit") => GitFail::NoGit,
                Some("timeout") => GitFail::Timeout,
                Some("noroot") => GitFail::BadRoot(m),
                _ => GitFail::Failed(m),
            }),
            Err(Ask::Old(m) | Ask::Down(m)) => Err(GitFail::Failed(m)),
        }
    }

    /// stdout crudo de `claude agents --json` en la distro (story 27); `Err` = comando ausente/fallido/helper antiguo.
    /// El adaptador `claude::parse_agents` lo interpreta.
    pub fn agents_list(&self, distro: &str) -> Result<Vec<u8>, String> {
        self.ask(
            distro,
            FEATURE_AGENTS,
            Duration::from_secs(15),
            |c| c.agents_list(),
            |m| match m {
                Msg::AgentsData { raw, .. } => Some(Ok(raw)),
                _ => None,
            },
        )
        .map_err(|e| match e {
            Ask::Old(m) | Ask::Down(m) | Ask::Remote(_, m) => m,
        })
    }
}

impl HelperPool {
    /// Operación de archivo en WSL por el helper compartido (story 46, S68). Bloqueante: llamar desde un hilo de fondo.
    /// `on_progress` recibe los eventos de progreso (≤ 5/s); `cancel` se vigila cada 100 ms y manda `FS_CANCEL`.
    /// Devuelve siempre un resultado final: si el helper es antiguo (sin `fsops`), no responde o muere, `error` lo dice
    /// (`unsupported` + «reinstala el helper», o `io`) y no se envía ninguna trama desconocida.
    pub fn fs_op(
        &self,
        distro: &str,
        req: &agm_proto::FsOpReq,
        cancel: &std::sync::atomic::AtomicBool,
        mut on_progress: impl FnMut(&agm_proto::FsProgress),
    ) -> agm_proto::FsResult {
        use agm_proto::{FsError, FsResult, FEATURE_FSOPS, FS_IO, FS_UNSUPPORTED};
        let fail = |code: &str, message: String| FsResult {
            done: true,
            error: Some(FsError {
                code: code.into(),
                message,
                conflicts: vec![],
            }),
            ..Default::default()
        };
        let conn = match self.conn(distro) {
            Ok(c) => c,
            Err(e) => return fail(FS_IO, e.to_string()),
        };
        {
            let c = conn.client.lock().unwrap();
            if !c.features.iter().any(|f| f == FEATURE_FSOPS) {
                return fail(FS_UNSUPPORTED, format!("el helper instalado ({}) no soporta operaciones de archivo: reinstálalo con scripts/install-helper.sh", c.helper_version));
            }
        }
        let (tx, rx) = channel();
        let id = match conn.request(&tx, |c| c.fs_op(req)) {
            Ok(id) => id,
            Err(e) => return fail(FS_IO, e.to_string()),
        };
        let mut cancel_sent = false;
        let r = loop {
            if cancel.load(std::sync::atomic::Ordering::Relaxed) && !cancel_sent {
                cancel_sent = true;
                let _ = conn.client.lock().unwrap().fs_cancel(id);
            }
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Msg::FsResult { res, .. }) if res.done => break res,
                Ok(Msg::FsResult { res, .. }) => {
                    if let Some(p) = &res.progress {
                        on_progress(p);
                    }
                }
                Ok(Msg::Unknown { ty }) if ty == HELPER_DIED => break fail(FS_IO, "el helper se desconectó durante la operación: el resultado en disco es desconocido".into()),
                Ok(Msg::Error { message, .. }) => break fail(FS_IO, message),
                Ok(_) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => break fail(FS_IO, "el helper dejó de responder".into()),
            }
        };
        conn.forget(id);
        r
    }
}

/// Fallo de una orden de scrollback de tmux por el helper (story 71).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TmuxFail {
    /// El helper no declara `tmux` (anterior a la story 71): no se envió nada.
    Old(String),
    /// Sin helper, helper muerto o sin respuesta a tiempo.
    Down(String),
    /// El helper respondió `Error` (`invalid`, `timeout`, `notmux`, `failed`, `busy`).
    Remote(Option<String>, String),
}

impl HelperPool {
    /// Story 71 (FR-54, S155): ejecuta `req` con el `tmux` local del helper de `distro` y devuelve la salida de la consulta de
    /// estado (`TMUX_SCROLL_FORMAT`). Un helper sin la feature `tmux` no recibe ninguna trama (`Old`). Bloqueante: hilo de fondo.
    pub fn tmux(&self, distro: &str, req: &agm_proto::TmuxReq) -> Result<String, TmuxFail> {
        let mut out = None;
        let wait = Duration::from_millis(agm_proto::TMUX_TIMEOUT_MS + 1000);
        let r = self.ask(
            distro,
            agm_proto::FEATURE_TMUX,
            wait,
            |c| c.tmux(req),
            |m| match m {
                Msg::TmuxState { st, .. } => {
                    out = Some(st.out);
                    Some(Ok(vec![]))
                }
                _ => None,
            },
        );
        match r {
            Ok(_) => Ok(out.unwrap_or_default()),
            Err(Ask::Old(m)) => Err(TmuxFail::Old(m)),
            Err(Ask::Down(m)) => Err(TmuxFail::Down(m)),
            Err(Ask::Remote(c, m)) => Err(TmuxFail::Remote(c, m)),
        }
    }
}

impl HelperPool {
    /// Story 81 (v1.5, FR-65, S192): existencia/tipo (`StatItem::k`, mismo orden) de hasta 64 rutas POSIX absolutas de `distro` por
    /// el helper. Sin la feature `stat` = `Old` (no se envió nada: el llamante usa `READ_FILE{max: 0}`). Bloqueante: hilo de fondo.
    pub fn stat(
        &self,
        distro: &str,
        paths: &[String],
    ) -> Result<Vec<agm_proto::StatItem>, TmuxFail> {
        let mut items = None;
        let wait = Duration::from_millis(agm_proto::STAT_TIMEOUT_MS + 1000);
        let r = self.ask(
            distro,
            agm_proto::FEATURE_STAT,
            wait,
            |c| c.stat(paths),
            |m| match m {
                Msg::StatData { data, .. } => {
                    items = Some(data.items);
                    Some(Ok(vec![]))
                }
                _ => None,
            },
        );
        match r {
            Ok(_) => match items {
                Some(i) if i.len() == paths.len() => Ok(i),
                _ => Err(TmuxFail::Remote(
                    None,
                    "STAT_DATA con un número de elementos distinto al pedido".into(),
                )),
            },
            Err(Ask::Old(m)) => Err(TmuxFail::Old(m)),
            Err(Ask::Down(m)) => Err(TmuxFail::Down(m)),
            Err(Ask::Remote(c, m)) => Err(TmuxFail::Remote(c, m)),
        }
    }

    /// Story 81 (S193): `(pane_current_path, $HOME)` del panel activo de la sesión por el `tmux` local del helper. Un helper con
    /// `tmux` pero sin `Cwd` responde `ERROR invalid` (`Remote(Some("invalid"), _)`): el llamante degrada a la raíz del proyecto.
    pub fn cwd(
        &self,
        distro: &str,
        socket: &str,
        session: &str,
    ) -> Result<(String, String), TmuxFail> {
        let req = agm_proto::TmuxReq {
            socket: socket.into(),
            session: session.into(),
            op: agm_proto::TmuxOp::Cwd,
        };
        let out = self.tmux(distro, &req)?;
        agm_proto::parse_tmux_cwd(&out).ok_or_else(|| {
            TmuxFail::Remote(None, "pane_current_path no es una ruta absoluta".into())
        })
    }
}

/// Fallo de una petición de uso (story 64).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsageFail {
    /// `cancelled`: el panel se cerró o cambió de rango (cierre normal, no es un error).
    Cancelled,
    /// El helper instalado no declara `usage`: «reinstálalo con scripts/install-helper.sh».
    Old(String),
    /// Sin helper, helper muerto, sin respuesta o error del helper.
    Failed(String),
}

impl HelperPool {
    /// Métricas de uso de IA de la distro (story 63/64). Bloqueante: llamar desde un hilo de fondo. `on_progress` recibe el
    /// avance de la indexación (≤ 5/s); `cancel` se vigila cada 100 ms y manda `USAGE_CANCEL` (la petición termina con
    /// `UsageFail::Cancelled`). Un helper sin la feature `usage` no recibe ninguna trama (`Old`).
    pub fn usage(
        &self,
        distro: &str,
        req: &agm_proto::UsageReq,
        cancel: &std::sync::atomic::AtomicBool,
        mut on_progress: impl FnMut(&agm_proto::UsageProgress),
    ) -> Result<agm_proto::UsageData, UsageFail> {
        let conn = self
            .conn(distro)
            .map_err(|e| UsageFail::Failed(e.to_string()))?;
        {
            let c = conn.client.lock().unwrap();
            if !c.has_usage() {
                return Err(UsageFail::Old(format!("el helper instalado ({}) es antiguo y no calcula el uso de IA: reinstálalo con scripts/install-helper.sh", c.helper_version)));
            }
        }
        let (tx, rx) = channel();
        let id = conn
            .request(&tx, |c| c.usage(req))
            .map_err(|e| UsageFail::Failed(e.to_string()))?;
        let mut cancel_sent = false;
        let r = loop {
            if cancel.load(std::sync::atomic::Ordering::Relaxed) && !cancel_sent {
                cancel_sent = true;
                let _ = conn.client.lock().unwrap().usage_cancel(id);
            }
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Msg::UsageData { data, .. }) => break Ok(*data),
                Ok(Msg::UsageProgress { p, .. }) => on_progress(&p),
                Ok(Msg::Error { code, message, .. }) => {
                    break Err(if code.as_deref() == Some("cancelled") {
                        UsageFail::Cancelled
                    } else {
                        UsageFail::Failed(message)
                    })
                }
                Ok(Msg::Unknown { ty }) if ty == HELPER_DIED => {
                    break Err(UsageFail::Failed("el helper se desconectó".into()))
                }
                Ok(_) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => break Err(UsageFail::Failed("el helper dejó de responder".into())),
            }
        };
        conn.forget(id);
        r
    }
}

/// Fallo de `WRITE_FILE` (story 33).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteFail {
    /// El fichero cambió, apareció o desapareció desde que se leyó: no se escribió nada.
    Conflict(String),
    /// Sin permiso (solo lectura, directorio no escribible...).
    Perm(String),
    /// Otro fallo; si la conexión se cayó a mitad, el resultado en disco es desconocido (el documento sigue sucio).
    Io(String),
}

impl HelperPool {
    /// Escribe `data` en `path` (ruta Linux) con el helper compartido, de forma atómica (story 33; architecture §8.3).
    /// `expect_sha256` = hash del contenido leído (`None` = el fichero no debe existir). Devuelve el tamaño y hash que
    /// quedaron en disco. Bloqueante: llamar desde un hilo de fondo. Sin `write_file` en el helper = `Io` con aviso.
    pub fn write_file(
        &self,
        distro: &str,
        path: &str,
        expect_sha256: Option<&str>,
        create: bool,
        data: &[u8],
    ) -> Result<WriteOk, WriteFail> {
        let mut ok = None;
        let r = self.ask(
            distro,
            FEATURE_WRITE_FILE,
            Duration::from_secs(30),
            |c| c.write_file(path, expect_sha256, create, data),
            |m| match m {
                Msg::WriteOk { ok: o, .. } => {
                    ok = Some(o);
                    Some(Ok(vec![]))
                }
                _ => None,
            },
        );
        match r {
            Ok(_) => ok.ok_or_else(|| WriteFail::Io("respuesta vacía del helper".into())),
            Err(Ask::Remote(code, m)) => Err(match code.as_deref() {
                Some(CODE_CONFLICT) => WriteFail::Conflict(m),
                Some(CODE_PERM) => WriteFail::Perm(m),
                _ => WriteFail::Io(m),
            }),
            Err(Ask::Old(m) | Ask::Down(m)) => Err(WriteFail::Io(m)),
        }
    }
}

/// Fallo de una consulta al helper.
enum Ask {
    /// El helper no declara la feature.
    Old(String),
    /// Sin conexión, muerto o sin respuesta a tiempo.
    Down(String),
    /// El helper respondió `Error` (código opcional, mensaje).
    Remote(Option<String>, String),
}

impl Conn {
    /// Envía una petición y registra la ruta de sus respuestas ANTES de soltar el cerrojo de rutas, para que
    /// una respuesta rápida no se pierda.
    fn request(
        &self,
        tx: &Sender<Msg>,
        f: impl FnOnce(&mut HelperClient<ChildStdin>) -> std::io::Result<u32>,
    ) -> std::io::Result<u32> {
        let mut routes = self.routes.lock().unwrap();
        let r = f(&mut self.client.lock().unwrap());
        let id = match r {
            Ok(id) => id,
            Err(e) => {
                drop(routes);
                self.kill(); // la tubería falló: no se reutiliza esta conexión
                return Err(e);
            }
        };
        routes.insert(id, tx.clone());
        Ok(id)
    }
    /// Marca la conexión como muerta, suelta sus rutas (sin avisar: quien llama ya lo sabe) y mata el proceso.
    fn kill(&self) {
        self.dead.store(true, std::sync::atomic::Ordering::SeqCst);
        self.routes.lock().unwrap().clear();
        self.client.lock().unwrap().shutdown();
    }
    fn is_dead(&self) -> bool {
        self.dead.load(std::sync::atomic::Ordering::SeqCst)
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
    Snapshot {
        entries: Vec<TreeEntry>,
        ms: f64,
        refresh: bool,
        since_event_ms: f64,
    },
    Error(String),
    /// Aviso no fatal (p. ej. más de 8000 directorios: solo se vigila el primer nivel).
    Warn(String),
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
pub fn spawn_tree(
    root: Root,
    pool: Arc<HelperPool>,
    notify: Arc<dyn Fn() + Send + Sync>,
) -> TreeHandle {
    spawn_tree_with(root, pool, notify, None)
}

/// Como [`spawn_tree`], y `on_fs` se llama (desde otro hilo, barato: un envío por canal) por cada evento de cambio
/// del sistema de ficheros, también los `modify` que no cambian el árbol: es la señal del monitor de git (story 27).
pub fn spawn_tree_with(
    root: Root,
    pool: Arc<HelperPool>,
    notify: Arc<dyn Fn() + Send + Sync>,
    on_fs: Option<Arc<dyn Fn() + Send + Sync>>,
) -> TreeHandle {
    spawn_tree_full(root, pool, notify, on_fs, None)
}

/// Rutas de un evento del sistema de ficheros (las del `FsEvent`/`WatchEvent`; en el modo degradado de Windows,
/// la raíz con `kind = full`). Barato y sin bloquear: la story 32 lo usa para releer `PROJECT-STATE.md` (S39).
pub type OnPaths = Arc<dyn Fn(&[String]) + Send + Sync>;

/// Como [`spawn_tree_with`] y además `on_paths` recibe las rutas de cada evento (sin tramas nuevas ni watches nuevos).
pub fn spawn_tree_full(
    root: Root,
    pool: Arc<HelperPool>,
    notify: Arc<dyn Fn() + Send + Sync>,
    on_fs: Option<Arc<dyn Fn() + Send + Sync>>,
    on_paths: Option<OnPaths>,
) -> TreeHandle {
    let (out_tx, out_rx) = channel();
    let (tx, rx) = channel::<Msg>();
    let tx2 = tx.clone();
    std::thread::spawn(move || {
        let sink = Sink {
            tx: out_tx,
            notify,
            on_fs,
            on_paths,
        };
        match root {
            Root::Local { path } => run_local(&path, tx2, rx, &sink),
            Root::Wsl { distro, path } => run_wsl(&pool, &distro, &path, tx2, rx, &sink),
        }
    });
    TreeHandle {
        rx: out_rx,
        wake: tx,
    }
}

struct Sink {
    tx: Sender<TreeMsg>,
    notify: Arc<dyn Fn() + Send + Sync>,
    on_fs: Option<Arc<dyn Fn() + Send + Sync>>,
    on_paths: Option<OnPaths>,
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
        Self {
            first: None,
            last: Instant::now(),
        }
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
/// ¿Este evento del helper cambia el árbol? `modify` de un fichero no; pero cualquier evento sobre un fichero de
/// reglas (`.gitignore`, `.git/info/exclude`) sí: cambia qué se ve.
fn changes_tree(kind: &str, paths: &[String]) -> bool {
    (kind != "modify" && kind != "other") || paths.iter().any(|p| is_rules_file(Path::new(p)))
}

/// Espera `d` atenta a la parada, descartando todo lo demás (mensajes viejos de una conexión muerta; los ids del
/// helper nuevo vuelven a empezar y no deben mezclarse). `true` = hay que terminar.
fn pause(rx: &Receiver<Msg>, d: Duration) -> bool {
    let end = Instant::now() + d;
    loop {
        match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok(m) if is_stop(&m) => return true,
            Ok(_) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => break,
            Err(_) => return true,
        }
    }
    while let Ok(m) = rx.try_recv() {
        if is_stop(&m) {
            return true;
        }
    }
    false
}

#[allow(unused_assignments, unused_variables)] // `watcher` solo mantiene vivo el vigilante (se suelta al salir)
fn run_local(path: &str, tx: Sender<Msg>, rx: Receiver<Msg>, sink: &Sink) {
    let root = PathBuf::from(path);
    if !root.is_dir() {
        sink.send(TreeMsg::Error(format!("carpeta inexistente: {path}")));
        return;
    }
    // Vigilancia por directorio no ignorado (story 35): ver `agm_tree::watch`.
    let start_watch = |sink: &Sink| -> Option<TreeWatcher> {
        let (tx3, on_fs, on_paths) = (tx.clone(), sink.on_fs.clone(), sink.on_paths.clone());
        let on_event = Arc::new(move |e: WatchEvent| {
            // Señal para git: cualquier cambio real (no `access`) fuera de lo ignorado, o en `.git/HEAD|index`.
            if let Some(f) = &on_fs {
                f();
            }
            if let Some(f) = &on_paths {
                let ps: Vec<String> = e
                    .paths
                    .iter()
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect();
                f(&ps);
            }
            // Cualquier evento sobre un fichero de reglas cambia qué se ve (relistado completo); `modify`/`access`
            // de un fichero no cambian el árbol.
            if e.git_only {
                return; // `.git/HEAD|index`: solo señal para git, no cambia el árbol
            }
            let kind = if e.rules || e.kind == "full" {
                "full"
            } else if matches!(e.kind, "create" | "remove" | "rename") {
                e.kind
            } else {
                return;
            };
            let paths = e
                .paths
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            let _ = tx3.send(Msg::FsEvent {
                id: 0,
                event: agm_proto::FsEvent {
                    kind: kind.into(),
                    paths,
                },
            });
        });
        let (wtx, wnotify) = (sink.tx.clone(), sink.notify.clone());
        let on_warn = Arc::new(move |m: String| {
            if wtx.send(TreeMsg::Warn(m)).is_ok() {
                wnotify();
            }
        });
        match TreeWatcher::start(&root, MAX_DIRS, on_event, on_warn) {
            Ok(w) => Some(w),
            Err(e) => {
                sink.send(TreeMsg::Error(format!("sin vigilancia de cambios: {e}")));
                None
            }
        }
    };
    let mut watcher = start_watch(sink);
    let mut last: Option<Vec<TreeEntry>> = None;
    let mut deb = Debounce::new();
    let mut first_event: Option<Instant> = None;
    let mut refresh = false;
    // carpetas cuyo contenido cambió desde el último listado; `full` = relistar todo
    let mut dirty: HashSet<PathBuf> = HashSet::new();
    let mut full = true;
    let mut missing = false;
    loop {
        // Raíz borrada: el mismo aviso que en WSL; se vuelve a mirar cada segundo por si reaparece.
        if !root.is_dir() {
            if !missing {
                missing = true;
                if !sink.send(TreeMsg::Error(format!("carpeta inexistente: {path}"))) {
                    return;
                }
            }
            match rx.recv_timeout(Duration::from_secs(1)) {
                Ok(m) if is_stop(&m) => return,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                _ => continue,
            }
        }
        if missing {
            missing = false;
            full = true;
            last = None;
            watcher = start_watch(sink);
        }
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
            if !sink.send(TreeMsg::Snapshot {
                entries,
                ms,
                refresh,
                since_event_ms: since,
            }) {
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

fn run_wsl(
    pool: &HelperPool,
    distro: &str,
    path: &str,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    sink: &Sink,
) {
    let mut announced_err = false;
    let mut backoff = BACKOFF_START;
    'connect: loop {
        let conn = match pool.conn(distro) {
            Ok(c) => c,
            Err(e) => {
                if !announced_err {
                    sink.send(TreeMsg::Error(e.to_string()));
                    announced_err = true;
                }
                if pause(&rx, backoff) {
                    return;
                }
                backoff = (backoff * 2).min(BACKOFF_MAX);
                continue 'connect;
            }
        };
        announced_err = false;
        // Una petición fallida = tubería rota: `request` ya marcó la conexión como muerta; se reintenta con backoff.
        let Ok(mut watch_id) = conn.request(&tx, |c| c.watch(path)) else {
            if pause(&rx, backoff) {
                return;
            }
            backoff = (backoff * 2).min(BACKOFF_MAX);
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
                if pause(&rx, backoff) {
                    return;
                }
                backoff = (backoff * 2).min(BACKOFF_MAX);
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
                                Err(_) => break,
                            }
                        }
                        match conn.request(&tx, |c| c.list_tree(path, true)) {
                            Ok(id) => list_id = Some(id),
                            Err(_) => break,
                        }
                    }
                }
            }
            let m = match (list_id, deb.wait()) {
                (None, Some(d)) if !d.is_zero() => match rx.recv_timeout(d) {
                    Ok(m) => m,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(_) => return,
                },
                (None, Some(_)) => continue,
                _ => match rx.recv() {
                    Ok(m) => m,
                    Err(_) => return,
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
                // El pool avisa de la muerte del helper; un aviso rezagado de una conexión anterior se ignora.
                Msg::Unknown { ty: HELPER_DIED } => {
                    if conn.is_dead() {
                        break;
                    }
                }
                Msg::TreeBatch { id, entries } if Some(id) == list_id => acc.extend(entries),
                Msg::TreeDone { id, .. } if Some(id) == list_id => {
                    conn.forget(id);
                    list_id = None;
                    backoff = BACKOFF_START; // la conexión funciona
                    let mut entries = std::mem::take(&mut acc);
                    agm_tree::order(&mut entries); // FR-33: defensivo, un helper antiguo ordena distinto
                    if last.as_ref() != Some(&entries) {
                        let since = pending_since.map_or(0., |t| t.elapsed().as_secs_f64() * 1000.);
                        last = Some(entries.clone());
                        let ms = list_started.elapsed().as_secs_f64() * 1000.;
                        if !sink.send(TreeMsg::Snapshot {
                            entries,
                            ms,
                            refresh,
                            since_event_ms: since,
                        }) {
                            conn.unwatch(watch_id);
                            return;
                        }
                    }
                    refresh = true;
                    pending_since = None;
                }
                Msg::FsEvent { id, event } if id == watch_id => {
                    if let Some(f) = &sink.on_fs {
                        f();
                    }
                    if let Some(f) = &sink.on_paths {
                        f(&event.paths);
                    }
                    if changes_tree(&event.kind, &event.paths) {
                        first_event.get_or_insert_with(Instant::now);
                        deb.hit();
                        // El helper no re-registra un directorio renombrado (limitación v1) y, si cambian las
                        // reglas, el conjunto de carpetas vigiladas cambia: se renueva el Watch.
                        if event.kind == "rename"
                            || event.paths.iter().any(|p| is_rules_file(Path::new(p)))
                        {
                            need_rewatch = true;
                        }
                    }
                }
                Msg::Error { id, message, .. } if Some(id) == list_id || id == watch_id => {
                    sink.send(TreeMsg::Error(message));
                    if Some(id) == list_id {
                        list_id = None;
                    }
                }
                _ => {}
            }
        }
        // El helper se cayó (EOF, `kill -9`, reinicio de WSL): aviso y relanzado con backoff; al volver se hace
        // otra vez `Watch` + `ListTree`. El pool no reutiliza la conexión muerta.
        conn.kill();
        sink.send(TreeMsg::Error(
            "el helper se desconectó; reintentando…".into(),
        ));
        if pause(&rx, backoff) {
            return;
        }
        backoff = (backoff * 2).min(BACKOFF_MAX);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn e(depth: u16, is_dir: bool, name: &str) -> TreeEntry {
        TreeEntry {
            is_dir,
            depth,
            name: name.into(),
        }
    }

    fn sample() -> Vec<TreeEntry> {
        vec![
            e(0, true, "a"),
            e(1, false, "x.rs"),
            e(1, true, "b"),
            e(2, false, "y.rs"),
            e(0, false, "z.md"),
        ]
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
        m.set_entries(vec![
            e(0, true, "$(touch pwn)"),
            e(1, false, "`id`; rm -rf *"),
            e(1, true, "a b\"c\\d"),
            e(2, false, "ñandú #(x)#{y}.rs"),
            e(0, false, "-rf"),
        ]);
        m.toggle("$(touch pwn)");
        m.toggle("$(touch pwn)/a b\"c\\d");
        let paths: Vec<_> = m.rows().iter().map(|r| r.path.clone()).collect();
        assert_eq!(
            paths,
            [
                "$(touch pwn)",
                "$(touch pwn)/`id`; rm -rf *",
                "$(touch pwn)/a b\"c\\d",
                "$(touch pwn)/a b\"c\\d/ñandú #(x)#{y}.rs",
                "-rf"
            ]
        );
    }

    #[test]
    fn root_segun_origen() {
        assert_eq!(
            Root::for_tab("U", "/mnt/c/x", r"C:\x"),
            Some(Root::Local {
                path: r"C:\x".into()
            })
        );
        assert_eq!(
            Root::for_tab("U", "/home/a/p", "/home/a/p"),
            Some(Root::Wsl {
                distro: "U".into(),
                path: "/home/a/p".into()
            })
        );
        assert_eq!(
            Root::for_tab("U", "/home/a/p", r"\\wsl.localhost\U\home\a\p"),
            Some(Root::Wsl {
                distro: "U".into(),
                path: "/home/a/p".into()
            })
        );
        assert_eq!(Root::for_tab("U", "", ""), None);
        assert_eq!(
            Root::Local {
                path: r"C:\x\".into()
            }
            .join("a/b c"),
            r"C:\x\a\b c"
        );
        assert_eq!(
            Root::Wsl {
                distro: "U".into(),
                path: "/h/".into()
            }
            .join("a/b"),
            "/h/a/b"
        );
    }

    fn tmp() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn paths_present_incluye_ocultas_y_descarta_inexistentes() {
        let mut m = TreeModel::default();
        let e = |d: u16, dir: bool, n: &str| TreeEntry {
            is_dir: dir,
            depth: d,
            name: n.into(),
        };
        m.set_entries(vec![
            e(0, true, "a"),
            e(1, true, "b"),
            e(2, false, "x.rs"),
            e(0, false, "z.md"),
        ]);
        let want: HashSet<String> = ["a/b/x.rs", "z.md", "a", "gone.rs", "a/x.rs", "b"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let mut got: Vec<_> = m.paths_present(&want).into_iter().collect();
        got.sort();
        assert_eq!(got, ["a", "a/b/x.rs", "z.md"]);
        assert!(m.paths_present(&HashSet::new()).is_empty());
    }

    #[test]
    fn file_paths_incluye_carpetas_colapsadas() {
        let mut m = TreeModel::default();
        let e = |d: u16, dir: bool, n: &str| TreeEntry {
            is_dir: dir,
            depth: d,
            name: n.into(),
        };
        m.set_entries(vec![
            e(0, true, "a"),
            e(1, true, "b"),
            e(2, false, "x.rs"),
            e(1, false, "y.rs"),
            e(0, false, "z.md"),
        ]);
        assert_eq!(m.rows().len(), 2); // `a` colapsada + `z.md`
        assert_eq!(m.file_paths(), vec!["a/b/x.rs", "a/y.rs", "z.md"]);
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
        let hostile: Vec<&str> = [
            "main.rs",
            "con espacio.rs",
            "ñandú.rs",
            "$(touch pwn).rs",
            "`id`.rs",
            "a;b|c&d.rs",
            "#(x).rs",
            "q'uote.rs",
        ]
        .into_iter()
        .filter(|n| !(cfg!(windows) && n.contains('|')))
        .collect();
        for n in &hostile {
            fs::write(p.join("src").join(n), "").unwrap();
        }
        let v = list_local(p);
        let names: Vec<_> = v.iter().map(|e| (e.depth, e.name.as_str())).collect();
        assert!(
            !names.iter().any(|(_, n)| *n == "node_modules"
                || *n == "a.log"
                || *n == ".git"
                || *n == "i.js"),
            "{names:?}"
        );
        assert!(names.contains(&(0, ".gitignore")));
        for n in &hostile {
            assert!(names.contains(&(1, *n)), "falta {n}");
        }
        assert!(!p.join("pwn").exists());
    }

    fn collect_snapshot(h: &TreeHandle, refresh: bool) -> (Vec<TreeEntry>, f64, f64) {
        loop {
            match h
                .rx
                .recv_timeout(Duration::from_secs(10))
                .expect("sin snapshot")
            {
                TreeMsg::Snapshot {
                    entries,
                    ms,
                    refresh: r,
                    since_event_ms,
                } if r == refresh => return (entries, ms, since_event_ms),
                TreeMsg::Snapshot { .. } | TreeMsg::Warn(_) => {}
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
        for f in [
            "a/1.rs",
            "a/b/2.rs",
            "a/b/c/3.rs",
            "m/4.rs",
            "top.rs",
            "target/x/5",
        ] {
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
        let h = spawn_tree(
            Root::Local {
                path: d.path().to_string_lossy().into(),
            },
            HelperPool::with_spawner(Box::new(|_| unreachable!())),
            Arc::new(|| {}),
        );
        let (first, _, _) = collect_snapshot(&h, false);
        assert!(first.iter().any(|e| e.name == "a.rs"));
        std::thread::sleep(Duration::from_millis(300));
        let t = Instant::now();
        fs::write(d.path().join("src/nuevo ñ.rs"), "").unwrap();
        let (v, _, _) = collect_snapshot(&h, true);
        assert!(v.iter().any(|e| e.name == "nuevo ñ.rs"));
        assert!(
            t.elapsed() < Duration::from_secs(1),
            "refresco {:?}",
            t.elapsed()
        );
        // un dir ignorado nuevo no provoca republicación (el siguiente refresco es el del borrado)
        fs::create_dir_all(d.path().join("target/debug")).unwrap();
        fs::write(d.path().join("target/debug/x"), "").unwrap();
        std::thread::sleep(Duration::from_millis(300));
        fs::remove_file(d.path().join("src/nuevo ñ.rs")).unwrap();
        let (v, _, _) = collect_snapshot(&h, true);
        assert!(!v
            .iter()
            .any(|e| e.name == "nuevo ñ.rs" || e.name == "target"));
        drop(h);
    }

    /// Helper real de target/debug. Si falta se COMPILA aquí (nunca se salta en silencio; si no compila, el test
    /// falla). En Windows no hay binario Linux local: esos tests salen como `ignored` en el resumen de cargo y
    /// `windows_wsl_*` cubre el helper instalado vía `wsl.exe`.
    fn helper_bin() -> Option<String> {
        let bin = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/debug/agm-helper");
        if !std::path::Path::new(bin).exists() {
            let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
            let st = std::process::Command::new(cargo)
                .args(["build", "-p", "agm-helper"])
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .status();
            assert!(
                st.is_ok_and(|s| s.success()) && std::path::Path::new(bin).exists(),
                "no se pudo compilar agm-helper para los tests"
            );
        }
        Some(bin.to_string())
    }

    fn append(p: &Path, s: &str) {
        use std::io::Write;
        std::fs::OpenOptions::new()
            .append(true)
            .open(p)
            .unwrap()
            .write_all(s.as_bytes())
            .unwrap();
    }

    /// Espera un snapshot (de cualquier tipo) que cumpla `ok`; los `Error` se ignoran salvo `fail_on_error`.
    fn wait_snapshot(
        h: &TreeHandle,
        secs: u64,
        ok: impl Fn(&[TreeEntry]) -> bool,
    ) -> Option<Vec<TreeEntry>> {
        let end = Instant::now() + Duration::from_secs(secs);
        while let Some(left) = end.checked_duration_since(Instant::now()) {
            match h.rx.recv_timeout(left) {
                Ok(TreeMsg::Snapshot { entries, .. }) if ok(&entries) => return Some(entries),
                Ok(_) => {}
                Err(_) => break,
            }
        }
        None
    }

    fn gitignore_en_sitio(root: Root, dir: &Path) {
        fs::write(dir.join(".gitignore"), "otro/\n").unwrap();
        fs::create_dir_all(dir.join("dir")).unwrap();
        fs::write(dir.join("dir/f.rs"), "").unwrap();
        fs::create_dir_all(dir.join("otro")).unwrap();
        fs::write(dir.join("otro/g.rs"), "").unwrap();
        let pool = match &root {
            Root::Local { .. } => HelperPool::with_spawner(Box::new(|_| unreachable!())),
            Root::Wsl { .. } => {
                let Some(bin) = helper_bin() else { return };
                HelperPool::with_spawner(Box::new(move |_| {
                    HelperClient::spawn_isolated(&bin, "test")
                }))
            }
        };
        let h = spawn_tree(root, pool, Arc::new(|| {}));
        let first = wait_snapshot(&h, 10, |_| true).expect("sin snapshot");
        assert!(first.iter().any(|e| e.name == "dir") && !first.iter().any(|e| e.name == "otro"));
        std::thread::sleep(Duration::from_millis(400));
        // `echo 'dir/' >> .gitignore`: escritura en sitio (modify), sin rename ni create
        append(&dir.join(".gitignore"), "dir/\n");
        let v = wait_snapshot(&h, 5, |v| {
            !v.iter().any(|e| e.name == "dir" || e.name == "f.rs")
        })
        .expect("`.gitignore` modificado en sitio no se reflejó");
        assert!(v.iter().any(|e| e.name == ".gitignore"));
        // y al revés: quitar la regla vuelve a mostrar la carpeta (reescritura en sitio)
        fs::write(dir.join(".gitignore"), "otro/\n").unwrap();
        wait_snapshot(&h, 5, |v| v.iter().any(|e| e.name == "f.rs"))
            .expect("quitar la regla no se reflejó");
    }

    #[test]
    fn local_gitignore_modificado_en_sitio_se_refleja() {
        let d = tmp();
        gitignore_en_sitio(
            Root::Local {
                path: d.path().to_string_lossy().into(),
            },
            d.path(),
        );
    }

    #[test]
    #[cfg_attr(windows, ignore = "helper Linux local: en Windows ver windows_wsl_*")]
    fn wsl_gitignore_modificado_en_sitio_se_refleja() {
        let d = tmp();
        gitignore_en_sitio(
            Root::Wsl {
                distro: "X".into(),
                path: d.path().to_string_lossy().into(),
            },
            d.path(),
        );
    }

    #[test]
    #[cfg_attr(windows, ignore = "helper Linux local: en Windows ver windows_wsl_*")]
    fn wsl_git_info_exclude_en_sitio_se_refleja() {
        let Some(bin) = helper_bin() else { return };
        let d = tmp();
        let p = d.path();
        fs::create_dir_all(p.join(".git/info")).unwrap();
        fs::write(p.join(".git/info/exclude"), "# nada\n").unwrap();
        fs::create_dir_all(p.join("dir")).unwrap();
        fs::write(p.join("dir/f.rs"), "").unwrap();
        let pool = HelperPool::with_spawner(Box::new(move |_| {
            HelperClient::spawn_isolated(&bin, "test")
        }));
        let h = spawn_tree(
            Root::Wsl {
                distro: "X".into(),
                path: p.to_string_lossy().into(),
            },
            pool,
            Arc::new(|| {}),
        );
        wait_snapshot(&h, 10, |v| v.iter().any(|e| e.name == "dir")).expect("sin snapshot");
        std::thread::sleep(Duration::from_millis(400));
        append(&p.join(".git/info/exclude"), "dir/\n");
        wait_snapshot(&h, 5, |v| !v.iter().any(|e| e.name == "dir"))
            .expect(".git/info/exclude modificado no se reflejó");
    }

    /// Story 46: `HelperPool::fs_op` por el helper real: copia con progreso, conflicto y cancelación.
    #[test]
    #[cfg_attr(windows, ignore = "helper Linux local: en Windows ver wsl_hostile")]
    fn wsl_fs_op_por_el_pool_copia_informa_conflicto_y_cancela() {
        use agm_proto::{FsConflict, FsOpKind, FsOpReq, FS_CANCELLED, FS_CONFLICT};
        use std::sync::atomic::{AtomicBool, Ordering};
        let Some(bin) = helper_bin() else { return };
        let d = tmp();
        let p = d.path();
        fs::create_dir_all(p.join("d")).unwrap();
        fs::write(p.join("a"), vec![1u8; 120_000_000]).unwrap();
        let pool = HelperPool::with_spawner(Box::new(move |_| {
            HelperClient::spawn_isolated(&bin, "test")
        }));
        let rq = |op, src: &[&str], dst: &str, conflict| FsOpReq {
            op,
            src: src
                .iter()
                .map(|s| p.join(s).to_string_lossy().into())
                .collect(),
            dst: dst.into(),
            conflict,
            root: p.to_string_lossy().into(),
            allow_src: vec![],
            permanent: false,
            keep_going: false,
        };
        let dd = p.join("d").to_string_lossy().into_owned();
        let mut n = 0;
        let r = pool.fs_op(
            "X",
            &rq(FsOpKind::Copy, &["a"], &dd, FsConflict::Fail),
            &AtomicBool::new(false),
            |_| n += 1,
        );
        assert!(r.done && r.error.is_none(), "{:?}", r.error);
        assert_eq!(fs::metadata(p.join("d/a")).unwrap().len(), 120_000_000);
        assert!(n >= 1, "llegó progreso");
        let r = pool.fs_op(
            "X",
            &rq(FsOpKind::Copy, &["a"], &dd, FsConflict::Fail),
            &AtomicBool::new(false),
            |_| {},
        );
        assert_eq!(r.error.unwrap().code, FS_CONFLICT);
        // cancelar desde el primer progreso
        fs::remove_file(p.join("d/a")).unwrap();
        let cancel = AtomicBool::new(false);
        let r = pool.fs_op(
            "X",
            &rq(FsOpKind::Copy, &["a"], &dd, FsConflict::Fail),
            &cancel,
            |_| cancel.store(true, Ordering::Relaxed),
        );
        assert_eq!(r.error.unwrap().code, FS_CANCELLED);
        assert!(
            !p.join("d/a").exists(),
            "ni truncado ni temporal: {:?}",
            fs::read_dir(p.join("d")).unwrap().count()
        );
    }

    #[test]
    fn local_git_info_exclude_en_sitio_se_refleja() {
        let d = tmp();
        let p = d.path();
        fs::create_dir_all(p.join(".git/info")).unwrap();
        fs::write(p.join(".git/info/exclude"), "# nada\n").unwrap();
        fs::create_dir_all(p.join("dir")).unwrap();
        fs::write(p.join("dir/f.rs"), "").unwrap();
        let h = spawn_tree(
            Root::Local {
                path: p.to_string_lossy().into(),
            },
            HelperPool::with_spawner(Box::new(|_| unreachable!())),
            Arc::new(|| {}),
        );
        wait_snapshot(&h, 10, |v| v.iter().any(|e| e.name == "dir")).expect("sin snapshot");
        std::thread::sleep(Duration::from_millis(400));
        append(&p.join(".git/info/exclude"), "dir/\n");
        wait_snapshot(&h, 5, |v| !v.iter().any(|e| e.name == "dir"))
            .expect(".git/info/exclude modificado no se reflejó");
    }

    #[test]
    fn local_raiz_borrada_avisa() {
        let d = tmp();
        let p = d.path().join("raiz");
        fs::create_dir_all(p.join("a")).unwrap();
        fs::write(p.join("a/x"), "").unwrap();
        let h = spawn_tree(
            Root::Local {
                path: p.to_string_lossy().into(),
            },
            HelperPool::with_spawner(Box::new(|_| unreachable!())),
            Arc::new(|| {}),
        );
        wait_snapshot(&h, 10, |v| !v.is_empty()).expect("sin snapshot");
        std::thread::sleep(Duration::from_millis(300));
        fs::remove_dir_all(&p).unwrap();
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            match h
                .rx
                .recv_timeout(end.saturating_duration_since(Instant::now()))
            {
                Ok(TreeMsg::Error(m)) => {
                    assert!(m.contains("inexistente"), "{m}");
                    break;
                }
                Ok(_) => {}
                Err(_) => panic!("raíz borrada sin aviso"),
            }
        }
        // si reaparece, el árbol se recupera
        fs::create_dir_all(p.join("b")).unwrap();
        fs::write(p.join("b/y"), "").unwrap();
        wait_snapshot(&h, 5, |v| v.iter().any(|e| e.name == "y"))
            .expect("raíz recreada sin recuperar");
    }

    /// Bloqueante 1: el helper muere a mitad de sesión (`kill -9`): aviso, relanzado con backoff, `ListTree` +
    /// `Watch` de nuevo, y un fichero creado después aparece. Solo Linux (usa `kill`).
    #[cfg(unix)]
    #[test]
    fn wsl_helper_muerto_avisa_y_se_recupera() {
        let Some(bin) = helper_bin() else { return };
        let d = tmp();
        fs::write(d.path().join("a.rs"), "").unwrap();
        let pidf = d
            .path()
            .join("..")
            .join(format!("agm-pid-{}", std::process::id()));
        let xdg = tmp(); // runtime propio: no tomar el hook.sock real (S26-D1)
        let script = format!(
            "echo $$ > '{}'; XDG_RUNTIME_DIR='{}' AGM_NO_CLAUDE_VERSION=1 exec '{}' --stdio",
            pidf.display(),
            xdg.path().display(),
            bin
        );
        let pool = HelperPool::with_spawner(Box::new(move |_| {
            HelperClient::spawn_with("sh", &["-c", &script], "test")
        }));
        let h = spawn_tree(
            Root::Wsl {
                distro: "X".into(),
                path: d.path().to_string_lossy().into(),
            },
            pool.clone(),
            Arc::new(|| {}),
        );
        wait_snapshot(&h, 10, |v| v.iter().any(|e| e.name == "a.rs")).expect("sin snapshot");
        for round in 1..=2 {
            let pid = fs::read_to_string(&pidf).unwrap().trim().to_string();
            assert!(std::process::Command::new("kill")
                .args(["-9", &pid])
                .status()
                .unwrap()
                .success());
            let t = Instant::now();
            // aviso
            let end = Instant::now() + Duration::from_secs(5);
            loop {
                match h
                    .rx
                    .recv_timeout(end.saturating_duration_since(Instant::now()))
                {
                    Ok(TreeMsg::Error(m)) => {
                        assert!(m.contains("desconect"), "{m}");
                        break;
                    }
                    Ok(_) => {}
                    Err(_) => panic!("ronda {round}: helper muerto sin aviso"),
                }
            }
            // recuperación: un fichero creado ahora aparece (la lista nueva o el Watch nuevo)
            let name = format!("despues{round}.rs");
            fs::write(d.path().join(&name), "").unwrap();
            wait_snapshot(&h, 10, |v| v.iter().any(|e| e.name == name))
                .unwrap_or_else(|| panic!("ronda {round}: sin recuperación"));
            assert_eq!(pool.spawned(), 1 + round);
            eprintln!("ronda {round}: recuperado en {:?}", t.elapsed());
            // y el Watch nuevo funciona: otro fichero posterior también llega
            std::thread::sleep(Duration::from_millis(400));
            let name2 = format!("watch{round}.rs");
            fs::write(d.path().join(&name2), "").unwrap();
            wait_snapshot(&h, 5, |v| v.iter().any(|e| e.name == name2))
                .unwrap_or_else(|| panic!("ronda {round}: el Watch nuevo no avisa"));
        }
        drop(h);
        let _ = fs::remove_file(&pidf);
    }

    /// Windows: no hay binario Linux local; se usa el helper INSTALADO (`~/.local/bin/agm-helper`) vía `wsl.exe`
    /// sobre una carpeta temporal de la distro por defecto. Si no hay WSL/helper, el salto es visible.
    #[cfg(windows)]
    #[test]
    fn windows_wsl_gitignore_en_sitio_con_helper_instalado() {
        fn sh(cmd: &str) -> Option<String> {
            let o = std::process::Command::new("wsl.exe")
                .args(["--exec", "sh", "-c", cmd])
                .output()
                .ok()?;
            o.status
                .success()
                .then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
        }
        let Some(dir) = sh("mktemp -d /tmp/agm-t13-XXXXXX") else {
            let why = "SALTADO: wsl.exe no disponible";
            if std::env::var_os("AGM_REQUIRE_HELPER").is_some() {
                panic!("{why}");
            }
            return eprintln!("\n*** {why} ***");
        };
        assert!(sh(&format!("cd {dir} && mkdir dir otro && echo otro/ > .gitignore && : > dir/f.rs && : > otro/g.rs")).is_some());
        let pool = HelperPool::with_spawner(Box::new(|_| HelperClient::spawn_wsl(None, "test")));
        let h = spawn_tree(
            Root::Wsl {
                distro: String::new(),
                path: dir.clone(),
            },
            pool,
            Arc::new(|| {}),
        );
        let first = wait_snapshot(&h, 20, |_| true);
        let ok = (|| {
            let first = first?;
            if !first.iter().any(|e| e.name == "dir") || first.iter().any(|e| e.name == "otro") {
                return None;
            }
            std::thread::sleep(Duration::from_millis(500));
            sh(&format!("echo 'dir/' >> {dir}/.gitignore"))?;
            wait_snapshot(&h, 8, |v| {
                !v.iter().any(|e| e.name == "dir" || e.name == "f.rs")
            })
        })();
        drop(h);
        let _ = sh(&format!("rm -rf {dir}"));
        assert!(
            ok.is_some(),
            "el helper instalado no reflejó el .gitignore modificado en sitio"
        );
    }

    #[test]
    #[cfg_attr(windows, ignore = "helper Linux local: en Windows ver windows_wsl_*")]
    fn wsl_un_helper_para_dos_arboles_y_refresco() {
        let Some(bin) = helper_bin() else { return };
        let d1 = tmp();
        let d2 = tmp();
        fs::write(d1.path().join(".gitignore"), "ign/\n").unwrap();
        fs::create_dir_all(d1.path().join("ign")).unwrap();
        fs::write(d1.path().join("ign/x"), "").unwrap();
        fs::write(d1.path().join("$(touch pwn) `x`.rs"), "").unwrap();
        fs::write(d2.path().join("b.rs"), "").unwrap();
        let pool = HelperPool::with_spawner(Box::new(move |_| {
            HelperClient::spawn_isolated(&bin, "test")
        }));
        let mk = |d: &tempfile::TempDir| {
            spawn_tree(
                Root::Wsl {
                    distro: "X".into(),
                    path: d.path().to_string_lossy().into(),
                },
                pool.clone(),
                Arc::new(|| {}),
            )
        };
        let (h1, h2) = (mk(&d1), mk(&d2));
        let (v1, _, _) = collect_snapshot(&h1, false);
        let (v2, _, _) = collect_snapshot(&h2, false);
        assert!(
            v1.iter().any(|e| e.name == "$(touch pwn) `x`.rs")
                && !v1.iter().any(|e| e.name == "ign" || e.name == "x")
        );
        assert!(v2.iter().any(|e| e.name == "b.rs"));
        assert_eq!(pool.spawned(), 1);
        std::thread::sleep(Duration::from_millis(300));
        let t = Instant::now();
        fs::write(d2.path().join("nuevo.rs"), "").unwrap();
        let (v, _, _) = collect_snapshot(&h2, true);
        assert!(v.iter().any(|e| e.name == "nuevo.rs"));
        assert!(
            t.elapsed() < Duration::from_secs(1),
            "refresco {:?}",
            t.elapsed()
        );
        fs::remove_file(d2.path().join("nuevo.rs")).unwrap();
        let (v, _, _) = collect_snapshot(&h2, true);
        assert!(!v.iter().any(|e| e.name == "nuevo.rs"));
        drop(h1);
        drop(h2);
        assert_eq!(pool.spawned(), 1);
        assert!(!std::path::Path::new("pwn").exists());
    }

    #[test]
    #[cfg_attr(windows, ignore = "helper Linux local: en Windows ver windows_wsl_*")]
    fn wsl_ruta_inexistente_da_error() {
        let Some(bin) = helper_bin() else { return };
        let pool = HelperPool::with_spawner(Box::new(move |_| {
            HelperClient::spawn_isolated(&bin, "test")
        }));
        let h = spawn_tree(
            Root::Wsl {
                distro: "X".into(),
                path: "/no/existe/agm".into(),
            },
            pool,
            Arc::new(|| {}),
        );
        match h.rx.recv_timeout(Duration::from_secs(5)).unwrap() {
            TreeMsg::Error(m) => assert!(m.contains("inexistente") || m.contains("existe"), "{m}"),
            o => panic!("{o:?}"),
        }
    }

    // ---- story 27: git y agentes por el pool y el monitor ----

    fn git_cmd(dir: &Path, args: &[&str]) {
        let o = std::process::Command::new("git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
    }

    #[test]
    #[cfg_attr(windows, ignore = "helper Linux local")]
    fn wsl_git_y_agentes_por_el_pool() {
        use crate::claude::parse_agents;
        let Some(bin) = helper_bin() else { return };
        let d = tmp();
        git_cmd(d.path(), &["init", "-q"]);
        fs::write(d.path().join("a b.txt"), "x").unwrap();
        let sin = tmp();
        let pool = HelperPool::with_spawner(Box::new(move |_| {
            HelperClient::spawn_isolated(&bin, "test")
        }));
        let i = pool.git_status("X", d.path().to_str().unwrap()).unwrap();
        assert_eq!(
            (i.untracked, i.total, i.files[0].p.as_str()),
            (1, 1, "a b.txt")
        );
        assert_eq!(
            pool.git_status("X", sin.path().to_str().unwrap()),
            Err(GitFail::NoRepo)
        );
        assert!(matches!(
            pool.git_status("X", "/no/existe/agm"),
            Err(GitFail::BadRoot(_))
        ));
        // agentes: depende de que `claude` esté instalado; en cualquier caso no bloquea ni falla: Ok interpretable o Err
        match pool.agents_list("X") {
            Ok(raw) => assert!(
                parse_agents(&raw).is_ok(),
                "{}",
                String::from_utf8_lossy(&raw)
            ),
            Err(m) => assert!(!m.is_empty()),
        }
        assert_eq!(pool.spawned(), 1);
    }

    /// El monitor pide git al abrir y vuelve a pedirlo tras un `FsEvent` (también un `modify` de un fichero versionado).
    fn monitor_sigue_cambios(root: Root, pool: Arc<HelperPool>, dir: &Path) {
        use crate::claude::GitState;
        use crate::monitor::{Event, GitMonitor};
        git_cmd(dir, &["init", "-q"]);
        fs::write(dir.join("v.txt"), "1").unwrap();
        git_cmd(dir, &["add", "."]);
        git_cmd(dir, &["commit", "-q", "-m", "x"]);
        let (tx, rx) = channel();
        let m = GitMonitor::spawn(&root, pool.clone(), tx, Arc::new(|| {}));
        let h = spawn_tree_with(root, pool, Arc::new(|| {}), Some(m.toucher()));
        let wait = |ok: &dyn Fn(&agm_proto::GitInfo) -> bool| {
            let end = Instant::now() + Duration::from_secs(8);
            loop {
                match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
                    Ok(Event::Git {
                        state: GitState::Repo(i),
                        ..
                    }) if ok(&i) => return i,
                    Ok(_) => {}
                    Err(_) => panic!("el monitor no informó del cambio"),
                }
            }
        };
        wait(&|i| i.total == 0);
        std::thread::sleep(Duration::from_millis(400)); // el watcher ya está activo
        fs::write(dir.join("nuevo.txt"), "n").unwrap();
        wait(&|i| i.untracked == 1);
        fs::write(dir.join("v.txt"), "2").unwrap();
        let i = wait(&|i| i.modified == 1);
        assert_eq!(i.branch.is_empty(), false);
        drop(h);
    }

    #[test]
    #[cfg_attr(windows, ignore = "helper Linux local")]
    fn wsl_monitor_de_git_sigue_los_cambios() {
        let Some(bin) = helper_bin() else { return };
        let d = tmp();
        let pool = HelperPool::with_spawner(Box::new(move |_| {
            HelperClient::spawn_isolated(&bin, "test")
        }));
        monitor_sigue_cambios(
            Root::Wsl {
                distro: "X".into(),
                path: d.path().to_string_lossy().into(),
            },
            pool,
            d.path(),
        );
    }

    #[test]
    fn local_monitor_de_git_sigue_los_cambios() {
        let d = tmp();
        monitor_sigue_cambios(
            Root::Local {
                path: d.path().to_string_lossy().into(),
            },
            HelperPool::with_spawner(Box::new(|_| unreachable!())),
            d.path(),
        );
    }

    /// Story 32: editar `PROJECT-STATE.md` (copia en carpeta temporal) llega como `Event::Agf` por el `FsEvent` del árbol
    /// (sin trama nueva) en menos de 2 s, y leer un archivo ajeno no dispara nada.
    fn agf_sigue_el_archivo(root: Root, pool: Arc<HelperPool>, dir: &Path) {
        agf_sigue_el_archivo_ign(root, pool, dir, false)
    }

    /// `ignored`: `PROJECT-STATE.md` está en `.gitignore` (QA 32 D2): el evento llega igualmente.
    fn agf_sigue_el_archivo_ign(root: Root, pool: Arc<HelperPool>, dir: &Path, ignored: bool) {
        if ignored {
            fs::write(dir.join(".gitignore"), "PROJECT-STATE.md\n").unwrap();
        }
        use crate::agf::{AgfMonitor, STATE_FILE};
        use crate::monitor::Event;
        let f = dir.join(STATE_FILE);
        fs::write(&f, "**Feature activa:** a\n**Fase:** prd\n").unwrap();
        let (tx, rx) = channel();
        let m = AgfMonitor::spawn(&root, pool.clone(), tx, Arc::new(|| {}));
        let h = spawn_tree_full(root, pool, Arc::new(|| {}), None, Some(m.on_paths()));
        let phase = |secs: u64| -> Option<String> {
            match rx.recv_timeout(Duration::from_secs(secs)) {
                Ok(Event::Agf { state, .. }) => {
                    Some(state.and_then(|s| s.phase).unwrap_or_default())
                }
                _ => None,
            }
        };
        assert_eq!(phase(8).as_deref(), Some("prd"));
        std::thread::sleep(Duration::from_millis(500)); // el vigilante ya está activo
        let t = Instant::now();
        fs::write(&f, "**Feature activa:** a\n**Fase:** qa\n").unwrap();
        assert_eq!(
            phase(2).as_deref(),
            Some("qa"),
            "la insignia no se actualizó en 2 s"
        );
        println!("agf: edicion -> insignia en {} ms", t.elapsed().as_millis());
        // Edición que no cambia el estado: nada. Otro archivo: nada.
        fs::write(dir.join("otro.txt"), "x").unwrap();
        assert_eq!(phase(1), None);
        // Reescritura atómica (rename sobre el archivo), como hacen muchos editores.
        fs::write(dir.join("tmp.agf"), "**Fase:** completado\n").unwrap();
        let t = Instant::now();
        fs::rename(dir.join("tmp.agf"), &f).unwrap();
        assert_eq!(
            phase(2).as_deref(),
            Some("completado"),
            "rename atómico no releído"
        );
        println!(
            "agf: rename atomico -> insignia en {} ms",
            t.elapsed().as_millis()
        );
        // Formato raro: la insignia desaparece sin error.
        fs::write(&f, "# nada\n").unwrap();
        assert_eq!(phase(2).as_deref(), Some(""));
        drop(h);
    }

    #[test]
    #[cfg_attr(windows, ignore = "helper Linux local")]
    fn wsl_agf_sigue_el_archivo() {
        let Some(bin) = helper_bin() else { return };
        let d = tmp();
        let pool = HelperPool::with_spawner(Box::new(move |_| {
            HelperClient::spawn_isolated(&bin, "test")
        }));
        agf_sigue_el_archivo(
            Root::Wsl {
                distro: "X".into(),
                path: d.path().to_string_lossy().into(),
            },
            pool,
            d.path(),
        );
    }

    #[test]
    #[cfg_attr(windows, ignore = "helper Linux local")]
    fn wsl_agf_sigue_el_archivo_ignorado() {
        let Some(bin) = helper_bin() else { return };
        let d = tmp();
        let pool = HelperPool::with_spawner(Box::new(move |_| {
            HelperClient::spawn_isolated(&bin, "test")
        }));
        agf_sigue_el_archivo_ign(
            Root::Wsl {
                distro: "X".into(),
                path: d.path().to_string_lossy().into(),
            },
            pool,
            d.path(),
            true,
        );
    }

    #[test]
    fn local_agf_sigue_el_archivo_ignorado() {
        let d = tmp();
        agf_sigue_el_archivo_ign(
            Root::Local {
                path: d.path().to_string_lossy().into(),
            },
            HelperPool::with_spawner(Box::new(|_| unreachable!())),
            d.path(),
            true,
        );
    }

    #[test]
    fn local_agf_sigue_el_archivo() {
        let d = tmp();
        agf_sigue_el_archivo(
            Root::Local {
                path: d.path().to_string_lossy().into(),
            },
            HelperPool::with_spawner(Box::new(|_| unreachable!())),
            d.path(),
        );
    }

    /// Story 32: coste de git y de las marcas con más de 2000 rutas modificadas (tope de `files`, contadores completos).
    #[test]
    #[cfg_attr(windows, ignore = "helper Linux local")]
    fn wsl_git_con_2500_rutas_respeta_el_tope_y_mide() {
        use crate::gitmarks::{Counts, GitMarks};
        let Some(bin) = helper_bin() else { return };
        let d = tmp();
        let dir = d.path();
        for i in 0..2500 {
            fs::create_dir_all(dir.join(format!("d{}", i % 50))).unwrap();
            fs::write(dir.join(format!("d{}/f{i}.txt", i % 50)), "a").unwrap();
        }
        git_cmd(dir, &["init", "-q"]);
        git_cmd(dir, &["add", "."]);
        git_cmd(dir, &["commit", "-q", "-m", "x"]);
        for i in 0..2500 {
            fs::write(dir.join(format!("d{}/f{i}.txt", i % 50)), "bb").unwrap();
        }
        let pool = HelperPool::with_spawner(Box::new(move |_| {
            HelperClient::spawn_isolated(&bin, "test")
        }));
        let t = Instant::now();
        let info = pool.git_status("X", dir.to_str().unwrap()).unwrap();
        let q = t.elapsed();
        let t = Instant::now();
        let (m, c) = (GitMarks::from_info(&info), Counts::from_info(&info));
        let b = t.elapsed();
        println!("git 2500 modificados: consulta por el helper {q:?}; marcas+recuentos {b:?}; files={} truncated={} total={} marcas={}", info.files.len(), info.truncated, info.total, m.len());
        assert_eq!(
            (info.files.len(), info.truncated, info.total),
            (2000, true, 2500)
        );
        assert_eq!(
            c.modified, 2500,
            "los recuentos son completos aunque `files` se trunque"
        );
        assert!(m.len() <= 2000 + 50 + 1);
    }
}
