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
        assert!(
            t.elapsed() < Duration::from_secs(20),
            "timeout: {path} = {out:?}, esperado {want:?}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn nombres_hostiles_no_inyectan_y_abren_en_su_carpeta() {
    let pid = std::process::id();
    let base = Base {
        dir: format!("/tmp/agm-hostile-{pid}"),
        sock: format!("agm-test-{pid}-h"),
    };
    let sent = format!("{}/sentinelas", base.dir);
    assert!(run(&["mkdir", "-p", &sent]).0);
    let api = ConptyApi::load().expect("conpty.dll (scripts/fetch-conpty.sh)");
    for (i, n) in names(&sent).iter().enumerate() {
        let dir = format!("{}/{n}", base.dir);
        assert!(run(&["mkdir", "-p", "--", &dir]).0, "mkdir {dir}");
        // 1) test -d acepta la carpeta real (con espacios, $, comillas...) y rechaza una inexistente
        validate_cwd(DISTRO, &dir).unwrap_or_else(|e| panic!("validate_cwd rechaza {dir:?}: {e}"));
        assert!(
            validate_cwd(DISTRO, &format!("{dir}/no-existe")).is_err(),
            "{dir:?}"
        );
        // 2) con tmux: @agm_cwd = la ruta exacta y el shell abre en ella
        let sess = format!("h{i}");
        let out = format!("{}/pwd-{i}", base.dir);
        let argv = tmux_argv_cwd(&base.sock, None, &sess, &dir, &["bash", "--norc", "-i"]);
        let spec = Spec::new(100, 30, dir.clone(), argv);
        let s = TermSession::open(
            100,
            30,
            Box::new({
                let api = api.clone();
                move |d, e| ConPty::open(&api, &spec, d, e)
            }),
        )
        .unwrap_or_else(|e| panic!("abrir {dir:?}: {e}"));
        let t = Instant::now();
        while !s.screen_text().contains('$') {
            assert!(
                t.elapsed() < Duration::from_secs(20),
                "sin prompt en {dir:?}:\n{}",
                s.screen_text()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        s.write(format!("printf %s \"$PWD\" > {out}\r").as_bytes());
        wait_file(&out, &dir);
        let (ok, cwd_opt) = run(&[
            "tmux",
            "-L",
            &base.sock,
            "show-option",
            "-v",
            "-t",
            &format!("={sess}:"),
            "@agm_cwd",
        ]);
        assert!(ok);
        assert_eq!(
            agm_core::wsl::decode_cwd(cwd_opt.strip_suffix('\n').unwrap()),
            dir,
            "@agm_cwd distinto de la ruta"
        );
        if !dir.contains('$') && !dir.contains('|') {
            assert_eq!(
                cwd_opt.strip_suffix('\n').unwrap(),
                dir,
                "@agm_cwd debe ser la ruta literal"
            );
        }
        s.send(Command::Close);
        // 3) sin tmux: `--cd` + `--exec` abren en la carpeta
        let out2 = format!("{}/nt-{i}", base.dir);
        let spec = Spec::new(
            100,
            30,
            dir.clone(),
            vec![
                "bash".into(),
                "-c".into(),
                format!("printf %s \"$PWD\" > {out2}"),
            ],
        );
        let s2 = TermSession::open(
            100,
            30,
            Box::new({
                let api = api.clone();
                move |d, e| ConPty::open(&api, &spec, d, e)
            }),
        )
        .unwrap();
        wait_file(&out2, &dir);
        s2.send(Command::Close);
    }
    // 4) ningún comando inyectado
    let (_, ls) = run(&["ls", "-A", &sent]);
    assert_eq!(ls.trim(), "", "se crearon ficheros centinela: {ls}");
    // 5) la lista de sesiones vivas ve las carpetas (salvo `|`, que el formato no admite y falla seguro)
    let (_, live) = run(&[
        "tmux",
        "-L",
        &base.sock,
        "list-sessions",
        "-F",
        agm_core::model::LIVE_FORMAT,
    ]);
    let live = agm_core::model::parse_live(&live);
    let dq = format!("{}/home$HOME", base.dir);
    assert!(live.iter().any(|l| l.cwd == dq), "live: {live:?}");
}

/// Story 09: dividir paneles en carpetas hostiles. Cada panel es una sesión propia (`pick_free_session`) abierta con
/// el mismo `tmux_argv_cwd`; cerrar un panel mata solo su sesión (`=nombre` por `tmux_arg`). Sin centinelas.
#[test]
fn paneles_en_carpetas_hostiles_no_inyectan() {
    let pid = std::process::id();
    let base = Base {
        dir: format!("/tmp/agm-hostile-{pid}-p"),
        sock: format!("agm-test-{pid}-p"),
    };
    let sent = format!("{}/sentinelas", base.dir);
    assert!(run(&["mkdir", "-p", &sent]).0);
    let api = ConptyApi::load().expect("conpty.dll (scripts/fetch-conpty.sh)");
    let open = |sess: &str, dir: &str| {
        let argv = tmux_argv_cwd(&base.sock, None, sess, dir, &["bash", "--norc", "-i"]);
        let spec = Spec::new(100, 30, dir.to_string(), argv);
        let s = TermSession::open(
            100,
            30,
            Box::new({
                let api = api.clone();
                move |d, e| ConPty::open(&api, &spec, d, e)
            }),
        )
        .unwrap_or_else(|e| panic!("abrir {dir:?}: {e}"));
        let t = Instant::now();
        while !s.screen_text().contains('$') {
            assert!(
                t.elapsed() < Duration::from_secs(20),
                "sin prompt en {dir:?}:\n{}",
                s.screen_text()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        s
    };
    let live_now = || {
        let (_, l) = run(&[
            "tmux",
            "-L",
            &base.sock,
            "list-sessions",
            "-F",
            agm_core::model::LIVE_FORMAT,
        ]);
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
            assert!(
                agm_core::model::valid_session(&sess),
                "sesion invalida {sess:?} para {dir:?}"
            );
            let s = open(&sess, &dir);
            let out = format!("{}/pp-{i}-{}", base.dir, sessions.len());
            s.write(format!("printf %s \"$PWD\" > {out}\r").as_bytes());
            wait_file(&out, &dir);
            let (ok, cwd_opt) = run(&[
                "tmux",
                "-L",
                &base.sock,
                "show-option",
                "-v",
                "-t",
                &format!("={sess}:"),
                "@agm_cwd",
            ]);
            assert!(ok);
            assert_eq!(
                agm_core::wsl::decode_cwd(cwd_opt.strip_suffix('\n').unwrap()),
                dir,
                "@agm_cwd del panel {sess}"
            );
            used.push(sess.clone());
            sessions.push((sess, s));
        }
        // cerrar el panel 1: mata solo su sesión, con el mismo `=nombre` que usa la app
        let (dead, s) = sessions.remove(1);
        s.send(Command::Close);
        let target = agm_core::wsl::tmux_arg(&format!("={dead}"));
        assert!(exec_command(
            DISTRO,
            &["tmux", "-L", &base.sock, "kill-session", "-t", &target]
        )
        .status()
        .unwrap()
        .success());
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

/// Story 10: sesiones de panel restauradas desde `state.json`. El layout guardado es input no fiable: sus nombres de
/// sesión pasan por `Workspace::from_state_checked` (se regeneran los no válidos o repetidos) y solo entonces se
/// abren con `tmux_argv_cwd` y se matan con `=nombre` (`tmux_arg`). Ningún centinela, ninguna sesión hostil viva.
#[test]
fn sesiones_de_panel_restauradas_hostiles_no_inyectan() {
    use agm_core::state::{LayoutState, NodeState, PaneState, State, TabState};
    let pid = std::process::id();
    let base = Base {
        dir: format!("/tmp/agm-hostile-{pid}-r"),
        sock: format!("agm-test-{pid}-r"),
    };
    let sent = format!("{}/sentinelas", base.dir);
    let dir = format!("{}/proy", base.dir);
    assert!(run(&["mkdir", "-p", &sent, &dir]).0);
    let hostiles = [
        format!("#(touch {sent}/pwn1)-1"),
        format!("$(touch {sent}/pwn2)"),
        format!("`touch {sent}/pwn3`-2"),
        "a;b".to_string(),
        "x y".to_string(),
        "-t".to_string(),
        "proy-1".to_string(), // repetida con la de otro panel
        "proy-1".to_string(),
    ];
    let n = hostiles.len() as u32;
    // árbol en cadena (profundidad n-1) con una sesión hostil por panel; la de la pestaña (`proy-1`) también va en el layout
    let mut root = NodeState::Leaf { id: 0 };
    for i in 1..n {
        root = NodeState::Split {
            axis: "h".into(),
            ratio: 500_000,
            a: Box::new(root),
            b: Box::new(NodeState::Leaf { id: i }),
        };
    }
    let layout = LayoutState {
        root,
        focus: 0,
        next: n,
        panes: hostiles
            .iter()
            .enumerate()
            .map(|(i, s)| PaneState {
                id: i as u32,
                session: s.clone(),
                kind: "bash".into(),
                ..Default::default()
            })
            .collect(),
        maximized: None,
    };
    let st = State {
        tabs: vec![TabState {
            project: "proy".into(),
            cwd: dir.clone(),
            origin: dir.clone(),
            session: "proy-1".into(),
            cmd: "bash".into(),
            layout: Some(layout),
            file: None,
            split: None,
            ..TabState::default()
        }],
        ..State::default()
    };
    let (ws, warns) = agm_core::model::Workspace::from_state_checked(&st);
    assert!(
        warns.len() >= 6,
        "deben avisar las sesiones no válidas o repetidas: {warns:?}"
    );
    let panes = &ws.tabs[0]
        .layout
        .as_ref()
        .expect("el layout es coherente y se conserva")
        .panes;
    let names: Vec<&str> = panes.iter().map(|p| p.session.as_str()).collect();
    let mut uniq = names.clone();
    uniq.sort_unstable();
    uniq.dedup();
    assert_eq!(uniq.len(), names.len(), "sesiones repetidas: {names:?}");
    assert!(
        names.iter().all(|s| agm_core::model::valid_session(s)),
        "sesión no válida tras sanear: {names:?}"
    );
    // abrirlas como hace la restauración real
    let api = ConptyApi::load().expect("conpty.dll (scripts/fetch-conpty.sh)");
    let mut open = vec![];
    for sess in &names {
        let argv = tmux_argv_cwd(&base.sock, None, sess, &dir, &["bash", "--norc", "-i"]);
        let spec = Spec::new(100, 30, dir.clone(), argv);
        let s = TermSession::open(
            100,
            30,
            Box::new({
                let api = api.clone();
                move |d, e| ConPty::open(&api, &spec, d, e)
            }),
        )
        .unwrap_or_else(|e| panic!("abrir {sess:?}: {e}"));
        let t = Instant::now();
        while !s.screen_text().contains('$') {
            assert!(
                t.elapsed() < Duration::from_secs(20),
                "sin prompt en {sess:?}:\n{}",
                s.screen_text()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        open.push(s);
    }
    let (_, l) = run(&[
        "tmux",
        "-L",
        &base.sock,
        "list-sessions",
        "-F",
        agm_core::model::LIVE_FORMAT,
    ]);
    let mut live: Vec<String> = agm_core::model::parse_live(&l)
        .into_iter()
        .map(|l| l.name)
        .collect();
    live.sort();
    let mut want: Vec<String> = names.iter().map(|s| s.to_string()).collect();
    want.sort();
    assert_eq!(
        live, want,
        "las sesiones vivas son exactamente las saneadas"
    );
    // matar una con `=nombre`: solo muere esa
    let dead = names[3];
    let target = agm_core::wsl::tmux_arg(&format!("={dead}"));
    assert!(exec_command(
        DISTRO,
        &["tmux", "-L", &base.sock, "kill-session", "-t", &target]
    )
    .status()
    .unwrap()
    .success());
    let (_, l) = run(&[
        "tmux",
        "-L",
        &base.sock,
        "list-sessions",
        "-F",
        agm_core::model::LIVE_FORMAT,
    ]);
    let live: Vec<String> = agm_core::model::parse_live(&l)
        .into_iter()
        .map(|l| l.name)
        .collect();
    assert_eq!(live.len(), names.len() - 1);
    assert!(!live.iter().any(|s| s == dead));
    for s in open {
        s.send(Command::Close);
    }
    let (_, ls) = run(&["ls", "-A", &sent]);
    assert_eq!(ls.trim(), "", "se crearon ficheros centinela: {ls}");
}

// ---------------------------------------------------------------------------------------------------------------
// Story 19 (FR-25): cerrar pestaña mata las sesiones de sus paneles; cancelar el modo copia. Prefijo de socket `dev19-`.

fn live_names(sock: &str) -> Vec<String> {
    let (_, l) = run(&[
        "tmux",
        "-L",
        sock,
        "list-sessions",
        "-F",
        agm_core::model::LIVE_FORMAT,
    ]);
    let mut v: Vec<String> = agm_core::model::parse_live(&l)
        .into_iter()
        .map(|l| l.name)
        .collect();
    v.sort();
    v
}

/// Abre una sesión tmux real cuyo proceso de panel es `sleep <marca>` (la marca permite contar procesos huérfanos).
fn open_sleeper(
    api: &std::sync::Arc<ConptyApi>,
    sock: &str,
    sess: &str,
    dir: &str,
    mark: &str,
) -> TermSession {
    let argv = tmux_argv_cwd(sock, None, sess, dir, &["sleep", mark]);
    let spec = Spec::new(100, 30, dir.to_string(), argv);
    let s = TermSession::open(
        100,
        30,
        Box::new({
            let api = api.clone();
            move |d, e| ConPty::open(&api, &spec, d, e)
        }),
    )
    .unwrap_or_else(|e| panic!("abrir {sess:?} en {dir:?}: {e}"));
    let t = Instant::now();
    while !live_names(sock).contains(&sess.to_string()) {
        assert!(
            t.elapsed() < Duration::from_secs(20),
            "la sesión {sess} no aparece en tmux"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    s
}

fn count_procs(pattern: &str) -> usize {
    let (_, o) = run(&["pgrep", "-f", "-x", "-c", "--", pattern]);
    o.trim().parse().unwrap_or(0)
}

/// Cerrar una pestaña con 3 paneles (carpetas con nombres hostiles): `close_sessions` + `kill_session` reales matan SOLO
/// las 3 sesiones (no una vecina), sin procesos `sleep` huérfanos; mientras el kill está en vuelo el nombre no se reutiliza;
/// un nombre de sesión hostil no ejecuta nada (ni se mata nada con él).
#[test]
fn cerrar_pestana_mata_sus_sesiones_en_carpetas_y_nombres_hostiles() {
    use agm_core::sessions::{close_sessions, kill_session, KillTracker, Killer};
    use std::sync::{mpsc, Arc, Mutex};
    let pid = std::process::id();
    let base = Base {
        dir: format!("/tmp/dev19-hostile-{pid}-k"),
        sock: format!("dev19-{pid}-k"),
    };
    let sent = format!("{}/sentinelas", base.dir);
    assert!(run(&["mkdir", "-p", &sent]).0);
    let api = ConptyApi::load().expect("conpty.dll (scripts/fetch-conpty.sh)");
    let mark = format!("7{pid}");
    let all = names(&sent);
    for (k, n) in all
        .iter()
        .enumerate()
        .filter(|(_, n)| !n.contains('|'))
        .take(8)
    {
        let dir = format!("{}/{n}", base.dir);
        assert!(run(&["mkdir", "-p", "--", &dir]).0, "mkdir {dir}");
        let slug = agm_core::model::session_slug(&agm_core::model::project_name(&dir));
        // sesión vecina (otra pestaña) que NO debe morir
        let other = format!("vecina-{k}");
        let _o = open_sleeper(&api, &base.sock, &other, &dir, &mark);
        // pestaña = 3 paneles
        let (mut used, mut ptys) = (vec![], vec![]);
        for _ in 0..3 {
            let refs: Vec<&str> = used.iter().map(String::as_str).collect();
            let sess = agm_core::model::pick_free_session(
                &slug,
                &dir,
                &refs,
                &agm_core::model::parse_live(
                    &run(&[
                        "tmux",
                        "-L",
                        &base.sock,
                        "list-sessions",
                        "-F",
                        agm_core::model::LIVE_FORMAT,
                    ])
                    .1,
                ),
            );
            ptys.push(open_sleeper(&api, &base.sock, &sess, &dir, &mark));
            used.push(sess);
        }
        assert_eq!(
            count_procs(&format!("sleep {mark}")),
            4,
            "3 paneles + la vecina"
        );
        // el killer real, retenido hasta que el test haya comprobado la reserva
        let (go_tx, go_rx) = mpsc::channel::<()>();
        let go_rx = Arc::new(Mutex::new(go_rx));
        let sock = base.sock.clone();
        let killer: Killer = Arc::new(move |s: &str| {
            go_rx.lock().unwrap().recv().unwrap();
            kill_session(DISTRO, &sock, s, &|m| eprintln!("{m}"))
        });
        let tracker = KillTracker::new(&base.sock, None);
        // al cerrar la pestaña se sueltan primero las ConPTY (como `close_at`) y luego se lanza el kill; los nombres
        // hostiles inyectados en la lista no ejecutan nada
        for p in &ptys {
            p.send(Command::Close);
        }
        let mut sessions = used.clone();
        sessions.extend([
            format!("x;touch {sent}/pwn4"),
            format!("$(touch {sent}/pwn5)"),
            "a b".into(),
            format!("#(touch {sent}/pwn6)"),
        ]);
        let c = close_sessions(&tracker, sessions, killer);
        assert_eq!(
            c.rejected.len(),
            4,
            "los 4 nombres hostiles se rechazan: {:?}",
            c.rejected
        );
        // en vuelo: no se reutiliza ningún nombre y siguen vivas
        let reserved = tracker.reserved();
        assert_eq!(reserved.len(), 3, "{reserved:?}");
        let refs: Vec<&str> = reserved.iter().map(String::as_str).collect();
        let next = agm_core::model::pick_free_session(&slug, &dir, &refs, &[]);
        assert!(
            !used.contains(&next),
            "{next} reutiliza un nombre con el kill en vuelo"
        );
        assert!(
            live_names(&base.sock).contains(&used[0]),
            "no debía morir antes de soltar el kill"
        );
        for _ in 0..used.len() {
            go_tx.send(()).unwrap();
        }
        for h in c.handles {
            h.join().unwrap();
        }
        assert!(
            tracker.reserved().is_empty(),
            "kill confirmado: nombres libres"
        );
        let live = live_names(&base.sock);
        for u in &used {
            assert!(
                !live.contains(u),
                "{u} sigue viva tras cerrar la pestaña: {live:?}"
            );
        }
        assert!(live.contains(&other), "la sesión vecina murió: {live:?}");
        // sin procesos huérfanos (SIGHUP al panel al morir la sesión)
        let t = Instant::now();
        while count_procs(&format!("sleep {mark}")) != 1 {
            assert!(
                t.elapsed() < Duration::from_secs(10),
                "quedan procesos huérfanos: {}",
                count_procs(&format!("sleep {mark}"))
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        let (_, ls) = run(&["ls", "-A", &sent]);
        assert_eq!(ls.trim(), "", "se crearon ficheros centinela: {ls}");
        assert!(
            run(&[
                "tmux",
                "-L",
                &base.sock,
                "kill-session",
                "-t",
                &agm_core::wsl::tmux_arg(&format!("={other}"))
            ])
            .0
        );
    }
}

/// `kill_session` y `cancel_copy_mode` con nombres hostiles: no se ejecuta nada ajeno y no se toca ninguna sesión.
#[test]
fn kill_y_cancel_con_nombres_hostiles_no_ejecutan_nada() {
    use agm_core::sessions::{cancel_copy_mode, kill_session};
    let pid = std::process::id();
    let base = Base {
        dir: format!("/tmp/dev19-hostile-{pid}-c"),
        sock: format!("dev19-{pid}-c"),
    };
    let sent = format!("{}/sentinelas", base.dir);
    assert!(run(&["mkdir", "-p", &sent]).0);
    let api = ConptyApi::load().expect("conpty.dll");
    let mark = format!("6{pid}");
    let _keep = open_sleeper(&api, &base.sock, "viva-0", &base.dir, &mark);
    for h in [
        format!("x;touch {sent}/pwn1"),
        format!("$(touch {sent}/pwn2)"),
        format!("`touch {sent}/pwn3`"),
        format!("#(touch {sent}/pwn4)"),
        "viva-0;kill-server".into(),
        "viva-0 ".into(),
        "=viva-0".into(),
        "viva-0:".into(),
        "".into(),
    ] {
        assert!(!kill_session(DISTRO, &base.sock, &h, &|_| {}), "{h:?}");
        assert!(!cancel_copy_mode(DISTRO, &base.sock, &h, &|_| {}), "{h:?}");
        assert_eq!(
            live_names(&base.sock),
            vec!["viva-0".to_string()],
            "{h:?} tocó otra sesión"
        );
    }
    let (_, ls) = run(&["ls", "-A", &sent]);
    assert_eq!(ls.trim(), "", "se crearon ficheros centinela: {ls}");
    // kill de una sesión inexistente (válida): "ya no existe" = true, y no toca la viva
    assert!(kill_session(DISTRO, &base.sock, "no-existe-9", &|_| {}));
    assert_eq!(live_names(&base.sock), vec!["viva-0".to_string()]);
}

/// `#{pane_in_mode}`: `cancel_copy_mode` saca del modo copia a la sesión pedida (solo a ella) y no falla si no lo hay.
#[test]
fn cancel_copy_mode_sale_del_modo_copia_solo_en_su_sesion() {
    use agm_core::sessions::cancel_copy_mode;
    let pid = std::process::id();
    let base = Base {
        dir: format!("/tmp/dev19-hostile-{pid}-m"),
        sock: format!("dev19-{pid}-m"),
    };
    assert!(run(&["mkdir", "-p", &base.dir]).0);
    let api = ConptyApi::load().expect("conpty.dll");
    let mark = format!("5{pid}");
    let (_a, _b) = (
        open_sleeper(&api, &base.sock, "ma-0", &base.dir, &mark),
        open_sleeper(&api, &base.sock, "ma-1", &base.dir, &mark),
    );
    let in_mode = |s: &str| {
        run(&[
            "tmux",
            "-L",
            &base.sock,
            "display",
            "-p",
            "-t",
            &format!("={s}:"),
            "#{pane_in_mode}",
        ])
        .1
        .trim()
        .to_string()
    };
    for s in ["ma-0", "ma-1"] {
        assert!(
            run(&[
                "tmux",
                "-L",
                &base.sock,
                "copy-mode",
                "-t",
                &format!("={s}:")
            ])
            .0
        );
        assert_eq!(in_mode(s), "1");
    }
    assert!(cancel_copy_mode(DISTRO, &base.sock, "ma-0", &|_| {}));
    assert_eq!(in_mode("ma-0"), "0");
    assert_eq!(in_mode("ma-1"), "1", "la otra sesión no debe tocarse");
    // sin modo copia: no falla ni hace nada
    assert!(cancel_copy_mode(DISTRO, &base.sock, "ma-0", &|_| {}));
    assert_eq!(in_mode("ma-0"), "0");
}

/// Story 26: eventos de hook con `cwd`/rutas hostiles contra `wsl.exe` real. Se usa el helper de la rama (ruta WSL en
/// `AGM_HELPER_TEST_BIN`; el instalado puede ser anterior a la story 26). El hook corre con `--cd <carpeta hostil>`
/// y `--exec` (sin shell, como `claude` lo lanzaría); el `cwd` del JSON y la ruta de `transcript_path` deben llegar
/// literales a la trama `HookEvent`, y no debe ejecutarse nada de lo que parezca un comando.
#[test]
fn eventos_de_hook_con_cwd_y_rutas_hostiles_llegan_literales() {
    use agm_proto::*;
    use std::io::Write;
    use std::process::Stdio;
    let Some(bin) = std::env::var("AGM_HELPER_TEST_BIN")
        .ok()
        .filter(|b| !b.is_empty())
    else {
        let why = "SALTADO: falta AGM_HELPER_TEST_BIN (ruta WSL del agm-helper con hooks; requiere WSLENV=AGM_HELPER_TEST_BIN)";
        if std::env::var_os("AGM_REQUIRE_HELPER").is_some() {
            panic!("{why}");
        }
        return eprintln!("\n*** {why} ***");
    };
    let pid = std::process::id();
    let base = Base {
        dir: format!("/tmp/agm-hostile-{pid}-hook"),
        sock: String::new(),
    };
    let sent = format!("{}/sentinelas", base.dir);
    let xdg = format!("{}/xdg", base.dir);
    assert!(run(&["mkdir", "-p", &sent, &xdg]).0);
    let env_xdg = format!("XDG_RUNTIME_DIR={xdg}");
    // helper receptor (stdio por wsl.exe, como lo lanza la app)
    let mut child = exec_command(
        DISTRO,
        &["env", &env_xdg, "AGM_NO_CLAUDE_VERSION=1", &bin, "--stdio"],
    )
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .spawn()
    .expect("wsl.exe");
    let mut w = child.stdin.take().unwrap();
    let mut r = child.stdout.take().unwrap();
    Frame::json(
        HELLO,
        0,
        &Hello {
            proto: PROTO_VERSION,
            app: "hostile".into(),
        },
    )
    .write_to(&mut w)
    .unwrap();
    let ok = match Msg::from_frame(&Frame::read_from(&mut r).unwrap().expect("HelloOk")) {
        Msg::HelloOk(ok) => ok,
        m => panic!("{m:?}"),
    };
    assert!(
        ok.features.iter().any(|f| f == FEATURE_HOOKS),
        "el helper de AGM_HELPER_TEST_BIN no recibe hooks: {:?}",
        ok.features
    );
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        while let Ok(Some(f)) = Frame::read_from(&mut r) {
            if let Msg::HookEvent(e) = Msg::from_frame(&f) {
                if tx.send(e).is_err() {
                    break;
                }
            }
        }
    });
    let mut extra = names(&sent);
    extra.push("ñandú\ttab y 日本\u{1F600}".into());
    for n in extra {
        let dir = format!("{}/{n}", base.dir);
        assert!(run(&["mkdir", "-p", "--", &dir]).0, "mkdir {dir}");
        let raw = serde_json::json!({
            "session_id": "hostil", "cwd": dir, "transcript_path": format!("{dir}/t.jsonl"),
            "hook_event_name": "Notification", "message": dir, "notification_type": "idle_prompt", "campo_futuro": {"x": [1]}
        });
        // `claude` lanza el hook con cwd = la carpeta del proyecto
        let argv: Vec<String> = [
            "env".to_string(),
            env_xdg.clone(),
            bin.clone(),
            "hook".into(),
            "Notification".into(),
        ]
        .to_vec();
        let mut c = std::process::Command::new("wsl.exe");
        c.args(agm_core::wsl::exec_args(DISTRO, &dir, &argv))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut hook = c.spawn().expect("wsl.exe hook");
        hook.stdin
            .take()
            .unwrap()
            .write_all(raw.to_string().as_bytes())
            .unwrap();
        let o = hook.wait_with_output().unwrap();
        assert!(
            o.status.success() && o.stdout.is_empty(),
            "{dir:?}: {:?} {:?}",
            o.status,
            String::from_utf8_lossy(&o.stderr)
        );
        let ev = rx
            .recv_timeout(Duration::from_secs(20))
            .unwrap_or_else(|_| panic!("sin HookEvent para {dir:?}"));
        assert_eq!(ev.cwd, dir, "cwd alterado");
        assert_eq!(
            ev.transcript.as_deref(),
            Some(format!("{dir}/t.jsonl").as_str())
        );
        assert_eq!(ev.raw, raw, "raw alterado para {dir:?}");
    }
    let (_, ls) = run(&["ls", "-A", &sent]);
    assert_eq!(ls.trim(), "", "se crearon ficheros centinela: {ls}");
    drop(w);
    let _ = child.wait();
}

/// Story 27: `GitStatus` con `root` hostil (`$`, `;`, `` ` ``, comillas, saltos de línea, espacios) contra `wsl.exe` real,
/// por el camino de la app (`HelperPool::git_status` -> helper por `wsl.exe --exec`). El helper de la rama se pasa en
/// `AGM_HELPER_TEST_BIN` (ruta WSL). Cada carpeta es un repo con un fichero sin seguimiento y debe informar `1`; las
/// raíces que parecen comandos y no existen responden `noroot`; no debe crearse ningún fichero centinela.
#[test]
fn git_status_con_root_hostil_no_ejecuta_nada() {
    use agm_core::helper_client::HelperClient;
    use agm_core::tree::HelperPool;
    let Some(bin) = std::env::var("AGM_HELPER_TEST_BIN")
        .ok()
        .filter(|b| !b.is_empty())
    else {
        let why = "SALTADO: falta AGM_HELPER_TEST_BIN (ruta WSL del agm-helper con git; requiere WSLENV=AGM_HELPER_TEST_BIN)";
        if std::env::var_os("AGM_REQUIRE_HELPER").is_some() {
            panic!("{why}");
        }
        return eprintln!("\n*** {why} ***");
    };
    let pid = std::process::id();
    let base = Base {
        dir: format!("/tmp/agm-hostile-{pid}-git"),
        sock: String::new(),
    };
    let sent = format!("{}/sentinelas", base.dir);
    let xdg = format!("{}/xdg", base.dir);
    assert!(run(&["mkdir", "-p", &sent, &xdg]).0);
    let env_xdg = format!("XDG_RUNTIME_DIR={xdg}");
    let pool = HelperPool::with_spawner(Box::new(move |d| {
        let args = [
            "-d",
            d,
            "--exec",
            "env",
            &env_xdg,
            "AGM_NO_CLAUDE_VERSION=1",
            &bin,
            "--stdio",
        ];
        HelperClient::spawn_with("wsl.exe", &args, "hostile")
    }));
    let mut nombres = names(&sent);
    nombres.extend([
        "salto\nlinea".into(),
        "dos\n\nsaltos; y $x".into(),
        "ñandú\ttab y 日本".into(),
        "$(touch pwn)".into(),
    ]);
    for n in nombres {
        let dir = format!("{}/{n}", base.dir);
        assert!(run(&["mkdir", "-p", "--", &dir]).0, "mkdir {dir:?}");
        assert!(
            run(&["git", "-C", &dir, "init", "-q"]).0,
            "git init {dir:?}"
        );
        assert!(run(&["touch", &format!("{dir}/a.txt")]).0);
        let info = pool
            .git_status(DISTRO, &dir)
            .unwrap_or_else(|e| panic!("{dir:?}: {e:?}"));
        assert_eq!((info.untracked, info.total), (1, 1), "{dir:?}: {info:?}");
        assert_eq!(info.files[0].p, "a.txt");
    }
    for raiz in [
        format!("/tmp/x; touch {sent}/pwn1"),
        format!("$(touch {sent}/pwn2)"),
        format!("{}/`touch {sent}/pwn3`", base.dir),
        "relativa".to_string(),
        "-C".to_string(),
    ] {
        match pool.git_status(DISTRO, &raiz) {
            Err(agm_git::GitFail::BadRoot(_)) => {}
            o => panic!("{raiz:?}: se esperaba noroot, hubo {o:?}"),
        }
    }
    // una carpeta que no es repo = norepo (sin git), no error
    let plain = format!("{}/sin repo", base.dir);
    assert!(run(&["mkdir", "-p", "--", &plain]).0);
    assert!(matches!(
        pool.git_status(DISTRO, &plain),
        Err(agm_git::GitFail::NoRepo)
    ));
    let (_, ls) = run(&["ls", "-A", &sent]);
    assert_eq!(ls.trim(), "", "se crearon ficheros centinela: {ls}");
}

/// Story 33: `WriteFile` (0x0B) con rutas hostiles (`$`, `;`, `` ` ``, comillas, saltos de línea, espacios, `-`, Unicode)
/// contra `wsl.exe` real, por el camino de la app (`HelperPool::write_file` -> helper por `wsl.exe --exec`, sin shell). El
/// helper de la rama va en `AGM_HELPER_TEST_BIN` (ruta WSL). Cada ruta se crea, se reescribe con `expect_sha256`, se
/// comprueba el contenido por `cat` y que no quedan temporales; las rutas que parecen comandos u opciones o son relativas
/// responden `io` sin crear nada; no debe existir ningún fichero centinela. Cubre también conflicto, symlink y solo lectura.
#[test]
fn write_file_con_rutas_hostiles_no_ejecuta_nada() {
    use agm_core::helper_client::HelperClient;
    use agm_core::tree::{HelperPool, WriteFail};
    let Some(bin) = std::env::var("AGM_HELPER_TEST_BIN")
        .ok()
        .filter(|b| !b.is_empty())
    else {
        let why = "SALTADO: falta AGM_HELPER_TEST_BIN (ruta WSL del agm-helper con write_file; requiere WSLENV=AGM_HELPER_TEST_BIN)";
        if std::env::var_os("AGM_REQUIRE_HELPER").is_some() {
            panic!("{why}");
        }
        return eprintln!("\n*** {why} ***");
    };
    let pid = std::process::id();
    let base = Base {
        dir: format!("/tmp/agm-hostile-{pid}-write"),
        sock: String::new(),
    };
    let sent = format!("{}/sentinelas", base.dir);
    let xdg = format!("{}/xdg", base.dir);
    assert!(run(&["mkdir", "-p", &sent, &xdg]).0);
    let env_xdg = format!("XDG_RUNTIME_DIR={xdg}");
    let pool = HelperPool::with_spawner(Box::new(move |d| {
        let args = [
            "-d",
            d,
            "--exec",
            "env",
            &env_xdg,
            "AGM_NO_CLAUDE_VERSION=1",
            &bin,
            "--stdio",
        ];
        HelperClient::spawn_with("wsl.exe", &args, "hostile")
    }));
    let sha = |s: &str| -> String {
        run(&[
            "sh",
            "-c",
            &format!("printf %s '{s}' | sha256sum | cut -d' ' -f1"),
        ])
        .1
        .trim()
        .to_string()
    };
    let mut nombres = names(&sent);
    nombres.extend([
        "salto\nlinea".into(),
        "dos\n\nsaltos; y $x".into(),
        "ñandú\ttab y 日本".into(),
        "$(touch pwn)".into(),
    ]);
    for n in nombres {
        let dir = format!("{}/{n}", base.dir);
        assert!(run(&["mkdir", "-p", "--", &dir]).0, "mkdir {dir:?}");
        let leaf = n.replace('/', "_"); // algunos nombres llevan `/` (rutas anidadas): el último componente no puede
        let f = format!("{dir}/{leaf}");
        let ok = pool
            .write_file(DISTRO, &f, None, true, b"v1")
            .unwrap_or_else(|e| panic!("crear {f:?}: {e:?}"));
        assert_eq!(ok.sha256, sha("v1"), "{f:?}");
        pool.write_file(DISTRO, &f, Some(&ok.sha256), false, b"v2")
            .unwrap_or_else(|e| panic!("reescribir {f:?}: {e:?}"));
        assert_eq!(run(&["cat", "--", &f]).1, "v2", "{f:?}");
        let (_, ls) = run(&["ls", "-A", "--", &dir]);
        assert_eq!(
            ls.trim_end_matches('\n'),
            leaf,
            "temporal o fichero extra en {dir:?}: {ls:?}"
        );
        // conflicto: el hash viejo ya no vale y el contenido no cambia
        assert!(
            matches!(
                pool.write_file(DISTRO, &f, Some(&ok.sha256), false, b"v3"),
                Err(WriteFail::Conflict(_))
            ),
            "{f:?}"
        );
        assert_eq!(run(&["cat", "--", &f]).1, "v2");
        // symlink con nombre hostil: se escribe el destino y el enlace se conserva
        let l = format!("{dir}/enlace {leaf}");
        assert!(run(&["ln", "-s", "--", &f, &l]).0);
        pool.write_file(DISTRO, &l, Some(&sha("v2")), false, b"v4")
            .unwrap_or_else(|e| panic!("symlink {l:?}: {e:?}"));
        assert_eq!(run(&["cat", "--", &f]).1, "v4");
        assert!(run(&["test", "-L", &l]).0, "el enlace debe seguir siéndolo");
    }
    for raiz in [
        format!("/tmp/x; touch {sent}/pwn1"),
        format!("$(touch {sent}/pwn2)"),
        "relativa".to_string(),
        "-C".to_string(),
        "--help".to_string(),
        "".to_string(),
    ] {
        match pool.write_file(DISTRO, &raiz, None, true, b"x") {
            Err(WriteFail::Io(_)) => {}
            o => panic!("{raiz:?}: se esperaba io, hubo {o:?}"),
        }
    }
    // una ruta absoluta que parece un comando pero cuyo directorio no existe => io, y no se crea ni ejecuta nada
    let lit = format!("{}/x; touch {sent}/pwn1", base.dir);
    assert!(matches!(
        pool.write_file(DISTRO, &lit, None, true, b"x"),
        Err(WriteFail::Io(_))
    ));
    // solo lectura => perm
    let ro = format!("{}/ro {pid}", base.dir);
    assert!(
        run(&[
            "sh",
            "-c",
            &format!("printf x > '{ro}' && chmod 444 '{ro}'")
        ])
        .0
    );
    assert!(matches!(
        pool.write_file(DISTRO, &ro, Some(&sha("x")), false, b"y"),
        Err(WriteFail::Perm(_))
    ));
    assert_eq!(run(&["cat", "--", &ro]).1, "x");
    let (_, ls) = run(&["ls", "-A", &sent]);
    assert_eq!(ls.trim(), "", "se crearon ficheros centinela: {ls}");
}

/// Story 30 (QA 29 D5): casar sesión y panel por `pid` con un socket hostil no ejecuta nada, y con el socket real casa con la sesión
/// de tmux del panel (por el `pid` del proceso del panel).
#[test]
fn casar_sesion_con_panel_por_pid_no_ejecuta_nada_con_sockets_hostiles() {
    use agm_core::sessions::locate_pane;
    let pid = std::process::id();
    let base = Base {
        dir: format!("/tmp/dev30-hostile-{pid}-l"),
        sock: format!("dev30-{pid}-l"),
    };
    let sent = format!("{}/sentinelas", base.dir);
    assert!(run(&["mkdir", "-p", &sent]).0);
    let api = ConptyApi::load().expect("conpty.dll");
    let _keep = open_sleeper(&api, &base.sock, "loc-0", &base.dir, &format!("4{pid}"));
    let pane_pid: u32 = run(&[
        "tmux",
        "-L",
        &base.sock,
        "display",
        "-p",
        "-t",
        "=loc-0:",
        "#{pane_pid}",
    ])
    .1
    .trim()
    .parse()
    .expect("pane_pid");
    assert_eq!(
        locate_pane(DISTRO, &base.sock, pane_pid).as_deref(),
        Some("loc-0")
    );
    // un pid ajeno a los paneles no casa con nada
    assert_eq!(locate_pane(DISTRO, &base.sock, 1), None);
    for h in [
        format!("x;touch {sent}/pwn1"),
        format!("$(touch {sent}/pwn2)"),
        format!("`touch {sent}/pwn3`"),
        "a b".into(),
        "".into(),
        "-L".into(),
    ] {
        assert_eq!(locate_pane(DISTRO, &h, pane_pid), None, "{h:?}");
    }
    let (_, ls) = run(&["ls", "-A", &sent]);
    assert_eq!(ls.trim(), "", "se crearon ficheros centinela: {ls}");
}

/// Story 30: el texto de una petición de permiso (comando con `$(…)`, comillas, saltos de línea) llega LITERAL al modelo, y permitirla
/// devuelve la decisión al hook sin ejecutar nada de lo que parezca un comando (helper real por `wsl.exe`, como lo lanza la app).
#[test]
fn peticion_de_permiso_hostil_llega_literal_y_la_decision_no_ejecuta_nada() {
    use agm_proto::*;
    use std::io::Write;
    use std::process::Stdio;
    let Some(bin) = std::env::var("AGM_HELPER_TEST_BIN")
        .ok()
        .filter(|b| !b.is_empty())
    else {
        let why = "SALTADO: falta AGM_HELPER_TEST_BIN (ruta WSL del agm-helper con hooks; requiere WSLENV=AGM_HELPER_TEST_BIN)";
        if std::env::var_os("AGM_REQUIRE_HELPER").is_some() {
            panic!("{why}");
        }
        return eprintln!("\n*** {why} ***");
    };
    let pid = std::process::id();
    let base = Base {
        dir: format!("/tmp/agm-hostile-{pid}-perm"),
        sock: String::new(),
    };
    let sent = format!("{}/sentinelas", base.dir);
    let xdg = format!("{}/xdg", base.dir);
    assert!(run(&["mkdir", "-p", &sent, &xdg]).0);
    let env_xdg = format!("XDG_RUNTIME_DIR={xdg}");
    let mut child = exec_command(
        DISTRO,
        &["env", &env_xdg, "AGM_NO_CLAUDE_VERSION=1", &bin, "--stdio"],
    )
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .spawn()
    .expect("wsl.exe");
    let mut w = child.stdin.take().unwrap();
    let mut r = child.stdout.take().unwrap();
    Frame::json(
        HELLO,
        0,
        &Hello {
            proto: PROTO_VERSION,
            app: "hostile".into(),
        },
    )
    .write_to(&mut w)
    .unwrap();
    assert!(matches!(
        Msg::from_frame(&Frame::read_from(&mut r).unwrap().expect("HelloOk")),
        Msg::HelloOk(_)
    ));
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        while let Ok(Some(f)) = Frame::read_from(&mut r) {
            if let Msg::HookEvent(e) = Msg::from_frame(&f) {
                if tx.send(e).is_err() {
                    break;
                }
            }
        }
    });
    let cmds = [
        format!("echo $(touch {sent}/pwn1)"),
        format!("`touch {sent}/pwn2`; rm -rf /"),
        format!("a\"b'c\n$(touch {sent}/pwn3)\\"),
        "ñandú 日本\u{1F600} #(id) %s".to_string(),
    ];
    for (i, cmd) in cmds.iter().enumerate() {
        let raw = serde_json::json!({
            "session_id": "hostil", "cwd": base.dir, "hook_event_name": "PermissionRequest", "tool_name": "Bash",
            "tool_input": {"command": cmd, "description": cmd}
        });
        let argv: Vec<String> = [
            "env".to_string(),
            env_xdg.clone(),
            bin.clone(),
            "hook".into(),
            "PermissionRequest".into(),
        ]
        .to_vec();
        let mut c = std::process::Command::new("wsl.exe");
        c.args(agm_core::wsl::exec_args(DISTRO, &base.dir, &argv))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut hook = c.spawn().expect("wsl.exe hook");
        hook.stdin
            .take()
            .unwrap()
            .write_all(raw.to_string().as_bytes())
            .unwrap();
        let ev = rx
            .recv_timeout(Duration::from_secs(20))
            .unwrap_or_else(|_| panic!("sin HookEvent para {cmd:?}"));
        assert_eq!(ev.raw, raw, "raw alterado para {cmd:?}");
        // lo que ve el modelo (texto plano de la bandeja) es exactamente el comando, aplanado en una línea
        let parsed = agm_core::claude::parse(&ev);
        let mut book = agm_core::panel::SessionBook::new();
        book.apply_hook(&parsed, 1_000);
        let shown = book
            .pending_of("hostil")
            .expect("pendiente")
            .summary
            .clone();
        assert_eq!(
            shown,
            cmd.split_whitespace().collect::<Vec<_>>().join(" "),
            "el resumen debe ser el comando literal"
        );
        // el usuario pulsa Permitir (o Denegar, alternando): la decisión llega al hook por su `seq`
        let dec = if i % 2 == 0 {
            Decision::Allow
        } else {
            Decision::Deny
        };
        Frame::json(
            HOOK_DECISION,
            0,
            &HookDecision {
                seq: ev.seq,
                decision: dec,
                reason: Some("Denegado desde AGCIA".into()),
            },
        )
        .write_to(&mut w)
        .unwrap();
        let o = hook.wait_with_output().unwrap();
        let out: serde_json::Value = serde_json::from_slice(&o.stdout)
            .unwrap_or_else(|e| panic!("{e}: {:?}", String::from_utf8_lossy(&o.stdout)));
        assert_eq!(
            out["hookSpecificOutput"]["decision"]["behavior"],
            if dec == Decision::Allow {
                "allow"
            } else {
                "deny"
            }
        );
    }
    let (_, ls) = run(&["ls", "-A", &sent]);
    assert_eq!(ls.trim(), "", "se crearon ficheros centinela: {ls}");
    drop(w);
    let _ = child.wait();
}

/// Story 43: la comprobación de existencia por lote (`folders::wsl_batch`: UN `wsl.exe --exec sh -c` con las rutas como argv)
/// con rutas hostiles (espacios, comillas, `$()`, backticks, ñ, `;`, `\`, `-`, glob, UNC `\\wsl$\…` ya convertido por `key`)
/// contra `wsl.exe` real: acierta existe/no existe y no ejecuta nada (ningún fichero centinela).
#[test]
fn lote_de_existencia_con_rutas_hostiles_no_ejecuta_nada() {
    use agm_core::folders::{key, wsl_batch, ExistCache};
    let pid = std::process::id();
    let base = Base {
        dir: format!("/tmp/agm-hostile-{pid}-exist"),
        sock: String::new(),
    };
    let sent = format!("{}/sentinelas", base.dir);
    assert!(run(&["mkdir", "-p", &sent]).0);
    let mut nombres = names(&sent);
    nombres.extend([
        "ñandú x 日本".into(),
        "$(touch pwn)".into(),
        "`touch pwn`".into(),
        "-n".into(),
        "glob*".into(),
        "a b  c".into(),
    ]);
    let mut keys = vec![];
    for n in &nombres {
        let d = format!("{}/{n}", base.dir);
        assert!(run(&["mkdir", "-p", "--", &d]).0, "mkdir {d:?}");
        keys.push(d);
    }
    keys.push(format!("{}/no existe; touch {sent}/pwn1", base.dir));
    keys.push(format!("{}/$(touch {sent}/pwn2)", base.dir));
    let got = wsl_batch(DISTRO, &keys).expect("el lote debe responder");
    assert_eq!(got.len(), keys.len());
    for (i, k) in keys.iter().enumerate() {
        let want = i < nombres.len();
        assert_eq!(got[i], want, "{k:?}");
    }
    let (_, ls) = run(&["ls", "-A", &sent]);
    assert_eq!(ls.trim(), "", "se crearon ficheros centinela: {ls}");
    // por la caché real (UNC \\wsl$ + unidad de Windows + inválida), un único camino
    let unc = format!(r"\\wsl$\{DISTRO}{}", keys[0].replace('/', "\\"));
    assert_eq!(key(&unc).as_deref(), Some(keys[0].as_str()));
    let mut c = ExistCache::default();
    let r = c.check_real(
        DISTRO,
        &[
            unc,
            keys.last().unwrap().clone(),
            r"C:\Windows".into(),
            "relativa".into(),
        ],
    );
    assert_eq!(r, [true, false, true, false]);
    drop(base);
}

/// Story 46: operaciones de archivo (`HelperPool::fs_op` -> helper por `wsl.exe --exec`, sin shell) con nombres hostiles
/// contra `wsl.exe` real: copiar, renombrar, mover y borrar tal cual, sin ficheros centinela; `..` y enlaces hacia fuera
/// del proyecto se rechazan sin modificar nada. El helper de la rama va en `AGM_HELPER_TEST_BIN` (ruta WSL).
#[test]
fn fs_op_con_rutas_hostiles_no_ejecuta_nada() {
    use agm_core::helper_client::HelperClient;
    use agm_core::tree::HelperPool;
    use agm_proto::{FsConflict, FsOpKind, FsOpReq};
    use std::sync::atomic::AtomicBool;
    let Some(bin) = std::env::var("AGM_HELPER_TEST_BIN")
        .ok()
        .filter(|b| !b.is_empty())
    else {
        let why = "SALTADO: falta AGM_HELPER_TEST_BIN (ruta WSL del agm-helper con fsops; requiere WSLENV=AGM_HELPER_TEST_BIN)";
        if std::env::var_os("AGM_REQUIRE_HELPER").is_some() {
            panic!("{why}");
        }
        return eprintln!("\n*** {why} ***");
    };
    let pid = std::process::id();
    let base = Base {
        dir: format!("/tmp/agm-hostile-{pid}-fsops"),
        sock: String::new(),
    };
    let sent = format!("{}/sentinelas", base.dir);
    let root = format!("{}/proyecto", base.dir);
    let fuera = format!("{}/fuera", base.dir);
    let xdg = format!("{}/xdg", base.dir);
    assert!(run(&["mkdir", "-p", &sent, &xdg, &format!("{root}/d"), &fuera]).0);
    assert!(
        run(&[
            "sh",
            "-c",
            &format!("printf s > '{fuera}/secreto' && ln -s '{fuera}' '{root}/salida'")
        ])
        .0
    );
    let env_xdg = format!("XDG_RUNTIME_DIR={xdg}");
    let pool = HelperPool::with_spawner(Box::new(move |d| {
        let args = [
            "-d",
            d,
            "--exec",
            "env",
            &env_xdg,
            "AGM_NO_CLAUDE_VERSION=1",
            &bin,
            "--stdio",
        ];
        HelperClient::spawn_with("wsl.exe", &args, "hostile")
    }));
    let go = |op: FsOpKind, src: &[&str], dst: &str, c: FsConflict| {
        let req = FsOpReq {
            op,
            src: src.iter().map(|s| s.to_string()).collect(),
            dst: dst.into(),
            conflict: c,
            root: root.clone(),
            allow_src: vec![],
            permanent: false,
            keep_going: false,
        };
        pool.fs_op(DISTRO, &req, &AtomicBool::new(false), |_| {})
    };
    let mut nombres = names(&sent);
    nombres.extend([
        "salto\nlinea".into(),
        "ñandú\ttab y 日本".into(),
        "$(touch pwn)".into(),
        "-n".into(),
        "glob*".into(),
    ]);
    for n in nombres {
        let leaf = n.replace('/', "_");
        let f = format!("{root}/{leaf}");
        assert!(
            run(&["sh", "-c", "printf x > \"$1\"", "sh", &f]).0,
            "crear {f:?}"
        );
        let r = go(
            FsOpKind::Copy,
            &[&f],
            &format!("{root}/d"),
            FsConflict::Fail,
        );
        assert!(r.error.is_none(), "copiar {f:?}: {:?}", r.error);
        let r = go(
            FsOpKind::Rename,
            &[&format!("{root}/d/{leaf}")],
            &format!("r {leaf}"),
            FsConflict::Fail,
        );
        assert!(r.error.is_none(), "renombrar {f:?}: {:?}", r.error);
        let r = go(
            FsOpKind::Move,
            &[&f],
            &format!("{root}/d"),
            FsConflict::Fail,
        );
        assert!(r.error.is_none(), "mover {f:?}: {:?}", r.error);
        let r = go(
            FsOpKind::Delete,
            &[&format!("{root}/d/r {leaf}"), &format!("{root}/d/{leaf}")],
            "",
            FsConflict::Fail,
        );
        assert!(r.error.is_none(), "borrar {f:?}: {:?}", r.error);
    }
    assert_eq!(
        run(&["ls", "-A", &format!("{root}/d")]).1.trim(),
        "",
        "restos en d"
    );
    // fuera del proyecto: rechazos sin modificar nada
    let secreto = format!("{root}/salida/secreto");
    assert_eq!(
        go(FsOpKind::Delete, &[&secreto], "", FsConflict::Fail)
            .error
            .unwrap()
            .code,
        "outside"
    );
    assert_eq!(
        go(
            FsOpKind::Touch,
            &[],
            &format!("{root}/salida/x"),
            FsConflict::Fail
        )
        .error
        .unwrap()
        .code,
        "outside"
    );
    assert_eq!(
        go(
            FsOpKind::Delete,
            &[&format!("{root}/d/../../fuera/secreto")],
            "",
            FsConflict::Fail
        )
        .error
        .unwrap()
        .code,
        "invalid"
    );
    assert_eq!(run(&["cat", "--", &format!("{fuera}/secreto")]).1, "s");
    assert_eq!(run(&["ls", "-A", &fuera]).1.trim(), "secreto");
    assert_eq!(
        run(&["ls", "-A", &sent]).1.trim(),
        "",
        "se crearon ficheros centinela"
    );
}

/// Story 52 (FR-37, AC3) con la cadena real ConPTY → wsl.exe → tmux: matar el cliente tmux del panel deja la sesión viva sin
/// clientes; `recover_session` lo detecta (`Detached`) y reabrir el MISMO argv (`new -A`, lo que hace `TmuxOps::reopen`) vuelve a la
/// misma sesión con el mismo PID del proceso del panel. Sin `kill-session` ni sesiones nuevas.
#[test]
fn recuperar_reengancha_el_cliente_muerto_a_la_misma_sesion_con_el_mismo_pid() {
    use agm_core::sessions::{needs_reattach, recover_session, ClientState};
    let pid = std::process::id();
    let base = Base {
        dir: format!("/tmp/dev52-{pid}"),
        sock: format!("dev52-{pid}"),
    };
    assert!(run(&["mkdir", "-p", &base.dir]).0);
    let api = ConptyApi::load().expect("conpty.dll");
    let mark = format!("3{pid}");
    let first = open_sleeper(&api, &base.sock, "rc-0", &base.dir, &mark);
    let pane_pid = |s: &str| {
        run(&[
            "tmux",
            "-L",
            &base.sock,
            "display",
            "-p",
            "-t",
            &format!("={s}:"),
            "#{pane_pid}",
        ])
        .1
        .trim()
        .to_string()
    };
    let clients = |s: &str| {
        run(&[
            "tmux",
            "-L",
            &base.sock,
            "list-clients",
            "-t",
            &format!("={s}"),
            "-F",
            "#{client_pid}",
        ])
        .1
        .lines()
        .map(String::from)
        .collect::<Vec<_>>()
    };
    let t = Instant::now();
    while clients("rc-0").len() != 1 {
        assert!(t.elapsed() < Duration::from_secs(20), "cliente adjunto");
        std::thread::sleep(Duration::from_millis(50));
    }
    let before = pane_pid("rc-0");
    assert!(!before.is_empty());
    assert_eq!(
        recover_session(DISTRO, &base.sock, "rc-0", &|_| {}).client,
        ClientState::Attached(1)
    );
    // matar el cliente tmux del panel
    assert!(run(&["kill", "-9", &clients("rc-0")[0]]).0);
    let t = Instant::now();
    while !clients("rc-0").is_empty() {
        assert!(
            t.elapsed() < Duration::from_secs(20),
            "el cliente debía desaparecer"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let rep = recover_session(DISTRO, &base.sock, "rc-0", &|_| {});
    assert_eq!(rep.client, ClientState::Detached, "{rep:?}");
    assert!(needs_reattach(false, rep.client));
    assert_eq!(pane_pid("rc-0"), before, "el proceso del panel sigue vivo");
    drop(first);
    // reenganche con el MISMO argv de la app
    let _second = open_sleeper(&api, &base.sock, "rc-0", &base.dir, &mark);
    let t = Instant::now();
    while clients("rc-0").len() != 1 {
        assert!(t.elapsed() < Duration::from_secs(20), "reenganchado");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(pane_pid("rc-0"), before, "mismo PID tras el reenganche");
    assert_eq!(
        live_names(&base.sock),
        vec!["rc-0".to_string()],
        "no se creó otra sesión"
    );
}

/// Story 94 (FR-71, S251): el sondeo de apertura REAL (una sola invocación de `wsl.exe`, ruta por argumento posicional)
/// acepta las carpetas hostiles, rechaza las inexistentes, no ejecuta nada de la ruta y devuelve las sesiones vivas.
#[test]
fn sondeo_de_apertura_real_con_rutas_hostiles() {
    use agm_core::wslprobe::{open_probe, RealWsl};
    let pid = std::process::id();
    let base = Base {
        dir: format!("/tmp/agm-probe-{pid}"),
        sock: format!("agm-test-{pid}-p"),
    };
    let sent = format!("{}/sentinelas", base.dir);
    assert!(run(&["mkdir", "-p", &sent]).0);
    let real = RealWsl {
        distro: DISTRO.to_string(),
    };
    let mut names = names(&sent);
    names.push("salto\nde linea".into());
    names.push("comilla\"doble'simple".into());
    for n in &names {
        let dir = format!("{}/{n}", base.dir);
        assert!(run(&["mkdir", "-p", "--", &dir]).0, "mkdir {dir:?}");
        let r = open_probe(&real, DISTRO, &base.sock, Some(&dir))
            .unwrap_or_else(|e| panic!("sondeo de {dir:?}: {e}"));
        assert!(r.dir_ok, "{dir:?} debe existir");
        let no = open_probe(&real, DISTRO, &base.sock, Some(&format!("{dir}/no-existe"))).unwrap();
        assert!(!no.dir_ok, "{dir:?}/no-existe");
    }
    // nada de lo que parece shell en las rutas se ejecutó
    let (ok, ls) = run(&["ls", "-A", &sent]);
    assert!(ok && ls.trim().is_empty(), "sentinelas creadas: {ls:?}");
    // sesiones vivas: una con @agm_cwd con espacios y no ASCII
    let dir = format!("{}/ñandú 日本", base.dir);
    assert!(
        run(&[
            "tmux",
            "-L",
            &base.sock,
            "new-session",
            "-d",
            "-s",
            "vivo",
            "-c",
            &dir,
            ";",
            "set-option",
            "-t",
            "=vivo:",
            "@agm_cwd",
            &dir
        ])
        .0
    );
    let r = open_probe(&real, DISTRO, &base.sock, Some(&dir)).unwrap();
    assert!(r.dir_ok);
    assert!(
        r.live.iter().any(|l| l.name == "vivo" && l.cwd == dir),
        "{:?}",
        r.live
    );
    // sin ruta de Linux (carpeta de Windows): solo sesiones
    assert!(open_probe(&real, DISTRO, &base.sock, None).unwrap().dir_ok);
    // distro inexistente: error rápido y legible, sin pánico
    let t = Instant::now();
    let bad = RealWsl {
        distro: "AgmNoExiste94".into(),
    };
    let e = open_probe(&bad, "AgmNoExiste94", &base.sock, Some("/tmp")).unwrap_err();
    assert!(e.contains("AgmNoExiste94"), "{e}");
    assert!(t.elapsed() < Duration::from_secs(10));
}

/// Story 110 (FR-87, riesgos 1 y 3): instalación del helper por `wsl.exe` REAL con destinos hostiles y un binario de
/// mentira (guion sh). Solo carpetas `/tmp/agm-dev110-<pid>` (se borran); NUNCA el helper ni el HOME reales. Cubre: sin
/// ejecución de shell por la ruta, sha distinto (previo intacto), `install-hooks` con HOME temporal y distro inexistente
/// (la distro NO se apaga: se usa un nombre que no existe).
#[test]
fn instalacion_del_helper_real_con_destinos_hostiles() {
    use agm_core::helper_install::{install, install_hooks, Embedded, InstallError};
    use agm_core::wslprobe::RealWsl;
    let pid = std::process::id();
    let base = Base {
        dir: format!("/tmp/agm-dev110-{pid}"),
        sock: format!("agm-test-{pid}-h"),
    };
    let sent = format!("{}/sentinelas", base.dir);
    assert!(run(&["mkdir", "-p", &sent]).0);
    let real = RealWsl {
        distro: DISTRO.to_string(),
    };
    let bin = b"#!/bin/sh\nif [ \"$1\" = install-hooks ]; then printf '%s\\n' \"$@\" > \"$HOME/hooks-args\"; exit 0; fi\necho \"agm-helper 0.1.0 (proto 1)\"\n".to_vec();
    // sha256 calculado en la propia distro (sin dependencias nuevas)
    let f = format!("{}/modelo", base.dir);
    {
        use std::io::Write;
        let mut c = exec_command(DISTRO, &["sh", "-c", "cat > \"$1\"", "sh", &f])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .expect("wsl");
        c.stdin.take().unwrap().write_all(&bin).unwrap();
        assert!(c.wait().unwrap().success());
    }
    let (ok, out) = run(&["sha256sum", &f]);
    assert!(ok);
    let sha = out.split_whitespace().next().unwrap().to_string();
    let emb = Embedded {
        version: "0.1.0",
        sha256: &sha,
        bytes: &bin,
    };
    for n in names(&sent) {
        let dest = format!("{}/{n}/bin/agm-helper", base.dir);
        let i = install(&real, &emb, Some(&dest)).unwrap_or_else(|e| panic!("{dest:?}: {e}"));
        assert!(i.version_line.starts_with("agm-helper 0.1.0"), "{i:?}");
        // idempotente
        install(&real, &emb, Some(&dest)).unwrap();
    }
    let (ok, ls) = run(&["ls", "-A", &sent]);
    assert!(ok && ls.trim().is_empty(), "sentinelas creadas: {ls:?}");
    // sha distinto: previo intacto
    let dest = format!("{}/previo/agm-helper", base.dir);
    assert!(
        run(&[
            "sh",
            "-c",
            "mkdir -p \"$(dirname \"$1\")\" && printf PREVIO > \"$1\"",
            "sh",
            &dest
        ])
        .0
    );
    let bad = Embedded {
        sha256: "0000",
        ..emb
    };
    assert!(matches!(
        install(&real, &bad, Some(&dest)).unwrap_err(),
        InstallError::Sha { .. }
    ));
    assert_eq!(run(&["cat", &dest]).1, "PREVIO");
    // hooks con HOME temporal (el fichero que escribe el guion de mentira cae en ese HOME, no en el real)
    let home = format!("{}/home h$(x)", base.dir);
    assert!(run(&["mkdir", "-p", &home]).0);
    let dest = format!("{}/ok/agm-helper", base.dir);
    install(&real, &emb, Some(&dest)).unwrap();
    install_hooks(&real, Some(&dest), Some(&home)).unwrap();
    let (ok, args) = run(&["cat", &format!("{home}/hooks-args")]);
    assert!(
        ok && args.contains("install-hooks") && args.contains("--settings"),
        "{args:?}"
    );
    // distro inexistente (riesgo 3 simulado, sin apagar la del usuario): error rápido y legible
    let t = Instant::now();
    let none = RealWsl {
        distro: "AgmNoExiste110".into(),
    };
    let e = install(&none, &emb, Some(&dest)).unwrap_err();
    assert!(matches!(e, InstallError::Wsl(_)), "{e:?}");
    assert!(t.elapsed() < Duration::from_secs(20));
}
