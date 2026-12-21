//! Own the profile's writer lock and route launches over authenticated loopback.

use agm_core::cli_open::OpenPath;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream};
use std::path::Path;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const LOCK: &str = "launch.lock";
const ENDPOINT: &str = "launch.endpoint";
const CLIENT_TIMEOUT: Duration = Duration::from_secs(5);
const SERVER_TIMEOUT: Duration = Duration::from_secs(1);
const MAX_REQUEST: usize = 1024 * 1024;
const ACK: u8 = 1;

pub enum Route {
    Primary(Primary),
    Forwarded,
}

pub struct Primary {
    _lock: File,
    stop: Arc<AtomicBool>,
    address: SocketAddr,
    listener: Option<JoinHandle<()>>,
}

impl Drop for Primary {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // Unblock accept; the server checks the stop flag before reading from this socket.
        let _ = TcpStream::connect_timeout(&self.address, SERVER_TIMEOUT);
        if let Some(listener) = self.listener.take() {
            let _ = listener.join();
        }
    }
}

/// Keep the primary guard until all profile writers have finished. The callback
/// should enqueue the request and promptly report whether it was accepted.
pub fn route(
    profile: &Path,
    request: &[OpenPath],
    deliver: impl Fn(Vec<OpenPath>) -> bool + Send + 'static,
) -> io::Result<Route> {
    fs::create_dir_all(profile)?;
    // Keep the same lock file across launches, so all contenders lock the same
    // file even when a previous process exited without cleaning up.
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(profile.join(LOCK))?;
    match lock.try_lock() {
        Ok(()) => start(profile, lock, deliver).map(Route::Primary),
        Err(TryLockError::WouldBlock) => {
            forward(profile, request)?;
            Ok(Route::Forwarded)
        }
        Err(TryLockError::Error(error)) => Err(error),
    }
}

#[derive(Clone, Copy)]
struct Endpoint {
    port: u16,
    pid: u32,
    // Each side proves knowledge of its own secret before it accepts traffic
    // from the peer. No paths are sent to a process that reused a stale port.
    client_secret: [u8; 16],
    server_secret: [u8; 16],
}

impl Endpoint {
    fn new(port: u16) -> io::Result<Self> {
        let mut endpoint = Self {
            port,
            pid: std::process::id(),
            client_secret: [0; 16],
            server_secret: [0; 16],
        };
        getrandom::fill(&mut endpoint.client_secret).map_err(io::Error::other)?;
        getrandom::fill(&mut endpoint.server_secret).map_err(io::Error::other)?;
        Ok(endpoint)
    }

    fn publish(&self, profile: &Path) -> io::Result<()> {
        // Atomic replacement keeps readers from seeing a partially written
        // endpoint. The temporary file is private on Unix and inherits the
        // Windows user's profile directory ACL on Windows.
        let mut file = tempfile::NamedTempFile::new_in(profile)?;
        file.write_all(&self.port.to_le_bytes())?;
        file.write_all(&self.pid.to_le_bytes())?;
        file.write_all(&self.client_secret)?;
        file.write_all(&self.server_secret)?;
        file.persist(profile.join(ENDPOINT))?;
        Ok(())
    }

    fn load(profile: &Path) -> io::Result<Self> {
        let mut file = File::open(profile.join(ENDPOINT))?;
        let mut port = [0; 2];
        let mut pid = [0; 4];
        let mut client_secret = [0; 16];
        let mut server_secret = [0; 16];
        file.read_exact(&mut port)?;
        file.read_exact(&mut pid)?;
        file.read_exact(&mut client_secret)?;
        file.read_exact(&mut server_secret)?;
        Ok(Self {
            port: u16::from_le_bytes(port),
            pid: u32::from_le_bytes(pid),
            client_secret,
            server_secret,
        })
    }

    fn address(self) -> SocketAddr {
        SocketAddrV4::new(Ipv4Addr::LOCALHOST, self.port).into()
    }
}

fn start(
    profile: &Path,
    lock: File,
    deliver: impl Fn(Vec<OpenPath>) -> bool + Send + 'static,
) -> io::Result<Primary> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let address = listener.local_addr()?;
    let endpoint = Endpoint::new(address.port())?;
    endpoint.publish(profile)?;
    let stop = Arc::new(AtomicBool::new(false));
    let listener_stop = stop.clone();
    let listener = thread::Builder::new()
        .name("agcia-launch".into())
        .spawn(move || {
            while !listener_stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((socket, _)) => {
                        if listener_stop.load(Ordering::Acquire) {
                            break;
                        }
                        let _ = receive(socket, endpoint, &deliver);
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        })?;
    Ok(Primary {
        _lock: lock,
        stop,
        address,
        listener: Some(listener),
    })
}

fn forward(profile: &Path, request: &[OpenPath]) -> io::Result<()> {
    let mut frame = vec![0; 4];
    serde_json::to_writer(&mut frame, request)?;
    let length = frame.len() - 4;
    if length > MAX_REQUEST {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "La solicitud de apertura es demasiado grande",
        ));
    }
    frame[..4].copy_from_slice(&(length as u32).to_le_bytes());

    let deadline = Instant::now() + CLIENT_TIMEOUT;
    let (mut connection, endpoint) = loop {
        // The first process can hold the lock while it publishes its endpoint.
        // Retry only before delivery, so a lost ACK cannot repeat an open.
        if let Ok(endpoint) = Endpoint::load(profile) {
            let timeout = remaining(deadline)?.min(Duration::from_millis(100));
            if let Ok(socket) = TcpStream::connect_timeout(&endpoint.address(), timeout) {
                let mut connection = Connection { socket, deadline };
                if authenticate(&mut connection, endpoint).is_ok() {
                    break (connection, endpoint);
                }
            }
        }
        thread::sleep(remaining(deadline)?.min(Duration::from_millis(15)));
    };

    allow_foreground(endpoint.pid);
    connection.write_all(&frame)?;
    let mut ack = [0];
    connection.read_exact(&mut ack)?;
    if ack == [ACK] {
        Ok(())
    } else {
        Err(io::Error::other(
            "La instancia de AGCIA no aceptó la solicitud de apertura",
        ))
    }
}

fn authenticate(connection: &mut Connection, endpoint: Endpoint) -> io::Result<()> {
    connection.write_all(&endpoint.client_secret)?;
    let mut secret = [0; 16];
    connection.read_exact(&mut secret)?;
    verify(secret, endpoint.server_secret)
}

fn receive(
    socket: TcpStream,
    endpoint: Endpoint,
    deliver: &impl Fn(Vec<OpenPath>) -> bool,
) -> io::Result<()> {
    let mut connection = Connection {
        socket,
        deadline: Instant::now() + SERVER_TIMEOUT,
    };
    let mut secret = [0; 16];
    connection.read_exact(&mut secret)?;
    verify(secret, endpoint.client_secret)?;
    connection.write_all(&endpoint.server_secret)?;
    let mut length = [0; 4];
    connection.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    if length > MAX_REQUEST {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut payload = vec![0; length];
    connection.read_exact(&mut payload)?;
    let request = serde_json::from_slice(&payload)?;
    let ack = if deliver(request) { ACK } else { 0 };
    connection.write_all(&[ack])
}

fn verify(actual: [u8; 16], expected: [u8; 16]) -> io::Result<()> {
    let difference = actual
        .iter()
        .zip(expected)
        .fold(0, |difference, (a, b)| difference | (a ^ b));
    if difference == 0 {
        Ok(())
    } else {
        Err(io::ErrorKind::PermissionDenied.into())
    }
}

/// Apply an absolute deadline to each handshake and frame, including partial I/O.
struct Connection {
    socket: TcpStream,
    deadline: Instant,
}

impl Read for Connection {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.socket
            .set_read_timeout(Some(remaining(self.deadline)?))?;
        self.socket.read(buffer)
    }
}

impl Write for Connection {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.socket
            .set_write_timeout(Some(remaining(self.deadline)?))?;
        self.socket.write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.socket.flush()
    }
}

fn remaining(deadline: Instant) -> io::Result<Duration> {
    match deadline.checked_duration_since(Instant::now()) {
        Some(duration) if !duration.is_zero() => Ok(duration),
        _ => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "La instancia de AGCIA no respondió a tiempo",
        )),
    }
}

fn allow_foreground(pid: u32) {
    #[cfg(windows)]
    {
        // The OS may refuse the grant if the caller itself cannot set foreground.
        // The receiver still handles the launch and requests window activation.
        if pid != 0 && pid != u32::MAX {
            let _ =
                unsafe { windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid) };
        }
    }
    #[cfg(not(windows))]
    let _ = pid;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{mpsc, Barrier};

    #[test]
    fn concurrent_launches_elect_one_writer_and_forward_each_request() {
        let profile = tempfile::tempdir().unwrap();
        let barrier = Barrier::new(8);
        let (sender, receiver) = mpsc::channel();
        thread::scope(|scope| {
            let launches: Vec<_> = (0..8)
                .map(|index| {
                    let barrier = &barrier;
                    let profile = profile.path();
                    let sender = sender.clone();
                    scope.spawn(move || {
                        let request = OpenPath::File {
                            path: format!(r"C:\Nuevo proyecto\{index} á.rs"),
                            parent: r"C:\Nuevo proyecto".into(),
                        };
                        barrier.wait();
                        let result = route(profile, std::slice::from_ref(&request), move |paths| {
                            sender.send(paths).is_ok()
                        });
                        (request, result.unwrap())
                    })
                })
                .collect();

            // Keep each returned guard alive until every client has finished.
            let results: Vec<_> = launches
                .into_iter()
                .map(|launch| launch.join().unwrap())
                .collect();
            assert_eq!(
                results
                    .iter()
                    .filter(|(_, route)| matches!(route, Route::Primary(_)))
                    .count(),
                1
            );
            let delivered: Vec<_> = receiver.try_iter().collect();
            assert_eq!(delivered.len(), 7);
            for (requested, route) in &results {
                assert_eq!(
                    delivered
                        .iter()
                        .any(|item| item == std::slice::from_ref(requested)),
                    matches!(route, Route::Forwarded)
                );
            }
        });
    }

    #[test]
    fn stale_endpoint_does_not_prevent_a_new_primary() {
        let profile = tempfile::tempdir().unwrap();
        fs::write(profile.path().join(ENDPOINT), b"stale from prior launch").unwrap();
        let Route::Primary(first) = route(profile.path(), &[], |_| true).unwrap() else {
            panic!("expected a primary");
        };
        let previous = Endpoint::load(profile.path()).unwrap();
        drop(first);

        let (sender, receiver) = mpsc::channel();
        let Route::Primary(_second) =
            route(profile.path(), &[], move |paths| sender.send(paths).is_ok()).unwrap()
        else {
            panic!("expected a new primary after stopping the first");
        };
        let current = Endpoint::load(profile.path()).unwrap();
        assert_ne!(previous.client_secret, current.client_secret);
        assert!(matches!(
            route(profile.path(), &[], |_| panic!("secondary became a writer")).unwrap(),
            Route::Forwarded
        ));
        assert_eq!(receiver.try_recv().unwrap(), Vec::<OpenPath>::new());
    }

    #[test]
    fn rejected_request_reports_failure_while_profile_remains_owned() {
        let profile = tempfile::tempdir().unwrap();
        let Route::Primary(_primary) = route(profile.path(), &[], |_| false).unwrap() else {
            panic!("expected a primary");
        };
        assert!(matches!(
            route(profile.path(), &[], |_| panic!("secondary became a writer")),
            Err(error) if error.kind() == io::ErrorKind::Other
        ));
    }

    #[test]
    fn client_must_authenticate_before_receiving_the_server_secret() {
        let profile = tempfile::tempdir().unwrap();
        let Route::Primary(_primary) = route(profile.path(), &[], |_| true).unwrap() else {
            panic!("expected a primary");
        };
        let mut endpoint = Endpoint::load(profile.path()).unwrap();
        let socket = TcpStream::connect(endpoint.address()).unwrap();
        let mut connection = Connection {
            socket,
            deadline: Instant::now() + SERVER_TIMEOUT,
        };
        endpoint.client_secret[0] ^= 1;
        assert!(
            matches!(authenticate(&mut connection, endpoint), Err(error) if error.kind() == io::ErrorKind::UnexpectedEof)
        );
    }
}
