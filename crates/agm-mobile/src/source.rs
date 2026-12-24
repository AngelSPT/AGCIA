//! Posiciones del editor (líneas a partir de uno) y clases JVM de Android.
use crate::apk::{self, Apk};
use agm_core::tree::Root;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub class: String,
    pub path: String,
    pub line: u32,
    pub dirty: bool,
}

fn ident(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with(|c: char| c.is_ascii_digit())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_$".contains(&b))
}

/// Resolución determinista para clases comunes Java/Kotlin. jdb confirma
/// la clase y la tabla de líneas del código compilado al colocar el punto.
pub fn location(
    path: &str,
    line: u32,
    dirty: bool,
    header: impl Iterator<Item = String>,
) -> Result<Location, String> {
    let (base, ext) = path
        .rsplit(['/', '\\'])
        .next()
        .and_then(|s| s.rsplit_once('.'))
        .ok_or("Selecciona un archivo Kotlin o Java")?;
    if !matches!(ext, "kt" | "java") || !ident(base) || line == 0 {
        return Err("Selecciona una línea de un archivo .kt o .java".into());
    }
    let mut package = String::new();
    let mut class = if ext == "kt" {
        format!("{base}Kt")
    } else {
        base.to_string()
    };
    for text in header.take(line.min(2000) as usize) {
        let text = text.split("//").next().unwrap_or_default().trim();
        if let Some(package_name) = text.strip_prefix("package ") {
            let id = package_name
                .split([';', ' ', '\t'])
                .find(|s| !s.is_empty())
                .unwrap_or_default();
            if !id.split('.').all(ident) {
                return Err("Paquete JVM no reconocido".into());
            }
            package = format!("{id}.");
        }
        if let Some(v) = text
            .strip_prefix("@file:JvmName(\"")
            .and_then(|s| s.split_once('"'))
            .map(|v| v.0)
            .filter(|v| ident(v))
        {
            class = v.into();
        }
        let mut tokens = text.split_whitespace();
        while let Some(t) = tokens.next() {
            if matches!(t, "class" | "interface" | "object" | "enum" | "record") {
                if let Some(v) = tokens
                    .next()
                    .and_then(|s| s.split(['{', '(', '<', ':']).next())
                    .filter(|v| ident(v) && *v != "class")
                {
                    class = v.into()
                }
                break;
            }
        }
    }
    Ok(Location {
        class: format!("{package}{class}"),
        path: path.into(),
        line,
        dirty,
    })
}

pub(crate) fn source_path(root: &Root, path: &str) -> Result<std::path::PathBuf, String> {
    let base = apk::project_path(root);
    let rel = Path::new(path)
        .strip_prefix(root.path())
        .map_err(|_| "El archivo no pertenece a la raíz activa")?;
    if rel
        .components()
        .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return Err("Ruta de fuente fuera del proyecto".into());
    }
    let full = base.join(rel);
    let meta = apk::safe_metadata(&base, &full)?;
    if !meta.is_file() {
        return Err("La fuente ya no está disponible".into());
    }
    Ok(full)
}

pub fn validate(root: &Root, apk: &Apk, loc: &Location) -> Result<(), String> {
    validate_all(root, apk, std::slice::from_ref(loc))
}

pub(crate) fn validate_all(root: &Root, apk: &Apk, locations: &[Location]) -> Result<(), String> {
    let binary = apk::validated_path(root, apk)?;
    let built = binary
        .metadata()
        .and_then(|m| m.modified())
        .map_err(|e| e.to_string())?;
    for loc in locations {
        if loc.dirty {
            return Err("Guarda el archivo y recompila antes de activar el punto".into());
        }
        let source = source_path(root, &loc.path)?;
        if source
            .metadata()
            .and_then(|m| m.modified())
            .map_err(|e| e.to_string())?
            > built
        {
            return Err(
                "El archivo cambió después de generar la APK. Vuelve a compilar e instalar.".into(),
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn java_y_kotlin_usan_el_nombre_de_la_clase_o_el_archivo() {
        for (path, text, expected) in [
            (
                "Main.kt",
                "package ejemplo.app\nfun inicio() {}",
                "ejemplo.app.MainKt",
            ),
            (
                "Main.kt",
                "package ejemplo.app\nclass Pantalla : Activity() {",
                "ejemplo.app.Pantalla",
            ),
            (
                "Main.java",
                "package ejemplo.app;\npublic class Main {",
                "ejemplo.app.Main",
            ),
            (
                "Foto.kt",
                "@file:JvmName(\"Fotos\")\npackage ejemplo",
                "ejemplo.Fotos",
            ),
        ] {
            assert_eq!(
                location(path, 2, false, text.lines().map(str::to_owned))
                    .unwrap()
                    .class,
                expected
            );
        }
        assert!(location("x.rs", 1, false, std::iter::empty()).is_err());
    }
    #[test]
    fn no_admite_fuentes_de_otras_carpetas() {
        let temp = tempfile::tempdir().unwrap();
        let root = Root::Local {
            path: temp.path().to_string_lossy().into(),
        };
        assert!(source_path(&root, "/etc/passwd").is_err());
        assert!(source_path(&root, &format!("{}/../x", root.path())).is_err());
    }
}
