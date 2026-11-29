//! QA story 33 (ronda 1): sondeos adversariales sobre `Document` y el helper real.
use agm_core::editor::*;
#[cfg(unix)]
use agm_core::helper_client::HelperClient;
#[cfg(unix)]
use agm_core::tree::{HelperPool, Root};
#[cfg(unix)]
use std::path::Path;

fn doc(b: &[u8]) -> Document {
    Document::from_bytes(b, false, b.len() as u64)
}
#[cfg(unix)]
fn pool() -> std::sync::Arc<HelperPool> {
    let bin = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/debug/agm-helper").to_string();
    HelperPool::with_spawner(Box::new(move |_| {
        HelperClient::spawn_isolated(&bin, "qa33")
    }))
}
#[cfg(unix)]
fn wsl(p: &Path) -> Root {
    Root::Wsl {
        distro: "test".into(),
        path: p.parent().unwrap().to_string_lossy().into(),
    }
}

#[test]
fn qa_roundtrip_bordes() {
    // NUL justo en el índice 8192 (fuera de la ventana de 8 KiB) y dentro (8191)
    let mut a = vec![b'a'; 8192];
    a.push(0);
    a.extend_from_slice(b"\nfin\n");
    let d = doc(&a);
    assert_eq!(d.read_only, None, "NUL tras 8 KiB no es binario");
    assert_eq!(d.to_bytes(SaveOpts::default()).unwrap(), a);
    let mut b = vec![b'a'; 8191];
    b.push(0);
    assert_eq!(doc(&b).read_only, Some(ReadOnly::Binary));
    // otros separadores Unicode, \r\r\n, \n\r, CR final, solo CR
    for raw in [
        &b"a\x0bb\x0cc\n"[..],
        "a\u{2028}b\u{85}c\n".as_bytes(),
        b"a\r\r\nb",
        b"a\n\rb",
        b"a\r",
        b"\r",
        b"\r\n\r\n",
        b"a\r\nb\r\n\r\n",
    ] {
        let d = doc(raw);
        if d.mixed_eol {
            assert_eq!(
                d.to_bytes(SaveOpts::default()),
                Err(SaveError::MixedEol),
                "{raw:?}"
            );
        } else {
            assert_eq!(d.to_bytes(SaveOpts::default()).unwrap(), raw, "{raw:?}");
        }
    }
    // líneas según ropey: ¿VT/FF/NEL/LS cuentan como salto?
    let d = doc("a\u{2028}b\x0bc\x0cd\u{85}e\nf".as_bytes());
    eprintln!(
        "QA len_lines con separadores unicode = {} (esperado por un editor: 2)",
        d.len_lines()
    );
    // Windows-1252 con 0x81..0x9D y round trip tras editar al final
    let w: Vec<u8> = vec![0x81, 0x8d, 0x8f, 0x90, 0x9d, 0x80, 0xe9, b'\n'];
    let mut d = doc(&w);
    assert_eq!(d.encoding, Encoding::Windows1252);
    d.insert(d.len_chars(), "x").unwrap();
    d.remove(d.len_chars() - 1..d.len_chars()).unwrap();
    assert_eq!(d.to_bytes(SaveOpts::default()).unwrap(), w);
    // UTF-16 con BOM y cuerpo vacío / impar
    assert_eq!(
        doc(&[0xFF, 0xFE]).to_bytes(SaveOpts::default()).unwrap(),
        vec![0xFF, 0xFE]
    );
    assert!(matches!(
        doc(&[0xFF, 0xFE, 0x41]).read_only,
        Some(ReadOnly::Undecodable(_))
    ));
    // UTF-32 LE con BOM (FF FE 00 00) no se corrompe
    let u32le = [0xFF, 0xFE, 0, 0, 0x41, 0, 0, 0];
    let d = doc(&u32le);
    if d.read_only.is_none() {
        assert_eq!(d.to_bytes(SaveOpts::default()).unwrap(), u32le);
    }
    // insertar texto con \r\n y \r: se normaliza a \n y al guardar sale con el EOL del fichero
    let mut d = doc(b"a\r\nb\r\n");
    d.insert(1, "X\rY\r\nZ").unwrap();
    assert_eq!(
        d.to_bytes(SaveOpts::default()).unwrap(),
        b"aX\r\nY\r\nZ\r\nb\r\n"
    );
}

#[cfg(unix)]
#[test]
#[ignore = "requiere target/debug/agm-helper"]
fn qa_helper_casos() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let dir = tempfile::tempdir().unwrap();
    let pool = pool();
    let sub = dir.path().join("dir con espacios ñ 日本");
    std::fs::create_dir(&sub).unwrap();
    let f = sub.join("arch ivo ñ.txt");
    std::fs::write(&f, "hola\r\n").unwrap();
    let (root, p) = (wsl(&f), f.to_str().unwrap());
    // hard link: se rompe el enlace (limite declarado)
    let hl = sub.join("hl.txt");
    std::fs::hard_link(&f, &hl).unwrap();
    let mut d = Document::load(&root, p, &pool).unwrap();
    d.insert(0, "E").unwrap();
    d.save(&root, p, &pool, SaveOpts::default()).unwrap();
    eprintln!(
        "QA nlink tras guardar = {} ; hl = {:?}",
        std::fs::metadata(&f).unwrap().nlink(),
        std::fs::read(&hl).unwrap()
    );
    // xattr
    let x = sub.join("x.txt");
    std::fs::write(&x, "a").unwrap();
    let st = std::process::Command::new("setfattr")
        .args(["-n", "user.qa", "-v", "1"])
        .arg(&x)
        .status();
    if let Ok(s) = st {
        if s.success() {
            let mut d = Document::load(&root, x.to_str().unwrap(), &pool).unwrap();
            d.insert(0, "b").unwrap();
            d.save(&root, x.to_str().unwrap(), &pool, SaveOpts::default())
                .unwrap();
            let g = std::process::Command::new("getfattr")
                .args(["-n", "user.qa"])
                .arg(&x)
                .output()
                .unwrap();
            eprintln!("QA xattr conservado = {}", g.status.success());
        }
    }
    // setgid: modo conservado
    let s = sub.join("s.sh");
    std::fs::write(&s, "x").unwrap();
    std::fs::set_permissions(&s, std::fs::Permissions::from_mode(0o2755)).unwrap();
    let mut d = Document::load(&root, s.to_str().unwrap(), &pool).unwrap();
    d.insert(0, "y").unwrap();
    d.save(&root, s.to_str().unwrap(), &pool, SaveOpts::default())
        .unwrap();
    eprintln!(
        "QA modo tras guardar = {:o}",
        std::fs::metadata(&s).unwrap().mode() & 0o7777
    );
    // guardados concurrentes desde el mismo base: exactamente uno gana
    let c = sub.join("c.txt");
    std::fs::write(&c, "base\n").unwrap();
    let cp = c.to_str().unwrap().to_string();
    let mut hs = vec![];
    for i in 0..8 {
        let (pool, root, cp) = (pool.clone(), root.clone(), cp.clone());
        hs.push(std::thread::spawn(move || {
            let mut d = Document::load(&root, &cp, &pool).unwrap();
            d.insert(0, &format!("w{i}-")).unwrap();
            d.save(&root, &cp, &pool, SaveOpts::default()).is_ok()
        }));
    }
    let oks = hs
        .into_iter()
        .map(|h| h.join().unwrap())
        .filter(|b| *b)
        .count();
    eprintln!("QA guardados concurrentes con exito = {oks}");
    // sha basura en expect
    let r = pool.write_file("test", &cp, Some("ZZ"), false, b"x");
    assert!(
        matches!(r, Err(agm_core::tree::WriteFail::Conflict(_))),
        "{r:?}"
    );
    // 5 MiB exactos editable; una edición que lo sube a 17 MiB no se guarda y no toca el disco
    let big = sub.join("big.txt");
    std::fs::write(&big, vec![b'z'; EDIT_MAX as usize]).unwrap();
    let mut d = Document::load(&root, big.to_str().unwrap(), &pool).unwrap();
    assert_eq!(d.read_only, None);
    d.insert(0, &"q".repeat(12 * 1024 * 1024)).unwrap();
    let e = d.save(&root, big.to_str().unwrap(), &pool, SaveOpts::default());
    eprintln!("QA 17 MiB -> {e:?}");
    assert_eq!(std::fs::metadata(&big).unwrap().len(), EDIT_MAX);
    assert!(d.dirty);
    let n = std::fs::read_dir(&sub)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains(".agm-")
        })
        .count();
    assert_eq!(n, 0);
    assert_eq!(oks, 1, "solo uno debe ganar (el resto conflict)");
}

#[cfg(windows)]
fn sha_of(b: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

#[cfg(windows)]
#[test]
fn qa_windows_replacefilew() {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("carpeta con espacios ñ 日本");
    std::fs::create_dir(&sub).unwrap();
    let f = sub.join("arch ivo ñ.txt");
    std::fs::write(&f, "hola\r\n").unwrap();
    assert!(std::process::Command::new("attrib")
        .arg("+H")
        .arg(&f)
        .status()
        .unwrap()
        .success());
    let before = std::fs::metadata(&f).unwrap().file_attributes();
    let r = save_local(&f, b"nuevo\r\n", Some(&sha_of(b"hola\r\n")), false).unwrap();
    assert_eq!(std::fs::read(&f).unwrap(), b"nuevo\r\n");
    eprintln!(
        "QA attrs antes={before:#x} despues={:#x} size={}",
        std::fs::metadata(&f).unwrap().file_attributes(),
        r.size
    );
    assert_eq!(
        std::fs::metadata(&f).unwrap().file_attributes() & 0x2,
        0x2,
        "oculto conservado"
    );
    // abierto por otro proceso (solo FILE_SHARE_READ): el guardado falla y el original queda intacto
    let h = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&f)
        .unwrap();
    let e = save_local(&f, b"otro\r\n", Some(&sha_of(b"nuevo\r\n")), false);
    eprintln!("QA con handle abierto -> {e:?}");
    drop(h);
    assert_eq!(std::fs::read(&f).unwrap(), b"nuevo\r\n");
    let left = std::fs::read_dir(&sub)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains(".agm-")
        })
        .count();
    assert_eq!(left, 0);
}
