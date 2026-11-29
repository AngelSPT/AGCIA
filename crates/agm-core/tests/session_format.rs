//! Story 08, ronda 4: el nombre de sesión nunca se expande como formato de tmux (`#(cmd)` ejecuta `cmd`,
//! `#{host}` se sustituye). Contra `wsl.exe` + tmux reales (ejecutar en Windows: `cargo.exe test -p agm-core`).
//! Sockets tmux propios; sentinelas en `/tmp/agm-fmt-<pid>` (se borran).
#![cfg(windows)]
use agm_core::model::{plan_launch, Cli};
use agm_core::pty::tmux_argv;
use agm_core::state::{self, State, TabState};
use agm_core::wsl::exec_command;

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
    win: std::path::PathBuf,
}
impl Base {
    fn new(tag: &str) -> Base {
        let pid = std::process::id();
        let b = Base {
            dir: format!("/tmp/agm-fmt-{pid}-{tag}"),
            sock: format!("agm-test-{pid}-f{tag}"),
            win: std::env::temp_dir().join(format!("agm-fmt-{pid}-{tag}")),
        };
        assert!(run(&["mkdir", "-p", &b.dir]).0);
        let _ = std::fs::remove_dir_all(&b.win);
        std::fs::create_dir_all(&b.win).unwrap();
        b
    }
    fn sent(&self) -> String {
        format!("{}/centinela", self.dir)
    }
    /// Crea la sesión como lo hace la app (`tmux_argv`), solo que desacoplada (`-d`: no hay terminal).
    fn create(&self, session: &str) {
        let mut argv = tmux_argv(&self.sock, None, session, &["sleep", "60"]);
        let i = argv.iter().position(|a| a == "new").unwrap();
        argv.insert(i + 1, "-d".into());
        let a: Vec<&str> = argv.iter().map(|s| s.as_str()).collect();
        assert!(run(&a).0, "tmux new {session:?}");
    }
    fn sessions(&self) -> Vec<String> {
        let (_, o) = run(&[
            "tmux",
            "-L",
            &self.sock,
            "list-sessions",
            "-F",
            "#{session_name}",
        ]);
        o.lines().map(|l| l.trim().to_string()).collect()
    }
    fn assert_clean(&self) {
        std::thread::sleep(std::time::Duration::from_millis(600)); // `#()` corre en un job asíncrono
        let (_, ls) = run(&["ls", "-A", &self.dir]);
        assert_eq!(ls.trim(), "", "centinela creado: {ls}");
    }
}
impl Drop for Base {
    fn drop(&mut self) {
        let _ = exec_command(DISTRO, &["tmux", "-L", &self.sock, "kill-server"]).output();
        let _ = exec_command(DISTRO, &["rm", "-rf", &self.dir]).output();
        let _ = std::fs::remove_dir_all(&self.win);
    }
}

fn hostiles(b: &Base) -> Vec<String> {
    vec![
        format!("#(touch {}/pwnI)-0", b.dir),
        "#{host}-0".into(),
        "a#{session_name}b".into(),
        "x:y".into(),
        "a.b".into(),
        "sp ace".into(),
        "".into(),
    ]
}

/// Lanza el plan y crea realmente la sesión elegida: el nombre efectivo debe ser válido y no debe ejecutarse nada.
fn check(b: &Base, name: &str, how: &str, plan: impl Fn(&str) -> agm_core::model::Launch) {
    let l = plan(name);
    let s = l.ws.tabs[0].session.clone();
    assert!(
        agm_core::model::valid_session(&s),
        "{how} {name:?} -> {s:?}"
    );
    assert!(!l.warnings.is_empty(), "{how} {name:?}: sin aviso");
    let _ = run(&["tmux", "-L", &b.sock, "kill-server"]);
    b.create(&s);
    assert!(
        b.sessions().contains(&s),
        "{how} {name:?}: la sesión debía llamarse {s:?}: {:?}",
        b.sessions()
    );
    b.assert_clean();
    let _ = b.sent();
}

#[test]
fn state_json_hostil() {
    let b = Base::new("s");
    for n in hostiles(&b) {
        let st = State {
            version: state::SCHEMA_VERSION,
            socket: b.sock.clone(),
            active: 0,
            tabs: vec![TabState {
                project: "proy".into(),
                cwd: "/tmp".into(),
                origin: "/tmp".into(),
                session: n.clone(),
                cmd: "bash".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        // por el fichero real
        std::fs::write(state::state_path(&b.win), serde_json::to_vec(&st).unwrap()).unwrap();
        let loaded = state::load(&b.win);
        check(&b, &n, "state.json", |_| {
            plan_launch(
                &Cli::default(),
                &loaded.state,
                &state::Config::default(),
                loaded.existed,
            )
        });
    }
}

#[test]
fn config_toml_hostil() {
    let b = Base::new("c");
    for n in hostiles(&b) {
        std::fs::write(
            b.win.join("config.toml"),
            format!(
                "session = {}\ncwd = \"/tmp\"\n",
                serde_json::to_string(&n).unwrap()
            ),
        )
        .unwrap();
        let cfg = state::load_config(&b.win);
        assert_eq!(cfg.session.as_deref(), Some(n.as_str()));
        check(&b, &n, "config.toml", |_| {
            plan_launch(&Cli::default(), &State::default(), &cfg, false)
        });
    }
}

#[test]
fn cli_session_hostil() {
    let b = Base::new("l");
    for n in hostiles(&b) {
        check(&b, &n, "--session", |n| {
            plan_launch(
                &Cli {
                    session: Some(n.to_string()),
                    ..Cli::default()
                },
                &State::default(),
                &state::Config::default(),
                false,
            )
        });
    }
}

/// Segunda capa: aunque un nombre hostil llegara a `tmux_argv`, `#` se escapa y el nombre queda literal.
#[test]
fn tmux_argv_escapa_formatos() {
    let b = Base::new("e");
    let n = format!("#(touch {}/pwnI)-#{{host}}", b.dir);
    b.create(&n);
    assert_eq!(b.sessions(), vec![n], "el nombre debe quedar literal");
    b.assert_clean();
}

#[test]
fn nombre_valido_se_conserva() {
    let b = Base::new("v");
    let st = State {
        version: state::SCHEMA_VERSION,
        socket: b.sock.clone(),
        active: 0,
        tabs: vec![TabState {
            project: "proy".into(),
            cwd: "/tmp".into(),
            origin: "/tmp".into(),
            session: "mi_Sesion-3".into(),
            cmd: "bash".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let l = plan_launch(&Cli::default(), &st, &state::Config::default(), true);
    assert_eq!(l.ws.tabs[0].session, "mi_Sesion-3");
    assert!(l.warnings.is_empty());
    let l = plan_launch(
        &Cli {
            session: Some("ok-1".into()),
            ..Cli::default()
        },
        &State::default(),
        &state::Config::default(),
        false,
    );
    assert_eq!(l.ws.tabs[0].session, "ok-1");
    b.create("mi_Sesion-3");
    assert_eq!(b.sessions(), vec!["mi_Sesion-3".to_string()]);
    b.assert_clean();
}
