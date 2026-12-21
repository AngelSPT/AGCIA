//! Story 179 (FR-120, S346). Revisión puntual del proyecto, sin escribir el índice ni el
//! árbol de trabajo. Ambas operaciones son bloqueantes y se ejecutan en segundo plano.
use crate::gitmarks::Mark;
use crate::tree::Root;
use agm_git::{Captured, ExecError};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changes {
    pub files: Vec<Change>,
    /// Se alcanzó un tope o hay nombres que no se pueden representar sin perder su identidad.
    pub partial: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// Relativa al proyecto, con separadores `/`.
    pub path: String,
    pub mark: Mark,
    pub staged: bool,
    pub unstaged: bool,
}

const UNSET: &[&str] = &[
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
];
const ENV: &[(&str, &str)] = &[
    ("GIT_OPTIONAL_LOCKS", "0"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_NO_LAZY_FETCH", "1"),
    ("LC_ALL", "C"),
];

fn command(root: &Root, args: &[&str]) -> Result<Command, String> {
    let mut cmd = match root {
        Root::Local { path } if Path::new(path).is_absolute() => {
            let mut cmd = agm_git::proc::command("git");
            for name in UNSET {
                cmd.env_remove(name);
            }
            cmd.envs(ENV.iter().copied());
            cmd
        }
        Root::Wsl { distro, path } if path.starts_with('/') && !distro.is_empty() => {
            // El entorno de Windows no se propaga automáticamente a Linux. El límite interior
            // termina Git en la distro incluso si se pierde el proceso lanzador de Windows.
            let mut cmd = crate::wsl::exec_command(distro, &["env"]);
            for name in UNSET {
                cmd.args(["-u", name]);
            }
            for (key, value) in ENV {
                cmd.arg(format!("{key}={value}"));
            }
            cmd.args(["timeout", "-k", "1", "3", "git"]);
            cmd
        }
        _ => return Err("La carpeta del proyecto no es una ruta absoluta válida.".into()),
    };
    cmd.args([
        "-C",
        root.path(),
        "--literal-pathspecs",
        "-c",
        "core.fsmonitor=false",
        "-c",
        "diff.autoRefreshIndex=false",
        "-c",
        "core.quotePath=false",
    ])
    .args(args);
    Ok(cmd)
}

fn git(root: &Root, args: &[&str], cap: usize) -> Result<Captured, String> {
    let timeout = match root {
        Root::Wsl { .. } => Duration::from_secs(6),
        Root::Local { .. } => Duration::from_millis(agm_proto::GIT_SHOW_TIMEOUT_MS),
    };
    let timeout_msg = "Git tardó demasiado en responder.";
    let out = agm_git::exec(command(root, args)?, timeout, cap).map_err(|err| match err {
        ExecError::Timeout => timeout_msg.to_owned(),
        ExecError::NotFound => "No se encontró Git o WSL.".to_owned(),
        ExecError::Io(msg) => msg,
    })?;
    // --no-index implica --exit-code y devuelve 1 precisamente al encontrar cambios.
    if out.status.success()
        || (out.status.code() == Some(1) && args.contains(&"--no-index") && !out.stdout.is_empty())
    {
        return Ok(out);
    }
    let msg = String::from_utf8_lossy(&out.stderr);
    Err(if msg.contains("not a git repository") {
        "El proyecto no pertenece a un repositorio Git.".into()
    } else if out.status.code() == Some(124) {
        timeout_msg.into()
    } else {
        msg.lines()
            .next()
            .unwrap_or("No se pudo consultar Git.")
            .chars()
            .take(300)
            .collect()
    })
}

fn valid_path(path: &str) -> bool {
    !path.contains(['\\', '\0', '\r', '\n'])
        && path.as_bytes().get(1) != Some(&b':')
        && !path.split('/').any(|p| matches!(p, "" | "." | ".."))
}

/// Incluye los archivos de carpetas nuevas. Git emite las rutas relativas al repositorio
/// incluso con `-- .`, por lo que necesitamos el prefijo exacto del proyecto.
pub fn changes(root: &Root) -> Result<Changes, String> {
    let prefix = git(root, &["rev-parse", "--show-prefix"], 8192)?;
    let prefix = std::str::from_utf8(&prefix.stdout)
        .ok()
        .filter(|_| !prefix.truncated)
        .and_then(|s| s.strip_suffix('\n'))
        .ok_or("No se pudo resolver la carpeta del proyecto en Git.")?
        .trim_end_matches('\r');
    // Desglosar renombrados en baja y alta permite revisar ambos extremos y limita cada
    // diff a una sola ruta, incluso al mover un archivo entre dos proyectos del mismo repo.
    let out = git(
        root,
        &[
            "status",
            "--porcelain=v2",
            "--no-renames",
            "--untracked-files=all",
            "-z",
            "--",
            ".",
        ],
        agm_git::OUTPUT_CAP,
    )?;
    let mut list = parse_changes(&out.stdout, prefix);
    list.partial |= out.truncated;
    Ok(list)
}

fn parse_changes(bytes: &[u8], prefix: &str) -> Changes {
    // Nunca abrir un archivo cuyo nombre sea el comienzo de otro registro truncado.
    let end = bytes.iter().rposition(|&b| b == 0).map_or(0, |i| i + 1);
    let info = agm_git::parse_porcelain_v2_in(&bytes[..end], prefix);
    let mut partial = end != bytes.len() || info.truncated;
    let mut files = Vec::with_capacity(info.files.len());
    for f in info.files {
        // El analizador compartido sustituye bytes inválidos por U+FFFD.
        if !valid_path(&f.p) || f.p.contains('\u{fffd}') {
            partial = true;
            continue;
        }
        if let Some(mark) = Mark::for_xy(&f.x, &f.y) {
            let tracked = !matches!(mark, Mark::Untracked | Mark::Conflict);
            files.push(Change {
                path: f.p,
                mark,
                staged: tracked && f.x != ".",
                unstaged: tracked && f.y != ".",
            });
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Changes { files, partial }
}

/// Diff unificado de una sola ruta. Comparar HEAD con el disco directamente ocultaría
/// cambios preparados que el usuario revirtió después en el árbol de trabajo.
pub fn diff(root: &Root, change: &Change) -> Result<String, String> {
    if !valid_path(&change.path) {
        return Err("La ruta del archivo no es válida para este proyecto.".into());
    }
    let path = format!("./{}", change.path);
    let mut text = String::new();
    if change.mark == Mark::Untracked {
        // --no-index no aplica el confinamiento de los pathspec. Revalidar antes de usarlo
        // por si se eliminó la ruta o se cambió una carpeta por un enlace desde el listado.
        let current = git(
            root,
            &[
                "ls-files",
                "--others",
                "--exclude-standard",
                "-z",
                "--",
                &path,
            ],
            change.path.len() + 1,
        )?;
        if current.truncated || current.stdout.strip_suffix(&[0]) != Some(change.path.as_bytes()) {
            return Err("El archivo cambió de estado. Actualiza la lista de cambios.".into());
        }
        section(
            root,
            &mut text,
            "Sin seguimiento (archivo nuevo)",
            &["--no-index", "--", "/dev/null", &path],
        )?;
    } else if change.mark == Mark::Conflict {
        section(
            root,
            &mut text,
            "Conflicto sin resolver",
            &["--cc", "--", &path],
        )?;
    } else {
        if change.staged {
            section(
                root,
                &mut text,
                "Preparados (HEAD → índice)",
                &["--cached", "--", &path],
            )?;
        }
        if change.unstaged {
            section(
                root,
                &mut text,
                "Sin preparar (índice → disco)",
                &["--", &path],
            )?;
        }
    }
    Ok(text)
}

fn section(root: &Root, text: &mut String, heading: &str, paths: &[&str]) -> Result<(), String> {
    let mut args = vec![
        "diff",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        "--relative",
    ];
    args.extend_from_slice(paths);
    let out = git(root, &args, 1 << 20)?;
    if !text.is_empty() {
        text.push('\n');
    }
    text.push_str(heading);
    text.push('\n');
    if out.stdout.is_empty() {
        text.push_str("Sin diferencias visibles. Actualiza la lista si el archivo cambió.\n");
        return Ok(());
    }
    let patch = String::from_utf8_lossy(&out.stdout);
    if out.stdout.contains(&0) || patch.lines().any(|line| line.starts_with("Binary files ")) {
        text.push_str("Archivo binario. No se puede mostrar como texto.\n");
        return Ok(());
    }
    // Acotar también las filas muy anchas (p. ej. JavaScript minificado) antes de la UI.
    let mut partial = out.truncated;
    for (i, line) in patch.lines().enumerate() {
        if i == 20_000 {
            partial = true;
            break;
        }
        if line.len() > 16_384 {
            partial = true;
            text.extend(line.chars().take(4096));
            text.push('…');
        } else {
            text.push_str(line);
        }
        text.push('\n');
    }
    if partial {
        text.push_str("Diff parcial. Se alcanzó el límite de visualización.\n");
    }
    Ok(())
}

#[cfg(test)]
mod tests;
