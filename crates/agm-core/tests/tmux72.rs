//! Story 72 (FR-54, architecture §11.3, R36): «sin camino de bloqueo» ampliado con el ARRASTRE de la barra, con tmux REAL,
//! un cliente tmux de verdad (pty de `script(1)`, como la app por ConPTY) y el helper REAL de `target/debug`. Sockets propios
//! (`agm-d72-*`), nunca los servidores del usuario.
//! - Arrastrar el pulgar (política `BarCtl` + `ScrollRoute`) navega el historial (`scroll_position` = `goto-line N`); soltar
//!   en el fondo vuelve a la vista viva y lo tecleado llega al shell. Repetido varias veces.
//! - Soltar arriba deja el modo copia (como la rueda); Esc sale y la consulta devuelve el pulgar al fondo.
//! - Modo degradado (sin helper): nada durante el arrastre, UNA orden al soltar, y se puede teclear igual.
//!   Se omite (con aviso) sin `tmux` o sin `script`.
#![cfg(unix)]
use agm_core::helper_client::HelperClient;
use agm_core::pty::tmux_argv_cwd_nonce;
use agm_core::tmuxscroll::{BarCtl, FastFn, ScrollRoute, SlowFn, TmuxOp};
use agm_core::tree::HelperPool;
use agm_proto::TmuxReq;
use std::io::Write;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn have_all() -> bool {
    let ok = Command::new("tmux")
        .arg("-V")
        .output()
        .is_ok_and(|o| o.status.success())
        && Command::new("script").arg("--version").output().is_ok();
    if !ok {
        eprintln!("tmux o script no disponibles: se omite");
    }
    ok
}
fn conf_path() -> String {
    std::fs::canonicalize(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tmux/agm.conf"),
    )
    .unwrap()
    .to_string_lossy()
    .into_owned()
}
fn helper_bin() -> String {
    let bin = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/debug/agm-helper");
    if !std::path::Path::new(bin).exists() {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let st = Command::new(cargo)
            .args(["build", "-p", "agm-helper"])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .status();
        assert!(
            st.is_ok_and(|s| s.success()) && std::path::Path::new(bin).exists(),
            "no se pudo compilar agm-helper"
        );
    }
    bin.to_string()
}

struct Srv {
    sock: String,
    dir: std::path::PathBuf,
    clients: Vec<Child>,
}
impl Srv {
    fn new(tag: &str) -> Srv {
        let sock = format!("agm-d72-{tag}-{}", std::process::id());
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
    fn wait(&self, what: &str, mut f: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(8);
        while Instant::now() < end {
            if f() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("tiempo agotado esperando: {what}");
    }
    /// Cliente tmux con un pty real, con el argv de la app (`new -A`, agm.conf, menús desvinculados).
    fn attach(&mut self, session: &str) -> ChildStdin {
        let argv = tmux_argv_cwd_nonce(
            &self.sock,
            Some(&conf_path()),
            session,
            "/tmp",
            &["bash", "--norc", "-c", "exec bash --norc"],
            "a1b2c3d4e5f60718",
        );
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
    fn fmt(&self, session: &str, f: &str) -> String {
        self.tmux(&["display", "-p", "-t", &format!("={session}:"), f])
    }
    fn slow(&self) -> SlowFn {
        Box::new(|args: &[String]| {
            Command::new("tmux")
                .args(args)
                .output()
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        })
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
}

/// Envía y confirma lo pendiente (la app hace lo mismo desde su hilo de UI, una orden en vuelo). Devuelve las órdenes.
fn pump(c: &mut BarCtl, r: &ScrollRoute, session: &str) -> Vec<TmuxOp> {
    let mut v = vec![];
    while let Some(op) = c.next(Instant::now()) {
        v.push(op);
        let res = r.run(session, op);
        assert!(res.is_some(), "{op:?} sin respuesta");
        c.done(res);
    }
    v
}

/// Sesión con historial, cliente adjunto y la barra al fondo.
fn prepare(s: &mut Srv, session: &str, r: &ScrollRoute) -> (ChildStdin, BarCtl) {
    let mut w = s.attach(session);
    s.wait("cliente adjunto", || {
        s.tmux(&["list-clients", "-t", &format!("={session}"), "-F", "x"]) == "x"
    });
    send(&mut w, b"seq 1 400\r");
    s.wait("historial", || {
        s.fmt(session, "#{history_size}")
            .parse::<u32>()
            .is_ok_and(|h| h >= 370)
    });
    // que termine de llegar la salida (el prompt) antes de fijar la barra
    let mut last = String::new();
    s.wait("salida quieta", || {
        std::thread::sleep(Duration::from_millis(150));
        let h = s.fmt(session, "#{history_size}");
        std::mem::replace(&mut last, h.clone()) == h
    });
    let mut c = BarCtl::default();
    assert!(c.adopt(r.run(session, TmuxOp::Query).expect("consulta")));
    let m = c
        .metrics()
        .expect("hay barra tras > 1 pantalla de salida (AC1)");
    assert_eq!(m.offset, m.max_offset(), "pulgar al fondo");
    (w, c)
}

/// Lo tecleado llega al shell (crea el archivo) = la entrada NO está bloqueada.
fn can_type(s: &Srv, w: &mut ChildStdin, session: &str, tag: &str) {
    assert_eq!(
        s.fmt(session, "#{pane_in_mode}"),
        "0",
        "{tag}: fuera del modo copia"
    );
    let f = s.dir.join(tag);
    send(w, format!("echo {tag} > {}\r", f.display()).as_bytes());
    s.wait(&format!("{tag}: el shell recibe las teclas"), || f.exists());
}

/// La salida del eco cambió el historial: la consulta por salida de la app (S154 (a)) lo refresca.
fn after_output(s: &Srv, c: &mut BarCtl, r: &ScrollRoute, session: &str) {
    let mut last = String::new();
    s.wait("salida quieta", || {
        std::thread::sleep(Duration::from_millis(100));
        let h = s.fmt(session, "#{history_size}");
        std::mem::replace(&mut last, h.clone()) == h
    });
    assert!(c.adopt(r.run(session, TmuxOp::Query).unwrap()));
}

fn drag_rounds(s: &mut Srv, r: &ScrollRoute, degraded: bool) {
    let session = "d-0";
    let (mut w, mut c) = prepare(s, session, r);
    for round in 0..5 {
        let max = c.metrics().unwrap().max_offset();
        c.press();
        let mut sent = 0;
        for frac in [0.8, 0.5, 0.1, 0.0, 0.6, 0.3] {
            let o = (max as f64 * frac) as u32;
            c.drag_to(o, degraded);
            let ops = pump(&mut c, r, session);
            sent += ops.len();
            if !degraded {
                assert_eq!(
                    ops,
                    vec![TmuxOp::Goto {
                        n: c.known().unwrap().history - o
                    }]
                );
                assert_eq!(s.fmt(session, "#{pane_in_mode}"), "1");
                assert_eq!(
                    s.fmt(session, "#{scroll_position}").parse::<u32>().unwrap(),
                    c.known().unwrap().history - o,
                    "posición real de tmux = pulgar"
                );
            }
        }
        assert_eq!(
            sent,
            if degraded { 0 } else { 6 },
            "degradado: nada durante el arrastre"
        );
        // al fondo y soltar ⇒ vista viva
        c.drag_to(max + 50, degraded);
        pump(&mut c, r, session);
        c.release(degraded);
        let ops = pump(&mut c, r, session);
        if degraded {
            assert!(
                ops.is_empty(),
                "degradado sin modo copia al soltar en el fondo: nada que cancelar ({ops:?})"
            );
        } else {
            assert_eq!(ops, vec![TmuxOp::Cancel]);
        }
        assert!(!c.busy() && !c.holding(Instant::now()));
        let m = c.metrics().unwrap();
        assert_eq!(m.offset, m.max_offset(), "pulgar al fondo");
        can_type(s, &mut w, session, &format!("fondo{round}"));
        after_output(s, &mut c, r, session);
    }
    // soltar arriba: queda en modo copia (como la rueda), con la posición del pulgar
    let max = c.metrics().unwrap().max_offset();
    c.press();
    c.drag_to(max / 3, degraded);
    pump(&mut c, r, session);
    c.release(degraded);
    let ops = pump(&mut c, r, session);
    let want = c.known().unwrap().history - max / 3;
    if degraded {
        assert_eq!(
            ops,
            vec![TmuxOp::Goto { n: want }],
            "degradado: UN goto-line al soltar"
        );
    }
    assert_eq!(s.fmt(session, "#{pane_in_mode}"), "1");
    assert_eq!(
        s.fmt(session, "#{scroll_position}").parse::<u32>().unwrap(),
        want
    );
    assert_eq!(c.metrics().unwrap().offset, max / 3);
    // Esc (tecla al cliente) sale; la consulta diferida de la story 52 devuelve el pulgar al fondo
    send(&mut w, b"\x1b");
    s.wait("Esc sale del modo copia", || {
        s.fmt(session, "#{pane_in_mode}") == "0"
    });
    assert!(c.adopt(r.run(session, TmuxOp::Query).unwrap()));
    let m = c.metrics().unwrap();
    assert_eq!(m.offset, m.max_offset());
    can_type(s, &mut w, session, "trasesc");
    after_output(s, &mut c, r, session);
    // de nuevo arriba y el pulgar al fondo de un clic en el canal (sin arrastre)
    let max = c.metrics().unwrap().max_offset();
    c.jump(0);
    pump(&mut c, r, session);
    assert_eq!(s.fmt(session, "#{pane_in_mode}"), "1");
    c.jump(max);
    assert_eq!(pump(&mut c, r, session), vec![TmuxOp::Cancel]);
    can_type(s, &mut w, session, "trascanal");
    // en pantalla alternativa no hay barra
    send(&mut w, b"printf '\\033[?1049h'; sleep 30\r");
    s.wait("pantalla alternativa", || {
        s.fmt(session, "#{alternate_on}") == "1"
    });
    assert!(c.adopt(r.run(session, TmuxOp::Query).unwrap()));
    assert!(c.metrics().is_none(), "sin barra en pantalla alternativa");
}

#[test]
fn arrastre_con_helper_y_soltar_en_el_fondo_deja_teclear() {
    if !have_all() {
        return;
    }
    let mut s = Srv::new("rapido");
    let bin = helper_bin();
    let pool = HelperPool::with_spawner(Box::new(move |_| {
        HelperClient::spawn_isolated(&bin, "test72")
    }));
    let fast: FastFn = Box::new(move |r: &TmuxReq| pool.tmux("test", r));
    let r = ScrollRoute::new(
        &s.sock,
        Some(fast),
        Box::new(|_: &[String]| panic!("no debe degradarse")),
        Box::new(|_| panic!("sin aviso")),
    );
    drag_rounds(&mut s, &r, false);
    assert!(!r.degraded());
}

#[test]
fn arrastre_degradado_aplica_al_soltar_y_deja_teclear() {
    if !have_all() {
        return;
    }
    let mut s = Srv::new("lento");
    let n = Arc::new(Mutex::new(0));
    let n2 = n.clone();
    let r = ScrollRoute::new(
        &s.sock,
        None,
        s.slow(),
        Box::new(move |_| *n2.lock().unwrap() += 1),
    );
    assert!(r.degraded());
    drag_rounds(&mut s, &r, true);
    assert_eq!(*n.lock().unwrap(), 1, "aviso único");
}

/// Defecto visto en Windows real (corregido): con salida continua el historial crece durante el arrastre; soltar con el
/// pulgar al fondo debe dejar la vista viva (y no el modo copia «en el fondo»).
#[test]
fn arrastre_al_fondo_con_salida_continua_vuelve_a_la_vista_viva() {
    if !have_all() {
        return;
    }
    let mut s = Srv::new("salida");
    let n = Arc::new(Mutex::new(0));
    let n2 = n.clone();
    let r = ScrollRoute::new(
        &s.sock,
        None,
        s.slow(),
        Box::new(move |_| *n2.lock().unwrap() += 1),
    );
    let session = "o-0";
    let (mut w, mut c) = prepare(&mut s, session, &r);
    send(
        &mut w,
        b"for i in $(seq 400); do echo linea-$i; sleep 0.01; done\r",
    );
    for round in 0..3 {
        // con helper (no degradado): órdenes durante el arrastre mientras el historial crece
        c.press();
        for frac in [0.5, 0.2, 0.7] {
            let max = c.metrics().unwrap().max_offset();
            c.drag_to((max as f64 * frac) as u32, false);
            pump(&mut c, &r, session);
            std::thread::sleep(Duration::from_millis(60));
        }
        let max = c.metrics().unwrap().max_offset();
        c.drag_to(max, false);
        pump(&mut c, &r, session);
        std::thread::sleep(Duration::from_millis(80)); // más salida antes de soltar
        c.release(false);
        assert_eq!(
            pump(&mut c, &r, session),
            vec![TmuxOp::Cancel],
            "ronda {round}"
        );
        assert_eq!(
            s.fmt(session, "#{pane_in_mode}"),
            "0",
            "ronda {round}: vista viva"
        );
    }
    s.wait("fin de la salida", || {
        s.tmux(&["capture-pane", "-p", "-t", &format!("={session}:")])
            .contains("linea-400")
    });
    can_type(&s, &mut w, session, "trassalida");
}
