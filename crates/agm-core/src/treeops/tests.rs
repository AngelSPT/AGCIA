use super::*;
use agm_proto::TreeEntry;

fn wsl(p: &str) -> Root {
    Root::Wsl {
        distro: "Ubuntu".into(),
        path: p.into(),
    }
}
fn win(p: &str) -> Root {
    Root::Local { path: p.into() }
}
fn row(path: &str, is_dir: bool, expanded: bool) -> Row {
    let (d, _) = split_rel(path);
    Row::new(
        path,
        if d.is_empty() {
            0
        } else {
            d.split('/').count() as u16
        },
        is_dir,
        expanded,
    )
}

#[test]
fn teclas_solo_con_foco_en_el_arbol_y_sin_entrada_de_nombre() {
    let f = |k, c, s, a, p, tf, ed| tree_key_action(k, c, s, a, p, tf, ed);
    assert_eq!(
        f("c", true, false, false, false, true, false),
        Some(Op::Copy)
    );
    assert_eq!(
        f("x", true, false, false, false, true, false),
        Some(Op::Cut)
    );
    assert_eq!(
        f("v", true, false, false, false, true, false),
        Some(Op::Paste)
    );
    assert_eq!(
        f("delete", false, false, false, false, true, false),
        Some(Op::Delete)
    );
    assert_eq!(
        f("f2", false, false, false, false, true, false),
        Some(Op::Rename)
    );
    assert_eq!(
        f("n", true, false, false, false, true, false),
        Some(Op::NewFile)
    );
    assert_eq!(
        f("f5", false, false, false, false, true, false),
        Some(Op::Reload)
    );
    assert_eq!(f("f5", false, false, false, false, false, false), None);
    assert_eq!(f("f5", true, false, false, false, true, false), None);
    // foco en el terminal o en el editor: nunca
    for k in [
        ("c", true),
        ("x", true),
        ("v", true),
        ("delete", false),
        ("f2", false),
        ("n", true),
    ] {
        assert_eq!(
            f(k.0, k.1, false, false, false, false, false),
            None,
            "{k:?} sin foco en el árbol"
        );
        assert_eq!(
            f(k.0, k.1, false, false, false, true, true),
            None,
            "{k:?} con la entrada de nombre activa"
        );
    }
    // Ctrl+Shift+C/V (copiar/pegar del terminal), AltGr (Ctrl+Alt), Ctrl+Supr, Mayús+Supr, tecla de Windows
    assert_eq!(f("c", true, true, false, false, true, false), None);
    assert_eq!(f("v", true, true, false, false, true, false), None);
    assert_eq!(f("c", true, false, true, false, true, false), None);
    assert_eq!(f("delete", true, false, false, false, true, false), None);
    assert_eq!(f("delete", false, true, false, false, true, false), None);
    assert_eq!(f("c", true, false, false, true, true, false), None);
    assert_eq!(f("a", true, false, false, false, true, false), None);
}

#[test]
fn nombres_validos_y_duplicados() {
    let sib = ["Readme.md", "src"];
    assert!(check_name("nuevo.txt", &sib, false, None).is_ok());
    assert!(check_name("canción ñ 日本.txt", &sib, true, None).is_ok());
    assert!(check_name("", &sib, false, None).is_err());
    assert!(check_name(".", &sib, false, None).is_err());
    assert!(check_name("..", &sib, false, None).is_err());
    assert!(check_name("a/b", &sib, false, None).is_err());
    assert!(check_name("a\0b", &sib, false, None).is_err());
    // en Linux el backslash es un carácter más; en Windows no
    assert!(check_name("a\\b", &sib, false, None).is_ok());
    assert!(check_name("a\\b", &sib, true, None).is_err());
    // mayúsculas: Linux distingue, Windows no
    assert!(check_name("readme.md", &sib, false, None).is_ok());
    assert!(check_name("readme.md", &sib, true, None).is_err());
    assert!(check_name("SRC", &sib, true, None).is_err());
    // reservados y finales de Windows
    for n in ["CON", "nul.txt", "a.", "a ", "a:b", "a?b", "a|b"] {
        assert!(check_name(n, &sib, true, None).is_err(), "{n}");
    }
    assert!(check_name("CON", &sib, false, None).is_ok());
    // renombrar: el propio nombre no es un duplicado; cambiar solo mayúsculas en Windows tampoco
    assert!(check_name("src", &sib, false, Some("src")).is_ok());
    assert!(check_name("SRC", &sib, true, Some("src")).is_ok());
    assert!(check_name("Readme.md", &sib, true, Some("src")).is_err());
}

#[test]
fn insercion_respeta_carpetas_primero_y_orden_sin_mayusculas() {
    let rows = vec![
        row("beta", true, false),
        row("Zeta", true, false),
        row("a.txt", false, false),
        row("c.txt", false, false),
    ];
    assert_eq!(
        insertion_index(&rows, "", "alfa", true),
        0,
        "carpeta antes que las demás"
    );
    assert_eq!(
        insertion_index(&rows, "", "gamma", true),
        1,
        "carpeta entre beta y Zeta"
    );
    assert_eq!(
        insertion_index(&rows, "", "zzz", true),
        2,
        "carpeta después de Zeta, antes de los archivos"
    );
    assert_eq!(
        insertion_index(&rows, "", "B.txt", false),
        3,
        "archivo entre a.txt y c.txt"
    );
    assert_eq!(insertion_index(&rows, "", "z.txt", false), 4);
    // dentro de una carpeta expandida; si no está expandida no hay fila
    let rows = vec![
        row("d", true, true),
        row("d/x", true, false),
        row("d/y.txt", false, false),
        row("e.txt", false, false),
    ];
    assert_eq!(insertion_index(&rows, "d", "a.txt", false), 2);
    assert_eq!(
        insertion_index(&rows, "d", "z.txt", false),
        3,
        "al final de los hijos de d, antes de e.txt"
    );
    assert_eq!(insertion_index(&rows, "d", "w", true), 1);
    let colapsada = vec![row("d", true, false), row("e.txt", false, false)];
    assert_eq!(insertion_index(&colapsada, "d", "a", false), 2);
}

#[test]
fn insercion_coincide_con_el_orden_del_listado() {
    // El orden que usa el árbol (agm_tree::order) y el índice de inserción nunca discrepan.
    let names: &[(&str, bool)] = &[
        ("b", true),
        ("A", true),
        ("c.txt", false),
        ("a.txt", false),
        ("Z.txt", false),
        ("m", true),
    ];
    let mut es: Vec<TreeEntry> = names
        .iter()
        .map(|(n, d)| TreeEntry {
            name: n.to_string(),
            is_dir: *d,
            depth: 0,
            ignored: false,
        })
        .collect();
    agm_tree::order(&mut es);
    for (new, is_dir) in [("aa", true), ("B", false), ("zz", false), ("0", true)] {
        let rows: Vec<Row> = es.iter().map(|e| row(&e.name, e.is_dir, false)).collect();
        let i = insertion_index(&rows, "", new, is_dir);
        let mut with = es.clone();
        with.push(TreeEntry {
            name: new.into(),
            is_dir,
            depth: 0,
            ignored: false,
        });
        agm_tree::order(&mut with);
        assert_eq!(with[i].name, new, "{new}");
    }
}

#[test]
fn rutas_bajo_y_retarget() {
    assert_eq!(under("/a/b/c", "/a/b"), Some("/c".into()));
    assert_eq!(under("/a/b", "/a/b/"), Some("".into()));
    assert_eq!(under("/a/bc", "/a/b"), None);
    assert_eq!(
        under(r"C:\Proy\Src\x.rs", r"c:\proy\src"),
        Some("/x.rs".into())
    );
    assert_eq!(
        retarget("/p/a/x.txt", "/p/a", "/p/b"),
        Some("/p/b/x.txt".into())
    );
    assert_eq!(retarget("/p/a", "/p/a", "/p/b"), Some("/p/b".into()));
    assert_eq!(retarget("/p/ab/x", "/p/a", "/p/b"), None);
    assert_eq!(
        retarget(r"C:\p\a\x.txt", r"C:\p\a", r"C:\p\b"),
        Some(r"C:\p\b\x.txt".into())
    );
}

#[test]
fn traduccion_entre_proyectos() {
    let (w, l) = (wsl("/home/u/p"), win(r"C:\Users\u\p"));
    assert_eq!(
        translate(&w, &wsl("/home/u/q"), "/home/u/q/a.txt").unwrap(),
        "/home/u/q/a.txt"
    );
    assert!(translate(
        &w,
        &Root::Wsl {
            distro: "Otra".into(),
            path: "/x".into()
        },
        "/x/a"
    )
    .is_err());
    assert_eq!(
        translate(&w, &l, r"C:\Users\u\p\a b.txt").unwrap(),
        "/mnt/c/Users/u/p/a b.txt"
    );
    assert_eq!(
        translate(&l, &w, "/home/u/p/ñ/a.txt").unwrap(),
        r"\\wsl.localhost\Ubuntu\home\u\p\ñ\a.txt"
    );
    assert_eq!(translate(&l, &win(r"D:\x"), r"D:\x\a").unwrap(), r"D:\x\a");
    assert!(translate(&w, &win(r"\\srv\share"), r"\\srv\share\a").is_err());
}

fn clip(items: Vec<ClipItem>, cut: bool) -> FileClip {
    FileClip {
        items,
        cut,
        seq: 1,
        rejected: vec![],
    }
}
fn item(root: &Root, full: &str) -> ClipItem {
    ClipItem {
        root: root.clone(),
        full: full.into(),
    }
}

#[test]
fn pegar_copia_usa_conflicto_copy_y_allow_src() {
    let (a, b) = (wsl("/home/u/a"), wsl("/home/u/b"));
    let j = plan_paste(&b, "src", &clip(vec![item(&a, "/home/u/a/x.txt")], false)).unwrap();
    assert_eq!(j.steps.len(), 1);
    let r = &j.steps[0].req;
    assert_eq!((r.op, r.conflict), (FsOpKind::Copy, FsConflict::Copy));
    assert_eq!(r.dst, "/home/u/b/src");
    assert_eq!(r.root, "/home/u/b");
    assert_eq!(r.allow_src, vec!["/home/u/a".to_string()]);
    assert_eq!(j.steps[0].root, b);
    // pegar en la raíz
    let j = plan_paste(&b, "", &clip(vec![item(&a, "/home/u/a/x.txt")], false)).unwrap();
    assert_eq!(j.steps[0].req.dst, "/home/u/b");
}

#[test]
fn cortar_en_el_mismo_proyecto_mueve_con_fail() {
    let a = wsl("/home/u/a");
    let j = plan_paste(&a, "d", &clip(vec![item(&a, "/home/u/a/x.txt")], true)).unwrap();
    assert_eq!(j.kind, JobKind::CutPaste);
    assert_eq!(
        (j.steps[0].req.op, j.steps[0].req.conflict),
        (FsOpKind::Move, FsConflict::Fail)
    );
    assert_eq!(
        j.moves,
        vec![(
            "/home/u/a/x.txt".to_string(),
            "/home/u/a/d/x.txt".to_string()
        )]
    );
    let r = j.replacing();
    assert_eq!(r.steps[0].req.conflict, FsConflict::Replace);
    assert_eq!(
        j.steps[0].req.conflict,
        FsConflict::Fail,
        "el original no cambia"
    );
    // pegar donde ya está: nada que hacer
    assert!(plan_paste(&a, "", &clip(vec![item(&a, "/home/u/a/x.txt")], true)).is_err());
    // carpeta dentro de sí misma
    assert!(plan_paste(&a, "d/e", &clip(vec![item(&a, "/home/u/a/d")], true)).is_err());
    assert!(plan_paste(&a, "d/e", &clip(vec![item(&a, "/home/u/a/d")], false)).is_err());
}

#[test]
fn cortar_entre_proyectos_copia_y_borra_el_origen_en_su_proyecto() {
    let (a, w) = (wsl("/home/u/a"), win(r"C:\p"));
    let j = plan_paste(&w, "", &clip(vec![item(&a, "/home/u/a/ñ.txt")], true)).unwrap();
    assert_eq!(j.kind, JobKind::Paste);
    assert_eq!(j.steps.len(), 2);
    // S69: WSL -> Windows va por el helper de la distro del origen, con la carpeta de Windows como /mnt/<unidad>/…
    assert_eq!(
        (j.steps[0].root.clone(), j.steps[0].req.op),
        (wsl("/mnt/c/p"), FsOpKind::Copy)
    );
    assert_eq!(j.steps[0].req.src, vec!["/home/u/a/ñ.txt".to_string()]);
    assert_eq!(j.steps[0].req.dst, "/mnt/c/p");
    assert_eq!(j.steps[0].req.root, "/mnt/c/p");
    assert_eq!(j.steps[0].req.allow_src, vec!["/home/u/a".to_string()]);
    assert_eq!(
        (j.steps[1].root.clone(), j.steps[1].req.op),
        (a.clone(), FsOpKind::Delete)
    );
    assert_eq!(j.steps[1].req.root, "/home/u/a");
    assert_eq!(j.steps[1].req.src, vec!["/home/u/a/ñ.txt".to_string()]);
    assert_eq!(j.deletes, vec!["/home/u/a/ñ.txt".to_string()]);
    // Windows -> WSL
    let j = plan_paste(&a, "d", &clip(vec![item(&w, r"C:\p\x.txt")], true)).unwrap();
    assert_eq!(j.steps[0].req.src, vec!["/mnt/c/p/x.txt".to_string()]);
    assert_eq!(j.steps[0].req.allow_src, vec!["/mnt/c/p".to_string()]);
    assert_eq!(j.steps[1].root, w);
}

#[test]
fn arrastrar_mueve_o_copia_y_rechaza_dentro_de_si_misma() {
    let a = wsl("/home/u/a");
    let j = plan_drop(&a, "x/f.txt", "y", false).unwrap().unwrap();
    assert_eq!(
        (j.steps[0].req.op, j.steps[0].req.conflict, j.kind),
        (FsOpKind::Move, FsConflict::Fail, JobKind::Move)
    );
    assert_eq!(j.steps[0].req.src, vec!["/home/u/a/x/f.txt".to_string()]);
    assert_eq!(j.steps[0].req.dst, "/home/u/a/y");
    let c = plan_drop(&a, "x/f.txt", "y", true).unwrap().unwrap();
    assert_eq!(
        (c.steps[0].req.op, c.steps[0].req.conflict),
        (FsOpKind::Copy, FsConflict::Copy)
    );
    assert_eq!(
        plan_drop(&a, "x/f.txt", "x", false).unwrap(),
        None,
        "soltar donde ya está"
    );
    assert_eq!(
        j.moves,
        vec![(
            "/home/u/a/x/f.txt".to_string(),
            "/home/u/a/y/f.txt".to_string()
        )]
    );
    assert!(plan_drop(&a, "x", "x/y", false).is_err());
    assert!(plan_drop(&a, "x", "x", true).is_err());
    assert!(
        plan_drop(&a, "xy", "x", false).unwrap().is_some(),
        "xy no es descendiente de x"
    );
    // a la raíz
    assert_eq!(
        plan_drop(&a, "x/f.txt", "", false).unwrap().unwrap().steps[0]
            .req
            .dst,
        "/home/u/a"
    );
}

#[test]
fn eliminar_renombrar_y_crear() {
    let (a, w) = (wsl("/home/u/a"), win(r"C:\p"));
    let d = plan_delete(&w, "s/x.txt");
    assert_eq!(
        (
            d.steps[0].req.op,
            d.steps[0].req.src.clone(),
            d.steps[0].req.permanent
        ),
        (FsOpKind::Delete, vec![r"C:\p\s\x.txt".to_string()], false)
    );
    assert!(d.permanent().steps[0].req.permanent);
    assert_eq!(d.deletes, vec![r"C:\p\s\x.txt".to_string()]);
    let r = plan_rename(&a, "s/x.txt", "y.txt");
    assert_eq!(
        (
            r.steps[0].req.op,
            r.steps[0].req.dst.as_str(),
            r.target_dir.as_str()
        ),
        (FsOpKind::Rename, "y.txt", "s")
    );
    assert_eq!(
        r.moves,
        vec![(
            "/home/u/a/s/x.txt".to_string(),
            "/home/u/a/s/y.txt".to_string()
        )]
    );
    let c = plan_create(&a, "s", "n.txt", false);
    assert_eq!(
        (c.steps[0].req.op, c.steps[0].req.dst.as_str()),
        (FsOpKind::Touch, "/home/u/a/s/n.txt")
    );
    let c = plan_create(&a, "", "carp", true);
    assert_eq!(
        (c.steps[0].req.op, c.steps[0].req.dst.as_str()),
        (FsOpKind::Mkdir, "/home/u/a/carp")
    );
}

#[test]
fn textos_de_eliminar_distinguen_definitivo_de_papelera() {
    let (t, b, label, definitivo) = delete_prompt(&wsl("/h/p"), "x.txt", false);
    assert!(
        definitivo
            && b.contains("definitivamente")
            && b.contains("no se puede deshacer")
            && label.contains("definitivamente"),
        "{t} {b}"
    );
    let (_t, b, label, definitivo) = delete_prompt(&win(r"C:\p"), "x.txt", false);
    assert!(
        !definitivo
            && b.contains("papelera")
            && !b.contains("definitivamente")
            && label == "Eliminar"
    );
    let (_t, b, _l, _d) = delete_prompt(&wsl("/h/p"), "carp", true);
    assert!(b.contains("todo su contenido"));
    let (_t, b, _l) = norecycle_prompt("x");
    assert!(b.contains("sin papelera") && b.contains("definitivamente"));
}

#[test]
fn el_portapapeles_interno_guarda_y_numera() {
    let c = InternalClipboard::default();
    assert!(c.get().is_none());
    let a = wsl("/p");
    let s1 = c.set(vec![item(&a, "/p/x")], false);
    let s2 = c.set(vec![item(&a, "/p/y")], true);
    assert!(s2 > s1);
    let g = c.get().unwrap();
    assert!(g.cut && g.items[0].full == "/p/y" && g.seq == s2);
    c.clear();
    assert!(c.get().is_none());
}

// ---- ejecución real con el motor local (sin helper: raíces Local)

fn local_root(t: &std::path::Path) -> Root {
    Root::Local {
        path: t.to_string_lossy().into_owned(),
    }
}
fn pool() -> Arc<HelperPool> {
    HelperPool::wsl()
}
fn w(p: &std::path::Path, d: &[u8]) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, d).unwrap();
}

fn job_for(
    root: &Root,
    op: FsOpKind,
    src: &[&std::path::Path],
    dst: &std::path::Path,
    conflict: FsConflict,
) -> Job {
    let s = |p: &std::path::Path| p.to_string_lossy().into_owned();
    Job {
        kind: JobKind::Paste,
        label: "x".into(),
        target_dir: String::new(),
        moves: vec![],
        deletes: vec![],
        steps: vec![Step::new(
            root.clone(),
            FsOpReq {
                op,
                src: src.iter().map(|p| s(p)).collect(),
                dst: s(dst),
                conflict,
                root: root.path().into(),
                allow_src: vec![],
                permanent: false,
                keep_going: false,
            },
        )],
    }
}

#[test]
fn run_job_copia_y_mover_con_conflicto_y_reemplazo() {
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("p");
    let root = local_root(&p);
    w(&p.join("a/x.txt"), b"uno");
    w(&p.join("d/x.txt"), b"viejo");
    let never = AtomicBool::new(false);
    // mover sobre existente: conflicto, nada cambia
    let mv = job_for(
        &root,
        FsOpKind::Move,
        &[&p.join("a/x.txt")],
        &p.join("d"),
        FsConflict::Fail,
    );
    let r = run_job(&pool(), &mv, &never, &mut |_, _| {});
    assert!(r.conflict(), "{:?}", r.error);
    assert_eq!(std::fs::read(p.join("d/x.txt")).unwrap(), b"viejo");
    assert!(p.join("a/x.txt").exists());
    // tras confirmar: reemplaza
    let r = run_job(&pool(), &mv.replacing(), &never, &mut |_, _| {});
    assert!(r.ok(), "{:?}", r.error);
    assert_eq!(std::fs::read(p.join("d/x.txt")).unwrap(), b"uno");
    assert!(!p.join("a/x.txt").exists());
    assert_eq!(r.produced.len(), 1);
    // copiar sobre existente: «copia»
    w(&p.join("a/x.txt"), b"dos");
    let cp = job_for(
        &root,
        FsOpKind::Copy,
        &[&p.join("a/x.txt")],
        &p.join("d"),
        FsConflict::Copy,
    );
    let r = run_job(&pool(), &cp, &never, &mut |_, _| {});
    assert!(r.ok());
    assert_eq!(std::fs::read(p.join("d/x copia.txt")).unwrap(), b"dos");
    assert!(r.produced[0].dst.ends_with("x copia.txt"));
}

#[test]
fn run_job_se_detiene_en_el_primer_error_y_no_borra_el_origen() {
    // corte entre proyectos: si la copia falla, el paso de borrado no se ejecuta
    let t = tempfile::tempdir().unwrap();
    let (pa, pb) = (t.path().join("a"), t.path().join("b"));
    w(&pa.join("x.txt"), b"1");
    std::fs::create_dir_all(&pb).unwrap();
    let (ra, rb) = (local_root(&pa), local_root(&pb));
    let mut j = job_for(
        &rb,
        FsOpKind::Copy,
        &[&pa.join("noexiste.txt")],
        &pb,
        FsConflict::Copy,
    );
    j.steps.push(Step::new(
        ra.clone(),
        FsOpReq {
            op: FsOpKind::Delete,
            src: vec![pa.join("x.txt").to_string_lossy().into_owned()],
            dst: String::new(),
            conflict: FsConflict::Fail,
            root: pa.to_string_lossy().into_owned(),
            allow_src: vec![],
            permanent: false,
            keep_going: false,
        },
    ));
    let r = run_job(&pool(), &j, &AtomicBool::new(false), &mut |_, _| {});
    assert!(!r.ok());
    assert_eq!(r.failed_step, 0);
    assert!(r.removed.is_empty());
    assert!(pa.join("x.txt").exists(), "el origen sigue ahí");
}

#[test]
fn cortar_entre_proyectos_borra_el_origen_solo_tras_copiar() {
    let t = tempfile::tempdir().unwrap();
    let (pa, pb) = (t.path().join("a"), t.path().join("b"));
    w(&pa.join("d/x.txt"), b"contenido");
    std::fs::create_dir_all(&pb).unwrap();
    let (ra, rb) = (local_root(&pa), local_root(&pb));
    let mut j = job_for(&rb, FsOpKind::Copy, &[&pa.join("d")], &pb, FsConflict::Copy);
    j.steps[0].req.allow_src = vec![pa.to_string_lossy().into_owned()];
    j.steps.push(Step::new(
        ra,
        FsOpReq {
            op: FsOpKind::Delete,
            src: vec![pa.join("d").to_string_lossy().into_owned()],
            dst: String::new(),
            conflict: FsConflict::Fail,
            root: pa.to_string_lossy().into_owned(),
            allow_src: vec![],
            permanent: false,
            keep_going: false,
        },
    ));
    let r = run_job(&pool(), &j, &AtomicBool::new(false), &mut |_, _| {});
    assert!(r.ok(), "{:?}", r.error);
    assert_eq!(std::fs::read(pb.join("d/x.txt")).unwrap(), b"contenido");
    assert!(!pa.join("d").exists());
    assert_eq!(r.removed.len(), 1);
}

#[test]
fn la_cola_ejecuta_en_orden_informa_y_cancela() {
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("p");
    let root = local_root(&p);
    w(&p.join("a.txt"), b"a");
    w(&p.join("b.txt"), b"b");
    std::fs::create_dir_all(p.join("d")).unwrap();
    let (tx, rx) = channel();
    let notified = Arc::new(AtomicU32::new(0));
    let n2 = notified.clone();
    let q = OpsRunner::new(
        pool(),
        tx,
        Arc::new(move || {
            n2.fetch_add(1, Ordering::Relaxed);
        }),
    );
    let i1 = q.submit(job_for(
        &root,
        FsOpKind::Copy,
        &[&p.join("a.txt")],
        &p.join("d"),
        FsConflict::Copy,
    ));
    let i2 = q.submit(job_for(
        &root,
        FsOpKind::Copy,
        &[&p.join("b.txt")],
        &p.join("d"),
        FsConflict::Copy,
    ));
    let mut done = vec![];
    while done.len() < 2 {
        if let OpMsg::Done { id, result, .. } =
            rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap()
        {
            assert!(result.ok(), "{:?}", result.error);
            done.push(id);
        }
    }
    assert_eq!(done, vec![i1, i2], "FIFO");
    assert!(notified.load(Ordering::Relaxed) >= 2);
    assert!(!q.cancel(i1), "ya terminó");
    // cancelar antes de empezar: termina con `cancelled`
    let big = job_for(
        &root,
        FsOpKind::Copy,
        &[&p.join("a.txt")],
        &p.join("d"),
        FsConflict::Copy,
    );
    let id = q.submit(big);
    q.cancel(id);
    loop {
        if let OpMsg::Done { id: i, result, .. } =
            rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap()
        {
            if i == id {
                assert!(result.ok() || result.cancelled());
                break;
            }
        }
    }
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect()
}

#[test]
fn hdrop_ida_y_vuelta_con_unicode_y_espacios() {
    let paths = vec![
        r"C:\Users\ángel\Mis documentos\ñandú 😀.txt".to_string(),
        r"\\wsl.localhost\Ubuntu\home\u\a b.txt".to_string(),
    ];
    let b = hdrop_encode(&paths);
    assert_eq!(&b[..4], &20u32.to_le_bytes());
    assert_eq!(&b[16..20], &1u32.to_le_bytes(), "fWide");
    assert_eq!(&b[b.len() - 4..], &[0, 0, 0, 0], "NUL doble final");
    assert_eq!(hdrop_decode(&b).unwrap(), paths);
    assert_eq!(
        hdrop_decode(&hdrop_encode(&[])).unwrap(),
        Vec::<String>::new()
    );
}

#[test]
fn hdrop_mal_formado_no_cuelga_ni_lee_fuera() {
    assert!(hdrop_decode(&[]).is_err());
    assert!(hdrop_decode(&[0u8; 19]).is_err());
    // pFiles fuera del bloque / menor que la cabecera
    let mut b = hdrop_encode(&[r"C:\a".to_string()]);
    b[..4].copy_from_slice(&9999u32.to_le_bytes());
    assert!(hdrop_decode(&b).is_err());
    b[..4].copy_from_slice(&4u32.to_le_bytes());
    assert!(hdrop_decode(&b).is_err());
    // ANSI (fWide = 0)
    let mut b = hdrop_encode(&[r"C:\a".to_string()]);
    b[16] = 0;
    assert!(hdrop_decode(&b).is_err());
    // sin NUL doble final y con un byte impar de sobra: se tolera sin salirse del bloque
    let mut b = hdrop_encode(&[]);
    b.truncate(20);
    b.extend(utf16(r"C:\x\y"));
    b.push(0x41);
    assert_eq!(hdrop_decode(&b).unwrap(), vec![r"C:\x\y".to_string()]);
    // sustituto UTF-16 suelto
    let mut b = hdrop_encode(&[]);
    b.truncate(20);
    b.extend([0x00, 0xD8, 0, 0, 0, 0]);
    assert!(hdrop_decode(&b).is_err());
    // enorme y con demasiados elementos
    assert!(hdrop_decode(&vec![0u8; HDROP_MAX_BYTES + 1]).is_err());
    let many: Vec<String> = (0..HDROP_MAX_PATHS + 1)
        .map(|i| format!(r"C:\f{i}"))
        .collect();
    assert!(hdrop_decode(&hdrop_encode(&many)).is_err());
}

#[test]
fn clasificacion_de_rutas_de_windows() {
    let c = classify_win_path(r"C:\Users\a\x y.txt").unwrap();
    assert_eq!(
        (c.root.clone(), c.full.as_str()),
        (
            Root::Local {
                path: r"C:\Users\a".into()
            },
            r"C:\Users\a\x y.txt"
        )
    );
    assert_eq!(
        classify_win_path("c:/Users/a/").unwrap().full,
        r"c:\Users\a"
    );
    assert_eq!(
        classify_win_path(r"C:\f.txt").unwrap().root,
        Root::Local {
            path: r"C:\".into()
        }
    );
    assert_eq!(classify_win_path(r"\\?\C:\a\b").unwrap().full, r"C:\a\b");
    // UNC de WSL (ambos prefijos) => ruta Linux
    for p in [
        r"\\wsl.localhost\Ubuntu\home\u\ñ\a.txt",
        r"\\WSL$\Ubuntu\home\u\ñ\a.txt",
    ] {
        let c = classify_win_path(p).unwrap();
        assert_eq!(
            (c.root, c.full.as_str()),
            (
                Root::Wsl {
                    distro: "Ubuntu".into(),
                    path: "/home/u/ñ".into()
                },
                "/home/u/ñ/a.txt"
            )
        );
    }
    assert_eq!(
        classify_win_path(r"\\wsl.localhost\Ubuntu\etc")
            .unwrap()
            .root,
        Root::Wsl {
            distro: "Ubuntu".into(),
            path: "/".into()
        }
    );
    // rechazos: unidad entera, otro UNC, relativas, `..`, NUL, vacío, distro sola
    for p in [
        r"C:\",
        r"\\servidor\share\a.txt",
        r"\\wsl.localhost\Ubuntu",
        r"\\wsl.localhost",
        r"rel\a.txt",
        r"C:\a\..\b",
        "C:\\a\0b",
        "",
        "/home/u/a",
    ] {
        assert!(classify_win_path(p).is_err(), "{p:?} debía rechazarse");
    }
    let c = clip_from_paths(&[r"C:\a\x.txt".into(), r"\\srv\s\y".into()], false, 7);
    assert_eq!((c.items.len(), c.rejected.len(), c.seq), (1, 1, 7));
    assert!(
        plan_paste(&wsl("/home/u/a"), "", &c).is_err(),
        "con una ruta rechazada no se pega nada"
    );
}

#[test]
fn rutas_de_wsl_se_publican_como_unc_y_vuelven_iguales() {
    let it = ClipItem {
        root: wsl("/home/u/a"),
        full: "/home/u/a/ñ b/x.txt".into(),
    };
    let w = to_windows_path(&it);
    assert_eq!(w, r"\\wsl.localhost\Ubuntu\home\u\a\ñ b\x.txt");
    assert_eq!(classify_win_path(&w).unwrap().full, it.full);
    let l = ClipItem {
        root: win(r"C:\p"),
        full: r"C:\p\x.txt".into(),
    };
    assert_eq!(to_windows_path(&l), r"C:\p\x.txt");
}

#[test]
fn pegar_lo_externo_en_windows_y_wsl() {
    let (a, w) = (wsl("/home/u/a"), win(r"C:\p"));
    // Explorador -> proyecto Windows: motor local (origen externo permitido)
    let ext = clip_from_paths(&[r"D:\x\f.txt".into()], false, 1);
    let j = plan_paste(&w, "d", &ext).unwrap();
    assert_eq!(
        (
            j.steps[0].root.clone(),
            j.steps[0].req.src.clone(),
            j.steps[0].req.dst.clone()
        ),
        (
            w.clone(),
            vec![r"D:\x\f.txt".to_string()],
            r"C:\p\d".to_string()
        )
    );
    // Explorador -> proyecto WSL: por el helper con /mnt/d/…
    let j = plan_paste(&a, "d", &ext).unwrap();
    assert_eq!(
        (
            j.steps[0].root.clone(),
            j.steps[0].req.src.clone(),
            j.steps[0].req.conflict
        ),
        (
            a.clone(),
            vec!["/mnt/d/x/f.txt".to_string()],
            FsConflict::Copy
        )
    );
    assert_eq!(j.steps[0].req.allow_src, vec!["/mnt/d/x".to_string()]);
    // UNC de WSL -> proyecto WSL de la misma distro: ruta Linux, copia en el helper
    let unc = clip_from_paths(&[r"\\wsl.localhost\Ubuntu\home\u\b\g.txt".into()], false, 1);
    let j = plan_paste(&a, "", &unc).unwrap();
    assert_eq!(j.steps[0].req.src, vec!["/home/u/b/g.txt".to_string()]);
    // UNC de WSL -> proyecto Windows: helper de la distro con /mnt/c
    let j = plan_paste(&w, "", &unc).unwrap();
    assert_eq!(
        (j.steps[0].root.clone(), j.steps[0].req.dst.clone()),
        (wsl("/mnt/c/p"), "/mnt/c/p".to_string())
    );
}

#[test]
fn cortar_desde_fuera_copia_y_borra_el_origen_solo_tras_copiar() {
    let a = wsl("/home/u/a");
    let ext = clip_from_paths(&[r"D:\x\f.txt".into()], true, 1);
    let j = plan_paste(&a, "", &ext).unwrap();
    assert_eq!(j.steps.len(), 2);
    assert_eq!(j.steps[0].req.op, FsOpKind::Copy);
    assert_eq!(
        (
            j.steps[1].req.op,
            j.steps[1].req.src.clone(),
            j.steps[1].req.root.clone()
        ),
        (
            FsOpKind::Delete,
            vec![r"D:\x\f.txt".to_string()],
            r"D:\x".to_string()
        )
    );
    assert_eq!(j.deletes, vec![r"D:\x\f.txt".to_string()]);
    // un elemento del propio proyecto cortado desde el portapapeles de Windows es un MOVER, no copiar+borrar
    let w = win(r"C:\p");
    let own = clip_from_paths(&[r"C:\p\s\f.txt".into()], true, 1);
    let j = plan_paste(&w, "d", &own).unwrap();
    assert_eq!(
        (j.steps.len(), j.steps[0].req.op, j.kind),
        (1, FsOpKind::Move, JobKind::CutPaste)
    );
    assert!(plan_paste(&w, "s", &own).is_err(), "ya está en esa carpeta");
    // copiarlo en su misma carpeta sí vale (genera «copia»)
    let own_copy = clip_from_paths(&[r"C:\p\s\f.txt".into()], false, 1);
    assert_eq!(
        plan_paste(&w, "s", &own_copy).unwrap().steps[0].req.op,
        FsOpKind::Copy
    );
    assert_eq!(item_rel_in(&own.items[0], &w).as_deref(), Some("s/f.txt"));
    assert_eq!(item_rel_in(&ext.items[0], &a), None);
}

#[test]
fn qa48_d1_cortar_con_elementos_omitidos_conserva_el_origen() {
    let t = tempfile::tempdir().unwrap();
    let (pa, pb) = (t.path().join("a"), t.path().join("b"));
    std::fs::create_dir_all(&pa).unwrap();
    std::fs::create_dir_all(&pb).unwrap();
    let (ra, rb) = (local_root(&pa), local_root(&pb));
    let copy = job_for(&rb, FsOpKind::Copy, &[&pa.join("d")], &pb, FsConflict::Copy);
    let del = Step::new(
        ra,
        FsOpReq {
            op: FsOpKind::Delete,
            src: vec![pa.join("d").to_string_lossy().into_owned()],
            dst: String::new(),
            conflict: FsConflict::Fail,
            root: pa.to_string_lossy().into_owned(),
            allow_src: vec![],
            permanent: false,
            keep_going: false,
        },
    );
    let skipped = vec!["d/lnk".to_string()];
    // con omitidos y un borrado pendiente: se conserva el origen
    assert!(keep_origin(&skipped, std::slice::from_ref(&del)));
    // sin omitidos, o sin borrados pendientes (copiar), sigue como antes
    assert!(!keep_origin(&[], std::slice::from_ref(&del)));
    assert!(!keep_origin(&skipped, &copy.steps));
    assert!(!keep_origin(&skipped, &[]));
}

// ---- story 77: lotes (planes, agrupación, errores parciales)

/// Planifica con raíces WSL (rutas POSIX, válidas en estas pruebas de Linux) y ejecuta con el motor local: cada paso pasa
/// a una raíz `Local` con el mismo `req`.
fn as_local(mut j: Job) -> Job {
    for s in &mut j.steps {
        s.root = Root::Local {
            path: s.req.root.clone(),
        };
    }
    j
}

fn rels<'a>(v: &'a [&'a str]) -> Vec<&'a str> {
    v.to_vec()
}

#[test]
fn s77_ancestro_y_descendientes_solo_operan_sobre_la_carpeta() {
    let a = wsl("/home/u/a");
    let d = plan_delete_many(&a, &["c", "c/h1", "c/sub/h2", "otro.txt", "c"]);
    assert_eq!(d.steps.len(), 1);
    assert_eq!(
        d.steps[0].req.src,
        vec!["/home/u/a/c".to_string(), "/home/u/a/otro.txt".to_string()]
    );
    assert_eq!(d.deletes, d.steps[0].req.src);
    assert_eq!(d.item_count(), 2);
    assert!(d.steps[0].req.keep_going);
    let m = plan_drop_many(&a, &["c", "c/h1", "x.txt"], "dst", false)
        .unwrap()
        .unwrap();
    assert_eq!(
        m.steps[0].req.src,
        vec!["/home/u/a/c".to_string(), "/home/u/a/x.txt".to_string()]
    );
    assert_eq!(m.moves.len(), 2);
    // `cc` no es descendiente de `c`
    assert_eq!(plan_delete_many(&a, &["c", "cc"]).steps[0].req.src.len(), 2);
    // con uno solo no cambia el comportamiento (sin keep_going)
    assert!(!plan_delete(&a, "x").steps[0].req.keep_going);
    assert!(
        !plan_drop(&a, "x", "y", false).unwrap().unwrap().steps[0]
            .req
            .keep_going
    );
}

#[test]
fn s77_plan_drop_many_valida_el_destino_del_lote_entero() {
    let a = wsl("/home/u/a");
    // destino = uno de los elementos / descendiente de una carpeta del lote: rechazo de TODO el lote
    assert!(plan_drop_many(&a, &["f.txt", "d"], "d", false).is_err());
    assert!(plan_drop_many(&a, &["f.txt", "d"], "d/sub", false).is_err());
    assert!(plan_drop_many(&a, &["f.txt", "d"], "d/sub", true).is_err());
    assert!(plan_drop_many(&a, &["f.txt", "d"], "d", true).is_err());
    // carpeta que ya contiene todos: nada que hacer (mover); copiar sí duplica
    assert_eq!(
        plan_drop_many(&a, &["x/a", "x/b"], "x", false).unwrap(),
        None
    );
    assert!(plan_drop_many(&a, &["x/a", "x/b"], "x", true)
        .unwrap()
        .is_some());
    // al mover se omiten los que ya están en el destino
    let j = plan_drop_many(&a, &["x/a", "y/b"], "x", false)
        .unwrap()
        .unwrap();
    assert_eq!(j.steps[0].req.src, vec!["/home/u/a/y/b".to_string()]);
    assert_eq!(
        j.moves,
        vec![("/home/u/a/y/b".to_string(), "/home/u/a/x/b".to_string())]
    );
    assert!(!j.steps[0].req.keep_going, "queda un solo elemento");
    // lista vacía
    assert_eq!(plan_drop_many(&a, &rels(&[]), "x", false).unwrap(), None);
}

#[test]
fn s77_plan_paste_agrupa_en_un_unico_fsopreq() {
    let a = wsl("/home/u/a");
    let items: Vec<ClipItem> = (1..=5)
        .map(|i| item(&a, &format!("/home/u/a/s/f{i}")))
        .collect();
    // copiar 5 -> un paso con 5 orígenes
    let j = plan_paste(&a, "d", &clip(items.clone(), false)).unwrap();
    assert_eq!(j.steps.len(), 1);
    assert_eq!(j.steps[0].req.src.len(), 5);
    assert!(j.steps[0].req.keep_going && !j.steps[0].after_copy);
    assert_eq!(j.item_count(), 5);
    // cortar en el mismo proyecto -> un Move
    let j = plan_paste(&a, "d", &clip(items.clone(), true)).unwrap();
    assert_eq!(
        (
            j.steps.len(),
            j.steps[0].req.op,
            j.steps[0].req.src.len(),
            j.moves.len()
        ),
        (1, FsOpKind::Move, 5, 5)
    );
    // el hijo de un elemento del portapapeles se ignora
    let con_hijo = vec![
        item(&a, "/home/u/a/s"),
        item(&a, "/home/u/a/s/f1"),
        item(&a, "/home/u/a/t.txt"),
    ];
    let j = plan_paste(&a, "d", &clip(con_hijo, false)).unwrap();
    assert_eq!(
        j.steps[0].req.src,
        vec!["/home/u/a/s".to_string(), "/home/u/a/t.txt".to_string()]
    );
    // un solo elemento: sin keep_going
    assert!(
        !plan_paste(&a, "d", &clip(vec![items[0].clone()], false))
            .unwrap()
            .steps[0]
            .req
            .keep_going
    );
}

#[test]
fn s77_cortar_5_entre_wsl_y_windows_es_una_copia_y_un_borrado_after_copy() {
    let (a, w) = (wsl("/home/u/a"), win(r"C:\p"));
    let items: Vec<ClipItem> = (1..=5)
        .map(|i| item(&a, &format!("/home/u/a/f{i}")))
        .collect();
    let j = plan_paste(&w, "", &clip(items, true)).unwrap();
    assert_eq!(j.steps.len(), 2);
    assert_eq!(
        (
            j.steps[0].req.op,
            j.steps[0].req.src.len(),
            j.steps[0].after_copy
        ),
        (FsOpKind::Copy, 5, false)
    );
    assert_eq!(
        (
            j.steps[1].req.op,
            j.steps[1].req.src.len(),
            j.steps[1].after_copy
        ),
        (FsOpKind::Delete, 5, true)
    );
    assert_eq!(
        j.steps[1].req.src, j.steps[0].req.src,
        "mismo orden: el borrado se corresponde con la copia"
    );
    assert_eq!(j.deletes.len(), 5);
    assert_eq!(j.item_count(), 5, "el borrado after_copy no cuenta");
    // Windows -> WSL, y dos carpetas de origen distintas (Explorador): una copia + un borrado por origen, intercalados
    let ext = clip_from_paths(
        &[
            r"D:\x\f.txt".into(),
            r"D:\x\g.txt".into(),
            r"E:\y\h.txt".into(),
        ],
        true,
        1,
    );
    let j = plan_paste(&a, "", &ext).unwrap();
    let ops: Vec<(FsOpKind, usize, bool)> = j
        .steps
        .iter()
        .map(|s| (s.req.op, s.req.src.len(), s.after_copy))
        .collect();
    assert_eq!(
        ops,
        vec![
            (FsOpKind::Copy, 2, false),
            (FsOpKind::Delete, 2, true),
            (FsOpKind::Copy, 1, false),
            (FsOpKind::Delete, 1, true)
        ]
    );
    assert_eq!(j.item_count(), 3);
}

#[cfg(unix)]
fn bloqueable(dir: &std::path::Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let escribe = std::fs::write(dir.join(".probe"), b"").is_ok();
    let _ = std::fs::remove_file(dir.join(".probe"));
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    !escribe
}
#[cfg(unix)]
fn set_mode(p: &std::path::Path, m: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
}

#[test]
fn s77_mover_lote_con_un_bloqueado_informa_4_de_5() {
    #[cfg(unix)]
    {
        let t = tempfile::Builder::new()
            .prefix("agm-d77-")
            .tempdir()
            .unwrap();
        let p = t.path().join("p");
        for n in ["f1", "f3", "f4", "f5"] {
            w(&p.join(n), n.as_bytes());
        }
        w(&p.join("lock/x"), b"x");
        std::fs::create_dir_all(p.join("d")).unwrap();
        if !bloqueable(&p.join("lock")) {
            return;
        }
        let root = wsl(&p.to_string_lossy());
        let job = plan_drop_many(&root, &["f1", "lock/x", "f3", "f4", "f5"], "d", false)
            .unwrap()
            .unwrap();
        let job = as_local(job);
        let mut viejo = job.clone();
        viejo.steps[0].req.keep_going = false;
        set_mode(&p.join("lock"), 0o555);
        let r = run_job(&pool(), &job, &AtomicBool::new(false), &mut |_, _| {});
        set_mode(&p.join("lock"), 0o755);
        assert_eq!((r.total, r.completed, r.failures.len()), (5, 4, 1), "{r:?}");
        assert!(r.partial() && !r.ok() && r.error.as_ref().unwrap().code == PARTIAL);
        let s = r.summary.clone().unwrap();
        assert!(s.starts_with("4 de 5 completados; fallaron: x — "), "{s}");
        assert!(r.failures[0].src.ends_with("/lock/x"));
        for n in ["f1", "f3", "f4", "f5"] {
            assert_eq!(std::fs::read(p.join("d").join(n)).unwrap(), n.as_bytes());
        }
        assert!(p.join("lock/x").exists());
        // helper antiguo (sin keep_going): se detiene en el primer error y degrada a «K de N» con `items`
        for n in ["f1", "f3", "f4", "f5"] {
            std::fs::rename(p.join("d").join(n), p.join(n)).unwrap();
        }
        set_mode(&p.join("lock"), 0o555);
        let r = run_job(&pool(), &viejo, &AtomicBool::new(false), &mut |_, _| {});
        set_mode(&p.join("lock"), 0o755);
        assert!(r.failures.is_empty() && r.error.is_some());
        assert_eq!((r.completed, r.total), (1, 5));
        let s = r.summary.unwrap();
        assert!(s.starts_with("1 de 5 completados; se detuvo: "), "{s}");
    }
}

#[test]
fn s77_informe_con_mas_de_3_fallos_manda_el_resto_al_log() {
    let mut out = JobResult {
        total: 9,
        completed: 4,
        ..Default::default()
    };
    out.failures = (1..=5)
        .map(|i| FsFailure {
            src: format!("/p/n{i}"),
            code: "perm".into(),
            message: format!("m{i}"),
        })
        .collect();
    summarize(&mut out);
    let s = out.summary.unwrap();
    assert_eq!(
        s,
        "4 de 9 completados; fallaron: n1 — m1, n2 — m2, n3 — m3 y 2 más (ver el registro)"
    );
    assert_eq!(
        out.log_extra,
        vec!["n4 — m4".to_string(), "n5 — m5".to_string()]
    );
    // un solo elemento: sin informe de lote
    let mut one = JobResult {
        total: 1,
        error: Some(FsError {
            code: "perm".into(),
            message: "x".into(),
            conflicts: vec![],
        }),
        ..Default::default()
    };
    summarize(&mut one);
    assert!(one.summary.is_none());
}

#[test]
fn s77_conflicto_unico_por_lote_y_reemplazo() {
    let t = tempfile::Builder::new()
        .prefix("agm-d77-")
        .tempdir()
        .unwrap();
    let p = t.path().join("p");
    for n in ["a", "b", "c"] {
        w(&p.join("s").join(n), format!("nuevo-{n}").as_bytes());
    }
    w(&p.join("d/a"), b"viejo-a");
    w(&p.join("d/c"), b"viejo-c");
    let root = wsl(&p.to_string_lossy());
    let job = as_local(
        plan_drop_many(&root, &["s/a", "s/b", "s/c"], "d", false)
            .unwrap()
            .unwrap(),
    );
    let r = run_job(&pool(), &job, &AtomicBool::new(false), &mut |_, _| {});
    assert!(r.conflict(), "{:?}", r.error);
    assert_eq!(
        r.error.as_ref().unwrap().conflicts,
        vec!["a".to_string(), "c".to_string()],
        "una sola pregunta con todos"
    );
    assert!(r.summary.is_none(), "un conflicto no es un fallo parcial");
    assert!(
        p.join("s/b").exists() && !p.join("d/b").exists(),
        "no se tocó nada"
    );
    let r = run_job(
        &pool(),
        &job.replacing(),
        &AtomicBool::new(false),
        &mut |_, _| {},
    );
    assert!(r.ok(), "{:?}", r.error);
    assert_eq!(std::fs::read(p.join("d/a")).unwrap(), b"nuevo-a");
    assert_eq!(r.completed, 3);
}

#[test]
fn s77_mover_y_copiar_lote_idempotente_por_contenido() {
    let t = tempfile::Builder::new()
        .prefix("agm-d77-")
        .tempdir()
        .unwrap();
    let p = t.path().join("p");
    for n in ["f1.txt", "f2.txt", "f3.txt"] {
        w(&p.join("s").join(n), format!("c-{n}").as_bytes());
    }
    w(&p.join("s/carp/h.txt"), b"hijo");
    w(&p.join("s/carp/sub/i.txt"), b"nieto");
    std::fs::create_dir_all(p.join("d")).unwrap();
    let root = wsl(&p.to_string_lossy());
    let todos = ["s/f1.txt", "s/f2.txt", "s/f3.txt", "s/carp", "s/carp/h.txt"];
    let c = as_local(plan_drop_many(&root, &todos, "d", true).unwrap().unwrap());
    let r = run_job(&pool(), &c, &AtomicBool::new(false), &mut |_, _| {});
    assert!(r.ok(), "{:?}", r.error);
    assert_eq!(
        (r.completed, r.total),
        (4, 4),
        "el hijo no cuenta ni da «no existe»"
    );
    assert_eq!(std::fs::read(p.join("d/carp/sub/i.txt")).unwrap(), b"nieto");
    assert!(p.join("s/f1.txt").exists(), "copiar no toca el origen");
    std::fs::remove_dir_all(p.join("d")).unwrap();
    std::fs::create_dir_all(p.join("d")).unwrap();
    let m = as_local(plan_drop_many(&root, &todos, "d", false).unwrap().unwrap());
    let r = run_job(&pool(), &m, &AtomicBool::new(false), &mut |_, _| {});
    assert!(r.ok(), "{:?}", r.error);
    assert_eq!(std::fs::read(p.join("d/f2.txt")).unwrap(), b"c-f2.txt");
    assert_eq!(std::fs::read(p.join("d/carp/h.txt")).unwrap(), b"hijo");
    assert!(
        !p.join("s/f1.txt").exists() && !p.join("s/carp").exists(),
        "el origen queda sin lo movido"
    );
}

#[test]
fn s77_cortar_entre_proyectos_borra_solo_lo_copiado() {
    #[cfg(unix)]
    {
        let t = tempfile::Builder::new()
            .prefix("agm-d77-")
            .tempdir()
            .unwrap();
        let (pa, pb) = (t.path().join("a"), t.path().join("b"));
        for n in ["f1", "f2", "f3"] {
            w(&pa.join(n), n.as_bytes());
        }
        std::fs::create_dir_all(&pb).unwrap();
        // f2 ilegible: la copia falla para ese elemento (no es root)
        set_mode(&pa.join("f2"), 0o000);
        if std::fs::read(pa.join("f2")).is_ok() {
            set_mode(&pa.join("f2"), 0o644);
            return;
        }
        let (ra, rb) = (wsl(&pa.to_string_lossy()), wsl(&pb.to_string_lossy()));
        let it = |n: &str| ClipItem {
            root: ra.clone(),
            full: pa.join(n).to_string_lossy().into_owned(),
        };
        let mut j =
            as_local(plan_paste(&rb, "", &clip(vec![it("f1"), it("f2"), it("f3")], true)).unwrap());
        assert_eq!(j.steps.len(), 2);
        assert!(j.steps[1].after_copy);
        j.steps[0].req.allow_src = vec![pa.to_string_lossy().into_owned()];
        let r = run_job(&pool(), &j, &AtomicBool::new(false), &mut |_, _| {});
        set_mode(&pa.join("f2"), 0o644);
        assert_eq!((r.total, r.completed), (3, 2), "{r:?}");
        assert_eq!(r.failures.len(), 1);
        assert!(
            r.summary
                .as_deref()
                .unwrap()
                .starts_with("2 de 3 completados; fallaron: f2 — "),
            "{:?}",
            r.summary
        );
        assert!(pb.join("f1").exists() && pb.join("f3").exists() && !pb.join("f2").exists());
        assert!(
            !pa.join("f1").exists() && !pa.join("f3").exists(),
            "lo copiado se borra del origen"
        );
        assert!(pa.join("f2").exists(), "lo NO copiado jamás se borra");
        assert_eq!(r.removed.len(), 2);
    }
}

#[test]
fn s77_cancelar_un_lote_conserva_lo_hecho_y_lo_informa() {
    let t = tempfile::Builder::new()
        .prefix("agm-d77-")
        .tempdir()
        .unwrap();
    let p = t.path().join("p");
    w(&p.join("s/a-peq"), b"hecho");
    w(&p.join("s/b-grande"), &vec![1u8; 40_000_000]);
    w(&p.join("s/c-resto"), b"resto");
    std::fs::create_dir_all(p.join("d")).unwrap();
    let root = wsl(&p.to_string_lossy());
    let job = as_local(
        plan_drop_many(&root, &["s/a-peq", "s/b-grande", "s/c-resto"], "d", true)
            .unwrap()
            .unwrap(),
    );
    let cancel = AtomicBool::new(false);
    let r = run_job(&pool(), &job, &cancel, &mut |_, pr| {
        if pr.bytes > 1_000_000 {
            cancel.store(true, Ordering::Relaxed);
        }
    });
    assert!(r.cancelled());
    assert_eq!(std::fs::read(p.join("d/a-peq")).unwrap(), b"hecho");
    assert!(!p.join("d/c-resto").exists());
    assert_eq!((r.completed, r.total), (1, 3));
    assert!(r
        .summary
        .unwrap()
        .starts_with("Cancelado: 1 de 3 completados"));
}

#[test]
fn s77_textos_de_eliminar_un_lote() {
    let nombres: Vec<String> = (1..=7).map(|i| format!("n{i}.txt")).collect();
    let (t, b, label, def) = delete_prompt_many(&wsl("/h/p"), &nombres, false);
    assert!(
        t.contains("7 elementos") && def && label.contains("definitivamente"),
        "{t}"
    );
    assert!(
        b.contains("definitivamente")
            && b.contains("no se puede deshacer")
            && b.contains("«n5.txt»")
            && !b.contains("n6.txt")
            && b.contains("y 2 más"),
        "{b}"
    );
    let (t, b, label, def) = delete_prompt_many(&win(r"C:\p"), &nombres[..3], true);
    assert!(
        t.contains("3 elementos")
            && !def
            && label == "Eliminar"
            && b.contains("papelera")
            && b.contains("carpetas"),
        "{t} {b}"
    );
    assert!(!b.contains("más"));
    // exactamente 5: sin «y M más»
    assert!(!delete_prompt_many(&win(r"C:\p"), &nombres[..5], false)
        .1
        .contains("más"));
    // uno solo = el de siempre
    assert_eq!(
        delete_prompt_many(&win(r"C:\p"), &["x"], false),
        delete_prompt(&win(r"C:\p"), "x", false)
    );
    let (t, b, _) = norecycle_prompt_many(&nombres);
    assert!(t.contains("7") && b.contains("y 2 más"));
}

/// Story 79: `reduce_rels` (O(n·profundidad)) equivale a la comparación por pares original y escala a miles de elementos.
#[test]
fn s79_reduce_rels_equivale_a_la_comparacion_por_pares_y_escala() {
    fn naive<'a>(rels: &[&'a str]) -> Vec<&'a str> {
        let mut out: Vec<&str> = Vec::new();
        for r in rels {
            if r.is_empty() || out.contains(r) {
                continue;
            }
            out.push(r);
        }
        let all = out.clone();
        out.retain(|r| {
            !all.iter()
                .any(|o| o != r && under(&format!("/{r}"), &format!("/{o}")).is_some())
        });
        out
    }
    let names: Vec<String> = [
        "a", "a/b", "a/b/c", "a/bc", "ab", "d", "d/e", "", "a", "x/y/z", "x/y", "x", "q/r", "q/rs",
        "q/r/s",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    assert_eq!(reduce_rels(&refs), naive(&refs));
    assert_eq!(reduce_rels(&refs), vec!["a", "ab", "d", "x", "q/r", "q/rs"]);
    // miles de hermanos: antes ~0,85 s por 2 000 (O(n²)); ahora debe ser inmediato
    let many: Vec<String> = (0..20_000).map(|i| format!("dir/f{i:06}.txt")).collect();
    let mrefs: Vec<&str> = many.iter().map(String::as_str).collect();
    let t = std::time::Instant::now();
    assert_eq!(reduce_rels(&mrefs).len(), 20_000);
    assert!(
        t.elapsed().as_millis() < 500,
        "reduce_rels de 20 000 elementos tardó {:?}",
        t.elapsed()
    );
}

/// Story 92 (FR-74 AC2): un pánico dentro del trabajo se captura (el perfil release no usa `panic="abort"`).
#[test]
fn un_panico_en_el_trabajador_de_treeops_se_captura() {
    let r = guard_job(|| panic!("pánico inducido (story 92)"));
    assert_eq!(r.error.expect("error").code, FS_IO);
    assert!(guard_job(JobResult::default).error.is_none());
}

#[test]
fn aviso_de_oculto_por_ignore() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    std::fs::create_dir_all(p.join(".g\x69t").join("info")).unwrap();
    std::fs::write(
        p.join(".g\x69t").join("info").join("exclude"),
        "captura-*.png\n",
    )
    .unwrap();
    std::fs::write(p.join(".gitignore"), "dist/\n").unwrap();
    let root = win(&p.to_string_lossy());
    let t = hidden_by_ignore_notice(&root, &["captura-1.png".into()]).unwrap();
    assert!(
        t.contains("«captura-1.png»") && t.contains("`captura-*.png`") && t.contains("exclude")
    );
    assert!(hidden_by_ignore_notice(&root, &["a.png".into()]).is_none());
    let t = hidden_by_ignore_notice(&root, &["dist/x.txt".into()]).unwrap();
    assert!(t.contains("`dist/`") && t.contains("«dist»"));
    let t =
        hidden_by_ignore_notice(&root, &["captura-1.png".into(), "captura-2.png".into()]).unwrap();
    assert!(t.starts_with("Guardados 2"));
}

/// Story 114 (integración con la 119): con «Mostrar ignorados» las reglas de git no avisan; los patrones del usuario sí;
/// y el aviso por regla de git sugiere el interruptor del árbol.
#[test]
fn aviso_de_oculto_segun_ignorados_y_patrones_del_usuario() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    std::fs::create_dir_all(p.join(".g\x69t").join("info")).unwrap();
    std::fs::write(
        p.join(".g\x69t").join("info").join("exclude"),
        "captura-*.png\n",
    )
    .unwrap();
    let root = win(&p.to_string_lossy());
    let none = PatternSet::default();
    let r = ["captura-1.png".to_string()];
    let t = hidden_notice(&root, &r, true, &none).unwrap();
    assert!(t.contains("`captura-*.png`") && t.contains("Mostrar ignorados"));
    // «Mostrar ignorados» activo: la regla de git no avisa
    assert!(hidden_notice(&root, &r, false, &none).is_none());
    // un patrón del usuario avisa aunque se muestren los ignorados, y no sugiere el interruptor
    let pats = PatternSet::new(&["*.png".to_string()]);
    let t = hidden_notice(&root, &r, false, &pats).unwrap();
    assert!(
        t.contains("«captura-1.png»") && t.contains("`*.png`") && !t.contains("Mostrar ignorados")
    );
    // si nada lo oculta, nada
    assert!(hidden_notice(&root, &["a.rs".to_string()], false, &pats).is_none());
    assert!(hidden_notice(&root, &["a.rs".to_string()], true, &pats).is_none());
    // una carpeta oculta por patrón oculta lo de dentro
    let pats = PatternSet::new(&["gen".to_string()]);
    assert!(hidden_notice(&root, &["gen/x.txt".to_string()], false, &pats).is_some());
}
