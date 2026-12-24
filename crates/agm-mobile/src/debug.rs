//! Sesiones JDWP explícitas y acotadas; nunca acepta órdenes de jdb libres.
use crate::{device, probe::Windows, run as process};
use agm_core::tree::Root;
use agm_git::proc::command;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, PipeReader, Read, Write},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{Receiver, TryRecvError},
    },
    time::{Duration, Instant},
};

const CAP: usize = 128 * 1024;
const QUERY: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Observe(crate::source::Location),
    Breakpoint(crate::source::Location),
    Set(String, u32),
    Clear(String, u32),
    Pause,
    Continue,
    Step,
    Next,
    Out,
    Stack,
    Locals,
}

impl Action {
    fn text(&self) -> Result<String, String> {
        Ok(match self {
            Self::Observe(_) => return Err("Control interno de fuentes".into()),
            Self::Breakpoint(loc) => return Self::Set(loc.class.clone(), loc.line).text(),
            Self::Set(class, line) | Self::Clear(class, line) => {
                if class.len() > 256
                    || *line == 0
                    || !class.split('.').all(|part| {
                        let mut bytes = part.bytes();
                        bytes
                            .next()
                            .is_some_and(|c| c.is_ascii_alphabetic() || b"_$".contains(&c))
                            && bytes.all(|c| c.is_ascii_alphanumeric() || b"_$".contains(&c))
                    })
                {
                    return Err("Clase o línea de breakpoint inválida".into());
                }
                format!(
                    "{} {class}:{line}",
                    if matches!(self, Self::Set(..)) {
                        "stop at"
                    } else {
                        "clear"
                    }
                )
            }
            Self::Pause => "suspend".into(),
            Self::Continue => "cont".into(),
            Self::Step => "step".into(),
            Self::Next => "next".into(),
            Self::Out => "step up".into(),
            Self::Stack => "where".into(),
            Self::Locals => "locals".into(),
        })
    }
}

/// Devuelve únicamente el PID del paquete seleccionado, si anuncia JDWP.
pub fn probe(root: &Root, serial: &str, apk: &crate::apk::Apk) -> Result<String, String> {
    probe_until(root, serial, apk, &AtomicBool::new(false))
}

fn probe_until(
    root: &Root,
    serial: &str,
    apk: &crate::apk::Apk,
    stop: &AtomicBool,
) -> Result<String, String> {
    check(stop)?;
    crate::apk::validated_path(root, apk)?;
    let pid = device::pid(root, serial, &apk.package)?;
    let mut cmd = device::adb(root, serial)?;
    cmd.arg("jdwp");
    jdwp(cmd, &pid, stop, Duration::from_secs(2))?;
    Ok(pid)
}

fn check(stop: &AtomicBool) -> Result<(), String> {
    if stop.load(Ordering::Acquire) {
        Err("Depuración detenida".into())
    } else {
        Ok(())
    }
}

fn installed_path(text: &str) -> Result<&str, String> {
    let lines: Vec<_> = text.lines().collect();
    if lines.len() != 1 {
        return Err("Se requiere un único APK instalado, sin splits; vuelve a instalar la variante seleccionada".into());
    }
    let path = lines[0]
        .strip_prefix("package:")
        .ok_or("Respuesta pm path inválida")?;
    if !path.starts_with("/data/app/")
        || !path.ends_with("/base.apk")
        || path.len() > 2048
        || !path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/_-.=~+".contains(&b))
        || path
            .split('/')
            .skip(1)
            .any(|part| part.is_empty() || matches!(part, "." | ".."))
    {
        return Err("Ruta del APK instalado inválida".into());
    }
    Ok(path)
}

fn remote_hash(text: &str, path: &str) -> Result<String, String> {
    let parts: Vec<_> = text.split_whitespace().collect();
    if parts.len() != 2
        || parts[1] != path
        || parts[0].len() != 64
        || !parts[0].bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("No se pudo comprobar SHA-256 del APK instalado".into());
    }
    Ok(parts[0].to_ascii_lowercase())
}

fn file_hash(path: &std::path::Path, stop: &AtomicBool) -> Result<String, String> {
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    if file.metadata().map_err(|e| e.to_string())?.len() > 2 * 1024 * 1024 * 1024 {
        return Err("APK demasiado grande para comprobar SHA-256".into());
    }
    let mut hash = Sha256::new();
    let mut chunk = [0; 64 * 1024];
    loop {
        check(stop)?;
        let n = file.read(&mut chunk).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hash.update(&chunk[..n]);
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn installed_matches(
    root: &Root,
    serial: &str,
    apk: &crate::apk::Apk,
    stop: &AtomicBool,
) -> Result<(), String> {
    let local = crate::apk::validated_path(root, apk)?;
    verify_installed(&local, &apk.package, stop, |args, timeout| {
        let mut cmd = device::adb(root, serial)?;
        cmd.args(args);
        process::run_until(cmd, timeout, stop)
            .map_err(|e| format!("No se pudo verificar el APK instalado · {e}"))
    })?;
    crate::apk::validated_path(root, apk)?;
    Ok(())
}

fn verify_installed(
    local: &std::path::Path,
    package: &str,
    stop: &AtomicBool,
    mut ask: impl FnMut(&[&str], Duration) -> Result<String, String>,
) -> Result<(), String> {
    let paths = ask(&["shell", "pm", "path", package], QUERY)?;
    let remote = installed_path(&paths)?;
    let output = ask(&["shell", "sha256sum", remote], Duration::from_secs(30))?;
    if remote_hash(&output, remote)? != file_hash(local, stop)? {
        return Err("El APK instalado no coincide con el artefacto seleccionado; vuelve a compilar e instalar".into());
    }
    Ok(())
}

fn read(pipe: &mut PipeReader, bytes: &mut Vec<u8>, cap: usize) -> io::Result<usize> {
    let n = process::available(pipe)?;
    if n > cap.saturating_sub(bytes.len()) {
        return Err(io::Error::other("Salida de depuración excede el límite"));
    }
    let old = bytes.len();
    bytes.resize(old + n, 0);
    pipe.read_exact(&mut bytes[old..])?;
    Ok(n)
}

// adb jdwp es un seguimiento y no tiene por qué llegar a EOF.
fn jdwp(cmd: Command, pid: &str, stop: &AtomicBool, timeout: Duration) -> Result<(), String> {
    let mut bytes = Vec::new();
    let mut found = false;
    let result = process::process(cmd, Some(timeout), |out, err| {
        check(stop).map_err(io::Error::other)?;
        let n = read(out, &mut bytes, CAP)?;
        let mut errors = Vec::new();
        read(err, &mut errors, CAP)?;
        found = bytes
            .split_inclusive(|b| *b == b'\n')
            .filter_map(|line| line.strip_suffix(b"\n"))
            .any(|line| line.strip_suffix(b"\r").unwrap_or(line) == pid.as_bytes());
        if found {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "PID JDWP encontrado",
            ));
        }
        Ok(n)
    });
    check(stop)?;
    if found {
        Ok(())
    } else {
        Err(format!(
            "El proceso {pid} no ofrece JDWP; instala y abre la variante debug · {}",
            result.err().map(|e| e.to_string()).unwrap_or_default()
        ))
    }
}

struct SafeDir(PathBuf);
impl SafeDir {
    fn new() -> Result<Self, String> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        for _ in 0..32 {
            let path = std::env::temp_dir().join(format!(
                "agcia-jdb-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            #[allow(unused_mut)]
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.to_string()),
            }
        }
        Err("No se pudo reservar una carpeta segura para jdb".into())
    }
}
impl Drop for SafeDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct OwnedChild(Child);
impl Drop for OwnedChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Forward {
    cleanup: Option<Command>,
}
impl Forward {
    fn close(&mut self) -> Result<(), String> {
        if let Some(cmd) = self.cleanup.take() {
            process::run(cmd, QUERY)
                .map_err(|e| format!("No se pudo retirar el forward propio · {e}"))?;
        }
        Ok(())
    }
}
impl Drop for Forward {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

fn port(text: &str) -> Result<u16, String> {
    let text = text.trim();
    if !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err("ADB no devolvió un puerto local válido".into());
    }
    text.parse::<u16>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| "ADB no devolvió un puerto local válido".into())
}

fn forward(create: Command, cleanup: Command) -> Result<(u16, Forward), String> {
    let mut guard = Forward { cleanup: None };
    let mut cleanup = Some(cleanup);
    let mut bytes = Vec::new();
    let mut errors = Vec::new();
    let mut assigned = None;
    let status = process::process(create, Some(QUERY), |out, err| {
        let n = read(out, &mut bytes, 1024)? + read(err, &mut errors, 1024)?;
        // Registrar la propiedad antes de inspeccionar status, stderr o timeout:
        // ADB podría haber reservado el puerto y fallar después al responder.
        if assigned.is_none() && bytes.ends_with(b"\n") {
            if let Ok(value) = port(&String::from_utf8_lossy(&bytes)) {
                let mut cmd = cleanup.take().expect("limpieza sin consumir");
                cmd.args(["forward", "--remove", &format!("tcp:{value}")]);
                guard.cleanup = Some(cmd);
                assigned = Some(value);
            }
        }
        Ok(n)
    })
    .map_err(|e| e.to_string())?;
    if !status.success() || !errors.is_empty() {
        return Err(format!(
            "No se pudo crear el forward JDWP · {status} · {}",
            String::from_utf8_lossy(&errors)
        ));
    }
    let value = port(&String::from_utf8_lossy(&bytes))?;
    if assigned.is_none() {
        let mut cmd = cleanup.take().expect("limpieza sin consumir");
        cmd.args(["forward", "--remove", &format!("tcp:{value}")]);
        guard.cleanup = Some(cmd);
    }
    Ok((value, guard))
}

fn debugger(root: &Root) -> Result<PathBuf, String> {
    let windows = Windows::current();
    let path = windows
        .jdk(root)
        .ok_or("No se encontró un JDK de Windows; configura JAVA_HOME")?
        .join("bin/jdb.exe");
    let actual = path
        .canonicalize()
        .map_err(|_| "Falta bin/jdb.exe en el JDK de Windows")?;
    let project = crate::apk::project_path(root)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    if actual.starts_with(project)
        || !actual.is_file()
        || !actual
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("exe"))
    {
        return Err("jdb debe ser un ejecutable externo al proyecto".into());
    }
    Ok(actual)
}

/// progress y el resultado son snapshots acumulados, nunca fragmentos para concatenar.
pub fn run(
    root: &Root,
    serial: &str,
    apk: &crate::apk::Apk,
    pid: &str,
    stop: &AtomicBool,
    commands: Receiver<Action>,
    mut progress: impl FnMut(String),
) -> Result<String, String> {
    check(stop)?;
    let exe = debugger(root)?;
    let dir = SafeDir::new()?;
    if probe_until(root, serial, apk, stop)? != pid {
        return Err("El PID cambió; vuelve a seleccionar el proceso".into());
    }
    let mut create = device::adb(root, serial)?;
    // Preparar la limpieza antes de crear nada: no depende de que devices siga disponible.
    let cleanup = device::adb(root, serial)?;
    create.args(["forward", "tcp:0", &format!("jdwp:{pid}")]);
    // Leer el puerto asignado aun si llega cancelación: necesitamos su identidad
    // para retirar exclusivamente este forward al salir.
    let (port, mut forward) = forward(create, cleanup)?;
    let result = (|| {
        check(stop)?;
        crate::apk::validated_path(root, apk)?;
        installed_matches(root, serial, apk, stop)?;
        if device::pid(root, serial, &apk.package)? != pid {
            return Err("El PID cambió antes de adjuntar".into());
        }
        let mut cmd = command(exe);
        cmd.current_dir(&dir.0)
            .arg(format!("-J-Duser.home={}", dir.0.display()))
            .env_remove("JAVA_TOOL_OPTIONS")
            .env_remove("JDK_JAVA_OPTIONS")
            .env_remove("_JAVA_OPTIONS")
            .args([
                "-connect",
                &format!("com.sun.jdi.SocketAttach:hostname=127.0.0.1,port={port}"),
            ]);
        session(
            cmd,
            stop,
            commands,
            Duration::from_secs(7200),
            |sources| {
                crate::source::validate_all(root, apk, sources)
                    .map_err(|e| format!("Fuente desactualizada; depuración detenida · {e}"))?;
                if device::pid(root, serial, &apk.package)? != pid {
                    return Err("El proceso cambió durante la depuración".into());
                }
                Ok(())
            },
            &mut progress,
        )
    })();
    let cleaned = forward.close();
    match (result, cleaned) {
        (_, Err(e)) => Err(e),
        (result, Ok(())) => result,
    }
}

fn session(
    mut cmd: Command,
    stop: &AtomicBool,
    commands: Receiver<Action>,
    timeout: Duration,
    mut validate: impl FnMut(&[crate::source::Location]) -> Result<(), String>,
    mut progress: impl FnMut(String),
) -> Result<String, String> {
    let (mut out, stdout) = io::pipe().map_err(|e| e.to_string())?;
    let (mut err, stderr) = io::pipe().map_err(|e| e.to_string())?;
    let mut child = OwnedChild(
        cmd.stdin(Stdio::piped())
            .stdout(stdout)
            .stderr(stderr)
            .spawn()
            .map_err(|e| format!("No se pudo iniciar jdb · {e}"))?,
    );
    drop(cmd);
    let mut input = child.0.stdin.take().ok_or("jdb sin entrada")?;
    let mut bytes = Vec::new();
    let start = Instant::now();
    let mut checked = Instant::now();
    let mut pending = Some(Instant::now());
    let mut ready = false;
    let mut sources: Vec<crate::source::Location> = Vec::new();
    loop {
        if stop.load(Ordering::Acquire) {
            return Ok(String::from_utf8_lossy(&bytes).into_owned());
        }
        if start.elapsed() >= timeout {
            return Err("Tiempo máximo de depuración agotado".into());
        }
        if checked.elapsed() >= QUERY {
            validate(&sources)?;
            checked = Instant::now();
        }
        let n = read(&mut out, &mut bytes, CAP)
            .and_then(|n| read(&mut err, &mut bytes, CAP).map(|m| n + m))
            .map_err(|e| e.to_string())?;
        if n > 0 {
            let snapshot = String::from_utf8_lossy(&bytes).into_owned();
            let tail = snapshot.trim_end();
            ready = tail.ends_with('>') || tail.ends_with(']');
            if ready {
                pending = None;
            }
            progress(snapshot);
        }
        if let Some(status) = child.0.try_wait().map_err(|e| e.to_string())? {
            return Err(format!(
                "jdb desconectado ({status}) · {}",
                String::from_utf8_lossy(&bytes)
                    .chars()
                    .rev()
                    .take(512)
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect::<String>()
            ));
        }
        if pending.is_some_and(|since| since.elapsed() >= Duration::from_secs(15)) {
            return Err("jdb no respondió en 15 segundos".into());
        }
        if ready {
            match commands.try_recv() {
                Ok(action) => {
                    if let Action::Observe(loc) | Action::Breakpoint(loc) = &action {
                        sources.retain(|old| old.path != loc.path);
                        if sources.len() >= 256 {
                            return Err("Límite de 256 fuentes observadas".into());
                        }
                        sources.push(loc.clone());
                        if matches!(action, Action::Observe(_)) {
                            continue;
                        }
                    }
                    if matches!(
                        action,
                        Action::Breakpoint(_)
                            | Action::Continue
                            | Action::Step
                            | Action::Next
                            | Action::Out
                    ) {
                        validate(&sources)?;
                    }
                    let text = action.text()?;
                    writeln!(input, "{text}")
                        .and_then(|_| input.flush())
                        .map_err(|e| e.to_string())?;
                    pending = Some(Instant::now());
                    ready = false;
                }
                Err(TryRecvError::Disconnected) => {
                    return Ok(String::from_utf8_lossy(&bytes).into_owned());
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(all(test, unix))]
mod tests;
