//! Carpeta temporal de las capturas pegadas en una terminal (story 60, FR-41 c, S88/S104): `%TEMP%\agm-paste\`.
//!
//! Vive en el lado Windows (se lee desde WSL por `/mnt/c/…`). Limpieza: al salir se borran los PNG de ESTE proceso
//! ([`remove_mine`]; otra instancia de AGCIA no pierde los suyos) y al arrancar los de más de 24 h ([`remove_older`], hilo de
//! fondo). Nunca se recorre más allá de la propia carpeta ni se sigue un enlace simbólico.
use crate::clipimg::{capture_name, save_unique, Create};
use crate::diag::LockOk;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

pub const DIR_NAME: &str = "agm-paste";
/// Antigüedad a partir de la cual un PNG se borra al arrancar.
pub const MAX_AGE: Duration = Duration::from_secs(24 * 3600);

static MINE: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// `%TEMP%\agm-paste` (en Windows; en otros sistemas, el temporal del sistema).
pub fn dir() -> PathBuf {
    std::env::temp_dir().join(DIR_NAME)
}

/// Guarda `png` como archivo NUEVO `captura-….png` en `dir` (si existe, sufijo ` copia`, S72: nunca se sobrescribe ni se sigue
/// un enlace) y devuelve su ruta. `track` = lo registra para [`remove_mine`]. Bloqueante: llamar desde un hilo de fondo.
pub fn save_png_in(dir: &Path, png: &[u8], track: bool) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| {
        format!(
            "No se pudo crear la carpeta temporal «{}»: {e}",
            dir.display()
        )
    })?;
    let mut made = PathBuf::new();
    save_unique(&capture_name(), |name| {
        let path = dir.join(name);
        let mut f = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Err(Create::Exists),
            Err(e) => {
                return Err(Create::Fail(format!(
                    "No se pudo crear «{name}» en la carpeta temporal: {e}"
                )))
            }
        };
        if let Err(e) = std::io::Write::write_all(&mut f, png) {
            drop(f);
            let _ = std::fs::remove_file(&path);
            return Err(Create::Fail(format!("No se pudo escribir «{name}»: {e}")));
        }
        made = path;
        Ok(())
    })?;
    if track {
        MINE.lock_ok().push(made.clone());
    }
    Ok(made)
}

/// [`save_png_in`] en `%TEMP%\agm-paste`, registrando el archivo para borrarlo al salir.
pub fn save_png(png: &[u8]) -> Result<PathBuf, String> {
    save_png_in(&dir(), png, true)
}

/// Ruta canónica (sin nombres cortos 8.3; en Windows `\\?\C:\…`, que `to_wsl` entiende) o la misma si no se puede.
pub fn canonical(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// Borra los PNG que este proceso guardó. Devuelve cuántos. Idempotente.
pub fn remove_mine() -> usize {
    let list = std::mem::take(&mut *MINE.lock_ok());
    let n = list
        .iter()
        .filter(|p| std::fs::remove_file(p).is_ok())
        .count();
    // la carpeta se retira si quedó vacía (si otra instancia tiene archivos, `remove_dir` falla y no pasa nada)
    let _ = std::fs::remove_dir(dir());
    n
}

/// Borra de `dir` los archivos regulares `*.png` con más de `max_age` (por fecha de modificación; los enlaces simbólicos y las
/// subcarpetas no se tocan). `now` se inyecta para las pruebas. Devuelve cuántos.
pub fn remove_older_in(dir: &Path, max_age: Duration, now: SystemTime) -> usize {
    // QA 60: si la propia carpeta es un enlace/junction (otro programa la sustituyó), no se recorre ni se borra nada.
    match std::fs::symlink_metadata(dir) {
        Ok(md) if md.is_dir() && !md.file_type().is_symlink() => {}
        _ => return 0,
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut n = 0;
    for e in rd.flatten() {
        let p = e.path();
        let Ok(md) = std::fs::symlink_metadata(&p) else {
            continue;
        };
        if !md.is_file() || p.extension().is_none_or(|x| !x.eq_ignore_ascii_case("png")) {
            continue;
        }
        let old = md
            .modified()
            .ok()
            .and_then(|m| now.duration_since(m).ok())
            .is_some_and(|age| age > max_age);
        if old && std::fs::remove_file(&p).is_ok() {
            n += 1;
        }
    }
    let _ = std::fs::remove_dir(dir); // solo si quedó vacía
    n
}

/// Arranque: borra las capturas de más de 24 h de `%TEMP%\agm-paste` (llamar desde un hilo de fondo).
pub fn remove_older() -> usize {
    remove_older_in(&dir(), MAX_AGE, SystemTime::now())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("agm-pastedir-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn guarda_sin_pisar_y_el_contenido_es_el_mismo() {
        let d = tmp("save");
        let a = save_png_in(&d, b"\x89PNGa", false).unwrap();
        let b = save_png_in(&d, b"\x89PNGb", false).unwrap();
        assert_ne!(a, b, "el segundo no pisa al primero");
        assert_eq!(std::fs::read(&a).unwrap(), b"\x89PNGa");
        assert_eq!(std::fs::read(&b).unwrap(), b"\x89PNGb");
        assert!(a
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("captura-"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn limpia_solo_los_png_viejos() {
        let d = tmp("old");
        std::fs::create_dir_all(d.join("sub.png")).unwrap();
        std::fs::write(d.join("viejo.png"), b"x").unwrap();
        std::fs::write(d.join("otro.txt"), b"x").unwrap();
        let now = SystemTime::now();
        assert_eq!(
            remove_older_in(&d, MAX_AGE, now),
            0,
            "recién creado: se conserva"
        );
        let later = now + Duration::from_secs(25 * 3600);
        assert_eq!(remove_older_in(&d, MAX_AGE, later), 1);
        assert!(!d.join("viejo.png").exists());
        assert!(
            d.join("otro.txt").exists() && d.join("sub.png").is_dir(),
            "ni .txt ni subcarpetas"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn no_sigue_enlaces_simbolicos() {
        let d = tmp("link");
        std::fs::create_dir_all(&d).unwrap();
        let target = tmp("link-target");
        std::fs::write(&target, b"x").unwrap();
        std::os::unix::fs::symlink(&target, d.join("enlace.png")).unwrap();
        let later = SystemTime::now() + Duration::from_secs(25 * 3600);
        assert_eq!(remove_older_in(&d, MAX_AGE, later), 0);
        assert!(target.exists());
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_file(&target);
    }

    #[test]
    fn remove_mine_borra_lo_registrado() {
        let d = tmp("mine");
        let p = save_png_in(&d, b"x", true).unwrap();
        assert!(p.exists());
        assert!(remove_mine() >= 1);
        assert!(!p.exists());
        assert_eq!(remove_mine(), 0, "idempotente");
        let _ = std::fs::remove_dir_all(&d);
    }
}
