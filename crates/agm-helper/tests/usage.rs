//! Story 63: `USAGE_REQ` por stdio contra el helper real (HOME y caché aislados; nunca toca el `~/.claude` del usuario).
use agm_proto::*;
use std::io::Write;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

struct H {
    child: Child,
    w: ChildStdin,
    rx: Receiver<Frame>,
    _home: tempfile::TempDir,
    _xdg: tempfile::TempDir,
    home: std::path::PathBuf,
}
fn spawn() -> H {
    let home = tempfile::tempdir().unwrap();
    let xdg = tempfile::tempdir().unwrap();
    let hp = home.path().to_path_buf();
    let mut child = Command::new(env!("CARGO_BIN_EXE_agm-helper"))
        .arg("--stdio")
        .env("HOME", &hp)
        .env("XDG_RUNTIME_DIR", xdg.path())
        .env("XDG_CACHE_HOME", hp.join("cache"))
        .env("AGM_NO_CLAUDE_VERSION", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let w = child.stdin.take().unwrap();
    let mut r: ChildStdout = child.stdout.take().unwrap();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        while let Ok(Some(f)) = Frame::read_from(&mut r) {
            if tx.send(f).is_err() {
                break;
            }
        }
    });
    H { child, w, rx, _home: home, _xdg: xdg, home: hp }
}
impl Drop for H {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl H {
    fn send(&mut self, f: Frame) {
        f.write_to(&mut self.w).unwrap();
    }
    fn next(&self) -> Msg {
        Msg::from_frame(&self.rx.recv_timeout(Duration::from_secs(20)).unwrap())
    }
}

fn line(ts: &str, id: &str, i: u64, o: u64) -> String {
    format!(r#"{{"type":"assistant","timestamp":"{ts}","message":{{"id":"{id}","model":"claude-opus-5-5","usage":{{"input_tokens":{i},"output_tokens":{o},"cache_creation_input_tokens":0,"cache_read_input_tokens":0}}}}}}"#)
}

#[test]
fn hello_declara_usage_sin_subir_la_version() {
    let mut h = spawn();
    h.send(Frame::json(HELLO, 0, &Hello { proto: PROTO_VERSION, app: "t".into() }));
    let Msg::HelloOk(ok) = h.next() else { panic!() };
    assert_eq!(ok.proto, 1);
    assert!(ok.features.iter().any(|f| f == FEATURE_USAGE), "{:?}", ok.features);
}

#[test]
fn usage_req_devuelve_datos_y_la_segunda_vez_no_relee() {
    let mut h = spawn();
    let d = h.home.join(".claude/projects/-p/s.jsonl");
    std::fs::create_dir_all(d.parent().unwrap()).unwrap();
    std::fs::write(&d, format!("{}\n{}\n", line("2026-01-01T10:00:00Z", "a", 3, 4), line("2026-01-01T10:01:00Z", "b", 1, 1))).unwrap();
    let size = std::fs::metadata(&d).unwrap().len();
    let req = UsageReq { range: "all".into(), since_ms: 0, until_ms: 1_800_000_000_000 };
    let ask = |h: &mut H, id: u32| {
        h.send(Frame::json(USAGE_REQ, id, &req));
        loop {
            match h.next() {
                Msg::UsageData { id: i, data } if i == id => return *data,
                Msg::Error { message, .. } => panic!("{message}"),
                _ => {}
            }
        }
    };
    let a = ask(&mut h, 5);
    assert_eq!((a.turns, a.tasks, a.agent_ms, a.bytes_read, a.bytes_total, a.files), (2, 1, 60_000, size, size, 1));
    assert_eq!(a.buckets.iter().map(|b| b.input + b.output).sum::<u64>(), 9);
    let b = ask(&mut h, 6);
    assert_eq!((b.turns, b.bytes_read), (2, 0), "caché caliente: no se relee nada");
    let extra = format!("{}\n", line("2026-01-01T10:02:00Z", "c", 1, 1));
    std::fs::OpenOptions::new().append(true).open(&d).unwrap().write_all(extra.as_bytes()).unwrap();
    let c = ask(&mut h, 7);
    assert_eq!((c.turns, c.bytes_read), (3, extra.len() as u64));
    assert!(h.home.join("cache/agcia/usage-v1.bin").is_file());
}

#[test]
fn usage_cancel_termina_sin_colgarse_y_peticion_invalida_responde_io() {
    let mut h = spawn();
    let dir = h.home.join(".claude/projects/-p");
    std::fs::create_dir_all(&dir).unwrap();
    let body: String = (0..2000).map(|i| line("2026-01-01T10:00:00Z", &format!("m{i}"), 1, 1) + "\n").collect();
    for i in 0..200 {
        std::fs::write(dir.join(format!("s{i}.jsonl")), &body).unwrap();
    }
    h.send(Frame::json(USAGE_REQ, 9, &UsageReq::default()));
    h.send(Frame::json(USAGE_CANCEL, 10, &UsageCancel { id: 9 }));
    // o termina con `cancelled`, o (si ganó la carrera) con datos completos: nunca se queda colgada
    loop {
        match h.next() {
            Msg::Error { id: 9, code, .. } => {
                assert_eq!(code.as_deref(), Some(CODE_CANCELLED));
                break;
            }
            Msg::UsageData { id: 9, .. } => break,
            _ => {}
        }
    }
    h.send(Frame::new(USAGE_REQ, 11, b"no es json".to_vec()));
    loop {
        if let Msg::Error { id: 11, code, .. } = h.next() {
            assert_eq!(code.as_deref(), Some(CODE_IO));
            break;
        }
    }
}
