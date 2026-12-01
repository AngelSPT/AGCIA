//! Edición asistida (FR-100, story 129, architecture §17.2 g): funciones puras que, dado el texto y una lista de
//! selecciones, devuelven un [`Plan`] (ediciones + selecciones resultantes) para Intro con autoindentado,
//! comentar/descomentar, duplicar y mover líneas y pares de cierre. La UI solo aplica el plan con
//! [`Document::batch`] (un único Ctrl+Z). Sin gpui.
//!
//! Convenciones: posiciones en **caracteres**; selección = `(ancla, cabeza)`; las selecciones de entrada deben estar
//! normalizadas (disjuntas; ver `cursors` de la story 131). `sel_after` va en el mismo orden que la entrada y en
//! coordenadas del texto resultante. El texto trabaja con `\n` (el `Document` normaliza); [`Text::new`] normaliza
//! también un origen CRLF/CR para probar el módulo sin `Document`.
use crate::editor::{Document, SaveError};
use std::ops::Range;

/// Selección `(ancla, cabeza)` en caracteres.
pub type Sel = (usize, usize);

/// Resultado de un comando: ediciones sobre el texto ORIGINAL (válidas para `Document::batch`) y selecciones finales.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Plan {
    pub edits: Vec<(Range<usize>, String)>,
    pub sel_after: Vec<Sel>,
}

impl Plan {
    /// Aplica el plan como UN paso de deshacer; `primary` elige la selección que devuelve `redo`.
    pub fn apply(&self, doc: &mut Document, primary: usize) -> Result<(), SaveError> {
        let sel = self
            .sel_after
            .get(primary)
            .or_else(|| self.sel_after.first())
            .copied()
            .unwrap_or((0, 0));
        doc.batch(&self.edits, sel)
    }
}

/// Dirección de duplicar/mover líneas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
}

/// Acceso mínimo de solo lectura al texto (lo implementan [`Document`] y [`Text`]).
pub trait Src {
    fn len_chars(&self) -> usize;
    fn len_lines(&self) -> usize;
    fn char_at(&self, i: usize) -> Option<char>;
    fn line_to_char(&self, line: usize) -> usize;
    fn char_to_line(&self, ch: usize) -> usize;
    fn line_len(&self, line: usize) -> usize;
    fn slice(&self, r: Range<usize>) -> String;
}

impl Src for Document {
    fn len_chars(&self) -> usize {
        Document::len_chars(self)
    }
    fn len_lines(&self) -> usize {
        Document::len_lines(self)
    }
    fn char_at(&self, i: usize) -> Option<char> {
        Document::char_at(self, i)
    }
    fn line_to_char(&self, line: usize) -> usize {
        Document::line_to_char(self, line)
    }
    fn char_to_line(&self, ch: usize) -> usize {
        Document::char_to_line(self, ch)
    }
    fn line_len(&self, line: usize) -> usize {
        Document::line_len(self, line)
    }
    fn slice(&self, r: Range<usize>) -> String {
        Document::slice(self, r)
    }
}

/// Texto en memoria (normalizado a `\n`) con tabla de líneas; para pruebas y usos sin `Document`.
#[derive(Debug, Clone)]
pub struct Text {
    chars: Vec<char>,
    starts: Vec<usize>,
}

impl Text {
    pub fn new(s: &str) -> Self {
        let s = s.replace("\r\n", "\n").replace('\r', "\n");
        let chars: Vec<char> = s.chars().collect();
        let mut starts = vec![0];
        for (i, c) in chars.iter().enumerate() {
            if *c == '\n' {
                starts.push(i + 1);
            }
        }
        Text { chars, starts }
    }
}

impl Src for Text {
    fn len_chars(&self) -> usize {
        self.chars.len()
    }
    fn len_lines(&self) -> usize {
        self.starts.len()
    }
    fn char_at(&self, i: usize) -> Option<char> {
        self.chars.get(i).copied()
    }
    fn line_to_char(&self, line: usize) -> usize {
        self.starts[line.min(self.starts.len() - 1)]
    }
    fn char_to_line(&self, ch: usize) -> usize {
        let ch = ch.min(self.chars.len());
        self.starts.partition_point(|&s| s <= ch) - 1
    }
    fn line_len(&self, line: usize) -> usize {
        if line >= self.starts.len() {
            return 0;
        }
        let s = self.starts[line];
        let e = self
            .starts
            .get(line + 1)
            .map(|n| n - 1)
            .unwrap_or(self.chars.len());
        e - s
    }
    fn slice(&self, r: Range<usize>) -> String {
        let n = self.chars.len();
        self.chars[r.start.min(n)..r.end.min(n)].iter().collect()
    }
}

/// Convención de comentarios de un lenguaje.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comment {
    /// Token al inicio de línea (`//`, `#`).
    Line(&'static str),
    /// Envoltorio por línea (`/* … */`, `<!-- … -->`).
    Block(&'static str, &'static str),
}

/// Lenguaje por extensión (tabla fija, S319).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Rust,
    Js,
    Python,
    Json,
    Toml,
    Yaml,
    C,
    Java,
    Go,
    Shell,
    Css,
    Html,
    Markdown,
}

impl Lang {
    /// Lenguaje de una extensión (sin punto o con él; sin distinguir mayúsculas).
    pub fn from_ext(ext: &str) -> Option<Lang> {
        let e = ext.trim_start_matches('.').to_ascii_lowercase();
        Some(match e.as_str() {
            "rs" => Lang::Rust,
            "js" | "mjs" | "cjs" | "ts" | "mts" | "cts" | "jsx" | "tsx" => Lang::Js,
            "py" | "pyw" => Lang::Python,
            "json" | "jsonc" => Lang::Json,
            "toml" => Lang::Toml,
            "yaml" | "yml" => Lang::Yaml,
            "c" | "h" | "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" => Lang::C,
            "java" => Lang::Java,
            "go" => Lang::Go,
            "sh" | "bash" | "zsh" => Lang::Shell,
            "css" | "scss" => Lang::Css,
            "html" | "htm" | "xml" => Lang::Html,
            "md" | "markdown" => Lang::Markdown,
            _ => return None,
        })
    }

    /// Lenguaje del nombre/ruta de un archivo (por su extensión).
    pub fn from_path(path: &str) -> Option<Lang> {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        let (stem, ext) = name.rsplit_once('.')?;
        if stem.is_empty() {
            return None;
        }
        Lang::from_ext(ext)
    }

    /// Cómo se comenta; `None` (JSON) = no admite comentarios.
    pub fn comment(self) -> Option<Comment> {
        Some(match self {
            Lang::Rust | Lang::Js | Lang::C | Lang::Java | Lang::Go => Comment::Line("//"),
            Lang::Python | Lang::Toml | Lang::Yaml | Lang::Shell => Comment::Line("#"),
            Lang::Css => Comment::Block("/*", "*/"),
            Lang::Html | Lang::Markdown => Comment::Block("<!--", "-->"),
            Lang::Json => return None,
        })
    }

    /// `true` si `:` al final de línea abre un bloque (Python, YAML).
    pub fn colon_block(self) -> bool {
        matches!(self, Lang::Python | Lang::Yaml)
    }
}

/// Sangría dominante del archivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Indent {
    Tab,
    Spaces(usize),
}

impl Indent {
    /// Detecta la sangría dominante (primeras 2 000 líneas): tabulador si domina; si no, el salto de espacios más
    /// frecuente entre líneas consecutivas (2..=8); sin datos, 4 espacios.
    pub fn detect(src: &dyn Src) -> Indent {
        let mut tabs = 0usize;
        let mut spaces = 0usize;
        let mut hist = [0usize; 9];
        let mut prev: Option<usize> = None;
        for l in 0..src.len_lines().min(2000) {
            let len = src.line_len(l);
            if len == 0 {
                continue;
            }
            let start = src.line_to_char(l);
            let line = src.slice(start..start + len.min(64));
            if line.trim().is_empty() {
                continue;
            }
            if line.starts_with('\t') {
                tabs += 1;
                prev = None;
                continue;
            }
            let n = line.chars().take_while(|c| *c == ' ').count();
            if n > 0 {
                spaces += 1;
            }
            if let Some(p) = prev {
                if n > p && n - p <= 8 {
                    hist[n - p] += 1;
                }
            }
            prev = Some(n);
        }
        if tabs > spaces {
            return Indent::Tab;
        }
        let best = (2..=8).max_by_key(|&d| (hist[d], 9 - d)).unwrap_or(4);
        Indent::Spaces(if hist[best] == 0 { 4 } else { best })
    }

    /// Texto de un nivel.
    pub fn unit(self) -> String {
        match self {
            Indent::Tab => "\t".into(),
            Indent::Spaces(n) => " ".repeat(n),
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Utilidades internas

fn clen(s: &str) -> usize {
    s.chars().count()
}

fn bounds(s: Sel) -> (usize, usize) {
    (s.0.min(s.1), s.0.max(s.1))
}

fn leading_ws(s: &str) -> String {
    s.chars().take_while(|c| *c == ' ' || *c == '\t').collect()
}

fn closer_of(open: char) -> Option<char> {
    match open {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        _ => None,
    }
}

fn is_closer(c: char) -> bool {
    matches!(c, ')' | ']' | '}')
}

fn is_quote(c: char) -> bool {
    matches!(c, '"' | '\'' | '`')
}

/// Edición local de una selección: reemplaza `range` por `text`; la nueva selección es
/// `(range.start + delta + a, range.start + delta + h)` (`delta` = cambio de tamaño acumulado de las anteriores).
struct Local {
    range: Range<usize>,
    text: String,
    a: isize,
    h: isize,
}

impl Local {
    fn caret(range: Range<usize>, text: impl Into<String>, off: isize) -> Local {
        Local {
            range,
            text: text.into(),
            a: off,
            h: off,
        }
    }
}

fn build(sels: &[Sel], mut f: impl FnMut(Sel) -> Local) -> Plan {
    let mut order: Vec<usize> = (0..sels.len()).collect();
    order.sort_by_key(|&i| bounds(sels[i]));
    let mut delta: isize = 0;
    let mut edits = Vec::new();
    let mut out = vec![(0, 0); sels.len()];
    for i in order {
        let l = f(sels[i]);
        let base = l.range.start as isize + delta;
        out[i] = ((base + l.a).max(0) as usize, (base + l.h).max(0) as usize);
        delta += clen(&l.text) as isize - (l.range.end - l.range.start) as isize;
        if !(l.range.is_empty() && l.text.is_empty()) {
            edits.push((l.range, l.text));
        }
    }
    Plan {
        edits,
        sel_after: out,
    }
}

/// Posición tras aplicar ediciones ordenadas y disjuntas (una inserción en la posición exacta empuja el cursor).
fn map_pos(pos: usize, edits: &[(Range<usize>, String)]) -> usize {
    let mut delta: isize = 0;
    for (r, t) in edits {
        let tl = clen(t) as isize;
        if pos >= r.end {
            delta += tl - (r.end - r.start) as isize;
        } else if pos > r.start {
            return (r.start as isize + delta + tl) as usize;
        } else {
            break;
        }
    }
    (pos as isize + delta) as usize
}

/// Rango de líneas `(primera, última)` que cubre una selección (una selección no vacía que acaba en la columna 0
/// no incluye esa última línea).
fn sel_lines(src: &dyn Src, s: Sel) -> (usize, usize) {
    let (lo, hi) = bounds(s);
    let l0 = src.char_to_line(lo);
    let mut l1 = src.char_to_line(hi);
    if hi > lo && l1 > l0 && hi == src.line_to_char(l1) {
        l1 -= 1;
    }
    (l0, l1)
}

/// Bloques de líneas fusionados (solapados o contiguos), ordenados.
fn blocks(src: &dyn Src, sels: &[Sel]) -> Vec<(usize, usize)> {
    let mut v: Vec<(usize, usize)> = sels.iter().map(|&s| sel_lines(src, s)).collect();
    v.sort();
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (a, b) in v {
        match out.last_mut() {
            Some(l) if a <= l.1 + 1 => l.1 = l.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

fn block_index(blocks: &[(usize, usize)], line: usize) -> usize {
    blocks
        .iter()
        .position(|b| line >= b.0 && line <= b.1)
        .unwrap_or(0)
}

/// Rango en caracteres de las líneas `l0..=l1` sin el salto final.
fn lines_range(src: &dyn Src, l0: usize, l1: usize) -> Range<usize> {
    src.line_to_char(l0)..src.line_to_char(l1) + src.line_len(l1)
}

// ---------------------------------------------------------------------------------------------------------------
// Comandos

/// Intro con autoindentado: hereda la sangría de la línea (hasta el cursor) y añade un nivel tras `{`, `(`, `[`
/// (y `:` en Python/YAML); entre un abridor y su cierre abre un bloque (`{⏎··|⏎}`).
pub fn enter(src: &dyn Src, sels: &[Sel], lang: Option<Lang>) -> Plan {
    let unit = Indent::detect(src).unit();
    let colon = lang.is_some_and(Lang::colon_block);
    build(sels, |s| {
        let (lo, hi) = bounds(s);
        let ls = src.line_to_char(src.char_to_line(lo));
        let prefix = src.slice(ls..lo);
        let indent = leading_ws(&prefix);
        let prev = prefix.trim_end().chars().last();
        let opening = match prev {
            Some(c) if closer_of(c).is_some() => true,
            Some(':') => colon,
            _ => false,
        };
        let next = src.char_at(hi);
        let between = prev.and_then(closer_of).is_some_and(|c| next == Some(c));
        if opening && between {
            let mid = format!("\n{indent}{unit}");
            let off = clen(&mid) as isize;
            Local::caret(lo..hi, format!("{mid}\n{indent}"), off)
        } else {
            let text = if opening {
                format!("\n{indent}{unit}")
            } else {
                format!("\n{indent}")
            };
            let off = clen(&text) as isize;
            Local::caret(lo..hi, text, off)
        }
    })
}

/// Comenta o descomenta las líneas cubiertas: si todas las no vacías ya están comentadas las descomenta; si no,
/// comenta todas en la sangría común. `None` si el lenguaje es desconocido o no admite comentarios.
pub fn toggle_comment(src: &dyn Src, sels: &[Sel], lang: Option<Lang>) -> Option<Plan> {
    let comment = lang?.comment()?;
    let bl = blocks(src, sels);
    let mut lines: Vec<(usize, String)> = Vec::new();
    for (a, b) in &bl {
        for l in *a..=*b {
            let st = src.line_to_char(l);
            let text = src.slice(st..st + src.line_len(l));
            if !text.trim().is_empty() {
                lines.push((st, text));
            }
        }
    }
    let commented = |text: &str| -> bool {
        let t = text.trim();
        match comment {
            Comment::Line(tok) => t.starts_with(tok),
            Comment::Block(o, c) => {
                t.starts_with(o) && t.ends_with(c) && t.len() >= o.len() + c.len()
            }
        }
    };
    let uncomment = !lines.is_empty() && lines.iter().all(|(_, t)| commented(t));
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    if uncomment {
        for (st, text) in &lines {
            let ind = clen(&leading_ws(text));
            let rest: String = text.chars().skip(ind).collect();
            match comment {
                Comment::Line(tok) => {
                    let n = clen(tok) + usize::from(rest[tok.len()..].starts_with(' '));
                    edits.push((st + ind..st + ind + n, String::new()));
                }
                Comment::Block(o, c) => {
                    let n = clen(o) + usize::from(rest[o.len()..].starts_with(' '));
                    edits.push((st + ind..st + ind + n, String::new()));
                    let trimmed = rest.trim_end();
                    let tl = clen(trimmed);
                    let body = &trimmed[..trimmed.len() - c.len()];
                    let m = clen(c) + usize::from(body.ends_with(' ') && body.len() > o.len());
                    let from = (st + ind + tl - m).max(st + ind + n); // sin solapar con la edición del abridor
                    edits.push((from..st + ind + tl, String::new()));
                }
            }
        }
    } else if !lines.is_empty() {
        let col = lines
            .iter()
            .map(|(_, t)| clen(&leading_ws(t)))
            .min()
            .unwrap_or(0);
        for (st, text) in &lines {
            match comment {
                Comment::Line(tok) => edits.push((st + col..st + col, format!("{tok} "))),
                Comment::Block(o, c) => {
                    edits.push((st + col..st + col, format!("{o} ")));
                    let end = st + clen(text.trim_end());
                    edits.push((end..end, format!(" {c}")));
                }
            }
        }
    }
    let sel_after = sels
        .iter()
        .map(|&(a, h)| (map_pos(a, &edits), map_pos(h, &edits)))
        .collect();
    Some(Plan { edits, sel_after })
}

/// Duplica las líneas cubiertas. `Up`: la copia queda encima y la selección en ella; `Down`: la copia queda debajo
/// y la selección la sigue.
pub fn dup_lines(src: &dyn Src, sels: &[Sel], dir: Dir) -> Plan {
    let bl = blocks(src, sels);
    let mut edits = Vec::new();
    let mut lens = Vec::new();
    for &(a, b) in &bl {
        let r = lines_range(src, a, b);
        let text = src.slice(r.clone());
        lens.push(clen(&text) + 1);
        match dir {
            Dir::Up => edits.push((r.start..r.start, format!("{text}\n"))),
            Dir::Down => edits.push((r.end..r.end, format!("\n{text}"))),
        }
    }
    let sel_after = sels
        .iter()
        .map(|&s| {
            let (a, _) = sel_lines(src, s);
            let i = block_index(&bl, a);
            let k = match dir {
                Dir::Up => i,
                Dir::Down => i + 1,
            };
            let shift: usize = lens[..k].iter().sum();
            (s.0 + shift, s.1 + shift)
        })
        .collect();
    Plan { edits, sel_after }
}

/// Mueve las líneas cubiertas una posición; los bloques que ya están en el borde del archivo no se mueven (sin
/// pánico ni cambios si no cabe).
pub fn move_lines(src: &dyn Src, sels: &[Sel], dir: Dir) -> Plan {
    let bl = blocks(src, sels);
    let n = src.len_lines();
    let last = if n > 1 && src.line_len(n - 1) == 0 {
        n - 2
    } else {
        n - 1
    };
    let mut edits = Vec::new();
    let mut shifts: Vec<isize> = Vec::new();
    for &(a, b) in &bl {
        let line = |l: usize| {
            let st = src.line_to_char(l);
            src.slice(st..st + src.line_len(l))
        };
        match dir {
            Dir::Up if a > 0 => {
                let prev = line(a - 1);
                let mut v: Vec<String> = (a..=b).map(line).collect();
                v.push(prev.clone());
                edits.push((lines_range(src, a - 1, b), v.join("\n")));
                shifts.push(-(clen(&prev) as isize + 1));
            }
            Dir::Down if b < last => {
                let next = line(b + 1);
                let mut v = vec![next.clone()];
                v.extend((a..=b).map(line));
                edits.push((lines_range(src, a, b + 1), v.join("\n")));
                shifts.push(clen(&next) as isize + 1);
            }
            _ => shifts.push(0),
        }
    }
    let sel_after = sels
        .iter()
        .map(|&s| {
            let (a, _) = sel_lines(src, s);
            let d = shifts[block_index(&bl, a)];
            ((s.0 as isize + d) as usize, (s.1 as isize + d) as usize)
        })
        .collect();
    Plan { edits, sel_after }
}

fn next_allows_pair(c: Option<char>) -> bool {
    match c {
        None => true,
        Some(c) => c.is_whitespace() || is_closer(c) || matches!(c, ',' | ';' | ':'),
    }
}

/// Escribir un carácter con pares de cierre: `([{"'`` ` insertan el par con el cursor dentro (con selección, la
/// envuelven); el cierre sobrescribe el que ya hay; `}`/`)`/`]` en una línea solo de sangría quitan un nivel.
/// Las comillas no emparejan tras una letra, dígito o `_` (ni `'` en Rust: lifetimes). `None` si `ch` no es un
/// carácter de par (la UI inserta con su camino normal).
pub fn type_char(src: &dyn Src, sels: &[Sel], ch: char, lang: Option<Lang>) -> Option<Plan> {
    let open = closer_of(ch);
    let closer = is_closer(ch);
    let quote = is_quote(ch);
    if open.is_none() && !closer && !quote {
        return None;
    }
    let unit = if closer {
        Indent::detect(src)
    } else {
        Indent::Spaces(4)
    };
    let s1 = ch.to_string();
    Some(build(sels, |s| {
        let (lo, hi) = bounds(s);
        if lo != hi {
            if open.is_some() || quote {
                let close = open.unwrap_or(ch);
                let inner = src.slice(lo..hi);
                let text = format!("{ch}{inner}{close}");
                return Local {
                    range: lo..hi,
                    text,
                    a: 1 + (s.0 - lo) as isize,
                    h: 1 + (s.1 - lo) as isize,
                };
            }
            return Local::caret(lo..hi, s1.clone(), 1);
        }
        let pos = lo;
        let next = src.char_at(pos);
        let prev = pos.checked_sub(1).and_then(|p| src.char_at(p));
        if (closer || quote) && next == Some(ch) {
            return Local::caret(pos..pos, "", 1);
        }
        if let Some(close) = open {
            if next_allows_pair(next) {
                return Local::caret(pos..pos, format!("{ch}{close}"), 1);
            }
        } else if quote {
            let after_word = prev.is_some_and(|p| p.is_alphanumeric() || p == '_' || p == ch);
            let rust_tick = ch == '\'' && lang == Some(Lang::Rust);
            if !after_word && !rust_tick && next_allows_pair(next) {
                return Local::caret(pos..pos, format!("{ch}{ch}"), 1);
            }
        } else if closer {
            let ls = src.line_to_char(src.char_to_line(pos));
            let prefix = src.slice(ls..pos);
            if !prefix.is_empty() && prefix.chars().all(|c| c == ' ' || c == '\t') {
                let cut = match unit {
                    Indent::Tab => usize::from(prefix.ends_with('\t')),
                    Indent::Spaces(n) => prefix
                        .chars()
                        .rev()
                        .take_while(|c| *c == ' ')
                        .count()
                        .min(n),
                };
                if cut > 0 {
                    return Local::caret(pos - cut..pos, s1.clone(), 1);
                }
            }
        }
        Local::caret(pos..pos, s1.clone(), 1)
    }))
}

/// Backspace: si algún cursor está dentro de un par vacío (`()`, `[]`, `{}`, `""`, `''`, ` `` `) borra ambos; el
/// resto borra su selección o el carácter anterior. `None` si ningún cursor está en un par (la UI usa su camino).
pub fn backspace_pair(src: &dyn Src, sels: &[Sel]) -> Option<Plan> {
    let in_pair = |pos: usize| -> bool {
        let prev = pos.checked_sub(1).and_then(|p| src.char_at(p));
        let next = src.char_at(pos);
        match (prev, next) {
            (Some(p), Some(n)) => closer_of(p) == Some(n) || (is_quote(p) && p == n),
            _ => false,
        }
    };
    let any = sels.iter().any(|&(a, h)| a == h && in_pair(a));
    if !any {
        return None;
    }
    Some(build(sels, |s| {
        let (lo, hi) = bounds(s);
        if lo != hi {
            Local::caret(lo..hi, "", 0)
        } else if in_pair(lo) {
            Local::caret(lo - 1..lo + 1, "", 0)
        } else if lo > 0 {
            Local::caret(lo - 1..lo, "", 0)
        } else {
            Local::caret(0..0, "", 0)
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Aplica un plan sobre una cadena (edición de atrás hacia delante).
    fn apply(text: &str, p: &Plan) -> String {
        let mut c: Vec<char> = text.chars().collect();
        let mut e = p.edits.clone();
        e.sort_by_key(|x| x.0.start);
        for (r, t) in e.into_iter().rev() {
            c.splice(r, t.chars());
        }
        c.into_iter().collect()
    }

    /// Texto con `|` como cursor (uno) -> (texto sin marca, selección).
    fn cur(s: &str) -> (String, Sel) {
        let i = s.chars().position(|c| c == '|').unwrap();
        let t: String = s.chars().filter(|c| *c != '|').collect();
        (t, (i, i))
    }

    fn with_caret(text: &str, p: &Plan) -> String {
        let mut r: Vec<char> = apply(text, p).chars().collect();
        r.insert(p.sel_after[0].1, '|');
        r.into_iter().collect()
    }

    fn run_enter(s: &str, lang: Option<Lang>) -> String {
        let (t, sel) = cur(s);
        let src = Text::new(&t);
        with_caret(&t, &enter(&src, &[sel], lang))
    }

    #[test]
    fn lang_table() {
        assert_eq!(Lang::from_ext("RS"), Some(Lang::Rust));
        assert_eq!(Lang::from_ext(".py"), Some(Lang::Python));
        assert_eq!(Lang::from_path("a/b/main.tsx"), Some(Lang::Js));
        assert_eq!(Lang::from_path("C:\\x\\Makefile"), None);
        assert_eq!(Lang::from_path(".bashrc"), None);
        assert_eq!(Lang::from_ext("zzz"), None);
    }

    #[test]
    fn indent_detection() {
        assert_eq!(Indent::detect(&Text::new("")), Indent::Spaces(4));
        assert_eq!(Indent::detect(&Text::new("a\n\tb\n\t\tc\n")), Indent::Tab);
        assert_eq!(
            Indent::detect(&Text::new("a\n  b\n    c\n  d\ne\n  f\n")),
            Indent::Spaces(2)
        );
        assert_eq!(
            Indent::detect(&Text::new("a\n    b\n        c\n")),
            Indent::Spaces(4)
        );
    }

    #[test]
    fn enter_indents_and_expands() {
        assert_eq!(run_enter("fn a() {|", Some(Lang::Rust)), "fn a() {\n    |");
        assert_eq!(
            run_enter("fn a() {|}", Some(Lang::Rust)),
            "fn a() {\n    |\n}"
        );
        assert_eq!(
            run_enter("    if x {|}", Some(Lang::Rust)),
            "    if x {\n        |\n    }"
        );
        assert_eq!(run_enter("    let a = 1;|", None), "    let a = 1;\n    |");
        assert_eq!(run_enter("    foo(|", None), "    foo(\n        |");
        // sin lenguaje de dos puntos no sangra; con Python sí
        assert_eq!(run_enter("if x:|", None), "if x:\n|");
        assert_eq!(run_enter("if x:|", Some(Lang::Python)), "if x:\n    |");
        // la sangría se limita al cursor y respeta tabuladores
        assert_eq!(run_enter("\t\tab|cd", None), "\t\tab\n\t\t|cd");
        assert_eq!(run_enter("\ta {|", None), "\ta {\n\t\t|");
        assert_eq!(run_enter("  |x", None), "  \n  |x");
    }

    #[test]
    fn enter_then_close_brace_dedents() {
        let (t, sel) = cur("fn a() {|");
        let src = Text::new(&t);
        let p = enter(&src, &[sel], Some(Lang::Rust));
        let t2 = apply(&t, &p);
        let src2 = Text::new(&t2);
        let p2 = type_char(&src2, &[p.sel_after[0]], '}', Some(Lang::Rust)).unwrap();
        assert_eq!(apply(&t2, &p2), "fn a() {\n}");
        assert_eq!(p2.sel_after[0], (10, 10));
    }

    #[test]
    fn enter_replaces_selection_and_multi() {
        let t = "a {b}\nc {d}";
        let src = Text::new(t);
        let p = enter(&src, &[(3, 4), (9, 9)], None);
        assert_eq!(apply(t, &p), "a {\n    \n}\nc {\n    d}");
        assert_eq!(p.sel_after.len(), 2);
    }

    #[test]
    fn enter_crlf_source() {
        let t = "fn a() {\r\n    x\r\n}";
        let src = Text::new(t);
        let n = src.len_chars();
        assert_eq!(n, 16);
        let p = enter(&src, &[(8, 8)], Some(Lang::Rust));
        assert_eq!(apply(&src.slice(0..n), &p), "fn a() {\n    \n    x\n}");
    }

    #[test]
    fn comment_toggle_mixed_lines() {
        let t = "a\n// b\n  c\n";
        let src = Text::new(t);
        let sels = [(0, 9)];
        let p = toggle_comment(&src, &sels, Some(Lang::Rust)).unwrap();
        let t2 = apply(t, &p);
        assert_eq!(t2, "// a\n// // b\n//   c\n");
        let src2 = Text::new(&t2);
        let p2 = toggle_comment(&src2, &p.sel_after, Some(Lang::Rust)).unwrap();
        assert_eq!(apply(&t2, &p2), t);
    }

    #[test]
    fn comment_toggle_common_column_and_blank() {
        let t = "    a\n\n      b";
        let src = Text::new(t);
        let p = toggle_comment(&src, &[(0, t.chars().count())], Some(Lang::Python)).unwrap();
        let t2 = apply(t, &p);
        assert_eq!(t2, "    # a\n\n    #   b");
        let p2 = toggle_comment(&Text::new(&t2), &p.sel_after, Some(Lang::Python)).unwrap();
        assert_eq!(apply(&t2, &p2), t);
    }

    #[test]
    fn comment_block_langs_and_none() {
        let t = "a { }\nb";
        let src = Text::new(t);
        let p = toggle_comment(&src, &[(0, 7)], Some(Lang::Css)).unwrap();
        let t2 = apply(t, &p);
        assert_eq!(t2, "/* a { } */\n/* b */");
        let p2 = toggle_comment(&Text::new(&t2), &p.sel_after, Some(Lang::Css)).unwrap();
        assert_eq!(apply(&t2, &p2), t);
        assert!(toggle_comment(&src, &[(0, 0)], None).is_none());
        assert!(toggle_comment(&src, &[(0, 0)], Some(Lang::Json)).is_none());
    }

    #[test]
    fn comment_selection_ending_at_col0_excludes_last_line() {
        let t = "a\nb\nc";
        let p = toggle_comment(&Text::new(t), &[(0, 4)], Some(Lang::Rust)).unwrap();
        assert_eq!(apply(t, &p), "// a\n// b\nc");
        let p = toggle_comment(&Text::new(t), &[(0, 0)], Some(Lang::Rust)).unwrap();
        assert_eq!(apply(t, &p), "// a\nb\nc");
    }

    #[test]
    fn comment_blank_only_is_noop() {
        let p = toggle_comment(&Text::new("\n\n"), &[(0, 2)], Some(Lang::Rust)).unwrap();
        assert!(p.edits.is_empty());
    }

    #[test]
    fn pairs_insert_overwrite_and_backspace() {
        let src = Text::new("");
        let p = type_char(&src, &[(0, 0)], '(', None).unwrap();
        assert_eq!(apply("", &p), "()");
        assert_eq!(p.sel_after[0], (1, 1));
        // `)` sobrescribe
        let src = Text::new("()");
        let p = type_char(&src, &[(1, 1)], ')', None).unwrap();
        assert!(p.edits.is_empty());
        assert_eq!(p.sel_after[0], (2, 2));
        // Backspace en par vacío borra ambos
        let p = backspace_pair(&src, &[(1, 1)]).unwrap();
        assert_eq!(apply("()", &p), "");
        assert_eq!(p.sel_after[0], (0, 0));
        // fuera de un par: None
        assert!(backspace_pair(&Text::new("(a)"), &[(2, 2)]).is_none());
        assert!(backspace_pair(&Text::new("(a)"), &[(1, 1)]).is_none());
        // corchetes, llaves, comillas
        for (c, e) in [('[', "[]"), ('{', "{}"), ('"', "\"\""), ('`', "``")] {
            let p = type_char(&Text::new(""), &[(0, 0)], c, None).unwrap();
            assert_eq!(apply("", &p), e);
        }
        // no empareja si el siguiente es una letra
        let p = type_char(&Text::new("x"), &[(0, 0)], '(', None).unwrap();
        assert_eq!(apply("x", &p), "(x");
        // otros caracteres: sin tratamiento
        assert!(type_char(&Text::new(""), &[(0, 0)], 'a', None).is_none());
    }

    #[test]
    fn quotes_do_not_pair_after_letter() {
        let src = Text::new("don");
        let p = type_char(&src, &[(3, 3)], '\'', None).unwrap();
        assert_eq!(apply("don", &p), "don'");
        let src = Text::new("a = ");
        let p = type_char(&src, &[(4, 4)], '"', None).unwrap();
        assert_eq!(apply("a = ", &p), "a = \"\"");
        // `""` + comilla: sobrescribe en vez de abrir otra
        let src = Text::new("\"\"");
        let p = type_char(&src, &[(1, 1)], '"', None).unwrap();
        assert!(p.edits.is_empty());
        assert_eq!(p.sel_after[0], (2, 2));
        // lifetimes en Rust
        let p = type_char(&Text::new("&"), &[(1, 1)], '\'', Some(Lang::Rust)).unwrap();
        assert_eq!(apply("&", &p), "&'");
    }

    #[test]
    fn wrap_selection_and_replace_with_closer() {
        let src = Text::new("abc");
        let p = type_char(&src, &[(0, 3)], '(', None).unwrap();
        assert_eq!(apply("abc", &p), "(abc)");
        assert_eq!(p.sel_after[0], (1, 4));
        let p = type_char(&src, &[(3, 0)], '"', None).unwrap();
        assert_eq!(p.sel_after[0], (4, 1));
        let p = type_char(&src, &[(0, 3)], ')', None).unwrap();
        assert_eq!(apply("abc", &p), ")");
    }

    #[test]
    fn closer_dedents_indent_only_line() {
        let t = "a\n    b\n{\n    ";
        let p = type_char(&Text::new(t), &[(14, 14)], '}', None).unwrap();
        assert_eq!(apply(t, &p), "a\n    b\n{\n}");
        let t_tab = "a\n\tb\n\t";
        let p = type_char(&Text::new(t_tab), &[(6, 6)], '}', None).unwrap();
        assert_eq!(apply(t_tab, &p), "a\n\tb\n}");
        // con texto antes en la línea no dedenta
        let p = type_char(&Text::new("  x"), &[(3, 3)], ')', None).unwrap();
        assert_eq!(apply("  x", &p), "  x)");
    }

    #[test]
    fn dup_down_up_and_boundaries() {
        let t = "a\nb\nc";
        let src = Text::new(t);
        let p = dup_lines(&src, &[(2, 2)], Dir::Down);
        assert_eq!(apply(t, &p), "a\nb\nb\nc");
        assert_eq!(p.sel_after[0], (4, 4));
        let p = dup_lines(&src, &[(2, 2)], Dir::Up);
        assert_eq!(apply(t, &p), "a\nb\nb\nc");
        assert_eq!(p.sel_after[0], (2, 2));
        // última línea sin salto final y primera línea
        let p = dup_lines(&src, &[(4, 4)], Dir::Down);
        assert_eq!(apply(t, &p), "a\nb\nc\nc");
        let p = dup_lines(&src, &[(0, 0)], Dir::Up);
        assert_eq!(apply(t, &p), "a\na\nb\nc");
        // documento vacío
        let e = Text::new("");
        assert_eq!(apply("", &dup_lines(&e, &[(0, 0)], Dir::Down)), "\n");
        // varias líneas y varias selecciones
        let p = dup_lines(&src, &[(0, 3), (4, 4)], Dir::Down);
        assert_eq!(apply(t, &p), "a\nb\nc\na\nb\nc");
        let t4 = "a\nb\nc\nd";
        let p = dup_lines(&Text::new(t4), &[(0, 0), (4, 4)], Dir::Down);
        assert_eq!(apply(t4, &p), "a\na\nb\nc\nc\nd");
        assert_eq!(p.sel_after, vec![(2, 2), (8, 8)]);
    }

    #[test]
    fn move_lines_swap_and_limits() {
        let t = "a\nb\nc";
        let src = Text::new(t);
        let p = move_lines(&src, &[(2, 2)], Dir::Up);
        assert_eq!(apply(t, &p), "b\na\nc");
        assert_eq!(p.sel_after[0], (0, 0));
        let p = move_lines(&src, &[(2, 2)], Dir::Down);
        assert_eq!(apply(t, &p), "a\nc\nb");
        assert_eq!(p.sel_after[0], (4, 4));
        // en los bordes: sin cambios y sin pánico
        let p = move_lines(&src, &[(0, 0)], Dir::Up);
        assert!(p.edits.is_empty());
        assert_eq!(p.sel_after, vec![(0, 0)]);
        let p = move_lines(&src, &[(4, 4)], Dir::Down);
        assert!(p.edits.is_empty());
        // salto final: la línea fantasma no cuenta
        let t2 = "a\nb\n";
        let s2 = Text::new(t2);
        assert!(move_lines(&s2, &[(2, 2)], Dir::Down).edits.is_empty());
        assert_eq!(apply(t2, &move_lines(&s2, &[(0, 0)], Dir::Down)), "b\na\n");
        // bloque de varias líneas
        let t3 = "a\nb\nc\nd";
        let p = move_lines(&Text::new(t3), &[(2, 5)], Dir::Down);
        assert_eq!(apply(t3, &p), "a\nd\nb\nc");
        assert_eq!(p.sel_after[0], (4, 7));
        // documento vacío
        assert!(move_lines(&Text::new(""), &[(0, 0)], Dir::Up)
            .edits
            .is_empty());
        assert!(move_lines(&Text::new(""), &[(0, 0)], Dir::Down)
            .edits
            .is_empty());
    }

    #[test]
    fn multi_selection_plans_cover_all() {
        let t = "a\n\nb\nc";
        let src = Text::new(t);
        let p = toggle_comment(&src, &[(0, 0), (3, 3)], Some(Lang::Rust)).unwrap();
        assert_eq!(apply(t, &p), "// a\n\n// b\nc");
        assert_eq!(p.sel_after.len(), 2);
        // type_char multicursor
        let src = Text::new("  ");
        let p = type_char(&src, &[(0, 0), (2, 2)], '(', None).unwrap();
        assert_eq!(apply("  ", &p), "()  ()");
        assert_eq!(p.sel_after, vec![(1, 1), (5, 5)]);
        // backspace multicursor
        let src = Text::new("()x[]");
        let p = backspace_pair(&src, &[(1, 1), (4, 4)]).unwrap();
        assert_eq!(apply("()x[]", &p), "x");
        assert_eq!(p.sel_after, vec![(0, 0), (1, 1)]);
        let p = move_lines(&Text::new("a\nb\nc\nd\ne"), &[(2, 2), (6, 6)], Dir::Up);
        assert_eq!(apply("a\nb\nc\nd\ne", &p), "b\na\nd\nc\ne");
    }

    #[test]
    fn apply_with_document_is_one_undo() {
        let mut d = Document::new_file();
        d.insert(0, "a\nb\nc").unwrap();
        let sels = [(0, 4)];
        let p = toggle_comment(&d, &sels, Some(Lang::Rust)).unwrap();
        p.apply(&mut d, 0).unwrap();
        assert_eq!(d.text(), "// a\n// b\nc");
        assert!(d.undo().is_some());
        assert_eq!(d.text(), "a\nb\nc");
        let p = enter(&d, &[(1, 1)], None);
        p.apply(&mut d, 0).unwrap();
        assert_eq!(d.text(), "a\n\nb\nc");
        let p = move_lines(&d, &[(3, 3)], Dir::Up);
        p.apply(&mut d, 0).unwrap();
        assert_eq!(d.text(), "a\nb\n\nc");
    }

    #[test]
    fn crlf_origin_normalised_per_command() {
        let t = "a\r\nb\r\nc";
        let src = Text::new(t);
        let n = src.len_chars();
        let norm = src.slice(0..n);
        assert_eq!(norm, "a\nb\nc");
        let p = dup_lines(&src, &[(0, 0)], Dir::Down);
        assert_eq!(apply(&norm, &p), "a\na\nb\nc");
        let p = move_lines(&src, &[(0, 0)], Dir::Down);
        assert_eq!(apply(&norm, &p), "b\na\nc");
        let p = toggle_comment(&src, &[(0, n)], Some(Lang::Shell)).unwrap();
        assert_eq!(apply(&norm, &p), "# a\n# b\n# c");
    }

    #[test]
    fn qa_block_uncomment_without_overlap() {
        for (txt, lang, want) in [
            ("/* */", Lang::Css, ""),
            ("<!-- -->", Lang::Html, ""),
            ("/**/", Lang::Css, ""),
            ("<!---->", Lang::Html, ""),
            ("/* a */", Lang::Css, "a"),
        ] {
            let src = Text::new(txt);
            let p = toggle_comment(&src, &[(0, 0)], Some(lang)).unwrap();
            for w in p.edits.windows(2) {
                assert!(w[0].0.end <= w[1].0.start, "ediciones solapadas en {txt:?}");
            }
            assert_eq!(apply(txt, &p), want, "{txt:?}");
        }
    }
}
