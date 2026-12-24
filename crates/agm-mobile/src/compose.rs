//! Previews Kotlin de nivel superior; ejecución explícita en un emulador.
use crate::{
    apk::{self, Apk},
    device, gradle, run,
};
use agm_core::tree::Root;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub path: String,
    pub line: u32,
    pub class: String,
    pub function: String,
    pub name: String,
}

#[derive(Clone)]
struct Token {
    text: String,
    line: u32,
}
fn ident(s: &str) -> bool {
    if s.len() > 128 {
        return false;
    }
    let mut b = s.bytes();
    b.next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == b'_')
        && b.all(|c| c.is_ascii_alphanumeric() || c == b'_')
}
// Un lexer pequeño conserva cadenas para las anotaciones, pero nunca interpreta
// comentarios/cuerpos como declaraciones. Los límites de archivo acotan memoria.
fn tokens(text: &str) -> Result<Vec<Token>, String> {
    let b = text.as_bytes();
    let (mut i, mut line, mut result) = (0, 1, Vec::new());
    while i < b.len() {
        let start = i;
        if b[i].is_ascii_whitespace() {
            if b[i] == b'\n' {
                line += 1;
            }
            i += 1;
            continue;
        }
        if b[i..].starts_with(b"//") {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b[i..].starts_with(b"/*") {
            let mut depth = 1;
            i += 2;
            while i < b.len() && depth > 0 {
                if b[i..].starts_with(b"/*") {
                    depth += 1;
                    i += 2;
                } else if b[i..].starts_with(b"*/") {
                    depth -= 1;
                    i += 2;
                } else {
                    if b[i] == b'\n' {
                        line += 1;
                    }
                    i += 1;
                }
            }
            if depth != 0 {
                return Err("Comentario Kotlin incompleto".into());
            }
            continue;
        }
        let token_line = line;
        if b[i..].starts_with(b"\"\"\"") {
            i += 3;
            while i < b.len() && !b[i..].starts_with(b"\"\"\"") {
                if b[i] == b'\n' {
                    line += 1;
                }
                i += 1;
            }
            if i == b.len() {
                return Err("Cadena Kotlin incompleta".into());
            }
            i += 3;
        } else if matches!(b[i], b'"' | b'\'') {
            let quote = b[i];
            i += 1;
            let mut closed = false;
            while i < b.len() {
                if b[i] == b'\n' {
                    line += 1;
                }
                if b[i] == b'\\' {
                    i = (i + 2).min(b.len());
                } else if b[i] == quote {
                    i += 1;
                    closed = true;
                    break;
                } else {
                    i += 1;
                }
            }
            if !closed {
                return Err("Cadena Kotlin incompleta".into());
            }
        } else if b[i].is_ascii_alphanumeric() || b[i] == b'_' {
            i += 1;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
        } else {
            i += text[i..].chars().next().unwrap().len_utf8();
        }
        result.push(Token {
            text: text[start..i].into(),
            line: token_line,
        });
    }
    Ok(result)
}
fn close(t: &[Token], start: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (i, token) in t.iter().enumerate().skip(start) {
        if token.text == "(" {
            depth += 1;
        }
        if token.text == ")" {
            depth = depth.checked_sub(1)?;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}
fn safe_defaults(tokens: &[Token]) -> bool {
    tokens.split(|t| t.text == ",").all(|param| {
        let Some(eq) = param.iter().position(|t| t.text == "=") else {
            return false;
        };
        if eq != 3
            || !ident(&param[0].text)
            || param[1].text != ":"
            || !matches!(
                param[2].text.as_str(),
                "Int" | "Long" | "Float" | "Double" | "Boolean" | "String" | "Char"
            )
        {
            return false;
        }
        let value = param[eq + 1..]
            .iter()
            .map(|t| t.text.as_str())
            .collect::<String>();
        matches!(value.as_str(), "true" | "false")
            || value.parse::<f64>().is_ok()
            || (value.starts_with('"') && value.ends_with('"') && !value.contains(['$', '\\']))
            || (value.starts_with('\'') && value.ends_with('\'') && value.chars().count() == 3)
    })
}
fn file_class(stem: &str) -> String {
    let mut name: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if !name.is_empty() {
        name[..1].make_ascii_uppercase();
    }
    format!("{name}Kt")
}
fn parse(text: &str, path: &str) -> Result<Vec<Preview>, String> {
    let t = tokens(text)?;
    let (mut i, mut depth) = (0, 0usize);
    let (mut package, mut jvm) = (String::new(), None);
    let (mut annotations, mut composable) = (Vec::<String>::new(), false);
    let mut result = Vec::new();
    while i < t.len() {
        let s = t[i].text.as_str();
        if s == "{" {
            depth += 1;
            annotations.clear();
            composable = false;
        }
        if s == "}" {
            depth = depth.saturating_sub(1);
        }
        if depth != 0 {
            i += 1;
            continue;
        }
        if s == "package" {
            i += 1;
            let mut parts = Vec::new();
            while i < t.len() && ident(&t[i].text) {
                parts.push(t[i].text.clone());
                i += 1;
                if i < t.len() && t[i].text == "." {
                    i += 1;
                } else {
                    break;
                }
            }
            package = parts.join(".");
            continue;
        }
        if s == "@" {
            i += 1;
            let mut name = String::new();
            while i < t.len() && (ident(&t[i].text) || matches!(t[i].text.as_str(), "." | ":")) {
                // Annotation names have no whitespace within them.
                name.push_str(&t[i].text);
                i += 1;
                if i >= t.len() || !matches!(t[i].text.as_str(), "." | ":") {
                    break;
                }
                name.push_str(&t[i].text);
                i += 1;
            }
            let mut args = String::new();
            if i < t.len() && t[i].text == "(" {
                let end = close(&t, i).ok_or("Anotación Kotlin incompleta")?;
                args = t[i + 1..end]
                    .iter()
                    .map(|v| v.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" ");
                i = end + 1;
            }
            match name.as_str() {
                "Preview" | "androidx.compose.ui.tooling.preview.Preview" => annotations.push(args),
                "Composable" | "androidx.compose.runtime.Composable" => composable = true,
                "file:JvmName" | "file:kotlin.jvm.JvmName" => {
                    let v = args.trim_matches('"');
                    if !ident(v) {
                        return Err("@file:JvmName no compatible".into());
                    }
                    jvm = Some(v.to_string());
                }
                "file:JvmMultifileClass" | "JvmName" => {
                    return Err("Anotación JVM no compatible con previews".into());
                }
                _ => {}
            }
            continue;
        }
        if s == "fun" {
            let selected = composable && !annotations.is_empty();
            let pending = std::mem::take(&mut annotations);
            composable = false;
            if selected {
                let name = t.get(i + 1).ok_or("Falta función de preview")?;
                if !ident(&name.text) || t.get(i + 2).is_none_or(|v| v.text != "(") {
                    i += 1;
                    continue;
                }
                let end = close(&t, i + 2).ok_or("Parámetros Kotlin incompletos")?;
                if end != i + 3 && !safe_defaults(&t[i + 3..end]) {
                    i = end + 1;
                    continue;
                }
                let stem = Path::new(path)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("");
                let class = jvm.clone().unwrap_or_else(|| file_class(stem));
                if !ident(&class) || (!package.is_empty() && !package.split('.').all(ident)) {
                    return Err("Clase JVM de preview no compatible".into());
                }
                for args in pending {
                    if result.len() >= 512 {
                        return Err("Demasiadas previews (máximo 512)".into());
                    }
                    result.push(Preview {
                        path: path.into(),
                        line: t[i].line,
                        class: if package.is_empty() {
                            class.clone()
                        } else {
                            format!("{package}.{class}")
                        },
                        function: name.text.clone(),
                        name: if args.is_empty() {
                            name.text.clone()
                        } else {
                            args.chars().take(256).collect()
                        },
                    });
                }
                i = end;
            }
        } else if matches!(
            s,
            "class" | "object" | "interface" | "val" | "var" | "typealias"
        ) {
            annotations.clear();
            composable = false;
        }
        i += 1;
    }
    Ok(result)
}

struct Snapshot {
    previews: Vec<Preview>,
    hash: Vec<u8>,
    newest: std::time::SystemTime,
}
fn snapshot(root: &Root, artifact: &Apk) -> Result<Snapshot, String> {
    apk::validated_path(root, artifact)?;
    if !artifact.variant.to_ascii_lowercase().ends_with("debug") {
        return Err("Las previews requieren una variante debug".into());
    }
    let base = apk::project_path(root);
    let mut module = base.clone();
    for part in artifact
        .module
        .trim_start_matches(':')
        .split(':')
        .filter(|s| !s.is_empty())
    {
        if !ident(part)
            && !part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        {
            return Err("Módulo no compatible".into());
        }
        module.push(part);
    }
    let src = module.join("src");
    if !apk::safe_metadata(&base, &src)?.is_dir() {
        return Err("No existe src en el módulo seleccionado".into());
    }
    let flavor = &artifact.variant[..artifact.variant.len() - 5];
    let mut sets = vec!["main".to_string(), "debug".into(), artifact.variant.clone()];
    if !flavor.is_empty() {
        sets.push(flavor.into());
    }
    let mut stack: Vec<(PathBuf, usize)> = Vec::new();
    for set in sets {
        let dir = src.join(set);
        if apk::safe_metadata(&base, &dir).is_ok_and(|m| m.is_dir()) {
            stack.push((dir, 0));
        }
    }
    stack.sort();
    stack.dedup();
    let (mut remaining, mut total) = (8192usize, 0usize);
    let started = Instant::now();
    let mut files = Vec::new();
    while let Some((dir, depth)) = stack.pop() {
        if depth > 24 || started.elapsed() > Duration::from_secs(5) {
            return Err("Búsqueda Compose excedió el límite".into());
        }
        apk::safe_metadata(&base, &dir)?;
        for entry in fs::read_dir(&dir).map_err(|e| e.to_string())? {
            remaining = remaining
                .checked_sub(1)
                .ok_or("Demasiadas fuentes Compose")?;
            let path = entry.map_err(|e| e.to_string())?.path();
            let Ok(meta) = apk::safe_metadata(&base, &path) else {
                continue;
            };
            if meta.is_dir() {
                stack.push((path, depth + 1));
            } else if meta.is_file() {
                files.push(path);
            }
        }
    }
    // Las opciones del build también forman parte de la revisión renderizada.
    for dir in [&base, &module] {
        for name in [
            "build.gradle",
            "build.gradle.kts",
            "settings.gradle",
            "settings.gradle.kts",
            "gradle.properties",
            "gradle/libs.versions.toml",
        ] {
            let path = dir.join(name);
            if apk::safe_metadata(&base, &path).is_ok_and(|m| m.is_file()) {
                files.push(path);
            }
        }
    }
    files.sort();
    files.dedup();
    let mut hash = Sha256::new();
    let mut previews = Vec::new();
    let mut newest = std::time::UNIX_EPOCH;
    for path in files {
        let meta = apk::safe_metadata(&base, &path)?;
        if meta.len() > 2 * 1024 * 1024 {
            return Err("Fuente/recurso Compose demasiado grande".into());
        }
        total += meta.len() as usize;
        if total > 32 * 1024 * 1024 {
            return Err("Fuentes Compose exceden 32 MiB".into());
        }
        let mut bytes = Vec::new();
        fs::File::open(&path)
            .map_err(|e| e.to_string())?
            .take(2 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 != meta.len() {
            return Err("La fuente cambió durante el descubrimiento".into());
        }
        newest = newest.max(meta.modified().map_err(|e| e.to_string())?);
        hash.update(path.to_string_lossy().as_bytes());
        hash.update([0]);
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(&bytes);
        if path.extension().is_some_and(|v| v == "kt") {
            let rel = path.strip_prefix(&base).map_err(|e| e.to_string())?;
            let editor = format!(
                "{}/{}",
                root.path().trim_end_matches(['/', '\\']),
                rel.iter()
                    .map(|s| s.to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/")
            );
            previews.extend(parse(
                std::str::from_utf8(&bytes).map_err(|_| "Fuente Kotlin no UTF-8")?,
                &editor,
            )?);
            if previews.len() > 512 {
                return Err("Demasiadas previews (máximo 512)".into());
            }
        }
    }
    if previews.len() > 512 {
        return Err("Demasiadas previews (máximo 512)".into());
    }
    previews.sort_by(|a, b| (&a.path, a.line, &a.name).cmp(&(&b.path, b.line, &b.name)));
    Ok(Snapshot {
        previews,
        hash: hash.finalize().to_vec(),
        newest,
    })
}

pub fn discover(root: &Root, apk: &Apk) -> Result<Vec<Preview>, String> {
    Ok(snapshot(root, apk)?.previews)
}
fn check(stop: &AtomicBool) -> Result<(), String> {
    if stop.load(Ordering::Acquire) {
        Err("Vista previa cancelada".into())
    } else {
        Ok(())
    }
}
fn launch_result(text: &str, component: &str) -> Result<(), String> {
    if text.lines().any(|l| l.trim() == "Status: ok")
        && text
            .lines()
            .any(|l| l.trim() == format!("Activity: {component}"))
        && !text.contains("Error")
        && !text.contains("Exception")
        && !text.contains("Warning")
        && !text.contains("not started")
        && !text.contains("intent has been delivered")
    {
        Ok(())
    } else {
        Err(format!(
            "PreviewActivity no confirmó el render; revisa ui-tooling debugImplementation y el manifiesto · {}",
            text.chars().take(1024).collect::<String>()
        ))
    }
}

pub fn render(
    root: &Root,
    serial: &str,
    artifact: &Apk,
    preview: &Preview,
    rebuild: bool,
    stop: &AtomicBool,
    mut progress: impl FnMut(String),
) -> Result<Apk, String> {
    check(stop)?;
    if !serial
        .strip_prefix("emulator-")
        .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err("Selecciona un emulador para la vista previa".into());
    }
    let before = snapshot(root, artifact)?;
    if !before.previews.contains(preview) {
        return Err("La preview cambió; actualiza la lista".into());
    }
    let current = if rebuild {
        check(stop)?;
        progress(format!(
            "Compilando {}:{}",
            artifact.module, artifact.variant
        ));
        gradle::assemble(
            root,
            &artifact.module,
            &artifact.variant,
            stop,
            &mut progress,
        )?;
        apk::refreshed(root, artifact)?
    } else {
        artifact.clone()
    };
    let revalidate = || -> Result<(), String> {
        check(stop)?;
        let now = snapshot(root, &current)?;
        if before.hash != now.hash || !now.previews.contains(preview) {
            return Err("Las fuentes cambiaron durante el render; vuelve a compilar".into());
        }
        let binary = apk::validated_path(root, &current)?;
        if now.newest
            > binary
                .metadata()
                .and_then(|m| m.modified())
                .map_err(|e| e.to_string())?
        {
            return Err("Las fuentes son posteriores al APK; vuelve a compilar".into());
        }
        Ok(())
    };
    revalidate()?;
    progress(device::install(root, serial, &current, stop)?);
    revalidate()?;
    let component = format!(
        "{}/androidx.compose.ui.tooling.PreviewActivity",
        current.package
    );
    let composable = format!("{}.{}", preview.class, preview.function);
    let mut cmd = device::adb(root, serial)?;
    cmd.args([
        "shell",
        "am",
        "start",
        "-W",
        "-S",
        "-n",
        &component,
        "--es",
        "composable",
        &composable,
    ]);
    let output = run::run_until(cmd, Duration::from_secs(30), stop)
        .map_err(|e| format!("Render Compose · {e}"))?;
    launch_result(&output, &component)?;
    revalidate()?;
    progress(format!(
        "Configuración del emulador (los ajustes de @Preview no se aplican). PreviewActivity abierta · {} · {}:{}; revisa el emulador y Logcat si la función falla",
        preview.function, preview.path, preview.line
    ));
    Ok(current)
}

#[cfg(test)]
mod tests;
