//! Entrada privada del auxiliar WSL para una sesión iniciada por Desktop.
use super::{tmux, Origin, Server, State, MAX_CONNECTIONS, READ_TIMEOUT};
use crate::codex::Cancel;
use crate::protocol::CodexProfile;
use agm_proto::remote::{Activity, Control, Event, Start};
use std::{
    io::{self, BufRead, Read, Write},
    net::{IpAddr, Ipv4Addr},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, BufReader},
    net::TcpListener,
    sync::{mpsc, oneshot, Semaphore},
    task::JoinSet,
    time::{self, timeout},
};

const MAX_FRAME: u64 = 512 * 1024;
const MAX_PROXY_LINE: usize = 107;
const PIPE_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Clone, Copy)]
pub(super) enum End {
    Expired,
    Revoked,
    Failed,
}

impl End {
    fn event(self) -> Event {
        match self {
            Self::Expired => Event::Expired,
            Self::Revoked => Event::Revoked,
            Self::Failed => Event::Failed,
        }
    }
}

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

fn frame(input: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    match input.take(MAX_FRAME).read_until(b'\n', &mut line)? {
        0 => Ok(None),
        _ if line.ends_with(b"\n") => Ok(Some(line)),
        _ => Err(invalid()),
    }
}

fn input(cancel: Cancel) -> io::Result<mpsc::Receiver<io::Result<Vec<u8>>>> {
    let (tx, rx) = mpsc::channel(8);
    thread::Builder::new().spawn(move || {
        let mut stdin = io::stdin().lock();
        let mut first = true;
        loop {
            match frame(&mut stdin) {
                Ok(Some(line)) => {
                    let terminal = !first
                        && !matches!(
                            serde_json::from_slice(&line),
                            Ok(Control::Invite
                                | Control::Resume
                                | Control::Approve { .. }
                                | Control::WorkspaceValidate { .. }
                                | Control::WorkspaceReply { .. })
                        );
                    if tx.blocking_send(Ok(line)).is_err() || terminal {
                        break;
                    }
                    first = false;
                }
                Err(error) => {
                    let _ = tx.blocking_send(Err(error));
                    break;
                }
                _ => break,
            }
        }
        drop(tx);
        cancel.stop();
    })?;
    Ok(rx)
}

fn send(events: &mpsc::Sender<Event>, event: Event) -> io::Result<()> {
    events
        .try_send(event)
        .map_err(|_| io::ErrorKind::BrokenPipe.into())
}

fn write_events(mut events: mpsc::Receiver<Event>) -> io::Result<()> {
    let mut output = io::stdout().lock();
    while let Some(event) = events.blocking_recv() {
        let mut line = serde_json::to_vec(&event)?;
        line.push(b'\n');
        if line.len() as u64 > MAX_FRAME {
            return Err(invalid());
        }
        output.write_all(&line)?;
        output.flush()?;
    }
    Ok(())
}

pub(super) struct Proxy {
    pub(super) ips: Vec<IpAddr>,
    pub(super) port: u16,
}

impl Proxy {
    pub(super) async fn read<T: AsyncRead + AsyncWrite + Unpin>(
        &self,
        stream: T,
    ) -> Option<BufReader<T>> {
        let mut stream = BufReader::with_capacity(MAX_PROXY_LINE, stream);
        let mut header = Vec::with_capacity(MAX_PROXY_LINE);
        timeout(
            READ_TIMEOUT,
            (&mut stream)
                .take(MAX_PROXY_LINE as u64)
                .read_until(b'\n', &mut header),
        )
        .await
        .ok()?
        .ok()?;
        self.accepts(&header).then_some(stream)
    }

    fn accepts(&self, header: &[u8]) -> bool {
        let Some(line) = header
            .strip_suffix(b"\r\n")
            .and_then(|b| str::from_utf8(b).ok())
        else {
            return false;
        };
        let mut fields = line.split(' ');
        let port = |value: &str| -> Option<u16> {
            if value.starts_with('0') || !value.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            value.parse().ok()
        };
        let (
            Some("PROXY"),
            Some(family),
            Some(source),
            Some(destination),
            Some(src_port),
            Some(dst_port),
            None,
        ) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        )
        else {
            return false;
        };
        let (Ok(source), Ok(destination)) =
            (source.parse::<IpAddr>(), destination.parse::<IpAddr>())
        else {
            return false;
        };
        matches!(
            (family, source, destination),
            ("TCP4", IpAddr::V4(_), IpAddr::V4(_)) | ("TCP6", IpAddr::V6(_), IpAddr::V6(_))
        ) && self.ips.contains(&source)
            && port(src_port).is_some()
            && port(dst_port) == Some(self.port)
    }
}

pub(super) struct Session {
    remember: Option<(String, String)>,
    pub(super) proxy: Proxy,
    events: mpsc::Sender<Event>,
    terminal: mpsc::Sender<End>,
    activity: Mutex<Vec<(Activity, Instant)>>,
}

impl Session {
    pub(super) fn emit(&self, event: Event) -> io::Result<()> {
        send(&self.events, event)
    }

    pub(super) fn end(&self, end: End) {
        let _ = self.terminal.try_send(end);
    }

    pub(super) fn activity(&self, action: Option<Activity>) {
        let Some(action) = action else { return };
        let mut recent = self.activity.lock().unwrap();
        let now = Instant::now();
        recent.retain(|(_, time)| now.duration_since(*time) < Duration::from_secs(1));
        if recent.iter().any(|(previous, _)| *previous == action) {
            return;
        }
        recent.push((action, now));
        let _ = self.emit(Event::Activity { action });
    }
}

pub(super) fn tailscale_ip(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(addr) => {
            let [first, second, ..] = addr.octets();
            first == 100 && (64..=127).contains(&second)
        }
        IpAddr::V6(addr) => addr.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

fn configuration(start: Start, cancel: Cancel) -> io::Result<(Origin, Vec<IpAddr>, State)> {
    let origin = Origin::parse(start.origin).ok_or_else(invalid)?;
    let project = Path::new(&start.project);
    if !project.is_absolute()
        || start.remember_peer.as_ref().is_some_and(|id| {
            !start.submit || id.is_empty() || id.len() > 256 || id.chars().any(char::is_control)
        })
        || (start.share_answer && !start.submit)
        || !project.is_dir()
        || !matches!(start.ips.len(), 1 | 2)
        || !start.ips.iter().all(tailscale_ip)
        || (start.ips.len() == 2 && start.ips[0].is_ipv4() == start.ips[1].is_ipv4())
    {
        return Err(invalid());
    }
    let profile = if start.submit || start.decide {
        let binary = std::env::var_os("HOME")
            .map(PathBuf::from)
            .ok_or_else(invalid)?
            .join(".local/bin/codex");
        if !binary.is_absolute() || !binary.is_file() {
            return Err(invalid());
        }
        Some(CodexProfile {
            binary: binary
                .into_os_string()
                .into_string()
                .map_err(|_| invalid())?,
            project: project
                .canonicalize()?
                .into_os_string()
                .into_string()
                .map_err(|_| invalid())?,
            submit: start.submit,
            decide: start.decide,
            share_answer: start.share_answer,
            cancel: Some(cancel),
        })
    } else {
        None
    };
    Ok((origin, start.ips, State::Waiting(profile)))
}

fn control(server: &Server, command: Control) -> io::Result<Option<End>> {
    let mut state = server.state.lock().unwrap();
    let desktop = server.desktop.as_ref().expect("modo Desktop");
    match command {
        Control::Revoke => {
            if let Some(auth) = state.active() {
                auth.forget().map_err(|_| invalid())?;
            }
            return Ok(Some(End::Revoked));
        }
        Control::WorkspaceValidate { .. } | Control::WorkspaceReply { .. } => return Err(invalid()),
        Control::Stop => unreachable!("gestionado en el bucle de servicio"),
        Control::Invite | Control::Resume => {
            if let Some(auth) = state.invite() {
                if let Some((origin, peer)) = &desktop.remember {
                    auth.allow_remember(origin, peer).map_err(|_| invalid())?;
                }
                if matches!(command, Control::Resume) {
                    auth.restore_trust().map_err(|_| invalid())?;
                    desktop.emit(auth.remembered().ok_or_else(invalid)?)?;
                    return Ok(None);
                }
                let origin = server.origin.as_ref().expect("origen Desktop");
                desktop.emit(origin.event(auth)?)?;
            } else {
                desktop.activity(Some(Activity::Rejected));
            }
        }
        Control::Approve { id } => {
            if state.approve(&id) {
                desktop.emit(Event::Approved)?;
            } else {
                desktop.activity(Some(Activity::Rejected));
            }
        }
    }
    Ok(None)
}

async fn serve(
    events: &mpsc::Sender<Event>,
    mut commands: mpsc::Receiver<io::Result<Vec<u8>>>,
    cancel: Cancel,
) -> io::Result<Option<End>> {
    let Some(line) = timeout(Duration::from_secs(10), commands.recv()).await? else {
        return Ok(None);
    };
    let start: Start = serde_json::from_slice(&line?)?;
    if start.workspace.is_some() {
        #[cfg(target_os = "linux")]
        return crate::workspace::serve(start, events, &mut commands).await;
        #[cfg(not(target_os = "linux"))]
        return Err(invalid());
    }
    let remember = start
        .remember_peer
        .clone()
        .map(|peer| (start.origin.clone(), peer));
    let source = tmux::Source::new("agm".into(), &start.project);
    let (origin, ips, state) = configuration(start, cancel)?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let port = listener.local_addr()?.port();
    let (terminal, mut ended) = mpsc::channel(1);
    let server = Arc::new(Server {
        state: Mutex::new(state),
        source,
        origin: Some(origin),
        desktop: Some(Session {
            remember,
            proxy: Proxy { ips, port },
            events: events.clone(),
            terminal,
            activity: Mutex::default(),
        }),
    });
    send(events, Event::Ready { port })?;
    let permits = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let mut connections = JoinSet::new();
    let mut check = time::interval(Duration::from_millis(250));
    check.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
    let interrupt = tokio::signal::ctrl_c();
    tokio::pin!(interrupt);
    let result = loop {
        let active = server.state.lock().unwrap().active().is_some();
        tokio::select! {
            biased;
            _ = events.closed() => break Err(io::ErrorKind::BrokenPipe.into()),
            result = &mut interrupt => break result.map(|()| None),
            line = commands.recv() => {
                let Some(line) = line else { break Ok(None) };
                let command = match line.and_then(|line| Ok(serde_json::from_slice(&line)?)) {
                    Ok(Control::Stop) => break Ok(None),
                    Ok(command) => command,
                    Err(error) => break Err(error),
                };
                match control(&server, command) {
                    Ok(None) => (),
                    result => break result,
                }
            }
            end = ended.recv() => break Ok(end),
            _ = check.tick(), if active => {
                let mut state = server.state.lock().unwrap();
                if let Some(auth) = state.active() {
                    let linked = auth.linked();
                    auth.expire_actions();
                    if auth.expired() {
                        break Ok(Some(End::Expired));
                    }
                    if linked && !auth.linked() {
                        send(events,Event::Dormant)?;
                    }
                    if auth.provider_disconnected() {
                        break Ok(Some(End::Failed));
                    }
                }
            }
            _ = connections.join_next(), if !connections.is_empty() => (),
            incoming = listener.accept() => {
                let (stream, _) = match incoming {
                    Ok(incoming) => incoming,
                    Err(error) => break Err(error),
                };
                if let Ok(permit) = permits.clone().try_acquire_owned() {
                    let connection = server.clone().connection(stream);
                    connections.spawn(async move {
                        let _permit = permit;
                        connection.await;
                    });
                }
            }
        }
    };
    drop(listener);
    *server.state.lock().unwrap() = State::Cancelled;
    connections.shutdown().await;
    result
}

/// Atiende una sesión de Desktop por stdin/stdout con el contrato JSONL privado.
#[tokio::main(flavor = "current_thread")]
pub async fn desktop() -> ExitCode {
    let (events, rx) = mpsc::channel(16);
    let (done, written) = oneshot::channel();
    let cancel = Cancel::default();
    let writer_cancel = cancel.clone();
    if thread::Builder::new()
        .spawn(move || {
            let result = write_events(rx);
            writer_cancel.stop();
            let _ = done.send(result);
        })
        .is_err()
    {
        return ExitCode::FAILURE;
    }
    let outcome = match input(cancel.clone()) {
        Ok(commands) => serve(&events, commands, cancel).await,
        Err(error) => Err(error),
    };
    let end = outcome.unwrap_or(Some(End::Failed));
    let success =
        end.is_none_or(|end| send(&events, end.event()).is_ok() && !matches!(end, End::Failed));
    drop(events);
    let drained = matches!(timeout(PIPE_TIMEOUT, written).await, Ok(Ok(Ok(()))));
    if success && drained {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{duplex, AsyncWriteExt};

    fn proxy() -> Proxy {
        Proxy {
            ips: vec![
                "100.64.10.20".parse().unwrap(),
                "fd7a:115c:a1e0::5".parse().unwrap(),
            ],
            port: 48123,
        }
    }

    #[test]
    fn proxy_requires_exact_source_port_family_and_framing() {
        let proxy = proxy();
        for line in [
            "PROXY TCP4 100.64.10.20 100.64.1.2 49123 48123\r\n",
            "PROXY TCP6 fd7a:115c:a1e0::5 ::1 49123 48123\r\n",
        ] {
            assert!(proxy.accepts(line.as_bytes()));
        }
        for line in [
            "PROXY UNKNOWN\r\n",
            "PROXY TCP4 100.64.10.21 127.0.0.1 49123 48123\r\n",
            "PROXY TCP4 100.64.10.20 ::1 49123 48123\r\n",
            "PROXY TCP4 fd7a:115c:a1e0::5 ::1 49123 48123\r\n",
            "PROXY TCP4 100.64.10.20 127.0.0.1 49123 48124\r\n",
            "PROXY TCP4 100.64.10.20 127.0.0.1 0 48123\r\n",
            "PROXY TCP4 100.64.10.20 127.0.0.1 49123 048123\r\n",
            "PROXY TCP4 100.64.10.20 127.0.0.1 49123 +48123\r\n",
            "PROXY TCP4  100.64.10.20 127.0.0.1 49123 48123\r\n",
            "PROXY TCP4 100.64.10.20 127.0.0.1 49123 48123\n",
            "PROXY TCP4 100.64.10.20 127.0.0.1 49123 48123 \r\n",
            "PROXY TCP4 100.64.10.20 127.0.0.1 49123 48123\r",
        ] {
            assert!(!proxy.accepts(line.as_bytes()), "{line:?}");
        }
    }

    #[tokio::test]
    async fn proxy_limits_the_prefix_without_consuming_http_bytes() {
        let proxy = proxy();
        let (mut client, stream) = duplex(512);
        let request = b"GET /v1/capabilities HTTP/1.1\r\nHost: pc.red.ts.net\r\n\r\n";
        let header = b"PROXY TCP4 100.64.10.20 127.0.0.1 49123 48123\r\n";
        let (written, stream) = tokio::join!(
            async {
                client.write_all(&header[..15]).await.unwrap();
                tokio::task::yield_now().await;
                client
                    .write_all(&[&header[15..], request].concat())
                    .await
                    .unwrap();
                client.shutdown().await
            },
            proxy.read(stream),
        );
        written.unwrap();
        let mut received = Vec::new();
        stream.unwrap().read_to_end(&mut received).await.unwrap();
        assert_eq!(received, request);

        let (mut client, stream) = duplex(512);
        client.write_all(&[b'a'; MAX_PROXY_LINE]).await.unwrap();
        assert!(proxy.read(stream).await.is_none());
    }

    #[tokio::test]
    async fn preflight_requires_proxy_then_exact_host_and_never_invites() {
        let (events, mut rx) = mpsc::channel(8);
        let (terminal, _) = mpsc::channel(1);
        let server = Arc::new(Server {
            state: Mutex::new(State::Waiting(None)),
            source: tmux::Source::new("test".into(), "/tmp/unused"),
            origin: Origin::parse("https://pc.red.ts.net".into()),
            desktop: Some(Session {
                remember: None,
                proxy: proxy(),
                events,
                terminal,
                activity: Mutex::default(),
            }),
        });
        let proxy_line = "PROXY TCP4 100.64.10.20 127.0.0.1 1234 48123\r\n";
        for (prefix, host, status) in [
            (proxy_line.to_owned(), "pc.red.ts.net", "503"),
            (proxy_line.to_owned(), "pc.red.ts.net:443", "403"),
            (proxy_line.repeat(2), "pc.red.ts.net", "400"),
            (String::new(), "pc.red.ts.net", ""),
            (proxy_line.replace("10.20", "10.21"), "pc.red.ts.net", ""),
        ] {
            let (mut client, stream) = duplex(512);
            client
                .write_all(
                    format!("{prefix}GET /v1/capabilities HTTP/1.1\r\nHost: {host}\r\n\r\n")
                        .as_bytes(),
                )
                .await
                .unwrap();
            server.clone().connection(stream).await;
            let mut raw = String::new();
            client.read_to_string(&mut raw).await.unwrap();
            if status.is_empty() {
                assert!(raw.is_empty());
            } else {
                assert!(raw.starts_with(&format!("HTTP/1.1 {status}")));
            }
        }
        assert!(rx.try_recv().is_err());
        assert!(server.state.lock().unwrap().active().is_none());
    }

    #[test]
    fn start_validates_project_origin_and_tailscale_ips_without_needing_codex_for_read() {
        let make = |project: &str, origin: &str, ips: &[&str]| Start {
            project: project.to_owned(),
            origin: origin.to_owned(),
            ips: ips.iter().map(|ip| ip.parse().unwrap()).collect(),
            submit: false,
            decide: false,
            share_answer: false,
            remember_peer: None,
            workspace: None,
        };
        let project = env!("CARGO_MANIFEST_DIR");
        let origin = "https://pc.red.ts.net";
        let v4 = ["100.64.10.20"];
        assert!(matches!(
            configuration(make(project, origin, &v4), Cancel::default()),
            Ok((_, _, State::Waiting(None)))
        ));
        assert!(configuration(
            make(project, origin, &[v4[0], "fd7a:115c:a1e0::5"]),
            Cancel::default()
        )
        .is_ok());
        for start in [
            make(".", origin, &v4),
            make(project, "http://pc.red.ts.net", &v4),
            make(project, origin, &[]),
            make(project, origin, &["127.0.0.1"]),
            make(project, origin, &["fd7a:115c:a1e1::1"]),
            make(project, origin, &[v4[0], v4[0]]),
            make(project, origin, &[v4[0], "100.64.10.21"]),
        ] {
            assert!(configuration(start, Cancel::default()).is_err());
        }
    }

    #[test]
    fn private_channel_requires_complete_bounded_frames() {
        let control = b"{\"cmd\":\"stop\"}\n";
        let mut lines = [control.as_slice(), control].concat();
        let mut stream = lines.as_slice();
        assert_eq!(
            frame(&mut stream).unwrap().as_deref(),
            Some(control.as_slice())
        );
        assert_eq!(
            frame(&mut stream).unwrap().as_deref(),
            Some(control.as_slice())
        );
        assert!(frame(&mut stream).unwrap().is_none());
        assert!(frame(&mut &control[..control.len() - 1]).is_err());
        lines.resize(MAX_FRAME as usize, b'x');
        assert!(frame(&mut &lines[control.len() * 2..]).is_err());
        lines.fill(b'x');
        lines.push(b'\n');
        assert!(frame(&mut lines.as_slice()).is_err());
    }
}
