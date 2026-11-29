//! QA story 46 (ronda 1): ataques adicionales al motor de operaciones de archivo (R17, FR-35, S68/S72/S80).
//! Cada prueba intenta escapar del proyecto, perder datos o dejar residuos; las aserciones son sobre el estado en disco.
use agm_fsops::{run, Opts};
use agm_proto::*;
use std::fs;
use std::path::{Path, PathBuf};
#[cfg_attr(windows, allow(unused_imports))] // solo lo usan las pruebas #[cfg(unix)]
use std::sync::atomic::{AtomicBool, Ordering};

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}
#[cfg_attr(windows, allow(dead_code))] // solo lo usan las pruebas #[cfg(unix)]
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
fn raw(op: FsOpKind, root: &Path, src: Vec<String>, dst: &str, conflict: FsConflict) -> FsOpReq {
    FsOpReq {
        op,
        src,
        dst: dst.into(),
        conflict,
        root: s(root),
        allow_src: vec![],
        permanent: false,
        keep_going: false,
    }
}
fn go(r: &FsOpReq, o: &Opts) -> FsResult {
    run(r, o, &AtomicBool::new(false), &mut |_| {})
}
fn code(r: &FsResult) -> String {
    r.error.as_ref().map(|e| e.code.clone()).unwrap_or_default()
}
fn tmp(n: &str) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let t = tempfile::Builder::new()
        .prefix(&format!("qa46-{n}-"))
        .tempdir()
        .unwrap();
    let root = t.path().join("proj");
    let out = t.path().join("fuera");
    fs::create_dir_all(root.join("d")).unwrap();
    fs::create_dir_all(&out).unwrap();
    fs::write(out.join("victima.txt"), "secreto").unwrap();
    fs::write(root.join("a.txt"), "hola").unwrap();
    (t, root, out)
}
#[cfg_attr(windows, allow(dead_code))] // solo lo usan las pruebas #[cfg(unix)]
fn no_tmp(dir: &Path) {
    for e in fs::read_dir(dir).unwrap().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        assert!(!n.starts_with(".agm-"), "residuo {n} en {dir:?}");
        if e.file_type().unwrap().is_dir() {
            no_tmp(&e.path());
        }
    }
}
#[cfg_attr(windows, allow(dead_code))] // solo lo usan las pruebas #[cfg(unix)]
fn o() -> Opts {
    Opts::default()
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn enlace_en_el_padre_no_deja_borrar_ni_crear_ni_renombrar_fuera() {
        let (_t, root, out) = tmp("padre");
        symlink(&out, root.join("lnk")).unwrap();
        let v = out.join("victima.txt");
        let via = root.join("lnk/victima.txt");
        assert_eq!(
            code(&go(
                &rq(FsOpKind::Delete, &root, &[&via], "", FsConflict::Fail),
                &o()
            )),
            "outside"
        );
        assert!(v.exists());
        assert_eq!(
            code(&go(
                &raw(
                    FsOpKind::Rename,
                    &root,
                    vec![s(&via)],
                    "x",
                    FsConflict::Fail
                ),
                &o()
            )),
            "outside"
        );
        assert!(v.exists());
        for op in [FsOpKind::Touch, FsOpKind::Mkdir] {
            let r = raw(
                op,
                &root,
                vec![],
                &s(&root.join("lnk/nuevo")),
                FsConflict::Fail,
            );
            assert_eq!(code(&go(&r, &o())), "outside");
        }
        assert!(!out.join("nuevo").exists());
        for op in [FsOpKind::Copy, FsOpKind::Move] {
            let r = rq(
                op,
                &root,
                &[&root.join("a.txt")],
                &s(&root.join("lnk")),
                FsConflict::Fail,
            );
            assert_eq!(code(&go(&r, &o())), "outside");
        }
        assert!(root.join("a.txt").exists() && !out.join("a.txt").exists());
        let r = rq(
            FsOpKind::Copy,
            &root,
            &[&via],
            &s(&root.join("d")),
            FsConflict::Fail,
        );
        assert_eq!(code(&go(&r, &o())), "outside");
        assert!(!root.join("d/victima.txt").exists());
    }

    #[test]
    fn ultimo_componente_enlace_se_trata_como_enlace() {
        let (_t, root, out) = tmp("ultimo");
        symlink(out.join("victima.txt"), root.join("l_file")).unwrap();
        symlink(&out, root.join("l_dir")).unwrap();
        let r = go(
            &rq(
                FsOpKind::Delete,
                &root,
                &[&root.join("l_file"), &root.join("l_dir")],
                "",
                FsConflict::Fail,
            ),
            &o(),
        );
        assert!(r.error.is_none(), "{:?}", r.error);
        assert!(!root.join("l_file").is_symlink() && !root.join("l_dir").is_symlink());
        assert_eq!(
            fs::read_to_string(out.join("victima.txt")).unwrap(),
            "secreto"
        );
        symlink(&out, root.join("l2")).unwrap();
        let r = go(
            &rq(
                FsOpKind::Move,
                &root,
                &[&root.join("l2")],
                &s(&root.join("d")),
                FsConflict::Fail,
            ),
            &o(),
        );
        assert!(r.error.is_none(), "{:?}", r.error);
        assert!(root.join("d/l2").is_symlink() && out.join("victima.txt").exists());
        let r = go(
            &rq(
                FsOpKind::Copy,
                &root,
                &[&root.join("d/l2")],
                &s(&root),
                FsConflict::Copy,
            ),
            &o(),
        );
        assert!(r.error.is_none(), "{:?}", r.error);
        assert!(root.join("l2").is_symlink());
        let r = raw(
            FsOpKind::Touch,
            &root,
            vec![],
            &s(&root.join("l2")),
            FsConflict::Fail,
        );
        assert_eq!(code(&go(&r, &o())), "conflict");
        symlink(out.join("victima.txt"), root.join("d/a.txt")).unwrap();
        let r = go(
            &rq(
                FsOpKind::Copy,
                &root,
                &[&root.join("a.txt")],
                &s(&root.join("d")),
                FsConflict::Replace,
            ),
            &o(),
        );
        assert!(r.error.is_none(), "{:?}", r.error);
        assert_eq!(
            fs::read_to_string(out.join("victima.txt")).unwrap(),
            "secreto"
        );
        assert_eq!(fs::read_to_string(root.join("d/a.txt")).unwrap(), "hola");
        no_tmp(&root);
    }

    #[test]
    fn raiz_no_se_borra_mueve_ni_renombra() {
        let (_t, root, _out) = tmp("raiz");
        let sl = format!("{}/", s(&root));
        let dot = format!("{}/.", s(&root));
        for src in [s(&root), sl, dot] {
            assert!(
                go(
                    &raw(
                        FsOpKind::Delete,
                        &root,
                        vec![src.clone()],
                        "",
                        FsConflict::Fail
                    ),
                    &o()
                )
                .error
                .is_some(),
                "borrar {src}"
            );
            assert!(
                go(
                    &raw(
                        FsOpKind::Rename,
                        &root,
                        vec![src.clone()],
                        "otro",
                        FsConflict::Fail
                    ),
                    &o()
                )
                .error
                .is_some(),
                "renombrar {src}"
            );
            assert!(
                go(
                    &raw(
                        FsOpKind::Move,
                        &root,
                        vec![src.clone()],
                        &s(&root.join("d")),
                        FsConflict::Fail
                    ),
                    &o()
                )
                .error
                .is_some(),
                "mover {src}"
            );
            assert!(
                go(
                    &raw(
                        FsOpKind::Copy,
                        &root,
                        vec![src.clone()],
                        &s(&root.join("d")),
                        FsConflict::Copy
                    ),
                    &o()
                )
                .error
                .is_some(),
                "copiar {src}"
            );
        }
        assert!(root.join("a.txt").exists() && root.join("d").is_dir());
        assert!(!root.join("d/proj").exists());
    }

    #[test]
    fn carpeta_en_si_misma_descendiente_y_enlace_al_destino() {
        let (_t, root, _out) = tmp("inside");
        fs::create_dir_all(root.join("a/b/c")).unwrap();
        fs::write(root.join("a/b/c/f"), "x").unwrap();
        symlink(root.join("a"), root.join("lnk")).unwrap();
        for op in [FsOpKind::Copy, FsOpKind::Move] {
            for dst in [root.join("a"), root.join("a/b/c"), root.join("lnk/b")] {
                for c in [FsConflict::Fail, FsConflict::Copy, FsConflict::Replace] {
                    let r = go(&rq(op, &root, &[&root.join("a")], &s(&dst), c), &o());
                    assert!(r.error.is_some(), "{op:?} {dst:?} {c:?} debería rechazarse");
                }
            }
        }
        assert!(root.join("a/b/c/f").exists());
        assert!(!root.join("a/a").exists());
    }

    #[test]
    fn replace_que_destruiria_el_origen() {
        let (_t, root, _o) = tmp("replace2");
        fs::create_dir_all(root.join("x/x")).unwrap();
        fs::write(root.join("x/x/dato"), "v").unwrap();
        for op in [FsOpKind::Copy, FsOpKind::Move] {
            let r = go(
                &rq(
                    op,
                    &root,
                    &[&root.join("x/x")],
                    &s(&root),
                    FsConflict::Replace,
                ),
                &o(),
            );
            assert_eq!(code(&r), "inside", "{op:?}: {:?}", r.error);
            assert_eq!(fs::read_to_string(root.join("x/x/dato")).unwrap(), "v");
        }
    }

    #[test]
    fn rutas_malformadas() {
        let (_t, root, _out) = tmp("rutas");
        let dd = format!("{}/d/../a.txt", s(&root));
        let bad = ["", "a.txt", "./a.txt", "d/../a.txt", "/x\0y", dd.as_str()];
        for b in bad {
            for op in [
                FsOpKind::Copy,
                FsOpKind::Move,
                FsOpKind::Delete,
                FsOpKind::Rename,
            ] {
                let r = go(
                    &raw(
                        op,
                        &root,
                        vec![b.to_string()],
                        &s(&root.join("d")),
                        FsConflict::Fail,
                    ),
                    &o(),
                );
                assert!(r.error.is_some(), "{op:?} {b:?}");
            }
            assert!(
                go(
                    &raw(FsOpKind::Touch, &root, vec![], b, FsConflict::Fail),
                    &o()
                )
                .error
                .is_some(),
                "touch {b:?}"
            );
            let mut r = rq(
                FsOpKind::Copy,
                &root,
                &[&root.join("a.txt")],
                &s(&root.join("d")),
                FsConflict::Fail,
            );
            r.root = b.to_string();
            assert!(go(&r, &o()).error.is_some(), "root {b:?}");
        }
        assert!(root.join("a.txt").exists());
        for n in ["", ".", "..", "a/b", "../x", "x\0", "/abs"] {
            let r = raw(
                FsOpKind::Rename,
                &root,
                vec![s(&root.join("a.txt"))],
                n,
                FsConflict::Fail,
            );
            assert!(go(&r, &o()).error.is_some(), "rename a {n:?}");
        }
        assert!(root.join("a.txt").exists());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
    }

    #[test]
    fn origenes_externos_solo_copiar_y_solo_mnt_o_allow_src() {
        let (t, root, out) = tmp("ext");
        let ext = out.join("victima.txt");
        assert_eq!(
            code(&go(
                &rq(
                    FsOpKind::Copy,
                    &root,
                    &[&ext],
                    &s(&root.join("d")),
                    FsConflict::Fail
                ),
                &o()
            )),
            "outside"
        );
        let mut r = rq(
            FsOpKind::Move,
            &root,
            &[&ext],
            &s(&root.join("d")),
            FsConflict::Fail,
        );
        r.allow_src = vec![s(&out)];
        assert_eq!(code(&go(&r, &o())), "outside");
        assert!(ext.exists());
        let mut r = rq(
            FsOpKind::Copy,
            &root,
            &[&ext],
            &s(&root.join("d")),
            FsConflict::Fail,
        );
        r.allow_src = vec![s(&out)];
        assert!(go(&r, &o()).error.is_none());
        let hermano = t.path().join("fuera2");
        fs::create_dir_all(&hermano).unwrap();
        fs::write(hermano.join("h"), "h").unwrap();
        let mut r = rq(
            FsOpKind::Copy,
            &root,
            &[&hermano.join("h")],
            &s(&root.join("d")),
            FsConflict::Fail,
        );
        r.allow_src = vec![s(&out)];
        assert_eq!(code(&go(&r, &o())), "outside");
        let mut r = rq(
            FsOpKind::Copy,
            &root,
            &[&hermano.join("h")],
            &s(&root.join("d")),
            FsConflict::Fail,
        );
        r.allow_src = vec![
            format!("{}/../fuera2", s(&out)),
            "".into(),
            "relativa".into(),
        ];
        assert_eq!(code(&go(&r, &o())), "outside");
        if Path::new("/mnt/c/Windows/win.ini").exists() {
            let r = go(
                &rq(
                    FsOpKind::Copy,
                    &root,
                    &[Path::new("/mnt/c/Windows/win.ini")],
                    &s(&root.join("d")),
                    FsConflict::Fail,
                ),
                &o(),
            );
            assert!(r.error.is_none(), "{:?}", r.error);
        }
        let r = rq(
            FsOpKind::Copy,
            &root,
            &[Path::new("/etc/passwd")],
            &s(&root.join("d")),
            FsConflict::Fail,
        );
        assert_eq!(code(&go(&r, &o())), "outside");
        let r = rq(
            FsOpKind::Copy,
            &root,
            &[Path::new("/mnt/cc/x")],
            &s(&root.join("d")),
            FsConflict::Fail,
        );
        assert!(go(&r, &o()).error.is_some());
    }

    #[test]
    fn fifo_y_carpeta_con_fifo_se_rechazan_sin_tocar_nada() {
        let (_t, root, _out) = tmp("fifo");
        fs::create_dir_all(root.join("c")).unwrap();
        fs::write(root.join("c/1"), "1").unwrap();
        let st = std::process::Command::new("mkfifo")
            .arg(root.join("c/fifo"))
            .status()
            .unwrap();
        assert!(st.success());
        let r = go(
            &rq(
                FsOpKind::Copy,
                &root,
                &[&root.join("c")],
                &s(&root.join("d")),
                FsConflict::Fail,
            ),
            &o(),
        );
        assert_eq!(code(&r), "unsupported");
        assert!(!root.join("d/c").exists());
        let r = go(
            &rq(
                FsOpKind::Delete,
                &root,
                &[&root.join("c")],
                "",
                FsConflict::Fail,
            ),
            &o(),
        );
        assert!(r.error.is_none(), "{:?}", r.error);
    }

    #[test]
    fn fallo_a_mitad_de_copia_revierte_y_no_deja_temporales() {
        use std::os::unix::fs::PermissionsExt;
        let (_t, root, _out) = tmp("mitad");
        fs::create_dir_all(root.join("c")).unwrap();
        fs::write(root.join("c/1"), "1").unwrap();
        fs::write(root.join("c/2"), "2").unwrap();
        fs::write(root.join("c/3"), "3").unwrap();
        fs::set_permissions(root.join("c/2"), fs::Permissions::from_mode(0o000)).unwrap();
        if fs::File::open(root.join("c/2")).is_ok() {
            return;
        }
        let r = go(
            &rq(
                FsOpKind::Copy,
                &root,
                &[&root.join("c")],
                &s(&root.join("d")),
                FsConflict::Fail,
            ),
            &o(),
        );
        assert!(r.error.is_some());
        assert!(!root.join("d/c").exists(), "árbol a medias");
        no_tmp(&root);
        fs::create_dir_all(root.join("d/c")).unwrap();
        fs::write(root.join("d/c/orig"), "original").unwrap();
        let r = go(
            &rq(
                FsOpKind::Copy,
                &root,
                &[&root.join("c")],
                &s(&root.join("d")),
                FsConflict::Replace,
            ),
            &o(),
        );
        assert!(r.error.is_some());
        assert_eq!(
            fs::read_to_string(root.join("d/c/orig")).unwrap(),
            "original"
        );
        no_tmp(&root);
        fs::set_permissions(root.join("c/2"), fs::Permissions::from_mode(0o644)).unwrap();
    }

    #[test]
    fn mover_entre_volumenes_fallo_deja_origen_intacto() {
        use std::os::unix::fs::PermissionsExt;
        let shm = Path::new("/dev/shm");
        if !shm.is_dir() {
            return;
        }
        let a = tempfile::Builder::new()
            .prefix("qa46-xdev-")
            .tempdir_in(shm)
            .unwrap();
        let (_t, root, _out) = tmp("xdev");
        let dst = root.join("d");
        let src = a.path().join("arbol");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("1"), vec![7u8; 600_000]).unwrap();
        fs::write(src.join("sub/2"), "dos").unwrap();
        let r = go(
            &rq(
                FsOpKind::Move,
                Path::new("/"),
                &[&src],
                &s(&dst),
                FsConflict::Fail,
            ),
            &o(),
        );
        assert!(r.error.is_none(), "{:?}", r.error);
        assert_eq!(fs::read(dst.join("arbol/1")).unwrap().len(), 600_000);
        assert_eq!(fs::read_to_string(dst.join("arbol/sub/2")).unwrap(), "dos");
        assert!(!src.exists());
        let src = a.path().join("arbol2");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("1"), "uno").unwrap();
        fs::write(src.join("2"), "dos").unwrap();
        fs::set_permissions(src.join("2"), fs::Permissions::from_mode(0o000)).unwrap();
        let r = go(
            &rq(
                FsOpKind::Move,
                Path::new("/"),
                &[&src],
                &s(&dst),
                FsConflict::Fail,
            ),
            &o(),
        );
        assert!(r.error.is_some());
        assert_eq!(fs::read_to_string(src.join("1")).unwrap(), "uno");
        assert!(src.join("2").exists());
        assert!(!dst.join("arbol2").exists());
        no_tmp(&dst);
        fs::set_permissions(src.join("2"), fs::Permissions::from_mode(0o644)).unwrap();
        let src = a.path().join("grande");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("big"), vec![1u8; 300_000_000]).unwrap();
        let c = AtomicBool::new(false);
        let r = run(
            &rq(
                FsOpKind::Move,
                Path::new("/"),
                &[&src],
                &s(&dst),
                FsConflict::Fail,
            ),
            &o(),
            &c,
            &mut |_| c.store(true, Ordering::Relaxed),
        );
        assert_eq!(code(&r), "cancelled");
        assert_eq!(fs::metadata(src.join("big")).unwrap().len(), 300_000_000);
        no_tmp(&dst);
    }

    #[test]
    fn cancelar_copia_grande_no_deja_temporal_ni_truncado() {
        let (_t, root, _out) = tmp("cancel");
        fs::write(root.join("big"), vec![1u8; 300_000_000]).unwrap();
        let c = AtomicBool::new(false);
        let t0 = std::time::Instant::now();
        let r = run(
            &rq(
                FsOpKind::Copy,
                &root,
                &[&root.join("big")],
                &s(&root.join("d")),
                FsConflict::Fail,
            ),
            &o(),
            &c,
            &mut |_| c.store(true, Ordering::Relaxed),
        );
        assert_eq!(code(&r), "cancelled");
        assert!(t0.elapsed().as_secs_f32() < 3.0);
        assert!(!root.join("d/big").exists());
        no_tmp(&root);
    }

    #[test]
    fn nombre_largo_con_copia_falla_limpio() {
        let (_t, root, _out) = tmp("largo");
        let n = "a".repeat(248) + ".txt";
        fs::write(root.join(&n), "x").unwrap();
        let r = go(
            &rq(
                FsOpKind::Copy,
                &root,
                &[&root.join(&n)],
                &s(&root),
                FsConflict::Copy,
            ),
            &o(),
        );
        assert!(r.error.is_some(), "debería fallar con ENAMETOOLONG");
        no_tmp(&root);
        assert_eq!(fs::read_dir(&root).unwrap().count(), 3);
    }

    #[test]
    fn enlaces_circulares_y_hacia_ancestros_no_hacen_bucle() {
        let (_t, root, _out) = tmp("loop");
        fs::create_dir_all(root.join("a/b")).unwrap();
        symlink("../..", root.join("a/b/up")).unwrap();
        symlink(".", root.join("a/self")).unwrap();
        symlink("/", root.join("a/abs")).unwrap();
        let r = go(
            &rq(
                FsOpKind::Copy,
                &root,
                &[&root.join("a")],
                &s(&root.join("d")),
                FsConflict::Fail,
            ),
            &o(),
        );
        assert!(r.error.is_none(), "{:?}", r.error);
        assert!(root.join("d/a/abs").is_symlink());
        let r = go(
            &rq(
                FsOpKind::Delete,
                &root,
                &[&root.join("d/a")],
                "",
                FsConflict::Fail,
            ),
            &o(),
        );
        assert!(r.error.is_none(), "{:?}", r.error);
        assert!(root.join("a/b").is_dir() && Path::new("/etc").is_dir());
    }

    #[test]
    fn nombres_hostiles_literales() {
        let (_t, root, _out) = tmp("hostil");
        let names = [
            "-rf",
            "$(touch PWNED)",
            "`touch PWNED`",
            "a;b",
            "a\nb",
            "con'comilla",
            "con \"dobles\"",
            "ñandú 日本",
            "  espacios  ",
            "*",
            "[x]",
            "~",
            "-n",
        ];
        for n in names {
            fs::write(root.join(n), n).unwrap();
            let r = go(
                &rq(
                    FsOpKind::Copy,
                    &root,
                    &[&root.join(n)],
                    &s(&root.join("d")),
                    FsConflict::Fail,
                ),
                &o(),
            );
            assert!(r.error.is_none(), "{n:?}: {:?}", r.error);
            let r = raw(
                FsOpKind::Rename,
                &root,
                vec![s(&root.join("d").join(n))],
                &format!("r {n}"),
                FsConflict::Fail,
            );
            let r = go(&r, &o());
            assert!(r.error.is_none(), "{n:?}: {:?}", r.error);
        }
        assert!(
            !root.join("PWNED").exists()
                && !root.join("d/PWNED").exists()
                && !Path::new("PWNED").exists()
        );
        let r = go(
            &rq(
                FsOpKind::Delete,
                &root,
                &[&root.join("d")],
                "",
                FsConflict::Fail,
            ),
            &o(),
        );
        assert!(r.error.is_none());
        for n in names {
            assert!(root.join(n).exists(), "{n:?} (origen) debe seguir");
        }
    }

    #[test]
    fn duplicados_y_anidados_en_origenes() {
        let (_t, root, _out) = tmp("dup");
        fs::create_dir_all(root.join("a/b")).unwrap();
        fs::write(root.join("a/b/f"), "x").unwrap();
        let r = go(
            &rq(
                FsOpKind::Move,
                &root,
                &[&root.join("a"), &root.join("a/b")],
                &s(&root.join("d")),
                FsConflict::Fail,
            ),
            &o(),
        );
        eprintln!(
            "mover anidado: {:?} (datos en d/a/b/f: {})",
            r.error,
            root.join("d/a/b/f").exists()
        );
        assert!(
            root.join("d/a/b/f").exists() || root.join("a/b/f").exists(),
            "datos perdidos"
        );
        fs::write(root.join("z"), "z").unwrap();
        let r = go(
            &rq(
                FsOpKind::Delete,
                &root,
                &[&root.join("z"), &root.join("z")],
                "",
                FsConflict::Fail,
            ),
            &o(),
        );
        assert!(r.error.is_none(), "{:?}", r.error);
    }

    #[test]
    fn mkdir_sobre_raiz_y_padre_inexistente() {
        let (_t, root, _out) = tmp("mk");
        assert!(go(
            &raw(FsOpKind::Mkdir, &root, vec![], &s(&root), FsConflict::Copy),
            &o()
        )
        .error
        .is_some());
        assert!(go(
            &raw(
                FsOpKind::Mkdir,
                &root,
                vec![],
                &s(&root.join("no/existe/x")),
                FsConflict::Fail
            ),
            &o()
        )
        .error
        .is_some());
        assert!(!root.join("no").exists());
        let r = go(
            &raw(
                FsOpKind::Touch,
                &root,
                vec![],
                &s(&root.join("a.txt")),
                FsConflict::Copy,
            ),
            &o(),
        );
        assert!(r.error.is_none());
        assert!(root.join("a copia.txt").exists());
        assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "hola");
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    fn w() -> Opts {
        Opts {
            trash: false,
            ..Opts::windows_local()
        }
    }
    fn junction(link: &Path, target: &Path) {
        let st = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .unwrap();
        assert!(
            st.status.success(),
            "{}",
            String::from_utf8_lossy(&st.stdout)
        );
    }

    #[test]
    fn nombres_reservados_y_hostiles_de_windows() {
        let (_t, root, _out) = tmp("wnames");
        for n in [
            "CON",
            "nul",
            "Aux.txt",
            "COM1",
            "lpt9.log",
            "a:b",
            "a<b",
            "a|b",
            "a?",
            "a*",
            "a\"b",
            "fin.",
            "fin ",
            "x\u{1}y",
            &"a".repeat(256),
        ] {
            for op in [FsOpKind::Touch, FsOpKind::Mkdir] {
                let r = go(
                    &raw(op, &root, vec![], &s(&root.join(n)), FsConflict::Fail),
                    &w(),
                );
                assert!(r.error.is_some(), "{op:?} {n:?} debería rechazarse");
            }
            let r = go(
                &raw(
                    FsOpKind::Rename,
                    &root,
                    vec![s(&root.join("a.txt"))],
                    n,
                    FsConflict::Fail,
                ),
                &w(),
            );
            assert!(r.error.is_some(), "rename a {n:?}");
        }
        assert!(root.join("a.txt").exists());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
    }

    #[test]
    fn rutas_unc_verbatim_y_otras_unidades() {
        let (_t, root, out) = tmp("wunc");
        // sin prefijo de unidad, con unidad relativa, UNC inexistente, dispositivo
        for b in [
            r"\x",
            r"C:x",
            r"\\no-existe-qa46\share\x",
            r"\\.\NUL",
            r"\\.\PhysicalDrive0",
            r"\\?\GLOBALROOT\Device\x",
            "a/b",
            r"d\..\a.txt",
        ] {
            for op in [
                FsOpKind::Copy,
                FsOpKind::Move,
                FsOpKind::Delete,
                FsOpKind::Rename,
            ] {
                let r = go(
                    &raw(
                        op,
                        &root,
                        vec![b.to_string()],
                        &s(&root.join("d")),
                        FsConflict::Fail,
                    ),
                    &w(),
                );
                assert!(r.error.is_some(), "{op:?} {b:?}");
            }
        }
        // destino en otra unidad (si existe D:) o fuera del proyecto
        let r = go(
            &raw(
                FsOpKind::Copy,
                &root,
                vec![s(&root.join("a.txt"))],
                &s(&out),
                FsConflict::Fail,
            ),
            &w(),
        );
        assert_eq!(code(&r), "outside");
        // `\\?\` con la misma raíz funciona y sigue confinado
        let v = format!(r"\\?\{}", s(&root.join("a.txt")));
        let r = go(
            &raw(FsOpKind::Copy, &root, vec![v], &s(&out), FsConflict::Fail),
            &w(),
        );
        assert_eq!(code(&r), "outside");
        assert!(!out.join("a.txt").exists());
        let v = format!(r"\\?\{}", s(&root.join("a.txt")));
        let r = go(
            &raw(
                FsOpKind::Copy,
                &root,
                vec![v],
                &s(&root.join("d")),
                FsConflict::Fail,
            ),
            &w(),
        );
        assert!(r.error.is_none(), "{:?}", r.error);
        // mayúsculas/minúsculas distintas de la raíz
        let up = s(&root.join("a.txt")).to_uppercase();
        let r = go(
            &raw(
                FsOpKind::Copy,
                &root,
                vec![up],
                &s(&root.join("d")),
                FsConflict::Copy,
            ),
            &w(),
        );
        eprintln!("raíz en mayúsculas: {:?}", r.error);
    }

    #[test]
    fn junction_en_el_padre_y_en_el_ultimo_componente() {
        let (_t, root, out) = tmp("wjunc");
        junction(&root.join("jn"), &out);
        let via = root.join("jn").join("victima.txt");
        assert_eq!(
            code(&go(
                &raw(FsOpKind::Delete, &root, vec![s(&via)], "", FsConflict::Fail),
                &w()
            )),
            "outside"
        );
        assert_eq!(
            code(&go(
                &raw(
                    FsOpKind::Rename,
                    &root,
                    vec![s(&via)],
                    "x",
                    FsConflict::Fail
                ),
                &w()
            )),
            "outside"
        );
        assert_eq!(
            code(&go(
                &raw(
                    FsOpKind::Touch,
                    &root,
                    vec![],
                    &s(&root.join("jn").join("nuevo")),
                    FsConflict::Fail
                ),
                &w()
            )),
            "outside"
        );
        assert_eq!(
            code(&go(
                &raw(
                    FsOpKind::Copy,
                    &root,
                    vec![s(&root.join("a.txt"))],
                    &s(&root.join("jn")),
                    FsConflict::Fail
                ),
                &w()
            )),
            "outside"
        );
        assert!(out.join("victima.txt").exists() && !out.join("nuevo").exists());
        // borrar el propio junction (sin papelera): se borra el enlace y NO el contenido del destino
        let r = go(
            &raw(
                FsOpKind::Delete,
                &root,
                vec![s(&root.join("jn"))],
                "",
                FsConflict::Fail,
            ),
            &w(),
        );
        eprintln!("borrar junction (sin papelera): {:?}", r.error);
        assert_eq!(
            fs::read_to_string(out.join("victima.txt")).unwrap(),
            "secreto",
            "el destino del junction fue tocado"
        );
        // copiar/mover una carpeta que contiene un junction hacia fuera: no se sigue
        junction(&root.join("d").join("jn2"), &out);
        let r = go(
            &raw(
                FsOpKind::Copy,
                &root,
                vec![s(&root.join("d"))],
                &s(&root),
                FsConflict::Copy,
            ),
            &w(),
        );
        eprintln!("copiar carpeta con junction: {:?}", r.error);
        assert_eq!(
            fs::read_to_string(out.join("victima.txt")).unwrap(),
            "secreto"
        );
        let r = go(
            &raw(
                FsOpKind::Delete,
                &root,
                vec![s(&root.join("d")), s(&root.join("d copia"))],
                "",
                FsConflict::Fail,
            ),
            &w(),
        );
        eprintln!("borrar carpeta con junction (sin papelera): {:?}", r.error);
        assert_eq!(
            fs::read_to_string(out.join("victima.txt")).unwrap(),
            "secreto",
            "borrado recursivo atravesó el junction"
        );
    }

    #[test]
    fn papelera_con_junction_no_atraviesa() {
        let (_t, root, out) = tmp("wtrash");
        junction(&root.join("d").join("jn3"), &out);
        let r = go(
            &raw(
                FsOpKind::Delete,
                &root,
                vec![s(&root.join("d"))],
                "",
                FsConflict::Fail,
            ),
            &Opts::windows_local(),
        );
        eprintln!("papelera carpeta con junction: {:?}", r.error);
        assert_eq!(
            fs::read_to_string(out.join("victima.txt")).unwrap(),
            "secreto",
            "la papelera atravesó el junction"
        );
    }

    /// D1: con la papelera de Windows sobre una ruta `\\wsl.localhost\…` (sin papelera) el borrado es definitivo y silencioso.
    #[test]
    fn papelera_sobre_unc_wsl_borra_definitivo_sin_avisar() {
        let raiz = std::path::PathBuf::from(r"\\wsl.localhost\Ubuntu\tmp\qa46-unc\proj");
        if fs::create_dir_all(raiz.join("d")).is_err() {
            return eprintln!("UNC wsl.localhost no disponible: se omite");
        }
        let f = raiz.join("d").join("qa46-unc-unica.txt");
        fs::write(&f, "x").unwrap();
        let r = go(
            &raw(FsOpKind::Delete, &raiz, vec![s(&f)], "", FsConflict::Fail),
            &Opts::windows_local(),
        );
        eprintln!(
            "UNC papelera: error={:?} existe_despues={}",
            r.error,
            f.exists()
        );
        let _ = fs::remove_dir_all(r"\\wsl.localhost\Ubuntu\tmp\qa46-unc");
    }

    #[test]
    fn flujo_alterno_de_datos_y_solo_lectura() {
        let (_t, root, _out) = tmp("wads");
        let ads = format!("{}:flujo", s(&root.join("a.txt")));
        for op in [FsOpKind::Copy, FsOpKind::Move, FsOpKind::Delete] {
            let r = go(
                &raw(
                    op,
                    &root,
                    vec![ads.clone()],
                    &s(&root.join("d")),
                    FsConflict::Fail,
                ),
                &w(),
            );
            eprintln!(
                "ADS {op:?}: {:?}",
                r.error.as_ref().map(|e| (&e.code, &e.message))
            );
        }
        assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "hola");
        // solo lectura: borrar sin papelera lo permite, copiar conserva el atributo
        let mut p = fs::metadata(root.join("a.txt")).unwrap().permissions();
        p.set_readonly(true);
        fs::set_permissions(root.join("a.txt"), p).unwrap();
        let r = go(
            &raw(
                FsOpKind::Copy,
                &root,
                vec![s(&root.join("a.txt"))],
                &s(&root.join("d")),
                FsConflict::Fail,
            ),
            &w(),
        );
        assert!(r.error.is_none(), "{:?}", r.error);
        assert!(fs::metadata(root.join("d/a.txt"))
            .unwrap()
            .permissions()
            .readonly());
        let r = go(
            &raw(
                FsOpKind::Delete,
                &root,
                vec![s(&root.join("a.txt")), s(&root.join("d"))],
                "",
                FsConflict::Fail,
            ),
            &w(),
        );
        assert!(r.error.is_none(), "{:?}", r.error);
    }
}
