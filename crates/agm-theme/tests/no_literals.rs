//! NFR-9: `agm-ui` y `agm-app` no deben llevar colores ni medidas literales; todo sale de `agm-theme`.
//!
//! Detecta (por línea, ignorando comentarios `//`): `rgb(`/`rgba(`/`hsla(` con argumento numérico,
//! `0x…` de 6 u 8 dígitos, `px(<número>)`, `rems(<número>)` y argumento numérico directo en
//! `.text_size/.gap/.p*/.m*/.rounded*/.border*`. Las excepciones viven en `theme-allow.txt` con motivo.
//!
//! Story 21: MODO INFORME (`BLOCKING = false`): imprime el inventario (`cargo test -p agm-theme --test
//! no_literals -- --nocapture`) y solo exige que la lista de excepciones esté bien formada. La story 23
//! pasa `BLOCKING` a `true` (falla ante cualquier literal no exceptuado).
use std::fs;
use std::path::{Path, PathBuf};

const BLOCKING: bool = false;
const ROOTS: [&str; 2] = ["crates/agm-ui/src", "crates/agm-app/src"];

#[derive(Debug, Clone)]
struct Hit {
    file: String,
    line: usize,
    kind: &'static str,
    text: String,
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn starts_numeric(s: &str) -> bool {
    let s = s.trim_start();
    let mut it = s.chars();
    match it.next() {
        Some(c) if c.is_ascii_digit() => true,
        Some('.') => it.next().is_some_and(|c| c.is_ascii_digit()),
        _ => false,
    }
}

/// Texto del literal desde `start` hasta el cierre de paréntesis (o el final de línea).
fn call_text(line: &str, start: usize) -> String {
    let mut depth = 0;
    for (i, c) in line[start..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return line[start..start + i + 1].to_string();
                }
            }
            _ => {}
        }
    }
    line[start..].trim_end().to_string()
}

fn scan_line(code: &str) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    let b = code.as_bytes();
    // Hex de 6 u 8 dígitos.
    let mut i = 0;
    while let Some(p) = code[i..].find("0x") {
        let s = i + p;
        let prev_ok = s == 0 || !is_ident(code[..s].chars().next_back().unwrap());
        let digits = code[s + 2..].chars().take_while(|c| c.is_ascii_hexdigit()).count();
        let after = code[s + 2 + digits..].chars().next();
        if prev_ok && (digits == 6 || digits == 8) && !after.is_some_and(is_ident) {
            out.push(("hex", code[s..s + 2 + digits].to_string()));
        }
        i = s + 2;
    }
    // Llamadas `nombre(` cuyo primer argumento es numérico.
    for (name, kind) in [("px", "px"), ("rems", "rems"), ("rgb", "rgb"), ("rgba", "rgb"), ("hsla", "rgb")] {
        let pat = format!("{name}(");
        let mut i = 0;
        while let Some(p) = code[i..].find(&pat) {
            let s = i + p;
            let prev_ok = s == 0 || !is_ident(code[..s].chars().next_back().unwrap());
            let args = &code[s + pat.len()..];
            // `rgb(0x…)` ya cuenta como hex.
            if prev_ok && starts_numeric(args) && !args.trim_start().starts_with("0x") {
                out.push((kind, call_text(code, s)));
            }
            i = s + pat.len();
        }
    }
    // Argumento numérico directo en métodos de tamaño/espaciado/borde.
    let mut i = 0;
    while let Some(p) = code[i..].find('.') {
        let s = i + p + 1;
        i = s;
        let name: String = code[s..].chars().take_while(|c| is_ident(*c)).collect();
        let after = s + name.len();
        let sized = name == "text_size"
            || name == "gap"
            || name.starts_with("rounded")
            || name.starts_with("border")
            || (name.len() <= 2 && matches!(name.chars().next(), Some('p' | 'm')) && !name.is_empty());
        if sized && b.get(after) == Some(&b'(') && starts_numeric(&code[after + 1..]) {
            out.push(("tamaño", format!(".{name}{}", call_text(code, after))));
        }
    }
    out
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut es: Vec<_> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    es.sort();
    for p in es {
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
}

fn scan(root: &Path) -> Vec<Hit> {
    let mut files = Vec::new();
    for r in ROOTS {
        rust_files(&root.join(r), &mut files);
    }
    let mut hits = Vec::new();
    for f in files {
        let rel = f.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
        let src = fs::read_to_string(&f).unwrap();
        for (n, line) in src.lines().enumerate() {
            let code = line.split("//").next().unwrap();
            for (kind, text) in scan_line(code) {
                hits.push(Hit { file: rel.clone(), line: n + 1, kind, text });
            }
        }
    }
    hits
}

/// `(ruta, literal, motivo)` de `theme-allow.txt`.
fn allow_list() -> Vec<(String, String, String)> {
    let txt = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("theme-allow.txt")).unwrap();
    txt.lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
        .map(|(n, l)| {
            let parts: Vec<&str> = l.splitn(3, '|').map(str::trim).collect();
            assert!(parts.len() == 3 && parts.iter().all(|p| !p.is_empty()), "theme-allow.txt:{}: formato `ruta | literal | motivo` con motivo no vacío", n + 1);
            (parts[0].to_string(), parts[1].to_string(), parts[2].to_string())
        })
        .collect()
}

#[test]
fn el_detector_reconoce_cada_clase_de_literal() {
    let k = |s: &str| scan_line(s).into_iter().map(|(k, _)| k).collect::<Vec<_>>();
    assert_eq!(k("d.bg(rgb(0x262626))"), ["hex"]);
    assert_eq!(k("const A: u32 = 0x4f8cff80;"), ["hex"]);
    assert_eq!(k("x.h(px(24.)).w(px(.5))"), ["px", "px"]);
    assert_eq!(k("px(6. + d as f32 * 14.)"), ["px"]);
    assert_eq!(k("rems(1.5)"), ["rems"]);
    assert_eq!(k("rgba(0, 0, 0, 0.5)"), ["rgb"]);
    assert_eq!(k("hsla(0., 0., 0., 1.)"), ["rgb"]);
    assert_eq!(k("d.text_size(13.).gap(4.).rounded(2.).pl(3.)"), ["tamaño"; 4]);
    // No son literales.
    assert!(k("rgb(ACCENT) px(cw) px(gutter) .px_3() .gap_2() .text_size(sz) 0xFF 0x1234567 0xdead_beef").is_empty());
}

#[test]
fn informe_de_literales() {
    let root = workspace_root();
    let hits = scan(&root);
    let allow = allow_list();

    // Cada excepción debe coincidir con algo (sin entradas obsoletas).
    for (file, lit, motivo) in &allow {
        assert!(hits.iter().any(|h| &h.file == file && &h.text == lit), "theme-allow.txt: `{file} | {lit}` ya no coincide con ningún literal (motivo: {motivo})");
    }
    let excepted = |h: &Hit| allow.iter().find(|(f, l, _)| *f == h.file && *l == h.text);

    let pending: Vec<&Hit> = hits.iter().filter(|h| excepted(h).is_none()).collect();
    println!("== NFR-9: literales en agm-ui / agm-app ==");
    for h in &hits {
        match excepted(h) {
            Some((_, _, m)) => println!("EXCEPCION {}:{} [{}] {}  -- {}", h.file, h.line, h.kind, h.text, m),
            None => println!("PENDIENTE {}:{} [{}] {}", h.file, h.line, h.kind, h.text),
        }
    }
    for kind in ["hex", "px", "rems", "rgb", "tamaño"] {
        println!("  {kind}: {}", hits.iter().filter(|h| h.kind == kind).count());
    }
    let mut distinct: Vec<(&str, &str)> = hits.iter().map(|h| (h.file.as_str(), h.text.as_str())).collect();
    distinct.sort();
    distinct.dedup();
    println!("distintos (fichero, literal): {}", distinct.len());
    println!("TOTAL {} (exceptuados {}, pendientes de migrar {})", hits.len(), hits.len() - pending.len(), pending.len());

    if BLOCKING {
        assert!(pending.is_empty(), "{} literales sin exceptuar", pending.len());
    }
}
