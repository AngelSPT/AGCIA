//! Integración real contra `wsl.exe` (ejecutar en Windows: `cargo.exe test -p agm-core`).
//! Usa un socket tmux propio (`agm-test-<pid>`) que se mata al terminar; nunca toca el servidor por defecto.
#![cfg(windows)]
use agm_core::conpty::{ConPty, ConptyApi};
use agm_core::pty::{tmux_argv, Command, Event, Spec};
use agm_core::session::TermSession;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

const DISTRO: &str = "Ubuntu";

struct TmuxSock(String);
impl TmuxSock {
    fn new(tag: &str) -> Self {
        TmuxSock(format!("agm-test-{}-{tag}", std::process::id()))
    }
}
impl Drop for TmuxSock {
    fn drop(&mut self) {
        let _ = std::process::Command::new("wsl.exe")
            .args(["-d", DISTRO, "--", "tmux", "-L", &self.0, "kill-server"])
            .output();
    }
}

/// Ruta WSL del `tmux/agm.conf` real del repo (story 02).
fn conf() -> String {
    let win = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tmux/agm.conf");
    let win = std::fs::canonicalize(win).expect("tmux/agm.conf");
    let win = win
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace(char::from(92), "/");
    let o = std::process::Command::new("wsl.exe")
        .args(["-d", DISTRO, "--", "wslpath", "-u", &win])
        .output()
        .unwrap();
    String::from_utf8(o.stdout).unwrap().trim().to_string()
}

fn open(spec: Spec) -> TermSession {
    let api = ConptyApi::load().expect("conpty.dll (scripts/fetch-conpty.sh)");
    TermSession::open(
        spec.cols,
        spec.rows,
        Box::new(move |d, e| ConPty::open(&api, &spec, d, e)),
    )
    .expect("abrir ConPty")
}

fn wait_for(s: &TermSession, what: &str, secs: u64, f: impl Fn(&str) -> bool) -> String {
    let t = Instant::now();
    loop {
        let txt = s.screen_text();
        if f(&txt) {
            return txt;
        }
        assert!(
            t.elapsed() < Duration::from_secs(secs),
            "timeout esperando {what}; pantalla:\n{txt}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn has_line(t: &str, l: &str) -> bool {
    t.lines().any(|x| x.trim() == l)
}

#[test]
fn bash_en_tmux_utf8_sin_cortes() {
    let sock = TmuxSock::new("utf8");
    let argv = tmux_argv(
        &sock.0,
        Some(&conf()),
        "t04-utf8",
        &["bash", "--norc", "-i"],
    );
    let s = open(Spec::new(80, 24, "/tmp", argv));
    wait_for(&s, "prompt", 20, |t| t.contains('$'));
    s.write("echo ñ😀\r".as_bytes());
    let t = wait_for(&s, "eco ñ😀", 10, |t| has_line(t, "ñ😀"));
    assert!(
        !t.contains('\u{FFFD}'),
        "carácter de reemplazo en pantalla:\n{t}"
    );
    let lat = s.take_latency_samples();
    assert!(!lat.is_empty(), "sin muestras de latencia");
    eprintln!("latencia escritura->salida (ns): {lat:?}");
    s.send(Command::Close);
}

#[test]
fn resize_y_eventos() {
    let sock = TmuxSock::new("rsz");
    let argv = tmux_argv(&sock.0, Some(&conf()), "t04-rsz", &["bash", "--norc", "-i"]);
    let s = open(Spec::new(80, 24, "/tmp", argv));
    wait_for(&s, "prompt", 20, |t| t.contains('$'));
    // Intermitente con carga (QA 08/13): se esperaba un Wakeup exacto justo tras ver el prompt, pero la cola puede traer
    // antes otros eventos o venir ya drenada. Se busca un Wakeup entre los eventos que llegan en una ventana holgada.
    let end = Instant::now() + Duration::from_secs(10);
    let mut woke = false;
    while !woke && Instant::now() < end {
        woke = matches!(
            s.events.recv_timeout(Duration::from_millis(200)),
            Ok(Event::Wakeup)
        );
    }
    assert!(woke, "sin Event::Wakeup en 10 s");
    s.send(Command::Resize {
        cols: 100,
        rows: 30,
    });
    s.write(b"tput cols; tput lines\r");
    wait_for(&s, "100 y 30", 10, |t| {
        has_line(t, "100") && has_line(t, "30")
    });
    s.send(Command::Close);
}

#[test]
fn close_50_veces_sin_cuelgue() {
    // 1) idempotencia: 50 close() sobre la misma PTY (timeout 5 s)
    let api = ConptyApi::load().unwrap();
    let (tx, rx) = channel();
    let pty = ConPty::open_cmdline(
        &api,
        80,
        24,
        "wsl.exe -d Ubuntu -- sleep 60",
        Box::new(|_| {}),
        Box::new(move |c| {
            let _ = tx.send(c);
        }),
    )
    .unwrap();
    let t = Instant::now();
    for _ in 0..50 {
        pty.close();
    }
    assert!(
        t.elapsed() < Duration::from_secs(5),
        "50 close() tardaron {:?}",
        t.elapsed()
    );
    rx.recv_timeout(Duration::from_secs(5))
        .expect("on_exit tras close");
    assert!(pty.exit_code().is_some());

    // 2) abrir+cerrar 50 PTY en bucle, cada close() < 5 s y on_exit siempre llega
    let t0 = Instant::now();
    let mut worst = Duration::ZERO;
    for i in 0..50 {
        let (tx, rx) = channel();
        let pty = ConPty::open_cmdline(
            &api,
            80,
            24,
            "wsl.exe -d Ubuntu -- sleep 60",
            Box::new(|_| {}),
            Box::new(move |c| {
                let _ = tx.send(c);
            }),
        )
        .unwrap();
        let t = Instant::now();
        pty.close();
        rx.recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|_| panic!("iteración {i}: sin on_exit en 5 s"));
        worst = worst.max(t.elapsed());
    }
    eprintln!(
        "50 open+close: total {:?}, peor close->exit {:?}",
        t0.elapsed(),
        worst
    );
    assert!(worst < Duration::from_secs(5));
}

#[test]
fn salida_natural_emite_exit() {
    let s = open(Spec::new(
        80,
        24,
        "/tmp",
        vec!["bash".into(), "-c".into(), "echo hola; exit 7".into()],
    ));
    let mut code = None;
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(15) {
        match s.events.recv_timeout(Duration::from_secs(1)) {
            Ok(Event::Exit(c)) => {
                code = Some(c);
                break;
            }
            Ok(Event::Wakeup) => s.ack_wakeup(),
            Err(_) => {}
        }
    }
    assert_eq!(code, Some(7));
    assert!(has_line(&s.screen_text(), "hola"));
}

/// `less` entra/sale de pantalla alternativa. Sin tmux el flag ALT_SCREEN del emulador conmuta.
#[test]
fn altscreen_less_sin_tmux() {
    let s = open(Spec::new(
        80,
        24,
        "/tmp",
        vec!["bash".into(), "--norc".into(), "-i".into()],
    ));
    wait_for(&s, "prompt", 20, |t| t.contains('$'));
    s.write(b"clear; echo MAIN_MARK\r");
    wait_for(&s, "MAIN_MARK", 10, |t| has_line(t, "MAIN_MARK"));
    s.write(b"less /etc/os-release\r");
    wait_for(&s, "less", 10, |_| s.is_alt_screen());
    let t = s.screen_text();
    assert!(
        t.contains("PRETTY_NAME") && !t.contains("MAIN_MARK"),
        "pantalla de less:\n{t}"
    );
    s.write(b"q");
    let t = wait_for(&s, "salir de alt-screen", 10, |_| !s.is_alt_screen());
    assert!(
        has_line(&t, "MAIN_MARK") && !t.contains("PRETTY_NAME"),
        "restos tras salir:\n{t}"
    );
    s.send(Command::Close);
}

/// Con tmux la terminal externa queda siempre en pantalla alternativa (tmux): se verifica por contenido, sin restos.
#[test]
fn altscreen_less_con_tmux_sin_restos() {
    let sock = TmuxSock::new("alt");
    let argv = tmux_argv(&sock.0, Some(&conf()), "t04-alt", &["bash", "--norc", "-i"]);
    let s = open(Spec::new(80, 24, "/tmp", argv));
    wait_for(&s, "prompt", 20, |t| t.contains('$'));
    s.write(b"clear; echo MAIN_MARK\r");
    wait_for(&s, "MAIN_MARK", 10, |t| has_line(t, "MAIN_MARK"));
    s.write(b"less /etc/os-release\r");
    let t = wait_for(&s, "less", 10, |t| t.contains("PRETTY_NAME"));
    assert!(
        !t.contains("MAIN_MARK"),
        "MAIN_MARK visible dentro de less:\n{t}"
    );
    s.write(b"q");
    let t = wait_for(&s, "volver a main", 10, |t| has_line(t, "MAIN_MARK"));
    assert!(
        !t.contains("PRETTY_NAME"),
        "restos de less tras salir:\n{t}"
    );
    s.send(Command::Close);
}
