//! Story 52 (FR-37, architecture §10.1): entrada bloqueada con tmux REAL (socket propio `agmdev52-*`, nunca los servidores del usuario).
//! Un cliente tmux de verdad cuelga de un pty creado con `script(1)` y recibe secuencias de ratón SGR como las que reenvía la app.
//! - Hipótesis 1: la rueda arriba mete a tmux en modo copia (`mouse on`) y las teclas no llegan al shell; `recover_session` lo saca.
//! - Hipótesis 2: el clic derecho abre el `display-menu` de tmux y captura la siguiente tecla; con `agm.conf` o con el encadenado
//!   por panel (`MOUSE_MENU_KEYS`) ya no hay menú.
//! - AC3: matar el cliente deja la sesión viva sin clientes; `recover_session` lo detecta (`Detached`), el reenganche `new -A` de la
//!   app vuelve a la MISMA sesión y el proceso del panel conserva su PID.
//!   Se omite sin `tmux`, `script` o `wsl.exe` (las funciones de `sessions` lanzan `wsl.exe -d <distro> --exec tmux …`).
#![cfg(unix)]
use agm_core::pty::{tmux_argv_cwd_nonce, MOUSE_MENU_KEYS};
use agm_core::sessions::{needs_reattach, recover_session, ClientState};
use std::io::Write;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::Duration;

fn ok(cmd: &str, arg: &str) -> bool {
    Command::new(cmd)
        .arg(arg)
        .output()
        .is_ok_and(|o| o.status.success())
}
fn have_all() -> bool {
    ok("tmux", "-V")
        && Command::new("script").arg("--version").output().is_ok()
        && Command::new("wsl.exe")
            .args(["-d", &distro(), "--exec", "true"])
            .output()
            .is_ok_and(|o| o.status.success())
}
fn distro() -> String {
    std::env::var("WSL_DISTRO_NAME").unwrap_or_else(|_| "Ubuntu".into())
}
fn conf_path() -> String {
    std::fs::canonicalize(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tmux/agm.conf"),
    )
    .unwrap()
    .to_string_lossy()
    .into_owned()
}

struct Srv {
    sock: String,
    dir: std::path::PathBuf,
    clients: Vec<Child>,
}
impl Srv {
    fn new(tag: &str) -> Srv {
        let sock = format!("agmdev52-{tag}-{}", std::process::id());
        let dir = std::env::temp_dir().join(&sock);
        std::fs::create_dir_all(&dir).unwrap();
        Srv {
            sock,
            dir,
            clients: vec![],
        }
    }
    fn tmux(&self, args: &[&str]) -> String {
        let o = Command::new("tmux")
            .args(["-L", &self.sock])
            .args(args)
            .output()
            .expect("tmux");
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    }
    fn wait(&self, mut f: impl FnMut() -> bool) -> bool {
        for _ in 0..60 {
            if f() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    }
    /// Cliente tmux con un pty real (`script`); `argv` es lo que ejecuta (con `exec`). Devuelve su entrada para enviar teclas/ratón.
    fn attach(&mut self, argv: &[String]) -> ChildStdin {
        let q = |a: &str| format!("'{}'", a.replace('\'', "'\\''"));
        let line = format!(
            "stty cols 80 rows 24; exec {}",
            argv.iter().map(|a| q(a)).collect::<Vec<_>>().join(" ")
        );
        let mut c = Command::new("script")
            .args(["-qfc", &line, "/dev/null"])
            .env("TERM", "xterm-256color")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdin = c.stdin.take().unwrap();
        self.clients.push(c);
        stdin
    }
    fn pids(&self, session: &str) -> Vec<String> {
        self.tmux(&[
            "list-clients",
            "-t",
            &format!("={session}"),
            "-F",
            "#{client_pid}",
        ])
        .lines()
        .map(String::from)
        .collect()
    }
    fn pane_pid(&self, session: &str) -> String {
        self.tmux(&[
            "display",
            "-p",
            "-t",
            &format!("={session}:"),
            "#{pane_pid}",
        ])
    }
    fn in_mode(&self, session: &str) -> String {
        self.tmux(&[
            "display",
            "-p",
            "-t",
            &format!("={session}:"),
            "#{pane_in_mode}",
        ])
    }
    fn panes(&self, session: &str) -> usize {
        self.tmux(&["list-panes", "-t", &format!("={session}:"), "-F", "x"])
            .matches('x')
            .count()
    }
    fn root_keys(&self) -> String {
        self.tmux(&["list-keys", "-T", "root"])
    }
}
impl Drop for Srv {
    fn drop(&mut self) {
        let _ = Command::new("tmux")
            .args(["-L", &self.sock, "kill-server"])
            .output();
        for c in &mut self.clients {
            let _ = c.kill();
            let _ = c.wait();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn send(w: &mut ChildStdin, b: &[u8]) {
    w.write_all(b).unwrap();
    w.flush().unwrap();
    std::thread::sleep(Duration::from_millis(300));
}

/// Argv de la app (`tmux_argv_cwd_nonce`: `new -A -s` + remain-on-exit + unbind de menús + `@agm_cwd`).
fn app_argv(sock: &str, conf: Option<&str>, session: &str, cmd: &[&str]) -> Vec<String> {
    tmux_argv_cwd_nonce(sock, conf, session, "/tmp", cmd, "a1b2c3d4e5f60718")
}

#[test]
fn rueda_en_modo_copia_bloquea_el_shell_y_recuperar_sale_sin_matar_nada() {
    if !have_all() {
        return;
    }
    let mut s = Srv::new("rueda");
    let conf = conf_path();
    let argv = app_argv(
        &s.sock,
        Some(&conf),
        "r-0",
        &["bash", "--norc", "-c", "exec bash --norc"],
    );
    let mut w = s.attach(&argv);
    assert!(s.wait(|| s.pids("r-0").len() == 1), "cliente adjunto");
    let pid = s.pane_pid("r-0");
    // Hipótesis 1: rueda arriba = modo copia de tmux; sin salir de él, la tecla NO llega al shell.
    send(&mut w, b"\x1b[<64;5;5M");
    send(&mut w, b"\x1b[<64;5;5M");
    assert_eq!(
        s.in_mode("r-0"),
        "1",
        "hipótesis 1 reproducida: la rueda mete a tmux en modo copia"
    );
    let f1 = s.dir.join("uno");
    send(&mut w, format!("echo uno > {}\r", f1.display()).as_bytes());
    assert!(!f1.exists(), "en modo copia el shell no recibe las letras");
    // «Recuperar terminal» (paso en hilo): cancela el modo copia y comprueba el cliente (sigue adjunto).
    let log = |_: String| {};
    let rep = recover_session(&distro(), &s.sock, "r-0", &log);
    assert!(
        rep.copy_mode_clear && rep.client == ClientState::Attached(1),
        "{rep:?}"
    );
    assert!(!needs_reattach(false, rep.client));
    assert_eq!(s.in_mode("r-0"), "0");
    send(&mut w, format!("echo uno > {}\r", f1.display()).as_bytes());
    assert!(
        s.wait(|| f1.exists()),
        "tras recuperar, el shell recibe teclas"
    );
    assert_eq!(s.pane_pid("r-0"), pid, "mismo proceso del panel");
    assert_eq!(s.panes("r-0"), 1);
    // Esc sale del modo copia con mode-keys vi (agm.conf: Esc = cancel también en copy-mode-vi)
    s.tmux(&["set", "-g", "mode-keys", "vi"]);
    send(&mut w, b"\x1b[<64;5;5M");
    assert_eq!(s.in_mode("r-0"), "1");
    send(&mut w, b"\x1b");
    assert!(
        s.wait(|| s.in_mode("r-0") == "0"),
        "Esc sale del modo copia aun con mode-keys vi"
    );
}

#[test]
fn el_clic_derecho_ya_no_abre_el_menu_de_tmux_ni_captura_el_teclado() {
    if !have_all() {
        return;
    }
    // Servidor «antiguo» (sin los unbind de agm.conf): `mouse on` a secas, como un servidor iniciado con la configuración previa.
    let mut s = Srv::new("menu");
    let mut old = s.attach(&[
        "tmux".into(),
        "-L".into(),
        s.sock.clone(),
        "-f".into(),
        "/dev/null".into(),
        "new".into(),
        "-s".into(),
        "m-0".into(),
        "bash --norc".into(),
        ";".into(),
        "set".into(),
        "-g".into(),
        "mouse".into(),
        "on".into(),
    ]);
    assert!(s.wait(|| s.pids("m-0").len() == 1));
    assert!(
        s.root_keys().contains("MouseDown3Pane"),
        "el servidor antiguo trae el menú por defecto"
    );
    send(&mut old, b"\x1b[<2;5;5M");
    send(&mut old, b"v"); // atajo «Vertical Split» del menú: si el menú captura, parte el panel
    assert_eq!(
        s.panes("m-0"),
        2,
        "hipótesis 2 reproducida: el menú de tmux captura la tecla (parte el panel)"
    );
    // Un panel nuevo adjuntado con el argv de la app desvincula los menús en ESE servidor ya iniciado.
    let argv = app_argv(
        &s.sock,
        None,
        "m-1",
        &["bash", "--norc", "-c", "exec bash --norc"],
    );
    let mut w = s.attach(&argv);
    assert!(s.wait(|| s.pids("m-1").len() == 1));
    let keys = s.root_keys();
    for k in MOUSE_MENU_KEYS {
        assert!(
            !keys.lines().any(|l| l.split_whitespace().nth(3) == Some(k)),
            "{k} sigue vinculado:\n{keys}"
        );
    }
    send(&mut w, b"\x1b[<2;5;5M");
    send(&mut w, b"v");
    assert_eq!(
        s.panes("m-1"),
        1,
        "sin menú: la tecla llega al shell, no parte el panel"
    );
    send(&mut w, b"\x1b[<2;5;5m"); // el «up» que ahora envía la app
}

#[test]
fn agm_conf_no_vincula_menus_de_raton_y_esc_cancela_el_modo_copia() {
    if !have_all() {
        return;
    }
    let s = Srv::new("conf");
    let out = Command::new("tmux")
        .args([
            "-L",
            &s.sock,
            "-f",
            &conf_path(),
            "new",
            "-d",
            "-s",
            "c-0",
            "sleep 60",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "agm.conf carga sin errores: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let keys = s.root_keys();
    for k in MOUSE_MENU_KEYS {
        assert!(
            !keys.lines().any(|l| l.split_whitespace().nth(3) == Some(k)),
            "{k} vinculado con agm.conf"
        );
    }
    assert!(
        keys.contains("WheelUpPane"),
        "la rueda sigue siendo de tmux (scroll del historial)"
    );
    for t in ["copy-mode", "copy-mode-vi"] {
        let l = s.tmux(&["list-keys", "-T", t]);
        assert!(
            l.lines()
                .any(|l| l.contains("Escape") && l.trim_end().ends_with("send-keys -X cancel")),
            "{t}: Esc cancela"
        );
    }
}

#[test]
fn matar_el_cliente_se_detecta_y_el_reenganche_vuelve_a_la_misma_sesion_con_el_mismo_pid() {
    if !have_all() {
        return;
    }
    let mut s = Srv::new("cliente");
    let conf = conf_path();
    let argv = app_argv(
        &s.sock,
        Some(&conf),
        "k-0",
        &["bash", "--norc", "-c", "exec sleep 300"],
    );
    let _w = s.attach(&argv);
    assert!(s.wait(|| s.pids("k-0").len() == 1));
    let pid = s.pane_pid("k-0");
    assert!(!pid.is_empty());
    let log = |_: String| {};
    assert_eq!(
        recover_session(&distro(), &s.sock, "k-0", &log).client,
        ClientState::Attached(1)
    );
    // matar el cliente tmux del panel (kill -9 de su PID, como cuando muere la cadena ConPTY → wsl.exe → tmux)
    let cp = s.pids("k-0")[0].clone();
    assert!(Command::new("kill")
        .args(["-9", &cp])
        .status()
        .unwrap()
        .success());
    assert!(s.wait(|| s.pids("k-0").is_empty()), "sin clientes");
    let rep = recover_session(&distro(), &s.sock, "k-0", &log);
    assert_eq!(rep.client, ClientState::Detached, "{rep:?}");
    assert!(needs_reattach(false, rep.client) && needs_reattach(true, rep.client));
    assert_eq!(
        s.pane_pid("k-0"),
        pid,
        "la sesión y su proceso siguen vivos"
    );
    // reenganche (lo que hace `TmuxOps::reopen`): el MISMO argv de la app con `new -A` se une a la sesión existente
    let _w2 = s.attach(&argv);
    assert!(s.wait(|| s.pids("k-0").len() == 1), "reenganchado");
    assert_eq!(
        s.pane_pid("k-0"),
        pid,
        "mismo PID del proceso tras el reenganche"
    );
    assert_eq!(
        s.tmux(&["list-sessions", "-F", "#{session_name}"]),
        "k-0",
        "no se creó otra sesión"
    );
    assert_eq!(
        recover_session(&distro(), &s.sock, "k-0", &log).client,
        ClientState::Attached(1)
    );
    // sesión desaparecida: no se reengancha (crearía otra)
    s.tmux(&["new-session", "-d", "-s", "otra-0", "sleep 300"]);
    s.tmux(&["kill-session", "-t", "=k-0"]);
    let gone = recover_session(&distro(), &s.sock, "k-0", &log);
    assert_eq!(gone.client, ClientState::SessionGone);
    assert!(!needs_reattach(true, gone.client));
    assert_eq!(
        s.tmux(&["list-sessions", "-F", "#{session_name}"]),
        "otra-0",
        "recuperar no mata ni crea sesiones"
    );
}
