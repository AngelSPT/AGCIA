//! Story 27: `GIT_STATUS` -> `GIT_INFO` y `AGENTS_LIST` -> `AGENTS_DATA`. Cada petición corre en su propio hilo, con
//! exec directo (nunca shell) y timeout duro: un `git` o un `claude` colgado devuelve `Error` y el helper sigue
//! atendiendo. Como mucho `MAX_INFLIGHT` consultas a la vez (más = `Error code:"busy"`).
use crate::{send, Out};
use agm_git::{exec, status, ExecError};
use agm_proto::*;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

const MAX_INFLIGHT: usize = 8;
static INFLIGHT: AtomicUsize = AtomicUsize::new(0);
/// Tiempo máximo de `claude agents --json`.
const AGENTS_TIMEOUT: Duration = Duration::from_secs(10);
/// Tope de stdout de `claude agents --json` (cabe de sobra en una trama).
const AGENTS_CAP: usize = 8 << 20;

fn error(out: &Out, id: u32, code: &str, message: String) {
    send(out, ERROR, id, &serde_json::to_vec(&ErrorMsg { message, code: Some(code.into()) }).unwrap());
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
    let Some(slot) = Slot::take() else { return error(out, id, "busy", "demasiadas consultas de git en curso".into()) };
    let o = out.clone();
    std::thread::spawn(move || {
        let _slot = slot;
        match status(std::path::Path::new(&req.root)) {
            Ok(info) => send(&o, GIT_INFO, id, &serde_json::to_vec(&info).unwrap()),
            Err(e) => error(&o, id, e.code(), e.message()),
        }
    });
}

/// `AGENTS_LIST`: stdout crudo de `claude agents --json` o `Error` (`noclaude`, `timeout`, `failed`, `busy`).
pub fn agents_list(out: &Out, id: u32) {
    let Some(slot) = Slot::take() else { return error(out, id, "busy", "demasiadas consultas en curso".into()) };
    let o = out.clone();
    std::thread::spawn(move || {
        let _slot = slot;
        match run_claude_agents() {
            Ok(raw) => send(&o, AGENTS_DATA, id, &raw),
            Err((code, m)) => error(&o, id, code, m),
        }
    });
}

fn run_claude_agents() -> Result<Vec<u8>, (&'static str, String)> {
    let local = std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/bin/claude"));
    let mut cands = vec![std::path::PathBuf::from("claude")];
    cands.extend(local);
    for c in cands {
        let mut cmd = Command::new(&c);
        cmd.args(["agents", "--json"]);
        match exec(cmd, AGENTS_TIMEOUT, AGENTS_CAP) {
            Err(ExecError::NotFound) => continue,
            Err(ExecError::Timeout) => return Err(("timeout", format!("claude agents --json no respondió en {} s", AGENTS_TIMEOUT.as_secs()))),
            Err(ExecError::Io(e)) => return Err(("failed", e)),
            Ok(o) if !o.status.success() => {
                let e = String::from_utf8_lossy(&o.stderr);
                return Err(("failed", format!("claude agents --json salió con {}: {}", o.status, e.lines().next().unwrap_or("").chars().take(200).collect::<String>())));
            }
            Ok(o) if o.truncated => return Err(("failed", "la salida de claude agents --json supera el tope".into())),
            Ok(o) if o.stdout.iter().all(u8::is_ascii_whitespace) => return Err(("failed", "claude agents --json no devolvió nada".into())),
            Ok(o) => return Ok(o.stdout),
        }
    }
    Err(("noclaude", "no se encontró el comando claude".into()))
}
