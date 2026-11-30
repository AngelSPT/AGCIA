//! Story 99 (S275): `dark()` es solo para tests y ejemplos; el código de producción usa `agm_theme::active()` (o
//! `cx.theme()`). Si queda una llamada, al conmutar de tema esa parte de la UI se quedaría en Oscuro (R75).
use std::path::{Path, PathBuf};

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// Usos de `dark` en el código de producción de `src/` (todo lo anterior al primer `#[cfg(test)]` de columna 0).
fn offenders(src: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for (i, l) in src.lines().enumerate() {
        if l.starts_with("#[cfg(test)]") {
            break;
        }
        let t = l.trim_start();
        if t.starts_with("//") {
            continue;
        }
        if t.contains("dark()") || t.contains("agm_theme::dark") {
            out.push((i + 1, l.to_string()));
        }
    }
    out
}

#[test]
fn el_detector_distingue_produccion_de_tests() {
    let src = "fn a() { let t = agm_theme::dark(); }\n// dark() en comentario\n#[cfg(test)]\nmod t { fn x() { dark(); } }\n";
    assert_eq!(offenders(src).len(), 1);
    assert_eq!(offenders("let f = agm_theme::dark;").len(), 1);
    assert!(offenders("#[cfg(test)]\nfn x(){ dark(); }").is_empty());
}

#[test]
fn no_hay_dark_en_codigo_de_produccion() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    for e in std::fs::read_dir(&crates).expect("crates/").flatten() {
        if e.file_name() == "agm-theme" {
            continue;
        }
        rust_files(&e.path().join("src"), &mut files);
    }
    assert!(
        files.len() > 20,
        "no se encontraron fuentes ({})",
        files.len()
    );
    let mut bad = Vec::new();
    for f in files {
        let src = std::fs::read_to_string(&f).unwrap_or_default();
        for (n, l) in offenders(&src) {
            bad.push(format!("{}:{n}: {}", f.display(), l.trim()));
        }
    }
    assert!(
        bad.is_empty(),
        "dark() en producción (usa active()):\n{}",
        bad.join("\n")
    );
}
