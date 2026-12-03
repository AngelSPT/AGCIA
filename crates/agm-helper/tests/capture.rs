//! Story 150 (FR-109, S325/S334): `CAPTURE_REQ`/`CAPTURE_DATA` con el binario real y un servidor tmux PROPIO
//! (`-L <socket-propio>` + `TMUX_TMPDIR` temporal: nunca las sesiones tmux del usuario). `HOME`/`XDG_RUNTIME_DIR` temporales.
//! Solo funcional (sin mediciones: story 170).
use agm_proto::*;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_agm-helper");

struct H {
    child: Child,
    w: ChildStdin,
    rx: Receiver<Frame>,
    features: Vec<String>,
    home: tempfile::TempDir,
    tmux_tmp: tempfile::TempDir,
    _xdg: tempfile::TempDir,
    socket: String,
}
impl Drop for H {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // Mata SOLO el servidor propio (socket único bajo TMUX_TMPDIR temporal).
        let _ = Command::new("tmux")
            .env_remove("TMUX")
            .env("TMUX_TMPDIR", self.tmux_tmp.path())
            .args(["-L", &self.socket, "kill-server"])
            .stderr(Stdio::null())
            .status();
    }
}

fn have_tmux() -> bool {
    Command::new("tmux")
        .arg("-V")
        .stdout(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn spawn() -> H {
    spawn_path(None)
}

/// `path`: PATH del helper (para anteponer un `tmux` falso y lento en las pruebas de `busy`/`cancelled`).
fn spawn_path(path: Option<&str>) -> H {
    let (home, xdg, tmux_tmp) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let socket = format!("agm-t150-{}", std::process::id());
    let mut cmd = Command::new(BIN);
    if let Some(p) = path {
        cmd.env("PATH", p);
    }
    let mut child = cmd
        .arg("--stdio")
        .env("HOME", home.path())
        .env("XDG_RUNTIME_DIR", xdg.path())
        .env("TMUX_TMPDIR", tmux_tmp.path())
        .env_remove("TMUX")
        .env("AGM_NO_CLAUDE_VERSION", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut w = child.stdin.take().unwrap();
    let mut r = child.stdout.take().unwrap();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        while let Ok(Some(f)) = Frame::read_from(&mut r) {
            if tx.send(f).is_err() {
                break;
            }
        }
    });
    Frame::json(
        HELLO,
        0,
        &Hello {
            proto: 1,
            app: "t".into(),
        },
    )
    .write_to(&mut w)
    .unwrap();
    let Msg::HelloOk(ok) = Msg::from_frame(&rx.recv_timeout(Duration::from_secs(5)).unwrap())
    else {
        panic!("sin HelloOk")
    };
    H {
        child,
        w,
        rx,
        features: ok.features,
        home,
        tmux_tmp,
        _xdg: xdg,
        socket,
    }
}

enum R {
    Data(CaptureData, Vec<u8>),
    Err(ErrorMsg),
}

impl H {
    fn tmux(&self, args: &[&str]) {
        let ok = Command::new("tmux")
            .env_remove("TMUX")
            .env("TMUX_TMPDIR", self.tmux_tmp.path())
            .args(["-L", &self.socket])
            .args(args)
            .stdin(Stdio::null())
            .status()
            .unwrap()
            .success();
        assert!(ok, "tmux {args:?}");
    }
    /// Servidor propio con `history-limit` alto y una sesión `s` que imprime 50 000 líneas `N000001..N050000`.
    fn start_session(&self) {
        let conf = self.tmux_tmp.path().join("t.conf");
        std::fs::write(&conf, "set -g history-limit 60000\n").unwrap();
        self.tmux(&[
            "-f",
            conf.to_str().unwrap(),
            "new-session",
            "-d",
            "-s",
            "s",
            "-x",
            "80",
            "-y",
            "24",
            "seq 1 50000 | awk '{printf \"N%06d\\n\", $1}'; sleep 600",
        ]);
    }
    fn req(&mut self, id: u32, r: &CaptureReq) -> R {
        Frame::json(CAPTURE_REQ, id, r)
            .write_to(&mut self.w)
            .unwrap();
        loop {
            let f = self
                .rx
                .recv_timeout(Duration::from_secs(20))
                .expect("sin respuesta");
            if f.id != id {
                continue;
            }
            if f.ty == ERROR {
                return R::Err(serde_json::from_slice(&f.payload).unwrap());
            }
            match Msg::from_frame(&f) {
                Msg::CaptureData { data, .. } => return R::Data(data, f.payload),
                o => panic!("inesperado: {o:?}"),
            }
        }
    }
    fn cap(&mut self, id: u32, session: &str, q: &str, cs: bool) -> R {
        let socket = self.socket.clone();
        self.req(
            id,
            &CaptureReq {
                socket,
                session: session.into(),
                query: q.into(),
                case_sensitive: cs,
            },
        )
    }
}

fn data(r: R) -> (CaptureData, Vec<u8>) {
    match r {
        R::Data(d, p) => (d, p),
        R::Err(e) => panic!("{e:?}"),
    }
}
fn err(r: R) -> ErrorMsg {
    match r {
        R::Err(e) => e,
        R::Data(d, _) => panic!("esperaba ERROR, llegó {d:?}"),
    }
}

#[test]
fn declara_la_feature_y_no_sube_la_version() {
    let h = spawn();
    assert!(h.features.iter().any(|f| f == FEATURE_CAPTURE));
    assert_eq!(PROTO_VERSION, 1);
}

#[test]
fn invalidos_responden_invalid() {
    let mut h = spawn();
    let s = h.socket.clone();
    for (sock, ses, q) in [
        ("a;b", "s", "x"),
        (s.as_str(), "$(id)", "x"),
        (s.as_str(), "a:b", "x"),
        (s.as_str(), "", "x"),
        (s.as_str(), "s", ""),
        (s.as_str(), "s", "a\nb"),
    ] {
        let e = err(h.req(
            1,
            &CaptureReq {
                socket: sock.into(),
                session: ses.into(),
                query: q.into(),
                case_sensitive: false,
            },
        ));
        assert_eq!(
            e.code.as_deref(),
            Some(CODE_INVALID),
            "{sock:?} {ses:?} {q:?}"
        );
    }
    // JSON roto
    Frame::new(CAPTURE_REQ, 7, b"{no".to_vec())
        .write_to(&mut h.w)
        .unwrap();
    loop {
        let f = h.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        if f.id == 7 {
            assert_eq!(f.ty, ERROR);
            break;
        }
    }
}

#[test]
fn sin_servidor_o_sin_sesion_es_error_sin_panico() {
    if !have_tmux() {
        eprintln!("tmux ausente: se omite");
        return;
    }
    let mut h = spawn();
    // Sin servidor en el socket propio.
    let e = err(h.cap(1, "s", "x", false));
    assert!(
        matches!(e.code.as_deref(), Some("failed" | "notmux")),
        "{e:?}"
    );
    // Con servidor pero sin esa sesión.
    h.tmux(&["new-session", "-d", "-s", "otra", "sleep 600"]);
    let e = err(h.cap(2, "inexistente", "x", false));
    assert_eq!(e.code.as_deref(), Some("failed"), "{e:?}");
}

#[test]
fn cincuenta_mil_lineas_posiciones_correctas_y_sin_texto() {
    if !have_tmux() {
        eprintln!("tmux ausente: se omite");
        return;
    }
    let mut h = spawn();
    h.start_session();
    // Espera (acotada) a que el panel termine de imprimir las 50 000 líneas.
    let t0 = Instant::now();
    loop {
        let (d, _) = data(h.cap(1, "s", "N050000", true));
        if !d.matches.is_empty() {
            break;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(30),
            "el panel no terminó"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    let (d, raw) = data(h.cap(2, "s", "N000010", true));
    assert_eq!(
        d.matches,
        vec![CaptureMatch {
            line: 9,
            col: 0,
            len: 7
        }]
    );
    assert!(d.lines >= 50_000 && d.history >= 49_000, "{d:?}");
    assert!(!d.truncated);
    let txt = String::from_utf8_lossy(&raw);
    assert!(
        !txt.contains("N0000"),
        "la respuesta no debe llevar texto: {txt}"
    );
    // Insensible/sensible a mayúsculas.
    assert_eq!(data(h.cap(3, "s", "n000010", false)).0.matches.len(), 1);
    assert!(data(h.cap(4, "s", "n000010", true)).0.matches.is_empty());
    // Más de 5 000 coincidencias ⇒ truncated.
    let (d, _) = data(h.cap(5, "s", "N0", true));
    assert!(d.truncated);
    assert_eq!(d.matches.len(), CAPTURE_MAX_MATCHES);
    // Privacidad: nada escrito en HOME (ni caché de disco).
    assert_eq!(std::fs::read_dir(h.home.path()).unwrap().count(), 0);
}

/// `tmux` falso (script) que tarda ~1 s y devuelve unas líneas: determinista para `busy` y `cancelled`.
fn lento() -> (tempfile::TempDir, String) {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("tmux");
    std::fs::write(
        &p,
        "#!/bin/sh\nsleep 1\ncase \"$3\" in capture-pane) printf 'uno\\nAGUJA\\n';; display-message) echo 0;; esac\n",
    )
    .unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:/usr/bin:/bin", d.path().display());
    (d, path)
}

fn send(h: &mut H, id: u32, ses: &str) {
    let r = CaptureReq {
        socket: h.socket.clone(),
        session: ses.into(),
        query: "aguja".into(),
        case_sensitive: false,
    };
    Frame::json(CAPTURE_REQ, id, &r).write_to(&mut h.w).unwrap();
}

fn recoger(h: &mut H, n: usize) -> std::collections::HashMap<u32, Option<String>> {
    let mut m = std::collections::HashMap::new();
    while m.len() < n {
        let f =
            h.rx.recv_timeout(Duration::from_secs(15))
                .expect("sin respuesta");
        if f.ty == ERROR {
            let e: ErrorMsg = serde_json::from_slice(&f.payload).unwrap();
            m.insert(f.id, Some(e.code.unwrap_or_default()));
        } else if f.ty == CAPTURE_DATA {
            m.insert(f.id, None);
        }
    }
    m
}

/// QA 150: ráfaga de 4 sesiones distintas con tmux lento: solo 2 capturas a la vez, las otras `busy` al instante.
#[test]
fn rafaga_de_mas_de_dos_responde_busy() {
    let (_d, path) = lento();
    let mut h = spawn_path(Some(&path));
    for (i, s) in ["a", "b", "c", "d"].iter().enumerate() {
        send(&mut h, i as u32 + 1, s);
    }
    let r = recoger(&mut h, 4);
    let busy = r.values().filter(|v| v.as_deref() == Some("busy")).count();
    let ok = r.values().filter(|v| v.is_none()).count();
    assert_eq!((busy, ok), (2, 2), "{r:?}");
    // Liberados los huecos, una nueva petición vuelve a funcionar.
    send(&mut h, 9, "a");
    assert_eq!(recoger(&mut h, 1)[&9], None);
}

/// QA 150: una segunda petición de la misma sesión sustituye a la primera (`cancelled`); la vigente responde datos.
#[test]
fn sustitucion_misma_sesion_responde_cancelled() {
    let (_d, path) = lento();
    let mut h = spawn_path(Some(&path));
    send(&mut h, 1, "misma");
    send(&mut h, 2, "misma");
    let r = recoger(&mut h, 2);
    assert_eq!(r[&1].as_deref(), Some(CODE_CANCELLED), "{r:?}");
    assert_eq!(r[&2], None, "{r:?}");
}
