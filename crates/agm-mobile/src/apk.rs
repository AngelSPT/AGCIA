//! Descubrimiento acotado de artefactos AGP; nunca ejecuta scripts del proyecto.
use agm_core::tree::Root;
use std::{
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
    time::SystemTime,
};

const MAX_ENTRIES: usize = 8192;
const MAX_DEPTH: usize = 8;
const MAX_METADATA: u64 = 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Apk {
    pub module: String,
    pub variant: String,
    pub relative: String,
    pub package: String,
    path: PathBuf,
    modified: SystemTime,
    size: u64,
    origin: Root,
}

pub(crate) fn project_path(root: &Root) -> PathBuf {
    #[cfg(windows)]
    if let Root::Wsl { distro, path } = root {
        return PathBuf::from(agm_core::model::to_windows(path, distro));
    }
    PathBuf::from(root.path())
}

fn linked(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

/// Comprueba cada componente, incluidos los ancestros internos, sin seguir enlaces.
pub(crate) fn safe_metadata(base: &Path, path: &Path) -> Result<fs::Metadata, String> {
    let rel = path
        .strip_prefix(base)
        .map_err(|_| "APK fuera del proyecto")?;
    let mut current = base.to_path_buf();
    let mut meta = fs::symlink_metadata(&current).map_err(|e| e.to_string())?;
    if linked(&meta) {
        return Err("No se admiten enlaces ni junctions".into());
    }
    for component in rel.components() {
        let Component::Normal(part) = component else {
            return Err("Ruta de APK no válida".into());
        };
        current.push(part);
        meta = fs::symlink_metadata(&current).map_err(|e| e.to_string())?;
        if linked(&meta) {
            return Err("No se admiten enlaces ni junctions".into());
        }
    }
    Ok(meta)
}

fn normal_relative(value: &str) -> bool {
    !value.is_empty()
        && !value.contains(['\\', ':'])
        && value
            .split('/')
            .all(|p| !p.is_empty() && p != "." && p != ".." && !p.chars().any(char::is_control))
}

fn identifier(value: &str) -> bool {
    let mut chars = value.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

struct Scan<'a> {
    root: &'a Root,
    base: PathBuf,
    remaining: usize,
    found: Vec<Apk>,
}

impl Scan<'_> {
    fn entries(&mut self, dir: &Path) -> Result<Vec<fs::DirEntry>, String> {
        let mut paths = Vec::new();
        for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
            if self.remaining == 0 {
                return Err(
                    "Proyecto demasiado grande para buscar APK; reduce los módulos o salidas"
                        .into(),
                );
            }
            self.remaining -= 1;
            paths.push(entry.map_err(|e| e.to_string())?);
        }
        paths.sort_by_key(|e| e.file_name());
        Ok(paths)
    }

    fn modules(&mut self, dir: &Path, depth: usize) -> Result<(), String> {
        if safe_metadata(&self.base, dir).is_err() {
            return Ok(());
        }
        let outputs = dir.join("build/outputs/apk");
        if safe_metadata(&self.base, &outputs).is_ok_and(|m| m.is_dir()) {
            self.outputs(&outputs, dir, 0)?;
        }
        if depth == MAX_DEPTH {
            return Ok(());
        }
        for entry in self.entries(dir)? {
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if !kind.is_dir()
                || name.starts_with('.')
                || matches!(
                    name,
                    "build"
                        | "node_modules"
                        | "target"
                        | "vendor"
                        | "dist"
                        | "out"
                        | "androidTest"
                        | "src"
                )
            {
                continue;
            }
            self.modules(&path, depth + 1)?;
        }
        Ok(())
    }

    fn outputs(&mut self, dir: &Path, module: &Path, depth: usize) -> Result<(), String> {
        for entry in self.entries(dir)? {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if name.eq_ignore_ascii_case("androidTest") {
                continue;
            }
            let Ok(meta) = safe_metadata(&self.base, &path) else {
                continue;
            };
            if meta.is_dir() && depth < MAX_DEPTH {
                self.outputs(&path, module, depth + 1)?;
            } else if meta.is_file() && name == "output-metadata.json" && meta.len() <= MAX_METADATA
            {
                self.metadata(&path, module)?;
            }
        }
        Ok(())
    }

    fn metadata(&mut self, path: &Path, module: &Path) -> Result<(), String> {
        let mut bytes = Vec::new();
        fs::File::open(path)
            .map_err(|e| e.to_string())?
            .take(MAX_METADATA + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_METADATA {
            return Ok(());
        }
        let Ok(json) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            return Ok(());
        };
        if json["artifactType"]["type"].as_str() != Some("APK") {
            return Ok(());
        }
        let (Some(variant), Some(package), Some(elements)) = (
            json["variantName"].as_str(),
            json["applicationId"].as_str(),
            json["elements"].as_array(),
        ) else {
            return Ok(());
        };
        if !identifier(variant)
            || variant.to_ascii_lowercase().contains("androidtest")
            || !package.split('.').all(identifier)
        {
            return Ok(());
        }
        let module_rel = module.strip_prefix(&self.base).map_err(|e| e.to_string())?;
        let module = format!(
            ":{}",
            module_rel
                .iter()
                .map(|p| p.to_string_lossy())
                .collect::<Vec<_>>()
                .join(":")
        );
        for element in elements {
            let Some(output) = element["outputFile"].as_str() else {
                continue;
            };
            if !normal_relative(output) || !output.ends_with(".apk") {
                continue;
            }
            let apk_path = path.parent().unwrap().join(output);
            let Ok(meta) = safe_metadata(&self.base, &apk_path) else {
                continue;
            };
            if !meta.is_file() || meta.len() == 0 {
                continue;
            }
            let Ok(modified) = meta.modified() else {
                continue;
            };
            let relative = apk_path
                .strip_prefix(&self.base)
                .unwrap()
                .iter()
                .map(|p| p.to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            self.found.push(Apk {
                module: module.clone(),
                variant: variant.into(),
                relative,
                package: package.into(),
                path: apk_path,
                modified,
                size: meta.len(),
                origin: self.root.clone(),
            });
        }
        Ok(())
    }
}

/// Busca únicamente en proyectos Gradle, con límites de entradas y profundidad.
pub fn discover(root: &Root) -> Result<Vec<Apk>, String> {
    let base = project_path(root);
    if !base.is_absolute() {
        return Err("La raíz del proyecto debe ser absoluta".into());
    }
    if !safe_metadata(&base, &base)?.is_dir() {
        return Err("La raíz no es una carpeta".into());
    }
    let gradle = [
        "settings.gradle",
        "settings.gradle.kts",
        "build.gradle",
        "build.gradle.kts",
    ]
    .iter()
    .any(|file| safe_metadata(&base, &base.join(file)).is_ok_and(|m| m.is_file()));
    if !gradle {
        return Ok(Vec::new());
    }
    let mut scan = Scan {
        root,
        base: base.clone(),
        remaining: MAX_ENTRIES,
        found: Vec::new(),
    };
    scan.modules(&base, 0)?;
    scan.found.sort_by(|a, b| {
        (&a.module, &a.variant, &a.relative).cmp(&(&b.module, &b.variant, &b.relative))
    });
    scan.found.dedup();
    Ok(scan.found)
}

/// Revalida origen, metadatos AGP y huella antes de pasar la ruta a ADB.
pub fn validated_path(root: &Root, apk: &Apk) -> Result<PathBuf, String> {
    if &apk.origin != root {
        return Err("El APK pertenece a otro proyecto".into());
    }
    if discover(root)?.contains(apk) {
        Ok(apk.path.clone())
    } else {
        Err("El APK cambió o ya no pertenece a las salidas del proyecto; actualiza la lista".into())
    }
}

/// Después de compilar exige el mismo artefacto y una huella regenerada.
pub fn refreshed(root: &Root, previous: &Apk) -> Result<Apk, String> {
    if &previous.origin != root {
        return Err("El APK pertenece a otro proyecto".into());
    }
    let current = discover(root)?
        .into_iter()
        .find(|a| {
            a.module == previous.module
                && a.variant == previous.variant
                && a.relative == previous.relative
                && a.package == previous.package
        })
        .ok_or("La compilación no produjo el APK seleccionado")?;
    if current.path == previous.path
        && current.modified == previous.modified
        && current.size == previous.size
    {
        return Err("El APK no fue regenerado por la compilación".into());
    }
    Ok(current)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, Root) {
        let temp = tempfile::tempdir().unwrap();
        fs::write(temp.path().join("settings.gradle.kts"), "").unwrap();
        let root = Root::Local {
            path: temp.path().display().to_string(),
        };
        (temp, root)
    }

    fn output(base: &Path, module: &str, variant: &str, output: &str) -> PathBuf {
        let dir = base.join(module).join("build/outputs/apk").join(variant);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("output-metadata.json"),
            serde_json::json!({
                "artifactType": {"type":"APK"}, "variantName":variant,
                "applicationId":"org.example.app", "elements":[{"outputFile":output}]
            })
            .to_string(),
        )
        .unwrap();
        let apk = dir.join("app.apk");
        fs::write(&apk, b"test apk").unwrap();
        apk
    }

    #[test]
    fn sources_changed_since_attachment_block_execution() {
        let (temp, root) = fixture();
        let path = temp.path().join("Main.kt");
        fs::write(&path, "fun main() {}").unwrap();
        let apk_path = output(temp.path(), "app", "debug", "app.apk");
        let apk = discover(&root).unwrap().pop().unwrap();
        let mut loc =
            crate::source::location(path.to_str().unwrap(), 1, false, std::iter::empty()).unwrap();
        crate::source::validate(&root, &apk, &loc).unwrap();
        loc.dirty = true;
        assert!(crate::source::validate(&root, &apk, &loc).is_err());
        loc.dirty = false;
        let later =
            apk_path.metadata().unwrap().modified().unwrap() + std::time::Duration::from_secs(20);
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(later)
            .unwrap();
        assert!(crate::source::validate_all(&root, &apk, &[loc]).is_err());
    }

    #[test]
    fn finds_root_multiple_modules_and_flavors_and_revalidates() {
        let (temp, root) = fixture();
        output(temp.path(), "", "debug", "app.apk");
        output(temp.path(), "app", "pilotDebug", "app.apk");
        output(temp.path(), "features/shop", "demoRelease", "app.apk");
        output(temp.path(), "app", "debugAndroidTest", "app.apk");
        let found = discover(&root).unwrap();
        assert_eq!(found.len(), 3);
        assert_eq!(
            found.iter().map(|a| a.module.as_str()).collect::<Vec<_>>(),
            [":", ":app", ":features:shop"]
        );
        assert_eq!(found[1].variant, "pilotDebug");
        assert!(found[1].relative.ends_with("pilotDebug/app.apk"));
        assert!(validated_path(&root, &found[1]).unwrap().is_file());
        assert!(refreshed(&root, &found[1])
            .unwrap_err()
            .contains("regenerado"));
        fs::write(&found[1].path, b"regenerated apk with different size").unwrap();
        assert!(validated_path(&root, &found[1]).is_err());
        let updated = refreshed(&root, &found[1]).unwrap();
        assert!(validated_path(&root, &updated).is_ok());
        let mut forged = updated.clone();
        forged.package = "org.other.app".into();
        assert!(validated_path(&root, &forged).is_err());
        let (_, other_root) = fixture();
        assert!(validated_path(&other_root, &updated).is_err());
    }

    #[test]
    fn rejects_metadata_escape_missing_files_and_non_gradle() {
        let (temp, root) = fixture();
        for (module, value) in [
            ("escape", "../app.apk"),
            ("backslash", "..\\app.apk"),
            ("absolute", "/app.apk"),
            ("drive", "C:/app.apk"),
            ("missing", "missing.apk"),
        ] {
            output(temp.path(), module, "debug", value);
        }
        assert!(discover(&root).unwrap().is_empty());
        output(temp.path(), "app", "debug", "app.apk");
        fs::remove_file(temp.path().join("settings.gradle.kts")).unwrap();
        assert!(discover(&root).unwrap().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_module_output_and_apk_symlinks() {
        use std::os::unix::fs::symlink;
        let (temp, root) = fixture();
        let outside = tempfile::tempdir().unwrap();
        output(outside.path(), "app", "debug", "app.apk");
        symlink(outside.path().join("app"), temp.path().join("linked")).unwrap();
        let apk = output(temp.path(), "real", "debug", "app.apk");
        fs::remove_file(&apk).unwrap();
        symlink(
            outside.path().join("app/build/outputs/apk/debug/app.apk"),
            &apk,
        )
        .unwrap();
        let outputs = temp.path().join("outputs/build/outputs");
        fs::create_dir_all(&outputs).unwrap();
        symlink(
            outside.path().join("app/build/outputs/apk"),
            outputs.join("apk"),
        )
        .unwrap();
        assert!(discover(&root).unwrap().is_empty());
    }

    #[test]
    fn wsl_origin_stays_bound_to_distribution() {
        let (temp, _) = fixture();
        output(temp.path(), "app", "debug", "app.apk");
        // En Unix la ruta local permite probar la lectura sin ejecutar wsl.exe.
        #[cfg(unix)]
        {
            let root = Root::Wsl {
                distro: "Ubuntu".into(),
                path: temp.path().display().to_string(),
            };
            let apk = discover(&root).unwrap().remove(0);
            let other = Root::Wsl {
                distro: "Debian".into(),
                path: root.path().into(),
            };
            assert!(validated_path(&other, &apk).is_err());
        }
    }
}
