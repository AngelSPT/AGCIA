use super::{Action, PRESETS};
use agm_core::tree::Root;
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);
const OWNER: &str = "AGCIA AVD v1\n";

pub(super) fn name(value: &str) -> Result<(), String> {
    if value.is_empty()
        || value.len() > 64
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
    {
        return Err(
            "Nombre AVD inválido: usa 1–64 letras ASCII, cifras, guion o guion bajo".into(),
        );
    }
    // Nombres de dispositivo reservados por Windows, incluso con extensiones.
    let upper = value.to_ascii_uppercase();
    if matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|p| {
            upper
                .strip_prefix(p)
                .is_some_and(|n| n.len() == 1 && matches!(n.as_bytes()[0], b'1'..=b'9'))
        })
    {
        return Err("Nombre reservado por Windows".into());
    }
    Ok(())
}

fn checked(path: &Path) -> Result<(), String> {
    if !path.is_absolute() || path.to_string_lossy().chars().any(|c| c.is_control()) {
        return Err("Se requiere una ruta absoluta local sin caracteres de control".into());
    }
    #[cfg(windows)]
    if !matches!(path.components().next(), Some(std::path::Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)))
    {
        return Err("El directorio AVD debe estar en un disco local de Windows".into());
    }
    for part in path.ancestors() {
        let metadata =
            fs::symlink_metadata(part).map_err(|e| format!("{} · {e}", part.display()))?;
        if metadata.file_type().is_symlink() {
            return Err("No se admiten enlaces en rutas AVD/SDK".into());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes() & 0x400 != 0 {
                return Err("No se admiten puntos de reanálisis AVD/SDK".into());
            }
        }
    }
    Ok(())
}

fn outside(root: &Root, path: &Path) -> Result<(), String> {
    checked(path)?;
    let project = PathBuf::from(root.path());
    if let Ok(project) = project.canonicalize() {
        if path
            .canonicalize()
            .map_err(|e| e.to_string())?
            .starts_with(project)
        {
            return Err("El SDK y los perfiles AVD deben estar fuera del proyecto".into());
        }
    }
    Ok(())
}

fn text(path: &Path) -> Result<String, String> {
    checked(path)?;
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("Se esperaba un archivo AVD regular".into());
    }
    let mut out = String::new();
    file.take(128 * 1024 + 1)
        .read_to_string(&mut out)
        .map_err(|e| e.to_string())?;
    if out.len() > 128 * 1024 {
        return Err("Configuración AVD demasiado grande".into());
    }
    Ok(out)
}

fn children(path: &Path) -> Result<Vec<String>, String> {
    checked(path)?;
    let mut result = Vec::new();
    for entry in fs::read_dir(path).map_err(|e| e.to_string())?.take(513) {
        let entry = entry.map_err(|e| e.to_string())?;
        if result.len() >= 512 {
            return Err("Demasiadas entradas en directorio AVD/SDK".into());
        }
        if let Some(s) = entry.file_name().to_str() {
            result.push(s.into());
        }
    }
    Ok(result)
}

fn image_parts(image: &str) -> Result<Vec<&str>, String> {
    let parts: Vec<_> = image.split('/').collect();
    if parts.len() != 4
        || parts[0] != "system-images"
        || !parts[1].starts_with("android-")
        || parts[1].len() <= 8
        || parts[1..].iter().any(|s| {
            s.is_empty()
                || !s
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        })
    {
        return Err("Identificador de imagen de sistema inválido".into());
    }
    Ok(parts)
}

fn image_path(sdk: &Path, image: &str) -> Result<PathBuf, String> {
    image_parts(image)?;
    let path = sdk.join(image);
    checked(&path)?;
    for file in ["source.properties", "system.img"] {
        checked(&path.join(file))?;
    }
    if !path.join("system.img").is_file() {
        return Err("Imagen de sistema incompleta".into());
    }
    let properties = text(&path.join("source.properties"))?;
    let parts = image_parts(image)?;
    for (key, expected) in [
        ("SystemImage.Abi", parts[3]),
        ("SystemImage.TagId", parts[2]),
    ] {
        if properties
            .lines()
            .filter_map(|s| s.split_once('='))
            .find(|(k, _)| k.trim() == key)
            .map(|(_, v)| v.trim())
            != Some(expected)
        {
            return Err("La imagen no coincide con sus metadatos instalados".into());
        }
    }
    Ok(path)
}

pub(super) fn images(root: &Root, sdk: &Path) -> Result<Vec<String>, String> {
    outside(root, sdk)?;
    let base = sdk.join("system-images");
    if !base.try_exists().map_err(|e| e.to_string())? {
        return Ok(Vec::new());
    }
    let mut result = Vec::new();
    for api in children(&base)? {
        if !api.starts_with("android-") || name(&api).is_err() {
            continue;
        }
        for tag in children(&base.join(&api))? {
            if name(&tag).is_err() {
                continue;
            }
            for abi in children(&base.join(&api).join(&tag))? {
                if name(&abi).is_err() {
                    continue;
                }
                let image = format!("system-images/{api}/{tag}/{abi}");
                if image_path(sdk, &image).is_ok() {
                    result.push(image);
                }
                if result.len() > 512 {
                    return Err("Demasiadas imágenes instaladas".into());
                }
            }
        }
    }
    result.sort();
    Ok(result)
}

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn exclusive(path: &Path, content: &str) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("{} · {e}", path.display()))?;
    file.write_all(content.as_bytes())
        .and_then(|_| file.sync_all())
        .map_err(|e| e.to_string())
}

fn temporary(dir: &Path, content: &str) -> Result<Temp, String> {
    checked(dir)?;
    let file = dir.join(format!(
        ".agcia-{}-{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    exclusive(&file, content)?;
    Ok(Temp(file))
}

fn ini(dir: &Path, avd: &str) -> Result<String, String> {
    let path = dir.join(format!("{avd}.avd"));
    let path = path.to_str().ok_or("Ruta AVD no representable")?;
    Ok(format!(
        "avd.ini.encoding=UTF-8\npath={path}\npath.rel=avd/{avd}.avd\n"
    ))
}

fn configured(old: &str, preset: usize) -> Result<String, String> {
    if preset >= PRESETS.len() {
        return Err("Perfil de dispositivo inválido".into());
    }
    let (w, h, ram, cpu, orientation) = match preset {
        0 => (720, 1280, 2048, 2, "portrait"),
        1 => (1080, 1920, 4096, 4, "portrait"),
        _ => (1920, 1200, 4096, 4, "landscape"),
    };
    let keys = [
        "hw.lcd.width",
        "hw.lcd.height",
        "hw.ramSize",
        "hw.cpu.ncore",
        "hw.initialOrientation",
    ];
    let mut result = String::new();
    for line in old.lines() {
        if !line
            .split_once('=')
            .is_some_and(|(key, _)| keys.contains(&key.trim()))
        {
            result.push_str(line);
            result.push('\n');
        }
    }
    result.push_str(&format!("hw.lcd.width={w}\nhw.lcd.height={h}\nhw.ramSize={ram}\nhw.cpu.ncore={cpu}\nhw.initialOrientation={orientation}\n"));
    Ok(result)
}

pub(super) fn apply(
    root: &Root,
    sdk: &Path,
    home: &Path,
    action: &Action,
    active: &[(String, String)],
) -> Result<String, String> {
    outside(root, sdk)?;
    // Crear solo los dos niveles convencionales faltantes, sin seguir enlaces.
    if !home.exists() {
        let parent = home.parent().ok_or("Directorio AVD inválido")?;
        if !parent.exists() {
            checked(parent.parent().ok_or("Directorio AVD inválido")?)?;
            fs::create_dir(parent).map_err(|e| e.to_string())?;
        }
        checked(parent)?;
        fs::create_dir(home).map_err(|e| e.to_string())?;
    }
    outside(root, home)?;
    let lock = home.join(".agcia-avd-action.lock");
    exclusive(&lock, "Administración AVD en curso\n")?;
    let _lock = Temp(lock);
    let (avd, preset) = match action {
        Action::Create { name, preset, .. } | Action::Configure { name, preset } => {
            (name, Some(*preset))
        }
        Action::Archive { name } => (name, None),
        _ => return Err("Acción AVD inválida".into()),
    };
    name(avd)?;
    if let Some(preset) = preset {
        configured("", preset)?;
    }
    if active.iter().any(|(n, _)| n.eq_ignore_ascii_case(avd)) {
        return Err("Detén el AVD antes de cambiar su perfil".into());
    }
    let dir = home.join(format!("{avd}.avd"));
    let profile = home.join(format!("{avd}.ini"));
    let marker = dir.join(".agcia-owner");
    let expected_owner = format!("{OWNER}{avd}\n");
    if let Action::Create { image, preset, .. } = action {
        image_path(sdk, image)?;
        // Comparación insensible a mayúsculas también en las pruebas Unix.
        if children(home)?.iter().any(|n| {
            n.eq_ignore_ascii_case(&format!("{avd}.ini"))
                || n.eq_ignore_ascii_case(&format!("{avd}.avd"))
        }) {
            return Err("Ya existe un AVD con ese nombre; elige otro".into());
        }
        fs::create_dir(&dir).map_err(|e| e.to_string())?;
        exclusive(&marker, &expected_owner)?;
        let parts = image_parts(image)?;
        let initial = format!("AvdId={avd}\navd.ini.displayname={avd}\navd.ini.encoding=UTF-8\nimage.sysdir.1={image}/\nabi.type={}\ntag.id={}\nhw.cpu.arch={}\nhw.gpu.enabled=yes\nhw.gpu.mode=auto\nhw.keyboard=yes\nhw.lcd.density=320\ndisk.dataPartition.size=2G\n", parts[3], parts[2], if parts[3] == "arm64-v8a" { "arm64" } else { parts[3] });
        let config = temporary(&dir, &configured(&initial, *preset)?)?;
        fs::hard_link(&config.0, dir.join("config.ini")).map_err(|e| e.to_string())?;
        let mut description = ini(home, avd)?;
        description.push_str(&format!("target={}\n", parts[1]));
        let temp = temporary(home, &description)?;
        fs::hard_link(&temp.0, &profile).map_err(|e| e.to_string())?;
        return Ok(format!("AVD creado · {avd} · {}", PRESETS[*preset]));
    }
    checked(&dir)?;
    if children(&dir)?
        .iter()
        .any(|n| n.ends_with(".lock") || n.ends_with(".lock.backup"))
    {
        return Err("El AVD tiene un bloqueo de ejecución; revísalo en Device Manager".into());
    }
    if text(&marker)? != expected_owner {
        return Err("Solo se administran AVD creados por AGCIA".into());
    }
    let description = text(&profile)?;
    if !description.starts_with(&ini(home, avd)?) {
        return Err("El origen del perfil AVD ha cambiado".into());
    }
    // Rechazar claves path adicionales que puedan redirigir el perfil.
    if description
        .lines()
        .filter(|l| l.starts_with("path="))
        .count()
        != 1
        || description
            .lines()
            .filter(|l| l.starts_with("path.rel="))
            .count()
            != 1
    {
        return Err("El perfil contiene rutas ambiguas".into());
    }
    match action {
        Action::Configure { preset, .. } => {
            let config = dir.join("config.ini");
            let old = text(&config)?;
            let temp = temporary(&dir, &configured(&old, *preset)?)?;
            checked(&config)?;
            fs::rename(&temp.0, &config).map_err(|e| e.to_string())?;
            Ok(format!("AVD configurado · {avd} · {}", PRESETS[*preset]))
        }
        Action::Archive { .. } => {
            let archive = home.join(format!("{avd}.ini.agcia-archived"));
            fs::hard_link(&profile, &archive).map_err(|e| e.to_string())?;
            fs::remove_file(&profile).map_err(|e| e.to_string())?;
            Ok(format!(
                "AVD retirado · {avd}. Datos conservados en {}",
                dir.display()
            ))
        }
        _ => Err("Acción AVD inválida".into()),
    }
}

#[cfg(test)]
mod tests;
