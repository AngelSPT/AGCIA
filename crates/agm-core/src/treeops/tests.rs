use super::*;
use agm_proto::TreeEntry;

fn wsl(p: &str) -> Root {
    Root::Wsl { distro: "Ubuntu".into(), path: p.into() }
}
fn win(p: &str) -> Root {
    Root::Local { path: p.into() }
}
fn row(path: &str, is_dir: bool, expanded: bool) -> Row {
    let (d, n) = split_rel(path);
    Row { path: path.into(), name: n.into(), depth: if d.is_empty() { 0 } else { d.split('/').count() as u16 }, is_dir, expanded }
}

#[test]
fn teclas_solo_con_foco_en_el_arbol_y_sin_entrada_de_nombre() {
    let f = |k, c, s, a, p, tf, ed| tree_key_action(k, c, s, a, p, tf, ed);
    assert_eq!(f("c", true, false, false, false, true, false), Some(Op::Copy));
    assert_eq!(f("x", true, false, false, false, true, false), Some(Op::Cut));
    assert_eq!(f("v", true, false, false, false, true, false), Some(Op::Paste));
    assert_eq!(f("delete", false, false, false, false, true, false), Some(Op::Delete));
    assert_eq!(f("f2", false, false, false, false, true, false), Some(Op::Rename));
    assert_eq!(f("n", true, false, false, false, true, false), Some(Op::NewFile));
    // foco en el terminal o en el editor: nunca
    for k in [("c", true), ("x", true), ("v", true), ("delete", false), ("f2", false), ("n", true)] {
        assert_eq!(f(k.0, k.1, false, false, false, false, false), None, "{k:?} sin foco en el árbol");
        assert_eq!(f(k.0, k.1, false, false, false, true, true), None, "{k:?} con la entrada de nombre activa");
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
    let rows = vec![row("beta", true, false), row("Zeta", true, false), row("a.txt", false, false), row("c.txt", false, false)];
    assert_eq!(insertion_index(&rows, "", "alfa", true), 0, "carpeta antes que las demás");
    assert_eq!(insertion_index(&rows, "", "gamma", true), 1, "carpeta entre beta y Zeta");
    assert_eq!(insertion_index(&rows, "", "zzz", true), 2, "carpeta después de Zeta, antes de los archivos");
    assert_eq!(insertion_index(&rows, "", "B.txt", false), 3, "archivo entre a.txt y c.txt");
    assert_eq!(insertion_index(&rows, "", "z.txt", false), 4);
    // dentro de una carpeta expandida; si no está expandida no hay fila
    let rows = vec![row("d", true, true), row("d/x", true, false), row("d/y.txt", false, false), row("e.txt", false, false)];
    assert_eq!(insertion_index(&rows, "d", "a.txt", false), 2);
    assert_eq!(insertion_index(&rows, "d", "z.txt", false), 3, "al final de los hijos de d, antes de e.txt");
    assert_eq!(insertion_index(&rows, "d", "w", true), 1);
    let colapsada = vec![row("d", true, false), row("e.txt", false, false)];
    assert_eq!(insertion_index(&colapsada, "d", "a", false), 2);
}

#[test]
fn insercion_coincide_con_el_orden_del_listado() {
    // El orden que usa el árbol (agm_tree::order) y el índice de inserción nunca discrepan.
    let names: &[(&str, bool)] = &[("b", true), ("A", true), ("c.txt", false), ("a.txt", false), ("Z.txt", false), ("m", true)];
    let mut es: Vec<TreeEntry> = names.iter().map(|(n, d)| TreeEntry { name: n.to_string(), is_dir: *d, depth: 0 }).collect();
    agm_tree::order(&mut es);
    for (new, is_dir) in [("aa", true), ("B", false), ("zz", false), ("0", true)] {
        let rows: Vec<Row> = es.iter().map(|e| row(&e.name, e.is_dir, false)).collect();
        let i = insertion_index(&rows, "", new, is_dir);
        let mut with = es.clone();
        with.push(TreeEntry { name: new.into(), is_dir, depth: 0 });
        agm_tree::order(&mut with);
        assert_eq!(with[i].name, new, "{new}");
    }
}

#[test]
fn rutas_bajo_y_retarget() {
    assert_eq!(under("/a/b/c", "/a/b"), Some("/c".into()));
    assert_eq!(under("/a/b", "/a/b/"), Some("".into()));
    assert_eq!(under("/a/bc", "/a/b"), None);
    assert_eq!(under(r"C:\Proy\Src\x.rs", r"c:\proy\src"), Some("/x.rs".into()));
    assert_eq!(retarget("/p/a/x.txt", "/p/a", "/p/b"), Some("/p/b/x.txt".into()));
    assert_eq!(retarget("/p/a", "/p/a", "/p/b"), Some("/p/b".into()));
    assert_eq!(retarget("/p/ab/x", "/p/a", "/p/b"), None);
    assert_eq!(retarget(r"C:\p\a\x.txt", r"C:\p\a", r"C:\p\b"), Some(r"C:\p\b\x.txt".into()));
}

#[test]
fn traduccion_entre_proyectos() {
    let (w, l) = (wsl("/home/u/p"), win(r"C:\Users\u\p"));
    assert_eq!(translate(&w, &wsl("/home/u/q"), "/home/u/q/a.txt").unwrap(), "/home/u/q/a.txt");
    assert!(translate(&w, &Root::Wsl { distro: "Otra".into(), path: "/x".into() }, "/x/a").is_err());
    assert_eq!(translate(&w, &l, r"C:\Users\u\p\a b.txt").unwrap(), "/mnt/c/Users/u/p/a b.txt");
    assert_eq!(translate(&l, &w, "/home/u/p/ñ/a.txt").unwrap(), r"\\wsl.localhost\Ubuntu\home\u\p\ñ\a.txt");
    assert_eq!(translate(&l, &win(r"D:\x"), r"D:\x\a").unwrap(), r"D:\x\a");
    assert!(translate(&w, &win(r"\\srv\share"), r"\\srv\share\a").is_err());
}

fn clip(items: Vec<ClipItem>, cut: bool) -> FileClip {
    FileClip { items, cut, seq: 1, rejected: vec![] }
}
fn item(root: &Root, full: &str) -> ClipItem {
    ClipItem { root: root.clone(), full: full.into() }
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
    assert_eq!((j.steps[0].req.op, j.steps[0].req.conflict), (FsOpKind::Move, FsConflict::Fail));
    assert_eq!(j.moves, vec![("/home/u/a/x.txt".to_string(), "/home/u/a/d/x.txt".to_string())]);
    let r = j.replacing();
    assert_eq!(r.steps[0].req.conflict, FsConflict::Replace);
    assert_eq!(j.steps[0].req.conflict, FsConflict::Fail, "el original no cambia");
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
    assert_eq!((j.steps[0].root.clone(), j.steps[0].req.op), (wsl("/mnt/c/p"), FsOpKind::Copy));
    assert_eq!(j.steps[0].req.src, vec!["/home/u/a/ñ.txt".to_string()]);
    assert_eq!(j.steps[0].req.dst, "/mnt/c/p");
    assert_eq!(j.steps[0].req.root, "/mnt/c/p");
    assert_eq!(j.steps[0].req.allow_src, vec!["/home/u/a".to_string()]);
    assert_eq!((j.steps[1].root.clone(), j.steps[1].req.op), (a.clone(), FsOpKind::Delete));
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
    assert_eq!((j.steps[0].req.op, j.steps[0].req.conflict, j.kind), (FsOpKind::Move, FsConflict::Fail, JobKind::Move));
    assert_eq!(j.steps[0].req.src, vec!["/home/u/a/x/f.txt".to_string()]);
    assert_eq!(j.steps[0].req.dst, "/home/u/a/y");
    let c = plan_drop(&a, "x/f.txt", "y", true).unwrap().unwrap();
    assert_eq!((c.steps[0].req.op, c.steps[0].req.conflict), (FsOpKind::Copy, FsConflict::Copy));
    assert_eq!(plan_drop(&a, "x/f.txt", "x", false).unwrap(), None, "soltar donde ya está");
    assert_eq!(j.moves, vec![("/home/u/a/x/f.txt".to_string(), "/home/u/a/y/f.txt".to_string())]);
    assert!(plan_drop(&a, "x", "x/y", false).is_err());
    assert!(plan_drop(&a, "x", "x", true).is_err());
    assert!(plan_drop(&a, "xy", "x", false).unwrap().is_some(), "xy no es descendiente de x");
    // a la raíz
    assert_eq!(plan_drop(&a, "x/f.txt", "", false).unwrap().unwrap().steps[0].req.dst, "/home/u/a");
}

#[test]
fn eliminar_renombrar_y_crear() {
    let (a, w) = (wsl("/home/u/a"), win(r"C:\p"));
    let d = plan_delete(&w, "s/x.txt");
    assert_eq!((d.steps[0].req.op, d.steps[0].req.src.clone(), d.steps[0].req.permanent), (FsOpKind::Delete, vec![r"C:\p\s\x.txt".to_string()], false));
    assert!(d.permanent().steps[0].req.permanent);
    assert_eq!(d.deletes, vec![r"C:\p\s\x.txt".to_string()]);
    let r = plan_rename(&a, "s/x.txt", "y.txt");
    assert_eq!((r.steps[0].req.op, r.steps[0].req.dst.as_str(), r.target_dir.as_str()), (FsOpKind::Rename, "y.txt", "s"));
    assert_eq!(r.moves, vec![("/home/u/a/s/x.txt".to_string(), "/home/u/a/s/y.txt".to_string())]);
    let c = plan_create(&a, "s", "n.txt", false);
    assert_eq!((c.steps[0].req.op, c.steps[0].req.dst.as_str()), (FsOpKind::Touch, "/home/u/a/s/n.txt"));
    let c = plan_create(&a, "", "carp", true);
    assert_eq!((c.steps[0].req.op, c.steps[0].req.dst.as_str()), (FsOpKind::Mkdir, "/home/u/a/carp"));
}

#[test]
fn textos_de_eliminar_distinguen_definitivo_de_papelera() {
    let (t, b, label, definitivo) = delete_prompt(&wsl("/h/p"), "x.txt", false);
    assert!(definitivo && b.contains("definitivamente") && b.contains("no se puede deshacer") && label.contains("definitivamente"), "{t} {b}");
    let (_t, b, label, definitivo) = delete_prompt(&win(r"C:\p"), "x.txt", false);
    assert!(!definitivo && b.contains("papelera") && !b.contains("definitivamente") && label == "Eliminar");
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
    Root::Local { path: t.to_string_lossy().into_owned() }
}
fn pool() -> Arc<HelperPool> {
    HelperPool::wsl()
}
fn w(p: &std::path::Path, d: &[u8]) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, d).unwrap();
}

fn job_for(root: &Root, op: FsOpKind, src: &[&std::path::Path], dst: &std::path::Path, conflict: FsConflict) -> Job {
    let s = |p: &std::path::Path| p.to_string_lossy().into_owned();
    Job { kind: JobKind::Paste, label: "x".into(), target_dir: String::new(), moves: vec![], deletes: vec![], steps: vec![Step { root: root.clone(), req: FsOpReq { op, src: src.iter().map(|p| s(p)).collect(), dst: s(dst), conflict, root: root.path().into(), allow_src: vec![], permanent: false } }] }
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
    let mv = job_for(&root, FsOpKind::Move, &[&p.join("a/x.txt")], &p.join("d"), FsConflict::Fail);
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
    let cp = job_for(&root, FsOpKind::Copy, &[&p.join("a/x.txt")], &p.join("d"), FsConflict::Copy);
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
    let mut j = job_for(&rb, FsOpKind::Copy, &[&pa.join("noexiste.txt")], &pb, FsConflict::Copy);
    j.steps.push(Step { root: ra.clone(), req: FsOpReq { op: FsOpKind::Delete, src: vec![pa.join("x.txt").to_string_lossy().into_owned()], dst: String::new(), conflict: FsConflict::Fail, root: pa.to_string_lossy().into_owned(), allow_src: vec![], permanent: false } });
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
    j.steps.push(Step { root: ra, req: FsOpReq { op: FsOpKind::Delete, src: vec![pa.join("d").to_string_lossy().into_owned()], dst: String::new(), conflict: FsConflict::Fail, root: pa.to_string_lossy().into_owned(), allow_src: vec![], permanent: false } });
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
    let q = OpsRunner::new(pool(), tx, Arc::new(move || {
        n2.fetch_add(1, Ordering::Relaxed);
    }));
    let i1 = q.submit(job_for(&root, FsOpKind::Copy, &[&p.join("a.txt")], &p.join("d"), FsConflict::Copy));
    let i2 = q.submit(job_for(&root, FsOpKind::Copy, &[&p.join("b.txt")], &p.join("d"), FsConflict::Copy));
    let mut done = vec![];
    while done.len() < 2 {
        if let OpMsg::Done { id, result, .. } = rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap() {
            assert!(result.ok(), "{:?}", result.error);
            done.push(id);
        }
    }
    assert_eq!(done, vec![i1, i2], "FIFO");
    assert!(notified.load(Ordering::Relaxed) >= 2);
    assert!(!q.cancel(i1), "ya terminó");
    // cancelar antes de empezar: termina con `cancelled`
    let big = job_for(&root, FsOpKind::Copy, &[&p.join("a.txt")], &p.join("d"), FsConflict::Copy);
    let id = q.submit(big);
    q.cancel(id);
    loop {
        if let OpMsg::Done { id: i, result, .. } = rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap() {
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
    let paths = vec![r"C:\Users\ángel\Mis documentos\ñandú 😀.txt".to_string(), r"\\wsl.localhost\Ubuntu\home\u\a b.txt".to_string()];
    let b = hdrop_encode(&paths);
    assert_eq!(&b[..4], &20u32.to_le_bytes());
    assert_eq!(&b[16..20], &1u32.to_le_bytes(), "fWide");
    assert_eq!(&b[b.len() - 4..], &[0, 0, 0, 0], "NUL doble final");
    assert_eq!(hdrop_decode(&b).unwrap(), paths);
    assert_eq!(hdrop_decode(&hdrop_encode(&[])).unwrap(), Vec::<String>::new());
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
    let many: Vec<String> = (0..HDROP_MAX_PATHS + 1).map(|i| format!(r"C:\f{i}")).collect();
    assert!(hdrop_decode(&hdrop_encode(&many)).is_err());
}

#[test]
fn clasificacion_de_rutas_de_windows() {
    let c = classify_win_path(r"C:\Users\a\x y.txt").unwrap();
    assert_eq!((c.root.clone(), c.full.as_str()), (Root::Local { path: r"C:\Users\a".into() }, r"C:\Users\a\x y.txt"));
    assert_eq!(classify_win_path("c:/Users/a/").unwrap().full, r"c:\Users\a");
    assert_eq!(classify_win_path(r"C:\f.txt").unwrap().root, Root::Local { path: r"C:\".into() });
    assert_eq!(classify_win_path(r"\\?\C:\a\b").unwrap().full, r"C:\a\b");
    // UNC de WSL (ambos prefijos) => ruta Linux
    for p in [r"\\wsl.localhost\Ubuntu\home\u\ñ\a.txt", r"\\WSL$\Ubuntu\home\u\ñ\a.txt"] {
        let c = classify_win_path(p).unwrap();
        assert_eq!((c.root, c.full.as_str()), (Root::Wsl { distro: "Ubuntu".into(), path: "/home/u/ñ".into() }, "/home/u/ñ/a.txt"));
    }
    assert_eq!(classify_win_path(r"\\wsl.localhost\Ubuntu\etc").unwrap().root, Root::Wsl { distro: "Ubuntu".into(), path: "/".into() });
    // rechazos: unidad entera, otro UNC, relativas, `..`, NUL, vacío, distro sola
    for p in [r"C:\", r"\\servidor\share\a.txt", r"\\wsl.localhost\Ubuntu", r"\\wsl.localhost", r"rel\a.txt", r"C:\a\..\b", "C:\\a\0b", "", "/home/u/a"] {
        assert!(classify_win_path(p).is_err(), "{p:?} debía rechazarse");
    }
    let c = clip_from_paths(&[r"C:\a\x.txt".into(), r"\\srv\s\y".into()], false, 7);
    assert_eq!((c.items.len(), c.rejected.len(), c.seq), (1, 1, 7));
    assert!(plan_paste(&wsl("/home/u/a"), "", &c).is_err(), "con una ruta rechazada no se pega nada");
}

#[test]
fn rutas_de_wsl_se_publican_como_unc_y_vuelven_iguales() {
    let it = ClipItem { root: wsl("/home/u/a"), full: "/home/u/a/ñ b/x.txt".into() };
    let w = to_windows_path(&it);
    assert_eq!(w, r"\\wsl.localhost\Ubuntu\home\u\a\ñ b\x.txt");
    assert_eq!(classify_win_path(&w).unwrap().full, it.full);
    let l = ClipItem { root: win(r"C:\p"), full: r"C:\p\x.txt".into() };
    assert_eq!(to_windows_path(&l), r"C:\p\x.txt");
}

#[test]
fn pegar_lo_externo_en_windows_y_wsl() {
    let (a, w) = (wsl("/home/u/a"), win(r"C:\p"));
    // Explorador -> proyecto Windows: motor local (origen externo permitido)
    let ext = clip_from_paths(&[r"D:\x\f.txt".into()], false, 1);
    let j = plan_paste(&w, "d", &ext).unwrap();
    assert_eq!((j.steps[0].root.clone(), j.steps[0].req.src.clone(), j.steps[0].req.dst.clone()), (w.clone(), vec![r"D:\x\f.txt".to_string()], r"C:\p\d".to_string()));
    // Explorador -> proyecto WSL: por el helper con /mnt/d/…
    let j = plan_paste(&a, "d", &ext).unwrap();
    assert_eq!((j.steps[0].root.clone(), j.steps[0].req.src.clone(), j.steps[0].req.conflict), (a.clone(), vec!["/mnt/d/x/f.txt".to_string()], FsConflict::Copy));
    assert_eq!(j.steps[0].req.allow_src, vec!["/mnt/d/x".to_string()]);
    // UNC de WSL -> proyecto WSL de la misma distro: ruta Linux, copia en el helper
    let unc = clip_from_paths(&[r"\\wsl.localhost\Ubuntu\home\u\b\g.txt".into()], false, 1);
    let j = plan_paste(&a, "", &unc).unwrap();
    assert_eq!(j.steps[0].req.src, vec!["/home/u/b/g.txt".to_string()]);
    // UNC de WSL -> proyecto Windows: helper de la distro con /mnt/c
    let j = plan_paste(&w, "", &unc).unwrap();
    assert_eq!((j.steps[0].root.clone(), j.steps[0].req.dst.clone()), (wsl("/mnt/c/p"), "/mnt/c/p".to_string()));
}

#[test]
fn cortar_desde_fuera_copia_y_borra_el_origen_solo_tras_copiar() {
    let a = wsl("/home/u/a");
    let ext = clip_from_paths(&[r"D:\x\f.txt".into()], true, 1);
    let j = plan_paste(&a, "", &ext).unwrap();
    assert_eq!(j.steps.len(), 2);
    assert_eq!(j.steps[0].req.op, FsOpKind::Copy);
    assert_eq!((j.steps[1].req.op, j.steps[1].req.src.clone(), j.steps[1].req.root.clone()), (FsOpKind::Delete, vec![r"D:\x\f.txt".to_string()], r"D:\x".to_string()));
    assert_eq!(j.deletes, vec![r"D:\x\f.txt".to_string()]);
    // un elemento del propio proyecto cortado desde el portapapeles de Windows es un MOVER, no copiar+borrar
    let w = win(r"C:\p");
    let own = clip_from_paths(&[r"C:\p\s\f.txt".into()], true, 1);
    let j = plan_paste(&w, "d", &own).unwrap();
    assert_eq!((j.steps.len(), j.steps[0].req.op, j.kind), (1, FsOpKind::Move, JobKind::CutPaste));
    assert!(plan_paste(&w, "s", &own).is_err(), "ya está en esa carpeta");
    // copiarlo en su misma carpeta sí vale (genera «copia»)
    let own_copy = clip_from_paths(&[r"C:\p\s\f.txt".into()], false, 1);
    assert_eq!(plan_paste(&w, "s", &own_copy).unwrap().steps[0].req.op, FsOpKind::Copy);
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
    let del = Step { root: ra, req: FsOpReq { op: FsOpKind::Delete, src: vec![pa.join("d").to_string_lossy().into_owned()], dst: String::new(), conflict: FsConflict::Fail, root: pa.to_string_lossy().into_owned(), allow_src: vec![], permanent: false } };
    let skipped = vec!["d/lnk".to_string()];
    // con omitidos y un borrado pendiente: se conserva el origen
    assert!(keep_origin(&skipped, std::slice::from_ref(&del)));
    // sin omitidos, o sin borrados pendientes (copiar), sigue como antes
    assert!(!keep_origin(&[], std::slice::from_ref(&del)));
    assert!(!keep_origin(&skipped, &copy.steps));
    assert!(!keep_origin(&skipped, &[]));
}
