//! Story 08, ronda 3: nombres de carpeta hostiles contra `wsl.exe` real (ejecutar en Windows: `cargo.exe test -p agm-core`).
//! Ninguna ruta pasa por un shell: `--exec` + `--cd` + `tmux set-option` encadenado. Se comprueba que no se crea
//! ningún fichero centinela, que `test -d` acepta la carpeta real, que `@agm_cwd` queda idéntico a la ruta y que
//! la pestaña (shell) abre en esa carpeta. Sockets tmux propios; carpetas en `/tmp/agm-hostile-<pid>` (se borran).
#![cfg(windows)]
use agm_core::conpty::{validate_cwd, ConPty, ConptyApi};
use agm_core::pty::{tmux_argv_cwd, Command, Spec};
use agm_core::session::TermSession;
use agm_core::wsl::exec_command;
use std::time::{Duration, Instant};

const DISTRO: &str = "Ubuntu";

fn run(args: &[&str]) -> (bool, String) {
    let o = exec_command(DISTRO, args).output().expect("wsl.exe");
    (o.status.success(), String::from_utf8_lossy(&o.stdout).to_string())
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

fn names(sent: &str) -> Vec<String> {
    vec![
        format!("c$(touch {sent}/pwn1) d"),
        format!("bt`touch {sent}/pwn2`x"),
        format!("dq\"$(touch {sent}/pwn3)\"x y"),
        "home$HOME".into(),
        "q\"uo".into(),
        "back\\slash".into(),
        "trail\\".into(),
        "s'q".into(),
        "semi;colon".into(),
        "end;".into(),
        "pipe|x".into(),
        "dol$a|b$".into(),
        "amp&x".into(),
        "ha#sh".into(),
        "ñandú 日本".into(),
        "sp ace".into(),
        "-guion".into(),
        "hex:dolar$".into(),
    ]
}

fn wait_file(path: &str, want: &str) {
    let t = Instant::now();
    loop {
        let (ok, out) = run(&["cat", path]);
        if ok && out == want {
            return;
        }
        assert!(t.elapsed() < Duration::from_secs(20), "timeout: {path} = {out:?}, esperado {want:?}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn nombres_hostiles_no_inyectan_y_abren_en_su_carpeta() {
    let pid = std::process::id();
    let base = Base { dir: format!("/tmp/agm-hostile-{pid}"), sock: format!("agm-test-{pid}-h") };
    let sent = format!("{}/sentinelas", base.dir);
    assert!(run(&["mkdir", "-p", &sent]).0);
    let api = ConptyApi::load().expect("conpty.dll (scripts/fetch-conpty.sh)");
    for (i, n) in names(&sent).iter().enumerate() {
        let dir = format!("{}/{n}", base.dir);
        assert!(run(&["mkdir", "-p", "--", &dir]).0, "mkdir {dir}");
        // 1) test -d acepta la carpeta real (con espacios, $, comillas...) y rechaza una inexistente
        validate_cwd(DISTRO, &dir).unwrap_or_else(|e| panic!("validate_cwd rechaza {dir:?}: {e}"));
        assert!(validate_cwd(DISTRO, &format!("{dir}/no-existe")).is_err(), "{dir:?}");
        // 2) con tmux: @agm_cwd = la ruta exacta y el shell abre en ella
        let sess = format!("h{i}");
        let out = format!("{}/pwd-{i}", base.dir);
        let argv = tmux_argv_cwd(&base.sock, None, &sess, &dir, &["bash", "--norc", "-i"]);
        let spec = Spec::new(100, 30, dir.clone(), argv);
        let s = TermSession::open(100, 30, Box::new({
            let api = api.clone();
            move |d, e| ConPty::open(&api, &spec, d, e)
        }))
        .unwrap_or_else(|e| panic!("abrir {dir:?}: {e}"));
        let t = Instant::now();
        while !s.screen_text().contains('$') {
            assert!(t.elapsed() < Duration::from_secs(20), "sin prompt en {dir:?}:\n{}", s.screen_text());
            std::thread::sleep(Duration::from_millis(50));
        }
        s.write(format!("printf %s \"$PWD\" > {out}\r").as_bytes());
        wait_file(&out, &dir);
        let (ok, cwd_opt) = run(&["tmux", "-L", &base.sock, "show-option", "-v", "-t", &format!("={sess}:"), "@agm_cwd"]);
        assert!(ok);
        assert_eq!(agm_core::wsl::decode_cwd(cwd_opt.strip_suffix('\n').unwrap()), dir, "@agm_cwd distinto de la ruta");
        if !dir.contains('$') && !dir.contains('|') {
            assert_eq!(cwd_opt.strip_suffix('\n').unwrap(), dir, "@agm_cwd debe ser la ruta literal");
        }
        s.send(Command::Close);
        // 3) sin tmux: `--cd` + `--exec` abren en la carpeta
        let out2 = format!("{}/nt-{i}", base.dir);
        let spec = Spec::new(100, 30, dir.clone(), vec!["bash".into(), "-c".into(), format!("printf %s \"$PWD\" > {out2}")]);
        let s2 = TermSession::open(100, 30, Box::new({
            let api = api.clone();
            move |d, e| ConPty::open(&api, &spec, d, e)
        }))
        .unwrap();
        wait_file(&out2, &dir);
        s2.send(Command::Close);
    }
    // 4) ningún comando inyectado
    let (_, ls) = run(&["ls", "-A", &sent]);
    assert_eq!(ls.trim(), "", "se crearon ficheros centinela: {ls}");
    // 5) la lista de sesiones vivas ve las carpetas (salvo `|`, que el formato no admite y falla seguro)
    let (_, live) = run(&["tmux", "-L", &base.sock, "list-sessions", "-F", agm_core::model::LIVE_FORMAT]);
    let live = agm_core::model::parse_live(&live);
    let dq = format!("{}/home$HOME", base.dir);
    assert!(live.iter().any(|l| l.cwd == dq), "live: {live:?}");
}

/// Story 09: dividir paneles en carpetas hostiles. Cada panel es una sesión propia (`pick_free_session`) abierta con
/// el mismo `tmux_argv_cwd`; cerrar un panel mata solo su sesión (`=nombre` por `tmux_arg`). Sin centinelas.
#[test]
fn paneles_en_carpetas_hostiles_no_inyectan() {
    let pid = std::process::id();
    let base = Base { dir: format!("/tmp/agm-hostile-{pid}-p"), sock: format!("agm-test-{pid}-p") };
    let sent = format!("{}/sentinelas", base.dir);
    assert!(run(&["mkdir", "-p", &sent]).0);
    let api = ConptyApi::load().expect("conpty.dll (scripts/fetch-conpty.sh)");
    let open = |sess: &str, dir: &str| {
        let argv = tmux_argv_cwd(&base.sock, None, sess, dir, &["bash", "--norc", "-i"]);
        let spec = Spec::new(100, 30, dir.to_string(), argv);
        let s = TermSession::open(100, 30, Box::new({
            let api = api.clone();
            move |d, e| ConPty::open(&api, &spec, d, e)
        }))
        .unwrap_or_else(|e| panic!("abrir {dir:?}: {e}"));
        let t = Instant::now();
        while !s.screen_text().contains('$') {
            assert!(t.elapsed() < Duration::from_secs(20), "sin prompt en {dir:?}:\n{}", s.screen_text());
            std::thread::sleep(Duration::from_millis(50));
        }
        s
    };
    let live_now = || {
        let (_, l) = run(&["tmux", "-L", &base.sock, "list-sessions", "-F", agm_core::model::LIVE_FORMAT]);
        agm_core::model::parse_live(&l)
    };
    let all = names(&sent);
    // `|` no cabe en el formato de list-sessions (falla seguro): se prueban los demás
    for (i, n) in all.iter().enumerate().filter(|(_, n)| !n.contains('|')) {
        let dir = format!("{}/{n}", base.dir);
        assert!(run(&["mkdir", "-p", "--", &dir]).0, "mkdir {dir}");
        let slug = agm_core::model::session_slug(&agm_core::model::project_name(&dir));
        // pestaña (n=0) y dos paneles, como hace el flujo real
        let mut used: Vec<String> = vec![];
        let mut sessions = vec![];
        for _ in 0..3 {
            let refs: Vec<&str> = used.iter().map(String::as_str).collect();
            let sess = agm_core::model::pick_free_session(&slug, &dir, &refs, &live_now());
            assert!(agm_core::model::valid_session(&sess), "sesion invalida {sess:?} para {dir:?}");
            let s = open(&sess, &dir);
            let out = format!("{}/pp-{i}-{}", base.dir, sessions.len());
            s.write(format!("printf %s \"$PWD\" > {out}\r").as_bytes());
            wait_file(&out, &dir);
            let (ok, cwd_opt) = run(&["tmux", "-L", &base.sock, "show-option", "-v", "-t", &format!("={sess}:"), "@agm_cwd"]);
            assert!(ok);
            assert_eq!(agm_core::wsl::decode_cwd(cwd_opt.strip_suffix('\n').unwrap()), dir, "@agm_cwd del panel {sess}");
            used.push(sess.clone());
            sessions.push((sess, s));
        }
        // cerrar el panel 1: mata solo su sesión, con el mismo `=nombre` que usa la app
        let (dead, s) = sessions.remove(1);
        s.send(Command::Close);
        let target = agm_core::wsl::tmux_arg(&format!("={dead}"));
        assert!(exec_command(DISTRO, &["tmux", "-L", &base.sock, "kill-session", "-t", &target]).status().unwrap().success());
        let live: Vec<String> = live_now().into_iter().map(|l| l.name).collect();
        assert!(!live.contains(&dead), "{dead} sigue viva");
        for (o, _) in &sessions {
            assert!(live.contains(o), "{o} no debia morir al cerrar {dead}");
        }
        for (_, s) in sessions {
            s.send(Command::Close);
        }
    }
    let (_, ls) = run(&["ls", "-A", &sent]);
    assert_eq!(ls.trim(), "", "se crearon ficheros centinela: {ls}");
}
