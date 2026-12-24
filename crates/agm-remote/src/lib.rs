//! S358. Servicio voluntario de WSL. Toda la autorización vive en este proceso.
mod actions;
mod codex;
mod desktop;
mod invitation;
mod journal;
mod protocol;
mod store;
mod tmux;
#[cfg(target_os = "linux")]
mod workspace;
#[cfg(target_os = "linux")]
mod workspace_store;

pub fn forget_workspace() -> std::process::ExitCode {
    #[cfg(target_os = "linux")]
    if workspace_store::Store::forget().is_ok() {
        return std::process::ExitCode::SUCCESS;
    }
    std::process::ExitCode::FAILURE
}

pub use desktop::desktop;

/// Retira la inscripción de este usuario de WSL sin abrir puertos ni iniciar Codex.
pub fn forget_remote() -> std::process::ExitCode {
    if store::Store::forget().is_ok() {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}

use agm_proto::remote::Event;
use desktop::{End, Session};
use http::{Request, Response};
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::{
    body::{Body, Bytes, Incoming},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use invitation::Origin;
use protocol::{CodexProfile, Decision, Protocol};
use std::{
    convert::Infallible,
    ffi::OsString,
    future::Future,
    io::{self, BufRead, Read, Write},
    net::Ipv4Addr,
    path::Path,
    process::ExitCode,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpListener,
    sync::{mpsc, Semaphore},
    time::timeout,
};

const USAGE: &str = "agm-remote --project <ruta absoluta en WSL> [--port 0] [--socket agm] [--origin https://<pc>.<red>.ts.net [--defer-qr]] [--codex <binario absoluto> [--share-answer]]";
const READ_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_BODY: usize = 16 * 1024;
// Un byte del texto de la instrucción puede ocupar seis bytes con escape JSON.
const MAX_INSTRUCTION_BODY: usize = MAX_BODY + 8192 * 6;
const MAX_CONNECTIONS: usize = 16;

struct Options {
    project: String,
    port: u16,
    socket: String,
    origin: Option<Origin>,
    defer_qr: bool,
    codex: Option<String>,
    share_answer: bool,
}

fn options(mut args: impl Iterator<Item = OsString>) -> Option<Options> {
    let (mut project, mut port, mut socket) = (None, None, None);
    let mut origin = None;
    let mut defer_qr = false;
    let mut codex = None;
    let mut share_answer = false;
    while let Some(key) = args.next() {
        if key == "--share-answer" {
            if share_answer {
                return None;
            }
            share_answer = true;
            continue;
        }
        if key == "--defer-qr" {
            if defer_qr {
                return None;
            }
            defer_qr = true;
            continue;
        }
        let value = args.next()?.into_string().ok()?;
        match key.to_str()? {
            "--project" if project.is_none() => {
                let path = Path::new(&value);
                if !path.is_absolute() || !path.is_dir() {
                    return None;
                }
                project = Some(value);
            }
            "--port" if port.is_none() => port = Some(value.parse().ok()?),
            "--codex" if codex.is_none() => {
                let path = Path::new(&value);
                if !path.is_absolute() || !path.is_file() {
                    return None;
                }
                codex = Some(value);
            }
            "--origin" if origin.is_none() => origin = Some(Origin::parse(value)?),
            "--socket" if socket.is_none() => {
                if value.is_empty()
                    || value == "--defer-qr"
                    || value == "--share-answer"
                    || value.len() > 64
                    || value == "."
                    || value == ".."
                    || !value
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
                {
                    return None;
                }
                socket = Some(value);
            }
            _ => return None,
        }
    }
    if (defer_qr && origin.is_none()) || (share_answer && codex.is_none()) {
        return None;
    }
    Some(Options {
        project: project?,
        port: port.unwrap_or(0),
        socket: socket.unwrap_or_else(|| "agm".into()),
        origin,
        defer_qr,
        share_answer,
        codex,
    })
}

enum State {
    Waiting(Option<CodexProfile>),
    Active(Box<Protocol>),
    Cancelled,
}

impl State {
    fn invite(&mut self) -> Option<&mut Protocol> {
        let Self::Waiting(profile) = self else {
            return None;
        };
        *self = Self::Active(Box::new(Protocol::with_profile(profile.take())));
        self.active()
    }

    fn active(&mut self) -> Option<&mut Protocol> {
        match self {
            Self::Active(auth) => Some(auth),
            _ => None,
        }
    }

    fn revoke(&mut self) {
        match self {
            Self::Active(auth) => auth.revoke(),
            _ => *self = Self::Cancelled,
        }
    }

    fn approve(&mut self, id: &str) -> bool {
        self.active().is_some_and(|auth| auth.approve(id))
    }
}

struct Server {
    state: Mutex<State>,
    source: tmux::Source,
    origin: Option<Origin>,
    desktop: Option<Session>,
}

impl Server {
    async fn handle(
        &self,
        req: Request<Incoming>,
        active_at_accept: bool,
        end: &Mutex<Option<End>>,
    ) -> Response<Vec<u8>> {
        let (parts, body) = req.into_parts();
        if self
            .origin
            .as_ref()
            .is_some_and(|origin| !origin.matches(&parts.headers))
        {
            return protocol::error(&parts.headers, 403);
        }
        if !active_at_accept {
            return protocol::error(&parts.headers, 503);
        }
        let max = if parts.method == http::Method::POST
            && parts.uri.path().starts_with("/v1/sessions/")
            && parts.uri.path().ends_with("/instructions")
        {
            MAX_INSTRUCTION_BODY
        } else {
            MAX_BODY
        };
        if body.size_hint().lower() > max as u64 {
            return protocol::error(&parts.headers, 413);
        }
        let data = match timeout(READ_TIMEOUT, Limited::new(body, max).collect()).await {
            Err(_) => return protocol::error(&parts.headers, 408),
            Ok(Err(e)) if e.is::<LengthLimitError>() => {
                return protocol::error(&parts.headers, 413)
            }
            Ok(Ok(data)) if data.trailers().is_none() => data.to_bytes().to_vec(),
            _ => return protocol::error(&parts.headers, 400),
        };
        let request = Request::from_parts(parts, data);
        let decision = {
            let mut state = self.state.lock().unwrap();
            let Some(auth) = state.active() else {
                return protocol::error(request.headers(), 503);
            };
            let before = auth.pending();
            let linked = auth.linked();
            let was_watching = auth.watch_seconds() > 0;
            let decision = auth.handle(&request);
            let pending = auth.pending().filter(|p| Some(p) != before.as_ref());
            if let Some(desktop) = &self.desktop {
                if let Decision::Reply(response) = &decision {
                    let status = response.status();
                    let event = if let Some((id, device)) = pending {
                        Some(Event::Pending {
                            id,
                            device,
                            permissions: auth.permissions(),
                            seconds: protocol::PAIRING_SECONDS,
                        })
                    } else if status.is_success() && request.uri().path() == "/v1/trust/enroll" {
                        auth.remembered()
                    } else if auth.linked()
                        && (!linked
                            || (status.is_success() && request.uri().path() == "/v1/trust/resume"))
                    {
                        Some(Event::Linked {
                            seconds: auth.access_seconds(),
                        })
                    } else if was_watching != (auth.watch_seconds() > 0)
                        || (status.is_success()
                            && request.uri().path() == "/v1/watch"
                            && request.method() == http::Method::POST)
                    {
                        Some(Event::Watching {
                            seconds: auth.watch_seconds(),
                        })
                    } else {
                        None
                    };
                    let terminal = if auth.expired() {
                        Some(End::Expired)
                    } else if auth.revoked() {
                        Some(End::Revoked)
                    } else if status.is_server_error()
                        || event.is_some_and(|event| desktop.emit(event).is_err())
                    {
                        Some(End::Failed)
                    } else {
                        desktop.activity(protocol::activity(&request, status));
                        None
                    };
                    if let Some(terminal) = terminal {
                        *state = State::Cancelled;
                        *end.lock().unwrap() = Some(terminal);
                    }
                }
            } else if let Some((id, fingerprint)) = pending {
                let consent = self
                    .origin
                    .as_ref()
                    .map(|o| o.consent(auth))
                    .unwrap_or_else(|| {
                        if auth.permissions() == "read" {
                            String::new()
                        } else {
                            format!("permission={}\n", auth.permissions())
                        }
                    });
                let _ = writeln!(
                    io::stdout(),
                    "{consent}pending={id} fingerprint={fingerprint}"
                );
            }
            decision
        };
        match decision {
            Decision::Reply(response) => response,
            Decision::Snapshot => {
                // Durante la espera puede revocarse por consola o por HTTP.
                let sessions = self.source.sessions().await;
                let mut state = self.state.lock().unwrap();
                let Some(auth) = state.active() else {
                    return protocol::error(request.headers(), 503);
                };
                let response = auth.finish(&request, sessions);
                if let Some(desktop) = &self.desktop {
                    if response.status().is_server_error() {
                        *state = State::Cancelled;
                        *end.lock().unwrap() = Some(End::Failed);
                    } else {
                        desktop.activity(protocol::activity(&request, response.status()));
                    }
                }
                response
            }
        }
    }

    // Capturar el estado antes de delegar la conexión, incluso si la tarea
    // empieza a leer las cabeceras después de la orden invite.
    fn connection(
        self: Arc<Self>,
        stream: impl AsyncRead + AsyncWrite + Unpin,
    ) -> impl Future<Output = ()> {
        let active_at_accept = self.state.lock().unwrap().active().is_some();
        async move {
            let end = Mutex::new(None);
            if let Some(desktop) = &self.desktop {
                let Some(stream) = desktop.proxy.read(stream).await else {
                    return;
                };
                self.http_connection(stream, active_at_accept, &end).await;
                if let Some(end) = end.into_inner().unwrap() {
                    desktop.end(end);
                }
            } else {
                self.http_connection(stream, active_at_accept, &end).await;
            }
        }
    }

    async fn http_connection(
        &self,
        stream: impl AsyncRead + AsyncWrite + Unpin,
        active_at_accept: bool,
        end: &Mutex<Option<End>>,
    ) {
        let service = service_fn(|req| async {
            let response = self.handle(req, active_at_accept, end).await;
            Ok::<_, Infallible>(response.map(|body| Full::new(Bytes::from(body))))
        });
        let connection = http1::Builder::new()
            .timer(TokioTimer::new())
            .keep_alive(false)
            .max_headers(32)
            .max_header_size(16 * 1024)
            .max_buf_size(16 * 1024)
            .header_read_timeout(READ_TIMEOUT)
            .serve_connection(TokioIo::new(stream), service);
        let _ = timeout(Duration::from_secs(10), connection).await;
    }
}

// La consola es local. Un hilo independiente permite abandonar stdin al cerrar el servicio.
fn console() -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel(8);
    std::thread::spawn(move || {
        let mut input = io::stdin().lock();
        loop {
            let mut line = String::new();
            match (&mut input).take(1025).read_line(&mut line) {
                Ok(1..=1024) if tx.blocking_send(line).is_ok() => {}
                _ => break,
            }
        }
    });
    rx
}

async fn serve(opts: Options) -> io::Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, opts.port)).await?;
    eprintln!("Comprueba la huella, el proyecto y todos los permisos antes de aprobar.");
    if opts.codex.is_some() {
        eprintln!("instruction.submit permite enviar texto y approval.resolve decidir sobre comandos de Codex.");
    }
    if opts.share_answer {
        eprintln!("El teléfono autorizado para enviar instrucciones podrá leer la última respuesta final de Codex. Puede contener información privada.");
    }
    eprintln!("Usa approve ID para aprobar, revoke para revocar y quit para salir.");
    let addr = listener.local_addr()?;
    let controls = opts.codex.is_some();
    let profile = if let Some(binary) = opts.codex {
        // El hilo debe usar el mismo directorio que el diario aunque se haya
        // pasado un enlace como proyecto. Conservar la marca original de tmux.
        let project = Path::new(&opts.project)
            .canonicalize()?
            .into_os_string()
            .into_string()
            .map_err(|_| io::ErrorKind::InvalidInput)?;
        Some(CodexProfile {
            binary,
            project,
            submit: true,
            decide: true,
            share_answer: opts.share_answer,
            cancel: None,
        })
    } else {
        None
    };
    let mut state = State::Waiting(profile);
    let mut screen = if opts.defer_qr {
        eprintln!("Usa invite para generar el QR una sola vez o revoke para cancelar.");
        opts.origin.as_ref().expect("--origin").defer(addr)?;
        None
    } else {
        let auth = state.invite().expect("estado inicial");
        if let Some(origin) = &opts.origin {
            Some(origin.show(auth, addr)?)
        } else {
            writeln!(
                io::stdout(),
                "url=http://{addr}\nproject_id={}\nsecret={}",
                auth.project_id(),
                auth.secret()
            )?;
            None
        }
    };
    let server = Arc::new(Server {
        state: Mutex::new(state),
        source: tmux::Source::new(opts.socket, &opts.project),
        origin: opts.origin,
        desktop: None,
    });
    let permits = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let mut commands = console();
    let interrupt = tokio::signal::ctrl_c();
    tokio::pin!(interrupt);
    // Tras una suspensión también puede haber caducado el acceso a Codex.
    let mut check = tokio::time::interval(Duration::from_secs(1));
    check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut visible = screen.is_some();
    loop {
        tokio::select! {
            result = &mut interrupt, if server.origin.is_some() || controls => return result,
            _ = check.tick(), if visible || controls => {
                let mut state = server.state.lock().unwrap();
                let Some(auth) = state.active() else { continue };
                auth.expire_actions();
                if !visible || !auth.awaiting_pairing() {
                    visible = false;
                } else if auth.secret_expired() {
                    visible = false;
                    drop(screen.take());
                    writeln!(io::stdout(), "expired")?;
                }
            }
            line = commands.recv() => {
                let Some(line) = line else { return Ok(()) };
                let message = {
                    let mut state = server.state.lock().unwrap();
                    match line.trim() {
                        "quit" => return Ok(()),
                        "invite" => {
                            if let Some(auth) = state.invite() {
                                screen = Some(server.origin.as_ref().expect("--origin").show(auth, addr)?);
                                visible = true;
                                continue;
                            }
                            "rejected"
                        }
                        "revoke" => {
                            state.revoke();
                            drop(screen.take());
                            visible = false;
                            "revoked"
                        }
                        s if s.strip_prefix("approve ").is_some_and(|id| state.approve(id)) => "approved",
                        _ => "rejected",
                    }
                };
                writeln!(io::stdout(), "{message}")?;
            }
            incoming = listener.accept() => {
                let (stream, _) = incoming?;
                let Ok(permit) = permits.clone().try_acquire_owned() else { continue };
                let connection = server.clone().connection(stream);
                tokio::spawn(async move {
                    let _permit = permit;
                    connection.await;
                });
            }
        }
    }
}

#[tokio::main(flavor = "current_thread")]
pub async fn cli() -> ExitCode {
    let Some(opts) = options(std::env::args_os().skip(1)) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    if serve(opts).await.is_err() {
        eprintln!("AGCIA Remote no pudo mantener el servicio local.");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{duplex, AsyncReadExt, AsyncWriteExt};

    #[test]
    fn cli_requires_an_existing_root_and_cannot_bind_externally() {
        let root = env!("CARGO_MANIFEST_DIR");
        let parse = |args: &[&str]| options(args.iter().map(OsString::from));
        let defaults = parse(&["--project", root]).unwrap();
        assert_eq!(defaults.socket, "agm");
        assert_eq!(defaults.port, 0);
        assert!(defaults.origin.is_none());
        assert!(defaults.codex.is_none());
        let exe = std::env::current_exe().unwrap();
        let exe = exe.to_str().unwrap();
        assert_eq!(
            parse(&["--project", root, "--codex", exe])
                .unwrap()
                .codex
                .as_deref(),
            Some(exe)
        );
        assert!(!defaults.defer_qr);
        assert!(!defaults.share_answer);
        assert!(parse(&["--project", root, "--share-answer"]).is_none());
        assert!(
            !parse(&["--project", root, "--codex", exe])
                .unwrap()
                .share_answer
        );
        assert!(
            parse(&["--project", root, "--codex", exe, "--share-answer"])
                .unwrap()
                .share_answer
        );
        assert!(parse(&[
            "--project",
            root,
            "--codex",
            exe,
            "--share-answer",
            "--share-answer"
        ])
        .is_none());
        let origin = "https://pc.red.ts.net";
        assert!(parse(&["--project", root, "--origin", origin])
            .unwrap()
            .origin
            .is_some());
        assert!(
            parse(&["--defer-qr", "--project", root, "--origin", origin])
                .unwrap()
                .defer_qr
        );
        for args in [
            &[][..],
            &["--project", "."],
            &["--project", root, "--host", "0.0.0.0"],
            &["--project", root, "--project", root],
            &["--project", root, "--codex", "codex"],
            &["--project", root, "--codex", root],
            &["--project", root, "--codex", exe, "--codex", exe],
            &["--project", root, "--socket", "../another"],
            &["--project", root, "--port", "65536"],
            &["--project", root, "--origin"],
            &["--project", root, "--origin", "http://pc.red.ts.net"],
            &["--project", root, "--origin", origin, "--origin", origin],
            &["--project", root, "--defer-qr"],
            &["--project", root, "--origin", origin, "--defer-qr", "1"],
            &["--project", root, "--origin", origin, "--defer-qr=true"],
            &[
                "--project",
                root,
                "--origin",
                origin,
                "--defer-qr",
                "--defer-qr",
            ],
            &["--project", root, "--socket", "--defer-qr"],
        ] {
            assert!(parse(args).is_none());
        }
    }

    #[test]
    fn one_invitation_per_process_and_permanent_cancellation() {
        let mut state = State::Waiting(None);
        assert!(state.active().is_none());
        assert!(!state.approve("invalid"));
        let deadline = state.invite().unwrap().secret_expires_at();
        assert!(state.invite().is_none());
        assert_eq!(state.active().unwrap().secret_expires_at(), deadline);
        state.revoke();
        assert!(state.invite().is_none());
        assert!(!state.active().unwrap().awaiting_pairing());

        let mut cancelled = State::Waiting(None);
        cancelled.revoke();
        cancelled.revoke();
        assert!(cancelled.invite().is_none());
        assert!(cancelled.active().is_none());
    }

    #[tokio::test]
    async fn exact_single_host_precedes_body_and_auth_on_every_route() {
        for route in [
            "POST /v1/pairings",
            "POST /v1/pairings/id/confirm",
            "GET /v1/capabilities",
            "GET /v1/snapshot",
            "DELETE /v1/devices/id",
        ] {
            for host in [
                "",
                "Host: \r\n",
                "Host: PC.red.ts.net\r\n",
                "Host: pc.red.ts.net:443\r\n",
                "Host: pc.red.ts.net.\r\n",
                "Host: localhost\r\n",
                "Host: pc.red.ts.net\r\nhOsT: pc.red.ts.net\r\n",
                "Host: localhost\r\nHost: pc.red.ts.net\r\n",
                "Host: pc.red.ts.net, localhost\r\n",
            ] {
                let raw = format!(
                    "{route} HTTP/1.1\r\n{host}Forwarded: host=pc.red.ts.net\r\nX-Forwarded-Host: pc.red.ts.net\r\nX-Request-Id: dest\r\nContent-Length: 16385\r\n\r\n"
                );
                let response =
                    exchange_at(&raw, Origin::parse("https://pc.red.ts.net".into())).await;
                assert!(response.starts_with("HTTP/1.1 403"), "{route} {host:?}");
                assert!(response.contains("cache-control: no-store"));
                assert!(response.contains("x-request-id: dest"));
            }
        }
        let raw = "POST /v1/pairings HTTP/1.1\r\nhoST: pc.red.ts.net\r\nX-Forwarded-Host: localhost\r\nContent-Length: 16385\r\n\r\n";
        let response = exchange_at(raw, Origin::parse("https://pc.red.ts.net".into())).await;
        assert!(response.starts_with("HTTP/1.1 413"));
    }

    async fn exchange(raw: &str) -> String {
        exchange_at(raw, None).await
    }

    async fn exchange_at(raw: &str, origin: Option<Origin>) -> String {
        let server = Arc::new(Server {
            state: Mutex::new(State::Active(Box::new(Protocol::new()))),
            source: tmux::Source::new("test".into(), "/tmp/unused"),
            origin,
            desktop: None,
        });
        exchange_with(raw, &server).await
    }

    async fn exchange_with(raw: &str, server: &Arc<Server>) -> String {
        let (mut client, stream) = duplex(64 * 1024);
        client.write_all(raw.as_bytes()).await.unwrap();
        server.clone().connection(stream).await;
        let mut response = String::new();
        client.read_to_string(&mut response).await.unwrap();
        response
    }

    fn waiting_server() -> Arc<Server> {
        Arc::new(Server {
            state: Mutex::new(State::Waiting(None)),
            source: tmux::Source::new("test".into(), "/tmp/unused"),
            origin: Origin::parse("https://pc.red.ts.net".into()),
            desktop: None,
        })
    }

    #[tokio::test]
    async fn waiting_and_cancelled_enforce_host_and_block_every_operation_before_body() {
        let server = waiting_server();
        for cancelled in [false, true] {
            if cancelled {
                server.state.lock().unwrap().revoke();
            }
            for route in [
                "POST /v1/pairings",
                "POST /v1/pairings/id/confirm",
                "GET /v1/capabilities",
                "GET /v1/snapshot",
                "DELETE /v1/devices/id",
                "POST /v1/invite",
            ] {
                for (host, status) in [("pc.red.ts.net:443", 403), ("pc.red.ts.net", 503)] {
                    let raw = format!(
                        "{route} HTTP/1.1\r\nHost: {host}\r\nX-Request-Id: prep\r\nContent-Length: 16385\r\n\r\n"
                    );
                    let response = exchange_with(&raw, &server).await;
                    assert!(response.starts_with(&format!("HTTP/1.1 {status}")));
                    assert!(response.contains("cache-control: no-store"));
                    assert!(response.contains("x-request-id: prep"));
                    assert!(response.contains(r#""request_id":"prep""#));
                    assert!(server.state.lock().unwrap().active().is_none());
                }
            }
        }
    }

    #[tokio::test]
    async fn deferred_connection_stays_closed_after_invite() {
        let server = waiting_server();
        let (mut client, stream) = duplex(4096);
        let connection = server.clone().connection(stream);
        let request = "GET /v1/capabilities HTTP/1.1\r\nHost: pc.red.ts.net\r\n";
        client.write_all(request.as_bytes()).await.unwrap();
        server.state.lock().unwrap().invite().unwrap();
        client.write_all(b"\r\n").await.unwrap();
        connection.await;
        let mut response = String::new();
        client.read_to_string(&mut response).await.unwrap();
        assert!(response.starts_with("HTTP/1.1 503"));
        let fresh = exchange_with(&format!("{request}\r\n"), &server).await;
        assert!(fresh.starts_with("HTTP/1.1 4"));
    }

    #[tokio::test]
    async fn oversized_bodies_are_rejected_before_authentication() {
        for body in [
            "Content-Length: 16385\r\n\r\n".to_string(),
            format!(
                "Transfer-Encoding: chunked\r\n\r\n4001\r\n{}\r\n0\r\n\r\n",
                "x".repeat(MAX_BODY + 1)
            ),
        ] {
            let response = exchange(&format!(
                "POST /v1/pairings HTTP/1.1\r\nHost: localhost\r\nX-Request-Id: oversize\r\n{body}"
            ))
            .await;
            assert!(response.starts_with("HTTP/1.1 413"));
            assert!(response.contains("cache-control: no-store"));
            assert!(response.contains("x-request-id: oversize"));
        }
    }

    #[tokio::test]
    async fn no_cors_or_request_reflection() {
        let response = exchange("OPTIONS /v1/private HTTP/1.1\r\nHost: localhost\r\nOrigin: https://example.org\r\nX-Request-Id: preflight\r\n\r\n").await;
        assert!(response.starts_with("HTTP/1.1 4"));
        assert!(!response.contains("access-control-"));
        assert!(!response.contains("private"));
        assert!(!response.contains("example.org"));
        assert!(response.contains("cache-control: no-store"));
    }

    #[tokio::test]
    async fn bounds_request_headers() {
        for headers in [
            "X-Test: 0\r\n".repeat(33),
            format!("X-Test: {}\r\n", "a".repeat(16384)),
        ] {
            let response = exchange(&format!(
                "GET /v1/snapshot HTTP/1.1\r\nHost: localhost\r\n{headers}\r\n"
            ))
            .await;
            assert!(response.starts_with("HTTP/1.1 431"));
        }
    }

    #[tokio::test]
    async fn incomplete_body_times_out() {
        let response =
            exchange("POST /v1/pairings HTTP/1.1\r\nHost: localhost\r\nContent-Length: 5\r\n\r\n{")
                .await;
        assert!(response.starts_with("HTTP/1.1 408"));
        assert!(response.contains("cache-control: no-store"));
    }
}
