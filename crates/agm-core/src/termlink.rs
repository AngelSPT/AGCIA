//! Story 80 (FR-65/67/69, architecture §13.2/§13.5): detector PURO de rutas y URLs en el texto de la terminal.
//! Sin GPUI ni E/S: `detect` trabaja sobre UNA línea lógica (`&[char]`) y el índice del carácter bajo el puntero;
//! `variants` normaliza a rutas POSIX absolutas de WSL; `target_for` convierte el veredicto en un [`Target`] que la
//! UI abre (visor, árbol o navegador). La existencia la comprueba otra capa (story 81): aquí nunca se toca el disco.
use crate::model;
use crate::shellopen;
use crate::tree::Root;

/// Longitudes máximas (caracteres).
const MAX_PATH: usize = 1024;
const MAX_QUOTED: usize = 512;
/// Variantes máximas por candidato.
const MAX_VARIANTS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Path,
    Url,
}

/// Candidato bajo el puntero. `start..end` (índices de carácter) es lo que se subraya: ruta + sufijo pegado `:L:C`
/// (no la prosa `(línea 12)`). `raw` es la ruta (sin sufijo) o la URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cand {
    pub start: usize,
    pub end: usize,
    pub kind: Kind,
    pub raw: String,
    pub line: Option<u32>,
    pub col: Option<u32>,
}

// ---------------------------------------------------------------------------------------------- gramática

fn is_delim(c: char) -> bool {
    c.is_whitespace()
        || c.is_control()
        || matches!(c, '"' | '\'' | '`' | '<' | '>' | '|' | '«' | '»')
}

fn is_closer(c: char) -> bool {
    matches!(c, ')' | ']' | '}')
}

fn opener_of(c: char) -> Option<char> {
    match c {
        ')' => Some('('),
        ']' => Some('['),
        '}' => Some('{'),
        _ => None,
    }
}

fn starts_with_ci(s: &[char], pre: &str) -> bool {
    let n = pre.chars().count();
    s.len() >= n
        && s.iter()
            .zip(pre.chars())
            .all(|(a, b)| a.to_ascii_lowercase() == b)
}

fn has_url_scheme(s: &[char]) -> bool {
    starts_with_ci(s, "http://") || starts_with_ci(s, "https://")
}

/// ¿El último carácter (un cierre) tiene su apertura sin cerrar dentro de `s`?
fn last_closer_balanced(s: &[char]) -> bool {
    let Some(&last) = s.last() else { return false };
    let Some(op) = opener_of(last) else {
        return false;
    };
    let opens = s.iter().filter(|&&c| c == op).count();
    let closes = s[..s.len() - 1].iter().filter(|&&c| c == last).count();
    opens > closes
}

/// Dónde cortar a la izquierda un opener: `(k, envoltorio)`. Si queda un opener sin cerrar, el más interno (`Read(ruta`);
/// si todo está balanceado, el primer opener precedido solo por un identificador cuyo cierre es el último carácter
/// (`Update(src/a.rs)`), que además se retira. `(app)/page.tsx`, `src/[id]/x.tsx` y `a_(b).rs` no se cortan.
fn opener_cut(s: &[char]) -> Option<(usize, bool)> {
    let mut stack: Vec<(char, usize)> = Vec::new();
    let mut first_pair: Option<(usize, usize)> = None;
    let mut first_open: Option<usize> = None;
    for (i, &c) in s.iter().enumerate() {
        if matches!(c, '(' | '[' | '{') {
            first_open.get_or_insert(i);
            stack.push((c, i));
        } else if let Some(op) = opener_of(c) {
            if stack.last().is_some_and(|&(o, _)| o == op) {
                let (_, k) = stack.pop().unwrap();
                if first_open == Some(k) && first_pair.is_none() {
                    first_pair = Some((k, i));
                }
            }
        }
    }
    if let Some(&(_, k)) = stack.last() {
        return Some((k, false));
    }
    let (k, j) = first_pair?;
    let ident = s[..k]
        .iter()
        .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'));
    (ident && j + 1 == s.len()).then_some((k, true))
}

/// Recorta `[a, b)` de un token: puntuación y cierres finales, openers a la izquierda y `opción=` previa.
fn trim_core(text: &[char], mut a: usize, mut b: usize) -> (usize, usize) {
    loop {
        let (oa, ob) = (a, b);
        while b > a {
            let c = text[b - 1];
            if matches!(c, '.' | ',' | ';' | ':' | '!' | '?')
                || (is_closer(c) && !last_closer_balanced(&text[a..b]))
            {
                b -= 1;
            } else {
                break;
            }
        }
        if let Some((k, wrapper)) = opener_cut(&text[a..b]) {
            a += k + 1;
            if wrapper {
                b -= 1;
            }
            continue;
        }
        if !has_url_scheme(&text[a..b]) {
            if let Some(eq) = text[a..b].iter().position(|&c| c == '=') {
                if a + eq + 1 < b {
                    a += eq + 1;
                    continue;
                }
            }
        }
        if (a, b) == (oa, ob) {
            return (a, b);
        }
    }
}

fn digits_back(p: &[char], end: usize) -> Option<(usize, u32)> {
    let mut i = end;
    while i > 0 && p[i - 1].is_ascii_digit() {
        i -= 1;
    }
    if i == end {
        return None;
    }
    let v = p[i..end].iter().fold(0u32, |v, c| {
        v.saturating_mul(10).saturating_add(c.to_digit(10).unwrap())
    });
    Some((i, v))
}

/// Separa el sufijo pegado `:L`, `:L:C`, `:L-L2` (el prefijo de unidad `C:` no cuenta: su `:` no va seguido de dígitos
/// al final). Devuelve (longitud de la ruta, línea, columna).
fn split_suffix(p: &[char]) -> (usize, Option<u32>, Option<u32>) {
    let n = p.len();
    let none = (n, None, None);
    let Some((i, v1)) = digits_back(p, n) else {
        return none;
    };
    if i >= 1 && p[i - 1] == ':' {
        let j = i - 1;
        if let Some((i2, v2)) = digits_back(p, j) {
            if i2 >= 2 && p[i2 - 1] == ':' {
                return (i2 - 1, Some(v2), Some(v1));
            }
        }
        if j > 0 {
            return (j, Some(v1), None);
        }
    } else if i >= 1 && p[i - 1] == '-' {
        let j = i - 1;
        if let Some((i2, v2)) = digits_back(p, j) {
            if i2 >= 2 && p[i2 - 1] == ':' {
                return (i2 - 1, Some(v2), None);
            }
        }
    }
    none
}

// ---------------------------------------------------------------------------------------------- formas de ruta

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    Abs,
    Home,
    Rel,
    Win,
    Unc,
}

fn is_unc_wsl(p: &[char]) -> bool {
    for pre in ["\\\\wsl.localhost\\", "\\\\wsl$\\"] {
        if starts_with_ci(p, pre) && p.len() > pre.chars().count() {
            return true;
        }
    }
    false
}

/// Extensión de la última componente: 1–10 alfanuméricos con alguna letra. Descarta `1.5`, `v1.2.3`, `1.5ms`, `e.g`.
fn has_file_ext(last: &[char]) -> bool {
    let Some(dot) = last.iter().rposition(|&c| c == '.') else {
        return false;
    };
    let (stem, ext) = (&last[..dot], &last[dot + 1..]);
    if ext.is_empty()
        || ext.len() > 10
        || !ext.iter().all(|c| c.is_ascii_alphanumeric())
        || !ext.iter().any(|c| c.is_ascii_alphabetic())
    {
        return false;
    }
    if ext[0].is_ascii_digit() && stem.last().is_some_and(|c| c.is_ascii_digit()) {
        return false; // `1.5ms`, `v1.2rc1`
    }
    let whole: String = last.iter().collect::<String>().to_ascii_lowercase();
    !matches!(
        whole.as_str(),
        "e.g" | "i.e" | "a.m" | "p.m" | "u.s" | "vs."
    )
}

fn classify(p: &[char]) -> Option<Form> {
    if p.is_empty() || p.len() > MAX_PATH || p.iter().any(|c| c.is_control()) {
        return None;
    }
    let s: String = p.iter().collect();
    if s.contains("://") {
        return None;
    }
    if p[0] == '\\' {
        return (p.get(1) == Some(&'\\') && is_unc_wsl(p)).then_some(Form::Unc);
    }
    if p[0] == '/' {
        return (p.len() >= 2 && p.iter().any(|&c| c != '/')).then_some(Form::Abs);
    }
    if p.len() > 2 && p[0] == '~' && p[1] == '/' {
        return Some(Form::Home);
    }
    if p.len() >= 4 && p[0].is_ascii_alphabetic() && p[1] == ':' && (p[2] == '\\' || p[2] == '/') {
        return Some(Form::Win);
    }
    if (s.starts_with("./") && p.len() > 2) || (s.starts_with("../") && p.len() > 3) {
        return Some(Form::Rel);
    }
    // relativa: el primer componente no puede parecer un esquema (`ms-msdt:/…`, `javascript:…`)
    let first = s.split('/').next().unwrap_or("");
    if first.contains(':') || !p.iter().any(|c| c.is_alphanumeric()) {
        return None;
    }
    let last_start = p.iter().rposition(|&c| c == '/').map_or(0, |i| i + 1);
    if s.contains('/') && last_start < p.len() {
        return Some(Form::Rel);
    }
    if s.contains('/') {
        return Some(Form::Rel); // termina en `/`: carpeta relativa (`src/`)
    }
    has_file_ext(&p[last_start..]).then_some(Form::Rel)
}

// ---------------------------------------------------------------------------------------------- sufijo en prosa

fn skip_ws(s: &[char], mut i: usize) -> usize {
    while i < s.len() && s[i] == ' ' {
        i += 1;
    }
    i
}

fn eat_kw(s: &[char], i: usize, kws: &[&str]) -> Option<usize> {
    for kw in kws {
        let n = kw.chars().count();
        if s.len() >= i + n
            && s[i..i + n]
                .iter()
                .zip(kw.chars())
                .all(|(a, b)| a.to_lowercase().eq(b.to_lowercase()))
            && !s.get(i + n).is_some_and(|c| c.is_alphabetic())
        {
            return Some(i + n);
        }
    }
    None
}

fn eat_num(s: &[char], i: usize) -> Option<(usize, u32)> {
    let mut j = i;
    while j < s.len() && s[j].is_ascii_digit() {
        j += 1;
    }
    (j > i).then(|| {
        (
            j,
            s[i..j].iter().fold(0u32, |v, c| {
                v.saturating_mul(10).saturating_add(c.to_digit(10).unwrap())
            }),
        )
    })
}

/// `(línea 12)`, `(línea 12, col 3)`, `(line 12, column 3)`, `(ln 12, c 3)` y `, line 12` tras la ruta.
fn tail_pos(rest: &[char]) -> (Option<u32>, Option<u32>) {
    const LINE: [&str; 4] = ["línea", "linea", "line", "ln"];
    const COL: [&str; 4] = ["columna", "column", "col", "c"];
    let mut i = 0;
    let comma = rest.first() == Some(&',');
    if comma {
        i += 1;
    }
    i = skip_ws(rest, i);
    let paren = !comma && rest.get(i) == Some(&'(');
    if !comma && !paren {
        return (None, None);
    }
    if paren {
        i = skip_ws(rest, i + 1);
    }
    let Some(mut i) = eat_kw(rest, i, &LINE) else {
        return (None, None);
    };
    if rest.get(i) == Some(&'.') {
        i += 1;
    }
    i = skip_ws(rest, i);
    let Some((mut i, line)) = eat_num(rest, i) else {
        return (None, None);
    };
    let mut col = None;
    let j = skip_ws(rest, i);
    let j = if rest.get(j) == Some(&',') {
        skip_ws(rest, j + 1)
    } else {
        j
    };
    if let Some(k) = eat_kw(rest, j, &COL) {
        let k = if rest.get(k) == Some(&'.') { k + 1 } else { k };
        if let Some((k2, c)) = eat_num(rest, skip_ws(rest, k)) {
            col = Some(c);
            i = k2;
        }
    }
    if paren && rest.get(skip_ws(rest, i)) != Some(&')') {
        return (None, None);
    }
    (Some(line), col)
}

// ---------------------------------------------------------------------------------------------- detección

fn make_path(text: &[char], a: usize, b: usize, tail_from: usize) -> Option<Cand> {
    let core = &text[a..b];
    let (plen, mut line, mut col) = split_suffix(core);
    let path = &core[..plen];
    classify(path)?;
    if plen == core.len() {
        let (l, c) = tail_pos(&text[tail_from.min(text.len())..]);
        line = l;
        col = c;
    }
    Some(Cand {
        start: a,
        end: b,
        kind: Kind::Path,
        raw: path.iter().collect(),
        line,
        col,
    })
}

fn detect_token(text: &[char], at: usize) -> Option<Cand> {
    if is_delim(text[at]) {
        return None;
    }
    let mut s = at;
    while s > 0 && !is_delim(text[s - 1]) {
        s -= 1;
    }
    let mut e = at + 1;
    while e < text.len() && !is_delim(text[e]) {
        e += 1;
    }
    let (a, b) = trim_core(text, s, e);
    if a >= b || at < a || at >= b {
        // el puntero cae en la puntuación o el envoltorio recortado; el sufijo pegado se comprueba abajo
        return None;
    }
    if has_url_scheme(&text[a..b]) {
        let raw: String = text[a..b].iter().collect();
        return shellopen::validate_url(&raw).is_ok().then_some(Cand {
            start: a,
            end: b,
            kind: Kind::Url,
            raw,
            line: None,
            col: None,
        });
    }
    make_path(text, a, b, b)
}

/// Pares de comillas simétricas de la línea (`" ' \`` y `« »`); el apóstrofo solo cuenta fuera de las palabras.
fn quote_pairs(text: &[char]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for q in ['"', '`', '\''] {
        let mut open: Option<usize> = None;
        for (i, &c) in text.iter().enumerate() {
            if c != q {
                continue;
            }
            let prev_word = i > 0 && text[i - 1].is_alphanumeric();
            let next_word = text.get(i + 1).is_some_and(|c| c.is_alphanumeric());
            match open {
                None if q != '\'' || !prev_word => open = Some(i),
                Some(o) if q != '\'' || !next_word => {
                    out.push((o, i));
                    open = None;
                }
                _ => {}
            }
        }
    }
    let mut open: Option<usize> = None;
    for (i, &c) in text.iter().enumerate() {
        match c {
            '«' => open = Some(i),
            '»' => {
                if let Some(o) = open.take() {
                    out.push((o, i));
                }
            }
            _ => {}
        }
    }
    out
}

fn detect_quoted(text: &[char], at: usize) -> Option<Cand> {
    let (o, c) = quote_pairs(text)
        .into_iter()
        .filter(|&(o, c)| o < at && at < c && c - o - 1 <= MAX_QUOTED)
        .min_by_key(|&(o, c)| c - o)?;
    let (mut a, mut b) = (o + 1, c);
    while a < b && text[a] == ' ' {
        a += 1;
    }
    while b > a && text[b - 1] == ' ' {
        b -= 1;
    }
    if a >= b || at < a || at >= b {
        return None;
    }
    let core = &text[a..b];
    if has_url_scheme(core) {
        let raw: String = core.iter().collect();
        return shellopen::validate_url(&raw).is_ok().then_some(Cand {
            start: a,
            end: b,
            kind: Kind::Url,
            raw,
            line: None,
            col: None,
        });
    }
    make_path(text, a, b, c + 1)
}

/// Candidato bajo el carácter `at` de la línea lógica `text` (`None` = nada que enlazar).
pub fn detect(text: &[char], at: usize) -> Option<Cand> {
    if at >= text.len() {
        return None;
    }
    detect_quoted(text, at).or_else(|| detect_token(text, at))
}

// ---------------------------------------------------------------------------------------------- OSC 8

fn pct_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let h = s.get(i + 1..i + 3)?;
            let v = u8::from_str_radix(h, 16).ok()?;
            if v == 0 {
                return None;
            }
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Destino de un hipervínculo OSC 8: `http(s)` => URL; `file:///` y `file://localhost/` => ruta; el resto, `None`.
pub fn osc8_target(uri: &str) -> Option<Cand> {
    let lower = uri.to_ascii_lowercase();
    let n = uri.chars().count();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return shellopen::validate_url(uri).is_ok().then_some(Cand {
            start: 0,
            end: n,
            kind: Kind::Url,
            raw: uri.to_string(),
            line: None,
            col: None,
        });
    }
    let rest = if lower.starts_with("file:///") {
        &uri[7..]
    } else if lower.starts_with("file://localhost/") {
        &uri[16..]
    } else {
        return None;
    };
    let rest = rest.split(['#', '?']).next().unwrap_or("");
    let mut path = pct_decode(rest)?;
    // `file:///C:/x` => `C:/x`
    let b = path.as_bytes();
    if b.len() >= 4 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' && b[3] == b'/' {
        path.remove(0);
    }
    let chars: Vec<char> = path.chars().collect();
    matches!(classify(&chars), Some(Form::Abs | Form::Win)).then(|| Cand {
        start: 0,
        end: n,
        kind: Kind::Path,
        raw: path,
        line: None,
        col: None,
    })
}

// ---------------------------------------------------------------------------------------------- variantes

/// Bases para resolver rutas (todas POSIX absolutas de WSL): `$HOME`, cwd del panel y raíz del proyecto, y la distro.
#[derive(Clone, Debug, Default)]
pub struct Bases {
    pub home: Option<String>,
    pub cwd: Option<String>,
    pub root: Option<String>,
    pub distro: String,
}

/// Ruta POSIX absoluta de WSL candidata, con la posición pedida.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub path: String,
    pub line: Option<u32>,
    pub col: Option<u32>,
}

/// Quita `//`, `.` y la barra final; resuelve `..` de forma léxica (por encima de `/` se queda en `/`).
fn norm_posix(p: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for part in p.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            x => out.push(x),
        }
    }
    format!("/{}", out.join("/"))
}

/// Rutas POSIX absolutas de WSL a comprobar, por prioridad (la relativa gana con el cwd del panel). ≤ 8.
pub fn variants(c: &Cand, bases: &Bases) -> Vec<Resolved> {
    if c.kind != Kind::Path {
        return Vec::new();
    }
    let chars: Vec<char> = c.raw.chars().collect();
    let Some(form) = classify(&chars) else {
        return Vec::new();
    };
    let mut paths: Vec<String> = Vec::new();
    match form {
        Form::Abs => paths.push(norm_posix(&c.raw)),
        Form::Home => {
            if let Some(h) = bases.home.as_deref().filter(|h| h.starts_with('/')) {
                paths.push(norm_posix(&format!("{}/{}", h, &c.raw[2..])));
            }
        }
        Form::Win => paths.extend(model::to_wsl(&bases.distro, &c.raw)),
        Form::Unc => {
            let rest = c.raw[2..].split_once('\\').map_or("", |x| x.1);
            let distro = rest.split('\\').next().unwrap_or("");
            if bases.distro.is_empty() || distro.eq_ignore_ascii_case(&bases.distro) {
                paths.extend(model::to_wsl(&bases.distro, &c.raw));
            }
        }
        Form::Rel => {
            for b in [bases.cwd.as_deref(), bases.root.as_deref()]
                .into_iter()
                .flatten()
                .filter(|b| b.starts_with('/'))
            {
                let p = norm_posix(&format!("{b}/{}", c.raw));
                if !paths.contains(&p) {
                    paths.push(p);
                }
            }
        }
    }
    paths.truncate(MAX_VARIANTS);
    paths
        .into_iter()
        .map(|path| Resolved {
            path,
            line: c.line,
            col: c.col,
        })
        .collect()
}

/// Story 82: variantes para el `LinkResolver` (story 81), SIN cwd ni `$HOME` (los ancla el trabajo de fondo): absolutas y
/// `C:\`/UNC ya en POSIX (`Anchor::Abs`), `~/x` (`Anchor::Home`, resto tras `~/`), relativas [cwd del panel, raíz del proyecto]
/// (`Anchor::Cwd`, `Anchor::Root`; la raíz solo con `with_root`). Mismo orden de prioridad que [`variants`].
pub fn link_variants(c: &Cand, distro: &str, with_root: bool) -> Vec<crate::linkcheck::Variant> {
    use crate::linkcheck::{Anchor, Variant};
    if c.kind != Kind::Path {
        return Vec::new();
    }
    let chars: Vec<char> = c.raw.chars().collect();
    let Some(form) = classify(&chars) else {
        return Vec::new();
    };
    let mut out: Vec<Variant> = Vec::new();
    match form {
        Form::Abs => out.push(Variant::new(Anchor::Abs, norm_posix(&c.raw))),
        Form::Home => out.push(Variant::new(Anchor::Home, c.raw[2..].to_string())),
        Form::Win => out.extend(model::to_wsl("", &c.raw).map(|p| Variant::new(Anchor::Abs, p))),
        Form::Unc => {
            let rest = c.raw[2..].split_once('\\').map_or("", |x| x.1);
            let d = rest.split('\\').next().unwrap_or("");
            if distro.is_empty() || d.eq_ignore_ascii_case(distro) {
                out.extend(model::to_wsl("", &c.raw).map(|p| Variant::new(Anchor::Abs, p)));
            }
        }
        Form::Rel => {
            out.push(Variant::new(Anchor::Cwd, c.raw.clone()));
            if with_root {
                out.push(Variant::new(Anchor::Root, c.raw.clone()));
            }
        }
    }
    out.truncate(MAX_VARIANTS);
    out
}

// ---------------------------------------------------------------------------------------------- destino

/// Qué abre la UI (`TermEvent::OpenLink`, story 82).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    File {
        root: Root,
        full: String,
        line: Option<u32>,
        col: Option<u32>,
    },
    Dir {
        root: Root,
        full: String,
    },
    Url(String),
}

fn under(p: &str, base: &str, ci: bool) -> bool {
    let base = base.trim_end_matches('/');
    let (p, base) = if ci {
        (p.to_ascii_lowercase(), base.to_ascii_lowercase())
    } else {
        (p.to_string(), base.to_string())
    };
    p == base || p.strip_prefix(&base).is_some_and(|r| r.starts_with('/'))
}

/// `Resolved` -> `Target`. Dentro del proyecto (`tab`), con la raíz y la convención de rutas de la pestaña (POSIX en
/// `Root::Wsl`, `C:\…` en `Root::Local`); fuera, `Root::Local` si la ruta cuelga de `/mnt/<unidad>/` y `Root::Wsl{distro}`
/// si no (la raíz de un destino fuera del proyecto lleva `path` vacío: la cabecera muestra el nombre completo).
pub fn target_for(r: &Resolved, is_dir: bool, tab: Option<&Root>, distro: &str) -> Target {
    let (root, full) = match tab {
        Some(root @ Root::Wsl { path, .. }) if under(&r.path, path, false) => {
            (root.clone(), r.path.clone())
        }
        Some(root @ Root::Local { path })
            if model::to_wsl("", path).is_some_and(|pp| under(&r.path, &pp, true)) =>
        {
            (root.clone(), model::to_windows(&r.path, distro))
        }
        _ => {
            let mnt = r
                .path
                .strip_prefix("/mnt/")
                .and_then(|s| s.split('/').next())
                .is_some_and(|d| d.len() == 1 && d.chars().all(|c| c.is_ascii_alphabetic()));
            if mnt {
                (
                    Root::Local {
                        path: String::new(),
                    },
                    model::to_windows(&r.path, distro),
                )
            } else {
                (
                    Root::Wsl {
                        distro: distro.to_string(),
                        path: String::new(),
                    },
                    r.path.clone(),
                )
            }
        }
    };
    if is_dir {
        Target::Dir { root, full }
    } else {
        Target::File {
            root,
            full,
            line: r.line,
            col: r.col,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cs(s: &str) -> Vec<char> {
        s.chars().collect()
    }
    /// Candidato en el carácter `needle` (primera aparición dentro de `s`).
    fn at(s: &str, needle: &str) -> Option<Cand> {
        let t = cs(s);
        let i = s.find(needle).map(|b| s[..b].chars().count()).unwrap();
        detect(&t, i)
    }
    fn p(s: &str, needle: &str) -> (String, Option<u32>, Option<u32>) {
        let c = at(s, needle).unwrap_or_else(|| panic!("sin candidato en {s:?}"));
        assert_eq!(c.kind, Kind::Path, "{s:?}");
        (c.raw, c.line, c.col)
    }
    fn none(s: &str, needle: &str) {
        let c = at(s, needle);
        assert!(c.is_none(), "{s:?} no debía ser candidato: {c:?}");
    }

    /// Story 82: mapeo `Cand` -> `Variant` (ancla Abs|Home|Cwd|Root) para el `LinkResolver`.
    #[test]
    fn link_variants_mapea_las_anclas() {
        use crate::linkcheck::{Anchor::*, Variant};
        let lv = |s: &str, with_root: bool| {
            let t = cs(s);
            link_variants(
                &detect(&t, 0).unwrap_or_else(|| panic!("sin candidato en {s:?}")),
                "Ubuntu",
                with_root,
            )
        };
        assert_eq!(
            lv("/a/./b/../c.rs", true),
            vec![Variant::new(Abs, "/a/c.rs")]
        );
        assert_eq!(lv("~/x/a.rs", true), vec![Variant::new(Home, "x/a.rs")]);
        assert_eq!(
            lv("src/a.rs", true),
            vec![
                Variant::new(Cwd, "src/a.rs"),
                Variant::new(Root, "src/a.rs")
            ]
        );
        assert_eq!(
            lv("src/a.rs", false),
            vec![Variant::new(Cwd, "src/a.rs")],
            "sin raíz solo el cwd"
        );
        assert_eq!(lv("./a.rs", true).len(), 2);
        assert_eq!(
            lv(r"C:\x\a.rs", true),
            vec![Variant::new(Abs, "/mnt/c/x/a.rs")]
        );
        assert_eq!(
            lv(r"\\wsl.localhost\Ubuntu\home\u\a.rs", true),
            vec![Variant::new(Abs, "/home/u/a.rs")]
        );
        assert!(
            lv(r"\\wsl.localhost\Otra\home\u\a.rs", true).is_empty(),
            "UNC de otra distro"
        );
        let url = detect(&cs("https://example.com/a"), 0).unwrap();
        assert!(link_variants(&url, "Ubuntu", true).is_empty());
    }

    #[test]
    fn formas_basicas() {
        assert_eq!(
            p("ver /home/a/x.rs ahora", "home"),
            ("/home/a/x.rs".into(), None, None)
        );
        assert_eq!(p("ver ~/x/a.rs", "x/a"), ("~/x/a.rs".into(), None, None));
        assert_eq!(p("ver ./a.rs", "a.rs"), ("./a.rs".into(), None, None));
        assert_eq!(p("ver ../a/b.rs", "a/b"), ("../a/b.rs".into(), None, None));
        assert_eq!(p("ver src/a.rs", "src"), ("src/a.rs".into(), None, None));
        assert_eq!(
            p("ver Cargo.toml", "Cargo"),
            ("Cargo.toml".into(), None, None)
        );
        assert_eq!(
            p(r"ver C:\x\a.rs fin", "x"),
            (r"C:\x\a.rs".into(), None, None)
        );
        assert_eq!(
            p("ver C:/x/a.rs fin", "x/a"),
            ("C:/x/a.rs".into(), None, None)
        );
        assert_eq!(
            p(r"ver \\wsl.localhost\Ubuntu\home\a.rs", "home"),
            (r"\\wsl.localhost\Ubuntu\home\a.rs".into(), None, None)
        );
        assert_eq!(
            p(r"ver \\wsl$\Ubuntu\home\a.rs", "home"),
            (r"\\wsl$\Ubuntu\home\a.rs".into(), None, None)
        );
    }

    #[test]
    fn sufijos_de_posicion() {
        assert_eq!(p("a.rs:12", "a.rs"), ("a.rs".into(), Some(12), None));
        assert_eq!(p("a.rs:12:5", "a.rs"), ("a.rs".into(), Some(12), Some(5)));
        assert_eq!(p("a.rs:12-20", "a.rs"), ("a.rs".into(), Some(12), None));
        assert_eq!(
            p(r"C:\x\a.rs:12:5", "x"),
            (r"C:\x\a.rs".into(), Some(12), Some(5))
        );
        assert_eq!(
            p("src/a.rs (línea 12)", "src"),
            ("src/a.rs".into(), Some(12), None)
        );
        assert_eq!(
            p("src/a.rs (linea 12)", "src"),
            ("src/a.rs".into(), Some(12), None)
        );
        assert_eq!(
            p("src/a.rs (line 12)", "src"),
            ("src/a.rs".into(), Some(12), None)
        );
        assert_eq!(
            p("src/a.rs (ln 12)", "src"),
            ("src/a.rs".into(), Some(12), None)
        );
        assert_eq!(
            p("src/a.rs (línea 12, col 3)", "src"),
            ("src/a.rs".into(), Some(12), Some(3))
        );
        assert_eq!(
            p("src/a.rs (line 12, column 3)", "src"),
            ("src/a.rs".into(), Some(12), Some(3))
        );
        assert_eq!(
            p("src/a.rs, line 12", "src"),
            ("src/a.rs".into(), Some(12), None)
        );
        assert_eq!(
            p("src/a.rs:12:5: error: x", "src"),
            ("src/a.rs".into(), Some(12), Some(5))
        );
    }

    #[test]
    fn el_subrayado_cubre_ruta_y_sufijo_pegado_no_la_prosa() {
        let c = at("x src/a.rs:12:5. fin", "src").unwrap();
        let t: String = cs("x src/a.rs:12:5. fin")[c.start..c.end].iter().collect();
        assert_eq!(t, "src/a.rs:12:5");
        let c = at("src/a.rs (línea 12)", "src").unwrap();
        let t: String = cs("src/a.rs (línea 12)")[c.start..c.end].iter().collect();
        assert_eq!(t, "src/a.rs");
    }

    #[test]
    fn puntuacion_final_se_recorta() {
        assert_eq!(
            p("mira src/a.rs:12:5.", "src"),
            ("src/a.rs".into(), Some(12), Some(5))
        );
        assert_eq!(p("mira src/a.rs,", "src").0, "src/a.rs");
        assert_eq!(p("mira (src/a.rs)", "src").0, "src/a.rs");
        assert_eq!(p("mira [src/a.rs];", "src").0, "src/a.rs");
        assert_eq!(p("mira src/a.rs!", "src").0, "src/a.rs");
        // el puntero sobre la puntuación final no es del enlace
        let t = cs("mira src/a.rs.");
        assert!(detect(&t, t.len() - 1).is_none());
    }

    #[test]
    fn envoltorios_y_herramientas() {
        assert_eq!(p("Read(src/a.rs)", "src").0, "src/a.rs");
        assert_eq!(p("Update(src/a.rs)", "src").0, "src/a.rs");
        assert_eq!(p("Read(/home/a/b.rs)", "home").0, "/home/a/b.rs");
        assert_eq!(
            p("Read(src/a.rs:12)", "src"),
            ("src/a.rs".into(), Some(12), None)
        );
        assert_eq!(p("Read(src/a.rs", "src").0, "src/a.rs");
        assert_eq!(p("[src/a.rs]", "src").0, "src/a.rs");
        assert_eq!(p("{src/a.rs}", "src").0, "src/a.rs");
        assert_eq!(p("--file=src/a.rs", "src").0, "src/a.rs");
        assert_eq!(
            p("⎿ src/a.rs:12", "src"),
            ("src/a.rs".into(), Some(12), None)
        );
    }

    #[test]
    fn comillas_y_espacios() {
        assert_eq!(
            p("abre \"/home/a/Mis Docs/x y.txt\" ya", "Docs").0,
            "/home/a/Mis Docs/x y.txt"
        );
        assert_eq!(
            p("abre '/home/a/Mis Docs/x.txt' ya", "Docs").0,
            "/home/a/Mis Docs/x.txt"
        );
        assert_eq!(
            p("abre `src/mi archivo.rs` ya", "archivo").0,
            "src/mi archivo.rs"
        );
        assert_eq!(
            p("abre «src/mi archivo.rs» ya", "archivo").0,
            "src/mi archivo.rs"
        );
        assert_eq!(
            p("abre \"src/a.rs:12:5\" ya", "src"),
            ("src/a.rs".into(), Some(12), Some(5))
        );
        assert_eq!(
            p("File \"src/a.py\", line 12", "src"),
            ("src/a.py".into(), Some(12), None)
        );
        assert_eq!(p("Read(\"src/a.rs\")", "src").0, "src/a.rs");
        // sin comillas, un nombre con espacios solo enlaza el tramo sin blancos
        assert_eq!(p("abre /home/a/Mis Docs/x.txt", "home").0, "/home/a/Mis");
        // dos pares en la línea: gana el que contiene el puntero
        assert_eq!(p("\"a\" src/b.rs \"c\"", "src").0, "src/b.rs");
    }

    #[test]
    fn falsos_positivos_r50() {
        none("version 1.5 lista", "1.5");
        none("es v2.0 ya", "v2.0");
        none("es v1.2.3 ya", "v1.2.3");
        none("es decir e.g. esto", "e.g");
        none("tardó 1.5ms ok", "1.5ms");
        none("palabra sola", "sola");
        none("javascript:alert(1)", "javascript");
        none("ms-msdt:/id PCWDiagnostic", "ms-msdt");
        none("file:///etc/passwd", "file");
        none(r"\\host\share\x.txt", "host");
        none("a  b", " ");
        // `(app)/page.tsx`, `[id]` y `a_(b).rs` no se cortan
        assert_eq!(p("ver src/(app)/page.tsx", "page").0, "src/(app)/page.tsx");
        assert_eq!(p("ver (app)/page.tsx", "page").0, "(app)/page.tsx");
        assert_eq!(p("ver src/[id]/page.tsx", "page").0, "src/[id]/page.tsx");
        assert_eq!(p("ver src/a_(b).rs", "a_").0, "src/a_(b).rs");
        assert_eq!(p("ver a_(b).rs", "a_").0, "a_(b).rs");
        // dotfiles y extensiones con dígitos
        assert_eq!(p("ver .gitignore", "git").0, ".gitignore");
        assert_eq!(p("ver foo.mp3", "foo").0, "foo.mp3");
    }

    /// QA 80: formatos reales de Claude Code y de compiladores/Node.
    #[test]
    fn formatos_reales_qa() {
        assert_eq!(p("● Read(src/main.rs)", "src").0, "src/main.rs");
        assert_eq!(p("● Update(src/lib.rs)", "lib").0, "src/lib.rs");
        assert_eq!(
            p(
                "  ⎿  Updated src/lib.rs with 2 additions and 1 removal",
                "src"
            )
            .0,
            "src/lib.rs"
        );
        assert_eq!(
            p("src/a.rs:12:5:", "src"),
            ("src/a.rs".into(), Some(12), Some(5))
        );
        assert_eq!(
            p("    at foo (/home/x/a.js:3:9)", "home"),
            ("/home/x/a.js".into(), Some(3), Some(9))
        );
        assert_eq!(
            p("    at /home/x/a.js:3:9", "home"),
            ("/home/x/a.js".into(), Some(3), Some(9))
        );
        assert_eq!(
            p("  --> src/main.rs:10:5", "src"),
            ("src/main.rs".into(), Some(10), Some(5))
        );
        assert_eq!(p("modified:   src/a.rs", "src").0, "src/a.rs");
        assert_eq!(p("ver /home/x/a.rs, luego", "home").0, "/home/x/a.rs");
        assert_eq!(p("ver /home/x/a.rs.", "home").0, "/home/x/a.rs");
        assert_eq!(p("(ver /home/x/a.rs)", "home").0, "/home/x/a.rs");
        assert_eq!(
            p("ver ~/a/b.rs:7", "a/b"),
            ("~/a/b.rs".into(), Some(7), None)
        );
        assert_eq!(
            p("Wrote 12 lines to docs/qa/80.md", "docs").0,
            "docs/qa/80.md"
        );
    }

    #[test]
    fn longitudes() {
        let long = format!("/{}", "a".repeat(1100));
        assert!(detect(&cs(&long), 5).is_none());
        let ok = format!("/{}", "a".repeat(1000));
        assert!(detect(&cs(&ok), 5).is_some());
        let q = format!("\"/{} x\"", "a".repeat(600));
        // la comilla de 600 car. no vale como comillas; el token interno tampoco es una ruta válida corta
        let c = detect(&cs(&q), 5);
        assert!(c.is_none_or(|c| c.raw.chars().count() <= MAX_PATH));
    }

    #[test]
    fn urls() {
        let u = |s: &str, n: &str| {
            let c = at(s, n).unwrap_or_else(|| panic!("sin url en {s:?}"));
            assert_eq!(c.kind, Kind::Url);
            c.raw
        };
        assert_eq!(
            u("ve a https://example.com/a?b=1) ya", "example"),
            "https://example.com/a?b=1"
        );
        assert_eq!(
            u("ve a https://example.com/a?b=1)", "example"),
            "https://example.com/a?b=1"
        );
        assert_eq!(
            u("(https://example.com/a)", "example"),
            "https://example.com/a"
        );
        assert_eq!(
            u("ver https://example.com.", "example"),
            "https://example.com"
        );
        assert_eq!(
            u("ver HTTP://Example.com/x", "Example"),
            "HTTP://Example.com/x"
        );
        assert_eq!(
            u("https://es.wikipedia.org/wiki/Rust_(lenguaje)", "wiki"),
            "https://es.wikipedia.org/wiki/Rust_(lenguaje)"
        );
        assert_eq!(
            u(
                "ver (https://es.wikipedia.org/wiki/Rust_(lenguaje))",
                "wiki"
            ),
            "https://es.wikipedia.org/wiki/Rust_(lenguaje)"
        );
        assert_eq!(
            u("url=https://example.com/x", "example"),
            "https://example.com/x"
        );
        assert_eq!(
            u(
                "\"https://example.com/a b\"".replace("a b", "ab").as_str(),
                "example"
            ),
            "https://example.com/ab"
        );
        assert_eq!(
            u("https://example.com:8080/x", "example"),
            "https://example.com:8080/x"
        );
        // inválidas
        none("https:// vacío", "https");
        none("https:///x", "https");
        none("https://exa%00mple.com/x", "exa");
        none("https://example.com/\u{e9}", "example");
        none(&format!("https://e.com/{}", "a".repeat(2100)), "e.com");
        none("https://user@evil.com/", "user");
        none("ftp://example.com/x", "example");
    }

    #[test]
    fn osc8() {
        let h = osc8_target("https://example.com/a").unwrap();
        assert_eq!(
            (h.kind, h.raw.as_str()),
            (Kind::Url, "https://example.com/a")
        );
        let f = osc8_target("file:///home/a/b%20c.rs").unwrap();
        assert_eq!((f.kind, f.raw.as_str()), (Kind::Path, "/home/a/b c.rs"));
        assert_eq!(
            osc8_target("file://localhost/home/a.rs").unwrap().raw,
            "/home/a.rs"
        );
        assert_eq!(osc8_target("file:///C:/x/a.rs").unwrap().raw, "C:/x/a.rs");
        for bad in [
            "javascript:alert(1)",
            "ms-msdt:/id",
            "ftp://x/y",
            "file://host/x",
            "mailto:a@b.c",
            "file:///x%00y",
            "https://",
            "https://a\r\nb",
            "\\\\host\\x",
            "",
            "file:///",
        ] {
            assert!(
                osc8_target(bad).is_none(),
                "{bad:?} no debía ser destino OSC 8"
            );
        }
    }

    fn bases() -> Bases {
        Bases {
            home: Some("/home/u".into()),
            cwd: Some("/home/u/p/sub".into()),
            root: Some("/home/u/p".into()),
            distro: "Ubuntu".into(),
        }
    }
    fn cand(raw: &str, line: Option<u32>) -> Cand {
        Cand {
            start: 0,
            end: raw.chars().count(),
            kind: Kind::Path,
            raw: raw.into(),
            line,
            col: None,
        }
    }
    fn paths(v: &[Resolved]) -> Vec<&str> {
        v.iter().map(|r| r.path.as_str()).collect()
    }

    #[test]
    fn variantes_por_forma() {
        let b = bases();
        assert_eq!(
            paths(&variants(&cand("/etc/../etc/a.conf", None), &b)),
            ["/etc/a.conf"]
        );
        assert_eq!(
            paths(&variants(&cand("~/x/a.rs", None), &b)),
            ["/home/u/x/a.rs"]
        );
        assert_eq!(
            paths(&variants(&cand("C:\\x\\a.rs", None), &b)),
            ["/mnt/c/x/a.rs"]
        );
        assert_eq!(
            paths(&variants(&cand("C:/x/a.rs", None), &b)),
            ["/mnt/c/x/a.rs"]
        );
        assert_eq!(
            paths(&variants(
                &cand("\\\\wsl.localhost\\Ubuntu\\home\\u\\a.rs", None),
                &b
            )),
            ["/home/u/a.rs"]
        );
        assert_eq!(
            paths(&variants(
                &cand("\\\\wsl$\\ubuntu\\home\\u\\a.rs", None),
                &b
            )),
            ["/home/u/a.rs"]
        );
        // UNC de otra distro o de red: descartado
        assert!(variants(&cand("\\\\wsl.localhost\\Debian\\home\\a.rs", None), &b).is_empty());
        assert!(variants(&cand("\\\\server\\share\\a.rs", None), &b).is_empty());
        // `~` sin home
        let mut nb = bases();
        nb.home = None;
        assert!(variants(&cand("~/x", None), &nb).is_empty());
    }

    #[test]
    fn variantes_relativas_prioridad_cwd() {
        let b = bases();
        let v = variants(&cand("a.rs", Some(7)), &b);
        assert_eq!(
            paths(&v),
            ["/home/u/p/sub/a.rs", "/home/u/p/a.rs"],
            "gana el cwd"
        );
        assert_eq!(v[0].line, Some(7));
        assert_eq!(
            paths(&variants(&cand("../a.rs", None), &b)),
            ["/home/u/p/a.rs", "/home/u/a.rs"]
        );
        assert_eq!(
            paths(&variants(&cand("./a.rs", None), &b)),
            ["/home/u/p/sub/a.rs", "/home/u/p/a.rs"]
        );
        // sin cwd, solo la raíz; mismo cwd y raíz, sin duplicados
        let mut nb = bases();
        nb.cwd = None;
        assert_eq!(
            paths(&variants(&cand("src/a.rs", None), &nb)),
            ["/home/u/p/src/a.rs"]
        );
        nb.cwd = nb.root.clone();
        assert_eq!(variants(&cand("src/a.rs", None), &nb).len(), 1);
        // las URL no tienen variantes
        let mut u = cand("https://e.com", None);
        u.kind = Kind::Url;
        assert!(variants(&u, &b).is_empty());
    }

    fn r(path: &str) -> Resolved {
        Resolved {
            path: path.into(),
            line: Some(3),
            col: Some(4),
        }
    }

    #[test]
    fn target_wsl() {
        let tab = Root::Wsl {
            distro: "Ubuntu".into(),
            path: "/home/u/p".into(),
        };
        match target_for(&r("/home/u/p/src/a.rs"), false, Some(&tab), "Ubuntu") {
            Target::File {
                root,
                full,
                line,
                col,
            } => assert_eq!(
                (root, full.as_str(), line, col),
                (tab.clone(), "/home/u/p/src/a.rs", Some(3), Some(4))
            ),
            t => panic!("{t:?}"),
        }
        // fuera del proyecto: WSL de la distro
        match target_for(&r("/etc/hosts"), false, Some(&tab), "Ubuntu") {
            Target::File { root, full, .. } => assert_eq!(
                (root, full.as_str()),
                (
                    Root::Wsl {
                        distro: "Ubuntu".into(),
                        path: String::new()
                    },
                    "/etc/hosts"
                )
            ),
            t => panic!("{t:?}"),
        }
        // `/mnt/c/x` => `C:\x` en Windows (FR-67 AC5)
        match target_for(&r("/mnt/c/x/a.rs"), false, Some(&tab), "Ubuntu") {
            Target::File { root, full, .. } => assert_eq!(
                (root, full.as_str()),
                (
                    Root::Local {
                        path: String::new()
                    },
                    r"C:\x\a.rs"
                )
            ),
            t => panic!("{t:?}"),
        }
        // prefijo parecido pero no hijo
        assert!(
            matches!(target_for(&r("/home/u/p2/a.rs"), false, Some(&tab), "Ubuntu"), Target::File { root: Root::Wsl { ref path, .. }, .. } if path.is_empty())
        );
        // proyecto en /mnt/c: dentro, sigue siendo Root::Wsl
        let mnt = Root::Wsl {
            distro: "Ubuntu".into(),
            path: "/mnt/c/w".into(),
        };
        assert!(
            matches!(target_for(&r("/mnt/c/w/a.rs"), false, Some(&mnt), "Ubuntu"), Target::File { root, .. } if root == mnt)
        );
        assert!(
            matches!(target_for(&r("/home/u/p"), true, Some(&tab), "Ubuntu"), Target::Dir { root, full } if root == tab && full == "/home/u/p")
        );
    }

    #[test]
    fn target_windows() {
        let tab = Root::Local {
            path: r"C:\w".into(),
        };
        match target_for(&r("/mnt/c/w/src/a.rs"), false, Some(&tab), "Ubuntu") {
            Target::File { root, full, .. } => {
                assert_eq!((root, full.as_str()), (tab.clone(), r"C:\w\src\a.rs"))
            }
            t => panic!("{t:?}"),
        }
        // mayúsculas de la unidad/carpeta: Windows no distingue
        let tab2 = Root::Local {
            path: r"c:\W".into(),
        };
        assert!(
            matches!(target_for(&r("/mnt/c/w/a.rs"), false, Some(&tab2), "Ubuntu"), Target::File { root, .. } if root == tab2)
        );
        // fuera del proyecto: otra unidad => Local; ruta de la distro => Wsl
        assert!(
            matches!(target_for(&r("/mnt/d/x.rs"), false, Some(&tab), "Ubuntu"), Target::File { root: Root::Local { .. }, ref full, .. } if full == r"D:\x.rs")
        );
        assert!(matches!(
            target_for(&r("/home/u/a.rs"), false, Some(&tab), "Ubuntu"),
            Target::File {
                root: Root::Wsl { .. },
                ..
            }
        ));
        // sin proyecto
        assert!(matches!(
            target_for(&r("/home/u/a.rs"), false, None, "Ubuntu"),
            Target::File {
                root: Root::Wsl { .. },
                ..
            }
        ));
    }
}
