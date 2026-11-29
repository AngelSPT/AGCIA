//! Story 33: `WRITE_FILE` (escritura atómica sin pérdida de datos, architecture §8.3 y R11).
//!
//! Protecciones reutilizadas de `READ_FILE` (story 14): solo ficheros regulares (`stat` previo; apertura con
//! `O_NONBLOCK|O_NOCTTY`, un FIFO nunca cuelga; `fstat` del fd), mismo tope de tamaño que la lectura y la misma política
//! de symlinks (se siguen; se escribe el DESTINO y el enlace se conserva: no es frontera de seguridad, el visor y el
//! editor son locales y el estado lo escribe el usuario).
//!
//! Algoritmo: (1) resolver el destino; (2) comparar el SHA-256 del disco con `expect_sha256` (distinto, o el fichero ya
//! existe sin `expect`, o desapareció => `conflict`; no se escribe nada); (3) rechazar lo que no se puede escribir
//! (`perm`); (4) temporal en el MISMO directorio (modo 0600 al crearlo), propietario y modo del original, `fsync`;
//! (5) re-comprobar que el original no cambió; (6) `rename` sobre el destino y `fsync` del directorio. Cualquier fallo
//! antes del `rename` deja el original intacto y borra el temporal.
//! Límites conocidos: los xattr/ACL no se copian; un fichero con varios enlaces duros deja de compartir inodo.
use agm_proto::*;
use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Techo del tamaño del contenido a escribir y del fichero existente a comparar (igual que `READ_FILE_CAP`).
pub const WRITE_FILE_CAP: u64 = 16 * 1024 * 1024;
const O_NONBLOCK: i32 = 0o4000;
const O_NOCTTY: i32 = 0o400;
const EROFS: i32 = 30;

/// Serializa las escrituras del proceso (dos guardados del mismo fichero no se mezclan).
static WRITE_LOCK: Mutex<()> = Mutex::new(());

/// Fallo de `WRITE_FILE` con su código estable.
#[derive(Debug, PartialEq, Eq)]
pub enum Fail {
    Conflict(String),
    Perm(String),
    Io(String),
}

impl Fail {
    pub fn code(&self) -> &'static str {
        match self {
            Fail::Conflict(_) => CODE_CONFLICT,
            Fail::Perm(_) => CODE_PERM,
            Fail::Io(_) => CODE_IO,
        }
    }
    pub fn message(&self) -> &str {
        match self {
            Fail::Conflict(m) | Fail::Perm(m) | Fail::Io(m) => m,
        }
    }
}

/// Puntos donde las pruebas pueden simular una caída.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Temporal escrito y sincronizado; falta el `rename`.
    BeforeRename,
}

fn ioerr(ctx: &str, e: io::Error) -> Fail {
    let msg = format!("{ctx}: {e}");
    if e.kind() == io::ErrorKind::PermissionDenied || e.raw_os_error() == Some(EROFS) {
        Fail::Perm(msg)
    } else {
        Fail::Io(msg)
    }
}

fn sha_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Identidad de lo leído, para detectar un cambio entre la comparación y el `rename`.
#[derive(PartialEq, Eq, Clone, Copy)]
struct Ident {
    dev: u64,
    ino: u64,
    size: u64,
    mtime: i64,
    mtime_nsec: i64,
}
fn ident(m: &std::fs::Metadata) -> Ident {
    Ident {
        dev: m.dev(),
        ino: m.ino(),
        size: m.size(),
        mtime: m.mtime(),
        mtime_nsec: m.mtime_nsec(),
    }
}

/// Entrada pública: serializa y escribe.
pub fn write_file(req: &WriteFileReq, data: &[u8]) -> Result<WriteOk, Fail> {
    write_file_with(req, data, &|_| Ok(()))
}

pub fn write_file_with(
    req: &WriteFileReq,
    data: &[u8],
    fault: &dyn Fn(Stage) -> io::Result<()>,
) -> Result<WriteOk, Fail> {
    let _g = WRITE_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    if !req.eol_agnostic {
        return Err(Fail::Io(
            "eol_agnostic=false no está soportado: el helper escribe los bytes tal cual".into(),
        ));
    }
    if req.path.is_empty() || req.path.contains('\0') || !req.path.starts_with('/') {
        return Err(Fail::Io("la ruta debe ser absoluta y sin NUL".into()));
    }
    if data.len() as u64 > WRITE_FILE_CAP {
        return Err(Fail::Io(format!(
            "contenido demasiado grande ({} B; tope {} B)",
            data.len(),
            WRITE_FILE_CAP
        )));
    }
    let path = Path::new(&req.path);
    // 1) destino: los symlinks se siguen (se escribe el destino, el enlace no se toca)
    let target: PathBuf = match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => std::fs::canonicalize(path)
            .map_err(|e| ioerr("el enlace simbólico no se puede resolver (¿roto?)", e))?,
        Ok(_) => path.to_path_buf(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if req.create {
                return create_new(path, req, data, fault);
            }
            return Err(if req.expect_sha256.is_some() {
                Fail::Conflict("el fichero ya no existe (lo borró otro proceso)".into())
            } else {
                Fail::Io("el fichero no existe y no se pidió crearlo".into())
            });
        }
        Err(e) => return Err(ioerr("no se pudo consultar la ruta", e)),
    };
    // 2) debe ser regular y estar sin cambios
    let pre =
        std::fs::metadata(&target).map_err(|e| ioerr("no se pudo consultar el destino", e))?;
    if pre.is_dir() {
        return Err(Fail::Io("es un directorio".into()));
    }
    if !pre.is_file() {
        return Err(Fail::Io(
            "no es un fichero regular (FIFO, dispositivo o socket)".into(),
        ));
    }
    let mut f = OpenOptions::new()
        .read(true)
        .custom_flags(O_NONBLOCK | O_NOCTTY)
        .open(&target)
        .map_err(|e| ioerr("no se pudo abrir el destino", e))?;
    let meta = f.metadata().map_err(|e| ioerr("fstat", e))?;
    if !meta.is_file() {
        return Err(Fail::Io(
            "no es un fichero regular (FIFO, dispositivo o socket)".into(),
        ));
    }
    if meta.len() > WRITE_FILE_CAP {
        return Err(Fail::Io(format!(
            "el fichero existente es demasiado grande ({} B; tope {} B)",
            meta.len(),
            WRITE_FILE_CAP
        )));
    }
    let mut cur = Vec::with_capacity(meta.len() as usize);
    Read::by_ref(&mut f)
        .take(WRITE_FILE_CAP + 1)
        .read_to_end(&mut cur)
        .map_err(|e| ioerr("no se pudo leer el destino", e))?;
    let disk = sha_hex(&cur);
    match &req.expect_sha256 {
        None => {
            return Err(Fail::Conflict(
                "el fichero ya existe en disco y no se esperaba (otro proceso lo creó)".into(),
            ))
        }
        Some(h) if !h.eq_ignore_ascii_case(&disk) => {
            return Err(Fail::Conflict(
                "el fichero cambió en disco desde que se abrió".into(),
            ))
        }
        Some(_) => {}
    }
    // 3) permisos: sin bit de escritura => `perm` (con `rename` se reemplazaría igualmente, así que se comprueba aparte;
    // `root` ignora los bits, de ahí el chequeo explícito del modo) y se prueba la apertura para escritura (sin truncar)
    if meta.mode() & 0o222 == 0 {
        return Err(Fail::Perm("el fichero es de solo lectura".into()));
    }
    OpenOptions::new()
        .write(true)
        .custom_flags(O_NONBLOCK | O_NOCTTY)
        .open(&target)
        .map_err(|e| ioerr("sin permiso de escritura en el fichero", e))?;
    // 4-6) temporal + rename
    let dir = target
        .parent()
        .ok_or_else(|| Fail::Io("el destino no tiene directorio".into()))?;
    let (tmp_path, mut tmp) = make_temp(dir, &target)?;
    let r = (|| -> Result<(), Fail> {
        let tm = tmp.metadata().map_err(|e| ioerr("fstat del temporal", e))?;
        if (tm.uid(), tm.gid()) != (meta.uid(), meta.gid()) {
            std::os::unix::fs::fchown(&tmp, Some(meta.uid()), Some(meta.gid())).map_err(|e| {
                Fail::Perm(format!(
                    "no se puede conservar el propietario del fichero: {e}"
                ))
            })?;
        }
        tmp.write_all(data)
            .map_err(|e| ioerr("escritura del temporal", e))?;
        // chmod DESPUÉS de chown (chown limpia setuid/setgid)
        tmp.set_permissions(std::fs::Permissions::from_mode(meta.mode() & 0o7777))
            .map_err(|e| ioerr("chmod del temporal", e))?;
        tmp.sync_all().map_err(|e| ioerr("fsync del temporal", e))?;
        fault(Stage::BeforeRename).map_err(|e| ioerr("fallo simulado antes del rename", e))?;
        // el original no debe haber cambiado desde la comparación
        match std::fs::metadata(&target) {
            Ok(now) if ident(&now) == ident(&meta) => {}
            _ => {
                return Err(Fail::Conflict(
                    "el fichero cambió en disco mientras se guardaba".into(),
                ))
            }
        }
        std::fs::rename(&tmp_path, &target).map_err(|e| ioerr("rename del temporal", e))
    })();
    finish(r, &tmp_path, dir, data)
}

/// Crea un fichero que no existía (`create`): temporal + `rename` sin reemplazar (`link` falla si ya existe).
fn create_new(
    path: &Path,
    _req: &WriteFileReq,
    data: &[u8],
    fault: &dyn Fn(Stage) -> io::Result<()>,
) -> Result<WriteOk, Fail> {
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .ok_or_else(|| Fail::Io("la ruta no tiene directorio".into()))?;
    match std::fs::metadata(dir) {
        Ok(m) if m.is_dir() => {}
        Ok(_) => return Err(Fail::Io("el directorio padre no es un directorio".into())),
        Err(e) => return Err(ioerr("el directorio padre no es accesible", e)),
    }
    let (tmp_path, mut tmp) = make_temp_mode(dir, path, 0o666)?; // el umask recorta
    let r = (|| -> Result<(), Fail> {
        tmp.write_all(data)
            .map_err(|e| ioerr("escritura del temporal", e))?;
        tmp.sync_all().map_err(|e| ioerr("fsync del temporal", e))?;
        fault(Stage::BeforeRename).map_err(|e| ioerr("fallo simulado antes del rename", e))?;
        // `hard_link` no pisa un destino existente: si otro proceso lo creó entretanto => conflicto, no sobrescritura
        match std::fs::hard_link(&tmp_path, path) {
            Ok(()) => {
                let _ = std::fs::remove_file(&tmp_path);
                Ok(())
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(Fail::Conflict(
                "el fichero apareció en disco mientras se guardaba".into(),
            )),
            // O3 (QA 33): sistema de ficheros sin enlaces duros (EPERM/ENOTSUP/EOPNOTSUPP/EXDEV...): se comprueba que el
            // destino siga sin existir y se renombra (ventana de carrera de microsegundos que `link` no tiene).
            Err(_) if std::fs::symlink_metadata(path).is_ok() => Err(Fail::Conflict(
                "el fichero apareció en disco mientras se guardaba".into(),
            )),
            Err(_) => std::fs::rename(&tmp_path, path)
                .map_err(|e| ioerr("no se pudo crear el fichero", e)),
        }
    })();
    finish(r, &tmp_path, dir, data)
}

fn finish(r: Result<(), Fail>, tmp_path: &Path, dir: &Path, data: &[u8]) -> Result<WriteOk, Fail> {
    match r {
        Ok(()) => {
            let _ = std::fs::remove_file(tmp_path); // ya no existe tras el rename; no-op
            sweep_orphans(dir, tmp_path);
            if let Ok(d) = File::open(dir) {
                let _ = d.sync_all();
            }
            Ok(WriteOk {
                size: data.len() as u64,
                sha256: sha_hex(data),
            })
        }
        Err(e) => {
            let _ = std::fs::remove_file(tmp_path);
            Err(e)
        }
    }
}

/// O6 (QA 33): barre los temporales `.<nombre>.agm-<pid>-<n>.tmp` que dejó un helper que murió de verdad a mitad de
/// guardado (el temporal vive hasta el `rename`). Solo toca los del MISMO nombre base que `keep`, con el `pid` de un
/// proceso que ya no existe (`/proc/<pid>`) y de más de 60 s; con `WRITE_LOCK` tomado no hay otro guardado propio en vuelo.
fn sweep_orphans(dir: &Path, keep: &Path) {
    let Some(name) = keep.file_name().map(|n| n.to_string_lossy().into_owned()) else {
        return;
    };
    // `.<base>.agm-<pid>-<n>.tmp` -> prefijo `.<base>.agm-`
    let Some(i) = name.rfind(".agm-") else { return };
    let prefix = &name[..i + 5];
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if n == name || !n.starts_with(prefix) || !n.ends_with(".tmp") {
            continue;
        }
        let mid = &n[prefix.len()..n.len() - 4];
        let Some(pid) = mid.split('-').next().and_then(|p| p.parse::<u32>().ok()) else {
            continue;
        };
        if pid == std::process::id() || Path::new(&format!("/proc/{pid}")).exists() {
            continue;
        }
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|d| d.as_secs() >= 60);
        if old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn make_temp(dir: &Path, target: &Path) -> Result<(PathBuf, File), Fail> {
    make_temp_mode(dir, target, 0o600)
}

/// Temporal `.<nombre>.agm-<pid>-<n>.tmp` en `dir`, creado con `create_new` (nunca pisa nada).
fn make_temp_mode(dir: &Path, target: &Path, mode: u32) -> Result<(PathBuf, File), Fail> {
    use std::os::unix::ffi::OsStrExt;
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let base = target.file_name().map(|n| n.as_bytes()).unwrap_or(b"x");
    let mut cut = base.len().min(100);
    while cut > 0 && std::str::from_utf8(&base[..cut]).is_err() && cut < base.len() {
        cut -= 1;
    }
    let base = String::from_utf8_lossy(&base[..cut]).replace(['/', '\0'], "_");
    for _ in 0..100 {
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let p = dir.join(format!(".{base}.agm-{}-{n}.tmp", std::process::id()));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&p)
        {
            Ok(f) => return Ok((p, f)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(ioerr(
                    "no se pudo crear el temporal en el directorio del fichero",
                    e,
                ))
            }
        }
    }
    Err(Fail::Io("no se pudo elegir un nombre de temporal".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, FileTypeExt};

    fn req(path: &Path, expect: Option<&[u8]>, create: bool) -> WriteFileReq {
        WriteFileReq {
            path: path.to_string_lossy().into(),
            expect_sha256: expect.map(sha_hex),
            create,
            eol_agnostic: true,
        }
    }
    fn leftovers(dir: &Path) -> Vec<String> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains(".agm-"))
            .collect()
    }

    /// O6: un guardado correcto barre los temporales huérfanos (pid muerto, > 60 s) del mismo fichero y solo esos.
    #[test]
    fn barre_los_temporales_huerfanos_del_mismo_fichero() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a.txt");
        std::fs::write(&f, b"uno").unwrap();
        let viejo = std::time::SystemTime::now() - std::time::Duration::from_secs(600);
        let mk = |n: &str, mtime: std::time::SystemTime| {
            let p = d.path().join(n);
            std::fs::write(&p, b"basura").unwrap();
            std::fs::File::options()
                .write(true)
                .open(&p)
                .unwrap()
                .set_modified(mtime)
                .unwrap();
            p
        };
        let huerfano = mk(".a.txt.agm-4194303-1.tmp", viejo); // pid inexistente
        let reciente = mk(".a.txt.agm-4194303-2.tmp", std::time::SystemTime::now()); // podría estar en vuelo
        let vivo = mk(&format!(".a.txt.agm-{}-9.tmp", std::process::id()), viejo); // pid propio
        let ajeno = mk(".b.txt.agm-4194303-1.tmp", viejo); // de otro fichero
        write_file(&req(&f, Some(b"uno"), false), b"dos").unwrap();
        assert!(!huerfano.exists());
        assert!(reciente.exists() && ajeno.exists());
        assert!(vivo.exists(), "el pid propio no se barre");
    }

    #[test]
    fn escribe_y_devuelve_hash() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a.txt");
        std::fs::write(&f, b"uno").unwrap();
        let ok = write_file(&req(&f, Some(b"uno"), false), b"dos\r\n\xff").unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"dos\r\n\xff");
        assert_eq!((ok.size, ok.sha256), (6, sha_hex(b"dos\r\n\xff")));
        assert!(leftovers(d.path()).is_empty());
    }

    #[test]
    fn conflicto_no_toca_el_disco() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a.txt");
        std::fs::write(&f, b"cambiado por otro").unwrap();
        let e = write_file(&req(&f, Some(b"original"), false), b"mio").unwrap_err();
        assert_eq!(e.code(), CODE_CONFLICT);
        assert_eq!(std::fs::read(&f).unwrap(), b"cambiado por otro");
        // sin expect y el fichero existe => conflicto (nunca a ciegas), incluso con create
        assert_eq!(
            write_file(&req(&f, None, true), b"mio").unwrap_err().code(),
            CODE_CONFLICT
        );
        // borrado por otro con expect => conflicto; sin expect ni create => io
        std::fs::remove_file(&f).unwrap();
        assert_eq!(
            write_file(&req(&f, Some(b"x"), false), b"mio")
                .unwrap_err()
                .code(),
            CODE_CONFLICT
        );
        assert_eq!(
            write_file(&req(&f, None, false), b"mio")
                .unwrap_err()
                .code(),
            CODE_IO
        );
        assert!(!f.exists() && leftovers(d.path()).is_empty());
    }

    #[test]
    fn crear_nuevo_y_no_pisar_si_aparece() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("nuevo.txt");
        write_file(&req(&f, None, true), b"hola").unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"hola");
        let m = std::fs::metadata(&f).unwrap().mode() & 0o777;
        assert_eq!(m & 0o600, 0o600, "modo {m:o}");
        // carrera: el fichero aparece entre la comprobación y el enlace
        let g = d.path().join("carrera.txt");
        let gg = g.clone();
        let e = write_file_with(&req(&g, None, true), b"mio", &move |_| {
            std::fs::write(&gg, b"ajeno")
        })
        .unwrap_err();
        assert_eq!(e.code(), CODE_CONFLICT);
        assert_eq!(std::fs::read(&g).unwrap(), b"ajeno");
        assert!(leftovers(d.path()).is_empty());
        // directorio padre inexistente
        assert_eq!(
            write_file(&req(&d.path().join("no/existe.txt"), None, true), b"x")
                .unwrap_err()
                .code(),
            CODE_IO
        );
    }

    #[test]
    fn caida_antes_del_rename_deja_el_original_intacto_y_sin_temporales() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a.txt");
        std::fs::write(&f, b"original").unwrap();
        let e = write_file_with(
            &req(&f, Some(b"original"), false),
            b"nuevo contenido",
            &|s| {
                assert_eq!(s, Stage::BeforeRename);
                // en este punto el temporal existe y está completo
                assert_eq!(leftovers(d.path()).len(), 1);
                Err(io::Error::other("caída"))
            },
        )
        .unwrap_err();
        assert_eq!(e.code(), CODE_IO);
        assert_eq!(std::fs::read(&f).unwrap(), b"original");
        assert!(leftovers(d.path()).is_empty(), "{:?}", leftovers(d.path()));
        // y con `create`
        let g = d.path().join("n.txt");
        write_file_with(&req(&g, None, true), b"x", &|_| {
            Err(io::Error::other("caída"))
        })
        .unwrap_err();
        assert!(!g.exists() && leftovers(d.path()).is_empty());
    }

    #[test]
    fn cambio_concurrente_entre_comparar_y_rename_es_conflicto() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a.txt");
        std::fs::write(&f, b"original").unwrap();
        let ff = f.clone();
        let e = write_file_with(&req(&f, Some(b"original"), false), b"mio", &move |_| {
            std::fs::write(&ff, b"otro proceso")
        })
        .unwrap_err();
        assert_eq!(e.code(), CODE_CONFLICT);
        assert_eq!(std::fs::read(&f).unwrap(), b"otro proceso");
        assert!(leftovers(d.path()).is_empty());
    }

    #[test]
    fn conserva_modo_y_rechaza_solo_lectura() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("run.sh");
        std::fs::write(&f, b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o754)).unwrap();
        write_file(&req(&f, Some(b"#!/bin/sh\n"), false), b"#!/bin/sh\necho\n").unwrap();
        assert_eq!(std::fs::metadata(&f).unwrap().mode() & 0o7777, 0o754);
        // solo lectura => perm y sin tocar
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o444)).unwrap();
        let e = write_file(&req(&f, Some(b"#!/bin/sh\necho\n"), false), b"x").unwrap_err();
        assert_eq!(e.code(), CODE_PERM, "{e:?}");
        assert_eq!(std::fs::read(&f).unwrap(), b"#!/bin/sh\necho\n");
        assert_eq!(std::fs::metadata(&f).unwrap().mode() & 0o7777, 0o444);
        assert!(leftovers(d.path()).is_empty());
    }

    #[test]
    fn directorio_no_escribible_es_perm() {
        let d = tempfile::tempdir().unwrap();
        let sub = d.path().join("ro");
        std::fs::create_dir(&sub).unwrap();
        let f = sub.join("a.txt");
        std::fs::write(&f, b"x").unwrap();
        std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o555)).unwrap();
        let e = write_file(&req(&f, Some(b"x"), false), b"y");
        std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o755)).unwrap();
        if std::fs::write(sub.join("probe"), b"").is_ok() {
            // uid 0: el directorio no se puede proteger; el resultado es válido igualmente
            let _ = e;
            return;
        }
        assert_eq!(e.unwrap_err().code(), CODE_PERM);
        assert_eq!(std::fs::read(&f).unwrap(), b"x");
    }

    #[test]
    fn symlink_escribe_el_destino_y_conserva_el_enlace() {
        let d = tempfile::tempdir().unwrap();
        let real = d.path().join("real.txt");
        let link = d.path().join("enlace.txt");
        std::fs::write(&real, b"v1").unwrap();
        symlink("real.txt", &link).unwrap();
        write_file(&req(&link, Some(b"v1"), false), b"v2").unwrap();
        assert!(std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(std::fs::read_link(&link).unwrap(), Path::new("real.txt"));
        assert_eq!(std::fs::read(&real).unwrap(), b"v2");
        // symlink hacia FUERA de la carpeta: política documentada (se sigue, como el visor)
        let out = tempfile::tempdir().unwrap();
        let ext = out.path().join("fuera.txt");
        std::fs::write(&ext, b"f1").unwrap();
        let l2 = d.path().join("hacia-fuera");
        symlink(&ext, &l2).unwrap();
        write_file(&req(&l2, Some(b"f1"), false), b"f2").unwrap();
        assert_eq!(std::fs::read(&ext).unwrap(), b"f2");
        assert!(std::fs::symlink_metadata(&l2)
            .unwrap()
            .file_type()
            .is_symlink());
        // el temporal va junto al destino, no junto al enlace
        assert!(leftovers(d.path()).is_empty() && leftovers(out.path()).is_empty());
        // enlace roto => io, sin crear nada
        let roto = d.path().join("roto");
        symlink("no-existe", &roto).unwrap();
        assert_eq!(
            write_file(&req(&roto, None, true), b"x")
                .unwrap_err()
                .code(),
            CODE_IO
        );
        assert!(!d.path().join("no-existe").exists());
    }

    #[test]
    fn rechaza_no_regulares_sin_colgarse() {
        let d = tempfile::tempdir().unwrap();
        // directorio
        assert_eq!(
            write_file(&req(d.path(), Some(b""), false), b"x")
                .unwrap_err()
                .code(),
            CODE_IO
        );
        // FIFO sin escritor: no cuelga ni lo toca
        let fifo = d.path().join("fifo");
        assert!(std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success());
        let e = write_file(&req(&fifo, Some(b""), false), b"x").unwrap_err();
        assert_eq!(e.code(), CODE_IO);
        assert!(std::fs::symlink_metadata(&fifo)
            .unwrap()
            .file_type()
            .is_fifo());
        // dispositivo
        assert_eq!(
            write_file(&req(Path::new("/dev/null"), Some(b""), false), b"x")
                .unwrap_err()
                .code(),
            CODE_IO
        );
        // symlink a FIFO
        let l = d.path().join("l-fifo");
        symlink(&fifo, &l).unwrap();
        assert_eq!(
            write_file(&req(&l, Some(b""), false), b"x")
                .unwrap_err()
                .code(),
            CODE_IO
        );
    }

    #[test]
    fn peticiones_invalidas() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a");
        std::fs::write(&f, b"x").unwrap();
        for p in ["", "relativa.txt", "-C", "./a", "/tmp/a\0b"] {
            let r = WriteFileReq {
                path: p.into(),
                expect_sha256: Some(sha_hex(b"x")),
                create: true,
                eol_agnostic: true,
            };
            assert_eq!(write_file(&r, b"y").unwrap_err().code(), CODE_IO, "{p:?}");
        }
        let mut r = req(&f, Some(b"x"), false);
        r.eol_agnostic = false;
        assert_eq!(write_file(&r, b"y").unwrap_err().code(), CODE_IO);
        // demasiado grande
        let big = vec![0u8; WRITE_FILE_CAP as usize + 1];
        assert_eq!(
            write_file(&req(&f, Some(b"x"), false), &big)
                .unwrap_err()
                .code(),
            CODE_IO
        );
        assert_eq!(std::fs::read(&f).unwrap(), b"x");
    }

    #[test]
    fn nombres_largos_y_hostiles_con_temporal_valido() {
        let d = tempfile::tempdir().unwrap();
        for n in [
            "a b",
            "x;touch pwn",
            "$(touch pwn)",
            "`id`",
            "q\"uo",
            "s'q",
            "ñandú 日本",
            "salto\nlinea",
            "-guion",
            &"n".repeat(250),
            &"é".repeat(120),
        ] {
            let f = d.path().join(n);
            write_file(&req(&f, None, true), n.as_bytes())
                .unwrap_or_else(|e| panic!("{n:?}: {e:?}"));
            write_file(&req(&f, Some(n.as_bytes()), false), b"v2")
                .unwrap_or_else(|e| panic!("{n:?}: {e:?}"));
            assert_eq!(std::fs::read(&f).unwrap(), b"v2");
        }
        assert!(!d.path().join("pwn").exists());
        assert!(leftovers(d.path()).is_empty());
    }
}
