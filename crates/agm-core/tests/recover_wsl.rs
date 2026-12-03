//! Story 11 (FR-10), e2e real contra WSL+tmux (ejecutar en Windows: `cargo.exe test -p agm-core --test recover_wsl`).
//! Socket tmux y carpetas propios (`agm-test-<pid>-rec`, `/tmp/agm-rec-<pid>`): nunca toca el socket `agm` del usuario.
//! `claude` es un script falso (ruta absoluta como `cmd`, nunca se instala en el PATH) que anota sus argumentos y su cwd.
//! Simula `wsl --shutdown` con `tmux kill-server` (misma consecuencia: las sesiones desaparecen) y reabre 6 paneles a la vez.
#![cfg(windows)]
use agm_core::conpty::{ConPty, ConptyApi};
use agm_core::model::{parse_live, LIVE_FORMAT};
use agm_core::pty::{tmux_argv_cwd, Command, Spec};
use agm_core::recover::{launch_line, needs_recovery};
use agm_core::session::TermSession;
use agm_core::wsl::exec_command;
use std::time::{Duration, Instant};

const DISTRO: &str = "Ubuntu";

fn run(args: &[&str]) -> (bool, String) {
    let o = exec_command(DISTRO, args).output().expect("wsl.exe");
    (
        o.status.success(),
        String::from_utf8_lossy(&o.stdout).to_string(),
    )
}

struct Base {
    dir: String,
    sock: String,
}
impl Drop for Base {
    fn drop(&mut self) {
        let _ = exec_command(DISTRO, &["tmux", "-L", &self.sock, "kill-server"]).output();
        let _ = exec_command(DISTRO, &["rm", "-rf", &self.dir]).output();
    }
}

fn live(sock: &str) -> Vec<agm_core::model::LiveSession> {
    parse_live(&run(&["tmux", "-L", sock, "list-sessions", "-F", LIVE_FORMAT]).1)
}

fn wait<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let t = Instant::now();
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(
            t.elapsed() < Duration::from_secs(40),
            "timeout esperando {what}"
        );
        std::thread::sleep(Duration::from_millis(150));
    }
}

#[test]
fn seis_sesiones_muertas_se_recuperan_sin_colisiones() {
    let pid = std::process::id();
    let base = Base {
        dir: format!("/tmp/agm-rec-{pid}"),
        sock: format!("agm-test-{pid}-rec"),
    };
    let (log, fake) = (
        format!("{}/log", base.dir),
        format!("{}/fakeclaude", base.dir),
    );
    assert!(run(&["mkdir", "-p", &base.dir]).0);
    // claude falso: anota "<cwd>|<args>"; con `--continue` falla si la carpeta tiene `.noconv` (sin conversación previa)
    let script = format!("#!/bin/sh\necho \"$PWD|$*\" >> {log}\nif [ \"$1\" = --continue ] && [ -f .noconv ]; then exit 1; fi\nexec sleep 600\n");
    assert!(
        run(&[
            "bash",
            "-c",
            &format!("printf '%s' \"$1\" > {fake} && chmod +x {fake}"),
            "x",
            &script
        ])
        .0
    );
    let api = ConptyApi::load().expect("conpty.dll (scripts/fetch-conpty.sh)");

    let dirs: Vec<String> = ["uno", "dos tres", "cu$atro", "cin\"co", "seis;", "ñandú"]
        .iter()
        .map(|n| format!("{}/{n}", base.dir))
        .collect();
    for d in &dirs {
        assert!(run(&["mkdir", "-p", "--", d]).0, "mkdir {d}");
    }
    assert!(run(&["touch", &format!("{}/.noconv", dirs[1])]).0); // la 2.ª no tiene conversación
    let sessions: Vec<String> = (0..6).map(|i| format!("rec-{i}")).collect();

    // Abre un panel como la app: `tmux new -A -s` + `@agm_cwd`, con la línea de lanzamiento de `recover`.
    let open = |sess: &str, dir: &str, cmd: &str, recover: bool| {
        let line = launch_line(cmd, recover, &[]);
        let argv = tmux_argv_cwd(&base.sock, None, sess, dir, &["bash", "-lc", &line]);
        let spec = Spec::new(100, 30, dir.to_string(), argv);
        let api = api.clone();
        TermSession::open(
            100,
            30,
            Box::new(move |d, e| ConPty::open(&api, &spec, d, e)),
        )
        .expect("abrir")
    };

    // 1) estado "normal": 6 sesiones vivas (claude nuevo, sin --continue) + un panel bash
    let first: Vec<_> = sessions
        .iter()
        .zip(&dirs)
        .map(|(s, d)| open(s, d, &fake, false))
        .collect();
    let bash0 = open("rec-bash", &dirs[0], "bash", false);
    wait("6 sesiones iniciales", || {
        (live(&base.sock).len() == 7).then_some(())
    });
    wait("log inicial", || {
        (run(&["wc", "-l", &log]).1.trim_start().starts_with('6')).then_some(())
    });
    // al reabrir con las sesiones vivas NO se recupera nada (se reengancha)
    let l = live(&base.sock);
    assert!(sessions
        .iter()
        .all(|s| !needs_recovery(true, "claude", s, &l)));
    for s in first.iter().chain(std::iter::once(&bash0)) {
        s.send(Command::Close);
    }
    drop(first);
    drop(bash0);

    // 2) "wsl --shutdown": el servidor tmux muere y con él todas las sesiones
    run(&["tmux", "-L", &base.sock, "kill-server"]);
    wait("servidor muerto", || {
        live(&base.sock).is_empty().then_some(())
    });
    run(&["rm", "-f", &log]);
    let l = live(&base.sock);
    for s in &sessions {
        assert!(
            needs_recovery(true, "claude", s, &l),
            "{s} debe detectarse como muerta"
        );
    }
    assert!(
        !needs_recovery(true, "bash", "rec-bash", &l),
        "bash muerto: sin recuperacion"
    );

    // 3) reapertura simultánea de las 6 + el bash muerto
    let t0 = Instant::now();
    let handles: Vec<_> = sessions
        .iter()
        .cloned()
        .zip(dirs.iter().cloned())
        .map(|(s, d)| {
            let (fake, sock, api) = (fake.clone(), base.sock.clone(), api.clone());
            std::thread::spawn(move || {
                let line = launch_line(&fake, true, &[]);
                let argv = tmux_argv_cwd(&sock, None, &s, &d, &["bash", "-lc", &line]);
                let spec = Spec::new(100, 30, d.clone(), argv);
                TermSession::open(
                    100,
                    30,
                    Box::new(move |dd, e| ConPty::open(&api, &spec, dd, e)),
                )
                .expect("abrir")
            })
        })
        .collect();
    let bash = open("rec-bash", &dirs[0], "bash", false);
    let panes: Vec<TermSession> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    wait("6+1 sesiones recreadas", || {
        (live(&base.sock).len() == 7).then_some(())
    });
    let elapsed = t0.elapsed();

    // cada panel claude lanzó `--continue` en su cwd (la 2.ª además cayó a claude limpio)
    let lines: Vec<String> = wait("7 lineas de log", || {
        let out = run(&["cat", &log]).1;
        let v: Vec<String> = out.lines().map(String::from).collect();
        (v.len() >= 7).then_some(v)
    });
    for (i, d) in dirs.iter().enumerate() {
        assert!(
            lines.contains(&format!("{d}|--continue")),
            "falta --continue en {d}: {lines:?}"
        );
        let clean = lines.contains(&format!("{d}|"));
        assert_eq!(
            clean,
            i == 1,
            "claude limpio solo donde no hay conversacion ({d}): {lines:?}"
        );
    }
    assert_eq!(lines.len(), 7, "{lines:?}");
    // sin colisiones: 6 nombres distintos + bash, cada uno con su cwd
    let l = live(&base.sock);
    let mut names: Vec<_> = l.iter().map(|x| x.name.clone()).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 7, "{l:?}");
    for (s, d) in sessions.iter().zip(&dirs) {
        assert_eq!(&l.iter().find(|x| &x.name == s).unwrap().cwd, d);
    }
    // aviso discreto visible en el panel
    for (i, p) in panes.iter().enumerate() {
        wait(&format!("aviso en panel {i}"), || {
            p.screen_text()
                .contains("sesion tmux recreada")
                .then_some(())
        });
    }
    // el panel bash es un shell vacío: sin aviso, sin claude, comando de panel = bash
    let cmd = run(&[
        "tmux",
        "-L",
        &base.sock,
        "display-message",
        "-p",
        "-t",
        "=rec-bash:",
        "#{pane_current_command}",
    ])
    .1;
    assert!(
        cmd.trim().ends_with("bash"),
        "pane_current_command = {cmd:?}"
    );
    assert!(
        !bash.screen_text().contains("[agm]"),
        "{}",
        bash.screen_text()
    );
    println!(
        "recuperacion de 6 sesiones + bash: {} ms hasta 7 sesiones vivas",
        elapsed.as_millis()
    );
    for p in panes.iter().chain(std::iter::once(&bash)) {
        p.send(Command::Close);
    }
}
