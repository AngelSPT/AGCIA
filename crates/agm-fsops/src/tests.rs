use super::*;
use std::sync::atomic::AtomicBool;
use tempfile::tempdir;

fn opts() -> Opts {
    // En Windows se prueba el motor real (reglas de nombre de Windows) pero sin papelera.
    Opts {
        windows_names: cfg!(windows),
        any_src: cfg!(windows),
        trash: false,
    }
}
fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}
fn req(op: FsOpKind, root: &Path, src: &[&Path], dst: &str, conflict: FsConflict) -> FsOpReq {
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
fn go(r: &FsOpReq) -> FsResult {
    run(r, &opts(), &AtomicBool::new(false), &mut |_| {})
}
fn ok(r: &FsOpReq) -> FsResult {
    let res = go(r);
    assert!(res.done && res.error.is_none(), "{:?}", res.error);
    res
}
fn code(r: &FsOpReq) -> String {
    go(r).error.expect("debía fallar").code
}
fn names(d: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(d)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}
fn write(p: &Path, c: &[u8]) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, c).unwrap();
}
fn tree_hash(p: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out = vec![];
    fn walk(base: &Path, p: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        let m = fs::symlink_metadata(p).unwrap();
        let rel = p.strip_prefix(base).unwrap().to_string_lossy().into_owned();
        if m.is_dir() {
            out.push((format!("{rel}/"), vec![]));
            let mut v: Vec<_> = fs::read_dir(p)
                .unwrap()
                .map(|e| e.unwrap().path())
                .collect();
            v.sort();
            for c in v {
                walk(base, &c, out);
            }
        } else if m.file_type().is_symlink() {
            out.push((
                format!("{rel}@"),
                fs::read_link(p)
                    .unwrap()
                    .to_string_lossy()
                    .as_bytes()
                    .to_vec(),
            ));
        } else {
            out.push((rel, Sha256::digest(fs::read(p).unwrap()).to_vec()));
        }
    }
    walk(p, p, &mut out);
    out
}

/// Nombres hostiles válidos en este sistema.
fn hostile() -> Vec<&'static str> {
    let mut v = vec![
        "a b",
        "it's",
        "ñandú 日本",
        "-n",
        "$(touch pwned)",
        ";x",
        "`id`",
        "a&b",
        "%TEMP%",
        "--help",
        "[x]",
    ];
    if !cfg!(windows) {
        v.extend(["com\"illas", "*.txt", "back\\slash", "a|b", "new\nline"]);
    }
    v
}

#[test]
fn copiar_archivo_y_arbol_con_contenido_identico() {
    let t = tempdir().unwrap();
    let root = t.path().join("proj");
    write(&root.join("src/a.txt"), b"hola");
    write(&root.join("src/sub/b.bin"), &vec![7u8; 1_000_000]);
    write(&root.join("src/sub/vacio"), b"");
    fs::create_dir_all(root.join("src/carpeta-vacia")).unwrap();
    fs::create_dir_all(root.join("dest")).unwrap();
    let r = ok(&req(
        FsOpKind::Copy,
        &root,
        &[&root.join("src")],
        &s(&root.join("dest")),
        FsConflict::Fail,
    ));
    assert_eq!(r.items.len(), 1);
    assert_eq!(
        tree_hash(&root.join("src")),
        tree_hash(&root.join("dest/src"))
    );
    assert!(root.join("src/a.txt").exists(), "copiar no borra el origen");
    assert_eq!(
        names(&root.join("dest/src")),
        ["a.txt", "carpeta-vacia", "sub"],
        "sin temporales residuales"
    );
    assert!(r.progress.unwrap().total >= 6);
}

#[test]
fn nombres_hostiles_se_copian_mueven_y_borran_tal_cual() {
    let t = tempdir().unwrap();
    let root = t.path().join("proj");
    fs::create_dir_all(root.join("d")).unwrap();
    for n in hostile() {
        write(&root.join(n), n.as_bytes());
    }
    let ns = hostile();
    let paths: Vec<PathBuf> = ns.iter().map(|n| root.join(n)).collect();
    let refs: Vec<&Path> = paths.iter().map(|p| p.as_path()).collect();
    ok(&req(
        FsOpKind::Copy,
        &root,
        &refs,
        &s(&root.join("d")),
        FsConflict::Fail,
    ));
    for n in &ns {
        assert_eq!(
            fs::read(root.join("d").join(n)).unwrap(),
            n.as_bytes(),
            "{n}"
        );
    }
    assert!(
        !root.join("pwned").exists() && !root.join("d/pwned").exists(),
        "nada se interpreta como shell"
    );
    // mover desde d a e
    fs::create_dir_all(root.join("e")).unwrap();
    let moved: Vec<PathBuf> = ns.iter().map(|n| root.join("d").join(n)).collect();
    let refs: Vec<&Path> = moved.iter().map(|p| p.as_path()).collect();
    ok(&req(
        FsOpKind::Move,
        &root,
        &refs,
        &s(&root.join("e")),
        FsConflict::Fail,
    ));
    assert_eq!(names(&root.join("d")).len(), 0);
    assert_eq!(names(&root.join("e")).len(), ns.len());
    // borrar
    let del: Vec<PathBuf> = ns.iter().map(|n| root.join("e").join(n)).collect();
    let refs: Vec<&Path> = del.iter().map(|p| p.as_path()).collect();
    ok(&req(FsOpKind::Delete, &root, &refs, "", FsConflict::Fail));
    assert_eq!(names(&root.join("e")).len(), 0);
    // renombrar a un nombre hostil
    write(&root.join("x"), b"1");
    ok(&req(
        FsOpKind::Rename,
        &root,
        &[&root.join("x")],
        "-rf $(id) ñ",
        FsConflict::Fail,
    ));
    assert!(root.join("-rf $(id) ñ").exists());
}

#[test]
fn pegar_en_la_misma_carpeta_crea_copia_copia2() {
    let t = tempdir().unwrap();
    let root = t.path().join("p");
    write(&root.join("x.txt"), b"1");
    write(&root.join(".bashrc"), b"2");
    write(&root.join("a.tar.gz"), b"3");
    fs::create_dir_all(root.join("dir")).unwrap();
    let d = s(&root);
    for _ in 0..3 {
        ok(&req(
            FsOpKind::Copy,
            &root,
            &[
                &root.join("x.txt"),
                &root.join(".bashrc"),
                &root.join("a.tar.gz"),
                &root.join("dir"),
            ],
            &d,
            FsConflict::Copy,
        ));
    }
    let n = names(&root);
    for e in [
        "x copia.txt",
        "x copia 2.txt",
        "x copia 3.txt",
        ".bashrc copia",
        ".bashrc copia 2",
        "a.tar copia.gz",
        "dir copia",
        "dir copia 3",
    ] {
        assert!(n.contains(&e.to_string()), "falta {e}: {n:?}");
    }
    assert_eq!(fs::read(root.join("x copia 2.txt")).unwrap(), b"1");
}

#[test]
fn conflicto_fail_no_modifica_nada_y_lista_nombres() {
    let t = tempdir().unwrap();
    let root = t.path().join("p");
    write(&root.join("a/x"), b"A");
    write(&root.join("a/y"), b"Y");
    write(&root.join("b/x"), b"B");
    for op in [FsOpKind::Copy, FsOpKind::Move] {
        let r = go(&req(
            op,
            &root,
            &[&root.join("a/y"), &root.join("a/x")],
            &s(&root.join("b")),
            FsConflict::Fail,
        ));
        let e = r.error.unwrap();
        assert_eq!(e.code, FS_CONFLICT);
        assert_eq!(e.conflicts, ["x"]);
        assert!(r.items.is_empty());
        assert_eq!(
            names(&root.join("b")),
            ["x"],
            "nada se creó, ni siquiera `y`"
        );
        assert_eq!(fs::read(root.join("b/x")).unwrap(), b"B");
        assert!(root.join("a/y").exists() && root.join("a/x").exists());
    }
}

#[test]
fn mover_sobre_existente_con_replace_sustituye_y_sin_residuos() {
    let t = tempdir().unwrap();
    let root = t.path().join("p");
    write(&root.join("a/x"), b"A");
    write(&root.join("b/x/dentro"), b"viejo");
    ok(&req(
        FsOpKind::Move,
        &root,
        &[&root.join("a/x")],
        &s(&root.join("b")),
        FsConflict::Replace,
    ));
    assert_eq!(fs::read(root.join("b/x")).unwrap(), b"A");
    assert!(!root.join("a/x").exists());
    assert_eq!(
        names(&root.join("b")),
        ["x"],
        "el destino apartado se borró"
    );
}

#[test]
fn mover_carpeta_en_el_mismo_fs_conserva_contenido() {
    let t = tempdir().unwrap();
    let root = t.path().join("p");
    write(&root.join("a/d/f"), b"1");
    fs::create_dir_all(root.join("b")).unwrap();
    let h = tree_hash(&root.join("a/d"));
    ok(&req(
        FsOpKind::Move,
        &root,
        &[&root.join("a/d")],
        &s(&root.join("b")),
        FsConflict::Fail,
    ));
    assert_eq!(tree_hash(&root.join("b/d")), h);
    assert!(!root.join("a/d").exists());
}

#[test]
fn carpeta_en_si_misma_o_descendiente_y_origen_igual_destino() {
    let t = tempdir().unwrap();
    let root = t.path().join("p");
    write(&root.join("a/b/f"), b"1");
    for op in [FsOpKind::Copy, FsOpKind::Move] {
        assert_eq!(
            code(&req(
                op,
                &root,
                &[&root.join("a")],
                &s(&root.join("a")),
                FsConflict::Copy
            )),
            FS_INSIDE
        );
        assert_eq!(
            code(&req(
                op,
                &root,
                &[&root.join("a")],
                &s(&root.join("a/b")),
                FsConflict::Copy
            )),
            FS_INSIDE
        );
    }
    assert_eq!(
        code(&req(
            FsOpKind::Move,
            &root,
            &[&root.join("a/b")],
            &s(&root.join("a")),
            FsConflict::Fail
        )),
        FS_SAME
    );
    assert_eq!(
        code(&req(
            FsOpKind::Move,
            &root,
            &[&root.join("a/b")],
            &s(&root.join("a")),
            FsConflict::Replace
        )),
        FS_SAME
    );
    assert_eq!(
        code(&req(
            FsOpKind::Copy,
            &root,
            &[&root.join("a/b")],
            &s(&root.join("a")),
            FsConflict::Replace
        )),
        FS_SAME
    );
    // la propia raíz como origen: en el helper es un origen externo (outside); en Windows local, carpeta dentro de sí misma
    let c = code(&req(
        FsOpKind::Copy,
        &root,
        &[&root],
        &s(&root.join("a")),
        FsConflict::Copy,
    ));
    assert!(c == FS_INSIDE || c == FS_OUTSIDE, "{c}");
    assert!(root.join("a/b/f").exists());
    assert_eq!(names(&root.join("a")), ["b"]);
}

#[test]
fn replace_que_destruiria_el_origen_se_rechaza() {
    let t = tempdir().unwrap();
    let root = t.path().join("p");
    write(&root.join("n/n/f"), b"1");
    // copiar /p/n/n a /p con Replace sustituiría /p/n, que contiene al origen
    assert_eq!(
        code(&req(
            FsOpKind::Copy,
            &root,
            &[&root.join("n/n")],
            &s(&root),
            FsConflict::Replace
        )),
        FS_INSIDE
    );
    assert_eq!(
        code(&req(
            FsOpKind::Move,
            &root,
            &[&root.join("n/n")],
            &s(&root),
            FsConflict::Replace
        )),
        FS_INSIDE
    );
    assert!(root.join("n/n/f").exists());
}

#[test]
fn rutas_con_punto_punto_nul_o_relativas_se_rechazan() {
    let t = tempdir().unwrap();
    let root = t.path().join("p");
    fs::create_dir_all(root.join("a")).unwrap();
    write(&t.path().join("fuera"), b"secreto");
    let r = s(&root);
    let dots = format!("{r}{0}a{0}..{0}..{0}fuera", std::path::MAIN_SEPARATOR);
    for (op, src, dst) in [
        (FsOpKind::Copy, dots.clone(), s(&root.join("a"))),
        (
            FsOpKind::Copy,
            s(&root.join("a")),
            format!("{r}{0}a{0}..{0}..", std::path::MAIN_SEPARATOR),
        ),
        (FsOpKind::Move, s(&root.join("a")), dots.clone()),
        (FsOpKind::Delete, dots.clone(), String::new()),
        (FsOpKind::Delete, format!("{r}\0x"), String::new()),
        (FsOpKind::Delete, "relativa/x".into(), String::new()),
        (FsOpKind::Touch, String::new(), dots.clone()),
        (
            FsOpKind::Mkdir,
            String::new(),
            format!("{r}{0}a{0}..{0}nueva", std::path::MAIN_SEPARATOR),
        ),
        (FsOpKind::Rename, dots.clone(), "z".into()),
    ] {
        let rq = FsOpReq {
            op,
            src: if src.is_empty() { vec![] } else { vec![src] },
            dst,
            conflict: FsConflict::Fail,
            root: r.clone(),
            allow_src: vec![],
            permanent: false,
            keep_going: false,
        };
        assert_eq!(code(&rq), FS_INVALID, "{op:?}");
    }
    assert_eq!(fs::read(t.path().join("fuera")).unwrap(), b"secreto");
    assert!(!t.path().join("nueva").exists());
}

#[test]
fn destino_fuera_del_proyecto_se_rechaza() {
    let t = tempdir().unwrap();
    let root = t.path().join("p");
    write(&root.join("f"), b"1");
    fs::create_dir_all(t.path().join("otro")).unwrap();
    assert_eq!(
        code(&req(
            FsOpKind::Copy,
            &root,
            &[&root.join("f")],
            &s(&t.path().join("otro")),
            FsConflict::Copy
        )),
        FS_OUTSIDE
    );
    assert_eq!(
        code(&req(
            FsOpKind::Move,
            &root,
            &[&root.join("f")],
            &s(t.path()),
            FsConflict::Copy
        )),
        FS_OUTSIDE
    );
    assert_eq!(
        code(&req(
            FsOpKind::Touch,
            &root,
            &[],
            &s(&t.path().join("otro/x")),
            FsConflict::Fail
        )),
        FS_OUTSIDE
    );
    assert_eq!(
        code(&req(
            FsOpKind::Mkdir,
            &root,
            &[],
            &s(&t.path().join("x")),
            FsConflict::Fail
        )),
        FS_OUTSIDE
    );
    assert_eq!(names(&t.path().join("otro")).len(), 0);
}

#[test]
fn raiz_no_se_mueve_borra_ni_renombra() {
    let t = tempdir().unwrap();
    let root = t.path().join("p");
    write(&root.join("f"), b"1");
    fs::create_dir_all(root.join("d")).unwrap();
    assert_eq!(
        code(&req(
            FsOpKind::Delete,
            &root,
            &[&root],
            "",
            FsConflict::Fail
        )),
        FS_OUTSIDE
    );
    assert_eq!(
        code(&req(
            FsOpKind::Move,
            &root,
            &[&root],
            &s(&root.join("d")),
            FsConflict::Copy
        )),
        FS_OUTSIDE
    );
    assert_eq!(
        code(&req(
            FsOpKind::Rename,
            &root,
            &[&root],
            "q",
            FsConflict::Fail
        )),
        FS_OUTSIDE
    );
    assert!(root.join("f").exists());
}

#[cfg(unix)]
mod enlaces {
    use super::*;
    use std::os::unix::fs::symlink;

    fn arbol_de_ataque() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let t = tempdir().unwrap();
        let root = t.path().join("p");
        let fuera = t.path().join("fuera");
        write(&fuera.join("secreto"), b"s");
        fs::create_dir_all(&root).unwrap();
        symlink(&fuera, root.join("salida")).unwrap(); // carpeta -> fuera
        symlink(fuera.join("secreto"), root.join("lnk-file")).unwrap(); // archivo -> fuera
        write(&root.join("ok"), b"ok");
        fs::create_dir_all(root.join("sub")).unwrap();
        (t, root, fuera)
    }

    #[test]
    fn destino_a_traves_de_enlace_hacia_fuera_se_rechaza() {
        let (_t, root, fuera) = arbol_de_ataque();
        assert_eq!(
            code(&req(
                FsOpKind::Copy,
                &root,
                &[&root.join("ok")],
                &s(&root.join("salida")),
                FsConflict::Copy
            )),
            FS_OUTSIDE
        );
        assert_eq!(
            code(&req(
                FsOpKind::Move,
                &root,
                &[&root.join("ok")],
                &s(&root.join("salida")),
                FsConflict::Copy
            )),
            FS_OUTSIDE
        );
        assert_eq!(
            code(&req(
                FsOpKind::Touch,
                &root,
                &[],
                &s(&root.join("salida/nuevo")),
                FsConflict::Fail
            )),
            FS_OUTSIDE
        );
        assert_eq!(
            code(&req(
                FsOpKind::Mkdir,
                &root,
                &[],
                &s(&root.join("salida/nuevo")),
                FsConflict::Fail
            )),
            FS_OUTSIDE
        );
        assert_eq!(names(&fuera), ["secreto"]);
    }

    #[test]
    fn origen_a_traves_de_enlace_hacia_fuera_no_se_borra_ni_mueve_ni_renombra() {
        let (_t, root, fuera) = arbol_de_ataque();
        assert_eq!(
            code(&req(
                FsOpKind::Delete,
                &root,
                &[&root.join("salida/secreto")],
                "",
                FsConflict::Fail
            )),
            FS_OUTSIDE
        );
        assert_eq!(
            code(&req(
                FsOpKind::Move,
                &root,
                &[&root.join("salida/secreto")],
                &s(&root.join("sub")),
                FsConflict::Copy
            )),
            FS_OUTSIDE
        );
        assert_eq!(
            code(&req(
                FsOpKind::Rename,
                &root,
                &[&root.join("salida/secreto")],
                "z",
                FsConflict::Fail
            )),
            FS_OUTSIDE
        );
        // copiar desde allí (origen externo) sin permiso: rechazado; el helper solo admite /mnt/<unidad> y allow_src
        assert_eq!(
            code(&req(
                FsOpKind::Copy,
                &root,
                &[&root.join("salida/secreto")],
                &s(&root.join("sub")),
                FsConflict::Copy
            )),
            FS_OUTSIDE
        );
        assert_eq!(fs::read(fuera.join("secreto")).unwrap(), b"s");
    }

    #[test]
    fn borrar_o_mover_un_enlace_no_toca_su_destino() {
        let (_t, root, fuera) = arbol_de_ataque();
        ok(&req(
            FsOpKind::Delete,
            &root,
            &[&root.join("salida"), &root.join("lnk-file")],
            "",
            FsConflict::Fail,
        ));
        assert!(fs::symlink_metadata(root.join("salida")).is_err());
        assert_eq!(
            fs::read(fuera.join("secreto")).unwrap(),
            b"s",
            "el contenido fuera del proyecto sigue intacto"
        );
        // mover un enlace = mover el enlace
        symlink(&fuera, root.join("l2")).unwrap();
        ok(&req(
            FsOpKind::Move,
            &root,
            &[&root.join("l2")],
            &s(&root.join("sub")),
            FsConflict::Fail,
        ));
        assert!(fs::symlink_metadata(root.join("sub/l2"))
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(fs::read(fuera.join("secreto")).unwrap(), b"s");
    }

    #[test]
    fn copiar_carpeta_con_enlaces_copia_enlaces_y_no_hace_bucle() {
        let (_t, root, fuera) = arbol_de_ataque();
        write(&root.join("d/f"), b"1");
        symlink("..", root.join("d/arriba")).unwrap(); // circular
        symlink(".", root.join("d/aqui")).unwrap();
        symlink(&fuera, root.join("d/fuera")).unwrap();
        symlink("no-existe", root.join("d/colgante")).unwrap();
        ok(&req(
            FsOpKind::Copy,
            &root,
            &[&root.join("d")],
            &s(&root.join("sub")),
            FsConflict::Fail,
        ));
        assert_eq!(tree_hash(&root.join("d")), tree_hash(&root.join("sub/d")));
        assert!(fs::symlink_metadata(root.join("sub/d/fuera"))
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(
            names(&fuera),
            ["secreto"],
            "no se copió ni escribió a través del enlace"
        );
    }

    #[test]
    fn destino_existente_que_es_un_enlace_no_se_sigue() {
        let (_t, root, fuera) = arbol_de_ataque();
        // `salida` (enlace a carpeta fuera) existe como nombre de destino: copy+Copy lo trata como existente
        write(&root.join("sub/salida"), b"x");
        ok(&req(
            FsOpKind::Copy,
            &root,
            &[&root.join("sub/salida")],
            &s(&root),
            FsConflict::Copy,
        ));
        assert!(root.join("salida copia").is_file());
        // con Replace se sustituye el ENLACE, no la carpeta de fuera
        ok(&req(
            FsOpKind::Copy,
            &root,
            &[&root.join("sub/salida")],
            &s(&root),
            FsConflict::Replace,
        ));
        assert!(root.join("salida").is_file());
        assert_eq!(fs::read(fuera.join("secreto")).unwrap(), b"s");
    }

    #[test]
    fn origen_externo_solo_con_allow_src_o_mnt() {
        let t = tempdir().unwrap();
        let root = t.path().join("p");
        let otro = t.path().join("otro");
        fs::create_dir_all(&root).unwrap();
        write(&otro.join("f"), b"ext");
        let mut rq = req(
            FsOpKind::Copy,
            &root,
            &[&otro.join("f")],
            &s(&root),
            FsConflict::Fail,
        );
        assert_eq!(code(&rq), FS_OUTSIDE);
        rq.allow_src = vec![s(&otro)];
        ok(&rq);
        assert_eq!(fs::read(root.join("f")).unwrap(), b"ext");
        assert!(otro.join("f").exists());
        // mover/borrar/renombrar un origen externo nunca, aunque esté en allow_src
        let mut rq = req(
            FsOpKind::Move,
            &root,
            &[&otro.join("f")],
            &s(&root),
            FsConflict::Copy,
        );
        rq.allow_src = vec![s(&otro)];
        assert_eq!(code(&rq), FS_OUTSIDE);
        let mut rq = req(
            FsOpKind::Delete,
            &root,
            &[&otro.join("f")],
            "",
            FsConflict::Fail,
        );
        rq.allow_src = vec![s(&otro)];
        assert_eq!(code(&rq), FS_OUTSIDE);
        assert!(otro.join("f").exists());
        assert!(
            under_mnt_drive(Path::new("/mnt/c/Users/x")) && under_mnt_drive(Path::new("/mnt/D/x"))
        );
        assert!(
            !under_mnt_drive(Path::new("/mnt/cc/x"))
                && !under_mnt_drive(Path::new("/mnt/c"))
                && !under_mnt_drive(Path::new("/mnt/wsl/x"))
                && !under_mnt_drive(Path::new("/home/mnt/c/x"))
        );
    }

    #[test]
    fn tipos_especiales_se_rechazan_antes_de_tocar_nada() {
        let (_t, root, _f) = arbol_de_ataque();
        write(&root.join("d/f"), b"1");
        let fifo = root.join("d/fifo");
        let _sock = std::os::unix::net::UnixListener::bind(&fifo).unwrap(); // un socket es un tipo especial más (sin lanzar procesos)
        let r = go(&req(
            FsOpKind::Copy,
            &root,
            &[&root.join("d")],
            &s(&root.join("sub")),
            FsConflict::Fail,
        ));
        assert_eq!(r.error.unwrap().code, FS_UNSUPPORTED);
        assert_eq!(names(&root.join("sub")).len(), 0, "no se creó nada");
    }

    #[test]
    fn mover_entre_volumenes_copia_verifica_y_borra_solo_lo_copiado() {
        let (_t, root, _f) = arbol_de_ataque();
        write(&root.join("o/f1"), b"uno");
        write(&root.join("o/s/f2"), &vec![3u8; 600_000]);
        symlink("f1", root.join("o/enl")).unwrap();
        let h = tree_hash(&root.join("o"));
        let mut items = vec![];
        let cancel = AtomicBool::new(false);
        let mut cb = |_| {};
        let mut cx = Cx {
            cancel: &cancel,
            cb: &mut cb,
            prog: FsProgress::default(),
            last: None,
            opts: opts(),
            skip_links: false,
            skipped: Vec::new(),
            keep_going: false,
            failures: Vec::new(),
        };
        cross_move(&root.join("o"), &root.join("sub/o"), &mut cx, &mut items).unwrap();
        assert_eq!(tree_hash(&root.join("sub/o")), h);
        assert!(!root.join("o").exists(), "origen borrado tras verificar");
    }

    #[test]
    fn mover_entre_volumenes_con_origen_modificado_no_borra_y_deshace() {
        let (_t, root, _f) = arbol_de_ataque();
        write(&root.join("o/f1"), b"uno");
        let cancel = AtomicBool::new(false);
        // El callback de progreso modifica el origen A MITAD de la copia (tras copiar f1).
        let src = root.join("o/f1");
        let mut touched = false;
        let mut cb = |p: FsProgress| {
            if p.bytes > 0 && !touched {
                touched = true;
                fs::write(&src, b"cambiado!").unwrap();
            }
        };
        let mut cx = Cx {
            cancel: &cancel,
            cb: &mut cb,
            prog: FsProgress::default(),
            last: None,
            opts: opts(),
            skip_links: false,
            skipped: Vec::new(),
            keep_going: false,
            failures: Vec::new(),
        };
        let mut items = vec![];
        let e = cross_move(&root.join("o"), &root.join("sub/o"), &mut cx, &mut items).unwrap_err();
        assert_eq!(e.code, FS_IO);
        assert_eq!(
            fs::read(root.join("o/f1")).unwrap(),
            b"cambiado!",
            "el origen NO se borra"
        );
        assert!(!root.join("sub/o").exists(), "la copia dudosa se deshace");
    }

    #[test]
    fn permisos_se_conservan_sin_setuid() {
        use std::os::unix::fs::PermissionsExt;
        let (_t, root, _f) = arbol_de_ataque();
        write(&root.join("x.sh"), b"#!/bin/sh");
        fs::set_permissions(root.join("x.sh"), fs::Permissions::from_mode(0o4755)).unwrap();
        ok(&req(
            FsOpKind::Copy,
            &root,
            &[&root.join("x.sh")],
            &s(&root.join("sub")),
            FsConflict::Fail,
        ));
        assert_eq!(
            fs::metadata(root.join("sub/x.sh"))
                .unwrap()
                .permissions()
                .mode()
                & 0o7777,
            0o755
        );
    }
}

#[test]
fn crear_archivo_y_carpeta_con_conflicto() {
    let t = tempdir().unwrap();
    let root = t.path().join("p");
    fs::create_dir_all(&root).unwrap();
    ok(&req(
        FsOpKind::Touch,
        &root,
        &[],
        &s(&root.join("nuevo.txt")),
        FsConflict::Fail,
    ));
    ok(&req(
        FsOpKind::Mkdir,
        &root,
        &[],
        &s(&root.join("carpeta")),
        FsConflict::Fail,
    ));
    assert_eq!(fs::read(root.join("nuevo.txt")).unwrap(), b"");
    let e = go(&req(
        FsOpKind::Touch,
        &root,
        &[],
        &s(&root.join("nuevo.txt")),
        FsConflict::Fail,
    ))
    .error
    .unwrap();
    assert_eq!(
        (e.code.as_str(), e.conflicts.as_slice()),
        (FS_CONFLICT, &["nuevo.txt".to_string()][..])
    );
    // Replace nunca destruye al crear
    assert_eq!(
        code(&req(
            FsOpKind::Touch,
            &root,
            &[],
            &s(&root.join("nuevo.txt")),
            FsConflict::Replace
        )),
        FS_CONFLICT
    );
    let r = ok(&req(
        FsOpKind::Mkdir,
        &root,
        &[],
        &s(&root.join("carpeta")),
        FsConflict::Copy,
    ));
    assert!(r.items[0].dst.ends_with("carpeta copia"));
    // el padre debe existir
    assert_eq!(
        code(&req(
            FsOpKind::Touch,
            &root,
            &[],
            &s(&root.join("no/existe/x")),
            FsConflict::Fail
        )),
        FS_NOENT
    );
}

#[test]
fn renombrar_con_validacion_y_conflicto() {
    let t = tempdir().unwrap();
    let root = t.path().join("p");
    write(&root.join("a"), b"A");
    write(&root.join("b"), b"B");
    for malo in ["", ".", "..", "x/y", "a\0b"] {
        assert_eq!(
            code(&req(
                FsOpKind::Rename,
                &root,
                &[&root.join("a")],
                malo,
                FsConflict::Fail
            )),
            FS_BADNAME,
            "{malo:?}"
        );
    }
    assert_eq!(
        code(&req(
            FsOpKind::Rename,
            &root,
            &[&root.join("a")],
            "a",
            FsConflict::Fail
        )),
        FS_SAME
    );
    assert_eq!(
        code(&req(
            FsOpKind::Rename,
            &root,
            &[&root.join("a")],
            "b",
            FsConflict::Fail
        )),
        FS_CONFLICT
    );
    ok(&req(
        FsOpKind::Rename,
        &root,
        &[&root.join("a")],
        "b",
        FsConflict::Replace,
    ));
    assert_eq!(fs::read(root.join("b")).unwrap(), b"A");
    assert_eq!(names(&root), ["b"]);
}

#[test]
fn nombres_de_windows_se_validan() {
    for ok in [
        "a",
        "a b",
        "ñ",
        "日本.txt",
        "COM10",
        "con.txt.bak2",
        ".gitignore",
        "a.b",
    ] {
        // `con.txt.bak2` empieza por CON: reservado incluso con extensión
        let esperado = !["con.txt.bak2"].contains(&ok);
        assert_eq!(valid_windows_name(ok), esperado, "{ok}");
    }
    for bad in [
        "",
        "a:b",
        "a<b",
        "a>b",
        "a\"b",
        "a/b",
        "a\\b",
        "a|b",
        "a?b",
        "a*b",
        "x.",
        "x ",
        "CON",
        "con",
        "NUL.txt",
        "Aux",
        "COM1",
        "lpt9.log",
        "a\x01b",
        &"x".repeat(256),
    ] {
        assert!(!valid_windows_name(bad), "{bad:?}");
    }
    assert!(valid_windows_name(&"x".repeat(255)));
    // el motor aplica las reglas cuando se le pide (también desde Linux)
    let t = tempdir().unwrap();
    let root = t.path().join("p");
    fs::create_dir_all(&root).unwrap();
    let win = Opts {
        windows_names: true,
        ..Default::default()
    };
    write(&root.join("x"), b"1");
    for n in ["CON", "a:b", "fin.", "q?", "nul.txt", "a\\b"] {
        let r = run(
            &req(
                FsOpKind::Rename,
                &root,
                &[&root.join("x")],
                n,
                FsConflict::Fail,
            ),
            &win,
            &AtomicBool::new(false),
            &mut |_| {},
        );
        assert_eq!(r.error.unwrap().code, FS_BADNAME, "{n}");
    }
    assert_eq!(names(&root), ["x"]);
}

#[test]
fn borrar_arbol_carpetas_y_origen_inexistente() {
    let t = tempdir().unwrap();
    let root = t.path().join("p");
    write(&root.join("d/a/b/f"), b"1");
    write(&root.join("d/a/g"), b"1");
    write(&root.join("solo"), b"1");
    let r = ok(&req(
        FsOpKind::Delete,
        &root,
        &[&root.join("d"), &root.join("d/a/g"), &root.join("solo")],
        "",
        FsConflict::Fail,
    ));
    assert_eq!(r.items.len(), 2, "el anidado se cubre con su contenedor");
    assert_eq!(names(&root).len(), 0);
    assert_eq!(
        code(&req(
            FsOpKind::Delete,
            &root,
            &[&root.join("d")],
            "",
            FsConflict::Fail
        )),
        FS_NOENT
    );
}

#[test]
fn la_papelera_no_existe_fuera_de_windows() {
    if cfg!(windows) {
        return;
    }
    let t = tempdir().unwrap();
    let root = t.path().join("p");
    write(&root.join("f"), b"1");
    let o = Opts {
        trash: true,
        ..Default::default()
    };
    let r = run(
        &req(
            FsOpKind::Delete,
            &root,
            &[&root.join("f")],
            "",
            FsConflict::Fail,
        ),
        &o,
        &AtomicBool::new(false),
        &mut |_| {},
    );
    assert_eq!(r.error.unwrap().code, FS_UNSUPPORTED);
    assert!(root.join("f").exists());
}

#[test]
fn cancelar_a_mitad_de_una_copia_grande_deja_lo_copiado_sin_truncados() {
    let t = tempdir().unwrap();
    let root = t.path().join("p");
    write(&root.join("src/a-pequeno"), b"hecho");
    write(&root.join("src/z-grande"), &vec![1u8; 40_000_000]);
    fs::create_dir_all(root.join("dest")).unwrap();
    let cancel = AtomicBool::new(false);
    let t0 = Instant::now();
    let mut cancelado_en = None;
    let r = run(
        &req(
            FsOpKind::Copy,
            &root,
            &[&root.join("src")],
            &s(&root.join("dest")),
            FsConflict::Fail,
        ),
        &opts(),
        &cancel,
        &mut |p| {
            if p.bytes > 1_000_000 && cancelado_en.is_none() {
                cancel.store(true, Ordering::Relaxed);
                cancelado_en = Some(Instant::now());
            }
        },
    );
    let e = r.error.unwrap();
    assert_eq!(e.code, FS_CANCELLED);
    assert!(
        cancelado_en.unwrap().elapsed() < Duration::from_secs(1),
        "se cancela en < 1 s"
    );
    assert!(t0.elapsed() < Duration::from_secs(20));
    assert_eq!(r.items.len(), 1, "el parcial se informa");
    assert_eq!(
        fs::read(root.join("dest/src/a-pequeno")).unwrap(),
        b"hecho",
        "lo ya copiado queda"
    );
    assert!(
        !root.join("dest/src/z-grande").exists(),
        "ningún archivo truncado"
    );
    assert_eq!(
        names(&root.join("dest/src")),
        ["a-pequeno"],
        "sin temporales"
    );
    assert!(root.join("src/z-grande").exists());
}

#[test]
fn cancelar_con_replace_restaura_el_original() {
    let t = tempdir().unwrap();
    let root = t.path().join("p");
    write(&root.join("a/x"), &vec![1u8; 20_000_000]);
    write(&root.join("b/x"), b"original");
    let cancel = AtomicBool::new(false);
    let r = run(
        &req(
            FsOpKind::Copy,
            &root,
            &[&root.join("a/x")],
            &s(&root.join("b")),
            FsConflict::Replace,
        ),
        &opts(),
        &cancel,
        &mut |p| {
            // D3 (QA 46): el primer evento llega tras el primer trozo; el progreso se limita a 1 evento/200 ms, así que en un
            // disco rápido no habría un segundo evento antes de terminar la copia.
            if p.bytes > 0 {
                cancel.store(true, Ordering::Relaxed);
            }
        },
    );
    assert_eq!(r.error.unwrap().code, FS_CANCELLED);
    assert_eq!(fs::read(root.join("b/x")).unwrap(), b"original");
    assert_eq!(names(&root.join("b")), ["x"]);
}

#[test]
fn el_progreso_no_pasa_de_5_por_segundo() {
    let t = tempdir().unwrap();
    let root = t.path().join("p");
    for i in 0..3000 {
        write(&root.join(format!("src/f{i}")), &vec![0u8; 2000]);
    }
    fs::create_dir_all(root.join("dest")).unwrap();
    let t0 = Instant::now();
    let mut n = 0u32;
    let mut stamps = vec![];
    let r = run(
        &req(
            FsOpKind::Copy,
            &root,
            &[&root.join("src")],
            &s(&root.join("dest")),
            FsConflict::Fail,
        ),
        &opts(),
        &AtomicBool::new(false),
        &mut |_| {
            n += 1;
            stamps.push(Instant::now());
        },
    );
    assert!(r.error.is_none());
    assert!(n >= 1, "emite progreso");
    for w in stamps.windows(2) {
        assert!(
            w[1].duration_since(w[0]) >= PROGRESS_EVERY - Duration::from_millis(5),
            "dos eventos separados menos de 200 ms"
        );
    }
    assert!(n as f64 <= t0.elapsed().as_secs_f64() * 5.0 + 1.0 + f64::EPSILON);
    assert_eq!(r.progress.unwrap().n, 3001);
}

#[test]
fn la_cola_es_fifo_y_cancela_en_cola_y_en_curso() {
    use std::sync::mpsc::channel;
    let t = tempdir().unwrap();
    let root = t.path().join("p");
    write(&root.join("a"), b"1");
    write(&root.join("grande"), &vec![5u8; 60_000_000]);
    fs::create_dir_all(root.join("d1")).unwrap();
    fs::create_dir_all(root.join("d2")).unwrap();
    fs::create_dir_all(root.join("d3")).unwrap();
    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    let q = Queue::new(
        opts(),
        Arc::new(move |id, r| {
            let _ = tx.lock().unwrap().send((id, r));
        }),
    );
    use std::sync::{Arc, Mutex};
    assert!(q.submit(
        1,
        req(
            FsOpKind::Copy,
            &root,
            &[&root.join("grande")],
            &s(&root.join("d1")),
            FsConflict::Fail
        )
    ));
    assert!(q.submit(
        2,
        req(
            FsOpKind::Copy,
            &root,
            &[&root.join("a")],
            &s(&root.join("d2")),
            FsConflict::Fail
        )
    ));
    assert!(q.submit(
        3,
        req(
            FsOpKind::Copy,
            &root,
            &[&root.join("a")],
            &s(&root.join("d3")),
            FsConflict::Fail
        )
    ));
    assert!(
        !q.submit(
            3,
            req(
                FsOpKind::Touch,
                &root,
                &[],
                &s(&root.join("t")),
                FsConflict::Fail
            )
        ),
        "id repetido en curso"
    );
    assert!(q.cancel(3), "cancela la que sigue en cola");
    let mut finales = vec![];
    while finales.len() < 3 {
        let (id, r) = rx.recv_timeout(Duration::from_secs(60)).unwrap();
        if r.done {
            finales.push((id, r));
        }
    }
    assert_eq!(
        finales.iter().map(|f| f.0).collect::<Vec<_>>(),
        [1, 2, 3],
        "orden FIFO"
    );
    assert!(finales[0].1.error.is_none() && finales[1].1.error.is_none());
    assert_eq!(finales[2].1.error.as_ref().unwrap().code, FS_CANCELLED);
    assert!(root.join("d2/a").exists() && !root.join("d3/a").exists());
    assert!(!q.cancel(1), "ya terminó");
    // en curso
    assert!(q.submit(
        4,
        req(
            FsOpKind::Copy,
            &root,
            &[&root.join("grande")],
            &s(&root.join("d2")),
            FsConflict::Fail
        )
    ));
    loop {
        let (id, r) = rx.recv_timeout(Duration::from_secs(60)).unwrap();
        if id == 4 && !r.done && r.progress.is_some_and(|p| p.bytes > 0) {
            q.cancel(4);
        }
        if id == 4 && r.done {
            assert_eq!(r.error.unwrap().code, FS_CANCELLED);
            break;
        }
    }
    assert_eq!(
        names(&root.join("d2")),
        ["a"],
        "sin truncados ni temporales"
    );
}

#[test]
fn mover_y_copiar_deduplican_origenes_anidados() {
    // D2 (QA 46): `[a, a/b]` mueve/copia `a` una sola vez y sin error a medias.
    for op in [FsOpKind::Move, FsOpKind::Copy] {
        let t = tempdir().unwrap();
        let root = t.path().join("p");
        write(&root.join("a/b/f"), b"x");
        write(&root.join("a/g"), b"y");
        fs::create_dir_all(root.join("d")).unwrap();
        let r = ok(&req(
            op,
            &root,
            &[&root.join("a"), &root.join("a/b")],
            &s(&root.join("d")),
            FsConflict::Fail,
        ));
        assert_eq!(r.items.len(), 1, "{op:?}");
        assert_eq!(fs::read(root.join("d/a/b/f")).unwrap(), b"x");
        assert_eq!(fs::read(root.join("d/a/g")).unwrap(), b"y");
    }
}

#[cfg(windows)]
#[test]
fn ubicaciones_sin_papelera_se_detectan() {
    assert!(no_recycle(Path::new(r"\\wsl.localhost\Ubuntu\tmp\x")));
    assert!(no_recycle(Path::new("relativa")));
}

#[cfg(windows)]
#[test]
fn d1_papelera_sobre_unc_de_wsl_responde_norecycle_y_no_borra_hasta_confirmar() {
    // D1 (QA 46): `\\wsl.localhost\…` no tiene papelera. Antes el shell borraba de forma definitiva y en silencio.
    let dir = format!(
        r"\\wsl.localhost\Ubuntu\tmp\agm-dev47-nr-{}",
        std::process::id()
    );
    if fs::create_dir_all(format!(r"{dir}\p")).is_err() {
        eprintln!("SALTADO: no hay acceso a la distro de WSL por UNC");
        return;
    }
    let root = std::path::PathBuf::from(format!(r"{dir}\p"));
    write(&root.join("f.txt"), b"x");
    let o = Opts::windows_local();
    let mut rq = req(
        FsOpKind::Delete,
        &root,
        &[&root.join("f.txt")],
        "",
        FsConflict::Fail,
    );
    let r = run(&rq, &o, &AtomicBool::new(false), &mut |_| {});
    let e = r.error.expect("debe rechazar sin papelera");
    assert_eq!(e.code, FS_NORECYCLE, "{e:?}");
    assert_eq!(e.conflicts.len(), 1);
    assert!(root.join("f.txt").exists(), "no se tocó nada");
    rq.permanent = true;
    let r = run(&rq, &o, &AtomicBool::new(false), &mut |_| {});
    assert!(r.error.is_none(), "{:?}", r.error);
    assert!(!root.join("f.txt").exists());
    let _ = fs::remove_dir_all(&dir);
}

/// Story 48 (S69): copiar desde WSL a una unidad de Windows (`/mnt/<unidad>/…`) valida los nombres con las reglas de
/// Windows ANTES de tocar nada y omite los enlaces simbólicos, avisando de ello. Solo corre donde existe `/mnt/c`.
#[cfg(unix)]
#[test]
fn a_una_unidad_de_windows_valida_nombres_y_omite_enlaces() {
    let base = Path::new("/mnt/c/Users/Public");
    if !base.is_dir() {
        return;
    }
    let dst_root = tempfile::Builder::new()
        .prefix("agm-fsops48-")
        .tempdir_in(base)
        .unwrap();
    let src = tempdir().unwrap();
    write(&src.path().join("d/ok.txt"), b"hola");
    std::os::unix::fs::symlink("ok.txt", src.path().join("d/enlace")).unwrap();
    write(&src.path().join("d/malo:nombre.txt"), b"x");
    let mut rq = req(
        FsOpKind::Copy,
        dst_root.path(),
        &[&src.path().join("d")],
        &s(dst_root.path()),
        FsConflict::Copy,
    );
    rq.allow_src = vec![s(src.path())];
    let linux = Opts {
        windows_names: false,
        any_src: false,
        trash: false,
    };
    let res = run(&rq, &linux, &AtomicBool::new(false), &mut |_| {});
    assert_eq!(
        res.error.expect("nombre inválido en Windows").code,
        FS_BADNAME
    );
    assert!(
        names(dst_root.path()).is_empty(),
        "no se tocó nada antes de validar"
    );
    fs::remove_file(src.path().join("d/malo:nombre.txt")).unwrap();
    let res = run(&rq, &linux, &AtomicBool::new(false), &mut |_| {});
    assert!(res.error.is_none(), "{:?}", res.error);
    assert_eq!(res.skipped.len(), 1, "el enlace se omite con aviso");
    assert_eq!(names(&dst_root.path().join("d")), vec!["ok.txt"]);
    assert_eq!(fs::read(dst_root.path().join("d/ok.txt")).unwrap(), b"hola");
}
