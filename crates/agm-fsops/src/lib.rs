//! Motor de operaciones de archivo (story 46, FR-35, architecture §9.7, S68/S72/S73/S80, R17).
//! Lo comparten el helper de WSL (`agm-helper/src/fsops.rs`, adaptador del protocolo) y Windows local
//! (`agm-core::fsops`): mismo contrato y mismos tests. Sin shell, sin procesos: solo `std::fs`.
//!
//! Garantías:
//! - Confinamiento: todo lo que se escribe o borra queda bajo `canonicalize(root)`; rutas absolutas sin `..` ni NUL;
//!   el padre de cada ruta se canonicaliza y el último componente se resuelve por `symlink_metadata` (un enlace es un
//!   enlace: nunca se sigue ni se escribe a través de él).
//! - Nunca se escribe sobre un archivo existente a ciegas: la copia va a un temporal del mismo directorio y se publica
//!   sin pisar (`hard_link`/`rename`); un fallo o una cancelación borran el temporal (nada truncado).
//! - Mover entre volúmenes = copiar + verificar (SHA-256 y origen sin cambios) + borrar solo lo copiado (S80).
//! - Conflictos (S72): `Fail` devuelve `conflict` con los nombres sin tocar nada; `Copy` crea «copia», «copia 2»…;
//!   `Replace` aparta el destino y lo borra solo si todo salió bien (si no, lo restaura).
use agm_proto::*;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

mod lockok;
mod queue;
#[cfg(windows)]
mod trash_win;
pub use queue::{Queue, Sink};

/// Intervalo mínimo entre eventos de progreso (≤ 5/s).
pub const PROGRESS_EVERY: Duration = Duration::from_millis(200);
const CHUNK: usize = 256 * 1024;

/// Particularidades de la plataforma/lado donde corre el motor.
#[derive(Debug, Clone, Copy, Default)]
pub struct Opts {
    /// Valida los nombres de destino con las reglas de Windows (`<>:"/\|?*`, `CON`/`NUL`, punto/espacio final, ≤ 255).
    pub windows_names: bool,
    /// Windows local: se puede COPIAR desde cualquier ruta absoluta (portapapeles, Explorador). El helper lo deja en
    /// `false` y solo admite orígenes externos bajo `/mnt/<unidad>/` o `allow_src`.
    pub any_src: bool,
    /// Borrar = papelera de Windows (`SHFileOperationW`, `FOF_ALLOWUNDO`). En otro sistema devuelve `unsupported`.
    pub trash: bool,
}

impl Opts {
    /// Ajustes de Windows local.
    pub fn windows_local() -> Self {
        Opts {
            windows_names: true,
            any_src: true,
            trash: true,
        }
    }
}

/// Error interno con código estable.
#[derive(Debug)]
struct E {
    code: &'static str,
    msg: String,
    conflicts: Vec<String>,
}
impl E {
    fn new(code: &'static str, msg: impl Into<String>) -> E {
        E {
            code,
            msg: msg.into(),
            conflicts: vec![],
        }
    }
    fn io(e: io::Error, what: &str) -> E {
        let code = match e.kind() {
            io::ErrorKind::NotFound => FS_NOENT,
            io::ErrorKind::PermissionDenied => FS_PERM,
            _ => FS_IO,
        };
        E::new(code, format!("{what}: {e}"))
    }
}
type R<T> = Result<T, E>;

/// Estado compartido de una operación: cancelación y progreso con límite de frecuencia.
struct Cx<'a> {
    cancel: &'a AtomicBool,
    cb: &'a mut dyn FnMut(FsProgress),
    prog: FsProgress,
    last: Option<Instant>,
    opts: Opts,
    /// Story 48: el destino es una unidad de Windows vista desde WSL: enlaces simbólicos omitidos (con aviso).
    skip_links: bool,
    skipped: Vec<String>,
    /// Story 77: `FsOpReq.keep_going` (cada elemento falla por separado) y los fallos acumulados.
    keep_going: bool,
    failures: Vec<FsFailure>,
}
impl Cx<'_> {
    /// Con `keep_going`, un fallo que no es cancelación se anota y la operación sigue. `true` = anotado.
    fn soft_fail(&mut self, src: &Path, e: &E) -> bool {
        if !self.keep_going || e.code == FS_CANCELLED {
            return false;
        }
        self.failures.push(FsFailure {
            src: display_path(src),
            code: e.code.into(),
            message: e.msg.clone(),
        });
        true
    }
    fn check(&self) -> R<()> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(E::new(FS_CANCELLED, "operación cancelada"))
        } else {
            Ok(())
        }
    }
    fn tick(&mut self) {
        let now = Instant::now();
        if self
            .last
            .is_none_or(|l| now.duration_since(l) >= PROGRESS_EVERY)
        {
            self.last = Some(now);
            (self.cb)(self.prog);
        }
    }
}

/// Ejecuta una petición completa y devuelve el resultado FINAL (`done = true`). `progress` se llama como mucho 5 veces
/// por segundo. Bloqueante: llamar desde un hilo de fondo (ver `Queue`).
pub fn run(
    req: &FsOpReq,
    opts: &Opts,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(FsProgress),
) -> FsResult {
    let mut cx = Cx {
        cancel,
        cb: progress,
        prog: FsProgress::default(),
        last: None,
        opts: *opts,
        skip_links: false,
        skipped: Vec::new(),
        keep_going: req.keep_going,
        failures: Vec::new(),
    };
    let mut items = Vec::new();
    let r = exec(req, &mut cx, &mut items);
    let error = r.err().map(|e| FsError {
        code: e.code.into(),
        message: e.msg,
        conflicts: e.conflicts,
    });
    FsResult {
        done: true,
        progress: Some(cx.prog),
        items,
        error,
        skipped: cx.skipped,
        failures: cx.failures,
    }
}

// ---------------------------------------------------------------- validación de rutas y nombres

/// Ruta absoluta sin NUL ni `..`.
fn check_abs(s: &str) -> R<PathBuf> {
    if s.is_empty() || s.contains('\0') {
        return Err(E::new(FS_INVALID, "ruta vacía o con NUL"));
    }
    let p = PathBuf::from(s);
    if !p.is_absolute() {
        return Err(E::new(
            FS_INVALID,
            format!("la ruta no es absoluta: {}", short(s)),
        ));
    }
    if p.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(E::new(
            FS_INVALID,
            format!("la ruta contiene «..»: {}", short(s)),
        ));
    }
    Ok(p)
}

fn short(s: &str) -> String {
    s.chars().take(200).collect()
}

const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Nombre válido en Windows (FR-35): sin `<>:"/\|?*` ni controles, sin punto/espacio final, sin nombres reservados
/// (con o sin extensión), ≤ 255 unidades UTF-16.
pub fn valid_windows_name(n: &str) -> bool {
    if n.is_empty() || n.encode_utf16().count() > 255 || n.ends_with('.') || n.ends_with(' ') {
        return false;
    }
    if n.chars()
        .any(|c| (c as u32) < 0x20 || "<>:\"/\\|?*".contains(c))
    {
        return false;
    }
    let stem = n
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    !RESERVED.contains(&stem.as_str())
}

/// Un único componente de nombre, válido para el sistema de destino.
fn check_name(n: &OsStr, opts: &Opts) -> R<()> {
    let bad = |why: &str| {
        Err(E::new(
            FS_BADNAME,
            format!("nombre no válido ({why}): {}", short(&n.to_string_lossy())),
        ))
    };
    let b = n.as_encoded_bytes();
    if b.is_empty() || b == b"." || b == b".." || b.contains(&0) || b.contains(&b'/') {
        return bad("vacío, punto, barra o NUL");
    }
    if opts.windows_names {
        match n.to_str() {
            Some(s) if valid_windows_name(s) => {}
            _ => return bad("reglas de Windows"),
        }
    } else if b.len() > 255 {
        return bad("más de 255 bytes");
    }
    Ok(())
}

/// Nombre dado por el usuario para crear/renombrar: además, sin separadores de ninguna plataforma.
fn check_new_name(n: &str, opts: &Opts) -> R<OsString> {
    let o = OsString::from(n);
    check_name(&o, opts)?;
    Ok(o)
}

fn lstat(p: &Path) -> io::Result<fs::Metadata> {
    fs::symlink_metadata(p)
}
fn exists(p: &Path) -> bool {
    lstat(p).is_ok()
}
fn is_real_dir(m: &fs::Metadata) -> bool {
    m.file_type().is_dir()
}

/// (padre canónico, nombre) de una ruta: el padre se resuelve (sigue enlaces de DIRECTORIOS intermedios, que se
/// comprueban después contra la raíz) y el último componente queda literal.
fn split(p: &Path) -> R<(PathBuf, OsString)> {
    let name = p.file_name().ok_or_else(|| {
        E::new(
            FS_INVALID,
            format!("ruta sin nombre: {}", short(&p.to_string_lossy())),
        )
    })?;
    let parent = p
        .parent()
        .ok_or_else(|| E::new(FS_INVALID, "ruta sin carpeta padre"))?;
    let cp = fs::canonicalize(parent)
        .map_err(|e| E::io(e, &format!("carpeta {}", short(&parent.to_string_lossy()))))?;
    Ok((cp, name.to_owned()))
}

/// Como `split` pero exige que el padre canónico quede bajo la raíz canónica. La propia raíz no es una ruta válida
/// (su padre queda fuera): no se puede mover, borrar ni renombrar.
fn split_in(p: &Path, croot: &Path) -> R<(PathBuf, OsString)> {
    let (cp, name) = split(p)?;
    if !cp.starts_with(croot) {
        return Err(E::new(
            FS_OUTSIDE,
            format!("fuera del proyecto: {}", short(&p.to_string_lossy())),
        ));
    }
    Ok((cp, name))
}

/// `/mnt/<unidad>/…` (letra única).
fn under_mnt_drive(p: &Path) -> bool {
    let mut c = p.components();
    matches!(c.next(), Some(Component::RootDir))
        && matches!(c.next(), Some(Component::Normal(n)) if n == "mnt")
        && matches!(c.next(), Some(Component::Normal(d)) if d.as_encoded_bytes().len() == 1 && d.as_encoded_bytes()[0].is_ascii_alphabetic())
        && c.next().is_some()
}

/// Origen externo permitido solo para copiar: Windows local (cualquiera), `/mnt/<unidad>/` o raíces de `allow_src`.
fn external_src_ok(cparent: &Path, req: &FsOpReq, opts: &Opts) -> bool {
    if opts.any_src || under_mnt_drive(cparent) {
        return true;
    }
    req.allow_src
        .iter()
        .filter_map(|a| check_abs(a).ok())
        .filter_map(|a| fs::canonicalize(a).ok())
        .any(|a| cparent.starts_with(a))
}

/// Ruta para mostrar/devolver: en Windows sin el prefijo `\\?\` de `canonicalize`.
pub fn display_path(p: &Path) -> String {
    let s = p.to_string_lossy();
    if let Some(r) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{r}")
    } else if let Some(r) = s.strip_prefix(r"\\?\") {
        r.to_string()
    } else {
        s.into_owned()
    }
}

// ---------------------------------------------------------------- conflictos

/// «nombre copia.ext», «nombre copia 2.ext»… que no exista en `dir`.
fn unique_name(dir: &Path, name: &OsStr) -> R<OsString> {
    let p = Path::new(name);
    let stem = p.file_stem().unwrap_or(name).to_owned();
    let ext = p.extension().map(|e| e.to_owned());
    for i in 1..10_000u32 {
        let mut n = stem.clone();
        n.push(if i == 1 {
            " copia".to_string()
        } else {
            format!(" copia {i}")
        });
        if let Some(e) = &ext {
            n.push(".");
            n.push(e);
        }
        if !exists(&dir.join(&n)) {
            return Ok(n);
        }
    }
    Err(E::new(FS_CONFLICT, "demasiadas copias con el mismo nombre"))
}

static COUNTER: AtomicU64 = AtomicU64::new(0);
fn tmp_name(prefix: &str) -> OsString {
    OsString::from(format!(
        ".agm-{prefix}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ))
}

/// Aparta `target` (rename, no sigue enlaces) para poder restaurarlo si la operación falla.
fn move_aside(target: &Path) -> R<PathBuf> {
    let dir = target
        .parent()
        .ok_or_else(|| E::new(FS_INVALID, "destino sin padre"))?;
    let a = dir.join(tmp_name("old"));
    fs::rename(target, &a).map_err(|e| E::io(e, "no se pudo apartar el destino existente"))?;
    Ok(a)
}

// ---------------------------------------------------------------- exploración y borrado

/// Cuenta entradas y bytes sin seguir enlaces; rechaza tipos especiales (FIFO, dispositivos, sockets) y, si procede,
/// nombres inválidos para el destino. No modifica nada.
fn scan(p: &Path, cx: &Cx, check_names: bool, strict: bool) -> R<(u64, u64)> {
    cx.check()?;
    let m = lstat(p).map_err(|e| E::io(e, &short(&p.to_string_lossy())))?;
    let ft = m.file_type();
    if ft.is_symlink() {
        return Ok((1, 0));
    }
    if ft.is_file() {
        return Ok((1, m.len()));
    }
    if !ft.is_dir() {
        return if strict {
            Err(E::new(
                FS_UNSUPPORTED,
                format!(
                    "tipo de archivo no soportado (FIFO, dispositivo o socket): {}",
                    short(&p.to_string_lossy())
                ),
            ))
        } else {
            Ok((1, 0))
        };
    }
    let (mut n, mut b) = (1, 0);
    for ent in fs::read_dir(p).map_err(|e| E::io(e, "no se pudo listar"))? {
        let ent = ent.map_err(|e| E::io(e, "no se pudo listar"))?;
        if check_names {
            check_name(&ent.file_name(), &cx.opts)?;
        }
        let (cn, cb) = scan(&ent.path(), cx, check_names, strict)?;
        n += cn;
        b += cb;
    }
    Ok((n, b))
}

fn rm_file(p: &Path) -> io::Result<()> {
    match fs::remove_file(p) {
        #[cfg(windows)]
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            // Windows: un archivo de solo lectura no se borra sin quitar el atributo.
            let mut perm = fs::metadata(p)?.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            perm.set_readonly(false);
            fs::set_permissions(p, perm)?;
            fs::remove_file(p)
        }
        r => r,
    }
}

/// Borra un árbol sin seguir enlaces (un enlace se borra como enlace). Cancelable y con progreso.
fn remove_tree(p: &Path, cx: &mut Cx) -> R<()> {
    cx.check()?;
    let m = lstat(p).map_err(|e| E::io(e, &short(&p.to_string_lossy())))?;
    if is_real_dir(&m) {
        for ent in fs::read_dir(p).map_err(|e| E::io(e, "no se pudo listar"))? {
            let ent = ent.map_err(|e| E::io(e, "no se pudo listar"))?;
            remove_tree(&ent.path(), cx)?;
        }
        fs::remove_dir(p).map_err(|e| {
            E::io(
                e,
                &format!("no se pudo borrar {}", short(&p.to_string_lossy())),
            )
        })?;
    } else {
        rm_file(p).map_err(|e| {
            E::io(
                e,
                &format!("no se pudo borrar {}", short(&p.to_string_lossy())),
            )
        })?;
    }
    cx.prog.n += 1;
    cx.tick();
    Ok(())
}

/// Borrado silencioso (restos de una operación fallida); sin progreso ni cancelación.
fn remove_quiet(p: &Path) {
    let Ok(m) = lstat(p) else { return };
    if is_real_dir(&m) {
        if let Ok(rd) = fs::read_dir(p) {
            for e in rd.flatten() {
                remove_quiet(&e.path());
            }
        }
        let _ = fs::remove_dir(p);
    } else {
        let _ = rm_file(p);
    }
}

// ---------------------------------------------------------------- copia

type RecFile = (PathBuf, PathBuf, [u8; 32], u64, Option<SystemTime>);

/// Lo que se registra al copiar para verificar y borrar el origen (mover entre volúmenes).
#[derive(Default)]
struct Rec {
    /// (origen, destino, sha256, longitud, mtime del origen al abrirlo)
    files: Vec<RecFile>,
    /// Origen en pre-orden: archivos/enlaces (`false`) y carpetas (`true`).
    order: Vec<(PathBuf, bool)>,
}

#[cfg(unix)]
fn same_file(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    a.dev() == b.dev() && a.ino() == b.ino()
}
#[cfg(not(unix))]
fn same_file(_: &fs::Metadata, _: &fs::Metadata) -> bool {
    true
}

fn open_src(p: &Path, pre: &fs::Metadata) -> R<fs::File> {
    let mut o = fs::OpenOptions::new();
    o.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.custom_flags(0o4000 | 0o400); // O_NONBLOCK | O_NOCTTY: un FIFO intercambiado no cuelga el open
    }
    let f = o.open(p).map_err(|e| {
        E::io(
            e,
            &format!("no se pudo abrir {}", short(&p.to_string_lossy())),
        )
    })?;
    let m = f.metadata().map_err(|e| E::io(e, "metadata"))?;
    // Carrera: entre el `lstat` y el `open` el origen pudo cambiarse por otra cosa (enlace, FIFO).
    if !m.is_file() || !same_file(pre, &m) {
        return Err(E::new(
            FS_IO,
            format!(
                "el origen cambió durante la operación: {}",
                short(&p.to_string_lossy())
            ),
        ));
    }
    Ok(f)
}

#[cfg(unix)]
fn copy_perms(m: &fs::Metadata, to: &Path) {
    use std::os::unix::fs::PermissionsExt;
    // Sin setuid/setgid/sticky: copiar no debe crear binarios con privilegios.
    let _ = fs::set_permissions(
        to,
        fs::Permissions::from_mode(m.permissions().mode() & 0o777),
    );
}
#[cfg(not(unix))]
fn copy_perms(m: &fs::Metadata, to: &Path) {
    if m.permissions().readonly() {
        let _ = fs::set_permissions(to, m.permissions());
    }
}

/// Copia un archivo regular a `dst` (que no debe existir): temporal en el mismo directorio y publicación sin pisar.
fn copy_file(
    src: &Path,
    pre: &fs::Metadata,
    dst: &Path,
    cx: &mut Cx,
    rec: Option<&mut Rec>,
) -> R<()> {
    let mut f = open_src(src, pre)?;
    let mtime = pre.modified().ok();
    let dir = dst
        .parent()
        .ok_or_else(|| E::new(FS_INVALID, "destino sin padre"))?;
    let tmp = dir.join(tmp_name("tmp"));
    let mut out = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|e| E::io(e, "no se pudo crear el archivo temporal"))?;
    let r = (|| -> R<([u8; 32], u64)> {
        let mut h = Sha256::new();
        let mut buf = vec![0u8; CHUNK];
        let mut total = 0u64;
        loop {
            cx.check()?;
            let n = f
                .read(&mut buf)
                .map_err(|e| E::io(e, "lectura del origen"))?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
            out.write_all(&buf[..n])
                .map_err(|e| E::io(e, "escritura del destino"))?;
            total += n as u64;
            cx.prog.bytes += n as u64;
            cx.tick();
        }
        let now = f.metadata().map_err(|e| E::io(e, "metadata"))?;
        if now.len() != total {
            return Err(E::new(FS_IO, "el origen cambió mientras se copiaba"));
        }
        if rec.is_some() {
            out.sync_all().map_err(|e| E::io(e, "sync del destino"))?;
        }
        Ok((h.finalize().into(), total))
    })();
    drop(out);
    let (sha, len) = match r {
        Ok(x) => x,
        Err(e) => {
            let _ = rm_file(&tmp);
            return Err(e);
        }
    };
    copy_perms(pre, &tmp);
    if let Err(e) = publish(&tmp, dst) {
        let _ = rm_file(&tmp);
        return Err(e);
    }
    if let Some(rec) = rec {
        rec.files
            .push((src.to_path_buf(), dst.to_path_buf(), sha, len, mtime));
        rec.order.push((src.to_path_buf(), false));
    }
    cx.prog.n += 1;
    cx.tick();
    Ok(())
}

/// Publica `tmp` como `dst` sin pisar un archivo existente.
fn publish(tmp: &Path, dst: &Path) -> R<()> {
    #[cfg(unix)]
    {
        match fs::hard_link(tmp, dst) {
            Ok(()) => return fs::remove_file(tmp).map_err(|e| E::io(e, "temporal")),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                return Err(E::new(
                    FS_CONFLICT,
                    format!("ya existe: {}", short(&dst.to_string_lossy())),
                ))
            }
            Err(_) => {} // el FS no admite enlaces duros (p. ej. drvfs): se cae al rename tras comprobar
        }
    }
    if exists(dst) {
        return Err(E::new(
            FS_CONFLICT,
            format!("ya existe: {}", short(&dst.to_string_lossy())),
        ));
    }
    fs::rename(tmp, dst).map_err(|e| E::io(e, "no se pudo publicar la copia"))
}

#[cfg(unix)]
fn make_symlink(target: &Path, link: &Path, _src: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}
#[cfg(windows)]
fn make_symlink(target: &Path, link: &Path, src: &Path) -> io::Result<()> {
    if fs::metadata(src).map(|m| m.is_dir()).unwrap_or(false) {
        std::os::windows::fs::symlink_dir(target, link)
    } else {
        std::os::windows::fs::symlink_file(target, link)
    }
}

/// Copia recursiva SIN seguir enlaces: un enlace se copia como enlace (los circulares no hacen bucle).
fn copy_tree(src: &Path, dst: &Path, cx: &mut Cx, mut rec: Option<&mut Rec>) -> R<()> {
    cx.check()?;
    let m = lstat(src).map_err(|e| E::io(e, &short(&src.to_string_lossy())))?;
    let ft = m.file_type();
    if ft.is_symlink() && cx.skip_links {
        cx.skipped.push(short(&src.to_string_lossy()));
        cx.prog.n += 1;
        cx.tick();
        Ok(())
    } else if ft.is_symlink() {
        let t = fs::read_link(src).map_err(|e| E::io(e, "no se pudo leer el enlace"))?;
        make_symlink(&t, dst, src).map_err(|e| {
            E::io(
                e,
                &format!(
                    "no se pudo crear el enlace {}",
                    short(&dst.to_string_lossy())
                ),
            )
        })?;
        if let Some(r) = rec.as_deref_mut() {
            r.order.push((src.to_path_buf(), false));
        }
        cx.prog.n += 1;
        cx.tick();
        Ok(())
    } else if ft.is_file() {
        copy_file(src, &m, dst, cx, rec)
    } else if ft.is_dir() {
        fs::create_dir(dst).map_err(|e| {
            if e.kind() == io::ErrorKind::AlreadyExists {
                E::new(
                    FS_CONFLICT,
                    format!("ya existe: {}", short(&dst.to_string_lossy())),
                )
            } else {
                E::io(e, "no se pudo crear la carpeta")
            }
        })?;
        if let Some(r) = rec.as_deref_mut() {
            r.order.push((src.to_path_buf(), true));
        }
        let mut names: Vec<OsString> = fs::read_dir(src)
            .map_err(|e| E::io(e, "no se pudo listar"))?
            .map(|e| e.map(|e| e.file_name()))
            .collect::<Result<_, _>>()
            .map_err(|e| E::io(e, "no se pudo listar"))?;
        names.sort();
        for n in names {
            check_name(&n, &cx.opts)?;
            copy_tree(&src.join(&n), &dst.join(&n), cx, rec.as_deref_mut())?;
        }
        copy_perms(&m, dst);
        cx.prog.n += 1;
        cx.tick();
        Ok(())
    } else {
        Err(E::new(
            FS_UNSUPPORTED,
            format!(
                "tipo de archivo no soportado: {}",
                short(&src.to_string_lossy())
            ),
        ))
    }
}

fn hash_file(p: &Path) -> io::Result<[u8; 32]> {
    let mut f = fs::File::open(p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(h.finalize().into());
        }
        h.update(&buf[..n]);
    }
}

/// Mover entre volúmenes: copia + verificación + borrado de lo copiado. Un fallo antes del borrado deshace el destino
/// y deja el origen intacto.
fn cross_move(src: &Path, target: &Path, cx: &mut Cx, items: &mut Vec<FsItem>) -> R<()> {
    let (n, _) = scan(src, cx, true, true)?;
    cx.prog.total += n.saturating_sub(1);
    let mut rec = Rec::default();
    let r = (|| -> R<()> {
        copy_tree(src, target, cx, Some(&mut rec))?;
        cx.check()?;
        for (s, d, sha, len, mtime) in &rec.files {
            let ok = hash_file(d).is_ok_and(|h| &h == sha);
            let now = lstat(s).ok();
            let same = now
                .as_ref()
                .is_some_and(|m| m.is_file() && m.len() == *len && m.modified().ok() == *mtime);
            if !ok || !same {
                return Err(E::new(FS_IO, format!("la verificación falló para {} (copia distinta u origen modificado): el origen no se borra", short(&s.to_string_lossy()))));
            }
        }
        Ok(())
    })();
    if let Err(e) = r {
        if e.code != FS_CANCELLED {
            remove_quiet(target); // rollback: el destino es nuestro y está incompleto o es dudoso
        } else {
            items.push(FsItem {
                src: display_path(src),
                dst: display_path(target),
            }); // parcial: se informa
        }
        return Err(e);
    }
    // Borrado del origen: solo lo que se copió; archivos primero y carpetas en orden inverso (no vacías se respetan).
    let mut left = false;
    for (p, is_dir) in rec.order.iter().rev() {
        let r = if *is_dir {
            fs::remove_dir(p)
        } else {
            rm_file(p)
        };
        if r.is_err() {
            left = true;
        }
    }
    if left {
        items.push(FsItem {
            src: display_path(src),
            dst: display_path(target),
        });
        return Err(E::new(FS_IO, "copiado y verificado, pero no se pudo borrar todo el origen (quedan elementos nuevos o sin permiso)"));
    }
    Ok(())
}

/// `true` si la ruta no puede ir a la Papelera de Windows: UNC (incluye `\\wsl.localhost`), unidad que no es fija o
/// ruta sin unidad. Fuera de Windows no aplica (la papelera devuelve `unsupported`).
fn no_recycle(p: &Path) -> bool {
    #[cfg(windows)]
    {
        trash_win::no_recycle(p)
    }
    #[cfg(not(windows))]
    {
        let _ = p;
        false
    }
}

fn is_exdev(e: &io::Error) -> bool {
    if cfg!(windows) {
        e.raw_os_error() == Some(17)
    } else {
        e.raw_os_error() == Some(18)
    }
}

// ---------------------------------------------------------------- operaciones

fn exec(req: &FsOpReq, cx: &mut Cx, items: &mut Vec<FsItem>) -> R<()> {
    let root = check_abs(&req.root)?;
    let croot = fs::canonicalize(&root).map_err(|e| E::io(e, "raíz del proyecto"))?;
    if !croot.is_dir() {
        return Err(E::new(FS_INVALID, "la raíz del proyecto no es una carpeta"));
    }
    cx.check()?;
    match req.op {
        FsOpKind::Delete => op_delete(req, &croot, cx, items),
        FsOpKind::Mkdir | FsOpKind::Touch => op_create(req, &croot, cx, items),
        FsOpKind::Rename => op_rename(req, &croot, cx, items),
        FsOpKind::Copy | FsOpKind::Move => op_transfer(req, &croot, cx, items),
    }
}

fn op_delete(req: &FsOpReq, croot: &Path, cx: &mut Cx, items: &mut Vec<FsItem>) -> R<()> {
    if req.src.is_empty() {
        return Err(E::new(FS_INVALID, "nada que borrar"));
    }
    let mut targets: Vec<PathBuf> = Vec::new();
    for s in &req.src {
        let (cp, name) = split_in(&check_abs(s)?, croot)?;
        let t = cp.join(name);
        lstat(&t).map_err(|e| E::io(e, &format!("no existe {}", short(s))))?;
        if !targets.contains(&t) {
            targets.push(t);
        }
    }
    // Un origen dentro de otro ya se borra con el contenedor.
    let all = targets.clone();
    targets.retain(|t| !all.iter().any(|o| o != t && t.starts_with(o)));
    if cx.opts.trash && !req.permanent {
        // D1 (QA 46): sin papelera en la ubicación (red, UNC de WSL, extraíbles) el shell borraría definitivo en silencio.
        // Se rechaza ANTES de tocar nada con `norecycle` para que la UI avise y reenvíe con `permanent`.
        let sin: Vec<String> = targets
            .iter()
            .filter(|t| no_recycle(t))
            .map(|t| display_path(t))
            .collect();
        if !sin.is_empty() {
            return Err(E {
                code: FS_NORECYCLE,
                msg: "esta ubicación no tiene papelera: se eliminaría definitivamente".into(),
                conflicts: sin,
            });
        }
        cx.prog.total = targets.len() as u64;
        #[cfg(not(windows))]
        return Err(E::new(FS_UNSUPPORTED, "la papelera solo existe en Windows"));
        #[cfg(windows)]
        return trash_batch(&targets, cx, items);
    }
    let mut total = 0;
    let mut keep: Vec<&PathBuf> = Vec::new();
    for t in &targets {
        match scan(t, cx, false, false) {
            Ok((n, _)) => {
                total += n;
                keep.push(t);
            }
            Err(e) if cx.soft_fail(t, &e) => {}
            Err(e) => return Err(e),
        }
    }
    cx.prog.total = total;
    for t in keep {
        match remove_tree(t, cx) {
            Ok(()) => items.push(FsItem {
                src: display_path(t),
                dst: String::new(),
            }),
            Err(e) if cx.soft_fail(t, &e) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Papelera de Windows por lote (una sola llamada). Story 77 (R45): si el lote falla y hay `keep_going`, se reintenta
/// elemento a elemento (los que el shell ya había enviado antes de fallar cuentan como hechos) para atribuir el fallo.
#[cfg(windows)]
fn trash_batch(targets: &[PathBuf], cx: &mut Cx, items: &mut Vec<FsItem>) -> R<()> {
    let done = |t: &PathBuf, items: &mut Vec<FsItem>, cx: &mut Cx| {
        items.push(FsItem {
            src: display_path(t),
            dst: String::new(),
        });
        cx.prog.n += 1;
    };
    match trash_win::trash(targets) {
        Ok(()) => {
            for t in targets {
                done(t, items, cx);
            }
            Ok(())
        }
        Err(e) if !cx.keep_going || targets.len() < 2 => Err(E::new(
            FS_IO,
            format!("no se pudo mover a la papelera: {e}"),
        )),
        Err(_) => {
            for t in targets {
                cx.check()?;
                if !exists(t) {
                    done(t, items, cx); // el lote ya lo había enviado antes de fallar
                    continue;
                }
                match trash_win::trash(std::slice::from_ref(t)) {
                    Ok(()) => done(t, items, cx),
                    Err(e) => {
                        let e = E::new(FS_IO, format!("no se pudo mover a la papelera: {e}"));
                        cx.soft_fail(t, &e);
                    }
                }
            }
            Ok(())
        }
    }
}

fn op_create(req: &FsOpReq, croot: &Path, cx: &mut Cx, items: &mut Vec<FsItem>) -> R<()> {
    let (cp, name) = split_in(&check_abs(&req.dst)?, croot)?;
    check_name(&name, &cx.opts)?;
    cx.prog.total = 1;
    let mut name = name;
    if exists(&cp.join(&name)) {
        match req.conflict {
            FsConflict::Copy => name = unique_name(&cp, &name)?,
            _ => {
                return Err(E {
                    code: FS_CONFLICT,
                    msg: "ya existe".into(),
                    conflicts: vec![name.to_string_lossy().into_owned()],
                })
            }
        }
    }
    let t = cp.join(&name);
    let r = if req.op == FsOpKind::Mkdir {
        fs::create_dir(&t)
    } else {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&t)
            .map(|_| ())
    };
    r.map_err(|e| {
        if e.kind() == io::ErrorKind::AlreadyExists {
            E {
                code: FS_CONFLICT,
                msg: "ya existe".into(),
                conflicts: vec![name.to_string_lossy().into_owned()],
            }
        } else {
            E::io(e, "no se pudo crear")
        }
    })?;
    cx.prog.n = 1;
    items.push(FsItem {
        src: String::new(),
        dst: display_path(&t),
    });
    Ok(())
}

fn op_rename(req: &FsOpReq, croot: &Path, cx: &mut Cx, items: &mut Vec<FsItem>) -> R<()> {
    if req.src.len() != 1 {
        return Err(E::new(FS_INVALID, "renombrar exige exactamente un origen"));
    }
    let (cp, old) = split_in(&check_abs(&req.src[0])?, croot)?;
    let new = check_new_name(&req.dst, &cx.opts)?;
    let from = cp.join(&old);
    lstat(&from).map_err(|e| E::io(e, &format!("no existe {}", short(&req.src[0]))))?;
    cx.prog.total = 1;
    if new == old {
        return Err(E::new(FS_SAME, "el nombre nuevo es igual al actual"));
    }
    let mut to = cp.join(&new);
    // Solo cambia mayúsculas/minúsculas en un FS que no las distingue: no es un conflicto consigo mismo.
    let case_only = cx.opts.windows_names
        && new.to_string_lossy().to_lowercase() == old.to_string_lossy().to_lowercase();
    let mut aside = None;
    if !case_only && exists(&to) {
        match req.conflict {
            FsConflict::Fail => {
                return Err(E {
                    code: FS_CONFLICT,
                    msg: "ya existe".into(),
                    conflicts: vec![new.to_string_lossy().into_owned()],
                })
            }
            FsConflict::Copy => to = cp.join(unique_name(&cp, &new)?),
            FsConflict::Replace => aside = Some(move_aside(&to)?),
        }
    }
    if let Err(e) = fs::rename(&from, &to) {
        if let Some(a) = aside {
            let _ = fs::rename(a, &to);
        }
        return Err(E::io(e, "no se pudo renombrar"));
    }
    if let Some(a) = aside {
        remove_quiet(&a);
    }
    cx.prog.n = 1;
    items.push(FsItem {
        src: display_path(&from),
        dst: display_path(&to),
    });
    Ok(())
}

/// Un origen ya validado de copiar/mover.
struct Plan {
    path: PathBuf,
    name: OsString,
    is_dir: bool,
}

fn op_transfer(req: &FsOpReq, croot: &Path, cx: &mut Cx, items: &mut Vec<FsItem>) -> R<()> {
    let moving = req.op == FsOpKind::Move;
    if req.src.is_empty() {
        return Err(E::new(FS_INVALID, "nada que copiar o mover"));
    }
    let cdst = fs::canonicalize(check_abs(&req.dst)?)
        .map_err(|e| E::io(e, &format!("carpeta de destino {}", short(&req.dst))))?;
    if !cdst.is_dir() {
        return Err(E::new(FS_INVALID, "el destino no es una carpeta"));
    }
    if !cdst.starts_with(croot) {
        return Err(E::new(
            FS_OUTSIDE,
            format!("destino fuera del proyecto: {}", short(&req.dst)),
        ));
    }
    // Story 48 (S69): copiar desde WSL hacia una unidad de Windows (`/mnt/<unidad>/…`) exige nombres válidos en Windows
    // (se rechaza ANTES de tocar nada) y omite los enlaces simbólicos (que Windows no admite) avisando de ello.
    if !cx.opts.windows_names && under_mnt_drive(&cdst) {
        cx.opts.windows_names = true;
        cx.skip_links = true;
    }
    // Fase 1: validar TODO antes de tocar nada.
    let mut plans: Vec<Plan> = Vec::new();
    let mut seen: HashSet<OsString> = HashSet::new();
    let mut conflicts: Vec<String> = Vec::new();
    // D2 (QA 46): un origen contenido en otro origen ya viaja con su contenedor (como en `op_delete`); si no, mover
    // `[a, a/b]` movería `a` y fallaría con `noent` en `a/b` a medias.
    let abs: Vec<PathBuf> = req.src.iter().map(|s| check_abs(s)).collect::<R<_>>()?;
    let keep: Vec<(&String, &PathBuf)> = req
        .src
        .iter()
        .zip(abs.iter())
        .filter(|(_, p)| !abs.iter().any(|o| o != *p && p.starts_with(o)))
        .collect();
    for (s, p) in keep {
        let (cp, name) = split(p)?;
        let internal = cp.starts_with(croot);
        if !internal && (moving || !external_src_ok(&cp, req, &cx.opts)) {
            return Err(E::new(
                FS_OUTSIDE,
                format!("origen fuera del proyecto: {}", short(s)),
            ));
        }
        check_name(&name, &cx.opts)?;
        let path = cp.join(&name);
        let m = lstat(&path).map_err(|e| E::io(e, &format!("no existe {}", short(s))))?;
        let is_dir = is_real_dir(&m);
        if is_dir && cdst.starts_with(&path) {
            return Err(E::new(
                FS_INSIDE,
                format!(
                    "no se puede copiar o mover una carpeta dentro de sí misma: {}",
                    short(s)
                ),
            ));
        }
        let target = cdst.join(&name);
        if target == path {
            let same = moving || req.conflict == FsConflict::Replace;
            if same {
                return Err(E::new(
                    FS_SAME,
                    format!("el origen y el destino son el mismo: {}", short(s)),
                ));
            }
        }
        if req.conflict == FsConflict::Replace && path.starts_with(&target) && path != target {
            return Err(E::new(
                FS_INSIDE,
                format!("reemplazar destruiría el origen: {}", short(s)),
            ));
        }
        let dup = !seen.insert(name.clone()) && req.conflict != FsConflict::Copy;
        if dup || (exists(&target) && req.conflict == FsConflict::Fail) {
            conflicts.push(name.to_string_lossy().into_owned());
        }
        if !moving {
            let (n, _) = scan(&path, cx, true, true)?;
            cx.prog.total += n;
        } else {
            cx.prog.total += 1;
        }
        plans.push(Plan { path, name, is_dir });
    }
    if !conflicts.is_empty() {
        return Err(E {
            code: FS_CONFLICT,
            msg: "ya existen elementos con ese nombre en el destino".into(),
            conflicts,
        });
    }
    // Fase 2: ejecutar en orden (FIFO por petición); cada elemento completo se informa aunque falle uno posterior.
    for pl in &plans {
        cx.check()?;
        if let Err(e) = transfer_one(req, moving, &cdst, pl, cx, items) {
            if cx.soft_fail(&pl.path, &e) {
                continue;
            }
            if e.code == FS_CANCELLED
                && items
                    .last()
                    .is_some_and(|i| i.src == display_path(&pl.path))
            {
                // Cancelado a medias: el elemento consta en `items` (parcial); se marca para que «K de N» no lo cuente.
                cx.failures.push(FsFailure {
                    src: display_path(&pl.path),
                    code: FS_CANCELLED.into(),
                    message: "cancelado a medias".into(),
                });
            }
            return Err(e);
        }
    }
    Ok(())
}

fn transfer_one(
    req: &FsOpReq,
    moving: bool,
    cdst: &Path,
    pl: &Plan,
    cx: &mut Cx,
    items: &mut Vec<FsItem>,
) -> R<()> {
    let name = if req.conflict == FsConflict::Copy && exists(&cdst.join(&pl.name)) {
        unique_name(cdst, &pl.name)?
    } else {
        pl.name.clone()
    };
    let target = cdst.join(&name);
    let mut aside = None;
    if exists(&target) {
        match req.conflict {
            FsConflict::Replace => aside = Some(move_aside(&target)?),
            _ => {
                return Err(E {
                    code: FS_CONFLICT,
                    msg: "ya existe".into(),
                    conflicts: vec![name.to_string_lossy().into_owned()],
                })
            }
        }
    }
    let r: R<()> = if moving {
        match fs::rename(&pl.path, &target) {
            Ok(()) => {
                cx.prog.n += 1;
                cx.tick();
                Ok(())
            }
            Err(e) if is_exdev(&e) => cross_move(&pl.path, &target, cx, items),
            Err(e) => Err(E::io(
                e,
                &format!("no se pudo mover {}", short(&pl.path.to_string_lossy())),
            )),
        }
    } else {
        let r = copy_tree(&pl.path, &target, cx, None);
        if let Err(e) = &r {
            // Un fallo (no una cancelación) deshace la copia a medias de este elemento; al cancelar queda lo ya copiado
            // y se informa. Con `Replace` siempre se deshace (el original se restaura).
            if e.code != FS_CANCELLED || aside.is_some() {
                remove_quiet(&target);
            } else {
                items.push(FsItem {
                    src: display_path(&pl.path),
                    dst: display_path(&target),
                });
            }
        }
        r
    };
    match r {
        Ok(()) => {
            if let Some(a) = aside {
                remove_quiet(&a);
            }
            items.push(FsItem {
                src: display_path(&pl.path),
                dst: display_path(&target),
            });
            let _ = pl.is_dir;
            Ok(())
        }
        Err(e) => {
            if let Some(a) = aside {
                remove_quiet(&target);
                let _ = fs::rename(a, &target);
            }
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests;
