//! Story 177 (FR-120, S345). `tmux new -A` ignora el comando si la sesión sigue viva.
//! En una sesión recreada, solo se permite el ID exacto de ese panel. Si falta o el agente
//! lo rechaza, `remain-on-exit` conserva el mensaje y la UI ofrece elegir en Historial.
use crate::claude::AgentId;
use crate::model::LiveSession;

fn agent(cmd: &str) -> Option<AgentId> {
    let bin = cmd.split_whitespace().next()?.rsplit('/').next()?;
    match bin {
        "claude" => Some(AgentId::Claude),
        "agy" | "antigravity" => Some(AgentId::Antigravity),
        _ => crate::agents::fg_agent(bin),
    }
}

/// `true` si el comando del panel es Claude (con o sin argumentos).
pub fn is_claude_cmd(cmd: &str) -> bool {
    agent(cmd) == Some(AgentId::Claude)
}

/// Incluye agentes que todavía no admiten reanudar por ID, para no iniciarlos en limpio.
pub fn is_agent_cmd(cmd: &str) -> bool {
    agent(cmd).is_some()
}

/// Diagnóstico a partir de una instantánea. Al abrir, la decisión final corresponde a `tmux new -A`.
pub fn needs_recovery(restored: bool, cmd: &str, session: &str, live: &[LiveSession]) -> bool {
    restored && is_agent_cmd(cmd) && !live.iter().any(|l| l.name == session)
}

const MISSING: &str = "Falta un identificador válido para reanudar.";
const FAILED: &str = "No se pudo reanudar la conversación.";

/// Se admiten opciones de configuración como `claude --model x`. Si el comando ya
/// selecciona otra sesión, se usa únicamente el ejecutable con el ID del panel.
fn resume_cmd(cmd: &str) -> Option<&str> {
    if !cmd
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b" \t_./-=:+@".contains(&b))
    {
        return None;
    }
    let mut words = cmd.split_ascii_whitespace();
    let bin = words.next()?;
    let conflict = words.any(|arg| {
        matches!(
            arg.split('=').next().unwrap_or_default(),
            "--" | "resume"
                | "--continue"
                | "--last"
                | "--resume"
                | "--session"
                | "--session-id"
                | "--fork-session"
                | "--fork"
        ) || arg.starts_with("-c")
            || arg.starts_with("-r")
            || arg.starts_with("-s")
    });
    Some(if conflict { bin } else { cmd })
}

fn notice(reason: &str) -> String {
    // tmux puede desplazar la primera fila al historial al mostrar la marca de salida.
    // El atajo es reasignable. Pasarlo como dato literal de printf, nunca como formato.
    let shortcut =
        crate::shortcuts::effective(crate::shortcuts::SESSION_HISTORY).replace('\'', "'\\''");
    format!("printf '\\n[AGCIA] {reason}\\n%s\\n' 'Elige otra sesión en Historial ({shortcut}).'")
}

fn unavailable(reason: &str) -> String {
    format!("{}; exit 1", notice(reason))
}

/// Línea para `bash -lc`. La reanudación desde Historial y la de un panel restaurado usan
/// la misma validación y nunca sustituyen la conversación por una nueva.
pub fn launch_line(cmd: &str, restored: bool, first_args: &[String]) -> String {
    launch_with(cmd, restored, first_args, str::to_owned)
}

fn launch_with(
    cmd: &str,
    restored: bool,
    first_args: &[String],
    run: impl FnOnce(&str) -> String,
) -> String {
    let Some(agent) = agent(cmd) else {
        // Un shell nunca hereda los argumentos de un panel de agente. Si no se reconoce
        // el programa de una petición de reanudación, no se ejecuta a ciegas.
        let bin = cmd.split_whitespace().next().unwrap_or_default();
        if !first_args.is_empty() && !crate::sessions::is_shell(bin) {
            return unavailable(FAILED);
        }
        return format!("exec {cmd}");
    };
    if !restored && first_args.is_empty() {
        return run(&format!("exec {cmd}"));
    }
    // Solo la pareja exacta del proveedor. Un ID nunca se interpreta como opción.
    let valid = matches!(first_args, [_, id] if
        crate::history::resume_args_for(agent, id).as_deref() == Some(first_args));
    if !valid {
        return unavailable(MISSING);
    }
    let Some(cmd) = resume_cmd(cmd) else {
        return unavailable(FAILED);
    };
    let provider = run(&format!("{cmd} {} {}", first_args[0], first_args[1]));
    // El control de trabajos mantiene al agente en primer plano para tmux (S42).
    // Conservar el código del proveedor incluso cuando su mensaje no sea visible.
    let error = notice(FAILED);
    format!("set -m; {provider} || {{ rc=$?; {error}; exit \"$rc\"; }}")
}

/// Doble de QA para los agentes, incluido el caso de ID rechazado. Solo se muestra el
/// comando en el terminal de prueba. Nunca se ejecuta el proveedor ni se escribe en el log.
#[cfg(any(feature = "test-hooks", test))]
pub fn simulated_launch_line(
    cmd: &str,
    restored: bool,
    first_args: &[String],
    unavailable: Option<&str>,
) -> String {
    launch_with(cmd, restored, first_args, |line| {
        let display = line
            .strip_prefix("exec ")
            .unwrap_or(line)
            .replace('\'', "'\\''");
        let end = if first_args
            .get(1)
            .is_some_and(|id| Some(id.as_str()) == unavailable)
        {
            "false"
        } else {
            "exec bash"
        };
        format!("printf '%s\\n' '[agm-test] exec {display}'; {end}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHOOSE: &str = "Elige otra sesión en Historial (Ctrl+Shift+A).";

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
        assert!(needs_recovery(true, "codex", "a-2", &l));
        assert!(needs_recovery(true, "opencode", "a-2", &l));
        assert!(needs_recovery(true, "gemini", "a-2", &l));
    }

    #[test]
    fn nuevos_y_shell_sin_cambios() {
        assert_eq!(launch_line("claude", false, &[]), "exec claude");
        assert_eq!(launch_line("codex", false, &[]), "exec codex");
        let args = crate::history::resume_args("abc").unwrap();
        for restored in [false, true] {
            assert_eq!(launch_line("bash", restored, &args), "exec bash");
        }
    }

    #[test]
    fn historial_y_restauracion_exigen_el_id_del_proveedor() {
        for (cmd, expected) in [
            ("claude --model x", "--resume"),
            ("agy", "--resume"),
            ("codex", "resume"),
            ("codex-cli", "resume"),
            ("opencode", "--session"),
            ("opencode-cli", "--session"),
        ] {
            let args = [expected.into(), "abc-123_X".into()];
            for restored in [false, true] {
                let line = launch_line(cmd, restored, &args);
                assert!(
                    line.contains(&format!("{cmd} {expected} abc-123_X ||")),
                    "{line}"
                );
                assert!(!line.contains("--continue") && !line.contains("--last"));
                assert!(line.contains(FAILED) && line.contains(CHOOSE));
            }
        }
    }

    #[test]
    fn sin_id_o_seleccion_ambigua_no_invoca_ningun_agente() {
        let missing = launch_line("claude", true, &[]);
        assert!(missing.contains(MISSING) && missing.contains(CHOOSE));
        assert!(!missing.contains("claude"));
        for agent in ["agy", "codex", "opencode", "gemini"] {
            assert_eq!(launch_line(agent, true, &[]), missing);
        }
        for args in [
            vec!["--resume"],
            vec!["--resume", "abc", "--continue"],
            vec!["resume", "abc"],
            vec!["--resume", "fg:claude:abc"],
            vec!["--resume", "--last"],
            vec!["--resume", "a b"],
            vec!["--resume", "$(x)"],
            vec!["--resume", ""],
        ] {
            let args: Vec<_> = args.into_iter().map(str::to_owned).collect();
            assert_eq!(launch_line("claude", true, &args), missing);
            assert_eq!(launch_line("claude", false, &args), missing);
        }
        let args = crate::history::resume_args("abc").unwrap();
        for cmd in ["gemini", "codex", "opencode"] {
            assert_eq!(launch_line(cmd, true, &args), missing);
        }
        for cmd in ["claude ; echo", "unknown"] {
            assert_eq!(launch_line(cmd, true, &args), unavailable(FAILED));
        }
    }

    #[test]
    fn el_id_exacto_prevalece_sobre_selectores_del_comando() {
        let args = crate::history::resume_args("conv-A").unwrap();
        for cmd in [
            "claude --continue",
            "claude -c",
            "claude --resume=other",
            "claude -rother",
        ] {
            assert_eq!(
                launch_line(cmd, true, &args),
                launch_line("claude", true, &args)
            );
        }
        let args = crate::history::resume_args_for(AgentId::Codex, "conv-B").unwrap();
        assert_eq!(
            launch_line("codex resume --last", true, &args),
            launch_line("codex", true, &args)
        );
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
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("claude");
        std::fs::write(&f, "#!/bin/sh\nexec sleep 30\n").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
        let sock = format!("agmtest-{}", crate::empty::new_nonce());
        let line = launch_line(
            f.to_str().unwrap(),
            true,
            &crate::history::resume_args("conv-1").unwrap(),
        );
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

    #[cfg(unix)]
    fn run(cwd: &std::path::Path, line: &str) -> (i32, String) {
        let out = std::process::Command::new("/bin/bash")
            .arg("-c")
            .arg(line)
            .current_dir(cwd)
            .env("PATH", cwd)
            .output()
            .unwrap();
        (
            out.status.code().unwrap(),
            String::from_utf8(out.stdout).unwrap(),
        )
    }

    /// Mismo proyecto, dos paneles con su propio ID. Un tercer ID no está disponible y
    /// el cuarto panel carece de ID. El doble registra todos los intentos de lanzamiento.
    #[cfg(unix)]
    #[test]
    fn mismo_cwd_dos_ids_y_error_sin_sustitucion() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("claude");
        std::fs::write(
            &file,
            r#"#!/bin/sh
echo "$*" >> invocaciones
echo "ARGS:$*"
[ "$2" != "no-disponible" ] || exit 23
"#,
        )
        .unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        let resume = |id| {
            let args = crate::history::resume_args(id).unwrap_or_default();
            run(d.path(), &launch_line("claude", true, &args))
        };
        for id in ["conv-A", "conv-B"] {
            assert_eq!(resume(id), (0, format!("ARGS:--resume {id}\n")));
        }
        let (rc, out) = resume("no-disponible");
        assert_eq!(rc, 23);
        assert!(out.contains(FAILED) && out.contains(CHOOSE), "{out}");
        let (rc, out) = resume("");
        assert_ne!(rc, 0);
        assert!(out.contains(MISSING) && out.contains(CHOOSE), "{out}");
        let log = std::fs::read_to_string(d.path().join("invocaciones")).unwrap();
        assert_eq!(
            log,
            "--resume conv-A\n--resume conv-B\n--resume no-disponible\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn doble_qa_informa_el_rechazo_sin_abrir_otra_sesion() {
        let d = tempfile::tempdir().unwrap();
        let args = crate::history::resume_args_for(AgentId::Codex, "conv-X").unwrap();
        let line = simulated_launch_line("codex", true, &args, Some("conv-X"));
        let (rc, out) = run(d.path(), &line);
        assert_ne!(rc, 0);
        assert!(out.contains("[agm-test] exec codex resume conv-X"), "{out}");
        assert!(out.contains(FAILED) && out.contains(CHOOSE), "{out}");
    }
}
