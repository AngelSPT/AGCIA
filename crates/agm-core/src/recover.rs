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

fn first_args_suffix(args: &[String]) -> Option<String> {
    let safe = |a: &String| {
        !a.is_empty()
            && a.len() <= 80
            && a.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'=' | b'-'))
    };
    (!args.is_empty() && args.iter().all(safe)).then(|| args.join(" "))
}

/// `true` si el comando del panel es `claude` (con o sin argumentos).
pub fn is_claude_cmd(cmd: &str) -> bool {
    cmd.split_whitespace().next() == Some("claude")
}

/// `true` si el comando del panel es un agente recuperable (`claude`, `agy`, `codex` u `opencode`).
pub fn is_agent_cmd(cmd: &str) -> bool {
    matches!(
        cmd.split_whitespace().next(),
        Some("claude" | "agy" | "codex" | "opencode")
    )
}

/// `true` si hay que recuperar el panel: venía de `state.json`, es de un agente (`claude`/`agy`) y su sesión no está viva.
pub fn needs_recovery(restored: bool, cmd: &str, session: &str, live: &[LiveSession]) -> bool {
    restored && is_agent_cmd(cmd) && !live.iter().any(|l| l.name == session)
}

/// Línea para `bash -lc`: texto fijo más el `cmd` configurado por el usuario (nunca rutas ni nombres de sesión).
/// Sin recuperación es el `exec <cmd>` de siempre.
///
/// Story 153 (S328): `first_args` (p. ej. `["--resume", "<id>"]`) se añade SOLO al primer arranque (`recover = false`):
/// `exec claude --resume <id>` o `exec agy --resume <id>`. En una recuperación manda `--continue` (la sesión reanudada
/// es la más reciente de la carpeta). Defensa en profundidad (R103): si algún argumento no es `[0-9A-Za-z_.=-]+`, no se
/// añade ninguno.
pub fn launch_line(cmd: &str, recover: bool, first_args: &[String]) -> String {
    if !recover {
        // QA 153: solo un comando de agente (`claude`/`agy`) admite `first_args` (un panel bash heredado por `..tab.clone()` no los recibe).
        return match first_args_suffix(first_args).filter(|_| is_agent_cmd(cmd)) {
            Some(a) => format!("exec {cmd} {a}"),
            None => format!("exec {cmd}"),
        };
    }
    let bin = cmd.split_whitespace().next().unwrap_or("claude");
    let cont_args = if bin == "codex" {
        "resume --last"
    } else {
        "--continue"
    };
    // `set -m` (control de trabajos): sin él `claude --continue` comparte el grupo de procesos del `bash -lc` y tmux informa
    // `bash` como proceso en primer plano, con lo que la confirmación al cerrar (S42, story 23) no detectaría el agente.
    format!(
        "set -m; printf '\\033[2m[agm] sesion tmux recreada: {bin} {cont_args}\\033[0m\\n'; sleep {NOTICE_SECS}; \
         t=$SECONDS; {cmd} {cont_args}; rc=$?; \
         if [ $rc -ne 0 ] && [ $((SECONDS-t)) -lt {FAST_FAIL_SECS} ]; then \
         printf '\\033[2m[agm] sin conversacion previa: {bin} limpio\\033[0m\\n'; sleep {NOTICE_SECS}; exec {cmd}; fi; exit $rc"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live(n: &str) -> LiveSession {
        LiveSession {
            name: n.into(),
            cwd: "/x".into(),
        }
    }

    #[test]
    fn deteccion() {
        let l = [live("a-0"), live("a-1")];
        assert!(needs_recovery(true, "claude", "a-2", &l));
        assert!(needs_recovery(true, "claude --model x", "a-2", &[]));
        assert!(
            !needs_recovery(true, "claude", "a-1", &l),
            "viva: no se recupera"
        );
        assert!(
            !needs_recovery(false, "claude", "a-2", &l),
            "panel nuevo: claude limpio"
        );
        assert!(
            !needs_recovery(true, "bash", "a-2", &l),
            "bash muerto: shell vacio"
        );
        assert!(
            !needs_recovery(true, "bash", "a-2", &[]),
            "shell muerto: nunca --continue (story 40, R15)"
        );
        assert!(!launch_line("bash", false, &[]).contains("--continue"));
        assert!(!needs_recovery(true, "claudex", "a-2", &l));
        assert!(needs_recovery(true, "agy", "a-2", &l));
        assert!(!needs_recovery(true, "agy", "a-1", &l));
        assert_eq!(
            launch_line("agy", false, &["--resume".into(), "conv-1".into()]),
            "exec agy --resume conv-1"
        );
        assert!(launch_line("agy", true, &[]).contains("agy --continue;"));
        assert!(needs_recovery(true, "codex", "a-2", &l));
        assert!(needs_recovery(true, "opencode", "a-2", &l));
        assert_eq!(
            launch_line("codex", false, &["resume".into(), "cx-1".into()]),
            "exec codex resume cx-1"
        );
        assert_eq!(
            launch_line("opencode", false, &["--session".into(), "ses_1".into()]),
            "exec opencode --session ses_1"
        );
        let cx_rec = launch_line("codex", true, &[]);
        assert!(cx_rec.contains("codex resume --last;") && cx_rec.contains("exec codex;"));
        let oc_rec = launch_line("opencode", true, &[]);
        assert!(oc_rec.contains("opencode --continue;") && oc_rec.contains("exec opencode;"));
    }

    #[test]
    fn primer_arranque_con_resume_y_sin_args_identica() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            launch_line("claude", false, &a(&["--resume", "abc-123_X"])),
            "exec claude --resume abc-123_X"
        );
        // Regresión: sin first_args todo igual que antes; la recuperación sigue con --continue y no usa first_args.
        assert_eq!(launch_line("claude", false, &[]), "exec claude");
        let rec = launch_line("claude", true, &[]);
        assert_eq!(rec, launch_line("claude", true, &a(&["--resume", "abc"])));
        assert!(rec.contains("claude --continue;") && !rec.contains("--resume"));
        // QA 153: un comando que no es claude ignora first_args.
        assert_eq!(
            launch_line("bash", false, &a(&["--resume", "abc"])),
            "exec bash"
        );
        // Hostil: un argumento inseguro descarta todos.
        for bad in ["abc'; rm -rf ~", "../x", "a b", "$(x)", "", "a;b"] {
            assert_eq!(
                launch_line("claude", false, &a(&["--resume", bad])),
                "exec claude",
                "{bad}"
            );
        }
    }

    #[test]
    fn linea() {
        assert_eq!(launch_line("claude", false, &[]), "exec claude");
        assert_eq!(launch_line("bash", false, &[]), "exec bash");
        let l = launch_line("claude", true, &[]);
        assert!(
            l.contains("claude --continue;") && l.contains("exec claude;"),
            "{l}"
        );
        assert!(l.starts_with("set -m;"), "{l}");
    }

    /// QA 23 D2: en un panel recuperado, tmux debe informar el programa (no `bash`) como primer plano.
    #[cfg(unix)]
    #[test]
    fn el_panel_recuperado_no_se_ve_como_shell() {
        use std::os::unix::fs::PermissionsExt;
        use std::process::Command;
        if Command::new("tmux").arg("-V").output().is_err() {
            return;
        }
        let id = std::process::id();
        let d = std::env::temp_dir().join(format!("agm-rec-fg-{id}"));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("claude");
        std::fs::write(&f, "#!/bin/sh\nexec sleep 30\n").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
        let sock = format!("agmtest{id}");
        let path = format!("{}:{}", d.display(), std::env::var("PATH").unwrap());
        let line = launch_line("claude", true, &[]).replace(&format!("sleep {NOTICE_SECS};"), "");
        let ok = Command::new("tmux")
            .args([
                "-L",
                &sock,
                "new-session",
                "-d",
                "-s",
                "rec-0",
                "bash",
                "-c",
                &line,
            ])
            .env("PATH", path)
            .status()
            .unwrap()
            .success();
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let out = Command::new("tmux")
            .args(["-L", &sock])
            .args(&crate::sessions::fg_argv(&sock)[3..])
            .output()
            .unwrap();
        let _ = Command::new("tmux")
            .args(["-L", &sock, "kill-server"])
            .status();
        let _ = std::fs::remove_dir_all(&d);
        assert!(ok);
        let r = crate::sessions::parse_fg(
            &String::from_utf8_lossy(&out.stdout),
            &["rec-0".to_string()],
        );
        assert_eq!(r.len(), 1, "{r:?}");
        assert!(
            !crate::sessions::is_shell(&r[0].command),
            "tmux informa {:?}",
            r[0].command
        );
    }

    /// Ejecuta la línea con un `claude` falso en el PATH (solo Linux/WSL; en Windows lo cubre el e2e).
    #[cfg(unix)]
    fn run(script: &str) -> (i32, String) {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!(
            "agm-rec-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("claude");
        std::fs::write(&f, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("{}:{}", d.display(), std::env::var("PATH").unwrap());
        let o = std::process::Command::new("bash")
            .arg("-c")
            .arg(launch_line("claude", true, &[]))
            .env("PATH", path)
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&d);
        (
            o.status.code().unwrap(),
            String::from_utf8_lossy(&o.stdout).to_string(),
        )
    }

    #[cfg(unix)]
    #[test]
    fn continue_ok_no_relanza() {
        let (rc, out) = run("echo ARGS:$*; exit 0");
        assert_eq!(rc, 0);
        assert!(
            out.contains("ARGS:--continue")
                && !out.contains("limpio")
                && out.matches("ARGS:").count() == 1,
            "{out}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn sin_conversacion_cae_a_claude_limpio() {
        let (rc, out) = run("echo ARGS:[$*]; [ \"$1\" = --continue ] && exit 1; exit 0");
        assert_eq!(rc, 0);
        assert!(
            out.contains("ARGS:[--continue]")
                && out.contains("ARGS:[]")
                && out.contains("claude limpio"),
            "{out}"
        );
    }
}
