//! Story 71 (FR-54, S155): `TMUX_REQ` -> `TMUX_STATE` o `ERROR`. El helper ejecuta `tmux -L <socket>` en LOCAL (sin
//! `wsl.exe`: ~ms en vez de 0,1–0,5 s) con argumentos separados (`agm_proto::tmux_scroll_args`, nunca shell), socket y
//! sesión validados y tope de `TMUX_TIMEOUT_MS`. Cada petición corre en su hilo (como mucho `MAX_INFLIGHT` a la vez).
use crate::{send, send_error_code, Out};
use agm_git::{exec, ExecError};
use agm_proto::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

const MAX_INFLIGHT: usize = 4;
static INFLIGHT: AtomicUsize = AtomicUsize::new(0);
/// Tope de la salida de `tmux` (una línea corta).
const OUT_CAP: usize = 64 * 1024;

/// Ejecuta la petición con el `tmux` del PATH y devuelve el estado o `(código, mensaje)`. Bloqueante (hilo propio).
pub fn run(req: &TmuxReq, timeout: Duration) -> Result<TmuxState, (&'static str, String)> {
    run_bin("tmux", req, timeout)
}

fn run_bin(
    bin: &str,
    req: &TmuxReq,
    timeout: Duration,
) -> Result<TmuxState, (&'static str, String)> {
    let Some(args) = tmux_scroll_args(&req.socket, &req.session, req.op) else {
        return Err((CODE_INVALID, "TMUX_REQ: socket o sesión no válidos".into()));
    };
    let mut cmd = agm_git::proc::command(bin);
    cmd.args(&args);
    match exec(cmd, timeout, OUT_CAP) {
        Ok(c) if c.status.success() => {
            let mut out = String::from_utf8_lossy(&c.stdout).into_owned();
            if req.op == TmuxOp::Cwd {
                // Story 81 (S193): `<cwd>\t<$HOME>` (el HOME del mismo usuario que tmux), para resolver `~` en la app.
                let home = std::env::var("HOME").unwrap_or_default();
                out = format!(
                    "{}\t{home}\n",
                    out.lines().next().unwrap_or("").trim_end_matches('\r')
                );
            }
            Ok(TmuxState { out })
        }
        Ok(c) => {
            let e: String = String::from_utf8_lossy(&c.stderr)
                .trim()
                .chars()
                .take(200)
                .collect();
            Err(("failed", format!("tmux: {} {e}", c.status)))
        }
        Err(ExecError::Timeout) => Err((
            "timeout",
            format!("tmux no respondió en {} ms", timeout.as_millis()),
        )),
        Err(ExecError::NotFound) => Err(("notmux", "tmux no está instalado".into())),
        Err(ExecError::Io(e)) => Err(("failed", format!("tmux: {e}"))),
    }
}

struct Slot;
impl Slot {
    fn take() -> Option<Slot> {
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

/// `TMUX_REQ`: valida, lanza un hilo y responde `TMUX_STATE` o `ERROR` (`invalid`, `timeout`, `notmux`, `failed`, `busy`).
pub fn tmux_req(out: &Out, id: u32, payload: &[u8]) {
    let req = match serde_json::from_slice::<TmuxReq>(payload) {
        Ok(r) => r,
        Err(e) => {
            return send_error_code(
                out,
                id,
                format!("TMUX_REQ: JSON inválido: {e}"),
                CODE_INVALID,
            )
        }
    };
    // La validación se hace aquí, antes de gastar hilo (y otra vez en `run`).
    if tmux_scroll_args(&req.socket, &req.session, req.op).is_none() {
        return send_error_code(
            out,
            id,
            "TMUX_REQ: socket o sesión no válidos".into(),
            CODE_INVALID,
        );
    }
    let Some(slot) = Slot::take() else {
        return send_error_code(
            out,
            id,
            "demasiadas órdenes de tmux en curso".into(),
            "busy",
        );
    };
    let o = out.clone();
    std::thread::spawn(move || {
        let _slot = slot;
        match run(&req, Duration::from_millis(TMUX_TIMEOUT_MS)) {
            Ok(st) => send(&o, TMUX_STATE, id, &serde_json::to_vec(&st).unwrap()),
            Err((code, m)) => send_error_code(&o, id, m, code),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalidos_no_ejecutan_nada() {
        for (s, n) in [("ok", "a;b"), ("a b", "ok"), ("ok", "$(id)"), ("", "ok")] {
            let r = run(
                &TmuxReq {
                    socket: s.into(),
                    session: n.into(),
                    op: TmuxOp::Query,
                },
                Duration::from_secs(1),
            );
            assert_eq!(r.unwrap_err().0, CODE_INVALID, "{s:?} {n:?}");
        }
    }

    /// Story 81: `Cwd` devuelve `<cwd>\t<$HOME>` con un `tmux` falso (sin tocar ningún servidor) y respeta la validación.
    #[test]
    fn cwd_antepone_home() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let fake = d.path().join("tmux-falso");
        std::fs::write(&fake, "#!/bin/sh\necho /srv/proyecto\n").unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let req = TmuxReq {
            socket: "agm-d81-nadie".into(),
            session: "s".into(),
            op: TmuxOp::Cwd,
        };
        let st = run_bin(fake.to_str().unwrap(), &req, Duration::from_secs(2)).unwrap();
        let home = std::env::var("HOME").unwrap_or_default();
        assert_eq!(st.out, format!("/srv/proyecto\t{home}\n"));
        assert_eq!(parse_tmux_cwd(&st.out).unwrap().0, "/srv/proyecto");
        let mala = TmuxReq {
            socket: "a b".into(),
            ..req
        };
        assert_eq!(
            run_bin(fake.to_str().unwrap(), &mala, Duration::from_secs(2))
                .unwrap_err()
                .0,
            CODE_INVALID
        );
    }

    /// Tope de 2 s (R36): un `tmux` colgado se mata y responde `timeout`; un binario ausente, `notmux`.
    #[test]
    fn tope_de_tiempo_y_tmux_ausente() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let fake = d.path().join("tmux-colgado");
        std::fs::write(&fake, "#!/bin/sh\nsleep 30\n").unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let req = TmuxReq {
            socket: "agm-d71-nadie".into(),
            session: "s".into(),
            op: TmuxOp::Goto { n: 3 },
        };
        let t0 = std::time::Instant::now();
        assert_eq!(
            run_bin(
                fake.to_str().unwrap(),
                &req,
                Duration::from_millis(TMUX_TIMEOUT_MS)
            )
            .unwrap_err()
            .0,
            "timeout"
        );
        let dt = t0.elapsed();
        assert!(
            dt >= Duration::from_millis(TMUX_TIMEOUT_MS)
                && dt < Duration::from_millis(TMUX_TIMEOUT_MS + 1500),
            "{dt:?}"
        );
        assert_eq!(
            run_bin("/nonexistent/tmux-agm-d71", &req, Duration::from_secs(1))
                .unwrap_err()
                .0,
            "notmux"
        );
    }
}
