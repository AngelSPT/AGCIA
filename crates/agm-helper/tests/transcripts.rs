//! Story 149 (FR-104/105, S325–S327, R100/R101): `TRANSCRIPT_REQ`/`TRANSCRIPT_DATA` con el binario real. SOLO fixtures sintéticos
//! en un `HOME` temporal falso (nunca `~/.claude` real) y `XDG_RUNTIME_DIR` propio. Solo funcional (sin mediciones: story 170).
use agm_proto::*;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

const BIN: &str = env!("CARGO_BIN_EXE_agm-helper");
const FIX: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/transcripts");

struct H {
    child: Child,
    w: ChildStdin,
    rx: Receiver<Frame>,
    features: Vec<String>,
    home: tempfile::TempDir,
    _xdg: tempfile::TempDir,
    stderr: PathBuf,
    _err: tempfile::TempDir,
}
impl Drop for H {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn spawn() -> H {
    let (home, xdg) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    std::fs::create_dir_all(home.path().join(".claude/projects")).unwrap();
    // El stderr va a un directorio aparte del HOME para no contaminar la comparación de escrituras.
    let errdir = tempfile::tempdir().unwrap();
    let stderr = errdir.path().join("stderr.txt");
    let mut child = Command::new(BIN)
        .arg("--stdio")
        .env("HOME", home.path())
        .env("XDG_RUNTIME_DIR", xdg.path())
        .env("AGM_NO_CLAUDE_VERSION", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(std::fs::File::create(&stderr).unwrap())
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
        _xdg: xdg,
        stderr,
        _err: errdir,
    }
}

enum R {
    Data(TranscriptData),
    Err(ErrorMsg),
}

impl H {
    fn projects(&self) -> PathBuf {
        self.home.path().join(".claude/projects")
    }
    fn req(&mut self, id: u32, r: &TranscriptReq) -> R {
        Frame::json(TRANSCRIPT_REQ, id, r)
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
                Msg::TranscriptData { data, .. } => return R::Data(data),
                o => panic!("inesperado: {o:?}"),
            }
        }
    }
    fn ctx(&mut self, paths: &[&Path]) -> R {
        self.req(
            1,
            &TranscriptReq {
                op: "ctx".into(),
                paths: paths.iter().map(|p| p.to_string_lossy().into()).collect(),
                ..Default::default()
            },
        )
    }
    fn hist(&mut self, cwd: &str, count: &[&str]) -> R {
        self.req(
            2,
            &TranscriptReq {
                op: "history".into(),
                cwd: Some(cwd.into()),
                count: count.iter().map(|s| s.to_string()).collect(),
                ..Default::default()
            },
        )
    }
}

fn data(r: R) -> TranscriptData {
    match r {
        R::Data(d) => d,
        R::Err(e) => panic!("{e:?}"),
    }
}
fn invalid(r: R) {
    match r {
        R::Err(e) => assert_eq!(e.code.as_deref(), Some("invalid"), "{e:?}"),
        R::Data(d) => panic!("se esperaba ERROR invalid: {d:?}"),
    }
}

fn put(dir: &Path, name: &str, fixture: &str) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let p = dir.join(name);
    std::fs::copy(Path::new(FIX).join(fixture), &p).unwrap();
    p
}

#[test]
fn feature_declarada() {
    let h = spawn();
    assert!(h.features.iter().any(|f| f == FEATURE_TRANSCRIPTS));
}

#[test]
fn ctx_dos_versiones_de_formato() {
    let mut h = spawn();
    let dir = h.projects().join("-work-demo");
    let a = put(&dir, "aaa.jsonl", "v1.jsonl");
    let b = put(&dir, "bbb.jsonl", "v2.jsonl");
    let d = data(h.ctx(&[&a, &b]));
    assert_eq!(d.ctx.len(), 2);
    assert_eq!(d.ctx[0].tokens, Some(4100 + 5));
    assert_eq!(d.ctx[0].model.as_deref(), Some("modelo-sintetico-a"));
    assert_eq!(d.ctx[0].turns, Some(2));
    assert_eq!(d.ctx[0].ts.as_deref(), Some("2026-01-01T10:01:05Z"));
    // v2: solo input_tokens; sin cache => suma parcial; modelo distinto.
    assert_eq!(d.ctx[1].tokens, Some(7));
    assert_eq!(d.ctx[1].model.as_deref(), Some("modelo-sintetico-b"));
    assert_eq!(d.ctx[1].turns, Some(2));
}

#[test]
fn ctx_campos_ausentes_son_none() {
    let mut h = spawn();
    let dir = h.projects().join("p");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("x.jsonl");
    std::fs::write(
        &p,
        "{\"type\":\"user\"}\nbasura no json\n{\"type\":\"assistant\"}\n",
    )
    .unwrap();
    let q = dir.join("y.jsonl");
    std::fs::write(&q, "").unwrap();
    let d = data(h.ctx(&[&p, &q]));
    assert_eq!(d.ctx[0].tokens, None);
    assert_eq!(d.ctx[0].model, None);
    assert_eq!(d.ctx[0].turns, Some(1));
    assert_eq!(
        d.ctx[1],
        TranscriptCtx {
            path: q.to_string_lossy().into(),
            ..Default::default()
        }
    );
}

#[test]
fn ctx_lee_solo_la_cola_de_50000_lineas() {
    let mut h = spawn();
    let dir = h.projects().join("p");
    std::fs::create_dir_all(&dir).unwrap();
    // La primera línea assistant (fuera de la cola) tiene otros tokens; solo cuenta la última.
    let mut s = String::from(
        "{\"type\":\"assistant\",\"message\":{\"usage\":{\"input_tokens\":999999}}}\n",
    );
    for i in 0..50_000 {
        s.push_str(&format!(
            "{{\"type\":\"user\",\"message\":{{\"content\":\"relleno {i} xxxxxxxxxxxxxxxxxxxx\"}}}}\n"
        ));
    }
    s.push_str("{\"type\":\"assistant\",\"message\":{\"usage\":{\"input_tokens\":1,\"cache_read_input_tokens\":2,\"cache_creation_input_tokens\":3}}}\n");
    assert!(s.len() > 2 * 256 * 1024);
    let p = dir.join("big.jsonl");
    std::fs::write(&p, s).unwrap();
    let d = data(h.ctx(&[&p]));
    assert_eq!(d.ctx[0].tokens, Some(6));
    assert_eq!(
        d.ctx[0].turns,
        Some(1),
        "la primera línea queda fuera de la cola de 256 KiB"
    );
}

#[test]
fn ctx_rechaza_rutas_fuera_de_la_raiz() {
    let mut h = spawn();
    let dir = h.projects().join("p");
    let ok = put(&dir, "ok.jsonl", "v1.jsonl");
    // Fuera de la raíz (otro tempdir con un jsonl válido).
    let fuera = tempfile::tempdir().unwrap();
    let ajeno = put(fuera.path(), "a.jsonl", "v1.jsonl");
    invalid(h.ctx(&[&ajeno]));
    // `..` que escapa.
    let dotdot = dir
        .join("../../../../..")
        .join(ajeno.strip_prefix("/").unwrap());
    invalid(h.ctx(&[&dotdot]));
    // Symlink dentro de la raíz que apunta fuera (archivo y directorio).
    let enlace = dir.join("enlace.jsonl");
    symlink(&ajeno, &enlace).unwrap();
    invalid(h.ctx(&[&enlace]));
    symlink(fuera.path(), dir.join("dirlink")).unwrap();
    invalid(h.ctx(&[&dir.join("dirlink/a.jsonl")]));
    // Relativa, no .jsonl, y un lote con una ruta mala => nada se lee.
    invalid(h.ctx(&[Path::new("p/ok.jsonl")]));
    let txt = dir.join("n.txt");
    std::fs::write(&txt, "x").unwrap();
    invalid(h.ctx(&[&txt]));
    invalid(h.ctx(&[&ok, &ajeno]));
    // Demasiadas rutas.
    let many: Vec<&Path> = (0..65).map(|_| ok.as_path()).collect();
    invalid(h.ctx(&many));
    // Y la válida sigue funcionando.
    assert_eq!(data(h.ctx(&[&ok])).ctx.len(), 1);
}

#[test]
fn op_desconocida_e_json_invalido() {
    let mut h = spawn();
    invalid(h.req(
        3,
        &TranscriptReq {
            op: "otra".into(),
            ..Default::default()
        },
    ));
    Frame::new(TRANSCRIPT_REQ, 4, b"no json".to_vec())
        .write_to(&mut h.w)
        .unwrap();
    loop {
        let f = h.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        if f.id == 4 {
            assert_eq!(f.ty, ERROR);
            break;
        }
    }
}

#[test]
fn history_titulos_ids_seguros_y_conteo_perezoso() {
    let mut h = spawn();
    let dir = h.projects().join("-work-demo");
    put(&dir, "aaa.jsonl", "v1.jsonl");
    put(&dir, "bbb.jsonl", "v2.jsonl");
    put(&dir, "con espacio.jsonl", "v1.jsonl");
    put(&dir, "pun.to.jsonl", "v1.jsonl");
    put(&dir, "ccc.txt", "v1.jsonl");
    put(&dir, &format!("{}.jsonl", "a".repeat(65)), "v1.jsonl");
    put(&dir, &format!("{}.jsonl", "b".repeat(64)), "v1.jsonl");
    symlink(Path::new(FIX).join("v1.jsonl"), dir.join("enlace.jsonl")).unwrap();
    let d = data(h.hist("/work/demo", &["aaa"]));
    let mut ids: Vec<_> = d.sessions.iter().map(|s| s.id.clone()).collect();
    ids.sort();
    assert_eq!(
        ids,
        vec!["aaa".to_string(), "bbb".to_string(), "b".repeat(64)]
    );
    let a = d.sessions.iter().find(|s| s.id == "aaa").unwrap();
    assert_eq!(
        a.title.as_deref(),
        Some("Titulo sintetico generado"),
        "ai-title de la cola"
    );
    assert_eq!(a.messages, Some(4));
    assert!(!a.capped);
    assert!(a.size > 0 && a.mtime > 0);
    let b = d.sessions.iter().find(|s| s.id == "bbb").unwrap();
    assert_eq!(
        b.title.as_deref(),
        Some("Prompt con saltos sintetico"),
        "primer prompt, una línea"
    );
    assert_eq!(b.messages, None, "solo se cuentan los ids pedidos");
    // ids hostiles en `count` y cwd relativo => invalid.
    invalid(h.hist("/work/demo", &["../x"]));
    invalid(h.hist("relativa", &[]));
}

#[test]
fn history_localiza_por_cwd_de_cabecera_y_titulo_recortado() {
    let mut h = spawn();
    // Directorio con nombre que NO deriva del cwd; el campo `cwd` de la cabecera lo identifica.
    let dir = h.projects().join("otro-nombre");
    std::fs::create_dir_all(&dir).unwrap();
    let largo = "w".repeat(500);
    std::fs::write(
        dir.join("s1.jsonl"),
        format!(
            "{{\"type\":\"user\",\"cwd\":\"/work/real\",\"message\":{{\"content\":\"{largo}\"}}}}\n"
        ),
    )
    .unwrap();
    let d = data(h.hist("/work/real", &[]));
    assert_eq!(d.sessions.len(), 1);
    assert_eq!(d.sessions[0].title.as_ref().unwrap().chars().count(), 120);
    assert!(data(h.hist("/work/nada", &[])).sessions.is_empty());
}

#[test]
fn history_200_transcripts_tope_y_orden() {
    let mut h = spawn();
    let dir = h.projects().join("-work-big");
    std::fs::create_dir_all(&dir).unwrap();
    for i in 0..200 {
        std::fs::write(
            dir.join(format!("s{i:03}.jsonl")),
            "{\"type\":\"user\",\"message\":{\"content\":\"hola\"}}\n",
        )
        .unwrap();
    }
    let d = data(h.hist("/work/big", &[]));
    assert_eq!(d.sessions.len(), 200);
    assert!(!d.truncated);
    assert!(d.sessions.windows(2).all(|w| w[0].mtime >= w[1].mtime));
    let d = data(h.req(
        5,
        &TranscriptReq {
            op: "history".into(),
            cwd: Some("/work/big".into()),
            limit: Some(10),
            ..Default::default()
        },
    ));
    assert_eq!(d.sessions.len(), 10);
    assert!(d.truncated);
}

#[test]
fn conteo_con_tope_marca_capped() {
    let mut h = spawn();
    let dir = h.projects().join("-work-cap");
    std::fs::create_dir_all(&dir).unwrap();
    // > 8 MiB de líneas user.
    let linea = "{\"type\":\"user\",\"message\":{\"content\":\"xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\"}}\n";
    let n = (9 << 20) / linea.len();
    std::fs::write(dir.join("gran.jsonl"), linea.repeat(n)).unwrap();
    let d = data(h.hist("/work/cap", &["gran"]));
    let s = &d.sessions[0];
    assert!(s.capped);
    assert!(s.messages.unwrap() > 0 && (s.messages.unwrap() as usize) < n);
}

/// R100: solo lectura, sin escribir en HOME ni texto de mensajes en stderr.
#[test]
fn privacidad_sin_escrituras_ni_texto_en_logs() {
    let mut h = spawn();
    let dir = h.projects().join("-work-demo");
    let a = put(&dir, "aaa.jsonl", "v1.jsonl");
    let antes = snapshot(h.home.path());
    let _ = data(h.ctx(&[&a]));
    let d = data(h.hist("/work/demo", &["aaa"]));
    // La respuesta no lleva texto de la conversación (solo el título permitido).
    let json = serde_json::to_string(&d).unwrap();
    assert!(!json.contains("SENTINELA"), "{json}");
    assert_eq!(
        snapshot(h.home.path()),
        antes,
        "no debe escribir nada en HOME"
    );
    let err = std::fs::read_to_string(&h.stderr).unwrap_or_default();
    assert!(
        !err.contains("SENTINELA") && !err.contains("sintetico"),
        "{err}"
    );
}

fn snapshot(root: &Path) -> Vec<(PathBuf, u64, std::time::SystemTime)> {
    let mut v = vec![];
    let mut st = vec![root.to_path_buf()];
    while let Some(d) = st.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let m = e.metadata().unwrap();
            if m.is_dir() {
                st.push(e.path());
            }
            v.push((e.path(), m.len(), m.modified().unwrap()));
        }
    }
    v.sort();
    v
}

#[test]
fn antigravity_ctx_e_history_funcionan_sin_claude() {
    let mut h = spawn();
    let agy = h.home.path().join(".gemini/antigravity-cli");
    let logs = agy.join("brain/conv-1/.system_generated/logs");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::create_dir_all(agy.join("annotations")).unwrap();
    let t = logs.join("transcript.jsonl");
    std::fs::write(
        &t,
        concat!(
            "{\"step_index\":0,\"type\":\"USER_INPUT\",\"status\":\"DONE\",\"created_at\":\"2026-12-04T17:30:00Z\",\"content\":\"Arreglar panel\"}\n",
            "{\"step_index\":1,\"type\":\"PLANNER_RESPONSE\",\"status\":\"DONE\",\"created_at\":\"2026-12-04T17:31:00Z\",\"model\":\"gemini-4-neon-high\",\"input_tokens\":3000,\"cache_read_tokens\":450000,\"output_tokens\":1200}\n"
        ),
    )
    .unwrap();
    std::fs::write(
        agy.join("history.jsonl"),
        "{\"conversationId\":\"conv-1\",\"workspace\":\"/work/demo\",\"display\":\"Arreglar panel\",\"timestamp\":1764869400000}\n",
    )
    .unwrap();
    std::fs::write(
        agy.join("annotations/conv-1.pbtxt"),
        "title:\"Hotfix Antigravity\"\n",
    )
    .unwrap();

    // ctx funciona aunque no exista ~/.claude/projects
    let c = data(h.ctx(&[&t]));
    assert_eq!(c.ctx.len(), 1);
    assert_eq!(c.ctx[0].tokens, Some(453_000));
    assert_eq!(c.ctx[0].model.as_deref(), Some("gemini-4-neon-high"));
    assert_eq!(c.ctx[0].turns, Some(1));
    assert_eq!(c.ctx[0].ts.as_deref(), Some("2026-12-04T17:31:00Z"));

    // history lista la sesión de Antigravity con título, agente y conteo
    let hist = data(h.hist("/work/demo", &["conv-1"]));
    assert_eq!(hist.sessions.len(), 1);
    let s = &hist.sessions[0];
    assert_eq!(s.id, "conv-1");
    assert_eq!(s.title.as_deref(), Some("Hotfix Antigravity"));
    assert_eq!(s.agent.as_deref(), Some("antigravity"));
    assert_eq!(s.messages, Some(2));
    assert!(!s.capped);
}
