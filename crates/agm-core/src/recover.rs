//! Story 11 (FR-10): recuperar un panel `claude` cuya sesión tmux murió (p. ej. tras `wsl --shutdown`).
//!
//! Detección: un panel restaurado desde `state.json` cuya sesión no figura en `tmux list-sessions` está muerto.
//! Recuperación: la app abre la sesión con el mismo `tmux new -A -s <sesión>` de siempre (crea la sesión en el mismo
//! cwd y con el mismo nombre, que es único por pestaña/panel, así que 6 sesiones muertas no colisionan), pero el
//! comando inicial es [`launch_line`] en lugar de `exec claude`. Si la sesión sí estaba viva, tmux ignora el comando.
//!
//! Decisión sobre el fallback: `claude --continue` sin conversación previa en esa carpeta sale enseguida con error.
//! `--resume` abriría un selector interactivo, inútil en un relanzamiento automático, así que el fallback es
//! `claude` limpio. Solo se aplica si `--continue` falla en menos de [`FAST_FAIL_SECS`] s: una salida con error tras
//! una sesión larga (o un `/exit`) no relanza nada.
use crate::model::LiveSession;

/// Un `claude --continue` que acaba con error antes de esto se considera "no hay conversación": se lanza `claude` limpio.
pub const FAST_FAIL_SECS: u32 = 15;

/// Pausa tras imprimir el aviso de recuperación: la TUI de `claude` limpia la pantalla nada más arrancar y sin pausa
/// el aviso no llega a verse (QA 11). Solo se aplica a paneles recuperados (tras reinicio de WSL), no al arranque normal.
pub const NOTICE_SECS: &str = "1.5";

/// `true` si el comando del panel es `claude` (con o sin argumentos), el único tipo que se recupera.
pub fn is_claude_cmd(cmd: &str) -> bool {
    cmd.split_whitespace().next() == Some("claude")
}

/// `true` si hay que recuperar el panel: venía de `state.json`, es de tipo claude y su sesión no está viva.
pub fn needs_recovery(restored: bool, cmd: &str, session: &str, live: &[LiveSession]) -> bool {
    restored && is_claude_cmd(cmd) && !live.iter().any(|l| l.name == session)
}

/// Línea para `bash -lc`: texto fijo más el `cmd` configurado por el usuario (nunca rutas ni nombres de sesión).
/// Sin recuperación es el `exec <cmd>` de siempre.
pub fn launch_line(cmd: &str, recover: bool) -> String {
    if !recover {
        return format!("exec {cmd}");
    }
    format!(
        "printf '\\033[2m[agm] sesion tmux recreada: claude --continue\\033[0m\\n'; sleep {NOTICE_SECS}; \
         t=$SECONDS; {cmd} --continue; rc=$?; \
         if [ $rc -ne 0 ] && [ $((SECONDS-t)) -lt {FAST_FAIL_SECS} ]; then \
         printf '\\033[2m[agm] sin conversacion previa: claude limpio\\033[0m\\n'; sleep {NOTICE_SECS}; exec {cmd}; fi; exit $rc"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live(n: &str) -> LiveSession {
        LiveSession { name: n.into(), cwd: "/x".into() }
    }

    #[test]
    fn deteccion() {
        let l = [live("a-0"), live("a-1")];
        assert!(needs_recovery(true, "claude", "a-2", &l));
        assert!(needs_recovery(true, "claude --model x", "a-2", &[]));
        assert!(!needs_recovery(true, "claude", "a-1", &l), "viva: no se recupera");
        assert!(!needs_recovery(false, "claude", "a-2", &l), "panel nuevo: claude limpio");
        assert!(!needs_recovery(true, "bash", "a-2", &l), "bash muerto: shell vacio");
        assert!(!needs_recovery(true, "claudex", "a-2", &l));
    }

    #[test]
    fn linea() {
        assert_eq!(launch_line("claude", false), "exec claude");
        assert_eq!(launch_line("bash", false), "exec bash");
        let l = launch_line("claude", true);
        assert!(l.contains("claude --continue;") && l.contains("exec claude;"), "{l}");
    }

    /// Ejecuta la línea con un `claude` falso en el PATH (solo Linux/WSL; en Windows lo cubre el e2e).
    #[cfg(unix)]
    fn run(script: &str) -> (i32, String) {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("agm-rec-{}-{:?}", std::process::id(), std::thread::current().id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("claude");
        std::fs::write(&f, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("{}:{}", d.display(), std::env::var("PATH").unwrap());
        let o = std::process::Command::new("bash").arg("-c").arg(launch_line("claude", true)).env("PATH", path).output().unwrap();
        let _ = std::fs::remove_dir_all(&d);
        (o.status.code().unwrap(), String::from_utf8_lossy(&o.stdout).to_string())
    }

    #[cfg(unix)]
    #[test]
    fn continue_ok_no_relanza() {
        let (rc, out) = run("echo ARGS:$*; exit 0");
        assert_eq!(rc, 0);
        assert!(out.contains("ARGS:--continue") && !out.contains("limpio") && out.matches("ARGS:").count() == 1, "{out}");
    }

    #[cfg(unix)]
    #[test]
    fn sin_conversacion_cae_a_claude_limpio() {
        let (rc, out) = run("echo ARGS:[$*]; [ \"$1\" = --continue ] && exit 1; exit 0");
        assert_eq!(rc, 0);
        assert!(out.contains("ARGS:[--continue]") && out.contains("ARGS:[]") && out.contains("claude limpio"), "{out}");
    }
}
