//! Único propietario de los procesos iniciados por el panel. Nunca cambia
//! rutas persistentes ni emplea órdenes globales de limpieza de Tailscale.
use super::{HELPER, LOST, PROTOCOL};
use agm_proto::remote::{Control, Event, Start};
use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

const TS_ERROR: &str =
    "No se pudo consultar Tailscale. Comprueba que esté instalado y conectado en Windows.";
const SERVE_ERROR: &str = "No se pudo iniciar el HTTPS privado. Comprueba el permiso de Serve y el certificado de Tailscale.";
const WSL_ERROR: &str = "Windows no pudo comprobar el puerto local o el nombre del PC en WSL.";
const MAX_STATUS: u64 = 4 * 1024 * 1024;
const MAX_LINE: u64 = 512 * 1024;

pub(super) trait Transport {
    fn status(&self) -> Result<Value, String>;
    fn forget_workspace(&self, _distro: &str) -> Result<(), String> {
        Err("No se confirmó la baja local del espacio de trabajo.".into())
    }
    fn routes(&self) -> Result<Value, String>;
    fn helper(&self, distro: &str) -> Command;
    fn serve(&self, port: u16) -> Command;
    fn preflight(&self, start: &Start, port: u16, cancel: &AtomicBool) -> Result<(), String>;
}

pub(super) struct System;

fn tailscale() -> Command {
    // Usar la instalación del sistema. El directorio del proyecto no participa en la búsqueda.
    let programs = std::env::var_os("ProgramFiles").unwrap_or_else(|| r"C:\Program Files".into());
    agm_git::proc::command(
        std::path::PathBuf::from(programs)
            .join("Tailscale")
            .join("tailscale.exe"),
    )
}

impl Transport for System {
    fn forget_workspace(&self, distro: &str) -> Result<(), String> {
        forget_workspace(distro)
    }
    fn status(&self) -> Result<Value, String> {
        query(&["status", "--json"])
    }
    fn routes(&self) -> Result<Value, String> {
        query(&["serve", "status", "--json"])
    }
    fn helper(&self, distro: &str) -> Command {
        crate::wsl::exec_command(
            distro,
            &[
                "/bin/sh",
                "-c",
                r#"exec "$HOME/.local/bin/agm-helper" --remote"#,
            ],
        )
    }
    fn serve(&self, port: u16) -> Command {
        let mut cmd = tailscale();
        cmd.args(["serve", "--tls-terminated-tcp=443", "--proxy-protocol=1"])
            .arg(format!("tcp://127.0.0.1:{port}"));
        cmd
    }
    fn preflight(&self, start: &Start, port: u16, cancel: &AtomicBool) -> Result<(), String> {
        // El móvil comprueba el certificado real. Aquí solo probamos Windows → WSL
        // y el filtro de Host antes de publicar la ruta temporal.
        let host = start.origin.strip_prefix("https://").ok_or(WSL_ERROR)?;
        let until = Instant::now() + Duration::from_secs(4);
        while !cancel.load(Ordering::Acquire) {
            if probe(start.ips[0], port, host) == Some(503) {
                return (probe(start.ips[0], port, "no-valido.invalid") == Some(403))
                    .then_some(())
                    .ok_or_else(|| WSL_ERROR.into());
            }
            if Instant::now() >= until {
                break;
            }
            thread::sleep(Duration::from_millis(120));
        }
        Err(WSL_ERROR.into())
    }
}

fn probe(ip: IpAddr, port: u16, host: &str) -> Option<u16> {
    let timeout = Duration::from_millis(650);
    let mut stream =
        TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), timeout).ok()?;
    stream.set_write_timeout(Some(timeout)).ok()?;
    stream.set_read_timeout(Some(timeout)).ok()?;
    let (family, dest) = if ip.is_ipv4() {
        ("TCP4", "127.0.0.1")
    } else {
        ("TCP6", "::1")
    };
    let sport = stream.local_addr().ok()?.port();
    write!(stream,"PROXY {family} {ip} {dest} {sport} {port}\r\nGET /v1/capabilities HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").ok()?;
    let mut prefix = [0; 13];
    stream.read_exact(&mut prefix).ok()?;
    std::str::from_utf8(&prefix)
        .ok()?
        .strip_prefix("HTTP/1.1 ")?
        .strip_suffix(' ')?
        .parse()
        .ok()
}

pub(super) fn our_route(routes: &Value, origin: &str, port: u16) -> bool {
    let Some(active) = routes["Foreground"].as_object() else {
        return false;
    };
    let Some(single) = active.values().next() else {
        return false;
    };
    let tcp = &single["TCP"];
    let entry = &tcp["443"];
    active.len() == 1
        && routes.as_object().is_some_and(|v| v.len() == 1)
        && single.as_object().is_some_and(|v| v.len() == 1)
        && tcp.as_object().is_some_and(|v| v.len() == 1)
        && entry["TCPForward"] == format!("127.0.0.1:{port}")
        && entry["TerminateTLS"].as_str() == origin.strip_prefix("https://")
        && entry["ProxyProtocol"] == 1
}

fn query(args: &[&str]) -> Result<Value, String> {
    let mut process = Process::spawn(
        tailscale()
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped()),
        TS_ERROR,
    )?;
    let output = process.child.stdout.take().ok_or(TS_ERROR)?;
    let (tx, rx) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if output.take(MAX_STATUS + 1).read_to_end(&mut bytes).is_ok()
            && bytes.len() as u64 <= MAX_STATUS
        {
            let _ = tx.send(bytes);
        }
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    let bytes = rx
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| TS_ERROR)?;
    process.wait_success(deadline, TS_ERROR)?;
    serde_json::from_slice(&bytes).map_err(|_| TS_ERROR.into())
}

pub(super) fn forget(distro: &str) -> Result<(), String> {
    forget_with_command(forget_command(distro))
}

pub(super) fn forget_workspace(distro: &str) -> Result<(), String> {
    forget_with_command(forget_workspace_command(distro))
}

fn forget_with_command(mut cmd: Command) -> Result<(), String> {
    const ERROR: &str = "No se confirmó la baja. Detén Remote y actualiza el ayudante de WSL.";
    let mut process = Process::spawn(cmd.stdin(Stdio::null()).stdout(Stdio::null()), ERROR)?;
    process.wait_success(Instant::now() + Duration::from_secs(10), ERROR)
}

pub(super) fn forget_command(distro: &str) -> Command {
    crate::wsl::exec_command(
        distro,
        &[
            "/bin/sh",
            "-c",
            r#"exec "$HOME/.local/bin/agm-helper" --forget-remote"#,
        ],
    )
}

pub(super) fn forget_workspace_command(distro: &str) -> Command {
    crate::wsl::exec_command(
        distro,
        &[
            "/bin/sh",
            "-c",
            r#"exec "$HOME/.local/bin/agm-helper" --forget-workspace"#,
        ],
    )
}

// Si Windows cierra Desktop sin ejecutar destructores, el cierre del último
// handle del Job termina el proceso de primer plano y se retira su ruta.
#[cfg(windows)]
fn job(child: &Child) -> windows::core::Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows::Win32::{Foundation::HANDLE, System::JobObjects::*};
    // SAFETY: CreateJobObjectW entrega un handle propio. Los dos handles y la
    // estructura con su tamaño exacto viven durante las llamadas síncronas.
    unsafe {
        let handle = CreateJobObjectW(None, None)?;
        let owner = OwnedHandle::from_raw_handle(handle.0);
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&info).cast(),
            std::mem::size_of_val(&info) as u32,
        )?;
        AssignProcessToJobObject(handle, HANDLE(child.as_raw_handle()))?;
        Ok(owner)
    }
}

struct Process {
    child: Child,
    #[cfg(windows)]
    _job: std::os::windows::io::OwnedHandle,
}

impl Process {
    fn wait_success(&mut self, deadline: Instant, msg: &str) -> Result<(), String> {
        while Instant::now() < deadline {
            if let Some(status) = self.child.try_wait().map_err(|_| msg)? {
                return status.success().then_some(()).ok_or_else(|| msg.into());
            }
            thread::sleep(Duration::from_millis(15));
        }
        Err(msg.into())
    }

    fn spawn(cmd: &mut Command, msg: &str) -> Result<Self, String> {
        #[allow(unused_mut)]
        let mut child = cmd.stderr(Stdio::null()).spawn().map_err(|_| msg)?;
        #[cfg(windows)]
        let owner = job(&child).map_err(|_| {
            let _ = child.kill();
            let _ = child.wait();
            msg
        })?;
        Ok(Self {
            child,
            #[cfg(windows)]
            _job: owner,
        })
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

pub(super) struct Children {
    route: Option<Process>,
    helper: Process,
    input: Option<ChildStdin>,
    events: Receiver<Result<Event, String>>,
}

fn encode_line(msg: &impl serde::Serialize) -> Result<Vec<u8>, String> {
    // El escritor limita la serialización antes de reservar mensajes grandes.
    struct Bounded(Vec<u8>);
    impl Write for Bounded {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if bytes.len() > MAX_LINE as usize - 1 - self.0.len() {
                return Err(std::io::Error::other("mensaje IPC demasiado grande"));
            }
            self.0.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut bounded = Bounded(Vec::new());
    serde_json::to_writer(&mut bounded, msg).map_err(|_| LOST)?;
    let mut encoded = bounded.0;
    encoded.push(b'\n');
    Ok(encoded)
}

fn line(input: &mut ChildStdin, msg: &impl serde::Serialize) -> Result<(), String> {
    input.write_all(&encode_line(msg)?).map_err(|_| LOST.into())
}

#[cfg(test)]
mod ipc_tests {
    use super::*;

    #[test]
    fn ipc_limit_includes_the_newline_and_rejects_oversized_control() {
        let exact = "x".repeat(MAX_LINE as usize - 3);
        assert_eq!(encode_line(&exact).unwrap().len(), MAX_LINE as usize);
        assert!(encode_line(&(exact + "x")).is_err());
    }
}
impl Children {
    pub(super) fn open(mut cmd: Command, start: &Start) -> Result<Self, String> {
        let mut helper = Process::spawn(cmd.stdin(Stdio::piped()).stdout(Stdio::piped()), HELPER)?;
        let mut input = helper.child.stdin.take().ok_or(HELPER)?;
        let mut output = BufReader::new(helper.child.stdout.take().ok_or(HELPER)?);
        let (tx, events) = mpsc::sync_channel(16);
        thread::spawn(move || loop {
            let mut bytes = Vec::new();
            if output
                .by_ref()
                .take(MAX_LINE + 1)
                .read_until(b'\n', &mut bytes)
                .is_err()
                || bytes.is_empty()
            {
                break;
            }
            if bytes.last() != Some(&b'\n') || bytes.len() as u64 > MAX_LINE {
                let _ = tx.send(Err(PROTOCOL.into()));
                break;
            }
            let Ok(event) = serde_json::from_slice::<Event>(&bytes) else {
                let _ = tx.send(Err(PROTOCOL.into()));
                break;
            };
            if tx.send(Ok(event)).is_err() {
                break;
            }
        });
        line(&mut input, start)?;
        Ok(Self {
            route: None,
            helper,
            input: Some(input),
            events,
        })
    }

    pub(super) fn activate(&mut self, mut cmd: Command) -> Result<(), String> {
        self.route = Some(Process::spawn(
            cmd.stdin(Stdio::null()).stdout(Stdio::null()),
            SERVE_ERROR,
        )?);
        Ok(())
    }
    pub(super) fn check(&mut self) -> Result<(), String> {
        if self
            .route
            .as_mut()
            .ok_or(SERVE_ERROR)?
            .child
            .try_wait()
            .map_err(|_| SERVE_ERROR)?
            .is_some()
        {
            return Err(SERVE_ERROR.into());
        }
        Ok(())
    }
    pub(super) fn next(&self) -> Result<Option<Event>, String> {
        match self.events.recv_timeout(Duration::from_millis(20)) {
            Ok(e) => e.map(Some),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => {
                Err(if self.route.is_none() { HELPER } else { LOST }.into())
            }
        }
    }
    pub(super) fn send(&mut self, command: &Control) -> Result<(), String> {
        line(self.input.as_mut().ok_or(LOST)?, command)
    }
}
impl Drop for Children {
    fn drop(&mut self) {
        self.route.take();
        self.input.take(); // EOF cierra el hilo y las sesiones, conservando la inscripción.
        for _ in 0..25 {
            if !matches!(self.helper.child.try_wait(), Ok(None)) {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;

    #[test]
    fn closing_job_terminates_foreground_child() {
        // Un proceso de pruebas inerte ocupa el lugar de Serve.
        if let Some(ready) = std::env::var_os("AGM_TEST_REMOTE_SLEEP") {
            std::fs::write(ready, b"ready").unwrap();
            thread::sleep(Duration::from_secs(10));
            return;
        }
        let temp = tempfile::tempdir().unwrap();
        let ready = temp.path().join("child-ready");
        let mut child = agm_git::proc::command(std::env::current_exe().unwrap())
            .arg("closing_job_terminates_foreground_child")
            .env("AGM_TEST_REMOTE_SLEEP", &ready)
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let owner = job(&child).unwrap();
        for _ in 0..150 {
            if ready.is_file() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(ready.is_file());
        assert!(child.try_wait().unwrap().is_none());
        drop(owner);
        // Windows puede devolver 0 al terminar el Job. Verificamos que el hijo
        // desaparezca mucho antes de agotar sus 10 segundos de espera.
        for _ in 0..100 {
            if child.try_wait().unwrap().is_some() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let _ = child.kill();
        let _ = child.wait();
        panic!("El proceso sobrevivió al cierre del Job");
    }

    #[test]
    #[ignore = "Requiere una distribución WSL y un directorio de laboratorio con agm-helper"]
    fn wsl_loopback_and_eof() {
        let lab = std::env::var("AGM_REMOTE_LAB_DIR").unwrap();
        let distro = std::env::var("AGM_REMOTE_LAB_DISTRO").unwrap();
        assert!(lab.starts_with("/tmp/"));
        let cmd = crate::wsl::exec_command(
            &distro,
            &[
                "/usr/bin/env",
                "-i",
                &format!("HOME={lab}"),
                "PATH=/usr/bin:/bin",
                &format!("{lab}/agm-helper"),
                "--remote",
            ],
        );
        let start = Start {
            project: lab,
            origin: "https://pc-prueba.red-prueba.ts.net".into(),
            ips: vec!["100.77.77.77".parse().unwrap()],
            submit: false,
            decide: false,
            share_answer: false,
            remember_peer: None,
            workspace: None,
        };
        let mut children = Children::open(cmd, &start).unwrap();
        let Event::Ready { port } = children
            .events
            .recv_timeout(Duration::from_secs(12))
            .unwrap()
            .unwrap()
        else {
            panic!("El ayudante no está listo");
        };
        System
            .preflight(&start, port, &AtomicBool::new(false))
            .unwrap();
        children.send(&Control::Invite).unwrap();
        assert!(matches!(
            children.events.recv_timeout(Duration::from_secs(3)),
            Ok(Ok(Event::Invitation { .. }))
        ));
        children.input.take();
        for _ in 0..100 {
            if let Some(status) = children.helper.child.try_wait().unwrap() {
                assert!(status.success());
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("El ayudante no cerró al recibir EOF");
    }
}
