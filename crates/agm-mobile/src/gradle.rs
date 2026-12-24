//! Tareas fijas tras confirmar el proyecto. Ejecutar en un worker independiente.
use crate::{probe::Windows, run};
use agm_core::{tree::Root, wsl};
use agm_git::proc::command;
use std::{
    env,
    ffi::OsStr,
    io::{self, PipeReader, Read},
    path::Path,
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    AssembleDebug,
    TestDebugUnitTest,
}

impl Task {
    fn name(self) -> &'static str {
        match self {
            Self::AssembleDebug => "assembleDebug",
            Self::TestDebugUnitTest => "testDebugUnitTest",
        }
    }

    pub fn command(self, root: &Root) -> String {
        let wrapper = match root {
            Root::Local { .. } => BAT,
            Root::Wsl { .. } => "./gradlew",
        };
        format!("{wrapper} {}", self.name())
    }
}

const BAT: &str = r".\gradlew.bat";

// Igual que en el diagnóstico, ni la ruta ni la tarea forman parte del script.
// Comprobar permisos dentro de la misma distribución justo antes de ejecutar.
const GRADLE_WSL: &str = r#"
cd -- "$1" || exit 1
[[ -f ./gradlew && -x ./gradlew ]] || {
    echo 'Falta ./gradlew o no tiene permiso de ejecución. Revisa el wrapper en la raíz.' >&2
    exit 1
}
shift
exec ./gradlew "$@"
"#;

pub fn run(root: &Root, task: Task, progress: impl FnMut(String)) -> Result<String, String> {
    run_cancellable(root, task, &AtomicBool::new(false), progress)
}

pub fn run_cancellable(
    root: &Root,
    task: Task,
    stop: &AtomicBool,
    progress: impl FnMut(String),
) -> Result<String, String> {
    run_args(root, &[task.name()], stop, progress)
}

// Los únicos elementos variables que llegarán a cmd.exe son identificadores
// Gradle simples. Nunca pasar un nombre de carpeta o de APK como comando.
fn assemble_task(module: &str, variant: &str) -> Result<String, String> {
    let valid = |part: &str| {
        !part.is_empty()
            && part.len() <= 128
            && part
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
            && !matches!(part, "." | "..")
    };
    if !module.starts_with(':')
        || module.len() > 512
        || (module != ":" && !module[1..].split(':').all(valid))
        || !valid(variant)
        || !variant.as_bytes()[0].is_ascii_alphabetic()
    {
        return Err("Nombre de módulo o variante Gradle no válido".into());
    }
    let mut name = variant.to_owned();
    name[..1].make_ascii_uppercase();
    Ok(format!("{}:assemble{name}", module.trim_end_matches(':')))
}

pub(crate) fn assemble(
    root: &Root,
    module: &str,
    variant: &str,
    stop: &AtomicBool,
    progress: impl FnMut(String),
) -> Result<String, String> {
    let task = assemble_task(module, variant)?;
    run_args(root, &[&task, "--rerun-tasks"], stop, progress)
}

fn run_args(
    root: &Root,
    args: &[&str],
    stop: &AtomicBool,
    progress: impl FnMut(String),
) -> Result<String, String> {
    let windows = Windows::current();
    let shell = match root {
        Root::Local { .. } => Windows::cmd(root)?,
        Root::Wsl { .. } => windows.wsl(root)?,
    };
    let cmd = prepare_args(root, args, &shell, &windows)?;
    execute_until(cmd, stop, progress)
}

// gradlew.bat también expande JAVA_HOME sin comillas al normalizarlo.
fn java_home<'a>(
    inherited: Option<&'a OsStr>,
    detected: Option<&'a OsStr>,
) -> Result<Option<&'a OsStr>, String> {
    let home = inherited.filter(|v| !v.is_empty()).or(detected);
    if home.is_some_and(|p| p.to_string_lossy().contains(['&', '^'])) {
        return Err("gradlew.bat puede interpretar & o ^ como instrucciones. Configura JAVA_HOME con una ruta al JDK sin esos caracteres.".into());
    }
    Ok(home)
}

#[cfg(all(unix, test))]
fn prepare(root: &Root, task: Task, shell: &Path, windows: &Windows) -> Result<Command, String> {
    prepare_args(root, &[task.name()], shell, windows)
}
fn prepare_args(
    root: &Root,
    args: &[&str],
    shell: &Path,
    windows: &Windows,
) -> Result<Command, String> {
    let mut cmd = command(shell);
    match root {
        Root::Local { path } => {
            let dir = Path::new(path);
            if !dir.is_absolute() || !dir.join("gradlew.bat").is_file() {
                return Err("No se encontró gradlew.bat. Revisa el wrapper en la raíz.".into());
            }
            // El propio gradlew.bat de Gradle expande «set DIRNAME=%~dp0»
            // sin comillas. cmd interpretaría & o ^ aunque el comando sea fijo.
            if path.contains(['&', '^']) {
                return Err(
                    "gradlew.bat puede interpretar & o ^ como instrucciones. Mueve el proyecto a una ruta sin esos caracteres y vuelve a abrirlo.".into(),
                );
            }
            cmd.current_dir(dir)
                .args(["/d", "/v:off", "/c", BAT])
                .args(args);
            // Las rutas detectadas solo completan el entorno del proceso hijo.
            if let Some(home) = java_home(
                env::var_os("JAVA_HOME").as_deref(),
                windows.jdk(root).map(|p| p.as_os_str()),
            )? {
                cmd.env("JAVA_HOME", home);
            }
            if env::var_os("ANDROID_HOME").is_none_or(|v| v.is_empty()) {
                if let Some(sdk) = windows.sdk(root) {
                    cmd.env("ANDROID_HOME", sdk);
                }
            }
        }
        Root::Wsl { distro, path } => {
            let mut argv = [
                "/bin/bash",
                "--noprofile",
                "--norc",
                "-p",
                "-c",
                GRADLE_WSL,
                "agm-gradle",
                path,
            ]
            .map(String::from)
            .to_vec();
            argv.extend(args.iter().map(|s| s.to_string()));
            cmd.args(wsl::exec_args(distro, "", &argv));
        }
    }
    Ok(cmd)
}

const TAIL: usize = 16 * 1024;
const UPDATE: Duration = Duration::from_millis(200);

#[derive(Default)]
struct Tail {
    bytes: Vec<u8>,
    truncated: bool,
}

impl Tail {
    fn read(&mut self, pipe: &mut PipeReader) -> io::Result<usize> {
        let n = run::available(pipe)?;
        let mut remaining = n;
        while remaining > 0 {
            let count = remaining.min(TAIL);
            let drop = (self.bytes.len() + count).saturating_sub(TAIL);
            if drop > 0 {
                self.truncated = true;
                self.bytes.drain(..drop);
            }
            let old = self.bytes.len();
            self.bytes.resize(old + count, 0);
            pipe.read_exact(&mut self.bytes[old..])?;
            remaining -= count;
        }
        Ok(n)
    }

    fn append(&self, label: &str, text: &mut String) {
        if !self.bytes.is_empty() {
            text.push_str(label);
            if self.truncated {
                text.push_str("[…]\n");
            }
            text.push_str(&String::from_utf8_lossy(&self.bytes));
        }
    }
}

fn snapshot(out: &Tail, err: &Tail) -> String {
    let mut text = String::new();
    out.append("stdout\n", &mut text);
    err.append("\nstderr\n", &mut text);
    text
}

#[cfg(all(unix, test))]
fn execute(cmd: Command, progress: impl FnMut(String)) -> Result<String, String> {
    execute_until(cmd, &AtomicBool::new(false), progress)
}
fn execute_until(
    cmd: Command,
    stop: &AtomicBool,
    mut progress: impl FnMut(String),
) -> Result<String, String> {
    if stop.load(Ordering::Acquire) {
        return Err("Compilación cancelada".into());
    }
    let (mut out, mut err) = (Tail::default(), Tail::default());
    let mut next = Instant::now();
    let mut pending = false;
    let result = run::process(cmd, None, |stdout, stderr| {
        if stop.load(Ordering::Acquire) {
            return Err(io::Error::other("Operación de Gradle cancelada"));
        }
        let n = out.read(stdout)? + err.read(stderr)?;
        pending |= n > 0;
        if pending && Instant::now() >= next {
            progress(snapshot(&out, &err));
            pending = false;
            next = Instant::now() + UPDATE;
        }
        Ok(n)
    });
    let tail = snapshot(&out, &err);
    let status = result.map_err(|e| format!("Error al ejecutar Gradle · {e}\n{tail}"))?;
    let summary = format!("Gradle · {status}\n{tail}");
    if status.success() {
        Ok(summary)
    } else {
        Err(summary)
    }
}

#[test]
fn windows_validates_effective_java_home() {
    let safe = Some(OsStr::new(r"C:\Program Files\Java"));
    for path in [r"C:\Java & Tools", r"C:\Java^Tools"] {
        let unsafe_path = Some(OsStr::new(path));
        assert!(java_home(unsafe_path, safe)
            .unwrap_err()
            .contains("JAVA_HOME"));
        assert!(java_home(None, unsafe_path).is_err());
        assert!(java_home(Some(OsStr::new("")), unsafe_path).is_err());
        assert_eq!(java_home(safe, unsafe_path).unwrap(), safe);
    }
    assert_eq!(java_home(None, safe).unwrap(), safe);
    assert_eq!(java_home(None, None).unwrap(), None);
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::script;
    use std::{fs, os::unix::fs::PermissionsExt};

    #[test]
    fn windows_fixed_cmd_arguments_and_working_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().join("prueba ñ %PATH% (x)!");
        fs::create_dir(&project).unwrap();
        let root = Root::Local {
            path: project.display().to_string(),
        };
        let cmd = tmp.path().join("cmd.exe");
        script(
            &cmd,
            r#"
            [ "$#" = 5 ] && [ "$1" = /d ] && [ "$2" = /v:off ] &&
            [ "$3" = /c ] && [ "$4" = '.\gradlew.bat' ] || exit 74
            exec ./gradlew.bat "$5"
        "#,
        );
        let task = Task::AssembleDebug;
        let build = || prepare(&root, task, &cmd, &Windows::current());
        assert_eq!(task.command(&root), r".\gradlew.bat assembleDebug");
        assert!(build().unwrap_err().contains("gradlew.bat"));
        script(
            &project.join("gradlew.bat"),
            r#"printf '%s\n%s' "$PWD" "$1""#,
        );
        let result = execute(build().unwrap(), |_| {}).unwrap();
        assert!(
            result.ends_with(&format!("{}\nassembleDebug", root.path())),
            "{result}"
        );
    }

    #[test]
    fn windows_rejects_paths_reinterpreted_inside_the_batch_file() {
        let tmp = tempfile::tempdir().unwrap();
        for dir in ["Win & AGCIA", "Win ^ AGCIA"] {
            let project = tmp.path().join(dir).join("mobile");
            fs::create_dir_all(&project).unwrap();
            script(&project.join("gradlew.bat"), "exit 0");
            let root = Root::Local {
                path: project.display().to_string(),
            };
            let error = prepare(
                &root,
                Task::AssembleDebug,
                Path::new("cmd.exe"),
                &Windows::current(),
            )
            .unwrap_err();
            assert!(error.contains("Mueve el proyecto"), "{error}");
        }
    }

    #[test]
    fn wsl_selected_distro_literal_path_permissions_and_retry() {
        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().join(r#"mi proyecto & $(touch testigo); "x" '#"#);
        fs::create_dir(&project).unwrap();
        let root = Root::Wsl {
            distro: "Ubuntu pruebas".into(),
            path: project.display().to_string(),
        };
        let wsl = tmp.path().join("wsl.exe");
        script(
            &wsl,
            r#"
            [ "$1" = -d ] && [ "$2" = "Ubuntu pruebas" ] && [ "$3" = --exec ] || exit 75
            shift 3
            export BASH_ENV="$PWD/perfil"
            exec "$@"
        "#,
        );
        script(&tmp.path().join("perfil"), "touch testigo");
        let wrapper = project.join("gradlew");
        let task = Task::TestDebugUnitTest;
        assert_eq!(task.command(&root), "./gradlew testDebugUnitTest");
        let test = || {
            let mut cmd = prepare(&root, task, &wsl, &Windows::current()).unwrap();
            cmd.current_dir(tmp.path());
            execute(cmd, |_| {})
        };
        assert!(test().unwrap_err().contains("./gradlew"));
        script(&wrapper, "touch testigo");
        fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(test().unwrap_err().contains("permiso"));
        script(&wrapper, "echo fallo >&2; exit 18");
        let failure = test().unwrap_err();
        assert!(
            failure.contains("18") && failure.contains("fallo"),
            "{failure}"
        );
        script(&wrapper, r#"printf '%s\n%s' "$PWD" "$1""#);
        let success = test().unwrap();
        assert!(
            success.ends_with(&format!("{}\ntestDebugUnitTest", root.path())),
            "{success}"
        );
        assert!(!tmp.path().join("testigo").exists() && !project.join("testigo").exists());
    }

    #[test]
    fn progress_and_failure_retain_both_tails_independently() {
        let mut cmd = command("/bin/sh");
        cmd.args([
            "-c",
            r#"
            echo principio
            echo aviso >&2
            head -c 200000 /dev/zero | tr '\0' e >&2
            echo fin-error >&2
            head -c 200000 /dev/zero | tr '\0' s
            echo fin-salida
            exit 31
        "#,
        ]);
        let mut updates = Vec::new();
        let error = execute(cmd, |s| {
            assert!(s.len() < 2 * TAIL + 128);
            updates.push(Instant::now());
        })
        .unwrap_err();
        assert!(!updates.is_empty());
        assert!(updates.windows(2).all(|w| w[1] - w[0] >= UPDATE));
        assert!(error.len() < 2 * TAIL + 128 && error.contains("31"));
        for marker in ["stdout", "stderr", "fin-salida", "fin-error"] {
            assert!(error.contains(marker));
        }
        assert_eq!(error.matches("[…]").count(), 2);
        assert!(!error.contains("principio") && !error.contains("aviso"));
    }
}

#[test]
fn exact_task_and_no_shell_syntax() {
    assert_eq!(
        assemble_task(":app", "pilotDebug").unwrap(),
        ":app:assemblePilotDebug"
    );
    assert_eq!(assemble_task(":", "debug").unwrap(), ":assembleDebug");
    assert_eq!(
        assemble_task(":apps:mi-app", "demoDebug").unwrap(),
        ":apps:mi-app:assembleDemoDebug"
    );
    for name in ["app", ":a&exit", ":a:b%PATH%", ":a::b", ":../foo", ":a|b"] {
        assert!(assemble_task(name, "debug").is_err());
    }
    for name in ["", "&exit", "a /p", "1test", "debug\n", "a^b", "á"] {
        assert!(assemble_task(":app", name).is_err());
    }
}
