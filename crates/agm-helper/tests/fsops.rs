//! Story 46: `FS_OP` (0x0E) / `FS_RESULT` (0x8E) / `FS_CANCEL` (0x0F) por stdio contra el helper real: feature en
//! `HelloOk`, tramas mal formadas sin tumbar al helper, rutas hostiles literales (sin shell), confinamiento, progreso,
//! cancelación < 1 s, cola FIFO, cierre limpio y vigilante sin bucles.
use agm_proto::*;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

struct H {
    child: Child,
    w: Option<ChildStdin>,
    rx: Receiver<Frame>,
    xdg: PathBuf,
    next: u32,
}
fn spawn() -> H {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let xdg = std::env::temp_dir().join(format!(
        "agm-fsops-xdg-{}-{}",
        std::process::id(),
        N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&xdg).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_agm-helper"))
        .arg("--stdio")
        .env("XDG_RUNTIME_DIR", &xdg)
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
        w: Some(w),
        rx,
        xdg,
        next: 100,
    }
}
impl Drop for H {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.xdg);
    }
}
fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}
fn rq(op: FsOpKind, root: &Path, src: &[&Path], dst: &str, conflict: FsConflict) -> FsOpReq {
    FsOpReq {
        op,
        src: src.iter().map(|p| s(p)).collect(),
        dst: dst.into(),
        conflict,
        root: s(root),
        allow_src: vec![],
        permanent: false,
        keep_going: false,
    }
}
fn names(d: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(d)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

impl H {
    fn hello(&mut self) -> HelloOk {
        Frame::json(
            HELLO,
            0,
            &Hello {
                proto: PROTO_VERSION,
                app: "t".into(),
            },
        )
        .write_to(self.w.as_mut().unwrap())
        .unwrap();
        loop {
            if let Msg::HelloOk(ok) =
                Msg::from_frame(&self.rx.recv_timeout(Duration::from_secs(10)).unwrap())
            {
                return ok;
            }
        }
    }
    fn send(&mut self, req: &FsOpReq) -> u32 {
        self.next += 1;
        Frame::json(FS_OP, self.next, req)
            .write_to(self.w.as_mut().unwrap())
            .unwrap();
        self.next
    }
    /// Espera el resultado final de `id` devolviendo (progresos, final).
    fn finish(&mut self, id: u32) -> (Vec<FsProgress>, FsResult) {
        let mut prog = vec![];
        loop {
            match Msg::from_frame(
                &self
                    .rx
                    .recv_timeout(Duration::from_secs(60))
                    .expect("el helper no respondió"),
            ) {
                Msg::FsResult { id: i, res } if i == id => {
                    if res.done {
                        return (prog, res);
                    }
                    prog.push(res.progress.unwrap());
                }
                Msg::Error { id: i, message, .. } if i == id => {
                    panic!("Error del helper: {message}")
                }
                _ => {}
            }
        }
    }
    fn op(&mut self, req: &FsOpReq) -> FsResult {
        let id = self.send(req);
        self.finish(id).1
    }
    fn ok(&mut self, req: &FsOpReq) -> FsResult {
        let r = self.op(req);
        assert!(r.error.is_none(), "{:?}", r.error);
        r
    }
    fn code(&mut self, req: &FsOpReq) -> String {
        self.op(req).error.expect("debía fallar").code
    }
}

#[test]
fn hello_declara_fsops_y_las_cuatro_operaciones_funcionan() {
    let mut h = spawn();
    let ok = h.hello();
    assert!(
        ok.features.iter().any(|f| f == FEATURE_FSOPS),
        "{:?}",
        ok.features
    );
    assert_eq!(ok.proto, 1, "PROTO_VERSION sigue en 1");
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("p");
    std::fs::create_dir_all(root.join("d")).unwrap();
    std::fs::write(root.join("a.txt"), b"uno").unwrap();
    let r = h.ok(&rq(
        FsOpKind::Copy,
        &root,
        &[&root.join("a.txt")],
        &s(&root.join("d")),
        FsConflict::Fail,
    ));
    assert_eq!(r.items.len(), 1);
    assert_eq!(std::fs::read(root.join("d/a.txt")).unwrap(), b"uno");
    h.ok(&rq(
        FsOpKind::Copy,
        &root,
        &[&root.join("a.txt")],
        &s(&root),
        FsConflict::Copy,
    ));
    assert!(root.join("a copia.txt").exists());
    h.ok(&rq(
        FsOpKind::Move,
        &root,
        &[&root.join("a copia.txt")],
        &s(&root.join("d")),
        FsConflict::Fail,
    ));
    assert!(!root.join("a copia.txt").exists() && root.join("d/a copia.txt").exists());
    h.ok(&rq(
        FsOpKind::Rename,
        &root,
        &[&root.join("d/a copia.txt")],
        "b.txt",
        FsConflict::Fail,
    ));
    h.ok(&rq(
        FsOpKind::Mkdir,
        &root,
        &[],
        &s(&root.join("nueva")),
        FsConflict::Fail,
    ));
    h.ok(&rq(
        FsOpKind::Touch,
        &root,
        &[],
        &s(&root.join("nueva/vacio")),
        FsConflict::Fail,
    ));
    assert_eq!(names(&root.join("d")), ["a.txt", "b.txt"]);
    h.ok(&rq(
        FsOpKind::Delete,
        &root,
        &[&root.join("d"), &root.join("nueva")],
        "",
        FsConflict::Fail,
    ));
    assert_eq!(names(&root), ["a.txt"]);
    // mover sobre existente: conflicto S72 y luego replace
    std::fs::create_dir_all(root.join("e")).unwrap();
    std::fs::write(root.join("e/a.txt"), b"viejo").unwrap();
    let r = h.op(&rq(
        FsOpKind::Move,
        &root,
        &[&root.join("a.txt")],
        &s(&root.join("e")),
        FsConflict::Fail,
    ));
    let e = r.error.unwrap();
    assert_eq!(
        (e.code.as_str(), e.conflicts.as_slice()),
        (FS_CONFLICT, &["a.txt".to_string()][..])
    );
    assert_eq!(std::fs::read(root.join("e/a.txt")).unwrap(), b"viejo");
    h.ok(&rq(
        FsOpKind::Move,
        &root,
        &[&root.join("a.txt")],
        &s(&root.join("e")),
        FsConflict::Replace,
    ));
    assert_eq!(std::fs::read(root.join("e/a.txt")).unwrap(), b"uno");
}

#[test]
fn tramas_mal_formadas_dan_error_y_el_helper_sigue_vivo() {
    let mut h = spawn();
    h.hello();
    let d = tempfile::tempdir().unwrap();
    for (i, bad) in [
        vec![],
        b"{".to_vec(),
        b"[]".to_vec(),
        br#"{"op":"explotar","root":"/"}"#.to_vec(),
        br#"{"op":"copy"}"#.to_vec(),
        vec![0xff, 0xfe],
    ]
    .into_iter()
    .enumerate()
    {
        let id = 10 + i as u32;
        Frame::new(FS_OP, id, bad)
            .write_to(h.w.as_mut().unwrap())
            .unwrap();
        loop {
            match Msg::from_frame(&h.rx.recv_timeout(Duration::from_secs(10)).unwrap()) {
                Msg::Error { id: i2, code, .. } if i2 == id => {
                    assert_eq!(code.as_deref(), Some(CODE_IO), "caso {i}");
                    break;
                }
                Msg::FsResult { .. } => panic!("caso {i}: no debía haber resultado"),
                _ => {}
            }
        }
    }
    // FS_CANCEL basura o con id desconocido: sin efecto ni respuesta
    Frame::new(FS_CANCEL, 1, b"basura".to_vec())
        .write_to(h.w.as_mut().unwrap())
        .unwrap();
    Frame::json(FS_CANCEL, 2, &FsCancel { id: 424242 })
        .write_to(h.w.as_mut().unwrap())
        .unwrap();
    std::fs::write(d.path().join("f"), b"1").unwrap();
    h.ok(&rq(
        FsOpKind::Touch,
        d.path(),
        &[],
        &s(&d.path().join("g")),
        FsConflict::Fail,
    ));
    assert!(d.path().join("g").exists());
}

#[test]
fn rutas_hostiles_son_literales_y_no_ejecutan_nada() {
    let mut h = spawn();
    h.hello();
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("p");
    let sent = t.path().join("sentinelas");
    std::fs::create_dir_all(&sent).unwrap();
    std::fs::create_dir_all(root.join("d")).unwrap();
    let nombres = [
        format!("c$(touch {}/pwn1) d", sent.display()).replace('/', "_"),
        format!("bt`touch {}/pwn2`x", sent.display()).replace('/', "_"),
        "dq\"$(id)\"x y".to_string(),
        "home$HOME".into(),
        "semi;colon".into(),
        "pipe|x & y".into(),
        "-n".into(),
        "--help".into(),
        "*.txt".into(),
        "[a-z]?".into(),
        "salto\nlinea".into(),
        "ñandú\ttab 日本\u{1F600}".into(),
        "s'q".into(),
        "back\\slash".into(),
        " espacios ".into(),
    ];
    for n in &nombres {
        let f = root.join(n);
        std::fs::write(&f, n.as_bytes()).unwrap();
        h.ok(&rq(
            FsOpKind::Copy,
            &root,
            &[&f],
            &s(&root.join("d")),
            FsConflict::Fail,
        ));
        assert_eq!(
            std::fs::read(root.join("d").join(n)).unwrap(),
            n.as_bytes(),
            "{n:?}"
        );
        h.ok(&rq(
            FsOpKind::Rename,
            &root,
            &[&f],
            &format!("{n} r"),
            FsConflict::Fail,
        ));
        h.ok(&rq(
            FsOpKind::Delete,
            &root,
            &[&root.join(format!("{n} r"))],
            "",
            FsConflict::Fail,
        ));
    }
    h.ok(&rq(
        FsOpKind::Mkdir,
        &root,
        &[],
        &s(&root.join("$(touch pwn) ; `x`")),
        FsConflict::Fail,
    ));
    assert_eq!(names(&sent).len(), 0, "ningún fichero centinela");
    assert!(!root.join("pwn").exists());
    assert_eq!(names(&root.join("d")).len(), nombres.len());
    // rutas que parecen opciones/relativas/NUL: invalid y nada creado
    for bad in [
        "-C",
        "--version",
        "relativa.txt",
        "./x",
        "",
        "~/x",
        "$HOME/x",
        "a\0b",
    ] {
        let c = h.code(&FsOpReq {
            op: FsOpKind::Touch,
            src: vec![],
            dst: bad.into(),
            conflict: FsConflict::Fail,
            root: s(&root),
            allow_src: vec![],
            permanent: false,
            keep_going: false,
        });
        assert_eq!(c, FS_INVALID, "{bad:?}");
    }
}

#[test]
fn arbol_de_ataque_no_modifica_nada_fuera_ni_en_origen() {
    use std::os::unix::fs::symlink;
    let mut h = spawn();
    h.hello();
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("p");
    let fuera = t.path().join("fuera");
    std::fs::create_dir_all(&fuera).unwrap();
    std::fs::write(fuera.join("secreto"), b"s").unwrap();
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::write(root.join("ok"), b"ok").unwrap();
    symlink(&fuera, root.join("salida")).unwrap();
    let dots = format!("{}/sub/../../fuera/secreto", root.display());
    let casos: Vec<(FsOpReq, &str)> = vec![
        (
            rq(
                FsOpKind::Copy,
                &root,
                &[&root.join("ok")],
                &s(&root.join("salida")),
                FsConflict::Copy,
            ),
            FS_OUTSIDE,
        ),
        (
            rq(
                FsOpKind::Move,
                &root,
                &[&root.join("ok")],
                &s(&root.join("salida")),
                FsConflict::Replace,
            ),
            FS_OUTSIDE,
        ),
        (
            rq(
                FsOpKind::Mkdir,
                &root,
                &[],
                &s(&root.join("salida/x")),
                FsConflict::Fail,
            ),
            FS_OUTSIDE,
        ),
        (
            rq(
                FsOpKind::Touch,
                &root,
                &[],
                &s(&root.join("salida/x")),
                FsConflict::Fail,
            ),
            FS_OUTSIDE,
        ),
        (
            rq(
                FsOpKind::Delete,
                &root,
                &[&root.join("salida/secreto")],
                "",
                FsConflict::Fail,
            ),
            FS_OUTSIDE,
        ),
        (
            rq(
                FsOpKind::Rename,
                &root,
                &[&root.join("salida/secreto")],
                "z",
                FsConflict::Fail,
            ),
            FS_OUTSIDE,
        ),
        (
            rq(
                FsOpKind::Move,
                &root,
                &[&root.join("salida/secreto")],
                &s(&root.join("sub")),
                FsConflict::Fail,
            ),
            FS_OUTSIDE,
        ),
        (
            rq(
                FsOpKind::Copy,
                &root,
                &[&root.join("salida/secreto")],
                &s(&root.join("sub")),
                FsConflict::Fail,
            ),
            FS_OUTSIDE,
        ),
        (
            rq(
                FsOpKind::Copy,
                &root,
                &[&fuera.join("secreto")],
                &s(&root.join("sub")),
                FsConflict::Fail,
            ),
            FS_OUTSIDE,
        ),
        (
            rq(FsOpKind::Delete, &root, &[&root], "", FsConflict::Fail),
            FS_OUTSIDE,
        ),
        (
            rq(
                FsOpKind::Move,
                &root,
                &[&root],
                &s(&root.join("sub")),
                FsConflict::Fail,
            ),
            FS_OUTSIDE,
        ),
        (
            rq(
                FsOpKind::Move,
                &root,
                &[&root.join("sub")],
                &s(&root.join("sub")),
                FsConflict::Fail,
            ),
            FS_INSIDE,
        ),
        (
            rq(
                FsOpKind::Copy,
                &root,
                &[&root.join("sub")],
                &s(&root.join("sub")),
                FsConflict::Copy,
            ),
            FS_INSIDE,
        ),
        (
            FsOpReq {
                op: FsOpKind::Delete,
                src: vec![dots],
                dst: String::new(),
                conflict: FsConflict::Fail,
                root: s(&root),
                allow_src: vec![],
                permanent: false,
                keep_going: false,
            },
            FS_INVALID,
        ),
    ];
    for (req, esperado) in casos {
        assert_eq!(h.code(&req), esperado, "{req:?}");
    }
    assert_eq!(std::fs::read(fuera.join("secreto")).unwrap(), b"s");
    assert_eq!(names(&fuera), ["secreto"]);
    assert_eq!(names(&root), ["ok", "salida", "sub"]);
    assert_eq!(names(&root.join("sub")).len(), 0);
    // allow_src amplía solo la COPIA
    let mut c = rq(
        FsOpKind::Copy,
        &root,
        &[&fuera.join("secreto")],
        &s(&root.join("sub")),
        FsConflict::Fail,
    );
    c.allow_src = vec![s(&fuera)];
    h.ok(&c);
    assert_eq!(std::fs::read(root.join("sub/secreto")).unwrap(), b"s");
    assert!(fuera.join("secreto").exists());
}

#[test]
fn copia_grande_emite_progreso_limitado_y_se_cancela_en_menos_de_un_segundo() {
    let mut h = spawn();
    h.hello();
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("p");
    std::fs::create_dir_all(root.join("d")).unwrap();
    std::fs::write(root.join("a-pequeno"), b"hecho").unwrap();
    std::fs::write(root.join("z-grande"), vec![9u8; 200_000_000]).unwrap();
    // copia completa: progreso <= 5/s
    let t0 = Instant::now();
    let id = h.send(&rq(
        FsOpKind::Copy,
        &root,
        &[&root.join("z-grande")],
        &s(&root.join("d")),
        FsConflict::Fail,
    ));
    let (prog, fin) = h.finish(id);
    let el = t0.elapsed().as_secs_f64();
    assert!(fin.error.is_none());
    assert!(
        !prog.is_empty() || el < 0.3,
        "debe haber progreso en una copia larga"
    );
    assert!(
        prog.len() as f64 <= el * 5.0 + 1.0,
        "{} eventos en {el:.2} s",
        prog.len()
    );
    assert!(prog.windows(2).all(|w| w[0].bytes <= w[1].bytes));
    assert_eq!(fin.progress.unwrap().bytes, 200_000_000);
    std::fs::remove_file(root.join("d/z-grande")).unwrap();
    // copia cancelada: carpeta con uno pequeño y uno grande
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::rename(root.join("z-grande"), root.join("src/z-grande")).unwrap();
    std::fs::rename(root.join("a-pequeno"), root.join("src/a-pequeno")).unwrap();
    let id = h.send(&rq(
        FsOpKind::Copy,
        &root,
        &[&root.join("src")],
        &s(&root.join("d")),
        FsConflict::Fail,
    ));
    let mut t_cancel = None;
    let fin = loop {
        match Msg::from_frame(&h.rx.recv_timeout(Duration::from_secs(60)).unwrap()) {
            Msg::FsResult { id: i, res } if i == id => {
                if res.done {
                    break res;
                }
                if t_cancel.is_none() && res.progress.is_some_and(|p| p.bytes > 1_000_000) {
                    Frame::json(FS_CANCEL, 9000, &FsCancel { id })
                        .write_to(h.w.as_mut().unwrap())
                        .unwrap();
                    t_cancel = Some(Instant::now());
                }
            }
            _ => {}
        }
    };
    let lat = t_cancel.expect("hubo progreso antes de terminar").elapsed();
    assert!(lat < Duration::from_secs(1), "cancelación tardó {lat:?}");
    assert_eq!(fin.error.unwrap().code, FS_CANCELLED);
    assert_eq!(fin.items.len(), 1, "se informa lo parcial");
    assert_eq!(
        std::fs::read(root.join("d/src/a-pequeno")).unwrap(),
        b"hecho"
    );
    assert_eq!(
        names(&root.join("d/src")),
        ["a-pequeno"],
        "sin truncados ni temporales"
    );
}

#[test]
fn la_cola_respeta_el_orden_y_no_bloquea_el_lector() {
    let mut h = spawn();
    h.hello();
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("p");
    std::fs::create_dir_all(root.join("d")).unwrap();
    std::fs::write(root.join("grande"), vec![1u8; 100_000_000]).unwrap();
    let a = h.send(&rq(
        FsOpKind::Copy,
        &root,
        &[&root.join("grande")],
        &s(&root.join("d")),
        FsConflict::Fail,
    ));
    let b = h.send(&rq(
        FsOpKind::Mkdir,
        &root,
        &[],
        &s(&root.join("m")),
        FsConflict::Fail,
    ));
    let c = h.send(&rq(
        FsOpKind::Touch,
        &root,
        &[],
        &s(&root.join("m/t")),
        FsConflict::Fail,
    ));
    // el helper sigue atendiendo otras tramas mientras la cola trabaja
    Frame::json(
        HELLO,
        0,
        &Hello {
            proto: PROTO_VERSION,
            app: "t".into(),
        },
    )
    .write_to(h.w.as_mut().unwrap())
    .unwrap();
    let mut finales = vec![];
    let mut hello_antes = false;
    while finales.len() < 3 {
        match Msg::from_frame(&h.rx.recv_timeout(Duration::from_secs(60)).unwrap()) {
            Msg::HelloOk(_) => hello_antes = finales.is_empty(),
            Msg::FsResult { id, res } if res.done => finales.push((id, res.error.is_none())),
            _ => {}
        }
    }
    assert!(
        hello_antes,
        "el Hello se contestó mientras la copia seguía en curso"
    );
    assert_eq!(finales, [(a, true), (b, true), (c, true)], "FIFO");
}

#[test]
fn cerrar_el_helper_a_mitad_de_una_copia_no_deja_temporales() {
    let mut h = spawn();
    h.hello();
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("p");
    std::fs::create_dir_all(root.join("d")).unwrap();
    std::fs::write(root.join("grande"), vec![1u8; 400_000_000]).unwrap();
    let id = h.send(&rq(
        FsOpKind::Copy,
        &root,
        &[&root.join("grande")],
        &s(&root.join("d")),
        FsConflict::Fail,
    ));
    loop {
        if let Msg::FsResult { id: i, res } =
            Msg::from_frame(&h.rx.recv_timeout(Duration::from_secs(60)).unwrap())
        {
            assert!(
                i == id && !res.done,
                "se esperaba progreso de la copia en curso"
            );
            break;
        }
    }
    drop(h.w.take()); // cierra stdin: la app murió
    let t0 = Instant::now();
    let st = h.child.wait().unwrap();
    assert!(st.success() && t0.elapsed() < Duration::from_secs(3));
    assert_eq!(
        names(&root.join("d")).len(),
        0,
        "ni el temporal ni un archivo truncado: {:?}",
        names(&root.join("d"))
    );
}

#[test]
fn el_vigilante_ve_los_cambios_y_se_calma_sin_bucles() {
    let mut h = spawn();
    h.hello();
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("p");
    std::fs::create_dir_all(root.join("d")).unwrap();
    for i in 0..20 {
        std::fs::write(root.join(format!("f{i}")), b"x").unwrap();
    }
    Frame::json(
        WATCH,
        7,
        &WatchReq {
            path: s(&root),
            show_ignored: None,
        },
    )
    .write_to(h.w.as_mut().unwrap())
    .unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let srcs: Vec<PathBuf> = (0..20).map(|i| root.join(format!("f{i}"))).collect();
    let refs: Vec<&Path> = srcs.iter().map(|p| p.as_path()).collect();
    let id = h.send(&rq(
        FsOpKind::Move,
        &root,
        &refs,
        &s(&root.join("d")),
        FsConflict::Fail,
    ));
    let mut eventos = 0usize;
    let mut fin = false;
    let mut ultimo = Instant::now();
    // hasta 1,5 s de silencio tras el final: sin eventos nuevos = sin bucle propio
    while !(fin && ultimo.elapsed() > Duration::from_millis(1500)) {
        if let Ok(f) = h.rx.recv_timeout(Duration::from_millis(200)) {
            match Msg::from_frame(&f) {
                Msg::FsEvent { .. } => {
                    eventos += 1;
                    ultimo = Instant::now();
                }
                Msg::FsResult { id: i, res } if i == id && res.done => {
                    assert!(res.error.is_none());
                    fin = true;
                    ultimo = Instant::now();
                }
                _ => {}
            }
        }
        assert!(eventos < 500, "tormenta de eventos: posible bucle");
    }
    assert!(eventos >= 1, "el vigilante debe enterarse de los cambios");
    assert_eq!(names(&root.join("d")).len(), 20);
}

// ---- story 77: lotes con errores parciales por el helper real

#[test]
fn s77_keep_going_por_el_protocolo_un_bloqueado_no_detiene_el_lote() {
    use std::os::unix::fs::PermissionsExt;
    let mut h = spawn();
    h.hello();
    let t = tempfile::Builder::new()
        .prefix("agm-d77-")
        .tempdir()
        .unwrap();
    let root = t.path().join("p");
    for n in ["f1", "f3", "f4", "f5"] {
        std::fs::create_dir_all(root.join("a")).unwrap();
        std::fs::write(root.join("a").join(n), n).unwrap();
    }
    std::fs::create_dir_all(root.join("lock")).unwrap();
    std::fs::write(root.join("lock/x"), b"x").unwrap();
    std::fs::create_dir_all(root.join("d")).unwrap();
    std::fs::set_permissions(root.join("lock"), std::fs::Permissions::from_mode(0o555)).unwrap();
    let escribe = std::fs::write(root.join("lock/.probe"), b"").is_ok();
    if escribe {
        std::fs::set_permissions(root.join("lock"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
        return; // root: los permisos no bloquean
    }
    let src = [
        root.join("a/f1"),
        root.join("lock/x"),
        root.join("a/f3"),
        root.join("a/f4"),
        root.join("a/f5"),
    ];
    let refs: Vec<&Path> = src.iter().map(|p| p.as_path()).collect();
    let mut req = rq(
        FsOpKind::Move,
        &root,
        &refs,
        &s(&root.join("d")),
        FsConflict::Fail,
    );
    // sin keep_going (helper/cliente antiguo): se detiene en el bloqueado, como siempre
    let r = h.op(&req);
    assert!(r.error.is_some() && r.failures.is_empty());
    assert_eq!(r.items.len(), 1);
    // con keep_going: el resto se mueve, 1 fallo y sin `error` (f1 ya se movió en la 1.ª vuelta: sale de la lista)
    let src2: Vec<&Path> = refs[1..].to_vec();
    req.src = src2.iter().map(|p| s(p)).collect();
    req.keep_going = true;
    let r = h.op(&req);
    std::fs::set_permissions(root.join("lock"), std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(r.error.is_none(), "{:?}", r.error);
    assert_eq!((r.items.len(), r.failures.len()), (3, 1), "{:?}", r);
    assert!(
        r.failures[0].src.ends_with("/lock/x") && r.failures[0].code == FS_PERM,
        "{:?}",
        r.failures
    );
    assert_eq!(names(&root.join("d")), ["f1", "f3", "f4", "f5"]);
    assert!(root.join("lock/x").exists());
}
