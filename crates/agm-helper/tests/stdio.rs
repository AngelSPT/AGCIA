//! Tests de integración del helper por stdio (protocolo v1).
use agm_proto::*;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

struct H {
    child: Child,
    w: ChildStdin,
    rx: Receiver<Frame>,
}
/// Cada helper de estos tests usa su propio XDG_RUNTIME_DIR: nunca toca el `hook.sock` real del usuario.
fn iso_runtime() -> std::path::PathBuf {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let d = std::env::temp_dir().join(format!(
        "agm-stdio-xdg-{}-{}",
        std::process::id(),
        N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}
fn spawn() -> H {
    let mut child = Command::new(env!("CARGO_BIN_EXE_agm-helper"))
        .arg("--stdio")
        .env("XDG_RUNTIME_DIR", iso_runtime())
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
    H { child, w, rx }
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
    fn tree(&mut self, path: &str) -> (Vec<TreeEntry>, TreeDone) {
        self.tree_ign(path, None)
    }
    fn tree_ign(&mut self, path: &str, show_ignored: Option<bool>) -> (Vec<TreeEntry>, TreeDone) {
        self.send(Frame::json(
            LIST_TREE,
            9,
            &ListTreeReq {
                path: path.into(),
                hidden: true,
                batch: 4000,
                max_depth: None,
                show_ignored,
            },
        ));
        let mut v = vec![];
        loop {
            match Msg::from_frame(&self.rx.recv_timeout(Duration::from_secs(20)).unwrap()) {
                Msg::TreeBatch { entries, .. } => v.extend(entries),
                Msg::TreeDone { done, .. } => return (v, done),
                _ => {}
            }
        }
    }
    fn inotify_watches(&self) -> usize {
        let dir = format!("/proc/{}/fd", self.child.id());
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            if std::fs::read_link(e.path()).is_ok_and(|l| l.to_string_lossy().contains("inotify")) {
                let info = std::fs::read_to_string(format!(
                    "/proc/{}/fdinfo/{}",
                    self.child.id(),
                    e.file_name().to_string_lossy()
                ))
                .unwrap();
                return info
                    .lines()
                    .filter(|l| l.starts_with("inotify wd:"))
                    .count();
            }
        }
        0
    }
}

fn fixture() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    for dir in [
        "src/sub",
        "node_modules/a/b",
        "target/debug",
        ".git/objects",
    ] {
        std::fs::create_dir_all(p.join(dir)).unwrap();
    }
    for f in [
        "src/main.rs",
        "src/sub/x.rs",
        "node_modules/a/b/i.js",
        "target/debug/o",
        ".git/HEAD",
        ".hidden",
        "README.md",
    ] {
        std::fs::write(p.join(f), "x").unwrap();
    }
    std::fs::write(p.join(".gitignore"), "node_modules/\ntarget/\n").unwrap();
    d
}

#[test]
fn hello_responde_con_proto_1() {
    let mut h = spawn();
    h.send(Frame::json(
        HELLO,
        0,
        &Hello {
            proto: 1,
            app: "test".into(),
        },
    ));
    let f = h.rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(f.ty, HELLO_OK);
    match Msg::from_frame(&f) {
        Msg::HelloOk(ok) => {
            assert_eq!(ok.proto, PROTO_VERSION);
            assert_eq!(ok.helper_version, env!("CARGO_PKG_VERSION"));
            for name in [
                FEATURE_TREE_DEPTH,
                FEATURE_CLAUDE_EVENTS,
                FEATURE_CLAUDE_HISTORY,
                FEATURE_ANTIGRAVITY_EVENTS,
                FEATURE_ANTIGRAVITY_HISTORY,
                FEATURE_GEMINI_EVENTS,
                FEATURE_CODEX_EVENTS,
                FEATURE_CODEX_HISTORY,
                FEATURE_CODEX_NOTIFY_PID,
                FEATURE_OPENCODE_EVENTS,
                FEATURE_OPENCODE_HISTORY,
                FEATURE_HELPER_BUILD,
            ] {
                assert!(ok.features.iter().any(|f| f == name), "falta {name}");
            }
        }
        m => panic!("{m:?}"),
    }
}

#[test]
fn diagnostico_176_huella_del_ejecutable_conectado() {
    use sha2::{Digest, Sha256};
    let mut h = spawn();
    let mut exe = std::fs::File::open(env!("CARGO_BIN_EXE_agm-helper")).unwrap();
    let mut sha = Sha256::new();
    std::io::copy(&mut exe, &mut sha).unwrap();
    let expected: [u8; 32] = sha.finalize().into();
    for id in [19, 20] {
        h.send(Frame::new(HELPER_BUILD_REQ, id, vec![]));
        let f = h.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(
            Msg::from_frame(&f),
            Msg::HelperBuild {
                id,
                sha256: expected
            }
        );
    }
}

/// Story 88 (FR-72): `max_depth = 1` devuelve solo los hijos directos (profundidad 0), con el mismo filtro y orden.
#[test]
fn list_tree_max_depth_1_solo_hijos_directos() {
    let d = fixture();
    let mut h = spawn();
    h.send(Frame::json(
        LIST_TREE,
        9,
        &ListTreeReq {
            path: d.path().join("src").to_str().unwrap().into(),
            hidden: true,
            batch: 4000,
            max_depth: Some(1),
            show_ignored: None,
        },
    ));
    let mut v = vec![];
    loop {
        match Msg::from_frame(&h.rx.recv_timeout(Duration::from_secs(20)).unwrap()) {
            Msg::TreeBatch { entries, .. } => v.extend(entries),
            Msg::TreeDone { done, .. } => {
                assert_eq!(done.count as usize, v.len());
                break;
            }
            _ => {}
        }
    }
    let names: Vec<(u16, bool, &str)> = v
        .iter()
        .map(|e| (e.depth, e.is_dir, e.name.as_str()))
        .collect();
    assert_eq!(names, [(0, true, "sub"), (0, false, "main.rs")]);
}

#[test]
fn tipo_desconocido_no_rompe_el_helper() {
    let mut h = spawn();
    h.send(Frame::new(0x7F, 1, vec![1, 2, 3]));
    h.send(Frame::json(
        HELLO,
        0,
        &Hello {
            proto: 1,
            app: "t".into(),
        },
    ));
    assert_eq!(
        h.rx.recv_timeout(Duration::from_secs(5)).unwrap().ty,
        HELLO_OK
    );
}

#[test]
fn list_tree_respeta_gitignore_y_excluye_git() {
    let d = fixture();
    let mut h = spawn();
    let (e, done) = h.tree(d.path().to_str().unwrap());
    let names: Vec<&str> = e.iter().map(|x| x.name.as_str()).collect();
    for ok in [
        "src",
        "main.rs",
        "x.rs",
        "README.md",
        ".hidden",
        ".gitignore",
    ] {
        assert!(names.contains(&ok), "falta {ok}: {names:?}");
    }
    for bad in ["node_modules", "target", ".git", "HEAD", "i.js"] {
        assert!(!names.contains(&bad), "sobra {bad}: {names:?}");
    }
    assert_eq!(done.count as usize, e.len());
    let src = e.iter().find(|x| x.name == "src").unwrap();
    assert!(src.is_dir && src.depth == 0);
    assert_eq!(e.iter().find(|x| x.name == "x.rs").unwrap().depth, 2);
}

/// Story 113: `show_ignored=false`/omitido = listado de siempre (sin marcas); `true` añade lo ignorado marcado.
#[test]
fn list_tree_show_ignored() {
    let d = fixture();
    let p = d.path().to_str().unwrap();
    let mut h = spawn();
    let (base, _) = h.tree(p);
    let (falso, _) = h.tree_ign(p, Some(false));
    assert_eq!(base, falso, "equivalencia con show_ignored=false");
    assert!(base.iter().all(|e| !e.ignored));
    let (todo, done) = h.tree_ign(p, Some(true));
    assert_eq!(done.count as usize, todo.len());
    let target = todo.iter().find(|e| e.name == "target").expect("target/");
    assert!(target.is_dir && target.ignored);
    assert!(todo.iter().any(|e| e.name == "node_modules" && e.ignored));
    assert!(todo.iter().all(|e| e.name != ".git" && e.name != "HEAD"));
    // lo no ignorado sigue sin marca y todo lo del listado normal está
    for e in &base {
        assert!(
            todo.iter()
                .any(|t| t.name == e.name && t.depth == e.depth && !t.ignored),
            "falta {}",
            e.name
        );
    }
    // lo de dentro de una carpeta ignorada también va marcado
    assert!(todo
        .iter()
        .filter(|e| e.depth > 0 && e.name == "i.js")
        .all(|e| e.ignored));
    // HelloOk anuncia la feature
    let mut h2 = spawn();
    h2.send(Frame::json(
        HELLO,
        1,
        &Hello {
            proto: PROTO_VERSION,
            app: "t".into(),
        },
    ));
    let Msg::HelloOk(ok) = Msg::from_frame(&h2.rx.recv_timeout(Duration::from_secs(5)).unwrap())
    else {
        panic!("sin HelloOk")
    };
    assert!(ok.features.iter().any(|f| f == FEATURE_TREE_IGNORED));
}

/// Story 113: con `show_ignored` el watch no descarta eventos de entradas ignoradas (en carpetas vigiladas).
#[test]
fn watch_show_ignored_entrega_eventos_de_ignorados() {
    for (show, esperado) in [(None, false), (Some(true), true)] {
        let d = fixture();
        std::fs::write(d.path().join(".gitignore"), "target/\n*.log\n").unwrap();
        let mut h = spawn();
        h.send(Frame::json(
            WATCH,
            5,
            &WatchReq {
                path: d.path().to_str().unwrap().into(),
                show_ignored: show,
            },
        ));
        std::thread::sleep(Duration::from_millis(300));
        std::fs::write(d.path().join("src/captura-1.log"), "x").unwrap();
        let t0 = Instant::now();
        let mut got = false;
        while t0.elapsed() < Duration::from_millis(1200) {
            if let Ok(fr) = h.rx.recv_timeout(Duration::from_millis(50)) {
                if let Msg::FsEvent { id: 5, event } = Msg::from_frame(&fr) {
                    if event.kind == "create"
                        && event.paths.iter().any(|p| p.ends_with("captura-1.log"))
                    {
                        got = true;
                        break;
                    }
                }
            }
        }
        assert_eq!(got, esperado, "show_ignored={show:?}");
    }
}

#[test]
fn watch_evento_menor_1s_y_solo_dirs_no_ignorados() {
    let d = fixture();
    let mut h = spawn();
    h.send(Frame::json(
        WATCH,
        5,
        &WatchReq {
            path: d.path().to_str().unwrap().into(),
            show_ignored: None,
        },
    ));
    std::thread::sleep(Duration::from_millis(300));
    // Dirs no ignorados: raíz, src, src/sub + `.git` (solo HEAD/index) = 4 (no node_modules/{a,b}, target/debug, .git/objects).
    assert_eq!(h.inotify_watches(), 4);
    let f = d.path().join("src/sub/nuevo.txt");
    let t0 = Instant::now();
    std::fs::write(&f, "x").unwrap();
    let mut got = false;
    while t0.elapsed() < Duration::from_secs(1) {
        if let Ok(fr) = h.rx.recv_timeout(Duration::from_millis(50)) {
            if let Msg::FsEvent { id: 5, event } = Msg::from_frame(&fr) {
                if event.kind == "create" && event.paths.iter().any(|p| p.ends_with("nuevo.txt")) {
                    got = true;
                    eprintln!("evento create en {:?}", t0.elapsed());
                    break;
                }
            }
        }
    }
    assert!(got, "sin evento create < 1 s");
    // Borrado
    let t0 = Instant::now();
    std::fs::remove_file(&f).unwrap();
    let mut got = false;
    while t0.elapsed() < Duration::from_secs(1) {
        if let Ok(fr) = h.rx.recv_timeout(Duration::from_millis(50)) {
            if let Msg::FsEvent { event, .. } = Msg::from_frame(&fr) {
                if event.kind == "remove" {
                    got = true;
                    break;
                }
            }
        }
    }
    assert!(got, "sin evento remove < 1 s");
    // Un directorio nuevo se vigila al vuelo; uno ignorado no.
    std::fs::create_dir(d.path().join("src/nuevo_dir")).unwrap();
    std::fs::create_dir(d.path().join("target/otro")).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(h.inotify_watches(), 5);
}

impl H {
    fn wait_event(&self, pred: impl Fn(&FsEvent) -> bool, ms: u64) -> bool {
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_millis(ms) {
            if let Ok(fr) = self.rx.recv_timeout(Duration::from_millis(50)) {
                if let Msg::FsEvent { event, .. } = Msg::from_frame(&fr) {
                    if pred(&event) {
                        return true;
                    }
                }
            }
        }
        false
    }
}

#[test]
fn dir_nuevo_ignorado_no_se_vigila_ni_emite() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    std::fs::create_dir_all(p.join("src")).unwrap();
    std::fs::write(p.join(".gitignore"), "target/\nnode_modules/\n").unwrap();
    std::fs::write(p.join("src/.gitignore"), "gen/\n").unwrap();
    let mut h = spawn();
    h.send(Frame::json(
        WATCH,
        5,
        &WatchReq {
            path: p.to_str().unwrap().into(),
            show_ignored: None,
        },
    ));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(h.inotify_watches(), 2); // raíz + src
    std::fs::create_dir_all(p.join("target/x")).unwrap();
    std::fs::create_dir_all(p.join("node_modules/a/b")).unwrap();
    std::fs::create_dir_all(p.join("src/gen/z")).unwrap(); // ignorado por .gitignore anidado
    std::fs::write(p.join("target/x/f"), "x").unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        h.inotify_watches(),
        2,
        "dirs ignorados nuevos no deben vigilarse"
    );
    // Ningún evento debe mencionar rutas ignoradas; uno no ignorado sí llega.
    std::fs::write(p.join("src/ok.rs"), "x").unwrap();
    let mut bad = false;
    let mut got = false;
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(1) && !got {
        if let Ok(fr) = h.rx.recv_timeout(Duration::from_millis(50)) {
            if let Msg::FsEvent { event, .. } = Msg::from_frame(&fr) {
                for q in &event.paths {
                    if q.contains("/target") || q.contains("/node_modules") || q.contains("/gen") {
                        bad = true;
                    }
                    if q.ends_with("ok.rs") {
                        got = true;
                    }
                }
            }
        }
    }
    assert!(!bad, "evento de ruta ignorada");
    assert!(got);
}

#[test]
fn dir_nuevo_se_reescanea_y_emite_lo_ya_creado() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    std::fs::create_dir_all(p.join("src")).unwrap();
    let mut h = spawn();
    h.send(Frame::json(
        WATCH,
        5,
        &WatchReq {
            path: p.to_str().unwrap().into(),
            show_ignored: None,
        },
    ));
    std::thread::sleep(Duration::from_millis(300));
    // mkdir -p + fichero inmediato: el fichero puede crearse antes de registrar el watch.
    std::fs::create_dir_all(p.join("src/n1/n2")).unwrap();
    std::fs::write(p.join("src/n1/n2/rapido.txt"), "x").unwrap();
    assert!(
        h.wait_event(|e| e.paths.iter().any(|q| q.ends_with("rapido.txt")), 2000),
        "se perdió el fichero"
    );
}

#[test]
fn ruta_inexistente_devuelve_error() {
    let mut h = spawn();
    h.send(Frame::json(
        WATCH,
        3,
        &WatchReq {
            path: "/no/existe/agm".into(),
            show_ignored: None,
        },
    ));
    h.send(Frame::json(
        LIST_TREE,
        4,
        &ListTreeReq {
            path: "/no/existe/agm".into(),
            hidden: true,
            batch: 10,
            max_depth: None,
            show_ignored: None,
        },
    ));
    let mut ids = vec![];
    while ids.len() < 2 {
        match Msg::from_frame(&h.rx.recv_timeout(Duration::from_secs(5)).unwrap()) {
            Msg::Error { id, .. } => ids.push(id),
            m => panic!("{m:?}"),
        }
    }
    ids.sort();
    assert_eq!(ids, vec![3, 4]);
}

#[test]
fn trama_invalida_sale_con_error() {
    use std::io::Write;
    let mut h = spawn();
    // len 0xFFFFFFFF > MAX_PAYLOAD
    h.w.write_all(&[0x05, 1, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF])
        .unwrap();
    h.w.flush().unwrap();
    let t0 = Instant::now();
    loop {
        if let Some(st) = h.child.try_wait().unwrap() {
            assert_eq!(st.code(), Some(1));
            break;
        }
        assert!(t0.elapsed() < Duration::from_secs(5), "el helper no salió");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn sale_al_cerrar_stdin_con_stdout_lleno() {
    let d = tempfile::tempdir().unwrap();
    for i in 0..30000 {
        std::fs::write(
            d.path()
                .join(format!("fichero_con_nombre_largo_{i:06}.txt")),
            "",
        )
        .unwrap();
    }
    let mut child = Command::new(env!("CARGO_BIN_EXE_agm-helper"))
        .arg("--stdio")
        .env("XDG_RUNTIME_DIR", iso_runtime())
        .env("AGM_NO_CLAUDE_VERSION", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut w = child.stdin.take().unwrap();
    Frame::json(
        LIST_TREE,
        1,
        &ListTreeReq {
            path: d.path().to_str().unwrap().into(),
            hidden: true,
            batch: 100,
            max_depth: None,
            show_ignored: None,
        },
    )
    .write_to(&mut w)
    .unwrap();
    std::thread::sleep(Duration::from_millis(500)); // nadie lee stdout: el pipe se llena
    drop(w);
    let t0 = Instant::now();
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if t0.elapsed() > Duration::from_secs(5) {
            let _ = child.kill();
            panic!("el helper no salió al cerrar stdin");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn read_req(h: &mut H, id: u32, path: &str, max: u64) -> Msg {
    h.send(Frame::json(
        READ_FILE,
        id,
        &ReadFileReq {
            path: path.into(),
            max,
        },
    ));
    Msg::from_frame(
        &h.rx
            .recv_timeout(Duration::from_secs(5))
            .expect("el helper debe responder (no colgarse)"),
    )
}

#[test]
fn hello_declara_read_file() {
    let mut h = spawn();
    h.send(Frame::json(
        HELLO,
        0,
        &Hello {
            proto: 1,
            app: "t".into(),
        },
    ));
    match Msg::from_frame(&h.rx.recv_timeout(Duration::from_secs(5)).unwrap()) {
        Msg::HelloOk(ok) => assert!(ok.features.iter().any(|f| f == FEATURE_READ_FILE)),
        m => panic!("{m:?}"),
    }
}

#[test]
fn read_file_fifo_responde_error_sin_colgar() {
    let d = tempfile::tempdir().unwrap();
    let fifo = d.path().join("ff");
    assert!(std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap()
        .success());
    let mut h = spawn();
    match read_req(&mut h, 5, fifo.to_str().unwrap(), 1024) {
        Msg::Error { id: 5, message, .. } => {
            assert!(message.contains("no es un fichero regular"), "{message}")
        }
        m => panic!("{m:?}"),
    }
    // el helper sigue vivo y sirve ficheros normales
    let f = d.path().join("a.txt");
    std::fs::write(&f, "hola").unwrap();
    match read_req(&mut h, 6, f.to_str().unwrap(), 1024) {
        Msg::FileData {
            id: 6,
            truncated: false,
            total: 4,
            data,
        } => assert_eq!(data, b"hola"),
        m => panic!("{m:?}"),
    }
}

#[test]
fn read_file_dir_inexistente_y_max_enorme() {
    let d = tempfile::tempdir().unwrap();
    let mut h = spawn();
    assert!(matches!(
        read_req(&mut h, 1, d.path().to_str().unwrap(), 10),
        Msg::Error { id: 1, .. }
    ));
    assert!(matches!(
        read_req(&mut h, 2, "/no/existe/x", 10),
        Msg::Error { id: 2, .. }
    ));
    let f = d.path().join("b.bin");
    std::fs::write(&f, vec![7u8; 5000]).unwrap();
    match read_req(&mut h, 3, f.to_str().unwrap(), u64::MAX) {
        Msg::FileData {
            truncated: false,
            total: 5000,
            data,
            ..
        } => assert_eq!(data.len(), 5000),
        m => panic!("{m:?}"),
    }
    match read_req(&mut h, 4, f.to_str().unwrap(), 100) {
        Msg::FileData {
            truncated: true,
            total: 5000,
            data,
            ..
        } => assert_eq!(data.len(), 100),
        m => panic!("{m:?}"),
    }
}

#[test]
fn read_file_json_invalido_da_error_y_no_mata_la_conexion() {
    let mut h = spawn();
    h.send(Frame::new(READ_FILE, 9, b"no json".to_vec()));
    match Msg::from_frame(&h.rx.recv_timeout(Duration::from_secs(5)).unwrap()) {
        Msg::Error { id: 9, .. } => {}
        m => panic!("{m:?}"),
    }
    h.send(Frame::json(
        HELLO,
        0,
        &Hello {
            proto: 1,
            app: "t".into(),
        },
    ));
    assert_eq!(
        h.rx.recv_timeout(Duration::from_secs(5)).unwrap().ty,
        HELLO_OK
    );
}

#[test]
fn watch_avisa_de_head_e_index_de_git_pero_no_del_resto_de_dot_git() {
    let d = fixture();
    let mut h = spawn();
    h.send(Frame::json(
        WATCH,
        5,
        &WatchReq {
            path: d.path().to_str().unwrap().into(),
            show_ignored: None,
        },
    ));
    std::thread::sleep(Duration::from_millis(300));
    let mut vistos: Vec<String> = vec![];
    let drena = |h: &H, ms: u64, vistos: &mut Vec<String>| {
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_millis(ms) {
            if let Ok(fr) = h.rx.recv_timeout(Duration::from_millis(50)) {
                if let Msg::FsEvent { event, .. } = Msg::from_frame(&fr) {
                    vistos.extend(event.paths);
                }
            }
        }
    };
    // lo que hace git: escribe index.lock y lo renombra a index; HEAD igual
    std::fs::write(d.path().join(".git/index.lock"), "x").unwrap();
    std::fs::write(d.path().join(".git/COMMIT_EDITMSG"), "x").unwrap();
    std::fs::rename(
        d.path().join(".git/index.lock"),
        d.path().join(".git/index"),
    )
    .unwrap();
    std::fs::write(d.path().join(".git/HEAD"), "ref: refs/heads/otra").unwrap();
    drena(&h, 800, &mut vistos);
    assert!(
        vistos.iter().any(|p| p.ends_with(".git/index")),
        "sin aviso de .git/index: {vistos:?}"
    );
    assert!(
        vistos.iter().any(|p| p.ends_with(".git/HEAD")),
        "sin aviso de .git/HEAD: {vistos:?}"
    );
    assert!(
        !vistos
            .iter()
            .any(|p| p.ends_with("index.lock") || p.ends_with("COMMIT_EDITMSG")),
        "ruido de .git: {vistos:?}"
    );
}
