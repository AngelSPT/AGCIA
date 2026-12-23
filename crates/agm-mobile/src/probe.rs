//! Inspección de rutas conocidas, sin búsquedas recursivas ni resolución por PATH.
use super::{run, Check};
use agm_core::{tree::Root, wsl};
use agm_git::proc::command;
use std::{
    env,
    path::{Path, PathBuf},
};

const GRADLE: [&str; 4] = [
    "settings.gradle",
    "settings.gradle.kts",
    "build.gradle",
    "build.gradle.kts",
];

pub(super) struct Windows {
    sdks: Vec<PathBuf>,
    jdks: Vec<PathBuf>,
    wsl: Option<PathBuf>,
}

fn var(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

impl Windows {
    pub(super) fn current() -> Self {
        Self {
            sdks: [
                var("ANDROID_HOME"),
                var("ANDROID_SDK_ROOT"),
                var("LOCALAPPDATA").map(|p| p.join("Android/Sdk")),
            ]
            .into_iter()
            .flatten()
            .collect(),
            jdks: [
                var("JAVA_HOME"),
                var("ProgramFiles").map(|p| p.join("Android/Android Studio/jbr")),
            ]
            .into_iter()
            .flatten()
            .collect(),
            wsl: var("SystemRoot").map(|p| p.join("System32/wsl.exe")),
        }
    }

    pub(super) fn tool(&self, root: &Root, rel: &str) -> Result<PathBuf, String> {
        for sdk in &self.sdks {
            if let Some(exe) = external(root, &sdk.join(rel)) {
                return Ok(exe);
            }
        }
        Err(format!("No se encontró {rel} externo en ANDROID_HOME, ANDROID_SDK_ROOT o %LOCALAPPDATA%/Android/Sdk"))
    }

    pub(super) fn wsl(&self, root: &Root) -> Result<PathBuf, String> {
        self.wsl
            .as_ref()
            .and_then(|p| external(root, p))
            .ok_or_else(|| "No se encontró %SystemRoot%/System32/wsl.exe".into())
    }

    pub(super) fn cmd(root: &Root) -> Result<PathBuf, String> {
        var("SystemRoot")
            .and_then(|p| external(root, &p.join("System32/cmd.exe")))
            .ok_or_else(|| "No se encontró %SystemRoot%/System32/cmd.exe".into())
    }

    pub(super) fn jdk(&self, root: &Root) -> Option<&PathBuf> {
        self.jdks.iter().find(|p| {
            external_path(root, p).is_some()
                && p.join("bin/java.exe").is_file()
                && p.join("bin/javac.exe").is_file()
        })
    }

    pub(super) fn sdk(&self, root: &Root) -> Option<&PathBuf> {
        self.sdks.iter().find(|p| {
            external_path(root, p).is_some()
                && p.join("platforms").is_dir()
                && p.join("build-tools").is_dir()
        })
    }

    pub(super) fn build_checks(&self, root: &Root) -> Vec<Check> {
        let (gradle, wrapper, jdk, sdk, jdk_search, sdk_search) = match root {
            Root::Local { path } => {
                let dir = Path::new(path);
                let files = GRADLE
                    .into_iter()
                    .filter(|f| dir.join(f).is_file())
                    .collect::<Vec<_>>()
                    .join(", ");
                let wrapper = if dir.join("gradlew.bat").is_file() {
                    "gradlew.bat"
                } else {
                    ""
                };
                (
                    files,
                    wrapper.into(),
                    display(self.jdk(root)),
                    display(self.sdk(root)),
                    "JAVA_HOME o Android Studio/jbr",
                    "ANDROID_HOME, ANDROID_SDK_ROOT o %LOCALAPPDATA%/Android/Sdk",
                )
            }
            Root::Wsl { distro, path } => {
                let [files, wrapper, jdk, sdk] = match self.wsl_checks(root, distro, path) {
                    Ok(v) => v,
                    Err(e) => {
                        return vec![Check::new(
                            "Gradle, wrapper, JDK y SDK · WSL",
                            Err(e),
                            "Revisa el acceso a la distribución y la carpeta",
                        )]
                    }
                };
                (
                    files,
                    wrapper,
                    jdk,
                    sdk,
                    "JAVA_HOME, /usr/lib/jvm/default-java o /usr/bin",
                    "ANDROID_HOME, ANDROID_SDK_ROOT o ~/Android/Sdk",
                )
            }
        };
        let script = if matches!(root, Root::Local { .. }) {
            "gradlew.bat"
        } else {
            "./gradlew ejecutable"
        };
        let found = |s: String, missing| if s.is_empty() { Err(missing) } else { Ok(s) };
        vec![
            Check::new(
                "Gradle",
                found(
                    gradle,
                    "Faltan settings.gradle[.kts] y build.gradle[.kts]".into(),
                ),
                "Abre la raíz del proyecto Gradle",
            ),
            Check::new(
                "Wrapper",
                found(wrapper, format!("No se encontró {script} en la raíz")),
                "Restaura el wrapper y revisa sus permisos",
            ),
            Check::new(
                "JDK",
                found(jdk, format!("Faltan java o javac en {jdk_search}")),
                "Configura JAVA_HOME con la ruta al JDK",
            ),
            Check::new(
                "SDK",
                found(
                    sdk,
                    format!("Faltan platforms o build-tools en {sdk_search}"),
                ),
                "Revisa los componentes y configura ANDROID_HOME",
            ),
        ]
    }

    fn wsl_checks(&self, root: &Root, distro: &str, path: &str) -> Result<[String; 4], String> {
        let wsl = self.wsl(root)?;
        let script = include_str!("probe.sh").replace("\r\n", "\n");
        let argv = [
            "/bin/bash",
            "--noprofile",
            "--norc",
            "-p",
            "-c",
            &script,
            "agm-mobile",
            path,
        ]
        .map(String::from);
        let mut cmd = command(wsl);
        cmd.args(wsl::exec_args(distro, "", &argv));
        let out = run::capture(cmd)?;
        out.strip_suffix('\0')
            .ok_or("Respuesta incompleta de WSL")?
            .split('\0')
            .map(String::from)
            .collect::<Vec<_>>()
            .try_into()
            .map_err(|_| "Salida de WSL ilegible".into())
    }
}

fn display(path: Option<&PathBuf>) -> String {
    path.map(|p| p.display().to_string()).unwrap_or_default()
}

/// Resolver también los enlaces del ejecutable. Windows trata incluso un .bat
/// bajo un enlace llamado .exe como un script si se le pasa la ruta resuelta.
fn external(root: &Root, exe: &Path) -> Option<PathBuf> {
    let actual = external_path(root, exe)?;
    (actual.is_file() && actual.extension()?.eq_ignore_ascii_case("exe")).then_some(actual)
}

fn external_path(root: &Root, path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    let actual = path.canonicalize().ok()?;
    #[cfg(windows)]
    if !matches!(actual.components().next()?, std::path::Component::Prefix(p) if matches!(p.kind(), std::path::Prefix::VerbatimDisk(_) | std::path::Prefix::Disk(_)))
    {
        return None;
    }
    #[cfg(unix)]
    let project = PathBuf::from(root.path());
    #[cfg(windows)]
    let project = match root {
        Root::Local { path } => PathBuf::from(path),
        Root::Wsl { path, distro } => {
            let win = agm_core::model::to_windows(path, distro);
            if win.starts_with(r"\\") {
                return Some(actual);
            }
            PathBuf::from(win)
        }
    };
    let canonical = project.canonicalize().ok()?;
    for (base, file) in [(&project, path), (&canonical, actual.as_path())] {
        if agm_core::pathfmt::relativize(base.to_str()?, file.to_str()?, true).is_some() {
            return None;
        }
    }
    Some(actual)
}

#[cfg(all(test, unix))]
mod tests;
