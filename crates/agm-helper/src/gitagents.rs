//! Story 27: `GIT_STATUS` -> `GIT_INFO` y `AGENTS_LIST` -> `AGENTS_DATA`. Cada petición corre en su propio hilo, con
//! exec directo (nunca shell) y timeout duro: un `git` o un `claude` colgado devuelve `Error` y el helper sigue
//! atendiendo. Como mucho `MAX_INFLIGHT` consultas a la vez (más = `Error code:"busy"`).
use crate::{send, Out};
use agm_git::{exec, status, ExecError};
use agm_proto::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

const MAX_INFLIGHT: usize = 8;
static INFLIGHT: AtomicUsize = AtomicUsize::new(0);
/// Tiempo máximo de `claude agents --json`.
const AGENTS_TIMEOUT: Duration = Duration::from_secs(10);
/// Tope de stdout de `claude agents --json` (cabe de sobra en una trama).
const AGENTS_CAP: usize = 8 << 20;

fn error(out: &Out, id: u32, code: &str, message: String) {
    send(
        out,
        ERROR,
        id,
        &serde_json::to_vec(&ErrorMsg {
            message,
            code: Some(code.into()),
        })
        .unwrap(),
    );
}

struct Slot;
impl Slot {
    fn take() -> Option<Slot> {
        // Un único decremento por rechazo: aquí no se construye ningún `Slot` (su `Drop` también decrementa).
        if INFLIGHT.fetch_add(1, Ordering::SeqCst) < MAX_INFLIGHT {
            Some(Slot)
        } else {
            INFLIGHT.fetch_sub(1, Ordering::SeqCst);
            None
        }
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        INFLIGHT.fetch_sub(1, Ordering::SeqCst);
    }
}

/// `GIT_STATUS`: lanza un hilo y responde `GIT_INFO` o `Error` (`norepo`, `nogit`, `timeout`, `noroot`, `failed`, `busy`).
pub fn git_status(out: &Out, id: u32, payload: &[u8]) {
    let Ok(req) = serde_json::from_slice::<GitStatusReq>(payload) else {
        return error(out, id, "failed", "GIT_STATUS: JSON inválido".into());
    };
    let Some(slot) = Slot::take() else {
        return error(
            out,
            id,
            "busy",
            "demasiadas consultas de git en curso".into(),
        );
    };
    let o = out.clone();
    std::thread::spawn(move || {
        let _slot = slot;
        match status(std::path::Path::new(&req.root)) {
            Ok(info) => send(&o, GIT_INFO, id, &serde_json::to_vec(&info).unwrap()),
            Err(e) => error(&o, id, e.code(), e.message()),
        }
    });
}

/// `GIT_SHOW_REQ` (story 141): contenido de `HEAD:<ruta>` o `Error` (`badreq` ruta inválida, `timeout`, `busy`, `failed`). Sin repo,
/// sin git o sin seguimiento NO es error: `GIT_SHOW_DATA{found:false}`.
pub fn git_show(out: &Out, id: u32, payload: &[u8]) {
    let Ok(req) = serde_json::from_slice::<GitShowReq>(payload) else {
        return error(out, id, "badreq", "GIT_SHOW_REQ: JSON inválido".into());
    };
    let Some(slot) = Slot::take() else {
        return error(
            out,
            id,
            "busy",
            "demasiadas consultas de git en curso".into(),
        );
    };
    let o = out.clone();
    std::thread::spawn(move || {
        let _slot = slot;
        match agm_git::show_head(std::path::Path::new(&req.root), &req.path) {
            Ok(d) => send(&o, GIT_SHOW_DATA, id, &serde_json::to_vec(&d).unwrap()),
            Err(e) => error(&o, id, e.code(), e.message()),
        }
    });
}

/// `AGENTS_LIST`: stdout crudo de `claude agents --json` combinado con sesiones activas de Antigravity (`agy`),
/// o `Error` (`noclaude`, `timeout`, `failed`, `busy`) cuando no hay ninguno.
pub fn agents_list(out: &Out, id: u32) {
    let Some(slot) = Slot::take() else {
        return error(out, id, "busy", "demasiadas consultas en curso".into());
    };
    let o = out.clone();
    std::thread::spawn(move || {
        let _slot = slot;
        let claude = run_claude_agents();
        let agy = std::env::var_os("HOME")
            .filter(|h| !h.is_empty())
            .map(|h| discover_antigravity_agents(std::path::Path::new(&h)))
            .unwrap_or_default();
        if agy.is_empty() {
            match claude {
                Ok(raw) => send(&o, AGENTS_DATA, id, &raw),
                Err((code, m)) => error(&o, id, code, m),
            }
            return;
        }
        let merged = merge_agents_json(claude.ok().as_deref(), agy);
        send(&o, AGENTS_DATA, id, &merged);
    });
}

/// Combina el JSON de `claude agents --json` (si lo hubo) con los objetos descubiertos de Antigravity.
fn merge_agents_json(claude_raw: Option<&[u8]>, agy: Vec<serde_json::Value>) -> Vec<u8> {
    if let Some(raw) = claude_raw {
        if let Ok(mut v) = serde_json::from_slice::<serde_json::Value>(raw) {
            if let Some(arr) = v.as_array_mut() {
                arr.extend(agy);
                return serde_json::to_vec(&v).unwrap_or_else(|_| b"[]".to_vec());
            }
            for k in ["agents", "sessions", "items"] {
                if let Some(arr) = v.get_mut(k).and_then(|x| x.as_array_mut()) {
                    arr.extend(agy);
                    return serde_json::to_vec(&v).unwrap_or_else(|_| b"[]".to_vec());
                }
            }
        }
    }
    serde_json::to_vec(&agy).unwrap_or_else(|_| b"[]".to_vec())
}

/// Comprueba si un `.lock` de presencia de Antigravity está activamente bloqueado (`flock` exclusivo no bloqueante).
fn is_presence_locked(path: &std::path::Path) -> bool {
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::io::AsRawFd;
    const O_NOFOLLOW: i32 = 0o400000;
    const O_NONBLOCK: i32 = 0o4000;
    const O_NOCTTY: i32 = 0o400;
    let Ok(f) = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(O_NOFOLLOW | O_NONBLOCK | O_NOCTTY)
        .open(path)
    else {
        return false;
    };
    if !f.metadata().is_ok_and(|m| m.is_file()) {
        return false;
    }
    let fd = f.as_raw_fd();
    // SAFETY: `fd` es un descriptor abierto propiedad de `f`; solo probamos `LOCK_EX | LOCK_NB` y liberamos si se adquirió.
    let rc = unsafe { libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) };
    if rc == 0 {
        // Nadie tenía el candado: era un archivo obsoleto. Soltarlo de inmediato.
        unsafe {
            libc::flock(fd, libc::LOCK_UN);
        }
        false
    } else {
        std::io::Error::last_os_error().raw_os_error() == Some(libc::EWOULDBLOCK)
    }
}

/// Lee `history.jsonl` de Antigravity (hasta los últimos 2 MiB) para mapear `conversationId -> workspace`.
fn agy_history_workspaces(agy_dir: &std::path::Path) -> std::collections::HashMap<String, String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut map = std::collections::HashMap::new();
    let p = agy_dir.join("history.jsonl");
    let Ok(mut f) = std::fs::File::open(&p) else {
        return map;
    };
    let Ok(m) = f.metadata() else {
        return map;
    };
    if !m.is_file() {
        return map;
    }
    const MAX: u64 = 2 << 20;
    let len = m.len();
    let start = len.saturating_sub(MAX);
    if f.seek(SeekFrom::Start(start)).is_err() {
        return map;
    }
    let mut buf = Vec::with_capacity(len.min(MAX) as usize);
    if f.take(MAX).read_to_end(&mut buf).is_err() {
        return map;
    }
    if start > 0 {
        let cut = memchr::memchr(b'\n', &buf).map_or(buf.len(), |i| i + 1);
        buf.drain(..cut);
    }
    for line in buf.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(line) else {
            continue;
        };
        let Some(id) = v.get("conversationId").and_then(|x| x.as_str()) else {
            continue;
        };
        let Some(ws) = v.get("workspace").and_then(|x| x.as_str()) else {
            continue;
        };
        if !id.is_empty() && ws.starts_with('/') {
            map.insert(id.to_string(), ws.to_string());
        }
    }
    map
}

/// Extrae `title:"..."` de `annotations/<id>.pbtxt` (hasta 4 KiB).
pub(crate) fn agy_annotation_title(agy_dir: &std::path::Path, id: &str) -> Option<String> {
    use std::io::Read;
    let p = agy_dir.join("annotations").join(format!("{id}.pbtxt"));
    let f = std::fs::File::open(p).ok()?;
    if !f.metadata().ok()?.is_file() {
        return None;
    }
    let mut s = String::new();
    f.take(4096).read_to_string(&mut s).ok()?;
    for line in s.lines() {
        let l = line.trim();
        let Some(rest) = l.strip_prefix("title:") else {
            continue;
        };
        let rest = rest.trim();
        let inner = rest.strip_prefix('"')?.strip_suffix('"')?;
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                if let Some(n) = chars.next() {
                    match n {
                        'n' | 'r' | 't' => out.push(' '),
                        other => out.push(other),
                    }
                }
            } else if !c.is_control() {
                out.push(c);
            }
        }
        let cleaned = out.split_whitespace().collect::<Vec<_>>().join(" ");
        if !cleaned.is_empty() {
            return Some(cleaned.chars().take(120).collect());
        }
    }
    None
}

/// Estado inferido (`"busy"` o `"idle"`) leyendo el último evento de `transcript.jsonl` (hasta 8 KiB).
fn agy_transcript_status(path: &std::path::Path) -> &'static str {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else {
        return "idle";
    };
    let Ok(m) = f.metadata() else {
        return "idle";
    };
    if !m.is_file() {
        return "idle";
    }
    let len = m.len();
    let start = len.saturating_sub(8192);
    if f.seek(SeekFrom::Start(start)).is_err() {
        return "idle";
    }
    let mut buf = Vec::with_capacity(len.min(8192) as usize);
    if f.take(8192).read_to_end(&mut buf).is_err() {
        return "idle";
    }
    if start > 0 {
        let cut = memchr::memchr(b'\n', &buf).map_or(buf.len(), |i| i + 1);
        buf.drain(..cut);
    }
    for line in buf.split(|b| *b == b'\n').rev().filter(|l| !l.is_empty()) {
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(line) else {
            continue;
        };
        let status = v.get("status").and_then(|x| x.as_str()).unwrap_or("");
        let ty = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
        if status == "RUNNING" || ty == "USER_INPUT" {
            return "busy";
        }
        return "idle";
    }
    "idle"
}

/// Procesos `agy` vivos agrupados por `cwd` (`/proc/<pid>/comm == "agy"`).
fn agy_proc_pids_by_cwd() -> std::collections::HashMap<String, Vec<u32>> {
    let mut out: std::collections::HashMap<String, Vec<u32>> = std::collections::HashMap::new();
    let Ok(rd) = std::fs::read_dir("/proc") else {
        return out;
    };
    for e in rd.flatten() {
        let name = e.file_name();
        let Some(pid) = name.to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        let comm = std::fs::read_to_string(e.path().join("comm")).unwrap_or_default();
        if comm.trim() != "agy" {
            continue;
        }
        if let Ok(cwd) = std::fs::read_link(e.path().join("cwd")) {
            if let Some(s) = cwd.to_str() {
                out.entry(s.to_string()).or_default().push(pid);
            }
        }
    }
    out
}

/// Descubre sesiones activas de Antigravity CLI mediante sus candados `presence/*.lock` en `$HOME/.gemini/antigravity-cli`.
fn discover_antigravity_agents(home: &std::path::Path) -> Vec<serde_json::Value> {
    let agy_dir = home.join(".gemini/antigravity-cli");
    let pres_dir = agy_dir.join("presence");
    let Ok(rd) = std::fs::read_dir(&pres_dir) else {
        return vec![];
    };
    let mut active_ids = Vec::new();
    for e in rd.flatten() {
        let name = e.file_name();
        let Some(id) = name.to_str().and_then(|s| s.strip_suffix(".lock")) else {
            continue;
        };
        if !crate::transcripts::safe_id(id) {
            continue;
        }
        if is_presence_locked(&e.path()) {
            active_ids.push(id.to_string());
        }
    }
    if active_ids.is_empty() {
        return vec![];
    }
    active_ids.sort();
    let workspaces = agy_history_workspaces(&agy_dir);
    let pids_by_cwd = agy_proc_pids_by_cwd();
    let sole_cwd = (pids_by_cwd.len() == 1)
        .then(|| pids_by_cwd.keys().next().cloned())
        .flatten();
    let mut out = Vec::with_capacity(active_ids.len());
    for id in active_ids {
        let cwd = workspaces
            .get(&id)
            .cloned()
            .or_else(|| sole_cwd.clone())
            .unwrap_or_default();
        let transcript = agy_dir
            .join("brain")
            .join(&id)
            .join(".system_generated/logs/transcript.jsonl");
        let has_transcript = transcript.is_file();
        let status = if has_transcript {
            agy_transcript_status(&transcript)
        } else {
            "idle"
        };
        let mut obj = serde_json::Map::new();
        obj.insert("sessionId".into(), serde_json::Value::String(id.clone()));
        obj.insert("cwd".into(), serde_json::Value::String(cwd.clone()));
        obj.insert("status".into(), serde_json::Value::String(status.into()));
        obj.insert(
            "agent".into(),
            serde_json::Value::String("antigravity".into()),
        );
        if has_transcript {
            obj.insert(
                "transcriptPath".into(),
                serde_json::Value::String(transcript.to_string_lossy().into_owned()),
            );
        }
        if let Some(title) = agy_annotation_title(&agy_dir, &id) {
            obj.insert("title".into(), serde_json::Value::String(title));
        }
        if let Some(pids) = pids_by_cwd.get(&cwd) {
            if pids.len() == 1 {
                obj.insert("pid".into(), serde_json::Value::from(pids[0]));
            }
        }
        out.push(serde_json::Value::Object(obj));
    }
    out
}

/// `claude` en los directorios del PATH que NO son de Windows (`/mnt/..`), en orden.
fn path_claude(path: Option<&std::ffi::OsStr>) -> Vec<std::path::PathBuf> {
    let Some(p) = path else { return vec![] };
    std::env::split_paths(p)
        .filter(|d| !d.starts_with("/mnt"))
        .map(|d| d.join("claude"))
        .filter(|c| c.is_file())
        .collect()
}

fn run_claude_agents() -> Result<Vec<u8>, (&'static str, String)> {
    let local =
        std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/bin/claude"));
    // Story 29: se resuelve `claude` en el PATH A MANO y se descartan las rutas de Windows (`/mnt/..`): con `wsl.exe --exec` el
    // PATH hereda el de Windows y `claude` puede ser la envoltura npm de Windows (`/mnt/c/.../npm/claude`), que lista las
    // sesiones de WINDOWS (`[]`): el panel creería que todas las sesiones de WSL ya no existen y las daría por terminadas.
    let mut cands: Vec<std::path::PathBuf> = path_claude(std::env::var_os("PATH").as_deref());
    cands.extend(local);
    for c in cands {
        let mut cmd = agm_git::proc::command(&c);
        cmd.args(["agents", "--json"]);
        match exec(cmd, AGENTS_TIMEOUT, AGENTS_CAP) {
            Err(ExecError::NotFound) => continue,
            Err(ExecError::Timeout) => {
                return Err((
                    "timeout",
                    format!(
                        "claude agents --json no respondió en {} s",
                        AGENTS_TIMEOUT.as_secs()
                    ),
                ))
            }
            Err(ExecError::Io(e)) => return Err(("failed", e)),
            Ok(o) if !o.status.success() => {
                let e = String::from_utf8_lossy(&o.stderr);
                return Err((
                    "failed",
                    format!(
                        "claude agents --json salió con {}: {}",
                        o.status,
                        e.lines()
                            .next()
                            .unwrap_or("")
                            .chars()
                            .take(200)
                            .collect::<String>()
                    ),
                ));
            }
            Ok(o) if o.truncated => {
                return Err((
                    "failed",
                    "la salida de claude agents --json supera el tope".into(),
                ))
            }
            Ok(o) if o.stdout.iter().all(u8::is_ascii_whitespace) => {
                return Err(("failed", "claude agents --json no devolvió nada".into()))
            }
            Ok(o) => return Ok(o.stdout),
        }
    }
    Err(("noclaude", "no se encontró el comando claude".into()))
}

#[cfg(test)]
mod tests {
    use super::path_claude;
    use std::ffi::OsString;

    #[test]
    fn el_claude_de_windows_en_el_path_se_descarta_y_el_resto_se_conserva_en_orden() {
        let d = std::env::temp_dir().join(format!("agm-pc-{}", std::process::id()));
        let (linux, win) = (d.join("linux"), d.join("otro"));
        std::fs::create_dir_all(&linux).unwrap();
        std::fs::create_dir_all(&win).unwrap();
        std::fs::write(linux.join("claude"), "x").unwrap();
        std::fs::write(win.join("claude"), "x").unwrap();
        let p = std::env::join_paths([&linux, &win]).unwrap();
        assert_eq!(
            path_claude(Some(&p)),
            vec![linux.join("claude"), win.join("claude")],
            "fuera de /mnt valen todos, en orden del PATH"
        );
        assert!(path_claude(None).is_empty());
        let vacio: OsString = "".into();
        assert!(path_claude(Some(&vacio)).is_empty());
        // la regla es sobre el prefijo `/mnt`: una ruta como /mnt/c/... nunca se usa, exista o no
        assert!(
            path_claude(Some(std::ffi::OsStr::new("/mnt/c/Users/x/npm:/mnt/d/bin"))).is_empty()
        );
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn descubre_sesiones_antigravity_bloqueadas_e_ignora_obsoletas() {
        use std::os::unix::io::AsRawFd;
        let home = tempfile::tempdir().unwrap();
        let agy = home.path().join(".gemini/antigravity-cli");
        std::fs::create_dir_all(agy.join("presence")).unwrap();
        std::fs::create_dir_all(agy.join("annotations")).unwrap();
        std::fs::create_dir_all(agy.join("brain/conv-activa/.system_generated/logs")).unwrap();
        std::fs::write(
            agy.join("history.jsonl"),
            "{\"conversationId\":\"conv-activa\",\"workspace\":\"/work/app\",\"display\":\"hola\"}\n",
        )
        .unwrap();
        std::fs::write(
            agy.join("annotations/conv-activa.pbtxt"),
            "title:\"Sesion \\\"Antigravity\\\"\"\n",
        )
        .unwrap();
        std::fs::write(
            agy.join("brain/conv-activa/.system_generated/logs/transcript.jsonl"),
            "{\"type\":\"USER_INPUT\",\"status\":\"DONE\"}\n",
        )
        .unwrap();
        // Candado obsoleto (sin flock)
        std::fs::write(agy.join("presence/conv-vieja.lock"), "").unwrap();
        // Candado activo (con flock exclusivo en un fd abierto)
        let lock_file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(agy.join("presence/conv-activa.lock"))
            .unwrap();
        assert_eq!(
            unsafe { libc::flock(lock_file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) },
            0
        );
        let found = super::discover_antigravity_agents(home.path());
        assert_eq!(found.len(), 1);
        let a = &found[0];
        assert_eq!(a["sessionId"], "conv-activa");
        assert_eq!(a["cwd"], "/work/app");
        assert_eq!(a["agent"], "antigravity");
        assert_eq!(a["status"], "busy");
        assert_eq!(a["title"], "Sesion \"Antigravity\"");
        assert!(a["transcriptPath"]
            .as_str()
            .unwrap()
            .ends_with("brain/conv-activa/.system_generated/logs/transcript.jsonl"));
        // Combina con Claude si existe y funciona solo si Claude no está
        let merged = super::merge_agents_json(
            Some(br#"[{"sessionId":"c1","cwd":"/x","status":"idle"}]"#),
            found.clone(),
        );
        let arr: Vec<serde_json::Value> = serde_json::from_slice(&merged).unwrap();
        assert_eq!(arr.len(), 2);
        let solo = super::merge_agents_json(None, found);
        let arr2: Vec<serde_json::Value> = serde_json::from_slice(&solo).unwrap();
        assert_eq!(arr2.len(), 1);
        drop(lock_file);
    }
}
