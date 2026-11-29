//! QA story 34 (ronda 1): sondeos adversariales del barrido O6, del `noent` O5 y de deshacer/rehacer.
use agm_core::editor::*;
use std::path::Path;

fn doc(b: &[u8]) -> Document {
    Document::from_bytes(b, false, b.len() as u64)
}

fn mk(dir: &Path, name: &str, age_secs: u64) {
    let p = dir.join(name);
    std::fs::write(&p, b"basura").unwrap();
    let t = std::time::SystemTime::now() - std::time::Duration::from_secs(age_secs);
    std::fs::File::options()
        .write(true)
        .open(&p)
        .unwrap()
        .set_modified(t)
        .unwrap();
}

/// Nombres parecidos a un temporal propio: solo debe desaparecer el temporal huérfano del MISMO fichero.
fn nombres_parecidos(dir: &Path, old: u64) -> (Vec<&'static str>, &'static str) {
    let ajenos = vec![
        ".a.txt.agm-4194303-1.tmp.bak", // no termina en .tmp
        ".a.txt.agm-.tmp",              // sin pid
        "a.txt.agm-4194303-1.tmp",      // sin punto inicial
        ".b.txt.agm-4194303-1.tmp",     // otro fichero
        ".a.txt2.agm-4194303-1.tmp",    // prefijo parecido
        ".a.txt.agm-4194303-1.TMP",     // mayúsculas
        "mi-nota.agm-4194303-1.tmp",    // fichero del usuario
    ];
    for n in &ajenos {
        mk(dir, n, old);
    }
    mk(dir, ".a.txt.agm-4194303-7.tmp", old); // el único barrible
                                              // contrivados (se informan, no se exigen): pid no numérico y temporal de un fichero llamado como un temporal
    mk(dir, ".a.txt.agm-abc-1.tmp", old);
    mk(dir, ".a.txt.agm-4194303-1.tmp.agm-4194303-2.tmp", old);
    (ajenos, ".a.txt.agm-4194303-7.tmp")
}

#[cfg(unix)]
#[test]
#[ignore = "requiere target/debug/agm-helper"]
fn qa_barrido_helper_no_borra_ajenos() {
    use agm_core::helper_client::HelperClient;
    use agm_core::tree::{HelperPool, Root};
    let bin = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/debug/agm-helper").to_string();
    let pool = HelperPool::with_spawner(Box::new(move |_| {
        HelperClient::spawn_isolated(&bin, "qa34")
    }));
    let d = tempfile::Builder::new().prefix("qa34-").tempdir().unwrap();
    let f = d.path().join("a.txt");
    std::fs::write(&f, "uno\n").unwrap();
    let (ajenos, barrible) = nombres_parecidos(d.path(), 600);
    // un directorio y un symlink con nombre de temporal huérfano
    std::fs::create_dir(d.path().join(".a.txt.agm-4194303-8.tmp")).unwrap();
    let victima = d.path().join("victima.txt");
    std::fs::write(&victima, "no me borres").unwrap();
    std::os::unix::fs::symlink(&victima, d.path().join(".a.txt.agm-4194303-9.tmp")).unwrap();
    let root = Root::Wsl {
        distro: "t".into(),
        path: d.path().to_string_lossy().into(),
    };
    let p = f.to_str().unwrap();
    let mut doc = Document::load(&root, p, &pool).unwrap();
    doc.insert(0, "X").unwrap();
    doc.save(&root, p, &pool, SaveOpts::default()).unwrap();
    assert!(
        !d.path().join(barrible).exists(),
        "el huérfano del mismo fichero debe barrerse"
    );
    for n in ajenos {
        assert!(
            d.path().join(n).exists(),
            "se borró un fichero que NO es un temporal propio: {n}"
        );
    }
    assert!(
        d.path().join(".a.txt.agm-4194303-8.tmp").is_dir(),
        "directorio con nombre de temporal"
    );
    assert_eq!(
        std::fs::read_to_string(&victima).unwrap(),
        "no me borres",
        "el destino de un symlink no se toca"
    );
    for n in [
        ".a.txt.agm-abc-1.tmp",
        ".a.txt.agm-4194303-1.tmp.agm-4194303-2.tmp",
    ] {
        eprintln!("QA contrivado {n}: existe={}", d.path().join(n).exists());
    }
    eprintln!(
        "QA barrido helper: symlink con nombre de temporal sigue existiendo = {}",
        std::fs::symlink_metadata(d.path().join(".a.txt.agm-4194303-9.tmp")).is_ok()
    );
}

#[test]
fn qa_barrido_local_no_borra_ajenos() {
    let d = tempfile::Builder::new().prefix("qa34-").tempdir().unwrap();
    let f = d.path().join("a.txt");
    std::fs::write(&f, "uno\n").unwrap();
    // Windows: > 1 h de antigüedad; uno de 10 min NO debe barrerse
    let (ajenos, barrible) = nombres_parecidos(d.path(), 7200);
    mk(d.path(), ".a.txt.agm-4194303-3.tmp", 600);
    let sha = {
        use sha2::{Digest, Sha256};
        Sha256::digest(b"uno\n")
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    };
    save_local(&f, b"dos\n", Some(&sha), false).unwrap();
    assert!(
        !d.path().join(barrible).exists(),
        "el huérfano viejo del mismo fichero debe barrerse"
    );
    assert!(
        d.path().join(".a.txt.agm-4194303-3.tmp").exists(),
        "uno de 10 min podría estar en vuelo: no se barre"
    );
    // el barrido de Windows no valida el pid (solo prefijo, `.tmp` y 1 h): `.a.txt.agm-.tmp` también cae (informativo)
    for n in ajenos {
        if n == ".a.txt.agm-.tmp" {
            eprintln!("QA local {n}: existe={}", d.path().join(n).exists());
            continue;
        }
        assert!(
            d.path().join(n).exists(),
            "se borró un fichero que NO es un temporal propio: {n}"
        );
    }
    for n in [
        ".a.txt.agm-abc-1.tmp",
        ".a.txt.agm-4194303-1.tmp.agm-4194303-2.tmp",
    ] {
        eprintln!(
            "QA local contrivado {n}: existe={}",
            d.path().join(n).exists()
        );
    }
}

/// Un helper ANTERIOR no envía `code: noent`. Con `QA34_OLD_HELPER=/ruta` se usa ese binario.
#[cfg(unix)]
#[test]
#[ignore = "requiere helper; QA34_OLD_HELPER opcional"]
fn qa_sobrescribir_fichero_borrado() {
    use agm_core::helper_client::HelperClient;
    use agm_core::tree::{HelperPool, Root};
    let bin = std::env::var("QA34_OLD_HELPER").unwrap_or_else(|_| {
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/debug/agm-helper").to_string()
    });
    eprintln!("QA helper = {bin}");
    let pool = HelperPool::with_spawner(Box::new(move |_| {
        HelperClient::spawn_isolated(&bin, "qa34")
    }));
    let d = tempfile::Builder::new().prefix("qa34-").tempdir().unwrap();
    let f = d.path().join("a.txt");
    std::fs::write(&f, "uno\n").unwrap();
    let root = Root::Wsl {
        distro: "t".into(),
        path: d.path().to_string_lossy().into(),
    };
    let p = f.to_str().unwrap();
    let mut doc = Document::load(&root, p, &pool).unwrap();
    doc.insert(0, "X").unwrap();
    std::fs::remove_file(&f).unwrap();
    let r1 = doc.save(&root, p, &pool, SaveOpts::default());
    eprintln!("QA guardar con el fichero borrado -> {r1:?}");
    assert!(matches!(r1, Err(SaveError::Conflict(_))));
    let r2 = doc.save(
        &root,
        p,
        &pool,
        SaveOpts {
            overwrite: true,
            ..Default::default()
        },
    );
    eprintln!("QA sobrescribir con el fichero borrado -> {r2:?}");
    assert!(r2.is_ok(), "{r2:?}");
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "Xuno\n");
}

/// Propiedad: deshacer todo vuelve al texto original, rehacer todo al final.
#[test]
fn qa_deshacer_rehacer_aleatorio() {
    let mut seed: u64 = 0x9E3779B97F4A7C15;
    let mut rnd = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let textos = [
        "a", "bc", "\n", "ñ", "日本", "😀", "x\ny", "\r\n", "  ", "\t",
    ];
    for caso in 0..300 {
        let base = if caso % 3 == 0 {
            "hola\r\nmundo\r\n"
        } else if caso % 3 == 1 {
            "línea 😀 日本\nfin"
        } else {
            ""
        };
        let mut d = doc(base.as_bytes());
        let orig = d.text();
        for _ in 0..rnd(40) + 1 {
            let n = d.len_chars();
            let a = rnd(n + 1);
            let b = if rnd(2) == 0 { a } else { (a + rnd(4)).min(n) };
            let t = if rnd(3) == 0 {
                ""
            } else {
                textos[rnd(textos.len())]
            };
            d.replace(a..b, t).unwrap();
        }
        let fin = d.text();
        let mut pasos = 0;
        while d.undo().is_some() {
            pasos += 1;
        }
        assert_eq!(d.text(), orig, "caso {caso}: deshacer todo ({pasos} pasos)");
        while d.redo().is_some() {}
        assert_eq!(d.text(), fin, "caso {caso}: rehacer todo");
        let _ = d.to_bytes(SaveOpts::default());
    }
}
