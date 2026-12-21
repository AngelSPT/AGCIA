//! Story 26: receptor de hooks de Claude (dentro de `agm-helper --stdio`) y cliente `agm-helper hook <evento>`.
//!
//! Recorrido (architecture §8.2): `claude` -> `agm-helper hook <evento>` (JSON por stdin) -> socket Unix
//! `$XDG_RUNTIME_DIR/agm/hook.sock` (0600, dir 0700) -> el helper asigna `seq` y emite `0x88 HookEvent` -> la app.
//! Solo `PermissionRequest` espera `0x09 HookDecision{seq}` (55 s). Sin socket o app cerrada, el cliente sale 0 al instante.
//!
//! Protocolo hook<->helper (interno, mismo marco de 9 bytes que agm-proto): el cliente envía UNA trama
//! `HOOK_EVENT` con payload `<evento>\n<json crudo de stdin>`; para `PermissionRequest` deja el socket abierto y lee
//! una trama `HOOK_DECISION`. El helper puede cerrar el socket sin decisión (petición resuelta en el terminal).
use agm_proto::*;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Espera máxima del cliente por la decisión (el `timeout` de settings.json es 60 s).
pub const WAIT_MS: u64 = 55_000;
const MAX_CONNS: usize = 64;
const MAX_PENDING: usize = 256;

fn uid() -> u32 {
    std::fs::metadata("/proc/self")
        .map(|m| m.uid())
        .unwrap_or(0)
}

/// Directorio de runtime: `$XDG_RUNTIME_DIR` o, si falta, `/tmp/agm-run-<uid>`.
fn runtime_dir() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(d) if !d.is_empty() && std::path::Path::new(&d).is_absolute() => PathBuf::from(d),
        _ => PathBuf::from(format!("/tmp/agm-run-{}", uid())),
    }
}
pub fn sock_dir() -> PathBuf {
    runtime_dir().join("agm")
}
pub fn sock_path() -> PathBuf {
    sock_dir().join("hook.sock")
}

/// Salida de eventos hacia la app (en el helper: trama `0x88` por stdout; en los tests: un canal).
pub type Emit = Arc<dyn Fn(&HookEvent) + Send + Sync>;

pub enum Start {
    Active(Receiver),
    /// Otro helper ya es el receptor de este socket (S34): esta instancia no recibe hooks.
    Busy,
    Failed(String),
}

pub struct Receiver {
    state: Arc<State>,
    _lock: std::fs::File,
}

#[derive(Default)]
struct State {
    seq: AtomicU64,
    conns: AtomicUsize,
    pending: Mutex<HashMap<u64, Pending>>,
}
struct Pending {
    session: String,
    key: Option<String>,
    stream: UnixStream,
}

impl State {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<u64, Pending>> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Quita pendientes ya resueltos por otro camino (p. ej. el usuario respondió en el TUI): el hook no se cancela
    /// al responder allí, así que se limpia por eventos posteriores de la misma sesión y se cierra su socket.
    fn resolve(&self, event: &str, raw: &serde_json::Value) {
        let session = raw.get("session_id").and_then(|s| s.as_str()).unwrap_or("");
        let key = correlation_key(raw);
        let by_key = matches!(event, "PostToolUse" | "PostToolUseFailure" | "PreToolUse");
        let whole = matches!(
            event,
            "Stop" | "StopFailure" | "SessionEnd" | "SessionStart" | "UserPromptSubmit"
        );
        if !(by_key || whole) || session.is_empty() {
            return;
        }
        let mut g = self.lock();
        let seqs: Vec<u64> = g
            .iter()
            .filter(|(_, p)| p.session == session && (whole || (key.is_some() && p.key == key)))
            .map(|(s, _)| *s)
            .collect();
        for s in seqs {
            if let Some(p) = g.remove(&s) {
                let _ = p.stream.shutdown(std::net::Shutdown::Both);
            }
        }
    }
}

impl Receiver {
    pub fn start(out: Emit) -> Start {
        let dir = sock_dir();
        if let Err(e) = ensure_dir(&dir) {
            return Start::Failed(e);
        }
        // Un único receptor por socket: flock sobre un fichero hermano (se libera si el proceso muere).
        let lock = match std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(dir.join("hook.lock"))
        {
            Ok(f) => f,
            Err(e) => return Start::Failed(format!("no se pudo abrir hook.lock: {e}")),
        };
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Start::Busy,
            Err(std::fs::TryLockError::Error(e)) => {
                return Start::Failed(format!("hook.lock: {e}"))
            }
        }
        let path = sock_path();
        let _ = std::fs::remove_file(&path); // obsoleto: somos el dueño del lock
        let listener = match UnixListener::bind(&path) {
            Ok(l) => l,
            Err(e) => return Start::Failed(format!("no se pudo crear {}: {e}", path.display())),
        };
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        let state = Arc::new(State::default());
        let st = state.clone();
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                let Ok(conn) = conn else { continue };
                if st.conns.fetch_add(1, Ordering::SeqCst) >= MAX_CONNS {
                    st.conns.fetch_sub(1, Ordering::SeqCst);
                    continue; // sobrecarga: el cliente verá EOF y saldrá 0
                }
                let (st2, out2) = (st.clone(), out.clone());
                std::thread::spawn(move || {
                    handle(conn, &st2, &out2);
                    st2.conns.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        Start::Active(Receiver { state, _lock: lock })
    }

    /// Entrega la decisión de la app. `false` si ya no hay petición con ese `seq` (el hook salió, expiró o fue resuelta
    /// en el terminal): una decisión tardía no tiene efecto.
    pub fn deliver(&self, d: &HookDecision) -> bool {
        let Some(p) = self.state.lock().remove(&d.seq) else {
            return false;
        };
        let mut s = p.stream;
        let _ = s.set_write_timeout(Some(Duration::from_secs(2)));
        let ok = Frame::json(HOOK_DECISION, 0, d).write_to(&mut s).is_ok();
        let _ = s.shutdown(std::net::Shutdown::Both);
        ok
    }

    #[cfg(test)]
    pub fn pending_len(&self) -> usize {
        self.state.lock().len()
    }

    /// Borra el socket al salir (solo si sigue siendo el nuestro: el lock lo garantiza mientras vivimos).
    pub fn cleanup(&self) {
        let _ = std::fs::remove_file(sock_path());
    }
}

fn ensure_dir(dir: &std::path::Path) -> Result<(), String> {
    // Con XDG_RUNTIME_DIR el padre es del sistema (`/run/user/<uid>`); en el fallback `/tmp/agm-run-<uid>` (nombre
    // predecible en un /tmp compartido) hay que validar el padre (S26-D2).
    ensure_dir_with(
        dir,
        std::env::var_os("XDG_RUNTIME_DIR")
            .is_none_or(|d| d.is_empty() || !std::path::Path::new(&d).is_absolute()),
        uid(),
    )
}

/// Directorio real (no symlink), del uid indicado y sin bits de grupo/otros.
fn check_private_dir(d: &std::path::Path, my_uid: u32) -> Result<(), String> {
    let m = std::fs::symlink_metadata(d).map_err(|e| format!("{}: {e}", d.display()))?;
    if !m.is_dir() || m.uid() != my_uid {
        return Err(format!(
            "{} no es un directorio propio (symlink, otro dueño o no es directorio)",
            d.display()
        ));
    }
    if m.permissions().mode() & 0o077 != 0 {
        return Err(format!(
            "{} tiene permisos demasiado abiertos (se exige sin bits 077)",
            d.display()
        ));
    }
    Ok(())
}

fn ensure_dir_with(dir: &std::path::Path, strict_parent: bool, my_uid: u32) -> Result<(), String> {
    if let Some(parent) = dir.parent() {
        if strict_parent {
            if std::fs::symlink_metadata(parent).is_err() {
                std::fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(parent)
                    .map_err(|e| format!("{}: {e}", parent.display()))?;
            }
            check_private_dir(parent, my_uid)?;
        } else if !parent.exists() {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(parent)
                .map_err(|e| format!("{}: {e}", parent.display()))?;
        }
    }
    if let Err(e) = std::fs::DirBuilder::new().mode(0o700).create(dir) {
        if e.kind() != std::io::ErrorKind::AlreadyExists {
            return Err(format!("{}: {e}", dir.display()));
        }
    }
    let m = std::fs::symlink_metadata(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if !m.is_dir() || m.uid() != my_uid {
        return Err(format!("{} no es un directorio propio", dir.display()));
    }
    if m.permissions().mode() & 0o077 != 0 {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    Ok(())
}

/// Cliente: el socket debe ser un socket (no symlink) del mismo usuario y vivir en un directorio propio; si no, no se
/// envía nada (un tercero podría haber suplantado el receptor y recibir prompts/comandos o contestar `allow`).
fn socket_trusted(sock: &std::path::Path, my_uid: u32) -> bool {
    use std::os::unix::fs::FileTypeExt;
    let Ok(m) = std::fs::symlink_metadata(sock) else {
        return false;
    };
    if !m.file_type().is_socket() || m.uid() != my_uid {
        return false;
    }
    match sock.parent() {
        Some(d) => std::fs::symlink_metadata(d).is_ok_and(|dm| {
            dm.is_dir() && dm.uid() == my_uid && dm.permissions().mode() & 0o022 == 0
        }),
        None => false,
    }
}

/// SO_PEERCRED identifica al cliente del socket. El PID declarado dentro del JSON nunca es evidencia.
fn hook_peer(conn: &UnixStream) -> Option<u32> {
    use std::os::fd::AsRawFd;
    let mut peer = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = std::mem::size_of_val(&peer) as libc::socklen_t;
    // SAFETY: conn vive durante la llamada y peer tiene espacio para la estructura ucred completa.
    let rc = unsafe {
        libc::getsockopt(
            conn.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            std::ptr::addr_of_mut!(peer).cast(),
            &mut len,
        )
    };
    (rc == 0 && len as usize == std::mem::size_of_val(&peer) && peer.uid == uid() && peer.pid > 1)
        .then_some(peer.pid as u32)
}

/// `comm` puede contener espacios y paréntesis. Después del último ')' vienen estado y PPID.
fn live_parent(process: &std::path::Path) -> Option<u32> {
    let stat = std::fs::read_to_string(process.join("stat")).ok()?;
    let mut fields = stat.rsplit_once(')')?.1.split_ascii_whitespace();
    if !matches!(fields.next()?, "R" | "S") {
        return None;
    }
    fields.next()?.parse().ok()
}

fn codex_parent(proc_dir: &std::path::Path, peer: u32, cwd: &str) -> Option<u32> {
    let child = proc_dir.join(peer.to_string());
    let hook = std::fs::metadata(child.join("exe")).ok()?;
    let this = std::fs::metadata(proc_dir.join("self/exe")).ok()?;
    if (hook.dev(), hook.ino()) != (this.dev(), this.ino()) {
        return None;
    }
    let pid = live_parent(&child).filter(|pid| *pid > 1)?;
    let parent = proc_dir.join(pid.to_string());
    let exe = std::fs::read_link(parent.join("exe")).ok()?;
    if !matches!(exe.file_name()?.to_str()?, "codex" | "codex-cli")
        || std::fs::metadata(&parent).ok()?.uid() != uid()
        || std::fs::read_link(parent.join("cwd")).ok()? != std::path::Path::new(cwd)
    {
        return None;
    }
    live_parent(&parent)?;
    // Si Codex terminó durante la comprobación, el sistema habrá reasignado al hijo.
    (live_parent(&child)? == pid).then_some(pid)
}

fn handle(mut conn: UnixStream, st: &State, emit: &Emit) {
    let _ = conn.set_read_timeout(Some(Duration::from_secs(5)));
    let Ok(Some(f)) = Frame::read_from(&mut conn) else {
        return;
    };
    if f.ty != HOOK_EVENT {
        return;
    }
    let Some(nl) = f.payload.iter().position(|b| *b == b'\n') else {
        return;
    };
    let head = String::from_utf8_lossy(&f.payload[..nl]).into_owned();
    let (event, agent) = match head.split_once('\t') {
        Some((e, a)) if !a.is_empty() => (e.to_string(), Some(a.to_string())),
        _ => (head, None),
    };
    let Ok(raw) = serde_json::from_slice::<serde_json::Value>(&f.payload[nl + 1..]) else {
        eprintln!("agm-helper: hook {event}: stdin no es JSON; descartado");
        return;
    };
    let text = |k: &str| {
        raw.get(k)
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let text_in = |obj: Option<&serde_json::Value>, k: &str| {
        obj.and_then(|v| v.get(k))
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let props = raw.get("properties");
    let props_info = props.and_then(|p| p.get("info"));
    let session_id = text("session_id")
        .or_else(|| text("sessionID"))
        .or_else(|| text_in(props, "sessionID"))
        .or_else(|| text_in(props_info, "id"))
        .or_else(|| text("conversationId"))
        .or_else(|| text("thread-id"))
        .or_else(|| text("thread_id"))
        .or_else(|| text("session-id"))
        .unwrap_or_default();
    let cwd = text("cwd")
        .or_else(|| text("directory"))
        .or_else(|| text_in(props, "directory"))
        .or_else(|| text("workdir"))
        .or_else(|| {
            raw.get("workspacePaths")
                .and_then(|w| w.as_array())
                .and_then(|a| a.first())
                .and_then(|v| v.as_str())
                .map(str::to_string)
        })
        .unwrap_or_default();
    let transcript = text("transcript_path")
        .or_else(|| text("transcriptPath"))
        .or_else(|| text("transcript-path"));
    let is_claude = agent.as_deref().is_none_or(|a| a == "claude");
    if is_claude {
        st.resolve(&event, &raw);
    }
    let codex_pid = if agent.as_deref() == Some("codex")
        && event == "notify"
        && codex_destination_matches(&raw, &session_id, &cwd)
    {
        hook_peer(&conn).and_then(|peer| codex_parent(std::path::Path::new("/proc"), peer, &cwd))
    } else {
        None
    };
    let seq = st.seq.fetch_add(1, Ordering::SeqCst) + 1;
    let ev = HookEvent {
        codex_pid,
        seq,
        event: event.clone(),
        session_id,
        cwd,
        transcript,
        agent,
        raw: raw.clone(),
    };
    let wait = is_claude && event == "PermissionRequest";
    if wait {
        let Ok(clone) = conn.try_clone() else { return };
        let mut g = st.lock();
        if g.len() >= MAX_PENDING {
            return;
        }
        // Registrado ANTES de emitir: una decisión inmediata de la app ya encuentra la petición.
        g.insert(
            seq,
            Pending {
                session: ev.session_id.clone(),
                key: correlation_key(&raw),
                stream: clone,
            },
        );
    }
    emit(&ev);
    if !wait {
        return;
    }
    // Espera a que el cliente se vaya (EOF: salió, expiró o `claude` lo mató), o a que `deliver`/`resolve` cierren el
    // socket. Con cualquier final la petición se borra: nada queda colgado aunque el hook siga vivo tras responder en el TUI.
    let _ = conn.set_read_timeout(Some(Duration::from_millis(WAIT_MS + 2_000)));
    let mut b = [0u8; 1];
    let _ = conn.read(&mut b);
    st.lock().remove(&seq);
}

/// Analiza los argumentos de `agm-helper hook [--agent <id>] [<evento>] [<json>]`.
/// Codex `notify` pasa el JSON como último argumento CLI en lugar de stdin: se detecta si empieza por `{`.
fn parse_client_args<'a>(
    args: &'a [String],
) -> (Option<&'a str>, Option<&'a str>, Option<&'a str>) {
    let mut agent: Option<&'a str> = None;
    let mut event: Option<&'a str> = None;
    let mut json_arg: Option<&'a str> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--agent" => {
                if let Some(a) = args.get(i + 1) {
                    agent = Some(a.as_str());
                    i += 2;
                    continue;
                }
                i += 1;
            }
            s if s.starts_with("--agent=") => {
                agent = s.strip_prefix("--agent=");
                i += 1;
            }
            s if s.trim_start().starts_with('{') => {
                if json_arg.is_none() {
                    json_arg = Some(s);
                }
                i += 1;
            }
            s => {
                if event.is_none() {
                    event = Some(s);
                }
                i += 1;
            }
        }
    }
    if event.is_none() && json_arg.is_some() {
        event = Some("notify");
    }
    (agent, event, json_arg)
}

/// Cliente: `agm-helper hook [--agent <id>] <evento> [<json>]`. Nunca falla hacia el agente: cualquier problema sale 0.
/// Para Antigravity (`--agent antigravity`) y OpenCode (`--agent opencode`), siempre escribe `{}\n` en stdout
/// para que el agente continúe sin bloquearse aunque AGCIA esté cerrada.
pub fn run_client_args(args: &[String]) -> ! {
    let (agent, event, json_arg) = parse_client_args(args);
    let outputs_empty_json = matches!(agent, Some("antigravity" | "opencode"));
    let finish = || -> ! {
        if outputs_empty_json {
            let mut so = std::io::stdout().lock();
            let _ = so.write_all(b"{}\n");
            let _ = so.flush();
        }
        std::process::exit(0)
    };
    let valid_agent = |s: &str| {
        !s.is_empty()
            && s.len() <= 64
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    };
    let valid_event = |s: &str| {
        !s.is_empty()
            && s.len() <= 64
            && !s.contains("..")
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
    };
    let Some(event) = event.filter(|e| valid_event(e)) else {
        finish()
    };
    let agent = agent.filter(|a| valid_agent(a));
    if !socket_trusted(&sock_path(), uid()) {
        finish()
    }
    // Connect con tope (un helper congelado no debe frenar al agente, R9).
    let (tx, rx) = std::sync::mpsc::channel();
    let path = sock_path();
    std::thread::spawn(move || {
        let _ = tx.send(UnixStream::connect(path));
    });
    let Ok(Ok(mut s)) = rx.recv_timeout(Duration::from_millis(300)) else {
        finish()
    };
    let cap = MAX_PAYLOAD - 128;
    let input = if let Some(j) = json_arg {
        let b = j.as_bytes();
        b[..b.len().min(cap)].to_vec()
    } else {
        let mut buf = Vec::new();
        let _ = std::io::stdin().take(cap as u64).read_to_end(&mut buf);
        buf
    };
    let mut payload = event.as_bytes().to_vec();
    if let Some(a) = agent {
        payload.push(b'\t');
        payload.extend_from_slice(a.as_bytes());
    }
    payload.push(b'\n');
    payload.extend_from_slice(&input);
    let _ = s.set_write_timeout(Some(Duration::from_secs(1)));
    let is_claude_perm = agent.is_none_or(|a| a == "claude") && event == "PermissionRequest";
    if Frame::new(HOOK_EVENT, 0, payload).write_to(&mut s).is_err() {
        finish()
    }
    if agent == Some("codex") && event == "notify" {
        // Mantener vivo este cliente mientras el receptor comprueba el padre en /proc.
        // Basta el EOF del socket y el agente no queda esperando si el receptor se congela.
        if s.set_read_timeout(Some(Duration::from_millis(300))).is_ok() {
            let _ = s.read(&mut [0]);
        }
    }
    if !is_claude_perm {
        finish()
    }
    let wait = std::env::var("AGM_HOOK_WAIT_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(WAIT_MS);
    let end = Instant::now() + Duration::from_millis(wait);
    let left = end
        .saturating_duration_since(Instant::now())
        .max(Duration::from_millis(1));
    let _ = s.set_read_timeout(Some(left));
    if let Ok(Some(f)) = Frame::read_from(&mut s) {
        if f.ty == HOOK_DECISION {
            if let Some(o) = serde_json::from_slice::<HookDecision>(&f.payload)
                .ok()
                .as_ref()
                .and_then(permission_output)
            {
                let mut so = std::io::stdout().lock();
                let _ = so.write_all(o.as_bytes());
                let _ = so.write_all(b"\n");
                let _ = so.flush();
            }
        }
    }
    std::process::exit(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, Receiver as Rx};
    use std::sync::Mutex as M;

    /// Los tests tocan XDG_RUNTIME_DIR (global del proceso): se serializan.
    static ENV: M<()> = M::new(());

    fn start() -> (
        tempfile::TempDir,
        Receiver,
        Rx<HookEvent>,
        std::sync::MutexGuard<'static, ()>,
    ) {
        let g = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let d = tempfile::tempdir().unwrap();
        std::env::set_var("XDG_RUNTIME_DIR", d.path());
        let (tx, rx) = channel();
        let tx = M::new(tx);
        let Start::Active(r) = Receiver::start(Arc::new(move |e: &HookEvent| {
            let _ = tx.lock().unwrap().send(e.clone());
        })) else {
            panic!("debió ser el receptor")
        };
        (d, r, rx, g)
    }
    fn send_ev(event: &str, raw: &serde_json::Value) -> UnixStream {
        let mut s = UnixStream::connect(sock_path()).unwrap();
        let mut p = format!("{event}\n").into_bytes();
        p.extend(serde_json::to_vec(raw).unwrap());
        Frame::new(HOOK_EVENT, 0, p).write_to(&mut s).unwrap();
        s
    }
    fn perm(cmd: &str) -> serde_json::Value {
        serde_json::json!({"session_id":"S1","cwd":"/p","hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":cmd}})
    }
    fn wait_until(f: impl Fn() -> bool) -> bool {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(3) {
            if f() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    #[test]
    fn socket_0600_en_dir_0700() {
        let (d, _r, _rx, _g) = start();
        let m = |p: PathBuf| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(m(d.path().join("agm")), 0o700);
        assert_eq!(m(d.path().join("agm/hook.sock")), 0o600);
    }

    #[test]
    fn un_unico_receptor_por_socket() {
        let (_d, r, rx, _g) = start();
        let second = Receiver::start(Arc::new(|_| {}));
        assert!(
            matches!(second, Start::Busy),
            "la segunda instancia no debe ser receptor"
        );
        // el primero sigue funcionando
        let _s = send_ev("Stop", &serde_json::json!({"session_id":"S1"}));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(3)).unwrap().event,
            "Stop"
        );
        drop(r); // el lock se libera al soltar el receptor
        assert!(
            matches!(Receiver::start(Arc::new(|_| {})), Start::Active(_)),
            "con el dueño muerto, otro puede tomar el socket"
        );
    }

    #[test]
    fn decision_correlada_por_seq_y_estado_limpio() {
        let (_d, r, rx, _g) = start();
        let mut s = send_ev("PermissionRequest", &perm("ls"));
        let ev = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(
            (ev.seq, ev.event.as_str(), ev.cwd.as_str()),
            (1, "PermissionRequest", "/p")
        );
        assert_eq!(r.pending_len(), 1);
        assert!(r.deliver(&HookDecision {
            seq: ev.seq,
            decision: Decision::Allow,
            reason: None
        }));
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let f = Frame::read_from(&mut s).unwrap().unwrap();
        assert_eq!(f.ty, HOOK_DECISION);
        assert!(wait_until(|| r.pending_len() == 0));
        // una segunda decisión para el mismo seq (o para uno inexistente) no tiene efecto
        assert!(!r.deliver(&HookDecision {
            seq: ev.seq,
            decision: Decision::Deny,
            reason: None
        }));
        assert!(!r.deliver(&HookDecision {
            seq: 999,
            decision: Decision::Allow,
            reason: None
        }));
    }

    #[test]
    fn salida_tardia_del_hook_sin_efecto() {
        // El hook sale (timeout propio o `claude` lo mata) y la app decide después: no hay a quién entregar.
        let (_d, r, rx, _g) = start();
        let s = send_ev("PermissionRequest", &perm("ls"));
        let ev = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        drop(s);
        assert!(
            wait_until(|| r.pending_len() == 0),
            "un hook que sale no debe dejar la petición pendiente"
        );
        assert!(!r.deliver(&HookDecision {
            seq: ev.seq,
            decision: Decision::Allow,
            reason: None
        }));
        // el receptor sigue sano y numera bien
        let _s = send_ev("Stop", &serde_json::json!({"session_id":"S1"}));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(3)).unwrap().seq,
            ev.seq + 1
        );
    }

    /// El usuario responde en el TUI y el hook NO se cancela (QA 18): un evento posterior de la misma llamada limpia
    /// la petición y cierra el socket, sin necesidad de que el hook muera.
    #[test]
    fn hook_vivo_tras_responder_en_el_tui_se_limpia_por_eventos() {
        let (_d, r, rx, _g) = start();
        let cierres: Vec<(&str, serde_json::Value, bool)> = vec![
            // (evento, payload, ¿debe limpiar la petición de `ls`?)
            (
                "PostToolUse",
                serde_json::json!({"session_id":"S1","tool_name":"Bash","tool_input":{"command":"ls"},"tool_use_id":"t1"}),
                true,
            ),
            (
                "PostToolUse",
                serde_json::json!({"session_id":"S1","tool_name":"Bash","tool_input":{"command":"otro"},"tool_use_id":"t2"}),
                false,
            ),
            (
                "PostToolUse",
                serde_json::json!({"session_id":"S2","tool_name":"Bash","tool_input":{"command":"ls"}}),
                false,
            ),
            (
                "PreToolUse",
                serde_json::json!({"session_id":"S1","tool_name":"Bash","tool_input":{"command":"ls"},"tool_use_id":"t3"}),
                true,
            ),
            ("Stop", serde_json::json!({"session_id":"S1"}), true),
            ("SessionEnd", serde_json::json!({"session_id":"S1"}), true),
            (
                "UserPromptSubmit",
                serde_json::json!({"session_id":"S1","prompt":"x"}),
                true,
            ),
            ("Stop", serde_json::json!({"session_id":"S2"}), false),
            (
                "Notification",
                serde_json::json!({"session_id":"S1","notification_type":"permission_prompt"}),
                false,
            ),
        ];
        for (ev, payload, limpia) in cierres {
            let mut hook = send_ev("PermissionRequest", &perm("ls"));
            let pe = rx.recv_timeout(Duration::from_secs(3)).unwrap();
            assert_eq!(r.pending_len(), 1);
            let _otro = send_ev(ev, &payload);
            rx.recv_timeout(Duration::from_secs(3)).unwrap();
            if limpia {
                assert!(
                    wait_until(|| r.pending_len() == 0),
                    "{ev} {payload} debió limpiar"
                );
                // el hook ve el cierre (EOF sin decisión) y saldría 0 sin salida
                hook.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                assert!(Frame::read_from(&mut hook)
                    .map(|f| f.is_none())
                    .unwrap_or(true));
                assert!(
                    !r.deliver(&HookDecision {
                        seq: pe.seq,
                        decision: Decision::Allow,
                        reason: None
                    }),
                    "decisión tardía sin efecto"
                );
            } else {
                std::thread::sleep(Duration::from_millis(150));
                assert_eq!(r.pending_len(), 1, "{ev} {payload} no debía limpiar");
                assert!(r.deliver(&HookDecision {
                    seq: pe.seq,
                    decision: Decision::Deny,
                    reason: None
                }));
                assert!(wait_until(|| r.pending_len() == 0));
            }
        }
    }

    #[test]
    fn raw_integro_con_campos_desconocidos_y_hostiles() {
        let (_d, _r, rx, _g) = start();
        let raw = serde_json::json!({
            "session_id":"S1","cwd":"/tmp/$(touch x) `y` \"q\" ñ\n日本","transcript_path":"/t.jsonl",
            "campo_inventado":{"a":[1,2,{"b":null}]},"hook_event_name":"Notification","message":"m","notification_type":"idle_prompt"
        });
        let _s = send_ev("Notification", &raw);
        let ev = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(ev.raw, raw);
        assert_eq!(ev.cwd, raw["cwd"].as_str().unwrap());
        assert_eq!(ev.transcript.as_deref(), Some("/t.jsonl"));
    }

    #[test]
    fn basura_no_tumba_al_receptor() {
        let (_d, _r, rx, _g) = start();
        for payload in [
            &b"sin salto de linea"[..],
            b"Stop\nno es json",
            b"Stop\n",
            b"\n{}",
        ] {
            let mut s = UnixStream::connect(sock_path()).unwrap();
            Frame::new(HOOK_EVENT, 0, payload.to_vec())
                .write_to(&mut s)
                .unwrap();
        }
        let mut s = UnixStream::connect(sock_path()).unwrap();
        Frame::new(0x42, 0, b"x".to_vec()).write_to(&mut s).unwrap();
        s.write_all(&[1, 2, 3]).unwrap(); // cabecera truncada
        drop(s);
        let _ok = send_ev("Stop", &serde_json::json!({"session_id":"S1"}));
        let ev = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        // el payload "\n{}" llega con evento vacío; lo relevante: nada se cayó y la secuencia sigue
        assert!(ev.event == "Stop" || ev.event.is_empty());
    }

    // ---- S26-D2 ----
    #[test]
    fn fallback_rechaza_padre_symlink_laxo_o_ajeno() {
        use std::os::unix::fs::symlink;
        let me = uid();
        let t = tempfile::tempdir().unwrap();
        // padre correcto (0700, propio): ok
        let ok = t.path().join("ok");
        std::fs::DirBuilder::new().mode(0o700).create(&ok).unwrap();
        assert!(ensure_dir_with(&ok.join("agm"), true, me).is_ok());
        // padre inexistente: se crea 0700
        let nuevo = t.path().join("nuevo");
        assert!(ensure_dir_with(&nuevo.join("agm"), true, me).is_ok());
        assert_eq!(
            std::fs::metadata(&nuevo).unwrap().permissions().mode() & 0o777,
            0o700
        );
        // symlink a una carpeta 0777
        let real = t.path().join("real");
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&real)
            .unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o777)).unwrap();
        let ln = t.path().join("ln");
        symlink(&real, &ln).unwrap();
        let e = ensure_dir_with(&ln.join("agm"), true, me).unwrap_err();
        assert!(e.contains("no es un directorio propio"), "{e}");
        assert!(
            !real.join("agm").exists(),
            "no debe crear nada a través del symlink"
        );
        // symlink a carpeta 0700 propia: también se rechaza (es symlink)
        let real2 = t.path().join("real2");
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&real2)
            .unwrap();
        let ln2 = t.path().join("ln2");
        symlink(&real2, &ln2).unwrap();
        assert!(ensure_dir_with(&ln2.join("agm"), true, me).is_err());
        // permisos laxos (0755 y 0777)
        for m in [0o755, 0o770, 0o777] {
            let p = t.path().join(format!("lax{m:o}"));
            std::fs::DirBuilder::new().mode(0o700).create(&p).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(m)).unwrap();
            let e = ensure_dir_with(&p.join("agm"), true, me).unwrap_err();
            assert!(e.contains("permisos"), "{m:o}: {e}");
        }
        // dueño ajeno (simulado: otro uid esperado)
        assert!(ensure_dir_with(&ok.join("agm2"), true, me + 1).is_err());
        // sin modo estricto (XDG_RUNTIME_DIR) un padre 0755 sigue valiendo
        let p = t.path().join("sistema");
        std::fs::create_dir(&p).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(ensure_dir_with(&p.join("agm"), false, me).is_ok());
    }

    #[test]
    fn cliente_no_confia_en_socket_ajeno_symlink_o_en_dir_abierto() {
        use std::os::unix::fs::symlink;
        let me = uid();
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("agm");
        std::fs::DirBuilder::new().mode(0o700).create(&d).unwrap();
        let sock = d.join("hook.sock");
        let _l = UnixListener::bind(&sock).unwrap();
        assert!(socket_trusted(&sock, me));
        assert!(!socket_trusted(&sock, me + 1), "socket de otro uid");
        // fichero normal en lugar de socket
        std::fs::write(d.join("f"), "").unwrap();
        assert!(!socket_trusted(&d.join("f"), me));
        // symlink al socket
        let ln = d.join("ln.sock");
        symlink(&sock, &ln).unwrap();
        assert!(!socket_trusted(&ln, me));
        // directorio abierto a otros (escritura de grupo/otros)
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(!socket_trusted(&sock, me));
        // inexistente
        assert!(!socket_trusted(&t.path().join("nada"), me));
    }

    #[test]
    fn hook_lock_es_0600() {
        let (d, _r, _rx, _g) = start();
        let m = std::fs::metadata(d.path().join("agm/hook.lock")).unwrap();
        assert_eq!(m.permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn hook_antigravity_extrae_conversation_id_workspace_y_transcript() {
        let (_d, _r, rx, _g) = start();
        let raw = serde_json::json!({
            "conversationId": "conv-abc-123",
            "workspacePaths": ["/home/u/mi-proyecto"],
            "transcriptPath": "/home/u/.gemini/antigravity-cli/brain/conv-abc-123/.system_generated/logs/transcript.jsonl",
            "modelName": "gemini-4-neon-high",
            "hookEventName": "PreInvocation"
        });
        let mut s = UnixStream::connect(sock_path()).unwrap();
        let mut p = b"PreInvocation\tantigravity\n".to_vec();
        p.extend(serde_json::to_vec(&raw).unwrap());
        Frame::new(HOOK_EVENT, 0, p).write_to(&mut s).unwrap();
        let ev = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(ev.agent.as_deref(), Some("antigravity"));
        assert_eq!(ev.event, "PreInvocation");
        assert_eq!(ev.session_id, "conv-abc-123");
        assert_eq!(ev.cwd, "/home/u/mi-proyecto");
        assert_eq!(
            ev.transcript.as_deref(),
            Some("/home/u/.gemini/antigravity-cli/brain/conv-abc-123/.system_generated/logs/transcript.jsonl")
        );
    }

    #[test]
    fn cliente_del_socket_y_proceso_codex_directo_vivo_en_su_carpeta() {
        use std::os::unix::fs::symlink;
        let (peer, _other) = UnixStream::pair().unwrap();
        assert_eq!(hook_peer(&peer), Some(std::process::id()));

        let d = tempfile::tempdir().unwrap();
        let proc = d.path();
        let parent = proc.join("41");
        let child = proc.join("42");
        std::fs::create_dir(&parent).unwrap();
        std::fs::create_dir(&child).unwrap();
        symlink("42", proc.join("self")).unwrap();
        std::fs::write(child.join("exe"), []).unwrap();
        std::fs::write(child.join("stat"), "42 (agm-helper) S 41 42").unwrap();
        std::fs::write(parent.join("stat"), "41 (codex) R 40 41").unwrap();
        symlink("/home/u/con espacio", parent.join("cwd")).unwrap();
        symlink("/opt/codex", parent.join("exe")).unwrap();
        let observed = || codex_parent(proc, 42, "/home/u/con espacio");
        assert_eq!(observed(), Some(41));
        assert_eq!(codex_parent(proc, 42, "/home/u/otra"), None);
        assert_eq!(codex_parent(proc, 41, "/home/u/con espacio"), None);
        std::fs::write(parent.join("stat"), "41 (codex) Z 40 41").unwrap();
        assert_eq!(observed(), None);
        std::fs::write(parent.join("stat"), "41 (codex) S 40 41").unwrap();
        std::fs::remove_file(parent.join("exe")).unwrap();
        symlink("/bin/bash", parent.join("exe")).unwrap();
        assert_eq!(observed(), None);
    }

    #[test]
    fn hook_codex_y_gemini_no_bloquean_y_extraen_metadatos() {
        let (_d, r, rx, _g) = start();
        // Codex notify con thread-id y cwd
        let codex_raw = serde_json::json!({
            "type": "agent-turn-complete",
            "thread-id": "0194f1c2-0000-7000-8000-000000000001",
            "pid": 123,
            "codex_pid": 456,
            "cwd": "/home/u/codex-proj",
            "last-assistant-message": "Listo"
        });
        let mut s = UnixStream::connect(sock_path()).unwrap();
        let mut p = b"notify\tcodex\n".to_vec();
        p.extend(serde_json::to_vec(&codex_raw).unwrap());
        Frame::new(HOOK_EVENT, 0, p).write_to(&mut s).unwrap();
        let ev = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(ev.agent.as_deref(), Some("codex"));
        assert_eq!(ev.event, "notify");
        assert_eq!(ev.session_id, "0194f1c2-0000-7000-8000-000000000001");
        assert_eq!(ev.cwd, "/home/u/codex-proj");
        assert_eq!(ev.codex_pid, None);

        // Incluso con evento PermissionRequest, un agente no-Claude no bloquea ni queda pendiente en el receptor
        for ag in ["codex", "gemini"] {
            let mut s2 = UnixStream::connect(sock_path()).unwrap();
            let mut p2 = format!("PermissionRequest\t{ag}\n").into_bytes();
            p2.extend(
                serde_json::to_vec(&serde_json::json!({
                    "session_id": format!("s-{ag}"),
                    "cwd": "/home/u/proj",
                    "transcript_path": "/home/u/.gemini/t.json"
                }))
                .unwrap(),
            );
            Frame::new(HOOK_EVENT, 0, p2).write_to(&mut s2).unwrap();
            let ev2 = rx.recv_timeout(Duration::from_secs(3)).unwrap();
            assert_eq!(ev2.agent.as_deref(), Some(ag));
            assert_eq!(
                r.pending_len(),
                0,
                "{ag} no debe bloquear en PermissionRequest"
            );
        }

        // parse_client_args: stdin vs argumento JSON posicional (Codex notify)
        let args1: Vec<String> = [
            "--agent",
            "codex",
            "notify",
            "{\"type\":\"agent-turn-complete\"}",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        assert_eq!(
            parse_client_args(&args1),
            (
                Some("codex"),
                Some("notify"),
                Some("{\"type\":\"agent-turn-complete\"}")
            )
        );
        let args2: Vec<String> = ["--agent=codex", "{\"type\":\"agent-turn-complete\"}"]
            .into_iter()
            .map(String::from)
            .collect();
        assert_eq!(
            parse_client_args(&args2),
            (
                Some("codex"),
                Some("notify"),
                Some("{\"type\":\"agent-turn-complete\"}")
            )
        );
        let args3: Vec<String> = ["--agent", "gemini", "BeforeTool"]
            .into_iter()
            .map(String::from)
            .collect();
        assert_eq!(
            parse_client_args(&args3),
            (Some("gemini"), Some("BeforeTool"), None)
        );
    }

    #[test]
    fn hook_opencode_extrae_session_id_y_directory_y_no_bloquea() {
        let (_d, r, rx, _g) = start();
        let cases = [
            (
                "session.created",
                serde_json::json!({"type": "session.created", "properties": {"info": {"id": "ses-1"}, "directory": "/home/u/oc1"}}),
                "ses-1",
                "/home/u/oc1",
            ),
            (
                "session.status",
                serde_json::json!({"type": "session.status", "sessionID": "ses-2", "directory": "/home/u/oc2", "properties": {"status": {"type": "busy"}}}),
                "ses-2",
                "/home/u/oc2",
            ),
            (
                "permission.asked",
                serde_json::json!({"type": "permission.asked", "properties": {"sessionID": "ses-3", "directory": "/home/u/oc3", "permission": "bash"}}),
                "ses-3",
                "/home/u/oc3",
            ),
        ];
        for (ev_name, raw, want_id, want_cwd) in cases {
            let mut s = UnixStream::connect(sock_path()).unwrap();
            let mut p = format!("{ev_name}\topencode\n").into_bytes();
            p.extend(serde_json::to_vec(&raw).unwrap());
            Frame::new(HOOK_EVENT, 0, p).write_to(&mut s).unwrap();
            let ev = rx.recv_timeout(Duration::from_secs(3)).unwrap();
            assert_eq!(ev.agent.as_deref(), Some("opencode"));
            assert_eq!(ev.event, ev_name);
            assert_eq!(ev.session_id, want_id);
            assert_eq!(ev.cwd, want_cwd);
            assert_eq!(r.pending_len(), 0);
        }
    }
}
