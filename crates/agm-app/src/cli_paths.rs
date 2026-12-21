use agm_core::cli_open::OpenPath;
use std::path::{Path, PathBuf};

/// Clasifica antes de arrancar la interfaz, con el directorio actual del cliente.
pub fn resolve(paths: &[String], distro: &str) -> Result<Vec<OpenPath>, String> {
    paths.iter().map(|path| resolve_one(path, distro)).collect()
}

fn resolve_one(input: &str, distro: &str) -> Result<OpenPath, String> {
    if input.is_empty() || agm_core::wsl::has_control(input) {
        return Err(format!("ruta no válida: {input:?}"));
    }
    let absolute = native_absolute(input, distro)?;
    #[cfg(windows)]
    if agm_core::model::to_wsl(distro, &absolute.to_string_lossy()).is_none() {
        return Err(format!(
            "ruta fuera de una unidad local o de WSL ({distro}): {input:?}"
        ));
    }
    let metadata = metadata(&absolute).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            format!("la ruta no existe: {input:?}")
        } else {
            format!("no se pudo abrir {input:?}: {err}")
        }
    })?;
    let path = absolute
        .to_str()
        .ok_or_else(|| format!("ruta sin representación Unicode: {input:?}"))?
        .to_owned();
    if metadata.is_dir() {
        return Ok(OpenPath::Folder(folder_path(&path)));
    }
    if metadata.is_file() {
        let parent = absolute
            .parent()
            .and_then(Path::to_str)
            .ok_or_else(|| format!("no se encontró la carpeta de {input:?}"))?;
        return Ok(OpenPath::File {
            path,
            parent: folder_path(parent),
        });
    }
    Err(format!(
        "la ruta no corresponde a un archivo ni a una carpeta: {input:?}"
    ))
}

fn folder_path(path: &str) -> String {
    // El normalizador de proyectos tolera espacios alrededor del argumento.
    // El separador final distingue el espacio del nombre de la carpeta WSL.
    let mut folder = path.to_owned();
    if path.trim_end() != path {
        folder.push(std::path::MAIN_SEPARATOR);
    }
    folder
}

fn metadata(path: &Path) -> std::io::Result<std::fs::Metadata> {
    #[cfg(windows)]
    if is_wsl_unc(path) {
        if let Some(tail) = path.to_str().and_then(|s| s.strip_prefix(r"\\")) {
            // Win32 normaliza el último componente de una UNC ordinaria.
            return Path::new(&format!(r"\\?\UNC\{tail}")).metadata();
        }
    }
    path.metadata()
}

#[cfg(windows)]
pub(crate) fn is_wsl_unc(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return false;
    };
    match prefix.kind() {
        Prefix::UNC(server, _) | Prefix::VerbatimUNC(server, _) => {
            server.eq_ignore_ascii_case("wsl.localhost") || server.eq_ignore_ascii_case("wsl$")
        }
        _ => false,
    }
}

fn native_absolute(input: &str, distro: &str) -> Result<PathBuf, String> {
    #[cfg(windows)]
    if input.starts_with('/') && !input.starts_with("//") {
        // Una ruta Linux absoluta en PowerShell se refiere a la distro configurada.
        return Ok(PathBuf::from(agm_core::model::to_windows(input, distro)));
    }
    #[cfg(windows)]
    if is_wsl_unc(Path::new(input)) {
        // Conserva los nombres POSIX exactos al resolver la UNC de WSL.
        let linux = agm_core::model::to_wsl(distro, &format!("{input}/."))
            .ok_or_else(|| format!("la ruta está fuera de WSL ({distro}): {input:?}"))?;
        return Ok(PathBuf::from(agm_core::model::to_windows(&linux, distro)));
    }
    #[cfg(not(windows))]
    let _ = distro;
    let path =
        std::path::absolute(input).map_err(|err| format!("ruta no válida {input:?}: {err}"))?;
    #[cfg(windows)]
    if let Some(std::path::Component::Prefix(prefix)) = path.components().next() {
        use std::path::Prefix;
        // El modelo distingue las unidades de Windows por la letra inicial.
        if let Some(text) = path.to_str() {
            match prefix.kind() {
                Prefix::VerbatimDisk(_) => return Ok(PathBuf::from(&text[4..])),
                Prefix::VerbatimUNC(_, _) => {
                    return Ok(PathBuf::from(format!(r"\\{}", &text[8..])))
                }
                _ => {}
            }
        }
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resuelve_el_directorio_del_invocador() {
        let result = resolve(&[".".into()], "Ubuntu").unwrap();
        let [OpenPath::Folder(path)] = result.as_slice() else {
            panic!("se esperaba una carpeta")
        };
        assert_eq!(Path::new(path), std::env::current_dir().unwrap());
    }

    #[test]
    fn conserva_los_espacios_y_distingue_archivo_de_carpeta() {
        let root = std::env::temp_dir().join(format!("agcia cli rutas {}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("archivo con ñ.md");
        std::fs::write(&file, "").unwrap();
        let result = resolve(&[file.to_string_lossy().into_owned()], "Ubuntu");
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(
            result.unwrap(),
            [OpenPath::File {
                path: file.to_string_lossy().into_owned(),
                parent: root.to_string_lossy().into_owned(),
            }]
        );
    }

    #[test]
    fn informa_de_ruta_inexistente() {
        let path = std::env::temp_dir().join(format!("agcia-{}-no-existe", std::process::id()));
        assert!(resolve(&[path.to_string_lossy().into_owned()], "Ubuntu")
            .unwrap_err()
            .contains("no existe"));
    }

    #[test]
    fn conserva_el_espacio_al_final_de_una_carpeta_wsl() {
        let folder = folder_path(r"\\wsl.localhost\Ubuntu\home\proyecto ");
        assert_eq!(
            agm_core::model::to_wsl("Ubuntu", &folder).as_deref(),
            Some("/home/proyecto ")
        );
    }

    #[cfg(windows)]
    #[test]
    fn reconoce_unidades_y_unc_con_prefijo_extendido() {
        assert_eq!(
            native_absolute(r"\\?\C:\Código\proyecto", "Ubuntu").unwrap(),
            Path::new(r"C:\Código\proyecto")
        );
        assert_eq!(
            native_absolute(r"\\?\UNC\wsl.localhost\Ubuntu\home\u ", "Ubuntu").unwrap(),
            Path::new(r"\\wsl.localhost\Ubuntu\home\u ")
        );
    }
}
