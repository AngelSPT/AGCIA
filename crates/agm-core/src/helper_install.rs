//! Story 110 (FR-87, S218, S281–S283): el helper de Linux va embebido en el exe y se instala en la distro con un clic.
//!
//! Núcleo puro + [`WslRun`] (sin gpui). Seguridad (R-hostil): el guion de instalación es FIJO y los datos (destino,
//! sha256) viajan como argumentos posicionales (`$1`, `$2`), jamás interpolados; el binario viaja por stdin.
//! Nunca se mata ningún proceso: el `mv -f` atómico deja a un helper en ejecución con su inodo anterior (S283, R82).
//! El helper previo queda intacto ante cualquier fallo: el binario nuevo se escribe en un temporal del mismo
//! directorio, se verifica (`sha256sum` y `--version`, que detecta glibc/arquitectura incompatibles, R81) y solo
//! entonces reemplaza al destino.
//!
//! Parametrización (pruebas): `dest` (ruta absoluta del helper; `None` = `$HOME/.local/bin/agm-helper`) y `home`
//! (HOME del proceso hijo para `install-hooks`; `None` = el real de la distro).

use crate::wslprobe::WslRun;
use std::io;
use std::time::Duration;

/// Tope de una instalación (copiar ~4 MB por `wsl.exe` + verificación).
pub const INSTALL_TIMEOUT: Duration = Duration::from_secs(60);
/// Tope de `install-hooks`.
pub const HOOKS_TIMEOUT: Duration = Duration::from_secs(20);

/// Capacidades que la app exige del helper (más allá de la versión): su ausencia = helper antiguo aunque la versión
/// coincida (el número de versión del workspace no sube en cada story).
pub const REQUIRED_FEATURES: &[&str] = &[
    agm_proto::FEATURE_TREE_IGNORED,
    agm_proto::FEATURE_ANTIGRAVITY,
];

/// Códigos de salida del guion de instalación.
const E_ARCH: i32 = 20;
const E_MKDIR: i32 = 21;
const E_TMP: i32 = 22;
const E_WRITE: i32 = 23;
const E_SHA: i32 = 24;
const E_CHMOD: i32 = 25;
const E_RUN: i32 = 26;
const E_MOVE: i32 = 27;

/// Guion fijo: `$1` = destino (vacío = `$HOME/.local/bin/agm-helper`), `$2` = sha256 esperado. El binario llega por stdin.
pub const INSTALL_SCRIPT: &str = r#"set -u
dest="$1"; want="$2"
[ -n "$dest" ] || dest="$HOME/.local/bin/agm-helper"
arch=$(uname -m)
[ "$arch" = x86_64 ] || { echo "$arch" >&2; exit 20; }
[ ! -d "$dest" ] || { echo "$dest es un directorio" >&2; exit 27; }
dir=$(dirname -- "$dest")
mkdir -p -- "$dir" || exit 21
tmp=$(mktemp "$dir/.agm-helper.XXXXXX") || exit 22
trap 'rm -f -- "$tmp"' EXIT
cat > "$tmp" || exit 23
got=$(sha256sum < "$tmp" | cut -d' ' -f1)
[ "$got" = "$want" ] || { echo "$got" >&2; exit 24; }
chmod 755 -- "$tmp" || exit 25
"$tmp" --version >/dev/null 2>&1 || exit 26
mv -f -- "$tmp" "$dest" || exit 27
trap - EXIT
"$dest" --version"#;

/// Guion fijo de «Instalar hooks»: `$1` = destino del helper (vacío = por defecto), `$2` = HOME (vacío = el real),
/// `$3` = settings.json (vacío = el por defecto del helper). Con `$2` presente limpia `CLAUDE_CONFIG_DIR` y pasa `--all`
/// para que el HOME de prueba también alcance Antigravity, Gemini CLI, Codex y OpenCode sin tocar la config real del usuario.
pub const HOOKS_SCRIPT: &str = r#"dest="$1"; home="$2"; settings="$3"
if [ -n "$home" ]; then export HOME="$home"; unset CLAUDE_CONFIG_DIR; fi
[ -n "$dest" ] || dest="$HOME/.local/bin/agm-helper"
[ -x "$dest" ] || { echo "no existe $dest" >&2; exit 30; }
if [ -n "$settings" ]; then exec "$dest" install-hooks --helper "$dest" --settings "$settings" --all; fi
exec "$dest" install-hooks --helper "$dest""#;

/// Guion fijo de «Desinstalar hooks» con los mismos argumentos posicionales que [`HOOKS_SCRIPT`].
pub const UNINSTALL_HOOKS_SCRIPT: &str = r#"dest="$1"; home="$2"; settings="$3"
if [ -n "$home" ]; then export HOME="$home"; unset CLAUDE_CONFIG_DIR; fi
[ -n "$dest" ] || dest="$HOME/.local/bin/agm-helper"
[ -x "$dest" ] || { echo "no existe $dest" >&2; exit 30; }
if [ -n "$settings" ]; then exec "$dest" uninstall-hooks --helper "$dest" --settings "$settings" --all; fi
exec "$dest" uninstall-hooks --helper "$dest""#;

/// Helper embebido en el exe (lo construye `agm-app` con `include_bytes!`).
#[derive(Clone, Copy, Debug)]
pub struct Embedded<'a> {
    pub version: &'a str,
    /// sha256 en hexadecimal minúsculas del binario.
    pub sha256: &'a str,
    pub bytes: &'a [u8],
}

/// Estado del helper instalado frente al embebido.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HelperState {
    /// Versión y capacidades al día (o más nuevo: no se degrada nunca).
    Ok,
    /// No hay helper (o no responde al `Hello`).
    Missing,
    /// Más antiguo (versión menor o sin una capacidad exigida): se ofrece «Actualizar».
    Outdated { installed: String, embedded: String },
}

fn parse_ver(v: &str) -> Vec<u64> {
    v.split(['.', '-', '+'])
        .map_while(|p| p.parse::<u64>().ok())
        .collect()
}

/// Compara la versión instalada (`HelloOk`) con la embebida. `installed = None` ⇒ ausente.
pub fn assess(installed: Option<(&str, &[String])>, embedded_version: &str) -> HelperState {
    let Some((ver, features)) = installed else {
        return HelperState::Missing;
    };
    let older = parse_ver(ver) < parse_ver(embedded_version);
    let lacks = REQUIRED_FEATURES
        .iter()
        .any(|f| !features.iter().any(|g| g == f));
    if older || lacks {
        HelperState::Outdated {
            installed: ver.to_string(),
            embedded: embedded_version.to_string(),
        }
    } else {
        HelperState::Ok
    }
}

/// Texto de la banda no modal (S283) para un estado que requiere acción; `None` si está al día.
pub fn banner_text(s: &HelperState, embedded_version: &str) -> Option<String> {
    match s {
        HelperState::Ok => None,
        HelperState::Missing => Some(format!(
            "El helper de AGCIA no está instalado en WSL (versión incluida: {embedded_version}). Sin él no hay árbol de archivos."
        )),
        HelperState::Outdated { installed, embedded } => Some(format!(
            "El helper de WSL es antiguo: instalado {installed}, incluido {embedded}. Actualízalo para tener todas las funciones."
        )),
    }
}

/// Fallo de instalación, con mensaje accionable. El helper previo queda intacto en todos los casos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallError {
    /// Este exe se compiló sin helper embebido.
    NoEmbedded,
    /// La distro no es x86_64.
    Arch(String),
    /// No se pudo crear/escribir en el directorio destino (permisos, disco lleno, sistema de solo lectura).
    Denied(String),
    /// El binario llegó dañado (sha256 distinto del esperado).
    Sha { expected: String, got: String },
    /// El binario no arranca en esta distro (glibc/`noexec`).
    NotRunnable,
    /// `wsl.exe` agotó el plazo.
    Timeout,
    /// WSL no disponible (distro inexistente o apagada con error, `wsl.exe` ausente…).
    Wsl(String),
}

impl std::fmt::Display for InstallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            InstallError::NoEmbedded => write!(f, "este AGCIA se compiló sin helper incluido: ejecuta scripts/install-helper.sh en WSL"),
            InstallError::Arch(a) => write!(f, "la distro es {a}: el helper incluido solo es x86_64; compílalo en esa distro con scripts/install-helper.sh"),
            InstallError::Denied(d) => write!(f, "no se pudo escribir el helper ({d}): revisa permisos y espacio de ~/.local/bin; el helper anterior sigue intacto"),
            InstallError::Sha { expected, got } => write!(f, "el helper llegó dañado (sha256 {} en vez de {}); inténtalo de nuevo; el helper anterior sigue intacto", short(got), short(expected)),
            InstallError::NotRunnable => write!(f, "el helper no arranca en esta distro (¿glibc antigua o ~/.local/bin montado noexec?); el helper anterior sigue intacto; compílalo allí con scripts/install-helper.sh"),
            InstallError::Timeout => write!(f, "WSL no respondió a tiempo durante la instalación; inténtalo de nuevo (el helper anterior sigue intacto)"),
            InstallError::Wsl(m) => write!(f, "no se pudo ejecutar WSL: {m}"),
        }
    }
}
impl std::error::Error for InstallError {}

fn short(s: &str) -> &str {
    &s[..s.len().min(12)]
}

fn io_err(e: io::Error) -> InstallError {
    match e.kind() {
        io::ErrorKind::TimedOut => InstallError::Timeout,
        _ => InstallError::Wsl(e.to_string()),
    }
}

/// Resultado de una instalación correcta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// Salida de `<dest> --version` tras instalar (`agm-helper 0.1.0 (proto 1)`).
    pub version_line: String,
}

/// Argumentos tras `--exec` de la instalación (guion fijo; destino y sha son posicionales).
pub fn install_argv(dest: Option<&str>, sha256: &str) -> Vec<String> {
    ["sh", "-c", INSTALL_SCRIPT, "sh", dest.unwrap_or(""), sha256]
        .iter()
        .map(|s| s.to_string())
        .collect()
}

fn hooks_argv_with_script(script: &str, dest: Option<&str>, home: Option<&str>) -> Vec<String> {
    let settings = home.map(|h| format!("{}/.claude/settings.json", h.trim_end_matches('/')));
    [
        "sh",
        "-c",
        script,
        "sh",
        dest.unwrap_or(""),
        home.unwrap_or(""),
        settings.as_deref().unwrap_or(""),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// Argumentos tras `--exec` de «Instalar hooks».
pub fn hooks_argv(dest: Option<&str>, home: Option<&str>) -> Vec<String> {
    hooks_argv_with_script(HOOKS_SCRIPT, dest, home)
}

/// Argumentos tras `--exec` de «Desinstalar hooks».
pub fn uninstall_hooks_argv(dest: Option<&str>, home: Option<&str>) -> Vec<String> {
    hooks_argv_with_script(UNINSTALL_HOOKS_SCRIPT, dest, home)
}

/// Instala (o actualiza) el helper embebido por stdin. Sin reiniciar nada ni matar procesos (S283).
pub fn install(
    runner: &dyn WslRun,
    emb: &Embedded<'_>,
    dest: Option<&str>,
) -> Result<Installed, InstallError> {
    if emb.bytes.is_empty() {
        return Err(InstallError::NoEmbedded);
    }
    let o = runner
        .run_input(&install_argv(dest, emb.sha256), emb.bytes, INSTALL_TIMEOUT)
        .map_err(io_err)?;
    let stdout = String::from_utf8_lossy(&o.stdout);
    let stderr = String::from_utf8_lossy(&o.stderr);
    let detail = stderr.trim().to_string();
    match o.status.code() {
        Some(0) => Ok(Installed {
            version_line: stdout.trim().lines().last().unwrap_or("").to_string(),
        }),
        Some(E_ARCH) => Err(InstallError::Arch(detail)),
        Some(E_MKDIR) => Err(InstallError::Denied(
            "no se pudo crear el directorio".into(),
        )),
        Some(E_TMP) | Some(E_WRITE) | Some(E_CHMOD) | Some(E_MOVE) => {
            Err(InstallError::Denied(if detail.is_empty() {
                "escritura denegada".into()
            } else {
                detail
            }))
        }
        Some(E_SHA) => Err(InstallError::Sha {
            expected: emb.sha256.to_string(),
            got: detail,
        }),
        Some(E_RUN) => Err(InstallError::NotRunnable),
        _ => Err(InstallError::Wsl(if detail.is_empty() {
            format!("{} (¿existe la distribución?)", stdout.trim())
        } else {
            detail
        })),
    }
}

fn run_hooks_argv(
    runner: &dyn WslRun,
    argv: Vec<String>,
    action: &str,
) -> Result<String, InstallError> {
    let o = runner.run(&argv, HOOKS_TIMEOUT).map_err(io_err)?;
    if o.status.success() {
        return Ok(String::from_utf8_lossy(&o.stdout).trim().to_string());
    }
    let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
    Err(InstallError::Wsl(if err.is_empty() {
        format!("{action} falló; instala o actualiza el helper primero")
    } else {
        err
    }))
}

/// «Instalar hooks» = `<dest> install-hooks --helper <dest>` (copias `.agm-bak` en Claude, Antigravity, Gemini CLI, Codex y OpenCode; idempotente).
/// Devuelve lo que imprimió el helper (incluidos avisos de proveedores omitidos o «no instalado»).
pub fn install_hooks(
    runner: &dyn WslRun,
    dest: Option<&str>,
    home: Option<&str>,
) -> Result<String, InstallError> {
    run_hooks_argv(runner, hooks_argv(dest, home), "install-hooks")
}

/// «Desinstalar hooks» = `<dest> uninstall-hooks --helper <dest>` (restaura `.agm-bak` si coincide; idempotente).
pub fn uninstall_hooks(
    runner: &dyn WslRun,
    dest: Option<&str>,
    home: Option<&str>,
) -> Result<String, InstallError> {
    run_hooks_argv(runner, uninstall_hooks_argv(dest, home), "uninstall-hooks")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{ExitStatus, Output};
    use std::sync::Mutex;

    #[cfg(unix)]
    fn status(code: i32) -> ExitStatus {
        std::os::unix::process::ExitStatusExt::from_raw(code << 8)
    }
    #[cfg(windows)]
    fn status(code: i32) -> ExitStatus {
        std::os::windows::process::ExitStatusExt::from_raw(code as u32)
    }

    /// Doble: responde un código fijo y registra los argumentos y la entrada.
    struct Fake {
        code: i32,
        stderr: &'static str,
        err: Option<io::ErrorKind>,
        seen: Mutex<Vec<(Vec<String>, usize)>>,
    }
    impl Fake {
        fn new(code: i32, stderr: &'static str) -> Self {
            Fake {
                code,
                stderr,
                err: None,
                seen: Mutex::new(vec![]),
            }
        }
    }
    impl WslRun for Fake {
        fn run(&self, argv: &[String], t: Duration) -> io::Result<Output> {
            self.run_input(argv, &[], t)
        }
        fn run_input(&self, argv: &[String], input: &[u8], _t: Duration) -> io::Result<Output> {
            self.seen.lock().unwrap().push((argv.to_vec(), input.len()));
            if let Some(k) = self.err {
                return Err(io::Error::new(k, "x"));
            }
            Ok(Output {
                status: status(self.code),
                stdout: b"agm-helper 0.1.0 (proto 1)\n".to_vec(),
                stderr: self.stderr.as_bytes().to_vec(),
            })
        }
    }

    const EMB: Embedded<'static> = Embedded {
        version: "0.1.0",
        sha256: "abc123",
        bytes: b"ELF",
    };

    #[test]
    fn assess_estados() {
        let f: Vec<String> = REQUIRED_FEATURES.iter().map(|s| s.to_string()).collect();
        assert_eq!(assess(None, "0.1.0"), HelperState::Missing);
        assert_eq!(assess(Some(("0.1.0", &f)), "0.1.0"), HelperState::Ok);
        assert_eq!(
            assess(Some(("0.2.0", &f)), "0.1.0"),
            HelperState::Ok,
            "más nuevo: no se degrada"
        );
        assert_eq!(
            assess(Some(("0.1.0", &f)), "0.10.0"),
            HelperState::Outdated {
                installed: "0.1.0".into(),
                embedded: "0.10.0".into()
            }
        );
        // misma versión pero sin una capacidad exigida = antiguo
        assert!(matches!(
            assess(Some(("0.1.0", &[])), "0.1.0"),
            HelperState::Outdated { .. }
        ));
        assert!(banner_text(&HelperState::Ok, "1").is_none());
        let t = banner_text(
            &HelperState::Outdated {
                installed: "0.0.9".into(),
                embedded: "0.1.0".into(),
            },
            "0.1.0",
        )
        .unwrap();
        assert!(t.contains("0.0.9") && t.contains("0.1.0"));
    }

    #[test]
    fn exito_pasa_datos_posicionales() {
        let r = Fake::new(0, "");
        let dest = "/tmp/x y/$(touch pwn)/`id`;\"'";
        let i = install(&r, &EMB, Some(dest)).unwrap();
        assert!(i.version_line.starts_with("agm-helper 0.1.0"));
        let seen = r.seen.lock().unwrap();
        let (argv, n) = &seen[0];
        assert_eq!(*n, 3, "el binario viaja por stdin");
        assert_eq!(argv[2], INSTALL_SCRIPT, "guion fijo");
        assert!(!INSTALL_SCRIPT.contains("$(touch") && argv[4] == dest && argv[5] == "abc123");
    }

    #[test]
    fn errores_accionables() {
        let e = install(&Fake::new(20, "aarch64\n"), &EMB, None).unwrap_err();
        assert_eq!(e, InstallError::Arch("aarch64".into()));
        assert!(e.to_string().contains("aarch64"));
        let e = install(&Fake::new(24, "deadbeefdeadbeefdead\n"), &EMB, None).unwrap_err();
        assert!(matches!(e, InstallError::Sha { .. }) && e.to_string().contains("intacto"));
        for c in [21, 22, 23, 25, 27] {
            let e = install(&Fake::new(c, "Permission denied"), &EMB, None).unwrap_err();
            assert!(
                matches!(e, InstallError::Denied(_)) && e.to_string().contains("intacto"),
                "{c}"
            );
        }
        assert_eq!(
            install(&Fake::new(26, ""), &EMB, None).unwrap_err(),
            InstallError::NotRunnable
        );
        let mut t = Fake::new(0, "");
        t.err = Some(io::ErrorKind::TimedOut);
        assert_eq!(install(&t, &EMB, None).unwrap_err(), InstallError::Timeout);
        // distro inexistente: wsl.exe sale con otro código
        let e = install(&Fake::new(1, ""), &EMB, None).unwrap_err();
        assert!(matches!(e, InstallError::Wsl(m) if m.contains("distribución")));
        let vacio = Embedded { bytes: b"", ..EMB };
        assert_eq!(
            install(&Fake::new(0, ""), &vacio, None).unwrap_err(),
            InstallError::NoEmbedded
        );
    }

    #[test]
    fn hooks_argv_posicional() {
        let a = hooks_argv(Some("/d"), Some("/tmp/h/"));
        assert_eq!(&a[4..], ["/d", "/tmp/h/", "/tmp/h/.claude/settings.json"]);
        let a = hooks_argv(None, None);
        assert_eq!(&a[4..], ["", "", ""]);
        let u = uninstall_hooks_argv(Some("/d"), Some("/tmp/h/"));
        assert_eq!(&u[4..], ["/d", "/tmp/h/", "/tmp/h/.claude/settings.json"]);
        assert!(u[2].contains("uninstall-hooks"));
    }

    #[test]
    fn install_y_uninstall_hooks_devuelven_salida_y_errores() {
        struct OutFake {
            code: i32,
            stdout: &'static str,
            stderr: &'static str,
        }
        impl WslRun for OutFake {
            fn run(&self, _argv: &[String], _t: Duration) -> io::Result<Output> {
                Ok(Output {
                    status: status(self.code),
                    stdout: self.stdout.as_bytes().to_vec(),
                    stderr: self.stderr.as_bytes().to_vec(),
                })
            }
            fn run_input(&self, _a: &[String], _i: &[u8], _t: Duration) -> io::Result<Output> {
                unreachable!()
            }
        }
        let ok = OutFake {
            code: 0,
            stdout: "actualizado: /h/.claude/settings.json\nno instalado: gemini (/h/.gemini/settings.json)\nomitido: codex (notify ajeno)\n",
            stderr: "",
        };
        let out = install_hooks(&ok, Some("/h/bin/agm-helper"), Some("/h")).unwrap();
        assert!(out.contains("no instalado: gemini") && out.contains("omitido: codex"));
        let uout = uninstall_hooks(&ok, Some("/h/bin/agm-helper"), Some("/h")).unwrap();
        assert!(uout.contains("actualizado:"));

        let fail = OutFake {
            code: 1,
            stdout: "",
            stderr: "error fatal\n",
        };
        assert_eq!(
            install_hooks(&fail, None, None).unwrap_err(),
            InstallError::Wsl("error fatal".into())
        );
        let empty_fail = OutFake {
            code: 30,
            stdout: "",
            stderr: "",
        };
        assert!(matches!(
            uninstall_hooks(&empty_fail, None, None).unwrap_err(),
            InstallError::Wsl(m) if m.contains("uninstall-hooks falló")
        ));
    }

    /// Ejecuta el guion REAL con `sh` local (solo Linux) contra un destino temporal: nunca toca el HOME del usuario.
    #[cfg(unix)]
    mod local {
        use super::*;
        use std::io::Write;
        use std::process::{Command, Stdio};

        struct Local;
        impl WslRun for Local {
            fn run(&self, argv: &[String], _t: Duration) -> io::Result<Output> {
                Command::new(&argv[0])
                    .args(&argv[1..])
                    .stdin(Stdio::null())
                    .output()
            }
            fn run_input(&self, argv: &[String], input: &[u8], _t: Duration) -> io::Result<Output> {
                let mut c = Command::new(&argv[0])
                    .args(&argv[1..])
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn()?;
                let mut si = c.stdin.take().unwrap();
                let d = input.to_vec();
                let h = std::thread::spawn(move || {
                    let _ = si.write_all(&d);
                });
                let o = c.wait_with_output()?;
                let _ = h.join();
                Ok(o)
            }
        }

        fn tmpdir(tag: &str) -> std::path::PathBuf {
            let d = std::env::temp_dir().join(format!("agm-dev110-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            d
        }

        /// Un «helper» de mentira: un guion sh que responde a `--version`.
        fn fake_bin(ver: &str) -> Vec<u8> {
            format!("#!/bin/sh\necho \"agm-helper {ver} (proto 1)\"\n").into_bytes()
        }
        fn sha(b: &[u8]) -> String {
            static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let d = tmpdir(&format!(
                "shahash{}",
                N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            std::fs::write(d.join("f"), b).unwrap();
            let o = Command::new("sha256sum").arg(d.join("f")).output().unwrap();
            let _ = std::fs::remove_dir_all(&d);
            String::from_utf8_lossy(&o.stdout)
                .split_whitespace()
                .next()
                .unwrap()
                .to_string()
        }

        #[test]
        fn instala_crea_directorio_y_es_idempotente() {
            if !cfg!(target_arch = "x86_64") {
                return;
            }
            let d = tmpdir("ok");
            let dest = d.join("home/.local/bin/agm-helper ñ$(x)");
            let dest = dest.to_str().unwrap();
            let bin = fake_bin("0.1.0");
            let s = sha(&bin);
            let emb = Embedded {
                version: "0.1.0",
                sha256: &s,
                bytes: &bin,
            };
            let i = install(&Local, &emb, Some(dest)).unwrap();
            assert!(i.version_line.contains("0.1.0"), "{i:?}");
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(dest).unwrap().permissions().mode() & 0o777,
                0o755
            );
            install(&Local, &emb, Some(dest)).unwrap();
            let n = std::fs::read_dir(std::path::Path::new(dest).parent().unwrap())
                .unwrap()
                .count();
            assert_eq!(n, 1, "sin temporales sobrantes");
            let _ = std::fs::remove_dir_all(&d);
        }

        #[test]
        fn sha_distinto_deja_el_previo_intacto() {
            if !cfg!(target_arch = "x86_64") {
                return;
            }
            let d = tmpdir("sha");
            let dest = d.join("agm-helper");
            std::fs::write(&dest, b"PREVIO").unwrap();
            let bin = fake_bin("0.1.0");
            let emb = Embedded {
                version: "0.1.0",
                sha256: "0000",
                bytes: &bin,
            };
            let e = install(&Local, &emb, dest.to_str()).unwrap_err();
            assert!(matches!(e, InstallError::Sha { .. }), "{e:?}");
            assert_eq!(std::fs::read(&dest).unwrap(), b"PREVIO");
            assert_eq!(
                std::fs::read_dir(&d).unwrap().count(),
                1,
                "temporal borrado"
            );
            let _ = std::fs::remove_dir_all(&d);
        }

        #[test]
        fn binario_que_no_arranca_deja_el_previo_intacto() {
            if !cfg!(target_arch = "x86_64") {
                return;
            }
            let d = tmpdir("noexec");
            let dest = d.join("agm-helper");
            std::fs::write(&dest, b"PREVIO").unwrap();
            let bin = b"basura no ejecutable".to_vec();
            let s = sha(&bin);
            let emb = Embedded {
                version: "0.1.0",
                sha256: &s,
                bytes: &bin,
            };
            assert_eq!(
                install(&Local, &emb, dest.to_str()).unwrap_err(),
                InstallError::NotRunnable
            );
            assert_eq!(std::fs::read(&dest).unwrap(), b"PREVIO");
            let _ = std::fs::remove_dir_all(&d);
        }

        #[test]
        fn escritura_denegada() {
            if !cfg!(target_arch = "x86_64") {
                return;
            }
            let d = tmpdir("ro");
            let ro = d.join("ro");
            std::fs::create_dir(&ro).unwrap();
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o500)).unwrap();
            let bin = fake_bin("0.1.0");
            let s = sha(&bin);
            let emb = Embedded {
                version: "0.1.0",
                sha256: &s,
                bytes: &bin,
            };
            let r = install(&Local, &emb, ro.join("agm-helper").to_str());
            std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o700)).unwrap();
            // como root la escritura no se deniega: solo se exige el mensaje cuando falla
            if let Err(e) = r {
                assert!(matches!(e, InstallError::Denied(_)), "{e:?}");
            }
            let _ = std::fs::remove_dir_all(&d);
        }

        #[test]
        fn hooks_script_pasa_all_con_home_temporal() {
            let d = tmpdir("hooks-script");
            let home = d.join("home");
            std::fs::create_dir_all(&home).unwrap();
            let bin = d.join("fake-helper");
            std::fs::write(
                &bin,
                "#!/bin/sh\nprintf '%s|%s|' \"$HOME\" \"$CLAUDE_CONFIG_DIR\"\nprintf '%s ' \"$@\"\nprintf '\\n'\n",
            )
            .unwrap();
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();

            let h = home.to_str().unwrap();
            let out = install_hooks(&Local, bin.to_str(), Some(h)).unwrap();
            assert!(
                out.starts_with(&format!(
                    "{h}||install-hooks --helper {} --settings {h}/.claude/settings.json --all",
                    bin.display()
                )),
                "{out}"
            );
            let uout = uninstall_hooks(&Local, bin.to_str(), Some(h)).unwrap();
            assert!(
                uout.starts_with(&format!(
                    "{h}||uninstall-hooks --helper {} --settings {h}/.claude/settings.json --all",
                    bin.display()
                )),
                "{uout}"
            );
            let _ = std::fs::remove_dir_all(&d);
        }

        #[test]
        fn hooks_con_home_temporal_hace_copia_e_idempotente() {
            // Necesita el helper real (target/debug/agm-helper); se activa con AGM_TEST_REAL_HELPER=<ruta>.
            let Some(real) = std::env::var_os("AGM_TEST_REAL_HELPER") else {
                return;
            };
            let d = tmpdir("hooks");
            let home = d.join("home");
            std::fs::create_dir_all(home.join(".claude")).unwrap();
            std::fs::write(home.join(".claude/settings.json"), "{\"model\":\"x\"}").unwrap();
            let dest = d.join("agm-helper");
            std::fs::copy(real, &dest).unwrap();
            let h = home.to_str().unwrap();

            // 1) Proveedores ausentes sin error ("no instalado")
            let out0 = install_hooks(&Local, dest.to_str(), Some(h)).unwrap();
            assert!(out0.contains("no instalado: gemini"), "{out0}");
            assert!(out0.contains("no instalado: codex"), "{out0}");
            assert!(out0.contains("no instalado: opencode"), "{out0}");
            let s1 = std::fs::read_to_string(home.join(".claude/settings.json")).unwrap();
            assert!(s1.contains("agm-managed"), "{s1}");
            assert!(home.join(".claude/settings.json.agm-bak").is_file());

            // 2) Gemini CLI, Antigravity y Codex presentes: `.agm-bak` + idempotencia + desinstalar
            std::fs::create_dir_all(home.join(".gemini/config")).unwrap();
            std::fs::write(home.join(".gemini/config/hooks.json"), "{}").unwrap();
            std::fs::write(home.join(".gemini/settings.json"), "{\"theme\":\"dark\"}").unwrap();
            std::fs::create_dir_all(home.join(".codex")).unwrap();
            std::fs::write(home.join(".codex/config.toml"), "model = \"gpt-5\"\n").unwrap();

            install_hooks(&Local, dest.to_str(), Some(h)).unwrap();
            let g1 = std::fs::read_to_string(home.join(".gemini/settings.json")).unwrap();
            let a1 = std::fs::read_to_string(home.join(".gemini/config/hooks.json")).unwrap();
            let c1 = std::fs::read_to_string(home.join(".codex/config.toml")).unwrap();
            assert!(g1.contains("hook --agent gemini AfterAgent"));
            assert!(a1.contains("hook --agent antigravity SessionStart"));
            assert!(c1.contains("hook\", \"--agent\", \"codex\", \"notify\""));
            assert!(home.join(".gemini/settings.json.agm-bak").is_file());
            assert!(home.join(".gemini/config/hooks.json.agm-bak").is_file());
            assert!(home.join(".codex/config.toml.agm-bak").is_file());

            install_hooks(&Local, dest.to_str(), Some(h)).unwrap();
            assert_eq!(
                std::fs::read_to_string(home.join(".claude/settings.json")).unwrap(),
                s1,
                "idempotente"
            );
            assert_eq!(
                std::fs::read_to_string(home.join(".gemini/settings.json")).unwrap(),
                g1
            );
            assert_eq!(
                std::fs::read_to_string(home.join(".gemini/config/hooks.json")).unwrap(),
                a1
            );
            assert_eq!(
                std::fs::read_to_string(home.join(".codex/config.toml")).unwrap(),
                c1
            );

            uninstall_hooks(&Local, dest.to_str(), Some(h)).unwrap();
            assert_eq!(
                std::fs::read_to_string(home.join(".claude/settings.json")).unwrap(),
                "{\"model\":\"x\"}"
            );
            assert_eq!(
                std::fs::read_to_string(home.join(".gemini/settings.json")).unwrap(),
                "{\"theme\":\"dark\"}"
            );
            assert_eq!(
                std::fs::read_to_string(home.join(".codex/config.toml")).unwrap(),
                "model = \"gpt-5\"\n"
            );

            // 3) Archivo ilegible / `notify` ajeno: omitido con aviso y sin tocar
            std::fs::write(home.join(".gemini/settings.json"), "{mal").unwrap();
            std::fs::write(home.join(".codex/config.toml"), "notify = [\"otro\"]\n").unwrap();
            let out_skip = install_hooks(&Local, dest.to_str(), Some(h)).unwrap();
            assert!(out_skip.contains("omitido: gemini"), "{out_skip}");
            assert!(out_skip.contains("omitido: codex"), "{out_skip}");
            assert_eq!(
                std::fs::read_to_string(home.join(".gemini/settings.json")).unwrap(),
                "{mal"
            );
            assert_eq!(
                std::fs::read_to_string(home.join(".codex/config.toml")).unwrap(),
                "notify = [\"otro\"]\n"
            );
            let _ = std::fs::remove_dir_all(&d);
        }
    }
}
