//! NFR-9: `agm-ui`, `agm-app` y los colores de UI de `agm-core` no deben llevar colores ni medidas literales;
//! todo sale de `agm-theme`.
//!
//! El escáner limpia primero cada fichero (comentarios, contenido de cadenas/caracteres y bloques de test:
//! `#[cfg(test)] …{}` y `#[test] fn …{}`) y luego busca, también en llamadas partidas en varias líneas:
//! - `hex`: `0x…` de 6 u 8 dígitos.   - `tupla`: `(0x..,0x..,0x..)` y `rgb_h((n,n,n))`.
//! - `rgb`: `rgb(`/`rgba(`/`hsla(` con argumento numérico.   - `px`/`rems`: `px(<número>)`, `rems(<número>)`.
//! - `tamaño`: argumento numérico directo en `.text_size/.gap/.p*/.m*/.rounded*/.border*`.
//! - `escalón`: métodos de escalón fijo de GPUI (`.px_3()`, `.gap_2()`, `.rounded_sm()`, `.border_1()`,
//!   `.text_sm()`, `.w_4()`, `.gap_px()`, `.rounded()`…; no las fracciones `w_1_2` ni `full`/`auto`).
//! - `const`: `const/static NOMBRE: f32|f64 = <número…>`.
//!
//! Las excepciones viven en `theme-allow.txt` (`ruta | literal | contexto | motivo`) y se anclan a la LÍNEA: el
//! `contexto` es un fragmento de la línea del literal. Una excepción que ya no coincide con nada falla.
//!
//! Story 23: BLOQUEANTE (`BLOCKING = true`): falla ante cualquier literal pendiente; el informe del inventario sigue
//! disponible con `cargo test -p agm-theme --test no_literals -- --nocapture`.
use std::fs;
use std::path::{Path, PathBuf};

const BLOCKING: bool = true;
/// Directorios o ficheros. `agm-core/src/term.rs` define la paleta ANSI y `DEF_FG`/`DEF_BG` (colores de UI).
const ROOTS: [&str; 3] = [
    "crates/agm-ui/src",
    "crates/agm-app/src",
    "crates/agm-core/src/term.rs",
];
const KINDS: [&str; 11] = [
    "hex",
    "tupla",
    "rgb",
    "px",
    "rems",
    "tamaño",
    "escalón",
    "const",
    "nombre",
    "estructura",
    "let",
];

#[derive(Debug, Clone)]
struct Hit {
    file: String,
    line: usize,
    kind: &'static str,
    text: String,
    /// Línea original (recortada) donde está el literal; contra ella se casan los contextos de excepción.
    ctx: String,
}

#[derive(Debug, Clone)]
struct Allow {
    file: String,
    lit: String,
    ctx: String,
    motivo: String,
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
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

/// Sustituye por espacios (conservando saltos de línea y longitud) comentarios y el interior de cadenas y
/// caracteres, para que ni un `//` dentro de una cadena ni un `{` en un literal confundan el escáner.
fn sanitize(src: &str) -> String {
    let c: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());
    let blank = |ch: char| if ch == '\n' { '\n' } else { ' ' };
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        let nx = c.get(i + 1).copied();
        if ch == '/' && nx == Some('/') {
            while i < c.len() && c[i] != '\n' {
                out.push(' ');
                i += 1;
            }
        } else if ch == '/' && nx == Some('*') {
            let mut depth = 0;
            while i < c.len() {
                if c[i] == '/' && c.get(i + 1) == Some(&'*') {
                    depth += 1;
                    out.push_str("  ");
                    i += 2;
                } else if c[i] == '*' && c.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    out.push_str("  ");
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    out.push(blank(c[i]));
                    i += 1;
                }
            }
        } else if ch == 'r'
            && (nx == Some('"') || nx == Some('#'))
            && (i == 0 || !is_ident(c[i - 1]))
        {
            // Cadena cruda r"…" / r#"…"#.
            let mut j = i + 1;
            let mut hashes = 0;
            while c.get(j) == Some(&'#') {
                hashes += 1;
                j += 1;
            }
            if c.get(j) != Some(&'"') {
                out.push(ch);
                i += 1;
                continue;
            }
            for _ in i..=j {
                out.push(' ');
            }
            i = j + 1;
            while i < c.len() {
                if c[i] == '"' && (0..hashes).all(|k| c.get(i + 1 + k) == Some(&'#')) {
                    for _ in 0..=hashes {
                        out.push(' ');
                    }
                    i += hashes + 1;
                    break;
                }
                out.push(blank(c[i]));
                i += 1;
            }
        } else if ch == '"' {
            out.push('"');
            i += 1;
            while i < c.len() && c[i] != '"' {
                if c[i] == '\\' && i + 1 < c.len() {
                    out.push(' ');
                    i += 1;
                }
                out.push(blank(c[i]));
                i += 1;
            }
            if i < c.len() {
                out.push('"');
                i += 1;
            }
        } else if ch == '\'' {
            // Carácter (`'x'`, `'\n'`, `'\u{..}'`) frente a lifetime (`'a`).
            let close = if nx == Some('\\') {
                (i + 2..c.len().min(i + 12)).find(|&k| c[k] == '\'')
            } else if c.get(i + 2) == Some(&'\'') {
                Some(i + 2)
            } else {
                None
            };
            match close {
                Some(e) => {
                    out.push('\'');
                    for _ in i + 1..e {
                        out.push(' ');
                    }
                    out.push('\'');
                    i = e + 1;
                }
                None => {
                    out.push(ch);
                    i += 1;
                }
            }
        } else {
            out.push(ch);
            i += 1;
        }
    }
    out
}

/// Blanquea (conservando saltos de línea) los bloques de test: `#[cfg(test)]`/`#[test]` y el elemento que
/// adornan, hasta su `}` de cierre (o `;`). Opera sobre texto ya pasado por `sanitize`.
fn strip_tests(code: &str) -> String {
    let mut b: Vec<u8> = code.as_bytes().to_vec();
    for attr in ["#[cfg(test)]", "#[test]"] {
        let mut from = 0;
        while let Some(p) = code[from..].find(attr) {
            let start = from + p;
            let mut depth = 0usize;
            let mut end = code.len();
            let mut opened = false;
            for (k, ch) in code[start + attr.len()..].char_indices() {
                match ch {
                    ';' if !opened => {
                        end = start + attr.len() + k + 1;
                        break;
                    }
                    '{' => {
                        opened = true;
                        depth += 1;
                    }
                    '}' if opened => {
                        depth -= 1;
                        if depth == 0 {
                            end = start + attr.len() + k + 1;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            for x in &mut b[start..end] {
                if *x != b'\n' {
                    *x = b' ';
                }
            }
            from = end.max(start + attr.len());
        }
    }
    String::from_utf8(b).unwrap()
}

/// Texto de la llamada desde `start` hasta el cierre de paréntesis, con los blancos colapsados.
fn call_text(code: &str, start: usize) -> String {
    let mut depth = 0;
    let mut end = code.len();
    for (i, c) in code[start..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    end = start + i + 1;
                    break;
                }
            }
            _ => {}
        }
    }
    norm(&code[start..end])
}

fn norm(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("( ", "(")
        .replace(" )", ")")
}

fn is_step_suffix(s: &str) -> bool {
    if s == "px" {
        return true;
    }
    // `_0` es ausencia de medida (`min_w_0`, `size_0`…), no un tamaño.
    if s == "0" {
        return false;
    }
    let mut parts = s.splitn(2, 'p');
    let a = parts.next().unwrap_or("");
    let b = parts.next();
    !a.is_empty()
        && a.chars().all(|c| c.is_ascii_digit())
        && b.is_none_or(|b| !b.is_empty() && b.chars().all(|c| c.is_ascii_digit()))
}

/// Métodos de escalón fijo de GPUI que fijan un tamaño, espaciado, radio, borde o cuerpo de texto.
fn is_step_method(name: &str, empty_args: bool) -> bool {
    const PREFIXES: [&str; 36] = [
        "p", "px", "py", "pt", "pb", "pl", "pr", "m", "mx", "my", "mt", "mb", "ml", "mr", "gap",
        "gap_x", "gap_y", "w", "h", "size", "min_w", "min_h", "max_w", "max_h", "top", "left",
        "right", "bottom", "inset", "inset_x", "inset_y", "space_x", "space_y", "border",
        "border_t", "border_b",
    ];
    const MORE: [&str; 4] = ["border_l", "border_r", "border_x", "border_y"];
    if PREFIXES.iter().chain(MORE.iter()).any(|p| {
        name.strip_prefix(p)
            .and_then(|r| r.strip_prefix('_'))
            .is_some_and(is_step_suffix)
    }) {
        return true;
    }
    if let Some(r) = name.strip_prefix("text_") {
        return matches!(
            r,
            "xs" | "sm" | "base" | "lg" | "xl" | "2xl" | "3xl" | "4xl" | "5xl"
        );
    }
    if let Some(r) = name.strip_prefix("rounded") {
        if r.is_empty() {
            return empty_args;
        }
        let r = ["_tl", "_tr", "_bl", "_br", "_t", "_b", "_l", "_r"]
            .iter()
            .find_map(|s| r.strip_prefix(s))
            .unwrap_or(r);
        return r.is_empty() && empty_args
            || matches!(r, "_xs" | "_sm" | "_md" | "_lg" | "_xl" | "_2xl" | "_3xl");
    }
    false
}

/// `(offset, clase, texto)` de cada literal del código ya limpio.
fn scan_code(code: &str) -> Vec<(usize, &'static str, String)> {
    let mut out: Vec<(usize, &'static str, String)> = Vec::new();
    let b = code.as_bytes();
    // Hex de 6 u 8 dígitos.
    let mut i = 0;
    while let Some(p) = code[i..].find("0x") {
        let s = i + p;
        let prev_ok = s == 0 || !is_ident(code[..s].chars().next_back().unwrap());
        let digits = code[s + 2..]
            .chars()
            .take_while(|c| c.is_ascii_hexdigit())
            .count();
        let after = code[s + 2 + digits..].chars().next();
        if prev_ok && (digits == 6 || digits == 8) && !after.is_some_and(is_ident) {
            out.push((s, "hex", code[s..s + 2 + digits].to_string()));
        }
        i = s + 2;
    }
    // Tuplas de bytes `(0x..,0x..,0x..)`.
    for (s, _) in code.match_indices('(') {
        let inner_end = match code[s + 1..].find(')') {
            Some(e) => s + 1 + e,
            None => continue,
        };
        let parts: Vec<&str> = code[s + 1..inner_end].split(',').map(str::trim).collect();
        let byte = |p: &str| {
            p.strip_prefix("0x").is_some_and(|h| {
                (1..=2).contains(&h.len()) && h.chars().all(|c| c.is_ascii_hexdigit())
            })
        };
        if parts.len() == 3 && parts.iter().all(|p| byte(p)) {
            out.push((s, "tupla", norm(&code[s..=inner_end])));
        }
    }
    // Llamadas `nombre(` cuyo primer argumento es numérico.
    for (name, kind) in [
        ("px", "px"),
        ("relative", "px"),
        ("rems", "rems"),
        ("rgb", "rgb"),
        ("rgba", "rgb"),
        ("hsla", "rgb"),
        ("rgb_h", "tupla"),
    ] {
        let pat = format!("{name}(");
        let mut i = 0;
        while let Some(p) = code[i..].find(&pat) {
            let s = i + p;
            let prev_ok = s == 0 || !is_ident(code[..s].chars().next_back().unwrap());
            let args = &code[s + pat.len()..];
            // `rgb_h((0x..,..))` ya cuenta como tupla de bytes; aquí solo las tuplas decimales.
            let tuple_arg = name == "rgb_h"
                && args
                    .trim_start()
                    .strip_prefix('(')
                    .is_some_and(starts_numeric)
                && !call_text(code, s).contains("0x");
            // `rgb(0x…)` y `rgb_h(0x…)` ya cuentan como hex.
            let numeric = starts_numeric(args) && !args.trim_start().starts_with("0x");
            if prev_ok && (tuple_arg || (name != "rgb_h" && numeric)) {
                out.push((s, kind, call_text(code, s)));
            }
            i = s + pat.len();
        }
    }
    // Colores con nombre de GPUI (`white()`, `red()`, `opaque_grey(..)`, `transparent_black()`…): colores fuera del tema.
    for name in [
        "white",
        "black",
        "red",
        "green",
        "blue",
        "yellow",
        "transparent_black",
        "transparent_white",
        "opaque_grey",
    ] {
        let pat = format!("{name}(");
        for (s, _) in code.match_indices(&pat) {
            let prev = code[..s].chars().next_back();
            if prev.is_none_or(|c| !is_ident(c) && c != '.') {
                out.push((s, "nombre", call_text(code, s)));
            }
        }
    }
    // Literales de estructura `Hsla { h: 0.1, .. }` / `Rgba { r: .., .. }`.
    for ty in ["Hsla", "Rgba"] {
        let pat = format!("{ty} {{");
        for (s, _) in code.match_indices(&pat) {
            if s > 0 && is_ident(code[..s].chars().next_back().unwrap()) {
                continue;
            }
            let body_start = s + pat.len();
            let body = &code[body_start
                ..body_start
                    + code[body_start..]
                        .find('}')
                        .unwrap_or(code.len() - body_start)];
            let numeric_field = body.split(',').any(|f| {
                f.split_once(':').is_some_and(|(k, v)| {
                    matches!(k.trim(), "h" | "s" | "l" | "a" | "r" | "g" | "b") && starts_numeric(v)
                })
            });
            if numeric_field {
                out.push((s, "estructura", format!("{ty} {{{}", norm(body))));
            }
        }
    }
    // `let [mut] x [: f32] = <decimal>;` (medida o color suelto que luego entra en `px(x)`): solo con parte decimal.
    for (s, _) in code.match_indices("let ") {
        if s > 0 && is_ident(code[..s].chars().next_back().unwrap()) {
            continue;
        }
        let rest = code[s + 4..]
            .trim_start()
            .trim_start_matches("mut ")
            .trim_start();
        let name: String = rest.chars().take_while(|c| is_ident(*c)).collect();
        let tail = rest[name.len()..].trim_start();
        let tail = tail
            .strip_prefix(':')
            .map(|t| {
                t.trim_start()
                    .trim_start_matches("f32")
                    .trim_start()
                    .trim_start_matches("f64")
                    .trim_start()
            })
            .unwrap_or(tail);
        let Some(val) = tail.strip_prefix('=') else {
            continue;
        };
        let num: String = val
            .trim_start()
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        let end = val.trim_start()[num.len()..].trim_start().chars().next();
        if num.contains('.') && num.chars().any(|c| c.is_ascii_digit()) && matches!(end, Some(';'))
        {
            out.push((
                s,
                "let",
                norm(&code[s..s + code[s..].find(';').unwrap_or(code.len() - s)]),
            ));
        }
    }
    // Métodos de tamaño/espaciado/borde: argumento numérico directo o escalón fijo de GPUI.
    let mut i = 0;
    while let Some(p) = code[i..].find('.') {
        let s = i + p + 1;
        i = s;
        let name: String = code[s..].chars().take_while(|c| is_ident(*c)).collect();
        let after = s + name.len();
        if b.get(after) != Some(&b'(') {
            continue;
        }
        let rest = &code[after + 1..];
        let sized = name == "text_size"
            || name == "gap"
            || name.starts_with("rounded")
            || name.starts_with("border")
            || (name.len() <= 2
                && matches!(name.chars().next(), Some('p' | 'm'))
                && !name.is_empty());
        if sized && starts_numeric(rest) {
            out.push((
                s - 1,
                "tamaño",
                format!(".{name}{}", call_text(code, after)),
            ));
        } else if is_step_method(&name, rest.trim_start().starts_with(')')) {
            out.push((s - 1, "escalón", format!(".{name}()")));
        }
    }
    // `const/static NOMBRE: f32|f64 = <número…>;`
    for kw in ["const ", "static "] {
        for (s, _) in code.match_indices(kw) {
            if s > 0 && is_ident(code[..s].chars().next_back().unwrap()) {
                continue;
            }
            let rest = &code[s + kw.len()..];
            let name: String = rest.chars().take_while(|c| is_ident(*c)).collect();
            let tail = rest[name.len()..].trim_start();
            let Some(tail) = tail.strip_prefix(':') else {
                continue;
            };
            let tail = tail.trim_start();
            let ty = if tail.starts_with("f32") {
                "f32"
            } else if tail.starts_with("f64") {
                "f64"
            } else {
                continue;
            };
            let Some(val) = tail[ty.len()..].trim_start().strip_prefix('=') else {
                continue;
            };
            if starts_numeric(val) {
                let stmt = &code[s..s + code[s..].find(';').unwrap_or(code.len() - s)];
                out.push((s, "const", norm(stmt)));
            }
        }
    }
    out.sort_by_key(|h| h.0);
    out
}

/// Limpia `src` y devuelve `(línea 1-based, clase, texto)` de cada literal.
fn scan_str(src: &str) -> Vec<(usize, &'static str, String)> {
    let code = strip_tests(&sanitize(src));
    scan_code(&code)
        .into_iter()
        .map(|(o, k, t)| (code[..o].matches('\n').count() + 1, k, t))
        .collect()
}

fn rust_files(path: &Path, out: &mut Vec<PathBuf>) {
    if path.is_file() {
        out.push(path.to_path_buf());
        return;
    }
    let mut es: Vec<_> = fs::read_dir(path)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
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
        let rel = f
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let src = fs::read_to_string(&f).unwrap();
        let lines: Vec<&str> = src.lines().collect();
        for (line, kind, text) in scan_str(&src) {
            let ctx = lines
                .get(line - 1)
                .map(|l| l.trim().to_string())
                .unwrap_or_default();
            hits.push(Hit {
                file: rel.clone(),
                line,
                kind,
                text,
                ctx,
            });
        }
    }
    hits
}

/// Interpreta el texto de `theme-allow.txt`: `ruta | literal | contexto | motivo` (los cuatro no vacíos).
fn parse_allow(txt: &str) -> Vec<Allow> {
    txt.lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
        .map(|(n, l)| {
            let p: Vec<&str> = l.splitn(4, '|').map(str::trim).collect();
            assert!(p.len() == 4 && p.iter().all(|x| !x.is_empty()), "theme-allow.txt:{}: formato `ruta | literal | contexto | motivo` con todo no vacío", n + 1);
            Allow { file: p[0].into(), lit: p[1].into(), ctx: p[2].into(), motivo: p[3].into() }
        })
        .collect()
}

fn allow_list() -> Vec<Allow> {
    parse_allow(
        &fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("theme-allow.txt")).unwrap(),
    )
}

/// Excepción que cubre este literal: mismo fichero, mismo literal y el contexto aparece en SU línea.
fn excepted<'a>(h: &Hit, allow: &'a [Allow]) -> Option<&'a Allow> {
    allow
        .iter()
        .find(|a| a.file == h.file && a.lit == h.text && h.ctx.contains(&a.ctx))
}

/// Excepciones que ya no cubren ningún literal.
fn obsolete<'a>(hits: &[Hit], allow: &'a [Allow]) -> Vec<&'a Allow> {
    allow
        .iter()
        .filter(|a| {
            !hits
                .iter()
                .any(|h| excepted(h, std::slice::from_ref(a)).is_some())
        })
        .collect()
}

fn kinds(src: &str) -> Vec<&'static str> {
    scan_str(src).into_iter().map(|(_, k, _)| k).collect()
}

#[test]
fn el_detector_reconoce_cada_clase_de_literal() {
    let k = kinds;
    assert_eq!(k("d.bg(rgb(0x262626))"), ["hex"]);
    assert_eq!(k("const A: u32 = 0x4f8cff80;"), ["hex"]);
    assert_eq!(k("x.h(px(24.)).w(px(.5))"), ["px", "px"]);
    assert_eq!(k("px(6. + d as f32 * 14.)"), ["px"]);
    assert_eq!(k("rems(1.5)"), ["rems"]);
    assert_eq!(k("rgba(0, 0, 0, 0.5)"), ["rgb"]);
    assert_eq!(k("hsla(0., 0., 0., 1.)"), ["rgb"]);
    assert_eq!(
        k("d.text_size(13.).gap(4.).rounded(2.).pl(3.)"),
        ["tamaño"; 4]
    );
    // No son literales.
    assert!(k("rgb(ACCENT) px(cw) px(gutter) .text_size(sz) 0xFF 0x1234567 0xdead_beef .gap_full() .w_1_2() .w_full() .min_w_0() .size_0()").is_empty());
    assert!(k("const N: usize = 4; const C: f32 = ROW_H * 2.; let x = (1, 2, 3); .rounded_full() .rounded_none()").is_empty());
}

#[test]
fn el_detector_ve_nombres_estructuras_relative_y_let() {
    assert_eq!(
        kinds("d.bg(gpui::white()).text_color(red()).bg(opaque_grey(0.5, 1.))"),
        ["nombre"; 3]
    );
    assert_eq!(
        kinds("Hsla { h: 0.1, s: 0.2, l: 0.3, a: 1.0 }"),
        ["estructura"]
    );
    assert_eq!(
        kinds("Rgba { r: 0.1, g: 0., b: 0., a: 1. }"),
        ["estructura"]
    );
    assert_eq!(kinds("d.top(relative(0.25))"), ["px"]);
    assert_eq!(kinds("let w = 7.0; let mut h: f32 = 3.5;"), ["let", "let"]);
    // No: tipos de retorno, funciones, enteros, expresiones.
    assert!(kinds("fn c(x: u32) -> Hsla { x } fn px(v: f32) -> Pixels { v } let n = 7; let a = b * 2.0; let r = relative(f); .white() blacklist(1.)").is_empty());
}

#[test]
fn el_detector_ve_escalones_de_gpui() {
    let m = |s: &str| {
        scan_str(s)
            .into_iter()
            .map(|(_, k, t)| (k, t))
            .collect::<Vec<_>>()
    };
    for s in [
        ".px_3()",
        ".p_3()",
        ".py_1()",
        ".gap_2()",
        ".gap_px()",
        ".rounded_sm()",
        ".rounded_md()",
        ".rounded()",
        ".rounded_t_lg()",
        ".border_1()",
        ".border_b_2()",
        ".text_sm()",
        ".w_4()",
        ".h_6()",
        ".ml_2()",
        ".p_0p5()",
        ".gap_x_1p5()",
        ".size_8()",
        ".text_2xl()",
    ] {
        assert_eq!(m(&format!("d{s}")), [("escalón", s.to_string())], "{s}");
    }
    // Varios en una cadena de métodos.
    assert_eq!(
        kinds("div().px_3().gap_2().rounded_sm().border_1().text_sm()"),
        ["escalón"; 5]
    );
}

#[test]
fn el_detector_ve_constantes_tuplas_y_llamadas_partidas() {
    assert_eq!(scan_str("const ROW_H: f32 = 22.;")[0].1, "const");
    assert_eq!(
        scan_str("const ROW_H: f32 = 22.;")[0].2,
        "const ROW_H: f32 = 22."
    );
    assert_eq!(
        kinds("pub const COL_W: f64 = 7.9; static H: f32 = 40.0;"),
        ["const", "const"]
    );
    assert_eq!(
        kinds("pub const DEF_FG: Rgb3 = (0xcc, 0xcc, 0xcc);"),
        ["tupla"]
    );
    assert_eq!(
        kinds("(0x0c, 0x0c, 0x0c), (0xc5, 0x0f, 0x1f),"),
        ["tupla", "tupla"]
    );
    assert_eq!(kinds("rgb_h((0x88, 0x88, 0x88))"), ["tupla"]);
    assert_eq!(kinds("rgb_h((136, 136, 136))"), ["tupla"]);
    assert_eq!(kinds("rgb_h(c)"), Vec::<&str>::new());
    // `px(` con el número en la línea siguiente.
    let s = "d.w(px(\n    5.\n))";
    assert_eq!(scan_str(s), [(1, "px", "px(5.)".to_string())]);
    // La línea es la del literal.
    assert_eq!(scan_str("a\n\nb.px_3()")[0].0, 3);
}

#[test]
fn el_detector_ignora_tests_comentarios_y_cadenas() {
    let src = "fn ok() {}\n#[cfg(test)]\nmod tests {\n    use super::*;\n    #[test]\n    fn t() {\n        let c = color(0xD9A07A); px(4.0); .px_3();\n        let s = \"{\";\n    }\n}\nfn tras() { px(9.) }\n";
    assert_eq!(scan_str(src), [(11, "px", "px(9.)".to_string())]);
    assert!(kinds("// px(3.) 0xD9A07A\n/* .px_3() */ let s = \"px(4.) 0x111111\"; let r = r#\"px(1.)\"#; let c = '{';").is_empty());
    // `#[test]` suelto fuera de un módulo de test.
    assert_eq!(
        kinds("#[test]\nfn t() { px(1.) }\nfn u() { px(2.) }"),
        ["px"]
    );
    // Una llave en un carácter o cadena no desbalancea el bloque de test.
    assert_eq!(kinds("#[cfg(test)]\nmod t { fn a() { let c = '}'; let s = \"}\"; px(1.) } }\nfn z() { px(2.) }"), ["px"]);
}

#[test]
fn las_excepciones_se_anclan_a_la_linea_y_las_obsoletas_se_detectan() {
    let allow =
        parse_allow("a.rs | px(1.) | thickness: px(1.) | grosor de línea de celda\n# comentario\n");
    let hit = |ctx: &str| Hit {
        file: "a.rs".into(),
        line: 1,
        kind: "px",
        text: "px(1.)".into(),
        ctx: ctx.into(),
    };
    // Cubre la línea con el contexto, no un `px(1.)` nuevo en otra línea del mismo fichero.
    assert!(excepted(
        &hit("underline: UnderlineStyle { thickness: px(1.), .. }"),
        &allow
    )
    .is_some());
    assert!(excepted(&hit("let borde = px(1.);"), &allow).is_none());
    // Otro fichero: no cubre.
    let mut otro = hit("thickness: px(1.)");
    otro.file = "b.rs".into();
    assert!(excepted(&otro, &allow).is_none());
    // Obsoleta: no hay ningún literal que case.
    assert_eq!(obsolete(&[hit("let borde = px(1.);")], &allow).len(), 1);
    assert!(obsolete(&[hit("thickness: px(1.)")], &allow).is_empty());
}

#[test]
#[should_panic(expected = "formato")]
fn una_excepcion_sin_motivo_no_se_admite() {
    parse_allow("a.rs | px(1.) | thickness: px(1.) |");
}

#[test]
fn informe_de_literales() {
    let root = workspace_root();
    let hits = scan(&root);
    let allow = allow_list();

    // Cada excepción debe coincidir con algo (sin entradas obsoletas).
    let viejas = obsolete(&hits, &allow);
    assert!(
        viejas.is_empty(),
        "theme-allow.txt: excepciones obsoletas (no coinciden con ningún literal): {:?}",
        viejas
            .iter()
            .map(|a| format!("{} | {} | {} (motivo: {})", a.file, a.lit, a.ctx, a.motivo))
            .collect::<Vec<_>>()
    );

    let pending: Vec<&Hit> = hits
        .iter()
        .filter(|h| excepted(h, &allow).is_none())
        .collect();
    println!("== NFR-9: literales en agm-ui / agm-app / agm-core (term.rs) ==");
    for h in &hits {
        match excepted(h, &allow) {
            Some(a) => println!(
                "EXCEPCION {}:{} [{}] {}  -- {}",
                h.file, h.line, h.kind, h.text, a.motivo
            ),
            None => println!("PENDIENTE {}:{} [{}] {}", h.file, h.line, h.kind, h.text),
        }
    }
    println!("-- por clase (total / pendientes) --");
    for kind in KINDS {
        let n = hits.iter().filter(|h| h.kind == kind).count();
        let p = pending.iter().filter(|h| h.kind == kind).count();
        println!("  {kind}: {n} / {p}");
    }
    println!("-- por fichero (total / pendientes) --");
    let mut files: Vec<&str> = hits.iter().map(|h| h.file.as_str()).collect();
    files.dedup();
    for f in files {
        let n = hits.iter().filter(|h| h.file == f).count();
        let p = pending.iter().filter(|h| h.file == f).count();
        println!("  {f}: {n} / {p}");
    }
    let mut distinct: Vec<(&str, &str)> = hits
        .iter()
        .map(|h| (h.file.as_str(), h.text.as_str()))
        .collect();
    distinct.sort();
    distinct.dedup();
    println!("distintos (fichero, literal): {}", distinct.len());
    println!(
        "TOTAL {} (exceptuados {}, pendientes de migrar {})",
        hits.len(),
        hits.len() - pending.len(),
        pending.len()
    );

    if BLOCKING {
        assert!(
            pending.is_empty(),
            "{} literales sin exceptuar",
            pending.len()
        );
    }
}
