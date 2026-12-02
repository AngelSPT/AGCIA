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

/// `AGENTS_LIST`: stdout crudo de `claude agents --json` o `Error` (`noclaude`, `timeout`, `failed`, `busy`).
pub fn agents_list(out: &Out, id: u32) {
    let Some(slot) = Slot::take() else {
        return error(out, id, "busy", "demasiadas consultas en curso".into());
    };
    let o = out.clone();
    std::thread::spawn(move || {
        let _slot = slot;
        match run_claude_agents() {
            Ok(raw) => send(&o, AGENTS_DATA, id, &raw),
            Err((code, m)) => error(&o, id, code, m),
        }
    });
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
}
