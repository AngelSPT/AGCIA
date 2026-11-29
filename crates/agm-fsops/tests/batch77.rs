//! Story 77 (FR-59, FR-60, FR-62, R45): lotes con errores parciales (`keep_going`), cancelación y ancestro.
//! Un elemento «bloqueado» = permiso denegado (Unix: carpeta de solo lectura) o archivo abierto sin compartir (Windows).
use agm_fsops::{run, Opts};
use agm_proto::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}
fn opts() -> Opts {
    Opts {
        windows_names: cfg!(windows),
        any_src: cfg!(windows),
        trash: false,
    }
}
fn rq(
    op: FsOpKind,
    root: &Path,
    src: &[&Path],
    dst: &Path,
    conflict: FsConflict,
    keep_going: bool,
) -> FsOpReq {
    FsOpReq {
        op,
        src: src.iter().map(|p| s(p)).collect(),
        dst: s(dst),
        conflict,
        root: s(root),
        allow_src: vec![],
        permanent: false,
        keep_going,
    }
}
fn go(r: &FsOpReq) -> FsResult {
    run(r, &opts(), &AtomicBool::new(false), &mut |_| {})
}
fn w(p: &Path, c: &[u8]) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, c).unwrap();
}

/// Mantiene `x` bloqueado mientras viva (y lo libera al soltarse). `None` si la plataforma no puede bloquear (root).
struct Block {
    #[cfg(unix)]
    dir: PathBuf,
    #[cfg(windows)]
    _h: fs::File,
}
impl Block {
    fn new(x: &Path) -> Option<Block> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir = x.parent().unwrap().to_path_buf();
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
            // root ignora los permisos: si aun así se puede escribir, no hay forma de bloquear.
            if fs::write(dir.join(".probe"), b"").is_ok() {
                let _ = fs::remove_file(dir.join(".probe"));
                fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
                return None;
            }
            Some(Block { dir })
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            Some(Block {
                _h: fs::OpenOptions::new()
                    .read(true)
                    .share_mode(0)
                    .open(x)
                    .unwrap(),
            })
        }
    }
}
impl Drop for Block {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.dir, fs::Permissions::from_mode(0o755));
        }
    }
}

/// p/a/{f1,f3,f4,f5} y p/lock/x (el bloqueado); destino p/d.
fn lote() -> (tempfile::TempDir, PathBuf, Vec<PathBuf>) {
    let t = tempfile::Builder::new()
        .prefix("agm-d77-")
        .tempdir()
        .unwrap();
    let p = t.path().join("p");
    for n in ["f1", "f3", "f4", "f5"] {
        w(&p.join("a").join(n), n.as_bytes());
    }
    w(&p.join("lock/x"), b"x");
    fs::create_dir_all(p.join("d")).unwrap();
    // orden del lote: f1, x (bloqueado), f3, f4, f5
    let v = vec![
        p.join("a/f1"),
        p.join("lock/x"),
        p.join("a/f3"),
        p.join("a/f4"),
        p.join("a/f5"),
    ];
    (t, p, v)
}

#[test]
fn mover_con_un_bloqueado_mueve_4_y_reporta_1_fallo() {
    let (_t, p, v) = lote();
    let Some(_b) = Block::new(&p.join("lock/x")) else {
        return;
    };
    let src: Vec<&Path> = v.iter().map(|x| x.as_path()).collect();
    let r = go(&rq(
        FsOpKind::Move,
        &p,
        &src,
        &p.join("d"),
        FsConflict::Fail,
        true,
    ));
    assert!(r.done && r.error.is_none(), "{:?}", r.error);
    assert_eq!(r.items.len(), 4);
    assert_eq!(r.failures.len(), 1, "{:?}", r.failures);
    assert!(r.failures[0].src.ends_with("x"));
    assert!(!r.failures[0].message.is_empty() && !r.failures[0].code.is_empty());
    for n in ["f1", "f3", "f4", "f5"] {
        assert_eq!(fs::read(p.join("d").join(n)).unwrap(), n.as_bytes());
        assert!(!p.join("a").join(n).exists());
    }
    assert!(
        p.join("lock/x").exists() && !p.join("d/x").exists(),
        "el bloqueado queda donde estaba"
    );
}

#[test]
fn sin_keep_going_se_detiene_en_el_primer_error_como_siempre() {
    let (_t, p, v) = lote();
    let Some(_b) = Block::new(&p.join("lock/x")) else {
        return;
    };
    let src: Vec<&Path> = v.iter().map(|x| x.as_path()).collect();
    let r = go(&rq(
        FsOpKind::Move,
        &p,
        &src,
        &p.join("d"),
        FsConflict::Fail,
        false,
    ));
    assert!(r.error.is_some() && r.failures.is_empty());
    assert_eq!(r.items.len(), 1, "solo f1 antes del bloqueado");
    assert!(p.join("a/f3").exists(), "el resto no se toca");
}

#[test]
fn borrar_con_un_bloqueado_borra_el_resto() {
    let (_t, p, v) = lote();
    let Some(_b) = Block::new(&p.join("lock/x")) else {
        return;
    };
    let src: Vec<&Path> = v.iter().map(|x| x.as_path()).collect();
    let r = go(&rq(
        FsOpKind::Delete,
        &p,
        &src,
        Path::new(""),
        FsConflict::Fail,
        true,
    ));
    assert!(r.error.is_none(), "{:?}", r.error);
    assert_eq!(
        (r.items.len(), r.failures.len()),
        (4, 1),
        "{:?}",
        r.failures
    );
    assert!(p.join("lock/x").exists());
    assert!(!p.join("a/f1").exists() && !p.join("a/f5").exists());
}

#[test]
fn copiar_con_keep_going_sin_fallos_no_trae_failures() {
    let (_t, p, v) = lote();
    let src: Vec<&Path> = v.iter().map(|x| x.as_path()).collect();
    let r = go(&rq(
        FsOpKind::Copy,
        &p,
        &src,
        &p.join("d"),
        FsConflict::Copy,
        true,
    ));
    assert!(r.error.is_none() && r.failures.is_empty());
    assert_eq!(r.items.len(), 5);
    let j = serde_json::to_string(&r).unwrap();
    assert!(!j.contains("failures"), "omitido si vacío: {j}");
}

#[test]
fn conflictos_de_fase_1_detienen_aun_con_keep_going_y_se_reunen_en_uno() {
    let (_t, p, v) = lote();
    w(&p.join("d/f3"), b"otro");
    w(&p.join("d/f4"), b"otro");
    let src: Vec<&Path> = v.iter().map(|x| x.as_path()).collect();
    let r = go(&rq(
        FsOpKind::Move,
        &p,
        &src,
        &p.join("d"),
        FsConflict::Fail,
        true,
    ));
    let e = r.error.expect("conflicto");
    assert_eq!(e.code, FS_CONFLICT);
    assert_eq!(
        e.conflicts,
        vec!["f3".to_string(), "f4".to_string()],
        "una sola pregunta con todos"
    );
    assert!(r.items.is_empty() && r.failures.is_empty());
    assert!(
        p.join("a/f1").exists() && p.join("lock/x").exists(),
        "no se tocó nada"
    );
}

#[test]
fn ancestro_y_descendientes_en_el_mismo_lote_no_dan_noent() {
    let (_t, p, _) = lote();
    w(&p.join("c/h1"), b"1");
    w(&p.join("c/sub/h2"), b"2");
    for kg in [false, true] {
        let r = go(&rq(
            FsOpKind::Move,
            &p,
            &[&p.join("c"), &p.join("c/h1"), &p.join("c/sub/h2")],
            &p.join("d"),
            FsConflict::Fail,
            kg,
        ));
        assert!(r.error.is_none() && r.failures.is_empty(), "{:?}", r.error);
        assert_eq!(r.items.len(), 1);
        assert_eq!(fs::read(p.join("d/c/sub/h2")).unwrap(), b"2");
        // devolverlo para la vuelta siguiente
        fs::rename(p.join("d/c"), p.join("c")).unwrap();
    }
    let r = go(&rq(
        FsOpKind::Delete,
        &p,
        &[&p.join("c"), &p.join("c/h1")],
        Path::new(""),
        FsConflict::Fail,
        true,
    ));
    assert!(
        r.error.is_none() && r.failures.is_empty() && r.items.len() == 1,
        "{:?}",
        r.error
    );
    assert!(!p.join("c").exists());
}

#[test]
fn cancelar_a_mitad_conserva_lo_hecho_no_toca_el_resto_y_marca_el_parcial() {
    let t = tempfile::Builder::new()
        .prefix("agm-d77-")
        .tempdir()
        .unwrap();
    let p = t.path().join("p");
    w(&p.join("s/a-pequeno"), b"hecho");
    w(&p.join("s/b-grande"), &vec![1u8; 40_000_000]);
    w(&p.join("s/c-resto"), b"resto");
    fs::create_dir_all(p.join("d")).unwrap();
    let cancel = AtomicBool::new(false);
    let r = run(
        &rq(
            FsOpKind::Copy,
            &p,
            &[
                &p.join("s/a-pequeno"),
                &p.join("s/b-grande"),
                &p.join("s/c-resto"),
            ],
            &p.join("d"),
            FsConflict::Copy,
            true,
        ),
        &opts(),
        &cancel,
        &mut |pr| {
            if pr.bytes > 1_000_000 {
                cancel.store(true, Ordering::Relaxed);
            }
        },
    );
    assert_eq!(r.error.expect("cancelado").code, FS_CANCELLED);
    assert_eq!(
        fs::read(p.join("d/a-pequeno")).unwrap(),
        b"hecho",
        "lo hecho se conserva"
    );
    assert!(!p.join("d/c-resto").exists(), "el resto no se toca");
    assert!(!p.join("d/b-grande").exists(), "sin truncados");
    let hechos = r
        .items
        .iter()
        .filter(|i| !r.failures.iter().any(|f| f.src == i.src))
        .count();
    assert_eq!(
        hechos, 1,
        "K = 1 (el parcial no cuenta): items={:?} failures={:?}",
        r.items, r.failures
    );
}

#[test]
fn compatibilidad_helper_y_cliente_antiguos() {
    // Petición de un cliente antiguo (sin keep_going): defecto false y el motor se comporta como siempre.
    let old = r#"{"op":"move","src":["/a/b"],"dst":"/a/c","root":"/a"}"#;
    let req: FsOpReq = serde_json::from_str(old).unwrap();
    assert!(!req.keep_going);
    // Y no lo emite si es false: un helper antiguo recibe exactamente lo de antes.
    assert!(!serde_json::to_string(&req).unwrap().contains("keep_going"));
    // Un helper antiguo con keep_going=true en la petición lo ignora (campos desconocidos tolerados) y su respuesta (sin
    // failures) decodifica con failures vacío.
    let mut req2 = req.clone();
    req2.keep_going = true;
    #[derive(serde::Deserialize)]
    struct Viejo {
        op: FsOpKind,
        src: Vec<String>,
    }
    let v: Viejo = serde_json::from_str(&serde_json::to_string(&req2).unwrap()).unwrap();
    assert_eq!((v.op, v.src.len()), (FsOpKind::Move, 1));
    let r: FsResult = serde_json::from_str(r#"{"done":true,"items":[{"src":"/a/b","dst":"/a/c/b"}],"error":{"code":"perm","message":"x"}}"#).unwrap();
    assert!(r.failures.is_empty() && r.items.len() == 1);
    // Y un cliente antiguo lee una respuesta nueva con failures sin romper.
    #[derive(serde::Deserialize)]
    #[allow(dead_code)]
    struct ResViejo {
        done: bool,
        #[serde(default)]
        items: Vec<FsItem>,
    }
    let nuevo = FsResult {
        done: true,
        failures: vec![FsFailure {
            src: "/a".into(),
            code: "perm".into(),
            message: "m".into(),
        }],
        ..Default::default()
    };
    let rv: ResViejo = serde_json::from_str(&serde_json::to_string(&nuevo).unwrap()).unwrap();
    assert!(rv.done);
    assert_eq!(PROTO_VERSION, 1, "aditivo: no sube PROTO_VERSION");
}

/// Windows real: papelera por lote en una sola llamada y, si el lote falla, atribución por elemento (R45).
/// Solo archivos propios `agm-d77-*` en un directorio temporal propio.
#[cfg(windows)]
#[test]
fn windows_papelera_por_lote_y_un_bloqueado_se_atribuye() {
    use std::os::windows::fs::OpenOptionsExt;
    let t = tempfile::Builder::new()
        .prefix("agm-d77-trash-")
        .tempdir()
        .unwrap();
    let root = t.path().join("p");
    fs::create_dir_all(&root).unwrap();
    let nombres = [
        "agm-d77-a.txt",
        "agm-d77-b.txt",
        "agm-d77-c.txt",
        "agm-d77-d.txt",
    ];
    for n in nombres {
        fs::write(root.join(n), n).unwrap();
    }
    let o = Opts::windows_local();
    let src: Vec<PathBuf> = nombres.iter().map(|n| root.join(n)).collect();
    let refs: Vec<&Path> = src.iter().map(|p| p.as_path()).collect();
    // lote sano: una sola llamada, todos a la papelera
    let r = run(
        &rq(
            FsOpKind::Delete,
            &root,
            &refs,
            Path::new(""),
            FsConflict::Fail,
            true,
        ),
        &o,
        &AtomicBool::new(false),
        &mut |_| {},
    );
    assert!(r.error.is_none() && r.failures.is_empty(), "{:?}", r.error);
    assert_eq!(r.items.len(), 4);
    assert!(src.iter().all(|p| !p.exists()));
    // un archivo abierto sin compartir: el resto va a la papelera y el fallo se atribuye a ese elemento
    for n in nombres {
        fs::write(root.join(n), n).unwrap();
    }
    let bloqueado = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(root.join("agm-d77-b.txt"))
        .unwrap();
    let r = run(
        &rq(
            FsOpKind::Delete,
            &root,
            &refs,
            Path::new(""),
            FsConflict::Fail,
            true,
        ),
        &o,
        &AtomicBool::new(false),
        &mut |_| {},
    );
    assert!(r.error.is_none(), "{:?}", r.error);
    assert_eq!(
        (r.items.len(), r.failures.len()),
        (3, 1),
        "items={:?} failures={:?}",
        r.items,
        r.failures
    );
    assert!(
        r.failures[0].src.ends_with("agm-d77-b.txt"),
        "{:?}",
        r.failures
    );
    assert!(
        root.join("agm-d77-b.txt").exists()
            && !root.join("agm-d77-a.txt").exists()
            && !root.join("agm-d77-d.txt").exists()
    );
    drop(bloqueado);
    // sin keep_going el comportamiento es el de siempre: error y nada se atribuye
    fs::write(root.join("agm-d77-a.txt"), b"a").unwrap();
    let bloqueado = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(root.join("agm-d77-b.txt"))
        .unwrap();
    let r = run(
        &rq(
            FsOpKind::Delete,
            &root,
            &refs[..2],
            Path::new(""),
            FsConflict::Fail,
            false,
        ),
        &o,
        &AtomicBool::new(false),
        &mut |_| {},
    );
    assert!(r.error.is_some() && r.failures.is_empty(), "{:?}", r);
    drop(bloqueado);
}
