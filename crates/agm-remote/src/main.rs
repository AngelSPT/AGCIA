//! S358. Servicio voluntario de WSL. Toda la autorización vive en este proceso.
mod protocol;
mod tmux;

use http::{Request, Response};
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::{
    body::{Body, Bytes, Incoming},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use protocol::{Decision, Protocol};
use std::{
    convert::Infallible,
    ffi::OsString,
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

const USAGE: &str = "agm-remote --project <ruta absoluta en WSL> [--port 0] [--socket agm]";
const READ_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_BODY: usize = 16 * 1024;
const MAX_CONNECTIONS: usize = 16;

struct Options {
    project: String,
    port: u16,
    socket: String,
}

fn options(mut args: impl Iterator<Item = OsString>) -> Option<Options> {
    let (mut project, mut port, mut socket) = (None, None, None);
    while let Some(key) = args.next() {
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
            "--socket" if socket.is_none() => {
                if value.is_empty()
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
    Some(Options {
        project: project?,
        port: port.unwrap_or(0),
        socket: socket.unwrap_or_else(|| "agm".into()),
    })
}

struct Server {
    protocol: Mutex<Protocol>,
    source: tmux::Source,
}

impl Server {
    async fn handle(&self, req: Request<Incoming>) -> Response<Vec<u8>> {
        let (parts, body) = req.into_parts();
        if body.size_hint().lower() > MAX_BODY as u64 {
            return protocol::error(&parts.headers, 413);
        }
        let data = match timeout(READ_TIMEOUT, Limited::new(body, MAX_BODY).collect()).await {
            Err(_) => return protocol::error(&parts.headers, 408),
            Ok(Err(e)) if e.is::<LengthLimitError>() => {
                return protocol::error(&parts.headers, 413)
            }
            Ok(Ok(data)) if data.trailers().is_none() => data.to_bytes().to_vec(),
            _ => return protocol::error(&parts.headers, 400),
        };
        let request = Request::from_parts(parts, data);
        let (decision, pending) = {
            let mut auth = self.protocol.lock().unwrap();
            let before = auth.pending();
            let decision = auth.handle(&request);
            let pending = auth.pending().filter(|p| Some(p) != before.as_ref());
            (decision, pending)
        };
        if let Some((id, fingerprint)) = pending {
            let _ = writeln!(io::stdout(), "pending={id} fingerprint={fingerprint}");
        }
        match decision {
            Decision::Reply(response) => response,
            Decision::Snapshot => {
                // Durante la espera puede revocarse por consola o por HTTP.
                let sessions = self.source.sessions().await;
                self.protocol.lock().unwrap().finish(&request, sessions)
            }
        }
    }

    async fn connection(&self, stream: impl AsyncRead + AsyncWrite + Unpin) {
        let service = service_fn(|req| async {
            let response = self.handle(req).await;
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
    let auth = Protocol::new();
    eprintln!("Comprueba la huella, el proyecto y el permiso read antes de aprobar.");
    eprintln!("Usa approve ID para aprobar, revoke para revocar y quit para salir.");
    writeln!(
        io::stdout(),
        "url=http://{}\nproject_id={}\nsecret={}",
        listener.local_addr()?,
        auth.project_id(),
        auth.secret()
    )?;
    let server = Arc::new(Server {
        protocol: Mutex::new(auth),
        source: tmux::Source::new(opts.socket, &opts.project),
    });
    let permits = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let mut commands = console();
    loop {
        tokio::select! {
            line = commands.recv() => {
                let Some(line) = line else { return Ok(()) };
                let message = {
                    let mut auth = server.protocol.lock().unwrap();
                    match line.trim() {
                        "quit" => return Ok(()),
                        "revoke" => {
                            auth.revoke();
                            "revoked"
                        }
                        s if s.strip_prefix("approve ").is_some_and(|id| auth.approve(id)) => "approved",
                        _ => "rejected",
                    }
                };
                writeln!(io::stdout(), "{message}")?;
            }
            incoming = listener.accept() => {
                let (stream, _) = incoming?;
                let Ok(permit) = permits.clone().try_acquire_owned() else { continue };
                let server = server.clone();
                tokio::spawn(async move {
                    let _permit = permit;
                    server.connection(stream).await;
                });
            }
        }
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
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
        for args in [
            &[][..],
            &["--project", "."],
            &["--project", root, "--host", "0.0.0.0"],
            &["--project", root, "--project", root],
            &["--project", root, "--socket", "../another"],
            &["--project", root, "--port", "65536"],
        ] {
            assert!(parse(args).is_none());
        }
    }

    async fn exchange(raw: &str) -> String {
        let server = Server {
            protocol: Mutex::new(Protocol::new()),
            source: tmux::Source::new("test".into(), "/tmp/unused"),
        };
        let (mut client, stream) = duplex(64 * 1024);
        client.write_all(raw.as_bytes()).await.unwrap();
        server.connection(stream).await;
        let mut response = String::new();
        client.read_to_string(&mut response).await.unwrap();
        response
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
