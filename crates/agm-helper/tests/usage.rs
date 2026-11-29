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
    H {
        child,
        w,
        rx,
        _home: home,
        _xdg: xdg,
        home: hp,
    }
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
    format!(
        r#"{{"type":"assistant","timestamp":"{ts}","message":{{"id":"{id}","model":"claude-opus-5-5","usage":{{"input_tokens":{i},"output_tokens":{o},"cache_creation_input_tokens":0,"cache_read_input_tokens":0}}}}}}"#
    )
}

#[test]
fn hello_declara_usage_sin_subir_la_version() {
    let mut h = spawn();
    h.send(Frame::json(
        HELLO,
        0,
        &Hello {
            proto: PROTO_VERSION,
            app: "t".into(),
        },
    ));
    let Msg::HelloOk(ok) = h.next() else { panic!() };
    assert_eq!(ok.proto, 1);
    assert!(
        ok.features.iter().any(|f| f == FEATURE_USAGE),
        "{:?}",
        ok.features
    );
}

#[test]
fn usage_req_devuelve_datos_y_la_segunda_vez_no_relee() {
    let mut h = spawn();
    let d = h.home.join(".claude/projects/-p/s.jsonl");
    std::fs::create_dir_all(d.parent().unwrap()).unwrap();
    std::fs::write(
        &d,
        format!(
            "{}\n{}\n",
            line("2026-01-01T10:00:00Z", "a", 3, 4),
            line("2026-01-01T10:01:00Z", "b", 1, 1)
        ),
    )
    .unwrap();
    let size = std::fs::metadata(&d).unwrap().len();
    let req = UsageReq {
        range: "all".into(),
        since_ms: 0,
        until_ms: 1_800_000_000_000,
        ..Default::default()
    };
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
    assert_eq!(
        (
            a.turns,
            a.tasks,
            a.agent_ms,
            a.bytes_read,
            a.bytes_total,
            a.files
        ),
        (2, 1, 60_000, size, size, 1)
    );
    assert_eq!(a.buckets.iter().map(|b| b.input + b.output).sum::<u64>(), 9);
    let b = ask(&mut h, 6);
    assert_eq!(
        (b.turns, b.bytes_read),
        (2, 0),
        "caché caliente: no se relee nada"
    );
    let extra = format!("{}\n", line("2026-01-01T10:02:00Z", "c", 1, 1));
    std::fs::OpenOptions::new()
        .append(true)
        .open(&d)
        .unwrap()
        .write_all(extra.as_bytes())
        .unwrap();
    let c = ask(&mut h, 7);
    assert_eq!((c.turns, c.bytes_read), (3, extra.len() as u64));
    assert!(h.home.join("cache/agcia/usage-v1.bin").is_file());
}

#[test]
fn usage_cancel_termina_sin_colgarse_y_peticion_invalida_responde_io() {
    let mut h = spawn();
    let dir = h.home.join(".claude/projects/-p");
    std::fs::create_dir_all(&dir).unwrap();
    let body: String = (0..2000)
        .map(|i| line("2026-01-01T10:00:00Z", &format!("m{i}"), 1, 1) + "\n")
        .collect();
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

/// Story 65: `work_roots` + `day_start_ms` devuelven rama y commits del día (solo recuento y asuntos) de cada raíz, en su orden,
/// y degradan (`norepo`/`noroot`) sin romper la respuesta; el texto de los mensajes de los transcripts no aparece en ella.
#[test]
fn usage_req_con_work_roots_da_rama_y_commits_del_dia() {
    let mut h = spawn();
    let d = h.home.join(".claude/projects/-p/s.jsonl");
    std::fs::create_dir_all(d.parent().unwrap()).unwrap();
    let secret = r#"{"type":"user","timestamp":"2026-01-01T09:59:00Z","message":{"content":"TEXTO-SECRETO-DEL-USUARIO"}}"#;
    std::fs::write(
        &d,
        format!("{secret}\n{}\n", line("2026-01-01T10:00:00Z", "a", 3, 4)),
    )
    .unwrap();
    let repo = h.home.join("-r 'x\"y");
    let plain = h.home.join("sin repo");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::create_dir_all(&plain).unwrap();
    let g = |args: &[&str], date: &str| {
        let o = Command::new("git")
            .args(args)
            .current_dir(&repo)
            .env("GIT_AUTHOR_NAME", "d")
            .env("GIT_AUTHOR_EMAIL", "d@d")
            .env("GIT_COMMITTER_NAME", "d")
            .env("GIT_COMMITTER_EMAIL", "d@d")
            .env("GIT_AUTHOR_DATE", date)
            .env("GIT_COMMITTER_DATE", date)
            .output()
            .unwrap();
        assert!(o.status.success(), "{args:?}");
    };
    g(&["init", "-q", "-b", "dev"], "2026-03-10T00:00:00Z");
    g(
        &["commit", "-q", "--allow-empty", "-m", "viejo"],
        "2026-03-09T10:00:00Z",
    );
    g(
        &["commit", "-q", "--allow-empty", "-m", "nuevo uno"],
        "2026-03-10T11:00:00Z",
    );
    g(
        &["commit", "-q", "--allow-empty", "-m", "nuevo dos"],
        "2026-03-10T12:00:00Z",
    );
    let roots: Vec<String> = [repo.clone(), plain.clone(), h.home.join("no existe")]
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let req = UsageReq {
        range: "all".into(),
        until_ms: 1_800_000_000_000,
        work_roots: roots.clone(),
        day_start_ms: 1_773_118_800_000,
        ..Default::default()
    };
    h.send(Frame::json(USAGE_REQ, 3, &req));
    let data = loop {
        match h.next() {
            Msg::UsageData { id: 3, data } => break *data,
            Msg::Error { message, .. } => panic!("{message}"),
            _ => {}
        }
    };
    assert!(data.work_ok);
    assert_eq!(
        data.work
            .iter()
            .map(|w| (w.root.as_str(), w.state.as_str()))
            .collect::<Vec<_>>(),
        [
            (roots[0].as_str(), "ok"),
            (roots[1].as_str(), "norepo"),
            (roots[2].as_str(), "noroot")
        ]
    );
    let w = &data.work[0];
    assert_eq!((w.branch.as_str(), w.commits), ("dev", 2));
    assert_eq!(w.subjects, ["nuevo dos", "nuevo uno"]);
    assert!(
        !serde_json::to_string(&data)
            .unwrap()
            .contains("TEXTO-SECRETO"),
        "la respuesta no lleva texto de mensajes"
    );
    // sin raíces no se consulta git
    h.send(Frame::json(
        USAGE_REQ,
        4,
        &UsageReq {
            until_ms: 1_800_000_000_000,
            ..Default::default()
        },
    ));
    loop {
        if let Msg::UsageData { id: 4, data } = h.next() {
            assert!(data.work.is_empty());
            break;
        }
    }
}
