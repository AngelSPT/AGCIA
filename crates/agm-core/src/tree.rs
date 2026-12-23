//! Árbol de archivos de una pestaña (story 13, FR-5). Sin UI.
//!
//! * Carpetas WSL: `ListTree` + `Watch` del helper (un único helper por distro y sesión de app, A4/S18),
//!   compartido entre pestañas por [`HelperPool`].
//! * Carpetas de Windows (`C:\x`, S19): `ignore` + `notify` en proceso, sin helper.
//!
//! En ambos casos el resultado es una lista plana en orden DFS de [`TreeEntry`] que respeta `.gitignore`
//! (excluye `.git`), y un hilo por árbol la republica entera cuando algo cambia (debounce ~40 ms).
//! El expandir/colapsar perezoso lo hace [`TreeModel`]: solo se materializan las filas visibles.
use crate::diag::lock_ok;
use crate::helper_client::{HelperClient, HelperError};
use crate::helper_install::HelperReport;
use crate::treefilter::TreeFilter;
use agm_git::GitFail;
use agm_proto::{
    GitInfo, HookEvent, Msg, TreeEntry, WriteOk, CODE_CONFLICT, CODE_PERM, FEATURE_AGENTS,
    FEATURE_GIT, FEATURE_READ_FILE, FEATURE_WRITE_FILE,
};
use agm_tree::is_rules_file;
use agm_tree::watch::{TreeWatcher, WatchEvent, MAX_DIRS};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::ChildStdin;
use std::sync::atomic::{AtomicBool, Ordering};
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

/// Contadores de la story 88 (FR-72), solo para pruebas (`test-hooks`): globales y monótonos; los tests miden deltas.
#[cfg(any(test, feature = "test-hooks"))]
pub mod counters {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    use std::sync::Mutex;
    /// Por raíz (los tests en paralelo usan raíces distintas y no se pisan).
    static RELIST_CALLS: Mutex<Option<HashMap<String, usize>>> = Mutex::new(None);
    static ROWS_BUILT: AtomicUsize = AtomicUsize::new(0);
    static SNAPSHOT_CLONES: AtomicUsize = AtomicUsize::new(0);
    /// Peticiones `ListTree` emitidas por el hilo WSL del árbol de `root` (completas, de una carpeta o de una carpeta nueva).
    pub fn relist_calls(root: &str) -> usize {
        let g = super::lock_ok(&RELIST_CALLS);
        g.as_ref().and_then(|m| m.get(root)).copied().unwrap_or(0)
    }
    /// Filas (`Row`) materializadas por `TreeModel::rebuild`.
    pub fn rows_built() -> usize {
        ROWS_BUILT.load(Relaxed)
    }
    /// Copias profundas de la lista de entradas (no cuenta los `Arc::clone`).
    pub fn snapshot_clones() -> usize {
        SNAPSHOT_CLONES.load(Relaxed)
    }
    pub(crate) fn relist(root: &str) {
        *super::lock_ok(&RELIST_CALLS)
            .get_or_insert_with(HashMap::new)
            .entry(root.to_string())
            .or_default() += 1;
    }
    pub(crate) fn rows(n: usize) {
        ROWS_BUILT.fetch_add(n, Relaxed);
    }
    pub(crate) fn clone_snapshot() {
        SNAPSHOT_CLONES.fetch_add(1, Relaxed);
    }
}
#[cfg(not(any(test, feature = "test-hooks")))]
mod counters {
    pub(crate) fn relist(_: &str) {}
    pub(crate) fn rows(_: usize) {}
    pub(crate) fn clone_snapshot() {}
}

// ---------------------------------------------------------------------------------------------
// Modelo: filas visibles con expandir/colapsar perezoso
// ---------------------------------------------------------------------------------------------

/// Una fila visible.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// Ruta relativa a la raíz, con `/` (compartida: clonar una fila no copia la ruta).
    pub path: Arc<str>,
    /// Inicio del nombre dentro de `path` (el nombre no se guarda aparte: sin `String` por fila).
    name_at: u32,
    pub depth: u16,
    pub is_dir: bool,
    pub expanded: bool,
    /// Story 114: la entrada está ignorada por git (solo llega con «mostrar ignorados»); se pinta atenuada.
    pub ignored: bool,
}

impl Row {
    pub fn new(path: &str, depth: u16, is_dir: bool, expanded: bool) -> Self {
        Self {
            path: Arc::from(path),
            name_at: path.rfind('/').map_or(0, |i| i + 1) as u32,
            depth,
            is_dir,
            expanded,
            ignored: false,
        }
    }
    /// Último componente de `path`.
    pub fn name(&self) -> &str {
        &self.path[self.name_at as usize..]
    }
}

#[derive(Default)]
pub struct TreeModel {
    entries: Arc<[TreeEntry]>,
    expanded: HashSet<String>,
    rows: Vec<Row>,
    /// Story 114 (FR-89 b): texto, ignorados y patrones; se aplica sobre lo ya cargado, sin relistar.
    filter: TreeFilter,
    /// Con texto de filtro las carpetas con coincidencias se muestran abiertas; aquí las que el usuario cerró a mano.
    query_collapsed: HashSet<String>,
    /// Story 124: qué entradas deja pasar el filtro (`None` = todas); alimenta «M de N» y el aviso de eliminar.
    keep_flags: Option<Vec<bool>>,
}

impl TreeModel {
    /// Story 124: entradas que deja pasar el filtro (con texto: coincidencias y sus ancestros), sin contar si su carpeta
    /// está colapsada. Sin filtro, todas.
    pub fn kept_len(&self) -> usize {
        self.keep_flags
            .as_ref()
            .map_or(self.entries.len(), |k| k.iter().filter(|b| **b).count())
    }

    /// Story 124: ¿la carpeta `rel` tiene contenido que el filtro (ignorados, patrones o texto) deja fuera? Una pasada O(n).
    pub fn filtered_under(&self, rel: &str) -> bool {
        let Some(keep) = &self.keep_flags else {
            return false;
        };
        let mut stack: Vec<&str> = Vec::new();
        let mut dir_depth: Option<usize> = None;
        for (i, e) in self.entries.iter().enumerate() {
            let d = e.depth as usize;
            if let Some(dd) = dir_depth {
                if d <= dd {
                    return false; // salió de la carpeta sin ver nada oculto
                }
                if !keep[i] {
                    return true;
                }
                continue;
            }
            stack.truncate(d);
            stack.push(&e.name);
            if e.is_dir && stack.join("/") == rel {
                dir_depth = Some(d);
            }
        }
        false
    }

    /// Sustituye las entradas (un `Vec` o el `Arc` compartido del hilo del árbol, sin copiarlo). Si es el mismo `Arc`
    /// (o una lista igual) las filas ya están al día y no se reconstruye nada.
    pub fn set_entries(&mut self, e: impl Into<Arc<[TreeEntry]>>) {
        let e = e.into();
        if same_entries(&self.entries, &e) {
            return;
        }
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
    pub fn filter(&self) -> &TreeFilter {
        &self.filter
    }
    /// Cambia el filtro (texto, ignorados o patrones) y reconstruye las filas sobre las entradas ya cargadas. Devuelve
    /// `true` si cambió algo. Un texto nuevo olvida lo que el usuario cerró bajo el texto anterior.
    pub fn set_filter(&mut self, f: TreeFilter) -> bool {
        if self.filter == f {
            return false;
        }
        if self.filter.query() != f.query() {
            self.query_collapsed.clear();
        }
        self.filter = f;
        self.rebuild();
        true
    }
    pub fn is_expanded(&self, path: &str) -> bool {
        self.expanded.contains(path)
    }
    /// Alterna una carpeta; devuelve `true` si cambió algo.
    pub fn toggle(&mut self, path: &str) -> bool {
        if !self.entries_has_dir(path) {
            return false;
        }
        // Con texto de filtro, abrir/cerrar no toca las carpetas expandidas «de verdad» (al cerrar el filtro vuelven).
        let set = if self.filter.has_query() {
            &mut self.query_collapsed
        } else {
            &mut self.expanded
        };
        if !set.remove(path) {
            set.insert(path.to_string());
        }
        self.rebuild();
        true
    }
    pub fn set_expanded(&mut self, path: &str, on: bool) -> bool {
        if self.filter.has_query() {
            // Con texto de filtro lo abierto lo decide el texto; solo se «reabre» lo que el usuario cerró.
            if on && self.query_collapsed.remove(path) {
                self.rebuild();
                return true;
            }
            return false;
        }
        if !self.entries_has_dir(path) || self.expanded.contains(path) == on {
            return false;
        }
        self.toggle(path)
    }
    /// Rutas relativas (con `/`) de TODOS los ficheros, también los de carpetas colapsadas (búsqueda Ctrl+P, story 14).
    pub fn file_paths(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut stack: Vec<&str> = Vec::new();
        for e in self.entries.iter() {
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
        // Story 114 (FR-62 AC5): lo que el filtro, los ignorados o los patrones dejan fuera ya no «está presente».
        let keep = (!self.filter.is_identity()).then(|| self.filter.keep(&self.entries));
        let mut stack: Vec<&str> = Vec::new();
        for (i, e) in self.entries.iter().enumerate() {
            stack.truncate(e.depth as usize);
            stack.push(&e.name);
            if keep.as_ref().is_some_and(|k| !k.keep[i]) {
                continue;
            }
            let path = stack.join("/");
            if wanted.contains(&path) {
                out.insert(path);
            }
        }
        out
    }
    fn entries_has_dir(&self, path: &str) -> bool {
        self.rows.iter().any(|r| r.is_dir && &*r.path == path)
    }
    /// Recorre las entradas (DFS) y materializa solo las filas cuyas carpetas ancestro están expandidas. Un único búfer
    /// de ruta (con las longitudes por nivel); lo único que se asigna por fila es su `Arc<str>` de ruta.
    fn rebuild(&mut self) {
        let mut rows = Vec::new();
        let mut buf = String::new();
        let mut ends: Vec<usize> = Vec::new();
        // profundidad bajo la que se oculta todo (carpeta colapsada)
        let mut hide: Option<u16> = None;
        // Story 114: el filtro se evalúa una vez (O(n)) sobre lo cargado; sin filtro no cuesta nada.
        let keep = (!self.filter.is_identity()).then(|| self.filter.keep(&self.entries));
        let query = self.filter.has_query();
        for (i, e) in self.entries.iter().enumerate() {
            if keep.as_ref().is_some_and(|k| !k.keep[i]) {
                continue; // oculta por ignorada/patrón o sin coincidencias: su ruta ni se construye
            }
            let d = e.depth as usize;
            if let Some(h) = hide {
                if e.depth > h {
                    continue; // oculta: ni siquiera se construye su ruta
                }
                hide = None;
            }
            // `ends[k]` = longitud de la ruta hasta el nivel `k` incluido; los niveles ocultos nunca se apilan,
            // así que `ends.len() >= d` siempre que la fila es visible.
            ends.truncate(d);
            buf.truncate(ends.last().copied().unwrap_or(0));
            if !buf.is_empty() {
                buf.push('/');
            }
            let name_at = buf.len();
            buf.push_str(&e.name);
            ends.push(buf.len());
            let expanded = e.is_dir
                && match &keep {
                    // con texto: abierta si tiene coincidencias dentro y el usuario no la cerró
                    Some(k) if query => k.kids[i] && !self.query_collapsed.contains(buf.as_str()),
                    _ => self.expanded.contains(buf.as_str()),
                };
            if e.is_dir && !expanded {
                hide = Some(e.depth);
            }
            rows.push(Row {
                path: Arc::from(buf.as_str()),
                name_at: name_at as u32,
                depth: e.depth,
                is_dir: e.is_dir,
                expanded,
                ignored: e.ignored,
            });
        }
        counters::rows(rows.len());
        self.rows = rows;
        self.keep_flags = keep.map(|k| k.keep);
    }
}

/// ¿Son las mismas entradas? `Arc::ptr_eq` y longitud antes de la igualdad profunda.
fn same_entries(a: &Arc<[TreeEntry]>, b: &Arc<[TreeEntry]>) -> bool {
    Arc::ptr_eq(a, b) || (a.len() == b.len() && **a == **b)
}

// ---------------------------------------------------------------------------------------------
// Listado en proceso (carpetas de Windows) y filtro de eventos
// ---------------------------------------------------------------------------------------------

/// Mismo criterio que el helper (ambos usan `agm_tree::list_entries`): DFS ordenado, `.gitignore`, sin `.git`, sin seguir symlinks.
pub fn list_local(path: &Path) -> Vec<TreeEntry> {
    list_local_with(path, false)
}

/// Como [`list_local`]; con `show_ignored` (story 113) incluye lo ignorado marcándolo (`TreeEntry::ignored`).
pub fn list_local_with(path: &Path, show_ignored: bool) -> Vec<TreeEntry> {
    agm_tree::list_entries(path, true, None, show_ignored)
}

/// Hijos directos de `dir` (profundidad 0 en el resultado), con el mismo filtro y orden que `list_local`.
fn list_children(dir: &Path, show_ignored: bool) -> Vec<TreeEntry> {
    agm_tree::list_entries(dir, true, Some(1), show_ignored)
}

/// De dónde salen los listados que necesita un empalme (story 88): en proceso (`ignore`) o por el helper WSL.
pub(crate) trait DirSource {
    /// Hijos directos de la carpeta (profundidad 0). `None` = no se pudo listar (carpeta desaparecida o helper caído).
    fn children(&mut self) -> Option<Vec<TreeEntry>>;
    /// Contenido completo de la subcarpeta nueva `name` (profundidad 0 = sus hijos directos).
    fn subtree(&mut self, name: &str) -> Option<Vec<TreeEntry>>;
}

struct LocalSource<'a>(&'a Path, bool);
impl DirSource for LocalSource<'_> {
    fn children(&mut self) -> Option<Vec<TreeEntry>> {
        Some(list_children(self.0, self.1))
    }
    fn subtree(&mut self, name: &str) -> Option<Vec<TreeEntry>> {
        Some(list_local_with(&self.0.join(name), self.1))
    }
}

/// Refresco incremental en proceso: vuelve a leer solo los hijos directos de `dir` (carpeta bajo `root`) y
/// reutiliza los tramos de las subcarpetas que ya estaban; solo recorre enteras las carpetas nuevas. `false` si
/// `dir` no está en la lista (hay que relistar todo). El resultado es el mismo que un listado completo, porque
/// `ignore` aplica los `.gitignore` de los ancestros también al recorrer una subcarpeta.
pub fn splice_dir(entries: &mut Vec<TreeEntry>, root: &Path, dir: &Path) -> bool {
    splice_dir_with(entries, root, dir, false)
}

/// Como [`splice_dir`] con `show_ignored` (story 113): lo listado de nuevo incluye lo ignorado, marcado.
pub fn splice_dir_with(
    entries: &mut Vec<TreeEntry>,
    root: &Path,
    dir: &Path,
    show_ignored: bool,
) -> bool {
    let Ok(rel) = dir.strip_prefix(root) else {
        return false;
    };
    let comps: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    splice_with(entries, &comps, &mut LocalSource(dir, show_ignored))
}

/// Núcleo de [`splice_dir`] (también lo usa la ruta WSL): `comps` = componentes de la carpeta bajo la raíz (vacío = la
/// raíz). `false` si la carpeta no está en `entries` o si `src` no pudo listar; en ese caso `entries` no se toca.
pub(crate) fn splice_with(
    entries: &mut Vec<TreeEntry>,
    comps: &[String],
    src: &mut dyn DirSource,
) -> bool {
    // tramo [start, end) de los descendientes de `dir` y profundidad de sus hijos
    let (start, end, child_depth, dir_ignored) = if comps.is_empty() {
        (0, entries.len(), 0u16, false)
    } else {
        let mut stack: Vec<&str> = Vec::new();
        let mut at = None;
        for (i, e) in entries.iter().enumerate() {
            stack.truncate(e.depth as usize);
            stack.push(&e.name);
            if e.is_dir
                && e.depth as usize + 1 == comps.len()
                && stack.iter().zip(comps).all(|(a, b)| *a == b)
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
        (i + 1, end, d + 1, entries[i].ignored)
    };
    let Some(children) = src.children() else {
        return false;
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
    for mut c in children {
        // Story 113: lo que cuelga de una carpeta ignorada está ignorado (el listado de una subcarpeta no ve las reglas
        // de sus ancestros por encima de ella).
        c.ignored |= dir_ignored;
        let reuse = old
            .get(c.name.as_str())
            .filter(|(k, _)| entries[*k].is_dir == c.is_dir && entries[*k].ignored == c.ignored);
        match reuse {
            Some(&(a, b)) => out.extend_from_slice(&entries[a..b]),
            None => {
                let sub = if c.is_dir {
                    match src.subtree(&c.name) {
                        Some(v) => Some(v),
                        None => return false,
                    }
                } else {
                    None
                };
                out.push(TreeEntry {
                    depth: child_depth,
                    ..c
                });
                let c_ign = c.ignored;
                for mut e in sub.into_iter().flatten() {
                    e.depth += child_depth + 1;
                    e.ignored |= c_ign;
                    out.push(e);
                }
            }
        }
    }
    entries.splice(start..end, out);
    true
}

/// Más carpetas afectadas que esto en un solo refresco ⇒ se relista la raíz (igual que la ruta local).
const MAX_DIRTY: usize = 16;

/// Por qué no se pudo listar una carpeta por el helper.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ListFail {
    /// La carpeta ya no existe (o no es una carpeta): el llamante sube a su padre.
    Missing,
    /// El helper no responde o murió.
    Down,
    /// Se pidió parar el hilo.
    Stop,
}

/// Fuente de listados WSL: `list(ruta_absoluta, max_depth)`.
struct WslSource<'a, F> {
    dir: String,
    list: &'a mut F,
    /// Primer fallo que no es «carpeta desaparecida» (se propaga tal cual).
    fatal: &'a mut Option<ListFail>,
    /// Subcarpetas nuevas listadas enteras (rutas absolutas): ya están al día.
    fresh: &'a mut Vec<String>,
}
impl<F: FnMut(&str, Option<u32>) -> Result<Vec<TreeEntry>, ListFail>> WslSource<'_, F> {
    fn run(&mut self, path: &str, depth: Option<u32>) -> Option<Vec<TreeEntry>> {
        match (self.list)(path, depth) {
            Ok(v) => Some(v),
            Err(ListFail::Missing) => None,
            Err(e) => {
                self.fatal.get_or_insert(e);
                None
            }
        }
    }
}
impl<F: FnMut(&str, Option<u32>) -> Result<Vec<TreeEntry>, ListFail>> DirSource
    for WslSource<'_, F>
{
    fn children(&mut self) -> Option<Vec<TreeEntry>> {
        let d = self.dir.clone();
        self.run(&d, Some(1))
    }
    fn subtree(&mut self, name: &str) -> Option<Vec<TreeEntry>> {
        let p = join_abs(&self.dir, name);
        let v = self.run(&p, None)?;
        self.fresh.push(p);
        Some(v)
    }
}

fn join_abs(dir: &str, name: &str) -> String {
    format!("{}/{}", dir.trim_end_matches('/'), name)
}

/// Componentes de `dir` (ruta absoluta con `/`) bajo `root`; `None` si no está bajo la raíz.
fn rel_comps(root: &str, dir: &str) -> Option<Vec<String>> {
    let root = root.trim_end_matches('/');
    let rest = dir.strip_prefix(root)?;
    if !rest.is_empty() && !rest.starts_with('/') {
        return None;
    }
    Some(
        rest.split('/')
            .filter(|c| !c.is_empty())
            .map(String::from)
            .collect(),
    )
}

/// Carpeta que contiene la ruta de un evento (la que hay que relistar).
fn parent_dir(p: &str) -> Option<String> {
    let t = p.trim_end_matches('/');
    match t.rsplit_once('/') {
        Some(("", _)) => Some("/".into()),
        Some((d, _)) => Some(d.into()),
        None => None,
    }
}

/// ¿`comps` o algún ancestro suyo es una entrada que no es carpeta (p. ej. un symlink a carpeta)?
fn has_non_dir_ancestor(entries: &[TreeEntry], comps: &[String]) -> bool {
    let mut stack: Vec<&str> = Vec::new();
    for e in entries {
        stack.truncate(e.depth as usize);
        stack.push(&e.name);
        if !e.is_dir && stack.len() <= comps.len() && stack.iter().zip(comps).all(|(a, b)| *a == b)
        {
            return true;
        }
    }
    false
}

/// Refresco incremental por carpetas (FR-72): para cada carpeta de `dirty` (rutas absolutas bajo `root`) relista solo sus
/// hijos directos (`max_depth = 1`) y empalma; una carpeta nueva se lista entera una vez. Se procesa de la más
/// superficial a la más profunda; una carpeta que ya no está en `entries` (nueva o borrada) se sustituye por su padre
/// (así una carpeta nueva con eventos dentro cuesta un solo listado de ella, no de la raíz) y las ya listadas enteras
/// se saltan (dedup por ancestro). El resultado es idéntico al de un listado completo. `Err(Missing)` = no se pudo
/// empalmar (la raíz desapareció o una ruta no cuelga de ella): el llamante relista todo.
pub(crate) fn refresh_dirs(
    entries: &mut Vec<TreeEntry>,
    root: &str,
    dirty: &HashSet<String>,
    list: &mut impl FnMut(&str, Option<u32>) -> Result<Vec<TreeEntry>, ListFail>,
) -> Result<(), ListFail> {
    let mut todo: Vec<Vec<String>> = Vec::new();
    for d in dirty {
        todo.push(rel_comps(root, d).ok_or(ListFail::Missing)?);
    }
    let mut done: HashSet<Vec<String>> = HashSet::new();
    let mut fresh: Vec<String> = Vec::new();
    let mut fatal = None;
    while let Some(i) = (0..todo.len()).min_by_key(|&i| todo[i].len()) {
        let comps = todo.swap_remove(i);
        if !done.insert(comps.clone()) {
            continue;
        }
        let abs = comps.iter().fold(root.to_string(), |a, c| join_abs(&a, c));
        // ya listada entera tras el evento (carpeta nueva o dentro de una)
        if fresh.iter().any(|f| {
            abs == *f
                || abs
                    .strip_prefix(f.as_str())
                    .is_some_and(|r| r.starts_with('/'))
        }) {
            continue;
        }
        let mut src = WslSource {
            dir: abs,
            list: &mut *list,
            fatal: &mut fatal,
            fresh: &mut fresh,
        };
        if !splice_with(entries, &comps, &mut src) {
            if let Some(f) = fatal {
                return Err(f);
            }
            // QA 88 (D1): el vigilante también avisa de lo que cambia bajo un symlink a carpeta (`a/lnk/f` aunque el
            // fichero viva en `z/f`), y el recorrido no sigue symlinks: un ancestro que no es carpeta ⇒ no se puede
            // saber qué carpeta cambió de verdad, se relista la raíz.
            if has_non_dir_ancestor(entries, &comps) {
                return Err(ListFail::Missing);
            }
            // no estaba (o desapareció): su padre lo sabrá
            let mut up = comps;
            if up.pop().is_none() {
                return Err(ListFail::Missing); // la propia raíz
            }
            todo.push(up);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Helper compartido: uno por distro y sesión de app
// ---------------------------------------------------------------------------------------------

/// `Msg::Unknown { ty }` que el pool envía a los suscriptores cuando su helper murió.
const HELPER_DIED: u8 = 1;
/// Señal interna de «Recargar» (story 120): la UI pide un relistado completo.
const RELOAD: u8 = 2;
/// Respuesta a una recarga pedida mientras el helper se reconecta.
const RELOAD_RECONNECTING: &str = "El helper se está reconectando; inténtalo de nuevo";

type Spawner = dyn Fn(&str) -> Result<HelperClient<ChildStdin>, HelperError> + Send + Sync;

struct Conn {
    /// Generación (nº de helpers lanzados hasta este, 1-based): identifica al helper que asignó los `seq` de los hooks.
    gen: usize,
    /// Metadatos inmutables del Hello. El panel puede leerlos sin esperar al cliente ocupado en E/S.
    report: HelperReport,
    client: Mutex<HelperClient<ChildStdin>>,
    routes: Mutex<HashMap<u32, Sender<Msg>>>,
    dead: std::sync::atomic::AtomicBool,
}

/// Estado de la conexión de una distro dentro del pool.
enum Slot {
    Ready(Arc<Conn>),
    /// Alguien está lanzando el helper; los demás peticionarios de ESA distro esperan su resultado.
    Connecting(Arc<Pending>),
}

/// Resultado compartido de una conexión en curso (story 90).
struct Pending {
    res: Mutex<Option<Result<Arc<Conn>, String>>>,
    cv: std::sync::Condvar,
}

/// Tope de espera de quien comparte una conexión ajena: handshake (5 s) + margen para el `spawn`.
const PENDING_WAIT: Duration = Duration::from_secs(10);

impl Pending {
    fn publish(&self, r: Result<Arc<Conn>, String>) {
        let mut g = lock_ok(&self.res);
        if g.is_none() {
            *g = Some(r);
        }
        self.cv.notify_all();
    }
    fn wait(&self) -> Result<Arc<Conn>, HelperError> {
        let end = Instant::now() + PENDING_WAIT;
        let mut g = lock_ok(&self.res);
        loop {
            if let Some(r) = g.as_ref() {
                return r.clone().map_err(HelperError::Shared);
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(HelperError::Shared(
                    "el helper tarda demasiado en conectar (sin conexión; se reintentará)".into(),
                ));
            }
            g = match self.cv.wait_timeout(g, left) {
                Ok((g, _)) => g,
                Err(p) => p.into_inner().0,
            };
        }
    }
}

/// Garantiza que la entrada `Connecting` se resuelve aunque el spawner haga pánico (los demás no quedan esperando).
struct ConnectGuard<'a> {
    pool: &'a HelperPool,
    distro: &'a str,
    pending: Arc<Pending>,
    done: bool,
}
impl Drop for ConnectGuard<'_> {
    fn drop(&mut self) {
        if !self.done {
            let mut m = lock_ok(&self.pool.conns);
            if matches!(m.get(self.distro), Some(Slot::Connecting(p)) if Arc::ptr_eq(p, &self.pending))
            {
                m.remove(self.distro);
            }
            drop(m);
            self.pending
                .publish(Err("la conexión con el helper se interrumpió".into()));
        }
    }
}

/// Un helper por distro, lanzado perezosamente en la primera pestaña WSL y reutilizado por todas (A4/S18).
/// Un hilo reparte las respuestas por id a quien hizo la petición.
pub struct HelperPool {
    spawn: Box<Spawner>,
    /// Una entrada por distro: lista o «conectando». El cerrojo solo protege el mapa; el `spawn`+`Hello` van FUERA (story 90).
    conns: Mutex<HashMap<String, Slot>>,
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
    Event(Box<HookEvent>, usize),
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
        *lock_ok(&self.hook_sink) = Some(sink);
    }
    /// Asegura el helper de `distro` (lo lanza si hace falta) y dice si es el receptor de hooks. Bloqueante: hilo de fondo.
    pub fn ensure(&self, distro: &str) -> Result<(bool, bool), String> {
        let c = self.conn(distro).map_err(|e| e.to_string())?;
        let g = lock_ok(&c.client);
        Ok((g.has_hooks(), g.hooks_busy()))
    }
    /// Story 110: versión y capacidades del helper conectado de `distro` (lo lanza si hace falta). Bloqueante: hilo de fondo.
    pub fn helper_info(&self, distro: &str) -> Result<(String, Vec<String>), String> {
        let c = self.conn(distro).map_err(|e| e.to_string())?;
        Ok((c.report.version.clone(), c.report.features.clone()))
    }
    /// Datos del Hello ya recibido, sin iniciar la conexión ni hacer E/S (sin huella).
    pub fn connected_report(&self, distro: &str) -> Option<HelperReport> {
        match lock_ok(&self.conns).get(distro) {
            Some(Slot::Ready(c)) if !c.is_dead() => Some(c.report.clone()),
            _ => None,
        }
    }
    /// Diagnóstico (hilo de fondo). Solicita la huella al mismo proceso que dio el Hello:
    /// una reconexión nunca puede mezclar la versión de un helper con la huella de otro.
    pub fn helper_report(&self, distro: &str) -> Result<HelperReport, String> {
        let c = self.conn(distro).map_err(|e| e.to_string())?;
        let mut report = c.report.clone();
        if report
            .features
            .iter()
            .any(|f| f == agm_proto::FEATURE_HELPER_BUILD)
        {
            let (tx, rx) = channel();
            let id = c
                .request(&tx, HelperClient::request_build)
                .map_err(|e| e.to_string())?;
            let reply = rx.recv_timeout(Duration::from_secs(2));
            c.forget(id);
            if let Ok(Msg::HelperBuild { sha256, .. }) = reply {
                report.build = Some(sha256[..6].iter().map(|b| format!("{b:02x}")).collect());
            }
        }
        if c.is_dead() {
            return Err("el helper se desconectó".into());
        }
        Ok(report)
    }
    /// Story 110 (reconexión tras instalar): olvida la conexión lista de `distro` y cierra ESE proceso helper (el que lanzó
    /// esta app; sesiones tmux y demás procesos del usuario no se tocan). La siguiente petición lanza el helper nuevo, que
    /// recupera el receptor de hooks. Una conexión en curso (`Connecting`) se deja.
    pub fn invalidate(&self, distro: &str) {
        let old = {
            let mut m = lock_ok(&self.conns);
            match m.get(distro) {
                Some(Slot::Ready(_)) => match m.remove(distro) {
                    Some(Slot::Ready(c)) => Some(c),
                    _ => None,
                },
                _ => None,
            }
        };
        if let Some(c) = old {
            c.dead.store(true, std::sync::atomic::Ordering::SeqCst);
            lock_ok(&c.client).shutdown();
        }
    }
    /// Comprueba la procedencia de un hook sin abrir otra conexión. Un `seq` solo es válido en su helper.
    pub(crate) fn is_current_hook(&self, distro: &str, gen: usize) -> bool {
        matches!(lock_ok(&self.conns).get(distro), Some(Slot::Ready(c)) if c.gen == gen && !c.is_dead())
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
            let m = lock_ok(&self.conns);
            match m.get(distro) {
                Some(Slot::Ready(c)) => c.clone(),
                _ => return Err("sin helper".to_string()),
            }
        };
        if c.gen != gen || c.dead.load(std::sync::atomic::Ordering::SeqCst) {
            return Err("el helper que pidió el permiso ya no está".into());
        }
        let r = lock_ok(&c.client).hook_decide(seq, decision, reason);
        r.map_err(|e| e.to_string())
    }
    pub fn spawned(&self) -> usize {
        self.spawned.load(std::sync::atomic::Ordering::SeqCst)
    }
    /// Conexión con el helper de `distro`. El cerrojo de `conns` solo cubre consultar/anotar el mapa: el `spawn` + `Hello` (con
    /// timeout) corren fuera, en el hilo de quien llama; las demás peticiones a la MISMA distro esperan ese resultado y las de
    /// otras distros no esperan nada (story 90, FR-75 R1). Un fallo no se cachea: el siguiente llamante reintenta.
    fn conn(&self, distro: &str) -> Result<Arc<Conn>, HelperError> {
        let pending = {
            let mut m = lock_ok(&self.conns);
            match m.get(distro) {
                Some(Slot::Ready(c)) if !c.is_dead() => return Ok(c.clone()),
                Some(Slot::Connecting(p)) => {
                    let p = p.clone();
                    drop(m);
                    return p.wait();
                }
                _ => {}
            }
            let p = Arc::new(Pending {
                res: Mutex::new(None),
                cv: std::sync::Condvar::new(),
            });
            m.insert(distro.to_string(), Slot::Connecting(p.clone()));
            p
        };
        let mut guard = ConnectGuard {
            pool: self,
            distro,
            pending: pending.clone(),
            done: false,
        };
        // Sin ningún cerrojo del pool tomado: aquí se bloquea en `wsl.exe`/`Hello` (hasta HANDSHAKE_TIMEOUT).
        let r = self.connect_new(distro);
        {
            let mut m = lock_ok(&self.conns);
            match &r {
                Ok((conn, _)) => {
                    m.insert(distro.to_string(), Slot::Ready(conn.clone()));
                }
                Err(_) => {
                    m.remove(distro);
                }
            }
        }
        guard.done = true;
        match r {
            Ok((conn, (hooks, busy))) => {
                pending.publish(Ok(conn.clone()));
                let f = lock_ok(&self.hook_sink).clone();
                if let Some(f) = f {
                    f(PoolHook::Connected { hooks, busy });
                }
                Ok(conn)
            }
            Err(e) => {
                pending.publish(Err(e.to_string()));
                Err(e)
            }
        }
    }
    /// Lanza el helper y su hilo repartidor; NO toca `conns` ni avisa al sumidero (lo hace `conn`).
    fn connect_new(&self, distro: &str) -> Result<(Arc<Conn>, (bool, bool)), HelperError> {
        let mut client = (self.spawn)(distro)?;
        let gen = self
            .spawned
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        let (hooks, busy) = (client.has_hooks(), client.hooks_busy());
        let rx = std::mem::replace(&mut client.rx, channel().1);
        let conn = Arc::new(Conn {
            gen,
            report: HelperReport {
                version: client.helper_version.clone(),
                features: client.features.clone(),
                build: None,
            },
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
                    let f = lock_ok(&sink).clone();
                    if let Some(f) = f {
                        f(PoolHook::Event(Box::new(ev.clone()), gen));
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
                    | Msg::StatData { id, .. }
                    | Msg::TranscriptData { id, .. }
                    | Msg::CaptureData { id, .. }
                    | Msg::HelperBuild { id, .. }
                    | Msg::GitShowData { id, .. }
                    | Msg::SearchData { id, .. } => *id,
                    _ => continue,
                };
                let routes = lock_ok(&c2.routes);
                if let Some(tx) = routes.get(&id) {
                    let _ = tx.send(msg);
                }
            }
            // El helper murió (EOF o error de lectura): se marca y se AVISA explícitamente a cada suscriptor
            // (`Unknown{ty:1}`), porque los hilos de árbol conservan su propio `Sender` y `recv()` nunca fallaría.
            c2.dead.store(true, std::sync::atomic::Ordering::SeqCst);
            for (_, tx) in lock_ok(&c2.routes).drain() {
                let _ = tx.send(Msg::Unknown { ty: HELPER_DIED });
            }
            // Solo el helper VIGENTE avisa de su caída (uno desplazado por una reconexión ya no cuenta).
            if latest.load(std::sync::atomic::Ordering::SeqCst) == gen {
                let f = lock_ok(&sink).clone();
                if let Some(f) = f {
                    f(PoolHook::Down);
                }
            }
        });
        Ok((conn, (hooks, busy)))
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
            let c = lock_ok(&conn.client);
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
            let c = lock_ok(&conn.client);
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

    /// Story 141 (FR-98): contenido de `HEAD:<path>` (`path` relativo a `root`, ruta POSIX de la distro) por el helper. `found:false`
    /// = sin base (no es error). Sin la feature `git_show` = `GitFail::Failed` y NO se emite ninguna trama: la UI degrada sin marcas.
    /// Bloqueante: hilo de fondo.
    pub fn git_show(
        &self,
        distro: &str,
        root: &str,
        path: &str,
    ) -> Result<agm_proto::GitShowData, GitFail> {
        let mut data = None;
        let r = self.ask(
            distro,
            agm_proto::FEATURE_GIT_SHOW,
            Duration::from_millis(agm_proto::GIT_SHOW_TIMEOUT_MS + 2000),
            |c| c.git_show(root, path),
            |m| match m {
                Msg::GitShowData { data: d, .. } => {
                    data = Some(d);
                    Some(Ok(vec![]))
                }
                _ => None,
            },
        );
        match r {
            Ok(_) => data.ok_or_else(|| GitFail::Failed("respuesta vacía".into())),
            Err(Ask::Remote(code, m)) => Err(match code.as_deref() {
                Some("timeout") => GitFail::Timeout,
                Some("badreq") => GitFail::BadPath(m),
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
            let c = lock_ok(&conn.client);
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
                let _ = lock_ok(&conn.client).fs_cancel(id);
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

impl HelperPool {
    /// Story 151 (FR-104, S326): tokens de contexto de los transcripts `paths` (rutas POSIX absolutas de `*.jsonl`) por el helper
    /// de `distro`. Mismo orden que `paths`. Sin la feature `transcripts` = `Old` (no se envió nada). Una ruta inexistente invalida
    /// todo el lote (`Remote(Some("invalid"), _)`, QA 149 H2): el llamante decide si reintenta por ruta. Bloqueante: hilo de fondo.
    pub fn transcript_ctx(
        &self,
        distro: &str,
        paths: &[String],
    ) -> Result<Vec<agm_proto::TranscriptCtx>, TmuxFail> {
        let req = agm_proto::TranscriptReq {
            op: agm_proto::TRANSCRIPT_OP_CTX.into(),
            paths: paths.to_vec(),
            ..Default::default()
        };
        let mut ctx = None;
        let wait = Duration::from_millis(agm_proto::TRANSCRIPT_TIMEOUT_MS + 1000);
        let r = self.ask(
            distro,
            agm_proto::FEATURE_TRANSCRIPTS,
            wait,
            |c| c.transcripts(&req),
            |m| match m {
                Msg::TranscriptData { data, .. } => {
                    ctx = Some(data.ctx);
                    Some(Ok(vec![]))
                }
                _ => None,
            },
        );
        match r {
            Ok(_) => ctx.ok_or_else(|| TmuxFail::Remote(None, "respuesta vacía".into())),
            Err(Ask::Old(m)) => Err(TmuxFail::Old(m)),
            Err(Ask::Down(m)) => Err(TmuxFail::Down(m)),
            Err(Ask::Remote(c, m)) => Err(TmuxFail::Remote(c, m)),
        }
    }
}

impl HelperPool {
    /// Story 154 (FR-105, S327): sesiones de Claude de `cwd` (ruta POSIX de la distro) por el helper de `distro`; `count` = ids
    /// cuyos mensajes se cuentan. Sin la feature `transcripts` = `Old` (no se envió nada). Bloqueante: hilo de fondo; un solo
    /// intento (los errores `busy`/timeout vuelven a la UI, que no reintenta sola).
    pub fn transcript_history(
        &self,
        distro: &str,
        cwd: &str,
        limit: u32,
        count: &[String],
    ) -> Result<crate::history::Page, TmuxFail> {
        let req = crate::history::request(cwd, limit, count);
        let mut page = None;
        let wait = Duration::from_millis(agm_proto::TRANSCRIPT_TIMEOUT_MS + 1000);
        let r = self.ask(
            distro,
            agm_proto::FEATURE_TRANSCRIPTS,
            wait,
            |c| c.transcripts(&req),
            |m| match m {
                Msg::TranscriptData { data, .. } => {
                    page = Some(crate::history::Page {
                        sessions: data.sessions,
                        truncated: data.truncated,
                    });
                    Some(Ok(vec![]))
                }
                _ => None,
            },
        );
        match r {
            Ok(_) => page.ok_or_else(|| TmuxFail::Remote(None, "respuesta vacía".into())),
            Err(Ask::Old(m)) => Err(TmuxFail::Old(m)),
            Err(Ask::Down(m)) => Err(TmuxFail::Down(m)),
            Err(Ask::Remote(c, m)) => Err(TmuxFail::Remote(c, m)),
        }
    }
}

impl HelperPool {
    /// Story 159 (FR-109, S334): captura el scrollback de `req.session` y busca `req.query` por el helper de `distro`. Solo
    /// posiciones (nunca texto). Sin la feature `capture` = `Old` (no se envió nada). Un solo intento y bloqueante: hilo de
    /// fondo; el reintento tras `busy` y el debounce los gobierna [`crate::termsearch`].
    pub fn capture(
        &self,
        distro: &str,
        req: &agm_proto::CaptureReq,
    ) -> Result<agm_proto::CaptureData, TmuxFail> {
        let mut out = None;
        // Dos órdenes de tmux por captura (2 s cada una) + margen.
        let wait = Duration::from_millis(agm_proto::CAPTURE_TIMEOUT_MS * 2 + 1000);
        let r = self.ask(
            distro,
            agm_proto::FEATURE_CAPTURE,
            wait,
            |c| c.capture(req),
            |m| match m {
                Msg::CaptureData { data, .. } => {
                    out = Some(data);
                    Some(Ok(vec![]))
                }
                _ => None,
            },
        );
        match r {
            Ok(_) => out.ok_or_else(|| TmuxFail::Remote(None, "respuesta vacía".into())),
            Err(Ask::Old(m)) => Err(TmuxFail::Old(m)),
            Err(Ask::Down(m)) => Err(TmuxFail::Down(m)),
            Err(Ask::Remote(c, m)) => Err(TmuxFail::Remote(c, m)),
        }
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

/// Búsqueda global en curso contra el helper de una distro (story 137, QA: enrutado por id). Los eventos van al `Sender` dado y
/// SIEMPRE terminan con `Done` o `Error` (también si el helper muere). Al soltarla se cancela si seguía en marcha.
pub struct RemoteSearch {
    conn: Arc<Conn>,
    id: u32,
    finished: Arc<AtomicBool>,
}
impl RemoteSearch {
    /// Pide cancelar; el helper responde con `done` + `cancelled` (llega por el mismo canal de eventos).
    pub fn cancel(&self) {
        if !self.finished.load(Ordering::SeqCst) {
            let _ = lock_ok(&self.conn.client).search_cancel(self.id);
        }
    }
}
impl Drop for RemoteSearch {
    fn drop(&mut self) {
        self.cancel();
        self.conn.forget(self.id);
    }
}

impl HelperPool {
    /// Lanza `q` bajo `root` (ruta POSIX de la distro) por el helper compartido. Sin la feature `search` devuelve
    /// `NeedsHelperUpdate` sin emitir ninguna trama. No bloquea tras conectar: los `SearchEvent` llegan por `tx`.
    pub fn search(
        &self,
        distro: &str,
        root: &str,
        q: &crate::gsearch::SearchQuery,
        tx: Sender<crate::gsearch::SearchEvent>,
    ) -> Result<RemoteSearch, crate::gsearch::SearchError> {
        use crate::gsearch::{events_from_msg, SearchError, SearchEvent};
        if q.pattern.is_empty() {
            return Err(SearchError::Invalid("patrón vacío".into()));
        }
        let conn = self
            .conn(distro)
            .map_err(|e| SearchError::Failed(e.to_string()))?;
        if !lock_ok(&conn.client).has_search() {
            return Err(SearchError::NeedsHelperUpdate);
        }
        let (mtx, mrx) = channel();
        let req = q.to_req(root);
        let id = conn
            .request(&mtx, |c| c.search(&req))
            .map_err(|e| SearchError::Failed(e.to_string()))?;
        let finished = Arc::new(AtomicBool::new(false));
        let (f2, c2) = (finished.clone(), conn.clone());
        std::thread::spawn(move || {
            loop {
                match mrx.recv() {
                    Ok(Msg::Unknown { ty }) if ty == HELPER_DIED => {
                        let _ = tx.send(SearchEvent::Error(SearchError::Failed(
                            "el helper se desconectó".into(),
                        )));
                        break;
                    }
                    Ok(m) => {
                        let mut end = false;
                        for ev in events_from_msg(id, &m) {
                            end |= matches!(ev, SearchEvent::Done(_) | SearchEvent::Error(_));
                            if tx.send(ev).is_err() {
                                end = true;
                            }
                        }
                        if end {
                            break;
                        }
                    }
                    Err(_) => {
                        let _ = tx.send(SearchEvent::Error(SearchError::Failed(
                            "conexión con el helper cerrada".into(),
                        )));
                        break;
                    }
                }
            }
            f2.store(true, Ordering::SeqCst);
            c2.forget(id);
        });
        Ok(RemoteSearch { conn, id, finished })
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
            let c = lock_ok(&conn.client);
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
                let _ = lock_ok(&conn.client).usage_cancel(id);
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
        let mut routes = lock_ok(&self.routes);
        let r = f(&mut lock_ok(&self.client));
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
        lock_ok(&self.routes).clear();
        lock_ok(&self.client).shutdown();
    }
    fn is_dead(&self) -> bool {
        self.dead.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn forget(&self, id: u32) {
        lock_ok(&self.routes).remove(&id);
    }
    fn unwatch(&self, id: u32) {
        self.forget(id);
        let _ = lock_ok(&self.client).unwatch(id);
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
        /// Compartido con el hilo del árbol (que guarda el mismo `Arc` como `last`): ninguna copia de la lista.
        entries: Arc<[TreeEntry]>,
        ms: f64,
        refresh: bool,
        since_event_ms: f64,
    },
    Error(String),
    /// Story 120: terminó el relistado pedido con [`TreeHandle::reload`] (llega después del `Snapshot`, si lo hubo).
    Reloaded,
    /// Aviso no fatal (p. ej. más de 8000 directorios: solo se vigila el primer nivel).
    Warn(String),
}

/// Árbol en marcha. Al soltarlo se detienen el hilo, el `Watch` y el watcher en proceso.
pub struct TreeHandle {
    pub rx: Receiver<TreeMsg>,
    wake: Sender<Msg>,
    show: Arc<AtomicBool>,
}

/// Aviso (`TreeMsg::Warn`) de que se pidió mostrar lo ignorado y el helper no tiene la feature `tree_ignored`
/// (story 113): el árbol sigue sin ignorados hasta que se actualice el helper.
pub const IGNORED_NEEDS_HELPER_UPDATE: &str = "Mostrar ignorados requiere actualizar el helper";

impl TreeHandle {
    /// Story 120 (S297): pide un relistado completo desde disco (reglas de ignore releídas, vigilancia rearmada).
    /// Termina con `TreeMsg::Reloaded` (o `TreeMsg::Error`).
    pub fn reload(&self) {
        let _ = self.wake.send(Msg::Unknown { ty: RELOAD });
    }
    /// Story 113 (FR-89 a): lista (o deja de listar) también lo ignorado por `.gitignore`, marcado en `TreeEntry::ignored`.
    /// Si cambia, relista todo con la vigilancia rearmada (como [`TreeHandle::reload`]); también los refrescos incrementales
    /// y los eventos lo respetan desde entonces. Por defecto `false` (el listado de siempre).
    pub fn set_show_ignored(&self, on: bool) {
        if self.show.swap(on, Ordering::SeqCst) != on {
            self.reload();
        }
    }
}

fn is_reload(m: &Msg) -> bool {
    matches!(m, Msg::Unknown { ty: RELOAD })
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
    spawn_tree_ignored(root, pool, notify, on_fs, on_paths, false)
}

/// Árbol del explorador. Git aporta marcas visuales, nunca decide la visibilidad.
/// Otros consumidores del protocolo pueden solicitar el recorrido filtrado.
pub fn spawn_project_tree(
    root: Root,
    pool: Arc<HelperPool>,
    notify: Arc<dyn Fn() + Send + Sync>,
    on_fs: Option<Arc<dyn Fn() + Send + Sync>>,
    on_paths: Option<OnPaths>,
) -> TreeHandle {
    spawn_tree_ignored(root, pool, notify, on_fs, on_paths, true)
}

/// Como [`spawn_tree_full`] con el estado inicial de «mostrar ignorados» (story 113); se cambia luego con
/// [`TreeHandle::set_show_ignored`].
pub fn spawn_tree_ignored(
    root: Root,
    pool: Arc<HelperPool>,
    notify: Arc<dyn Fn() + Send + Sync>,
    on_fs: Option<Arc<dyn Fn() + Send + Sync>>,
    on_paths: Option<OnPaths>,
    show_ignored: bool,
) -> TreeHandle {
    let (out_tx, out_rx) = channel();
    let (tx, rx) = channel::<Msg>();
    let tx2 = tx.clone();
    let show = Arc::new(AtomicBool::new(show_ignored));
    let show2 = show.clone();
    std::thread::spawn(move || {
        let sink = Sink {
            tx: out_tx,
            notify,
            on_fs,
            on_paths,
        };
        match root {
            Root::Local { path } => run_local(&path, tx2, rx, &sink, &show2),
            Root::Wsl { distro, path } => run_wsl(&pool, &distro, &path, tx2, rx, &sink, &show2),
        }
    });
    TreeHandle {
        rx: out_rx,
        wake: tx,
        show,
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
/// Una recarga pedida durante la pausa no se pierde en silencio (story 120, S299): se responde enseguida con un
/// error que libera la guarda de la UI.
fn pause(rx: &Receiver<Msg>, d: Duration, sink: &Sink) -> bool {
    let end = Instant::now() + d;
    loop {
        match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok(m) if is_stop(&m) => return true,
            Ok(m) if is_reload(&m) => {
                if !sink.send(TreeMsg::Error(RELOAD_RECONNECTING.into())) {
                    return true;
                }
            }
            Ok(_) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => break,
            Err(_) => return true,
        }
    }
    while let Ok(m) = rx.try_recv() {
        if is_stop(&m) {
            return true;
        }
        if is_reload(&m) && !sink.send(TreeMsg::Error(RELOAD_RECONNECTING.into())) {
            return true;
        }
    }
    false
}

#[allow(unused_assignments, unused_variables)] // `watcher` solo mantiene vivo el vigilante (se suelta al salir)
fn run_local(path: &str, tx: Sender<Msg>, rx: Receiver<Msg>, sink: &Sink, show: &AtomicBool) {
    let root = PathBuf::from(path);
    if !root.is_dir() {
        sink.send(TreeMsg::Error(format!("carpeta inexistente: {path}")));
        return;
    }
    // Vigilancia por directorio incluido en el listado: ver `agm_tree::watch`.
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
        match TreeWatcher::start_with(
            &root,
            MAX_DIRS,
            show.load(Ordering::SeqCst),
            on_event,
            on_warn,
        ) {
            Ok(w) => Some(w),
            Err(e) => {
                sink.send(TreeMsg::Error(format!("sin vigilancia de cambios: {e}")));
                None
            }
        }
    };
    let mut watcher = start_watch(sink);
    let mut last: Option<Arc<[TreeEntry]>> = None;
    let mut deb = Debounce::new();
    let mut first_event: Option<Instant> = None;
    let mut refresh = false;
    // carpetas cuyo contenido cambió desde el último listado; `full` = relistar todo
    let mut dirty: HashSet<PathBuf> = HashSet::new();
    let mut full = true;
    let mut missing = false;
    // Hay una recarga pedida cuyo relistado aún no se ha publicado.
    let mut reload_wait = false;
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
                Ok(m) if is_reload(&m) => {
                    if !sink.send(TreeMsg::Error(format!("carpeta inexistente: {path}"))) {
                        return;
                    }
                    continue;
                }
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
        let show_now = show.load(Ordering::SeqCst);
        let mut entries = match (&last, full || dirty.len() > MAX_DIRTY) {
            (Some(l), false) => {
                counters::clone_snapshot();
                l.to_vec()
            }
            _ => Vec::new(),
        };
        if full
            || dirty.len() > MAX_DIRTY
            || last.is_none()
            || !dirty
                .iter()
                .all(|d| splice_dir_with(&mut entries, &root, d, show_now))
        {
            entries = list_local_with(&root, show_now);
        }
        let entries: Arc<[TreeEntry]> = entries.into();
        full = false;
        dirty.clear();
        let ms = t0.elapsed().as_secs_f64() * 1000.;
        if !last.as_ref().is_some_and(|l| same_entries(l, &entries)) {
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
        if reload_wait {
            reload_wait = false;
            if !sink.send(TreeMsg::Reloaded) {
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
            if is_reload(&m) {
                // Relistado completo + vigilante nuevo (con su `Filter` sin caché): cubre un vigilante caído.
                reload_wait = true;
                full = true;
                first_event.get_or_insert_with(Instant::now);
                deb.hit();
                watcher = start_watch(sink);
                continue;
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

/// Cuánto se espera la respuesta de un listado por carpeta (el helper vivo responde en milisegundos).
const FETCH_TIMEOUT: Duration = Duration::from_secs(30);

/// Cambios pendientes del hilo WSL (story 88): debounce y carpetas afectadas.
struct Pend {
    deb: Debounce,
    first_event: Option<Instant>,
    /// Carpetas (absolutas) cuyo contenido cambió desde el último listado.
    dirty: HashSet<String>,
    /// Hay que relistar la raíz entera (rename, archivo de reglas, evento sin rutas utilizables).
    full: bool,
    /// El helper no re-registra un directorio renombrado (limitación v1) y, si cambian las reglas, el conjunto de
    /// carpetas vigiladas cambia: se renueva el `Watch`.
    need_rewatch: bool,
    /// Story 120: se pidió «Recargar»; el próximo relistado completo avisa con `TreeMsg::Reloaded`.
    reload: bool,
}
impl Pend {
    fn new() -> Self {
        Self {
            deb: Debounce::new(),
            first_event: None,
            dirty: HashSet::new(),
            full: false,
            need_rewatch: false,
            reload: false,
        }
    }
    /// Anota un evento del helper (las señales `on_fs`/`on_paths` las da quien llama).
    fn on_event(&mut self, event: &agm_proto::FsEvent, root: &str) {
        if !changes_tree(&event.kind, &event.paths) {
            return;
        }
        self.first_event.get_or_insert_with(Instant::now);
        self.deb.hit();
        let rules = event.paths.iter().any(|p| is_rules_file(Path::new(p)));
        if event.kind == "rename" || rules {
            self.need_rewatch = true;
            self.full = true;
        }
        if event.paths.is_empty() {
            self.full = true;
        }
        for p in &event.paths {
            match parent_dir(p) {
                Some(d) if rel_comps(root, &d).is_some() => {
                    self.dirty.insert(d);
                }
                _ => self.full = true,
            }
        }
    }
}

/// Lo que necesita un listado síncrono por carpeta.
struct Fetch<'a> {
    conn: &'a Conn,
    tx: &'a Sender<Msg>,
    rx: &'a Receiver<Msg>,
    watch_id: u32,
    sink: &'a Sink,
    root: &'a str,
    /// Story 113: listar también lo ignorado (ya combinado con la feature del helper).
    show: bool,
}

/// Pide `ListTree{path, max_depth}` y espera su respuesta; los eventos que llegan mientras tanto se anotan en `pend`.
fn fetch(
    cx: &Fetch<'_>,
    pend: &mut Pend,
    path: &str,
    depth: Option<u32>,
) -> Result<Vec<TreeEntry>, ListFail> {
    let Fetch {
        conn,
        tx,
        rx,
        watch_id,
        sink,
        root,
        show,
    } = *cx;
    counters::relist(root);
    let id = conn
        .request(tx, |c| c.list_tree_opts(path, true, depth, show))
        .map_err(|_| ListFail::Down)?;
    let mut acc: Vec<TreeEntry> = Vec::new();
    let end = Instant::now() + FETCH_TIMEOUT;
    loop {
        let m = match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok(m) => m,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                conn.forget(id);
                return Err(ListFail::Down);
            }
            Err(_) => return Err(ListFail::Stop),
        };
        if is_stop(&m) {
            conn.forget(id);
            return Err(ListFail::Stop);
        }
        match m {
            Msg::Unknown { ty: HELPER_DIED } if conn.is_dead() => return Err(ListFail::Down),
            Msg::TreeBatch { id: i, entries } if i == id => acc.extend(entries),
            Msg::TreeDone { id: i, .. } if i == id => {
                conn.forget(id);
                agm_tree::order(&mut acc);
                return Ok(acc);
            }
            Msg::Error { id: i, .. } if i == id => {
                conn.forget(id);
                return Err(ListFail::Missing);
            }
            Msg::FsEvent { id: i, event } if i == watch_id => {
                if let Some(f) = &sink.on_fs {
                    f();
                }
                if let Some(f) = &sink.on_paths {
                    f(&event.paths);
                }
                pend.on_event(&event, root);
            }
            Msg::Error { id: i, message, .. } if i == watch_id => {
                sink.send(TreeMsg::Error(message));
            }
            _ => {}
        }
    }
}

/// Publica `entries` si difieren de `last` (`Arc::ptr_eq` + longitud antes de la igualdad profunda). `false` si la UI
/// ya no escucha.
fn publish(
    sink: &Sink,
    last: &mut Option<Arc<[TreeEntry]>>,
    entries: Arc<[TreeEntry]>,
    ms: f64,
    refresh: bool,
    since_event_ms: f64,
) -> bool {
    if last.as_ref().is_some_and(|l| same_entries(l, &entries)) {
        return true;
    }
    *last = Some(entries.clone());
    sink.send(TreeMsg::Snapshot {
        entries,
        ms,
        refresh,
        since_event_ms,
    })
}

fn run_wsl(
    pool: &HelperPool,
    distro: &str,
    path: &str,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    sink: &Sink,
    show: &AtomicBool,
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
                if pause(&rx, backoff, sink) {
                    return;
                }
                backoff = (backoff * 2).min(BACKOFF_MAX);
                continue 'connect;
            }
        };
        announced_err = false;
        // Una petición fallida = tubería rota: `request` ya marcó la conexión como muerta; se reintenta con backoff.
        // Story 113: sin la feature `tree_ignored` no se envía el campo y se avisa (una vez por conexión).
        let ign_ok = lock_ok(&conn.client).has_tree_ignored();
        let mut warned_ign = false;
        let want = |warned: &mut bool| -> bool {
            let on = show.load(Ordering::SeqCst);
            if on && !ign_ok && !std::mem::replace(warned, true) {
                sink.send(TreeMsg::Warn(IGNORED_NEEDS_HELPER_UPDATE.into()));
            }
            on && ign_ok
        };
        let Ok(mut watch_id) = conn.request(&tx, |c| c.watch_opts(path, want(&mut warned_ign)))
        else {
            if pause(&rx, backoff, sink) {
                return;
            }
            backoff = (backoff * 2).min(BACKOFF_MAX);
            continue 'connect;
        };
        // Helper con `tree_depth` ⇒ refresco por carpetas; sin ella (helper antiguo, R60) se relista la raíz.
        let incremental_ok = lock_ok(&conn.client).has_tree_depth();
        let mut list_id: Option<u32>;
        let mut acc: Vec<TreeEntry> = Vec::new();
        let mut last: Option<Arc<[TreeEntry]>> = None;
        let mut pend = Pend::new();
        let mut pending_since: Option<Instant> = None;
        let mut refresh = false;
        // Recarga cuyo listado está en curso (se avisa al publicarlo).
        let mut reload_wait = false;
        // primer listado
        counters::relist(path);
        match conn.request(&tx, |c| {
            c.list_tree_opts(path, true, None, want(&mut warned_ign))
        }) {
            Ok(id) => list_id = Some(id),
            Err(_) => {
                if pause(&rx, backoff, sink) {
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
                if let Some(d) = pend.deb.wait() {
                    if d.is_zero() {
                        let dirty = std::mem::take(&mut pend.dirty);
                        let full = std::mem::take(&mut pend.full);
                        let rewatch = std::mem::take(&mut pend.need_rewatch);
                        if std::mem::take(&mut pend.reload) {
                            reload_wait = true;
                        }
                        pend.deb = Debounce::new();
                        pending_since = pend.first_event.take();
                        list_started = Instant::now();
                        let mut done_incremental = false;
                        let base = last.clone().filter(|_| {
                            incremental_ok && !full && !dirty.is_empty() && dirty.len() <= MAX_DIRTY
                        });
                        if let Some(l) = base {
                            counters::clone_snapshot();
                            let mut v = l.to_vec();
                            let cx = Fetch {
                                conn: &conn,
                                tx: &tx,
                                rx: &rx,
                                watch_id,
                                sink,
                                root: path,
                                show: want(&mut warned_ign),
                            };
                            let r = refresh_dirs(&mut v, path, &dirty, &mut |p, depth| {
                                fetch(&cx, &mut pend, p, depth)
                            });
                            match r {
                                Ok(()) => {
                                    done_incremental = true;
                                    let ms = list_started.elapsed().as_secs_f64() * 1000.;
                                    let since = pending_since
                                        .map_or(0., |t| t.elapsed().as_secs_f64() * 1000.);
                                    if !publish(sink, &mut last, v.into(), ms, true, since) {
                                        conn.unwatch(watch_id);
                                        return;
                                    }
                                    if std::mem::take(&mut reload_wait)
                                        && !sink.send(TreeMsg::Reloaded)
                                    {
                                        conn.unwatch(watch_id);
                                        return;
                                    }
                                    pending_since = None;
                                }
                                Err(ListFail::Stop) => {
                                    conn.unwatch(watch_id);
                                    return;
                                }
                                Err(ListFail::Down) => break,
                                // no se pudo empalmar: relista la raíz
                                Err(ListFail::Missing) => {}
                            }
                        }
                        if !done_incremental {
                            acc.clear();
                            list_started = Instant::now();
                            if rewatch {
                                conn.unwatch(watch_id);
                                match conn
                                    .request(&tx, |c| c.watch_opts(path, want(&mut warned_ign)))
                                {
                                    Ok(id) => watch_id = id,
                                    Err(_) => break,
                                }
                            }
                            counters::relist(path);
                            match conn.request(&tx, |c| {
                                c.list_tree_opts(path, true, None, want(&mut warned_ign))
                            }) {
                                Ok(id) => list_id = Some(id),
                                Err(_) => break,
                            }
                        }
                    }
                }
            }
            let m = match (list_id, pend.deb.wait()) {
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
                    let since = pending_since.map_or(0., |t| t.elapsed().as_secs_f64() * 1000.);
                    let ms = list_started.elapsed().as_secs_f64() * 1000.;
                    if !publish(sink, &mut last, entries.into(), ms, refresh, since) {
                        conn.unwatch(watch_id);
                        return;
                    }
                    if std::mem::take(&mut reload_wait) && !sink.send(TreeMsg::Reloaded) {
                        conn.unwatch(watch_id);
                        return;
                    }
                    refresh = true;
                    pending_since = None;
                }
                m if is_reload(&m) => {
                    pend.full = true;
                    pend.need_rewatch = true;
                    pend.reload = true;
                    pend.first_event.get_or_insert_with(Instant::now);
                    pend.deb.hit();
                }
                Msg::FsEvent { id, event } if id == watch_id => {
                    if let Some(f) = &sink.on_fs {
                        f();
                    }
                    if let Some(f) = &sink.on_paths {
                        f(&event.paths);
                    }
                    pend.on_event(&event, path);
                }
                Msg::Error { id, message, .. } if Some(id) == list_id || id == watch_id => {
                    sink.send(TreeMsg::Error(message));
                    if Some(id) == list_id {
                        list_id = None;
                        reload_wait = false;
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
        if pause(&rx, backoff, sink) {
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
            ignored: false,
            name: name.into(),
        }
    }

    // ---- story 114: filtro, ignorados y patrones sobre lo ya cargado
    use crate::treefilter::{PatternSet, TreeFilter};

    fn ei(depth: u16, is_dir: bool, name: &str, ignored: bool) -> TreeEntry {
        TreeEntry {
            is_dir,
            depth,
            ignored,
            name: name.into(),
        }
    }
    fn filt(q: &str, hide: bool, pats: &[&str]) -> TreeFilter {
        let p: Vec<String> = pats.iter().map(|s| s.to_string()).collect();
        TreeFilter::new(q, hide, Arc::new(PatternSet::new(&p)))
    }
    fn paths(m: &TreeModel) -> Vec<String> {
        m.rows().iter().map(|r| r.path.to_string()).collect()
    }
    fn model114() -> TreeModel {
        let mut m = TreeModel::default();
        m.set_entries(vec![
            ei(0, true, "src", false),
            ei(1, true, "tabs", false),
            ei(2, false, "render.rs", false),
            ei(1, false, "main.rs", false),
            ei(0, true, "target", true),
            ei(1, false, "x.o", true),
            ei(0, false, "Tabla.md", false),
            ei(0, false, "captura-1.png", true),
        ]);
        m
    }

    #[test]
    fn filtro_deja_coincidencias_y_ancestros_sin_tocar_las_expandidas() {
        let mut m = model114();
        assert_eq!(paths(&m), ["src", "target", "Tabla.md", "captura-1.png"]);
        assert!(m.set_filter(filt("tab", false, &[])));
        // «src» y «tabs» se abren solas (hay coincidencia dentro de «tabs»? no: «tabs» coincide, «render.rs» no)
        assert_eq!(paths(&m), ["src", "src/tabs", "Tabla.md"]);
        assert!(m.set_filter(filt("render", false, &[])));
        assert_eq!(paths(&m), ["src", "src/tabs", "src/tabs/render.rs"]);
        assert!(
            !m.set_filter(filt("render", false, &[])),
            "mismo filtro: nada que hacer"
        );
        // cerrar el texto devuelve el estado de antes (las carpetas no quedaron expandidas)
        assert!(m.set_filter(TreeFilter::default()));
        assert_eq!(paths(&m), ["src", "target", "Tabla.md", "captura-1.png"]);
    }

    #[test]
    fn cerrar_una_carpeta_con_texto_no_la_cierra_sin_texto() {
        let mut m = model114();
        m.set_filter(filt("render", false, &[]));
        assert!(m.toggle("src/tabs"));
        assert_eq!(paths(&m), ["src", "src/tabs"]);
        assert!(m.toggle("src/tabs"));
        assert_eq!(paths(&m), ["src", "src/tabs", "src/tabs/render.rs"]);
        m.set_filter(TreeFilter::default());
        assert!(!m.is_expanded("src") && !m.is_expanded("src/tabs"));
    }

    #[test]
    fn ocultar_ignorados_y_patrones_al_instante() {
        let mut m = model114();
        m.set_filter(filt("", true, &[]));
        assert_eq!(paths(&m), ["src", "Tabla.md"]);
        m.set_filter(filt("", false, &[]));
        assert_eq!(paths(&m), ["src", "target", "Tabla.md", "captura-1.png"]);
        assert!(
            m.rows()
                .iter()
                .find(|r| &*r.path == "target")
                .unwrap()
                .ignored
        );
        m.set_filter(filt("", false, &["*.png", "target"]));
        assert_eq!(paths(&m), ["src", "Tabla.md"]);
        m.set_filter(filt("", false, &["{roto"]));
        assert_eq!(
            m.rows().len(),
            4,
            "un patrón inválido no oculta nada ni entra en pánico"
        );
    }

    #[test]
    fn la_seleccion_se_poda_con_lo_que_el_filtro_deja_fuera() {
        let mut m = model114();
        let want: HashSet<String> = ["src/main.rs", "Tabla.md", "target/x.o", "ya-no-existe"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        // sin filtro: presentes aunque estén en carpetas colapsadas (comportamiento de siempre)
        assert_eq!(m.paths_present(&want).len(), 3);
        m.set_filter(filt("tabla", true, &[]));
        let p = m.paths_present(&want);
        assert_eq!(p.len(), 1);
        assert!(p.contains("Tabla.md"));
        m.set_filter(filt("", true, &[]));
        let p = m.paths_present(&want);
        assert!(p.contains("src/main.rs") && p.contains("Tabla.md") && !p.contains("target/x.o"));
    }

    /// AC4 de FR-89 con el modelo completo (filtro + filas), también en depuración: < 50 ms por pulsación.
    #[test]
    fn filtrar_50000_entradas_cuesta_menos_de_50_ms_por_pulsacion() {
        let mut v = Vec::with_capacity(50_100);
        for d in 0..500 {
            v.push(ei(0, true, &format!("carpeta{d}"), d % 7 == 0));
            for f in 0..99 {
                let n = if f % 11 == 0 {
                    format!("Tabla_{d}_{f}.rs")
                } else {
                    format!("archivo_{d}_{f}.txt")
                };
                v.push(ei(1, false, &n, d % 7 == 0));
            }
        }
        let mut m0 = TreeModel::default();
        m0.set_entries(v.clone());
        let m = std::cell::RefCell::new(m0);
        let p = ["*.log", "node_modules", "target", "build/"];
        let mut worst = 0f64;
        for typed in ["t", "ta", "tab", "tabl", "tabla", "tabl", "tab"] {
            let ms = crate::treefilter::tests::budget_check(
                &format!("«{typed}»"),
                &v,
                // alternar con otro texto para que cada intento reconstruya de verdad
                |k| {
                    m.borrow_mut()
                        .set_filter(filt(if k % 2 == 0 { "zz" } else { "qq" }, true, &p));
                },
                || {
                    assert!(m.borrow_mut().set_filter(filt(typed, true, &p)));
                },
            );
            worst = worst.max(ms);
        }
        eprintln!("filtro 114: peor pulsación {worst:.1} ms con 50 000 entradas");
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
    fn story_124_contador_y_contenido_filtrado() {
        use crate::treefilter::{PatternSet, TreeFilter};
        let mut m = TreeModel::default();
        m.set_entries(sample());
        assert_eq!((m.kept_len(), m.filtered_under("a")), (5, false));
        let pats = Arc::new(PatternSet::new(&["y.rs".to_string()]));
        m.set_filter(TreeFilter::new("", false, pats));
        assert_eq!(m.kept_len(), 4);
        assert!(m.filtered_under("a/b"), "a/b contiene y.rs filtrado");
        assert!(m.filtered_under("a"), "a lo contiene más abajo");
        assert!(!m.filtered_under("zz"));
        m.set_filter(TreeFilter::new("x.r", false, Arc::default()));
        assert_eq!(m.kept_len(), 2, "x.rs y su ancestro");
        assert!(m.filtered_under("a"));
    }

    #[test]
    fn model_colapsado_solo_muestra_la_raiz() {
        let mut m = TreeModel::default();
        m.set_entries(sample());
        let names: Vec<_> = m.rows().iter().map(|r| r.name()).collect();
        assert_eq!(names, ["a", "z.md"]);
        assert_eq!(m.len(), 5);
    }

    #[test]
    fn model_expandir_perezoso_y_rutas() {
        let mut m = TreeModel::default();
        m.set_entries(sample());
        assert!(m.toggle("a"));
        let paths: Vec<_> = m.rows().iter().map(|r| &*r.path).collect();
        assert_eq!(paths, ["a", "a/x.rs", "a/b", "z.md"]);
        assert!(m.toggle("a/b"));
        let paths: Vec<_> = m.rows().iter().map(|r| &*r.path).collect();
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
        assert!(m.rows().iter().any(|r| &*r.path == "a/nuevo.rs"));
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
        let paths: Vec<_> = m.rows().iter().map(|r| &*r.path).collect();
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
            ignored: false,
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
            ignored: false,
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
                } if r == refresh => return (entries.to_vec(), ms, since_event_ms),
                TreeMsg::Snapshot { .. } | TreeMsg::Warn(_) | TreeMsg::Reloaded => {}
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
                Ok(TreeMsg::Snapshot { entries, .. }) if ok(&entries) => {
                    return Some(entries.to_vec())
                }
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

    /// Story 120: `reload` relista y avisa con `Reloaded` aunque nada haya cambiado, y un segundo `reload` tras crear
    /// un archivo lo muestra.
    fn recarga_relista_y_avisa(root: Root, dir: &Path) {
        fs::write(dir.join("a.rs"), "").unwrap();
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
        wait_snapshot(&h, 10, |v| v.iter().any(|e| e.name == "a.rs")).expect("sin snapshot");
        h.reload();
        let end = Instant::now() + Duration::from_secs(10);
        let mut got = false;
        while Instant::now() < end && !got {
            got = matches!(
                h.rx.recv_timeout(Duration::from_millis(200)),
                Ok(TreeMsg::Reloaded)
            );
        }
        assert!(got, "sin aviso de recarga sin cambios");
        fs::write(dir.join("b.rs"), "").unwrap();
        h.reload();
        let mut seen = false;
        let end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < end {
            match h.rx.recv_timeout(Duration::from_millis(200)) {
                Ok(TreeMsg::Snapshot { entries, .. }) => {
                    seen |= entries.iter().any(|e| e.name == "b.rs")
                }
                Ok(TreeMsg::Reloaded) => break,
                _ => {}
            }
        }
        assert!(seen, "la recarga no mostró el archivo nuevo");
    }

    #[test]
    fn local_recarga_relista_y_avisa() {
        let d = tmp();
        recarga_relista_y_avisa(
            Root::Local {
                path: d.path().to_string_lossy().into(),
            },
            d.path(),
        );
    }

    #[test]
    #[cfg_attr(windows, ignore = "helper Linux local: en Windows ver windows_wsl_*")]
    fn wsl_recarga_relista_y_avisa() {
        let d = tmp();
        recarga_relista_y_avisa(
            Root::Wsl {
                distro: "X".into(),
                path: d.path().to_string_lossy().into(),
            },
            d.path(),
        );
    }

    /// Story 120 (S299): una recarga pedida durante el backoff de reconexión recibe respuesta inmediata.
    #[test]
    fn recarga_durante_backoff_responde_error() {
        let d = tmp();
        let pool = HelperPool::with_spawner(Box::new(|_| {
            Err(HelperError::Shared("sin helper (test)".into()))
        }));
        let h = spawn_tree(
            Root::Wsl {
                distro: "X".into(),
                path: d.path().to_string_lossy().into(),
            },
            pool,
            Arc::new(|| {}),
        );
        // Primer error: el de conexión; luego la recarga cae en la pausa de backoff.
        assert!(matches!(
            h.rx.recv_timeout(Duration::from_secs(5)),
            Ok(TreeMsg::Error(_))
        ));
        h.reload();
        let t = Instant::now();
        match h.rx.recv_timeout(Duration::from_secs(5)) {
            Ok(TreeMsg::Error(e)) => assert_eq!(e, RELOAD_RECONNECTING),
            o => panic!("sin respuesta a la recarga: {o:?}"),
        }
        assert!(t.elapsed() < Duration::from_millis(400), "no fue inmediata");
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
        assert!(!i.branch.is_empty());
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

    // ---- Story 88 (FR-72): árbol WSL incremental ------------------------------------------------

    /// Lista desde el disco como lo haría el helper (`max_depth = 1` ⇒ hijos directos) y anota cada petición.
    #[cfg(unix)]
    fn fs_lister<'a>(
        calls: &'a std::cell::RefCell<Vec<(String, Option<u32>)>>,
    ) -> impl FnMut(&str, Option<u32>) -> Result<Vec<TreeEntry>, ListFail> + 'a {
        fs_lister_with(calls, false)
    }

    #[cfg(unix)]
    fn fs_lister_with<'a>(
        calls: &'a std::cell::RefCell<Vec<(String, Option<u32>)>>,
        show: bool,
    ) -> impl FnMut(&str, Option<u32>) -> Result<Vec<TreeEntry>, ListFail> + 'a {
        move |p, d| {
            calls.borrow_mut().push((p.to_string(), d));
            let path = Path::new(p);
            if !path.is_dir() {
                return Err(ListFail::Missing);
            }
            Ok(if d == Some(1) {
                list_children(path, show)
            } else {
                list_local_with(path, show)
            })
        }
    }

    #[cfg(unix)]
    fn dirty_of(root: &str, rels: &[&str]) -> HashSet<String> {
        rels.iter()
            .map(|r| {
                if r.is_empty() {
                    root.to_string()
                } else {
                    format!("{root}/{r}")
                }
            })
            .collect()
    }

    #[test]
    #[cfg(unix)]
    fn incremental_un_evento_en_a_b_solo_relista_a_b() {
        let d = tmp();
        let root = d.path().to_str().unwrap().to_string();
        fs::create_dir_all(d.path().join("a/b/c")).unwrap();
        fs::create_dir_all(d.path().join("z")).unwrap();
        fs::write(d.path().join("a/b/f.rs"), "").unwrap();
        fs::write(d.path().join("a/b/c/deep.rs"), "").unwrap();
        let mut e = list_local(d.path());
        fs::write(d.path().join("a/b/g.rs"), "").unwrap();
        let calls = std::cell::RefCell::new(Vec::new());
        refresh_dirs(
            &mut e,
            &root,
            &dirty_of(&root, &["a/b"]),
            &mut fs_lister(&calls),
        )
        .unwrap();
        assert_eq!(*calls.borrow(), [(format!("{root}/a/b"), Some(1))]);
        assert_eq!(e, list_local(d.path()));
        // carpeta nueva con eventos dentro: se lista entera UNA vez (no la raíz) y los eventos de dentro se saltan
        fs::create_dir_all(d.path().join("a/b/n/m")).unwrap();
        fs::write(d.path().join("a/b/n/m/x.rs"), "").unwrap();
        calls.borrow_mut().clear();
        refresh_dirs(
            &mut e,
            &root,
            &dirty_of(&root, &["a/b", "a/b/n", "a/b/n/m"]),
            &mut fs_lister(&calls),
        )
        .unwrap();
        assert_eq!(
            *calls.borrow(),
            [
                (format!("{root}/a/b"), Some(1)),
                (format!("{root}/a/b/n"), None)
            ]
        );
        assert_eq!(e, list_local(d.path()));
        // eventos solo dentro de una carpeta nueva: sube al padre que sí está y lista la nueva entera
        fs::create_dir_all(d.path().join("z/new")).unwrap();
        fs::write(d.path().join("z/new/q.rs"), "").unwrap();
        calls.borrow_mut().clear();
        refresh_dirs(
            &mut e,
            &root,
            &dirty_of(&root, &["z/new"]),
            &mut fs_lister(&calls),
        )
        .unwrap();
        assert_eq!(
            *calls.borrow(),
            [
                (format!("{root}/z"), Some(1)),
                (format!("{root}/z/new"), None)
            ]
        );
        assert_eq!(e, list_local(d.path()));
        // carpeta borrada: el evento de dentro (padre desaparecido) sube a su padre y se limpia
        fs::remove_dir_all(d.path().join("a/b")).unwrap();
        refresh_dirs(
            &mut e,
            &root,
            &dirty_of(&root, &["a/b", "a"]),
            &mut fs_lister(&calls),
        )
        .unwrap();
        assert_eq!(e, list_local(d.path()));
    }

    /// Generador pseudoaleatorio determinista (sin dependencias).
    #[cfg(unix)]
    struct Lcg(u64);
    #[cfg(unix)]
    impl Lcg {
        fn next(&mut self, n: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((self.0 >> 33) as usize) % n
        }
    }

    /// FR-72 AC4: tras secuencias aleatorias de ráfagas (crear/borrar/mover carpetas con hijos, ficheros y carpetas
    /// ignoradas) el árbol incremental es idéntico a la relista completa.
    #[test]
    #[cfg(unix)]
    fn incremental_equivale_al_listado_completo_en_secuencias_aleatorias() {
        const NAMES: [&str; 6] = ["a", "b", "c", "ign", "x.rs", "y"];
        fn pick(rng: &mut Lcg) -> String {
            let n = 1 + rng.next(3);
            (0..n)
                .map(|_| NAMES[rng.next(NAMES.len())])
                .collect::<Vec<_>>()
                .join("/")
        }
        for seed in 1..=12u64 {
            let d = tmp();
            let root = d.path().to_str().unwrap().to_string();
            fs::write(d.path().join(".gitignore"), "ign/\n").unwrap();
            let mut rng = Lcg(seed * 7919);
            let mut e = list_local(d.path());
            for step in 0..60 {
                let mut dirty: HashSet<String> = HashSet::new();
                let mut log: Vec<String> = Vec::new();
                let mut full = false;
                for _ in 0..1 + rng.next(4) {
                    let rel = pick(&mut rng);
                    let p = d.path().join(&rel);
                    let mut touched = vec![rel.clone()];
                    let op = rng.next(6);
                    // `mkdir -p`: cada nivel creado avisa a su padre
                    let prefixes = |r: &str| -> Vec<String> {
                        let c: Vec<&str> = r.split('/').collect();
                        (1..c.len()).map(|n| c[..n].join("/")).collect()
                    };
                    if matches!(op, 0 | 1 | 4) {
                        touched.extend(prefixes(&rel));
                    }
                    log.push(format!("op{op} {rel}"));
                    match op {
                        0 => {
                            let _ = fs::create_dir_all(&p);
                            let _ = fs::write(p.join("hijo.rs"), "");
                            touched.push(format!("{rel}/hijo.rs")); // el vigilante avisa también de lo de dentro
                        }
                        1 => {
                            if let Some(par) = p.parent() {
                                let _ = fs::create_dir_all(par);
                            }
                            let _ = fs::write(&p, "");
                        }
                        2 => {
                            // `rm -r`: el vigilante avisa de cada descendiente que desaparece
                            for r in agm_tree::walker(&p, true, None).flatten() {
                                if let Ok(sub) = r.path().strip_prefix(d.path()) {
                                    touched.push(sub.to_string_lossy().into_owned());
                                }
                            }
                            let _ = fs::remove_dir_all(&p).or_else(|_| fs::remove_file(&p));
                        }
                        3 => {
                            // mover/renombrar (carpeta con hijos): cambian el padre de origen y el de destino
                            let to = pick(&mut rng);
                            log.push(format!("  -> {to}"));
                            let q = d.path().join(&to);
                            if let Some(par) = q.parent() {
                                let _ = fs::create_dir_all(par);
                            }
                            touched.extend(prefixes(&to));
                            // un `rename` relista la raíz entera (el hilo no empalma)
                            full = true;
                            if fs::rename(&p, &q).is_ok() {
                                touched.push(to);
                            }
                        }
                        4 => {
                            let _ = fs::create_dir_all(p.join("sub/hondo"));
                            let _ = fs::write(p.join("sub/hondo/z.md"), "");
                            touched.extend([
                                format!("{rel}/sub"),
                                format!("{rel}/sub/hondo"),
                                format!("{rel}/sub/hondo/z.md"),
                            ]);
                        }
                        _ => {
                            let _ = fs::remove_file(&p);
                        }
                    }
                    for t in touched {
                        dirty.insert(parent_dir(&format!("{root}/{t}")).unwrap());
                    }
                }
                let calls = std::cell::RefCell::new(Vec::new());
                if full || refresh_dirs(&mut e, &root, &dirty, &mut fs_lister(&calls)).is_err() {
                    e = list_local(d.path()); // el hilo relistaría la raíz
                }
                assert_eq!(
                    e,
                    list_local(d.path()),
                    "semilla {seed}, paso {step}: incremental != completo; {log:?}; dirty {dirty:?}"
                );
            }
        }
    }

    #[test]
    fn pend_decide_relista_raiz_con_rename_reglas_o_sin_rutas() {
        let root = "/r";
        let ev = |kind: &str, paths: &[&str]| agm_proto::FsEvent {
            kind: kind.into(),
            paths: paths.iter().map(|p| p.to_string()).collect(),
        };
        let mut p = Pend::new();
        p.on_event(&ev("modify", &["/r/a/f.rs"]), root);
        assert!(p.dirty.is_empty() && !p.full && p.first_event.is_none());
        p.on_event(
            &ev("create", &["/r/a/b/f.rs", "/r/a/b/g.rs", "/r/h.rs"]),
            root,
        );
        let mut d: Vec<_> = p.dirty.iter().cloned().collect();
        d.sort();
        assert_eq!(d, ["/r", "/r/a/b"]);
        assert!(!p.full && !p.need_rewatch);
        p.on_event(&ev("rename", &["/r/a/b"]), root);
        assert!(p.full && p.need_rewatch);
        let mut p = Pend::new();
        p.on_event(&ev("modify", &["/r/a/.gitignore"]), root);
        assert!(p.full && p.need_rewatch);
        let mut p = Pend::new();
        p.on_event(&ev("create", &[]), root);
        assert!(p.full);
        let mut p = Pend::new();
        p.on_event(&ev("create", &["/otra/f"]), root);
        assert!(p.full, "una ruta fuera de la raíz no se puede empalmar");
    }

    #[test]
    fn rebuild_comparte_las_rutas_y_no_reconstruye_si_no_cambia() {
        let mut m = TreeModel::default();
        let arc: Arc<[TreeEntry]> = sample().into();
        m.set_entries(arc.clone());
        m.toggle("a");
        let rows_ptr = m.rows().as_ptr();
        let path_a = m.rows()[0].path.clone();
        m.set_entries(arc.clone()); // mismo Arc: nada que hacer
        assert_eq!(m.rows().as_ptr(), rows_ptr);
        m.set_entries(sample()); // igual en contenido: tampoco
        assert_eq!(m.rows().as_ptr(), rows_ptr);
        assert!(Arc::ptr_eq(&path_a, &m.rows()[0].path));
        let r = &m.rows()[1];
        assert_eq!((&*r.path, r.name()), ("a/x.rs", "x.rs"));
        // clonar una fila no copia la ruta
        assert!(Arc::ptr_eq(&r.path, &r.clone().path));
        // reconstruido con cambios: se conservan los expandidos y las rutas de varios niveles
        let mut n = sample();
        n.push(e(0, true, "w"));
        n.push(e(1, true, "q"));
        n.push(e(2, false, "deep.rs"));
        m.set_entries(n);
        m.toggle("w");
        m.toggle("w/q");
        let paths: Vec<_> = m.rows().iter().map(|r| &*r.path).collect();
        assert_eq!(
            paths,
            ["a", "a/x.rs", "a/b", "z.md", "w", "w/q", "w/q/deep.rs"]
        );
        assert_eq!(m.rows()[6].name(), "deep.rs");
    }

    #[test]
    #[cfg(unix)]
    fn diagnostico_176_usa_el_helper_del_pool_y_descarta_su_informe_al_invalidar() {
        let bin = helper_bin().unwrap();
        let pool = HelperPool::with_spawner(Box::new(move |_| {
            HelperClient::spawn_isolated(&bin, "test")
        }));
        assert_eq!(pool.connected_report("X"), None);
        assert_eq!(pool.spawned(), 0);
        let (version, features) = pool.helper_info("X").unwrap();
        let mut hello = pool.connected_report("X").unwrap();
        assert!(hello.build.is_none() && hello.missing_functions().is_empty());
        assert_eq!((&hello.version, &hello.features), (&version, &features));
        let report = pool.helper_report("X").unwrap();
        let hash = report.build.as_ref().unwrap();
        assert!(hash.len() == 12 && hash.bytes().all(|b| b.is_ascii_hexdigit()));
        hello.build = report.build.clone();
        assert_eq!(report, hello);
        assert_eq!(pool.spawned(), 1);
        pool.invalidate("X");
        assert_eq!(pool.connected_report("X"), None);
    }

    #[test]
    #[cfg_attr(windows, ignore = "helper Linux local")]
    fn wsl_evento_local_no_relista_la_raiz_y_equivale_al_completo() {
        let Some(bin) = helper_bin() else { return };
        let d = tmp();
        let root = d.path().to_string_lossy().to_string();
        fs::create_dir_all(d.path().join("a/b")).unwrap();
        fs::create_dir_all(d.path().join("otra")).unwrap();
        fs::write(d.path().join("a/b/f.rs"), "").unwrap();
        let pool = HelperPool::with_spawner(Box::new(move |_| {
            HelperClient::spawn_isolated(&bin, "test")
        }));
        let h = spawn_tree(
            Root::Wsl {
                distro: "X".into(),
                path: root.clone(),
            },
            pool,
            Arc::new(|| {}),
        );
        let (v, _, _) = collect_snapshot(&h, false);
        assert_eq!(v, list_local(d.path()));
        assert_eq!(counters::relist_calls(&root), 1, "listado inicial");
        std::thread::sleep(Duration::from_millis(300));
        fs::write(d.path().join("a/b/g.rs"), "").unwrap();
        let (v, _, _) = collect_snapshot(&h, true);
        assert_eq!(v, list_local(d.path()));
        assert!(v.iter().any(|e| e.name == "g.rs"));
        assert_eq!(
            counters::relist_calls(&root),
            2,
            "un evento en a/b relista solo a/b (una petición), no la raíz"
        );
        // carpeta nueva con hijos: converge al listado completo
        fs::create_dir_all(d.path().join("otra/n/m")).unwrap();
        fs::write(d.path().join("otra/n/m/z.rs"), "").unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let (v, _, _) = collect_snapshot(&h, true);
            if v == list_local(d.path()) && v.iter().any(|e| e.name == "z.rs") {
                break;
            }
            assert!(Instant::now() < end, "no convergió");
        }
    }

    #[test]
    #[cfg_attr(windows, ignore = "helper Linux local")]
    fn wsl_helper_antiguo_sin_tree_depth_relista_la_raiz() {
        let Some(bin) = helper_bin() else { return };
        let d = tmp();
        let root = d.path().to_string_lossy().to_string();
        fs::create_dir_all(d.path().join("a/b")).unwrap();
        let pool = HelperPool::with_spawner(Box::new(move |_| {
            let mut c = HelperClient::spawn_isolated(&bin, "test")?;
            c.features.retain(|f| f != agm_proto::FEATURE_TREE_DEPTH);
            Ok(c)
        }));
        let h = spawn_tree(
            Root::Wsl {
                distro: "X".into(),
                path: root.clone(),
            },
            pool,
            Arc::new(|| {}),
        );
        collect_snapshot(&h, false);
        std::thread::sleep(Duration::from_millis(300));
        fs::write(d.path().join("a/b/g.rs"), "").unwrap();
        let (v, _, _) = collect_snapshot(&h, true);
        assert_eq!(v, list_local(d.path()));
        assert_eq!(
            counters::relist_calls(&root),
            2,
            "inicial + relista de la raíz entera, sin error"
        );
    }

    /// QA 88 (riesgo 1): eventos inotify REALES del helper (no modelados) sobre un árbol temporal; tras cada operación el
    /// árbol publicado debe quedar idéntico al listado completo (crear/borrar/mover carpetas con hijos, borrar y recrear
    /// con el mismo nombre, mover desde/hacia fuera de la raíz, carpetas ignoradas, symlinks a carpetas, reglas).
    #[test]
    #[cfg(unix)]
    fn qa88_wsl_eventos_reales_convergen_al_listado_completo() {
        use std::os::unix::fs::symlink;
        let Some(bin) = helper_bin() else { return };
        let d = tmp();
        let fuera = tmp();
        let root = d.path().to_string_lossy().to_string();
        let r = d.path();
        fs::create_dir_all(r.join("a/b")).unwrap();
        fs::create_dir_all(r.join("z")).unwrap();
        fs::write(r.join("a/b/f.rs"), "").unwrap();
        fs::write(r.join(".gitignore"), "ign/\n*.log\n").unwrap();
        let pool = HelperPool::with_spawner(Box::new(move |_| {
            HelperClient::spawn_isolated(&bin, "test")
        }));
        let h = spawn_tree(
            Root::Wsl {
                distro: "X".into(),
                path: root.clone(),
            },
            pool,
            Arc::new(|| {}),
        );
        let (mut cur, _, _) = collect_snapshot(&h, false);
        let settle = |cur: &mut Vec<TreeEntry>, what: &str| {
            // espera a que el árbol se quede quieto y compara con el listado completo
            while let Ok(m) = h.rx.recv_timeout(Duration::from_millis(1500)) {
                if let TreeMsg::Snapshot { entries, .. } = m {
                    *cur = entries.to_vec();
                }
            }
            assert_eq!(*cur, list_local(r), "QA88 divergencia tras: {what}");
        };
        std::thread::sleep(Duration::from_millis(400));
        // 1) carpeta nueva con hijos
        fs::create_dir_all(r.join("n1/m/k")).unwrap();
        fs::write(r.join("n1/m/k/x.rs"), "").unwrap();
        settle(&mut cur, "crear carpeta con hijos");
        // 2) borrar carpeta con hijos
        fs::remove_dir_all(r.join("n1")).unwrap();
        settle(&mut cur, "borrar carpeta con hijos");
        // 3) mover carpeta entre dos subcarpetas
        fs::rename(r.join("a/b"), r.join("z/b")).unwrap();
        settle(&mut cur, "mover a/b -> z/b");
        // 4) borrar y recrear con el mismo nombre
        fs::remove_dir_all(r.join("z/b")).unwrap();
        fs::create_dir_all(r.join("z/b/otro")).unwrap();
        fs::write(r.join("z/b/otro/nuevo.rs"), "").unwrap();
        settle(&mut cur, "borrar y recrear z/b");
        // 5) mover desde fuera hacia dentro y al revés
        fs::create_dir_all(fuera.path().join("ext/sub")).unwrap();
        fs::write(fuera.path().join("ext/sub/e.rs"), "").unwrap();
        fs::rename(fuera.path().join("ext"), r.join("a/ext")).unwrap();
        settle(&mut cur, "mover desde fuera de la raíz");
        fs::write(r.join("a/ext/sub/despues.rs"), "").unwrap();
        settle(&mut cur, "fichero nuevo dentro de lo movido desde fuera");
        fs::rename(r.join("a/ext"), fuera.path().join("ext2")).unwrap();
        settle(&mut cur, "mover hacia fuera de la raíz");
        // 6) carpetas ignoradas
        fs::create_dir_all(r.join("ign/q")).unwrap();
        fs::write(r.join("ign/q/i.rs"), "").unwrap();
        fs::write(r.join("z/t.log"), "").unwrap();
        fs::create_dir_all(r.join("z/ign")).unwrap();
        settle(&mut cur, "carpetas y ficheros ignorados");
        // 7) symlinks a carpetas
        symlink(r.join("z"), r.join("a/lnk")).unwrap();
        symlink(fuera.path(), r.join("lnk_fuera")).unwrap();
        settle(&mut cur, "symlinks a carpetas");
        fs::write(r.join("a/lnk/dentro_del_link.rs"), "").unwrap();
        settle(&mut cur, "escribir a través de un symlink");
        fs::remove_file(r.join("a/lnk")).unwrap();
        settle(&mut cur, "borrar symlink");
        // 8) cambio de reglas
        fs::write(r.join(".gitignore"), "*.log\n").unwrap();
        settle(&mut cur, "des-ignorar ign/");
        assert!(cur.iter().any(|e| e.name == "i.rs"));
        // 9) ráfaga mixta
        for i in 0..5 {
            fs::create_dir_all(r.join(format!("burst{i}/s"))).unwrap();
            fs::write(r.join(format!("burst{i}/s/f.rs")), "").unwrap();
        }
        fs::remove_dir_all(r.join("burst2")).unwrap();
        settle(&mut cur, "ráfaga");
    }

    // ---- Story 113 (FR-89 a): mostrar ignorados ---------------------------------------------------

    /// Espera snapshots hasta que `ok` se cumpla (o 10 s) y devuelve el último.
    fn until_snapshot(h: &TreeHandle, ok: impl Fn(&[TreeEntry]) -> bool) -> Vec<TreeEntry> {
        let end = Instant::now() + Duration::from_secs(10);
        let mut cur = Vec::new();
        while Instant::now() < end {
            match h.rx.recv_timeout(Duration::from_millis(200)) {
                Ok(TreeMsg::Snapshot { entries, .. }) => {
                    cur = entries.to_vec();
                    if ok(&cur) {
                        return cur;
                    }
                }
                Ok(TreeMsg::Error(e)) => eprintln!("until_snapshot: error: {e}"),
                _ => {}
            }
        }
        panic!(
            "sin el snapshot esperado: {:?}",
            cur.iter().map(|e| &e.name).collect::<Vec<_>>()
        );
    }

    fn proyecto_con_ignorados(r: &Path) {
        fs::create_dir_all(r.join(".git/info")).unwrap();
        fs::write(r.join(".git/info/exclude"), "captura-*.png\n").unwrap();
        fs::write(r.join(".gitignore"), "target/\nbuild/\n").unwrap();
        fs::create_dir_all(r.join("target/debug")).unwrap();
        fs::create_dir_all(r.join("src")).unwrap();
        fs::write(r.join("target/debug/o"), "").unwrap();
        fs::write(r.join("src/a.rs"), "").unwrap();
        fs::write(r.join("captura-1.png"), "").unwrap();
    }

    fn marca(v: &[TreeEntry], name: &str) -> Option<bool> {
        v.iter().find(|e| e.name == name).map(|e| e.ignored)
    }

    /// Por defecto (`show_ignored=false`) el listado es el de siempre y nada va marcado; con `true` aparece lo ignorado.
    #[test]
    fn list_local_show_ignored_marca_y_por_defecto_no_cambia() {
        let d = tmp();
        proyecto_con_ignorados(d.path());
        let base = list_local(d.path());
        assert_eq!(base, list_local_with(d.path(), false));
        assert!(base.iter().all(|e| !e.ignored));
        assert!(base
            .iter()
            .all(|e| e.name != "target" && e.name != "captura-1.png"));
        let todo = list_local_with(d.path(), true);
        assert_eq!(marca(&todo, "target"), Some(true));
        assert_eq!(marca(&todo, "captura-1.png"), Some(true));
        assert_eq!(marca(&todo, "src"), Some(false));
        assert_eq!(marca(&todo, "o"), Some(true));
        assert!(todo.iter().all(|e| e.name != ".git"));
    }

    /// Refrescos incrementales con `show_ignored`: idénticos a relistar (carpeta ignorada nueva incluida: su contenido va marcado).
    #[test]
    #[cfg(unix)]
    fn splice_con_show_ignored_equivale_a_relistar() {
        let d = tmp();
        let r = d.path();
        let root = r.to_str().unwrap().to_string();
        proyecto_con_ignorados(r);
        let mut e = list_local_with(r, true);
        // fichero ignorado nuevo en la raíz y carpeta ignorada nueva con contenido
        fs::write(r.join("captura-2.png"), "").unwrap();
        fs::create_dir_all(r.join("target/release/deps")).unwrap();
        fs::write(r.join("target/release/deps/x"), "").unwrap();
        let calls = std::cell::RefCell::new(Vec::new());
        refresh_dirs(
            &mut e,
            &root,
            &dirty_of(&root, &["", "target"]),
            &mut fs_lister_with(&calls, true),
        )
        .unwrap();
        assert_eq!(e, list_local_with(r, true));
        assert_eq!(marca(&e, "x"), Some(true));
        // un `.gitignore` anidado nuevo en `src` y un fichero ignorado ahí dentro (la raíz del listado es `src`)
        fs::write(r.join("src/.gitignore"), "*.tmp\n").unwrap();
        fs::write(r.join("src/z.tmp"), "").unwrap();
        let mut e = list_local_with(r, true);
        fs::write(r.join("src/y.tmp"), "").unwrap();
        refresh_dirs(
            &mut e,
            &root,
            &dirty_of(&root, &["src"]),
            &mut fs_lister_with(&calls, true),
        )
        .unwrap();
        assert_eq!(e, list_local_with(r, true));
        assert_eq!(marca(&e, "y.tmp"), Some(true));
        // en modo normal lo mismo no aparece
        let mut n = list_local(r);
        refresh_dirs(
            &mut n,
            &root,
            &dirty_of(&root, &["src"]),
            &mut fs_lister(&calls),
        )
        .unwrap();
        assert_eq!(n, list_local(r));
        assert!(marca(&n, "y.tmp").is_none());
    }

    /// Árbol local en vivo: con `show_ignored` los eventos de ignorados (en carpetas vigiladas) llegan y el interruptor relista.
    #[test]
    fn handle_local_show_ignored_eventos_e_interruptor() {
        let d = tmp();
        let r = d.path();
        proyecto_con_ignorados(r);
        let pool = HelperPool::with_spawner(Box::new(|_| Err(HelperError::NoHello)));
        let h = spawn_tree_ignored(
            Root::Local {
                path: r.to_string_lossy().into_owned(),
            },
            pool,
            Arc::new(|| {}),
            None,
            None,
            true,
        );
        let v = until_snapshot(&h, |v| marca(v, "captura-1.png").is_some());
        assert_eq!(marca(&v, "target"), Some(true));
        std::thread::sleep(Duration::from_millis(300));
        fs::write(r.join("captura-2.png"), "").unwrap();
        fs::write(r.join("src/captura-3.png"), "").unwrap();
        let v = until_snapshot(&h, |v| {
            marca(v, "captura-2.png").is_some() && marca(v, "captura-3.png").is_some()
        });
        assert_eq!(marca(&v, "captura-2.png"), Some(true));
        assert_eq!(v, list_local_with(r, true));
        // apagar: vuelve el listado de siempre
        h.set_show_ignored(false);
        let v = until_snapshot(&h, |v| marca(v, "captura-2.png").is_none());
        assert_eq!(v, list_local(r));
        // los refrescos incrementales siguen sin mostrarlos
        std::thread::sleep(Duration::from_millis(300));
        fs::write(r.join("captura-4.png"), "").unwrap();
        fs::write(r.join("src/b.rs"), "").unwrap();
        let v = until_snapshot(&h, |v| v.iter().any(|e| e.name == "b.rs"));
        assert_eq!(v, list_local(r));
        // encender de nuevo
        h.set_show_ignored(true);
        let v = until_snapshot(&h, |v| marca(v, "captura-4.png").is_some());
        assert_eq!(v, list_local_with(r, true));
    }

    // Historia 195. Cada cambio se contrasta con un recorrido independiente y
    // debe llegar antes de solicitar la recarga manual.
    #[cfg(unix)]
    fn verify_project_tree(wsl: bool) {
        let d = tmp();
        let p = d.path();
        fs::create_dir_all(p.join(".git/info")).unwrap();
        fs::write(p.join(".git/info/exclude"), "*.jpg\n").unwrap();
        fs::write(p.join(".gitignore"), "salidas/\nevaluacion/fotos/\n").unwrap();
        fs::create_dir_all(p.join("salidas/album")).unwrap();
        fs::create_dir_all(p.join("evaluacion/fotos")).unwrap();
        fs::write(p.join("evaluacion/fotos/original.jpg"), "").unwrap();
        let path = p.to_string_lossy().into_owned();
        let (root, pool) = if wsl {
            let bin = helper_bin().unwrap();
            (
                Root::Wsl {
                    distro: "X".into(),
                    path,
                },
                HelperPool::with_spawner(Box::new(move |_| {
                    HelperClient::spawn_isolated(&bin, "test")
                })),
            )
        } else {
            (
                Root::Local { path },
                HelperPool::with_spawner(Box::new(|_| unreachable!())),
            )
        };
        let h = spawn_project_tree(root, pool, Arc::new(|| {}), None, None);
        let check = || {
            let expected = list_local_with(p, true);
            until_snapshot(&h, |v| v == expected)
        };
        let v = check();
        assert_eq!(marca(&v, "original.jpg"), Some(true));
        assert!(!v.iter().any(|e| e.name == ".git"));
        fs::create_dir(p.join("salidas/album/nueva")).unwrap();
        assert_eq!(marca(&check(), "nueva"), Some(true));
        fs::write(p.join("salidas/album/nueva/imagen.png"), "").unwrap();
        assert_eq!(marca(&check(), "imagen.png"), Some(true));
        fs::rename(p.join("salidas/album/nueva"), p.join("salidas/album/final")).unwrap();
        let before = check();
        fs::write(p.join(".gitignore"), "evaluacion/fotos/\n").unwrap();
        let after = check();
        assert_eq!(marca(&after, "imagen.png"), Some(false));
        assert_eq!(
            before.iter().map(|e| &e.name).collect::<Vec<_>>(),
            after.iter().map(|e| &e.name).collect::<Vec<_>>()
        );
        fs::write(p.join(".gitignore"), "salidas/\nevaluacion/fotos/\n").unwrap();
        assert_eq!(check(), before);
        h.reload();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match h
                .rx
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap()
            {
                TreeMsg::Reloaded => break,
                TreeMsg::Snapshot { entries, .. } => assert_eq!(entries.as_ref(), &before[..]),
                TreeMsg::Error(e) => panic!("{e}"),
                _ => {}
            }
        }
        fs::remove_file(p.join("salidas/album/final/imagen.png")).unwrap();
        assert_eq!(marca(&check(), "imagen.png"), None);
        fs::remove_dir(p.join("salidas/album/final")).unwrap();
        assert_eq!(marca(&check(), "final"), None);
    }

    #[test]
    #[cfg(unix)]
    fn project_tree_local_195() {
        verify_project_tree(false);
    }

    #[test]
    #[cfg(unix)]
    fn project_tree_wsl_195() {
        verify_project_tree(true);
    }

    /// Helper WSL real: mismo comportamiento que en local; un helper sin la feature degrada (aviso y sin ignorados).
    #[test]
    #[cfg(unix)]
    fn wsl_show_ignored_con_helper_real_y_degradacion_con_helper_antiguo() {
        let Some(bin) = helper_bin() else { return };
        let bin2 = bin.clone();
        let d = tmp();
        let r = d.path();
        proyecto_con_ignorados(r);
        let root = || Root::Wsl {
            distro: "X".into(),
            path: r.to_string_lossy().into_owned(),
        };
        // helper actual
        let pool = HelperPool::with_spawner(Box::new(move |_| {
            HelperClient::spawn_isolated(&bin, "test")
        }));
        let h = spawn_tree_ignored(root(), pool, Arc::new(|| {}), None, None, true);
        let v = until_snapshot(&h, |v| !v.is_empty());
        assert_eq!(v, list_local_with(r, true));
        assert_eq!(marca(&v, "target"), Some(true));
        std::thread::sleep(Duration::from_millis(400));
        // evento de un fichero ignorado en carpeta vigilada (incremental) y carpeta ignorada nueva con contenido
        fs::write(r.join("src/captura-9.png"), "").unwrap();
        let v = until_snapshot(&h, |v| marca(v, "captura-9.png").is_some());
        assert_eq!(marca(&v, "captura-9.png"), Some(true));
        assert_eq!(v, list_local_with(r, true));
        fs::create_dir_all(r.join("build/nuevo/sub")).unwrap();
        fs::write(r.join("build/nuevo/sub/f"), "").unwrap();
        let v = until_snapshot(&h, |v| {
            marca(v, "nuevo").is_some() && marca(v, "f").is_some()
        });
        assert_eq!(marca(&v, "f"), Some(true));
        assert_eq!(v, list_local_with(r, true));
        // apagar y encender
        h.set_show_ignored(false);
        let v = until_snapshot(&h, |v| marca(v, "target").is_none());
        assert_eq!(v, list_local(r));
        h.set_show_ignored(true);
        let v = until_snapshot(&h, |v| marca(v, "target").is_some());
        assert_eq!(v, list_local_with(r, true));
        drop(h);
        // helper antiguo: sin `tree_ignored` el campo no se envía; se avisa y el árbol es el de siempre
        let pool = HelperPool::with_spawner(Box::new(move |_| {
            let mut c = HelperClient::spawn_isolated(&bin2, "test")?;
            c.features.retain(|f| f != agm_proto::FEATURE_TREE_IGNORED);
            Ok(c)
        }));
        let h = spawn_tree_ignored(root(), pool, Arc::new(|| {}), None, None, true);
        let mut avisado = false;
        let mut v = None;
        let end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < end && (v.is_none() || !avisado) {
            match h.rx.recv_timeout(Duration::from_millis(200)) {
                Ok(TreeMsg::Warn(w)) if w == IGNORED_NEEDS_HELPER_UPDATE => avisado = true,
                Ok(TreeMsg::Snapshot { entries, .. }) => v = Some(entries.to_vec()),
                _ => {}
            }
        }
        assert!(avisado, "sin aviso de helper antiguo");
        assert_eq!(v.unwrap(), list_local(r));
    }
}

/// Story 90: el handshake del helper sale del cerrojo global y lleva timeout.
#[cfg(all(test, unix))]
mod pool90_tests {
    use super::*;
    use crate::helper_client::tests::fake_reply;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

    /// Pool con una distro «mudo» (nunca responde al Hello; tope 600 ms) y otra «bueno» (responde al instante).
    fn pool(calls_mudo: Arc<AtomicUsize>) -> (Arc<HelperPool>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "agm-t90p-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let reply = dir.join("reply.bin");
        std::fs::write(&reply, fake_reply(1)).unwrap();
        let p = HelperPool::with_spawner(Box::new(move |d| {
            if d == "mudo" {
                calls_mudo.fetch_add(1, SeqCst);
                HelperClient::spawn_with_timeout(
                    "sh",
                    &["-c", "exec sleep 60"],
                    "t",
                    Duration::from_millis(600),
                )
            } else {
                HelperClient::spawn_with_timeout(
                    "sh",
                    &[
                        "-c",
                        "cat \"$1\"; exec sleep 60",
                        "sh",
                        reply.to_str().unwrap(),
                    ],
                    "t",
                    Duration::from_secs(3),
                )
            }
        }));
        (p, dir)
    }

    #[test]
    fn descarta_hook_tardio_tras_reconexion_solo_en_su_distro() {
        let (p, dir) = pool(Arc::new(AtomicUsize::new(0)));
        let prev = p.conn("a").unwrap().gen;
        let other = p.conn("b").unwrap().gen;
        assert!(p.is_current_hook("a", prev));
        assert!(!p.is_current_hook("a", other));
        p.invalidate("a");
        assert!(!p.is_current_hook("a", prev));
        let new = p.conn("a").unwrap().gen;
        assert!(!p.is_current_hook("a", prev));
        assert!(p.is_current_hook("a", new));
        assert!(p.is_current_hook("b", other));
        p.invalidate("a");
        p.invalidate("b");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Story 137 (QA): los `SearchData` del helper llegan al llamante por id (el router del pool ya no los descarta), el
    /// cierre termina la búsqueda, y sin la feature `search` hay error tipificado.
    #[test]
    fn qa137_pool_enruta_search_data_por_id() {
        use crate::gsearch::{SearchError, SearchEvent, SearchQuery, SearchResults};
        use agm_proto::{
            Frame, HelloOk, SearchData, SearchHit, FEATURE_SEARCH, HELLO_OK, SEARCH_DATA,
        };
        let dir = std::env::temp_dir().join(format!("agm-t137-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let hello = |f: &[&str]| {
            Frame::json(
                HELLO_OK,
                0,
                &HelloOk {
                    proto: 1,
                    helper_version: "9.9.9".into(),
                    features: f.iter().map(|s| s.to_string()).collect(),
                },
            )
            .encode()
        };
        let hit = |p: &str| SearchHit {
            path: p.into(),
            line: 1,
            col: 0,
            len: 1,
            text: "x".into(),
        };
        std::fs::write(dir.join("h_ok.bin"), hello(&[FEATURE_SEARCH])).unwrap();
        std::fs::write(dir.join("h_old.bin"), hello(&[])).unwrap();
        let mut d = Frame::json(
            SEARCH_DATA,
            99,
            &SearchData {
                hits: vec![hit("ajeno")],
                ..Default::default()
            },
        )
        .encode();
        d.extend(
            Frame::json(
                SEARCH_DATA,
                1,
                &SearchData {
                    hits: vec![hit("a"), hit("b")],
                    ..Default::default()
                },
            )
            .encode(),
        );
        d.extend(
            Frame::json(
                SEARCH_DATA,
                1,
                &SearchData {
                    hits: vec![hit("a")],
                    done: true,
                    engine: "walk".into(),
                    ..Default::default()
                },
            )
            .encode(),
        );
        std::fs::write(dir.join("data.bin"), d).unwrap();
        let dd = dir.clone();
        let pool = HelperPool::with_spawner(Box::new(move |name| {
            let h = if name == "old" {
                "h_old.bin"
            } else {
                "h_ok.bin"
            };
            let cmd = format!(
                "cat {}; sleep 0.6; cat {}; exec sleep 30",
                dd.join(h).display(),
                dd.join("data.bin").display()
            );
            HelperClient::spawn_with_timeout("sh", &["-c", &cmd], "t", Duration::from_secs(3))
        }));
        let q = SearchQuery {
            pattern: "x".into(),
            ..Default::default()
        };
        let (tx, rx) = channel();
        let _s = pool.search("ok", "/p", &q, tx).unwrap();
        let mut r = SearchResults::default();
        let t = Instant::now();
        while !r.finished() && t.elapsed() < Duration::from_secs(10) {
            if let Ok(e) = rx.recv_timeout(Duration::from_millis(200)) {
                r.apply(e);
            }
        }
        assert!(r.error.is_none(), "{:?}", r.error);
        assert_eq!(
            (r.total, r.groups.len()),
            (3, 2),
            "el id ajeno no debe colarse"
        );
        assert_eq!(r.groups[0].path, "a");
        assert_eq!(r.end.unwrap().engine, "walk");
        let (tx, _rx) = channel::<SearchEvent>();
        assert!(matches!(
            pool.search("old", "/p", &q, tx),
            Err(SearchError::NeedsHelperUpdate)
        ));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Story 141: el `GitShowData` del helper llega al llamante por id (el router del pool lo enruta) y un helper sin la feature
    /// `git_show` da error tipificado SIN emitir ninguna trama (la UI degrada sin marcas).
    #[test]
    fn s141_pool_enruta_git_show_data_y_helper_antiguo_no_recibe_tramas() {
        use agm_proto::{Frame, GitShowData, HelloOk, FEATURE_GIT_SHOW, GIT_SHOW_DATA, HELLO_OK};
        let dir = std::env::temp_dir().join(format!("agm-t141-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let hello = |f: &[&str]| {
            Frame::json(
                HELLO_OK,
                0,
                &HelloOk {
                    proto: 1,
                    helper_version: "9.9.9".into(),
                    features: f.iter().map(|s| s.to_string()).collect(),
                },
            )
            .encode()
        };
        std::fs::write(dir.join("h_ok.bin"), hello(&[FEATURE_GIT_SHOW])).unwrap();
        std::fs::write(dir.join("h_old.bin"), hello(&["search"])).unwrap();
        let mut d = Frame::json(GIT_SHOW_DATA, 99, &GitShowData::default()).encode();
        d.extend(
            Frame::json(
                GIT_SHOW_DATA,
                1,
                &GitShowData {
                    found: true,
                    text: "base\n".into(),
                    ..Default::default()
                },
            )
            .encode(),
        );
        std::fs::write(dir.join("data.bin"), d).unwrap();
        let dd = dir.clone();
        let pool = HelperPool::with_spawner(Box::new(move |name| {
            let h = if name == "old" {
                "h_old.bin"
            } else {
                "h_ok.bin"
            };
            let cmd = format!(
                "cat {}; sleep 0.6; cat {}; exec sleep 30",
                dd.join(h).display(),
                dd.join("data.bin").display()
            );
            HelperClient::spawn_with_timeout("sh", &["-c", &cmd], "t", Duration::from_secs(3))
        }));
        let d = pool.git_show("ok", "/p", "a.rs").unwrap();
        assert!(d.found && d.text == "base\n", "{d:?}");
        assert!(matches!(
            pool.git_show("old", "/p", "a.rs"),
            Err(GitFail::Failed(_))
        ));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn distro_colgada_no_bloquea_a_otra_ni_a_la_misma_mas_alla_del_tope() {
        let calls = Arc::new(AtomicUsize::new(0));
        let (p, dir) = pool(calls.clone());
        let t0 = Instant::now();
        let hs: Vec<_> = (0..3)
            .map(|_| {
                let p = p.clone();
                std::thread::spawn(move || {
                    let r = p.conn("mudo").map(|_| ());
                    (r, t0.elapsed())
                })
            })
            .collect();
        std::thread::sleep(Duration::from_millis(150)); // el handshake de «mudo» sigue en curso
        let t1 = Instant::now();
        assert!(p.conn("bueno").is_ok(), "otra distro debió conectar");
        assert!(
            t1.elapsed() < Duration::from_millis(300),
            "otra distro esperó al colgado: {:?}",
            t1.elapsed()
        );
        let t2 = Instant::now();
        assert!(p.ensure("bueno").is_ok());
        assert!(t2.elapsed() < Duration::from_millis(300));
        for h in hs {
            let (r, dt) = h.join().unwrap();
            assert!(r.is_err());
            assert!(
                dt >= Duration::from_millis(500) && dt < Duration::from_secs(3),
                "{dt:?}"
            );
        }
        assert_eq!(
            calls.load(SeqCst),
            1,
            "las peticiones concurrentes comparten la conexión"
        );
        // El fallo no se cachea: el siguiente intento vuelve a lanzar (reintento).
        assert!(p.conn("mudo").is_err());
        assert_eq!(calls.load(SeqCst), 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// QA 90 (riesgo 1): estrés de `conn()` con caídas del helper en paralelo. Invariantes: nunca dos `spawn` simultáneos de la
    /// misma distro; cada helper lanzado lleva una `gen` distinta; tras apagar todo, el siguiente `conn` devuelve una conexión
    /// viva (nadie se queda con una `Conn` muerta publicada) y el nº de lanzamientos coincide con `spawned()`.
    #[test]
    fn qa90_estres_conn_con_caidas_no_duplica_ni_deja_muertas() {
        let dir = std::env::temp_dir().join(format!("agm-t90s-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let reply = dir.join("reply.bin");
        std::fs::write(&reply, fake_reply(1)).unwrap();
        let inflight = Arc::new(AtomicUsize::new(0));
        let overlap = Arc::new(AtomicUsize::new(0));
        let calls = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stress_over = stop.clone();
        let (i2, o2, c2) = (inflight.clone(), overlap.clone(), calls.clone());
        let p = HelperPool::with_spawner(Box::new(move |_| {
            if i2.fetch_add(1, SeqCst) > 0 {
                o2.fetch_add(1, SeqCst);
            }
            let n = c2.fetch_add(1, SeqCst);
            std::thread::sleep(Duration::from_millis(5));
            let r = if !stress_over.load(SeqCst) && n % 7 == 3 {
                // El helper mudo se inyecta solo durante el estrés. En reposo se exige reconexión.
                HelperClient::spawn_with_timeout(
                    "sh",
                    &["-c", "exec sleep 30"],
                    "t",
                    Duration::from_millis(80),
                )
            } else {
                let cmd = format!("cat {}; exec sleep 30", reply.display());
                HelperClient::spawn_with_timeout("sh", &["-c", &cmd], "t", Duration::from_secs(5))
            };
            i2.fetch_sub(1, SeqCst);
            r
        }));
        let gens = Arc::new(Mutex::new(Vec::<usize>::new()));
        let mut hs = vec![];
        for t in 0..8 {
            let (p, stop, gens) = (p.clone(), stop.clone(), gens.clone());
            hs.push(std::thread::spawn(move || {
                let mut i = 0usize;
                while !stop.load(SeqCst) {
                    if let Ok(c) = p.conn("d") {
                        lock_ok(&gens).push(c.gen);
                        // una de cada pocas veces el consumidor mata la conexión (helper caído)
                        if (i + t).is_multiple_of(5) {
                            c.kill();
                        }
                    }
                    i += 1;
                    std::thread::sleep(Duration::from_millis(2));
                }
            }));
        }
        std::thread::sleep(Duration::from_millis(2500));
        stop.store(true, SeqCst);
        for h in hs {
            h.join().unwrap();
        }
        assert_eq!(
            overlap.load(SeqCst),
            0,
            "dos spawn simultáneos de la misma distro"
        );
        // reposo: mata lo que quede y comprueba que se recupera una conexión viva
        let mut vivo = None;
        for _ in 0..20 {
            if let Ok(c) = p.conn("d") {
                if !c.is_dead() {
                    vivo = Some(c);
                    break;
                }
            }
        }
        let c = vivo.expect("tras el estrés no hay conexión viva");
        c.kill();
        let c2 = p.conn("d").expect("reconecta tras matar");
        assert!(!c2.is_dead() && c2.gen != c.gen);
        let g = lock_ok(&gens);
        assert!(g.len() > 20, "poca actividad: {}", g.len());
        // gen publicada ≤ nº de helpers lanzados; los lanzamientos con éxito = spawned()
        assert!(g.iter().all(|&x| x >= 1 && x <= p.spawned()));
        assert!(calls.load(SeqCst) >= p.spawned());
        c2.kill();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn spawner_que_hace_panico_no_deja_esperando_a_los_demas() {
        let n = Arc::new(AtomicUsize::new(0));
        let n2 = n.clone();
        let p = HelperPool::with_spawner(Box::new(move |_| {
            if n2.fetch_add(1, SeqCst) == 0 {
                std::thread::sleep(Duration::from_millis(200));
                panic!("spawner roto");
            }
            Err(HelperError::NoHello)
        }));
        let p2 = p.clone();
        let h = std::thread::spawn(move || p2.conn("x").map(|_| ()));
        std::thread::sleep(Duration::from_millis(50));
        let t = Instant::now();
        assert!(p.conn("x").is_err());
        assert!(t.elapsed() < Duration::from_secs(2));
        assert!(h.join().is_err()); // el hilo líder hizo pánico
        assert!(p.conn("x").is_err()); // la entrada se limpió: se reintenta
    }
}
