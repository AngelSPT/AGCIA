//! Operaciones de archivo del árbol — lógica SIN UI (story 47, FR-35, architecture §9.7).
//! Todo lo decidible sin gpui vive aquí y se prueba en WSL y en Windows:
//! - [`tree_key_action`]: qué hace una tecla con el foco en el árbol (nunca roba teclas al terminal ni al editor).
//! - [`check_name`]: validación de nombres y hermanos (insensible a mayúsculas en Windows).
//! - [`insertion_index`]: posición de un elemento nuevo entre sus hermanos (`agm_tree::cmp_entry`, FR-33).
//! - Portapapeles interno ([`FileClipboard`]): la story 48 lo sustituye por el de Windows sin tocar a los llamadores.
//! - Planes de operación ([`Job`]): pegar (copiar/mover, también entre proyectos y entre WSL y Windows), arrastrar,
//!   eliminar, renombrar y crear; con las rutas traducidas al sistema de cada lado.
//! - [`OpsRunner`]: cola FIFO con un hilo trabajador (duerme en `recv`; cero coste en reposo), progreso y cancelación.
use crate::tree::{HelperPool, Root, Row};
use agm_proto::{FsConflict, FsError, FsItem, FsOpKind, FsOpReq, FsProgress, FS_CANCELLED, FS_CONFLICT, FS_IO, FS_NORECYCLE, FS_UNSUPPORTED};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, OnceLock};

// ---------------------------------------------------------------- teclas

/// Acción de archivo del árbol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Copy,
    Cut,
    Paste,
    Delete,
    Rename,
    NewFile,
    NewDir,
}

/// Resuelve una tecla del árbol. Pura: solo actúa con el foco en el árbol y sin una entrada de nombre activa (que
/// consume sus propias teclas). Con Alt (AltGr llega como Ctrl+Alt) o la tecla de Windows nunca actúa.
pub fn tree_key_action(key: &str, ctrl: bool, shift: bool, alt: bool, platform: bool, tree_focused: bool, editing: bool) -> Option<Op> {
    if !tree_focused || editing || alt || platform {
        return None;
    }
    match (key, ctrl, shift) {
        ("c", true, false) => Some(Op::Copy),
        ("x", true, false) => Some(Op::Cut),
        ("v", true, false) => Some(Op::Paste),
        ("n", true, false) => Some(Op::NewFile),
        ("delete", false, false) => Some(Op::Delete),
        ("f2", false, false) => Some(Op::Rename),
        _ => None,
    }
}

// ---------------------------------------------------------------- nombres

fn is_windows(root: &Root) -> bool {
    matches!(root, Root::Local { .. })
}

/// Valida el nombre de un elemento nuevo o renombrado. `siblings` = nombres de los hermanos; `renaming` = nombre actual
/// (no cuenta como duplicado de sí mismo). Insensible a mayúsculas en Windows. El mensaje es para el usuario.
pub fn check_name(name: &str, siblings: &[&str], windows: bool, renaming: Option<&str>) -> Result<(), String> {
    if name.is_empty() {
        return Err("El nombre no puede estar vacío".into());
    }
    if name == "." || name == ".." {
        return Err("Nombre no válido".into());
    }
    if name.contains('/') || name.contains('\0') {
        return Err("El nombre no puede contener «/»".into());
    }
    if windows && !agm_fsops::valid_windows_name(name) {
        return Err("Nombre no válido en Windows (sin < > : \" \\ | ? *, sin punto o espacio al final ni nombres reservados como CON o NUL)".into());
    }
    let same = |a: &str, b: &str| if windows { a.to_lowercase() == b.to_lowercase() } else { a == b };
    let own_case_only = windows && renaming.is_some_and(|r| r != name && same(r, name));
    if !own_case_only && siblings.iter().any(|s| same(s, name) && Some(*s) != renaming) {
        return Err(format!("Ya existe «{name}» en esta carpeta"));
    }
    Ok(())
}

/// Índice, dentro de `rows` (filas visibles), donde va un elemento nuevo `name` hijo de la carpeta `parent` (ruta
/// relativa; `""` = raíz) siguiendo el orden del árbol (`agm_tree::cmp_entry`: carpetas primero, nombres sin distinguir
/// mayúsculas). Si `parent` no está expandida/visible devuelve `rows.len()`.
pub fn insertion_index(rows: &[Row], parent: &str, name: &str, is_dir: bool) -> usize {
    let (base_depth, start) = if parent.is_empty() {
        (0u16, 0usize)
    } else {
        match rows.iter().position(|r| r.is_dir && r.path == parent) {
            Some(i) if rows[i].expanded => (rows[i].depth + 1, i + 1),
            _ => return rows.len(),
        }
    };
    let mut i = start;
    while i < rows.len() && (parent.is_empty() || rows[i].depth >= base_depth) {
        let r = &rows[i];
        if r.depth == base_depth && agm_tree::cmp_entry(is_dir, name, r.is_dir, &r.name) == std::cmp::Ordering::Less {
            return i;
        }
        i += 1;
    }
    i
}

/// `a/b/c` -> (`a/b`, `c`).
pub fn split_rel(rel: &str) -> (&str, &str) {
    rel.rsplit_once('/').unwrap_or(("", rel))
}

/// Une una carpeta relativa y un nombre.
pub fn join_rel(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

/// Ruta completa de una carpeta del árbol (`""` = la raíz, sin barra final).
pub fn dir_full(root: &Root, rel: &str) -> String {
    if rel.is_empty() {
        root.path().trim_end_matches(['/', '\\']).to_string()
    } else {
        root.join(rel)
    }
}

/// Ruta completa de `name` dentro de la carpeta completa `dir`, con el separador de la raíz.
pub fn join_full(root: &Root, dir: &str, name: &str) -> String {
    let sep = if is_windows(root) { '\\' } else { '/' };
    format!("{}{}{}", dir.trim_end_matches(['/', '\\']), sep, name)
}

/// Último componente de una ruta (Linux o Windows).
pub fn base_name(p: &str) -> &str {
    p.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(p)
}

fn norm(p: &str, windows: bool) -> String {
    let s = p.replace('\\', "/");
    let s = s.trim_end_matches('/').to_string();
    if windows {
        s.to_lowercase()
    } else {
        s
    }
}

/// ¿`path` es `base` o cuelga de `base`? Devuelve el resto (`""` si es igual, `/x/y` si cuelga). Compara por componentes
/// (`/a/bc` no cuelga de `/a/b`) y sin distinguir mayúsculas en rutas de Windows (`C:\…`).
pub fn under(path: &str, base: &str) -> Option<String> {
    let win = path.as_bytes().get(1) == Some(&b':') || path.starts_with("\\\\");
    let (p, b) = (norm(path, win), norm(base, win));
    if p == b {
        return Some(String::new());
    }
    let rest = p.strip_prefix(&b)?;
    if rest.starts_with('/') {
        // el resto se toma del original (conserva mayúsculas)
        let orig = path.replace('\\', "/");
        let orig = orig.trim_end_matches('/');
        Some(orig[orig.len() - rest.len()..].to_string())
    } else {
        None
    }
}

/// Ruta del visor/editor tras mover `from` a `to`: `Some(nueva)` si `path` es `from` o cuelga de él, con el separador de `to`.
pub fn retarget(path: &str, from: &str, to: &str) -> Option<String> {
    let rest = under(path, from)?;
    let sep = if to.contains('\\') { '\\' } else { '/' };
    Some(format!("{}{}", to.trim_end_matches(['/', '\\']), rest.replace('/', &sep.to_string())))
}

// ---------------------------------------------------------------- portapapeles interno

/// Un elemento del portapapeles: de qué proyecto viene y su ruta completa en el sistema de esa raíz.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipItem {
    pub root: Root,
    pub full: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileClip {
    pub items: Vec<ClipItem>,
    /// Cortar (mover al pegar) en vez de copiar.
    pub cut: bool,
    /// Se incrementa en cada `set`: la UI atenúa las filas «cortadas» mientras el portapapeles siga siendo el nuestro.
    pub seq: u64,
    /// Story 48: rutas del portapapeles de Windows que no se pueden pegar (UNC de otra distro o de red, rutas no
    /// absolutas…), con el motivo. Si hay alguna, pegar se rechaza entera con ese mensaje.
    pub rejected: Vec<String>,
}

/// Portapapeles de archivos. En Windows lo implementa `agm-ui::winclip` con el portapapeles del sistema (`CF_HDROP` +
/// `Preferred DropEffect`, story 48: es la fuente de verdad); en otros sistemas (y en pruebas) es interno a la sesión.
pub trait FileClipboard: Send + Sync {
    fn set(&self, items: Vec<ClipItem>, cut: bool) -> u64;
    fn get(&self) -> Option<FileClip>;
    fn clear(&self);
    /// Lo que este proceso dejó «cortado» y sigue vigente (sin abrir el portapapeles: se llama al pintar).
    fn cut_pending(&self) -> Option<FileClip> {
        self.get().filter(|c| c.cut)
    }
    /// ¿Hay algo pegable? (barato: menú contextual).
    fn has_items(&self) -> bool {
        self.get().is_some_and(|c| !c.items.is_empty() || !c.rejected.is_empty())
    }
    /// Story 59 (FR-41): ¿hay una IMAGEN pegable (recorte de pantalla: `"PNG"`, `CF_DIBV5`, `CF_DIB`)? Barato (menú).
    fn has_image(&self) -> bool {
        false
    }
    /// Story 60 (FR-41 b): ¿hay TEXTO pegable (`CF_UNICODETEXT`)? Barato: evita leer una imagen entera por el camino de texto.
    /// Sin portapapeles del sistema (pruebas) se supone que sí y se consulta el texto de GPUI.
    fn has_text(&self) -> bool {
        true
    }
    /// Story 59: copia el bloque crudo de la imagen (la conversión a PNG corre en un hilo de fondo). `Ok(None)` = no hay
    /// imagen; `Err` = hay pero no se puede leer (demasiado grande, portapapeles ocupado).
    fn image(&self) -> Result<Option<crate::clipimg::RawImage>, String> {
        Ok(None)
    }
}

#[derive(Default)]
pub struct InternalClipboard {
    cur: Mutex<Option<FileClip>>,
    seq: AtomicU64,
}

impl FileClipboard for InternalClipboard {
    fn set(&self, items: Vec<ClipItem>, cut: bool) -> u64 {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
        *self.cur.lock().unwrap() = Some(FileClip { items, cut, seq, rejected: vec![] });
        seq
    }
    fn get(&self) -> Option<FileClip> {
        self.cur.lock().unwrap().clone()
    }
    fn clear(&self) {
        *self.cur.lock().unwrap() = None;
    }
}

/// Tope de `write_file` del helper (16 MiB; `agm-helper::write::WRITE_FILE_CAP`).
const HELPER_WRITE_CAP: usize = 16 * 1024 * 1024;

/// Guarda `png` como archivo NUEVO en la carpeta `dir_rel` del árbol con el nombre `captura-…png` (si existe, sufijo
/// ` copia`, S72: nunca se sobrescribe). Windows: `create_new` exclusivo; WSL: `write_file{create}` del helper. Devuelve
/// el nombre creado. Bloqueante: llamar desde un hilo de fondo.
pub fn save_capture(root: &Root, dir_rel: &str, png: &[u8], pool: &HelperPool) -> Result<String, String> {
    use crate::clipimg::{save_unique, Create};
    let base = crate::clipimg::capture_name();
    match root {
        Root::Local { .. } => save_unique(&base, |name| {
            let path = root.join(&join_rel(dir_rel, name));
            let mut f = match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(f) => f,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Err(Create::Exists),
                Err(e) => return Err(Create::Fail(format!("No se pudo crear «{name}»: {e}"))),
            };
            std::io::Write::write_all(&mut f, png).map_err(|e| {
                drop(f);
                let _ = std::fs::remove_file(&path);
                Create::Fail(format!("No se pudo escribir «{name}»: {e}"))
            })
        }),
        Root::Wsl { distro, .. } => {
            if png.len() > HELPER_WRITE_CAP {
                return Err(format!("La imagen codificada pesa {} MB: el helper de WSL admite hasta 16 MB", png.len() >> 20));
            }
            save_unique(&base, |name| match pool.write_file(distro, &root.join(&join_rel(dir_rel, name)), None, true, png) {
                Ok(_) => Ok(()),
                Err(crate::tree::WriteFail::Conflict(_)) => Err(Create::Exists),
                Err(crate::tree::WriteFail::Perm(m)) => Err(Create::Fail(format!("Sin permiso para crear «{name}»: {m}"))),
                Err(crate::tree::WriteFail::Io(m)) if m.contains("write_file") => Err(Create::Fail("El helper de WSL es antiguo y no sabe escribir archivos: reinstálalo".into())),
                Err(crate::tree::WriteFail::Io(m)) => Err(Create::Fail(format!("No se pudo crear «{name}»: {m}"))),
            })
        }
    }
}

static CLIP: OnceLock<Box<dyn FileClipboard>> = OnceLock::new();

/// El portapapeles de archivos de la aplicación (uno por proceso: sirve entre pestañas y proyectos).
pub fn clipboard() -> &'static dyn FileClipboard {
    CLIP.get_or_init(|| Box::new(InternalClipboard::default())).as_ref()
}

/// Instala otro portapapeles (el de Windows) antes del primer uso. `false` si ya había uno.
pub fn install_clipboard(c: Box<dyn FileClipboard>) -> bool {
    CLIP.set(c).is_ok()
}

static OUR_DISTRO: Mutex<Option<String>> = Mutex::new(None);

/// Registra la distro con la que trabaja la aplicación (la de las pestañas WSL): las rutas UNC de OTRA distro se rechazan.
pub fn note_distro(d: &str) {
    *OUR_DISTRO.lock().unwrap() = Some(d.to_string());
}

fn our_distro() -> Option<String> {
    OUR_DISTRO.lock().unwrap().clone()
}

// ---------------------------------------------------------------- portapapeles de Windows: formato y clasificación (story 48)

/// Tope del bloque `HDROP` que se acepta del portapapeles (un bloque enorme o mal formado no cuelga ni se lee entero).
pub const HDROP_MAX_BYTES: usize = 8 * 1024 * 1024;
/// Tope de rutas por `HDROP`.
pub const HDROP_MAX_PATHS: usize = 10_000;

/// Construye el bloque `HDROP`: `DROPFILES{pFiles=20, pt=(0,0), fNC=0, fWide=1}` + rutas UTF-16 separadas por NUL y
/// terminadas por un NUL doble.
pub fn hdrop_encode(paths: &[String]) -> Vec<u8> {
    let mut out = Vec::with_capacity(20 + paths.iter().map(|p| p.len() * 2 + 2).sum::<usize>() + 2);
    out.extend_from_slice(&20u32.to_le_bytes());
    out.extend_from_slice(&[0u8; 12]); // pt.x, pt.y, fNC
    out.extend_from_slice(&1u32.to_le_bytes()); // fWide
    for p in paths {
        for u in p.encode_utf16() {
            out.extend_from_slice(&u.to_le_bytes());
        }
        out.extend_from_slice(&[0, 0]);
    }
    out.extend_from_slice(&[0, 0]);
    out
}

/// Lee un bloque `HDROP` con límites: cabecera completa, `pFiles` dentro del bloque, solo UTF-16 (`fWide=1`), como
/// mucho [`HDROP_MAX_BYTES`] y [`HDROP_MAX_PATHS`]. Nunca lee fuera del bloque; un final sin NUL doble se tolera.
pub fn hdrop_decode(b: &[u8]) -> Result<Vec<String>, String> {
    if b.len() < 20 {
        return Err("El portapapeles tiene una lista de archivos mal formada".into());
    }
    if b.len() > HDROP_MAX_BYTES {
        return Err("La lista de archivos del portapapeles es demasiado grande".into());
    }
    let u32at = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let (pfiles, wide) = (u32at(0) as usize, u32at(16));
    if pfiles < 20 || pfiles > b.len() {
        return Err("El portapapeles tiene una lista de archivos mal formada".into());
    }
    if wide == 0 {
        return Err("El portapapeles tiene una lista de archivos en formato ANSI (no admitido)".into());
    }
    let units: Vec<u16> = b[pfiles..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let mut out = Vec::new();
    for part in units.split(|u| *u == 0) {
        if part.is_empty() {
            break; // NUL doble: fin de la lista
        }
        if out.len() >= HDROP_MAX_PATHS {
            return Err("La lista de archivos del portapapeles tiene demasiados elementos".into());
        }
        out.push(String::from_utf16(part).map_err(|_| "El portapapeles contiene una ruta con caracteres no válidos".to_string())?);
    }
    Ok(out)
}

/// Clasifica una ruta de Windows del portapapeles o de un arrastre (S69): `C:\…` => elemento de Windows; UNC
/// `\\wsl.localhost\<distro>\…` o `\\wsl$\<distro>\…` de nuestra distro => elemento WSL con ruta Linux; cualquier
/// otro UNC, ruta relativa, con `..` o con NUL => rechazo con mensaje. La «raíz» del elemento es su carpeta contenedora.
pub fn classify_win_path(path: &str) -> Result<ClipItem, String> {
    let bad = |why: &str| Err(format!("{why}: {}", path.chars().take(120).collect::<String>()));
    if path.is_empty() || path.contains('\0') {
        return bad("Ruta vacía o no válida");
    }
    let p = path.replace('/', "\\");
    let p = p.strip_prefix(r"\\?\").filter(|r| r.as_bytes().get(1) == Some(&b':')).unwrap_or(&p).to_string();
    let p = p.trim_end_matches('\\').to_string();
    if p.split('\\').any(|c| c == "..") {
        return bad("Ruta con «..» no admitida");
    }
    let b = p.as_bytes();
    if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\' {
        if p[3..].is_empty() {
            return bad("No se puede copiar una unidad entera");
        }
        let parent = match p.rsplit_once('\\') {
            Some((d, _)) if d.len() == 2 => format!("{d}\\"),
            Some((d, _)) => d.to_string(),
            None => return bad("Ruta no admitida"),
        };
        return Ok(ClipItem { root: Root::Local { path: parent }, full: p });
    }
    if let Some(unc) = p.strip_prefix(r"\\") {
        let mut it = unc.splitn(3, '\\');
        let (server, share, rest) = (it.next().unwrap_or(""), it.next().unwrap_or(""), it.next().unwrap_or(""));
        if !(server.eq_ignore_ascii_case("wsl.localhost") || server.eq_ignore_ascii_case("wsl$")) || share.is_empty() {
            return bad("Ruta de red no admitida (solo se admiten unidades y la distribución WSL actual)");
        }
        let distro = match our_distro() {
            Some(d) if d.eq_ignore_ascii_case(share) => d,
            Some(_) => return bad(&format!("La distribución «{share}» no es la de AGCIA: no se puede copiar entre distribuciones")),
            None => share.to_string(),
        };
        if rest.is_empty() {
            return bad("No se puede copiar una distribución entera");
        }
        let full = format!("/{}", rest.replace('\\', "/"));
        let parent = match full.rsplit_once('/') {
            Some(("", _)) | None => "/".to_string(),
            Some((d, _)) => d.to_string(),
        };
        return Ok(ClipItem { root: Root::Wsl { distro, path: parent }, full });
    }
    bad("Ruta no absoluta")
}

/// La ruta de un elemento tal como se publica en el portapapeles de Windows: la suya (`C:\…`) o
/// `\\wsl.localhost\<distro>\…` para WSL.
pub fn to_windows_path(it: &ClipItem) -> String {
    match &it.root {
        Root::Local { .. } => it.full.clone(),
        Root::Wsl { distro, .. } => format!(r"\\wsl.localhost\{}\{}", distro, it.full.trim_start_matches('/').replace('/', "\\")),
    }
}

/// Arma un [`FileClip`] a partir de rutas de Windows (portapapeles externo o arrastre desde el Explorador).
pub fn clip_from_paths(paths: &[String], cut: bool, seq: u64) -> FileClip {
    let (mut items, mut rejected) = (Vec::new(), Vec::new());
    for p in paths {
        match classify_win_path(p) {
            Ok(i) => items.push(i),
            Err(m) => rejected.push(m),
        }
    }
    FileClip { items, cut, seq, rejected }
}

/// Ruta relativa de un elemento del portapapeles dentro del árbol `root` (si cuelga de él y es del mismo sistema).
pub fn item_rel_in(it: &ClipItem, root: &Root) -> Option<String> {
    let same_kind = match (&it.root, root) {
        (Root::Local { .. }, Root::Local { .. }) => true,
        (Root::Wsl { distro: a, .. }, Root::Wsl { distro: b, .. }) => a == b,
        _ => false,
    };
    if !same_kind {
        return None;
    }
    under(&it.full, root.path()).map(|r| r.trim_start_matches('/').to_string()).filter(|r| !r.is_empty())
}

// ---------------------------------------------------------------- traducción de rutas entre proyectos

/// Ruta de `src` en el sistema de archivos donde opera `dst`:
/// WSL→WSL (misma distro) tal cual; Windows→WSL por `/mnt/<unidad>/…`; WSL→Windows por `\\wsl.localhost\<distro>\…`.
pub fn translate(dst: &Root, src_root: &Root, full: &str) -> Result<String, String> {
    match (dst, src_root) {
        (Root::Wsl { distro: a, .. }, Root::Wsl { distro: b, .. }) => {
            if a == b {
                Ok(full.to_string())
            } else {
                Err(format!("No se puede copiar entre las distribuciones «{b}» y «{a}»"))
            }
        }
        (Root::Local { .. }, Root::Local { .. }) => Ok(full.to_string()),
        (Root::Local { .. }, Root::Wsl { distro, .. }) => Ok(format!("\\\\wsl.localhost\\{}\\{}", distro, full.trim_start_matches('/').replace('/', "\\"))),
        (Root::Wsl { .. }, Root::Local { .. }) => {
            let b = full.as_bytes();
            if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') {
                Ok(format!("/mnt/{}/{}", (b[0] as char).to_ascii_lowercase(), full[3..].replace('\\', "/")))
            } else if b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
                Ok(format!("/mnt/{}", (b[0] as char).to_ascii_lowercase()))
            } else {
                Err(format!("Ruta de Windows no admitida desde WSL: {full}"))
            }
        }
    }
}

// ---------------------------------------------------------------- planes

/// Un paso de una operación: la petición y la raíz que la confina/ejecuta.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub root: Root,
    pub req: FsOpReq,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobKind {
    Paste,
    CutPaste,
    Move,
    Delete,
    Rename,
    Create,
}

/// Operación completa: pasos en orden; se detiene en el primer fallo.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub kind: JobKind,
    /// Texto de progreso: «Copiando», «Moviendo», «Eliminando»…
    pub label: String,
    pub steps: Vec<Step>,
    /// Carpeta (relativa a la raíz del árbol que lanza el trabajo) donde aparece lo nuevo; para seleccionarlo al terminar.
    pub target_dir: String,
    /// Rutas completas (con el formato de `Root::join`, el que usa el visor) que cambian de sitio si todo sale bien:
    /// (antes, después). Sirven para actualizar el visor/editor abierto.
    pub moves: Vec<(String, String)>,
    /// Rutas completas que dejan de existir si todo sale bien (eliminar y el borrado del origen al cortar entre proyectos).
    pub deletes: Vec<String>,
}

impl Job {
    /// Misma operación pero sobrescribiendo lo que exista (tras confirmar el reemplazo al mover).
    pub fn replacing(&self) -> Job {
        let mut j = self.clone();
        for s in &mut j.steps {
            if matches!(s.req.op, FsOpKind::Move | FsOpKind::Copy | FsOpKind::Rename) {
                s.req.conflict = FsConflict::Replace;
            }
        }
        j
    }
    /// Misma operación borrando de forma definitiva (tras confirmar que no hay papelera).
    pub fn permanent(&self) -> Job {
        let mut j = self.clone();
        for s in &mut j.steps {
            s.req.permanent = true;
        }
        j
    }
}

fn req(op: FsOpKind, root: &Root, src: Vec<String>, dst: String, conflict: FsConflict) -> FsOpReq {
    FsOpReq { op, src, dst, conflict, root: root.path().to_string(), allow_src: vec![], permanent: false }
}

/// Raíces desde las que el motor puede COPIAR hacia `dst` (la de cada proyecto de origen, traducida).
fn allow_for(dst: &Root, src: &Root) -> Vec<String> {
    translate(dst, src, src.path()).map(|p| vec![p]).unwrap_or_default()
}

/// Pegar `clip` dentro de la carpeta `dst_dir_rel` del proyecto `dst`. Copiar = «nombre copia» ante un duplicado;
/// cortar en el mismo proyecto = mover (`fail` ante un duplicado: la UI pregunta y reenvía con [`Job::replacing`]);
/// cortar entre proyectos = copiar y, solo si salió bien, borrar el origen en su propio proyecto (S80).
pub fn plan_paste(dst: &Root, dst_dir_rel: &str, clip: &FileClip) -> Result<Job, String> {
    if let Some(m) = clip.rejected.first() {
        return Err(m.clone());
    }
    if clip.items.is_empty() {
        return Err("No hay nada que pegar".into());
    }
    let dir = dir_full(dst, dst_dir_rel);
    let win = is_windows(dst);
    let mut steps = Vec::new();
    let (mut moves, mut deletes) = (Vec::new(), Vec::new());
    let mut moved_same = 0;
    for it in &clip.items {
        // Un elemento que cuelga del propio proyecto cuenta como suyo aunque venga del portapapeles de Windows.
        let same_tree = it.root == *dst || item_rel_in(it, dst).is_some();
        let src = translate(dst, &it.root, &it.full)?;
        if clip.cut && same_tree {
            if norm(&parent_of(&it.full), win) == norm(&dir, win) {
                continue; // ya está en esa carpeta: mover no hace nada
            }
            if under(&dir, &it.full).is_some() {
                return Err("No se puede mover una carpeta dentro de sí misma".into());
            }
            steps.push(Step { root: dst.clone(), req: req(FsOpKind::Move, dst, vec![src], dir.clone(), FsConflict::Fail) });
            moves.push((it.full.clone(), join_full(dst, &dir, base_name(&it.full))));
            moved_same += 1;
        } else {
            if under(&dir, &src).is_some() && same_tree {
                return Err("No se puede copiar una carpeta dentro de sí misma".into());
            }
            // S69: cualquier copia que implique WSL va por el helper con rutas `/mnt/<unidad>/…` (copiado por el núcleo
            // de WSL). WSL→Windows se ejecuta, pues, en el helper de la distro del origen con la carpeta de Windows traducida.
            let mut r;
            let step_root;
            match (dst, &it.root) {
                (Root::Local { .. }, Root::Wsl { distro, .. }) => {
                    if our_distro().is_some_and(|d| !d.eq_ignore_ascii_case(distro)) {
                        return Err(format!("La distribución «{distro}» no es la de AGCIA: no se puede copiar entre distribuciones"));
                    }
                    let stub = Root::Wsl { distro: distro.clone(), path: String::new() };
                    let mnt_root = translate(&stub, dst, dst.path())?;
                    let mnt_dir = translate(&stub, dst, &dir)?;
                    step_root = Root::Wsl { distro: distro.clone(), path: mnt_root };
                    r = req(FsOpKind::Copy, &step_root, vec![it.full.clone()], mnt_dir, FsConflict::Copy);
                    r.allow_src = vec![it.root.path().to_string()];
                }
                _ => {
                    step_root = dst.clone();
                    r = req(FsOpKind::Copy, dst, vec![src], dir.clone(), FsConflict::Copy);
                    r.allow_src = allow_for(dst, &it.root);
                }
            }
            steps.push(Step { root: step_root, req: r });
            if clip.cut {
                deletes.push(it.full.clone());
                steps.push(Step { root: it.root.clone(), req: req(FsOpKind::Delete, &it.root, vec![it.full.clone()], String::new(), FsConflict::Fail) });
            }
        }
    }
    if steps.is_empty() {
        return Err("El elemento ya está en esa carpeta".into());
    }
    let kind = if clip.cut && moved_same > 0 { JobKind::CutPaste } else { JobKind::Paste };
    let label = if clip.cut { "Moviendo" } else { "Copiando" };
    Ok(Job { kind, label: label.into(), steps, target_dir: dst_dir_rel.to_string(), moves, deletes })
}

fn parent_of(full: &str) -> String {
    let t = full.trim_end_matches(['/', '\\']);
    t.rsplit_once(['/', '\\']).map_or(String::new(), |(d, _)| d.to_string())
}

/// Arrastrar y soltar dentro del árbol: mover (o copiar con Ctrl) `src_rel` a la carpeta `dst_dir_rel`.
/// `Ok(None)` = soltar donde ya está (no hace nada).
pub fn plan_drop(root: &Root, src_rel: &str, dst_dir_rel: &str, copy: bool) -> Result<Option<Job>, String> {
    if dst_dir_rel == src_rel || under(&format!("/{dst_dir_rel}"), &format!("/{src_rel}")).is_some() {
        return Err(if copy { "No se puede copiar una carpeta dentro de sí misma".into() } else { "No se puede mover una carpeta dentro de sí misma".into() });
    }
    if !copy && split_rel(src_rel).0 == dst_dir_rel {
        return Ok(None);
    }
    let (src, dir) = (root.join(src_rel), dir_full(root, dst_dir_rel));
    let (op, conflict, label) = if copy { (FsOpKind::Copy, FsConflict::Copy, "Copiando") } else { (FsOpKind::Move, FsConflict::Fail, "Moviendo") };
    let step = Step { root: root.clone(), req: req(op, root, vec![src], dir, conflict) };
    let moves = if copy { vec![] } else { vec![(root.join(src_rel), join_full(root, &dir_full(root, dst_dir_rel), split_rel(src_rel).1))] };
    Ok(Some(Job { kind: if copy { JobKind::Paste } else { JobKind::Move }, label: label.into(), steps: vec![step], target_dir: dst_dir_rel.to_string(), moves, deletes: vec![] }))
}

pub fn plan_delete(root: &Root, rel: &str) -> Job {
    let step = Step { root: root.clone(), req: req(FsOpKind::Delete, root, vec![root.join(rel)], String::new(), FsConflict::Fail) };
    Job { kind: JobKind::Delete, label: "Eliminando".into(), steps: vec![step], target_dir: split_rel(rel).0.to_string(), moves: vec![], deletes: vec![root.join(rel)] }
}

pub fn plan_rename(root: &Root, rel: &str, new_name: &str) -> Job {
    let step = Step { root: root.clone(), req: req(FsOpKind::Rename, root, vec![root.join(rel)], new_name.to_string(), FsConflict::Fail) };
    let to = root.join(&join_rel(split_rel(rel).0, new_name));
    Job { kind: JobKind::Rename, label: "Renombrando".into(), steps: vec![step], target_dir: split_rel(rel).0.to_string(), moves: vec![(root.join(rel), to)], deletes: vec![] }
}

pub fn plan_create(root: &Root, parent_rel: &str, name: &str, dir: bool) -> Job {
    let full = root.join(&join_rel(parent_rel, name));
    let op = if dir { FsOpKind::Mkdir } else { FsOpKind::Touch };
    let step = Step { root: root.clone(), req: req(op, root, vec![], full, FsConflict::Fail) };
    Job { kind: JobKind::Create, label: if dir { "Creando carpeta" } else { "Creando archivo" }.into(), steps: vec![step], target_dir: parent_rel.to_string(), moves: vec![], deletes: vec![] }
}

/// Textos de la confirmación de eliminar: (título, cuerpo, etiqueta del botón, `true` si es definitivo).
/// S73: Windows = papelera; WSL = borrado definitivo, dicho de forma explícita.
pub fn delete_prompt(root: &Root, name: &str, is_dir: bool) -> (String, String, String, bool) {
    let what = if is_dir { format!("la carpeta «{name}» y todo su contenido") } else { format!("«{name}»") };
    match root {
        Root::Wsl { .. } => (format!("Eliminar «{name}»"), format!("Se eliminará definitivamente {what}. WSL no tiene papelera: esta acción no se puede deshacer."), "Eliminar definitivamente".into(), true),
        Root::Local { .. } => (format!("Eliminar «{name}»"), format!("Se enviará {what} a la papelera de Windows."), "Eliminar".into(), false),
    }
}

/// Aviso cuando Windows no tiene papelera para la ubicación (`norecycle`): el borrado sería definitivo.
pub fn norecycle_prompt(name: &str) -> (String, String, String) {
    (format!("Sin papelera para «{name}»"), format!("«{name}» está en una ubicación sin papelera (unidad de red o extraíble, o carpeta de WSL vista desde Windows). Se eliminará definitivamente y no se podrá deshacer."), "Eliminar definitivamente".into())
}

/// Texto para mostrar al usuario de un fallo del motor.
pub fn describe_error(e: &FsError) -> String {
    match e.code.as_str() {
        FS_UNSUPPORTED => e.message.clone(),
        FS_NORECYCLE => "No hay papelera en esta ubicación".into(),
        _ => crate::fsops::describe(e),
    }
}

// ---------------------------------------------------------------- ejecución

/// Resultado de un trabajo completo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct JobResult {
    pub error: Option<FsError>,
    /// Paso que falló (0 si no hubo error).
    pub failed_step: usize,
    /// Elementos creados (`dst` no vacío) de todos los pasos.
    pub produced: Vec<FsItem>,
    /// Orígenes borrados (rutas de los pasos de borrado).
    pub removed: Vec<String>,
    /// Enlaces simbólicos omitidos al copiar a Windows (story 48): se avisa al usuario.
    pub skipped: Vec<String>,
    /// Cortar con elementos omitidos en la copia: NO se ejecutaron los pasos de borrado y el origen se conserva entero
    /// (QA 48 D1: borrarlo perdería lo omitido).
    pub kept_origin: bool,
}

impl JobResult {
    pub fn ok(&self) -> bool {
        self.error.is_none()
    }
    pub fn cancelled(&self) -> bool {
        self.error.as_ref().is_some_and(|e| e.code == FS_CANCELLED)
    }
    pub fn conflict(&self) -> bool {
        self.error.as_ref().is_some_and(|e| e.code == FS_CONFLICT)
    }
    pub fn norecycle(&self) -> bool {
        self.error.as_ref().is_some_and(|e| e.code == FS_NORECYCLE)
    }
}

/// Mensajes del trabajador hacia la UI.
#[derive(Clone, Debug, PartialEq)]
pub enum OpMsg {
    /// `step` de `steps` (empezando en 1) y el progreso del paso.
    Progress { id: u32, step: usize, steps: usize, p: FsProgress },
    Done { id: u32, job: Box<Job>, result: Box<JobResult> },
}

/// Ejecuta un paso y espera su resultado final (bloqueante: hilo de fondo). WSL por el helper; Windows con el motor local.
pub fn run_step(pool: &HelperPool, step: &Step, cancel: &AtomicBool, on_progress: &mut dyn FnMut(&FsProgress)) -> agm_proto::FsResult {
    match &step.root {
        Root::Wsl { distro, .. } => pool.fs_op(distro, &step.req, cancel, |p| on_progress(p)),
        Root::Local { .. } => {
            #[cfg(windows)]
            let opts = agm_fsops::Opts::windows_local();
            #[cfg(not(windows))]
            let opts = agm_fsops::Opts { windows_names: false, any_src: true, trash: false };
            agm_fsops::run(&step.req, &opts, cancel, &mut |p| on_progress(&p))
        }
    }
}

/// QA 48 D1: ¿hay que conservar el origen? Sí si la copia omitió elementos y quedan pasos de borrado (cortar).
pub fn keep_origin(skipped: &[String], rest: &[Step]) -> bool {
    !skipped.is_empty() && rest.iter().any(|s| s.req.op == FsOpKind::Delete)
}

/// Ejecuta un trabajo (todos sus pasos, deteniéndose en el primer error) sin cola: base del trabajador y de las pruebas.
pub fn run_job(pool: &HelperPool, job: &Job, cancel: &AtomicBool, on_progress: &mut dyn FnMut(usize, &FsProgress)) -> JobResult {
    let mut out = JobResult::default();
    for (i, st) in job.steps.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            out.error = Some(FsError { code: FS_CANCELLED.into(), message: "Operación cancelada".into(), conflicts: vec![] });
            out.failed_step = i;
            return out;
        }
        let r = run_step(pool, st, cancel, &mut |p| on_progress(i + 1, p));
        let produced = r.items.iter().filter(|it| !it.dst.is_empty()).cloned();
        out.produced.extend(produced);
        out.skipped.extend(r.skipped.iter().cloned());
        if let Some(e) = r.error {
            out.error = Some(e);
            out.failed_step = i;
            return out;
        }
        if st.req.op == FsOpKind::Delete {
            out.removed.extend(r.items.iter().map(|it| it.src.clone()));
        }
        // QA 48 D1: si la copia omitió algo (enlaces simbólicos hacia Windows), los borrados posteriores del origen no se
        // ejecutan: cortar se convierte en copiar y nada omitido se pierde.
        if keep_origin(&out.skipped, &job.steps[i + 1..]) {
            out.kept_origin = true;
            break;
        }
    }
    out
}

/// Cola FIFO de trabajos con un hilo trabajador. El hilo vive mientras viva el `OpsRunner` y duerme en `recv`.
pub struct OpsRunner {
    tx: Sender<(u32, Job, Arc<AtomicBool>)>,
    cancels: Arc<Mutex<HashMap<u32, Arc<AtomicBool>>>>,
    next: AtomicU32,
}

impl OpsRunner {
    /// `sink` recibe los mensajes; `notify` se llama tras cada uno (despierta a la UI por evento, sin temporizadores).
    pub fn new(pool: Arc<HelperPool>, sink: Sender<OpMsg>, notify: Arc<dyn Fn() + Send + Sync>) -> OpsRunner {
        let (tx, rx) = channel::<(u32, Job, Arc<AtomicBool>)>();
        let cancels: Arc<Mutex<HashMap<u32, Arc<AtomicBool>>>> = Arc::default();
        let map = cancels.clone();
        std::thread::Builder::new()
            .name("agm-treeops".into())
            .spawn(move || {
                while let Ok((id, job, cancel)) = rx.recv() {
                    let steps = job.steps.len();
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        run_job(&pool, &job, &cancel, &mut |step, p| {
                            let _ = sink.send(OpMsg::Progress { id, step, steps, p: *p });
                            notify();
                        })
                    }))
                    .unwrap_or_else(|_| JobResult { error: Some(FsError { code: FS_IO.into(), message: "Fallo interno al operar con archivos".into(), conflicts: vec![] }), ..Default::default() });
                    map.lock().unwrap().remove(&id);
                    let _ = sink.send(OpMsg::Done { id, job: Box::new(job), result: Box::new(result) });
                    notify();
                }
            })
            .expect("hilo agm-treeops");
        OpsRunner { tx, cancels, next: AtomicU32::new(1) }
    }

    pub fn submit(&self, job: Job) -> u32 {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let c = Arc::new(AtomicBool::new(false));
        self.cancels.lock().unwrap().insert(id, c.clone());
        let _ = self.tx.send((id, job, c));
        id
    }

    /// Cancela un trabajo en cola o en curso (termina con `cancelled`, dejando lo ya copiado).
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

#[cfg(test)]
mod tests;
