//! Story 135 (FR-96, S311/S312): `SEARCH_REQ`/`SEARCH_DATA`/`SEARCH_CANCEL` con el binario real. `XDG_RUNTIME_DIR` propio (nunca
//! el `hook.sock` real), `AGM_NO_RG=1` o un `rg` simulado en `AGM_RG`, y árboles temporales propios. Solo funcional.
use agm_proto::*;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_agm-helper");

struct H {
    child: Child,
    w: ChildStdin,
    rx: Receiver<Frame>,
    features: Vec<String>,
    _xdg: tempfile::TempDir,
}
impl Drop for H {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// `rg` = valor de `AGM_RG` (None = `AGM_NO_RG=1`, recorrido propio).
fn spawn(rg: Option<&Path>) -> H {
    let xdg = tempfile::tempdir().unwrap();
    let mut c = Command::new(BIN);
    c.arg("--stdio")
        .env("XDG_RUNTIME_DIR", xdg.path())
        .env("AGM_NO_CLAUDE_VERSION", "1")
        .env_remove("AGM_RG")
        .env_remove("AGM_NO_RG")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    match rg {
        Some(p) => c.env("AGM_RG", p),
        None => c.env("AGM_NO_RG", "1"),
    };
    let mut child = c.spawn().unwrap();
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
        _xdg: xdg,
    }
}

enum Out {
    Done {
        hits: Vec<SearchHit>,
        end: SearchData,
        batches: usize,
    },
    Err(ErrorMsg),
}

impl H {
    fn req(&mut self, id: u32, r: &SearchReq) {
        Frame::json(SEARCH_REQ, id, r)
            .write_to(&mut self.w)
            .unwrap();
    }
    fn cancel(&mut self, id: u32) {
        Frame::json(SEARCH_CANCEL, 0, &SearchCancel { id })
            .write_to(&mut self.w)
            .unwrap();
    }
    /// Recoge los `SEARCH_DATA` del id hasta `done` (o un `ERROR`).
    fn collect(&self, id: u32, max: Duration) -> Out {
        let end = Instant::now() + max;
        let (mut hits, mut batches) = (vec![], 0);
        loop {
            let f = self
                .rx
                .recv_timeout(end.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|_| panic!("sin cierre de la búsqueda {id}"));
            if f.id != id {
                continue;
            }
            if f.ty == ERROR {
                return Out::Err(serde_json::from_slice(&f.payload).unwrap());
            }
            if let Msg::SearchData { data, .. } = Msg::from_frame(&f) {
                if data.done {
                    return Out::Done {
                        hits,
                        end: data,
                        batches,
                    };
                }
                batches += 1;
                hits.extend(data.hits);
            }
        }
    }
    fn run(&mut self, id: u32, r: &SearchReq) -> (Vec<SearchHit>, SearchData, usize) {
        self.req(id, r);
        match self.collect(id, Duration::from_secs(20)) {
            Out::Done { hits, end, batches } => (hits, end, batches),
            Out::Err(e) => panic!("{e:?}"),
        }
    }
}

fn repo() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    for s in ["src", "node_modules/x", "target/debug"] {
        std::fs::create_dir_all(p.join(s)).unwrap();
    }
    std::fs::write(p.join(".gitignore"), "ignorado.txt\n").unwrap();
    std::fs::write(p.join("src/a.rs"), "fn main() {}\nlet Needle = 1;\n").unwrap();
    std::fs::write(p.join("src/b.md"), "áé needle\n").unwrap();
    std::fs::write(p.join("ignorado.txt"), "needle\n").unwrap();
    std::fs::write(p.join("node_modules/x/i.js"), "needle\n").unwrap();
    std::fs::write(p.join("target/debug/t.rs"), "needle\n").unwrap();
    d
}

fn sreq(root: &Path, pat: &str) -> SearchReq {
    SearchReq {
        root: root.to_string_lossy().into(),
        pattern: pat.into(),
        ..Default::default()
    }
}

fn script(dir: &Path, body: &str) -> std::path::PathBuf {
    let p = dir.join("rg-falso");
    std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

#[test]
fn declara_la_feature_y_busca_en_el_repo_de_prueba() {
    let d = repo();
    let mut h = spawn(None);
    assert!(h.features.iter().any(|f| f == FEATURE_SEARCH));
    let (mut hits, end, _) = h.run(1, &sreq(d.path(), "needle"));
    hits.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
    let k: Vec<_> = hits
        .iter()
        .map(|h| (h.path.as_str(), h.line, h.col, h.len, h.text.as_str()))
        .collect();
    assert_eq!(
        k,
        [
            ("src/a.rs", 2, 4, 6, "let Needle = 1;"),
            ("src/b.md", 1, 3, 6, "áé needle"),
        ],
        "node_modules, target y lo ignorado no aparecen"
    );
    assert!(end.done && !end.truncated && !end.cancelled);
    assert_eq!(end.engine, "walk");
    // Filtros incluir/excluir y patrón regex.
    let mut r = sreq(d.path(), r"fn\s+main");
    r.regex = true;
    r.include = vec!["*.rs".into()];
    assert_eq!(h.run(2, &r).0.len(), 1);
    let mut r = sreq(d.path(), "needle");
    r.exclude = vec!["*.md".into()];
    r.case_sensitive = true;
    assert!(h.run(3, &r).0.is_empty());
}

#[test]
fn tope_marca_truncated_y_se_entrega_en_lotes() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("f.txt"), "x\n".repeat(900)).unwrap();
    let mut h = spawn(None);
    let mut r = sreq(d.path(), "x");
    r.max = 500;
    let (hits, end, batches) = h.run(1, &r);
    assert_eq!(hits.len(), 500);
    assert!(end.truncated && end.done);
    assert!(batches >= 2, "streaming en lotes");
    // max 0 = tope por defecto (5000): 900 caben.
    r.max = 0;
    let (hits, end, _) = h.run(2, &r);
    assert_eq!((hits.len(), end.truncated), (900, false));
}

#[test]
fn peticiones_invalidas_responden_error() {
    let d = repo();
    let mut h = spawn(None);
    let mut rx = sreq(d.path(), "(");
    rx.regex = true;
    for (id, r) in [
        (1, sreq(d.path(), "")),
        (2, rx),
        (3, sreq(Path::new("relativa"), "x")),
    ] {
        h.req(id, &r);
        match h.collect(id, Duration::from_secs(5)) {
            Out::Err(e) => assert_eq!(e.code.as_deref(), Some(CODE_BADREQ), "{e:?}"),
            _ => panic!("debía fallar {id}"),
        }
    }
    h.req(4, &sreq(&d.path().join("no-existe"), "x"));
    match h.collect(4, Duration::from_secs(5)) {
        Out::Err(e) => assert_eq!(e.code.as_deref(), Some(CODE_NOENT)),
        _ => panic!("debía fallar"),
    }
    // El helper sigue vivo.
    assert_eq!(h.run(5, &sreq(d.path(), "needle")).0.len(), 2);
}

#[test]
fn rg_simulado_streaming_y_cancelacion() {
    let d = repo();
    let sc = tempfile::tempdir().unwrap();
    // Motor `rg`: una coincidencia y luego se cuelga; SEARCH_CANCEL lo mata y la búsqueda cierra con done + cancelled.
    let line = r#"{"type":"match","data":{"path":{"text":"./src/a.rs"},"lines":{"text":"let Needle = 1;\n"},"line_number":2,"submatches":[{"start":4,"end":10}]}}"#;
    let bin = script(sc.path(), &format!("printf '%s\\n' '{line}'\nsleep 30"));
    let mut h = spawn(Some(&bin));
    h.req(1, &sreq(d.path(), "needle"));
    std::thread::sleep(Duration::from_millis(300)); // rg ya emitió y está colgado
    let t = Instant::now();
    h.cancel(1);
    let Out::Done { hits, end, .. } = h.collect(1, Duration::from_secs(10)) else {
        panic!("debía cerrar con done")
    };
    assert!(end.cancelled && end.done && end.engine == "rg", "{end:?}");
    assert!(t.elapsed() < Duration::from_secs(20));
    assert_eq!(hits.len(), 1);
    assert_eq!(
        (
            hits[0].path.as_str(),
            hits[0].line,
            hits[0].col,
            hits[0].len
        ),
        ("src/a.rs", 2, 4, 6)
    );
    // Cancelar un id inexistente no hace nada y el helper sigue atendiendo.
    h.cancel(99);
    drop(h);
    // rg no instalado/ilegible (código 2 sin salida): cae al recorrido propio y devuelve lo mismo.
    let bin = script(sc.path(), "exit 2");
    let mut h = spawn(Some(&bin));
    let (hits, end, _) = h.run(1, &sreq(d.path(), "needle"));
    assert_eq!((hits.len(), end.engine.as_str()), (2, "walk"));
}

#[test]
fn cancelacion_del_recorrido_propio_responde_done() {
    let d = tempfile::tempdir().unwrap();
    // Muchos archivos grandes: da margen a cancelar a mitad del recorrido.
    for i in 0..200 {
        std::fs::write(d.path().join(format!("f{i}.txt")), "x\n".repeat(20_000)).unwrap();
    }
    let mut h = spawn(None);
    let r = sreq(d.path(), "zzz"); // sin coincidencias: obliga a recorrerlo todo
    h.req(1, &r);
    h.cancel(1);
    match h.collect(1, Duration::from_secs(20)) {
        Out::Done { end, hits, .. } => {
            assert!(end.done && end.cancelled);
            assert!(hits.is_empty());
        }
        Out::Err(e) => panic!("{e:?}"),
    }
}

/// QA 135: límite de búsquedas concurrentes (4) e id repetido responden error; cancelar libera el cupo.
#[test]
fn limite_de_busquedas_concurrentes_y_id_repetido() {
    let d = repo();
    let sc = tempfile::tempdir().unwrap();
    let bin = script(sc.path(), "sleep 30");
    let mut h = spawn(Some(&bin));
    for id in 1..=4 {
        h.req(id, &sreq(d.path(), "needle"));
    }
    std::thread::sleep(Duration::from_millis(300));
    h.req(5, &sreq(d.path(), "needle"));
    match h.collect(5, Duration::from_secs(10)) {
        Out::Err(e) => assert!(format!("{e:?}").contains("busy"), "{e:?}"),
        _ => panic!("la 5.ª búsqueda debía rechazarse"),
    }
    h.req(2, &sreq(d.path(), "needle"));
    assert!(matches!(h.collect(2, Duration::from_secs(10)), Out::Err(_)));
    h.cancel(1);
    let Out::Done { end, .. } = h.collect(1, Duration::from_secs(10)) else {
        panic!()
    };
    assert!(end.cancelled);
    h.cancel(2);
    h.cancel(3);
    h.cancel(4);
}
