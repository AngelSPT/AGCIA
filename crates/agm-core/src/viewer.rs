//! Visor de código de solo lectura (story 14, FR-6/FR-9). Sin UI: lectura (con tope), troceado en líneas,
//! resaltado con `syntect` (S17) y búsqueda difusa por nombre (Ctrl+P).
//!
//! Lectura: carpetas WSL -> `READ_FILE` del helper compartido (no UNC: `\\wsl.localhost` es mucho más lento,
//! architecture §5; ni `wsl.exe` por lectura: ~190 ms de arranque); carpetas de Windows -> `std::fs`.
//! Los syntaxes/temas se cargan una sola vez (`preload`, desde un hilo tras el primer frame, NFR-1).
use crate::tree::{HelperPool, Root};
use std::ops::Range;
use std::sync::OnceLock;
use syntect::easy::HighlightLines;
use std::str::FromStr;
use syntect::highlighting::{Color, ScopeSelectors, StyleModifier, Theme, ThemeItem, ThemeSettings};
use syntect::parsing::{SyntaxReference, SyntaxSet};

/// Tope de lectura: por encima se trunca y se avisa (un archivo de 1 MB entra entero).
pub const MAX_BYTES: u64 = 2 * 1024 * 1024;
/// Las líneas más largas se cortan al mostrarlas (minificados): ni se resaltan ni se pintan enteras.
pub const MAX_LINE_CHARS: usize = 2000;
/// Ancho del tabulador al expandirlo.
const TAB: usize = 4;

/// Contenido leído de un fichero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    pub text: String,
    pub truncated: bool,
    pub total: u64,
    /// Contiene NUL en los primeros 8 KB: no se muestra como texto.
    pub binary: bool,
}

/// Convierte bytes crudos en [`Loaded`]. Si estaba truncado se descarta la línea cortada a medias.
pub fn decode(mut data: Vec<u8>, truncated: bool, total: u64) -> Loaded {
    if data.iter().take(8192).any(|&b| b == 0) {
        return Loaded { text: String::new(), truncated, total, binary: true };
    }
    if truncated {
        if let Some(i) = data.iter().rposition(|&b| b == b'\n') {
            data.truncate(i + 1);
        }
    }
    Loaded { text: String::from_utf8_lossy(&data).into_owned(), truncated, total, binary: false }
}

/// Lee `full` (ruta en el sistema de `root`). Bloqueante: llamar desde un hilo de fondo.
pub fn load(root: &Root, full: &str, pool: &HelperPool) -> Result<Loaded, String> {
    match root {
        Root::Wsl { distro, .. } => {
            let (data, truncated, total) = pool.read_file(distro, full, MAX_BYTES)?;
            Ok(decode(data, truncated, total))
        }
        Root::Local { .. } => {
            use std::io::Read;
            let f = std::fs::File::open(full).map_err(|e| format!("no se pudo abrir {full}: {e}"))?;
            let meta = f.metadata().map_err(|e| e.to_string())?;
            if !meta.is_file() {
                return Err("no es un fichero regular".into());
            }
            let mut buf = Vec::with_capacity(meta.len().min(MAX_BYTES) as usize);
            f.take(MAX_BYTES).read_to_end(&mut buf).map_err(|e| e.to_string())?;
            let truncated = meta.len() > buf.len() as u64;
            Ok(decode(buf, truncated, meta.len()))
        }
    }
}

/// Líneas listas para pintar: sin `\r`, tabuladores expandidos, cortadas a [`MAX_LINE_CHARS`].
pub fn split_lines(text: &str) -> Vec<String> {
    text.lines().map(prepare_line).collect()
}

fn prepare_line(l: &str) -> String {
    let mut out = String::with_capacity(l.len());
    let mut col = 0;
    for ch in l.chars() {
        if col >= MAX_LINE_CHARS {
            out.push('…');
            break;
        }
        if ch == '\t' {
            let n = TAB - col % TAB;
            out.extend(std::iter::repeat_n(' ', n));
            col += n;
        } else {
            out.push(ch);
            col += 1;
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Resaltado
// ---------------------------------------------------------------------------------------------

struct Assets {
    ss: SyntaxSet,
    theme: Theme,
}

static ASSETS: OnceLock<Assets> = OnceLock::new();

fn assets() -> &'static Assets {
    ASSETS.get_or_init(|| {
        let ss = SyntaxSet::load_defaults_newlines();
        Assets { ss, theme: theme_from_tokens(agm_theme::dark()) }
    })
}

fn rgb_color(c: u32) -> Color {
    Color { r: (c >> 16) as u8, g: (c >> 8) as u8, b: c as u8, a: 0xFF }
}

/// Tema de `syntect` construido en memoria desde los tokens `syntax.*`, `terminal.{fg,bg,cursor,selection}` (story 22,
/// FR-23); no hay `.tmTheme` en disco. Neutros + pocos matices: operadores y puntuación en el neutro `syntax.punct`;
/// el acento (beige) solo aparece como cursor y selección, nunca como color de sintaxis. Todos los pares
/// (color, fondo) están declarados en `agm_theme::PAIRS` y pasan ≥ 4,5:1.
pub fn theme_from_tokens(t: &agm_theme::Theme) -> Theme {
    let s = &t.syntax;
    // De más general a más específico; con igual especificidad gana la regla posterior.
    let rules: &[(&str, u32)] = &[
        ("comment, punctuation.definition.comment", s.comment),
        ("keyword, storage, keyword.control, storage.modifier, entity.name.tag, keyword.other, variable.language", s.keyword),
        ("punctuation, keyword.operator, meta.brace, punctuation.separator, punctuation.terminator, punctuation.accessor", s.punct),
        ("string, punctuation.definition.string, punctuation.definition.string.begin, punctuation.definition.string.end", s.string),
        ("constant.numeric, constant.numeric punctuation", s.number),
        ("constant, support.constant, constant.character.escape, constant.language", s.constant),
        ("entity.name.function, support.function, variable.function, meta.function-call entity.name, entity.name.function.decorator, meta.annotation", s.function),
        ("entity.name.type, entity.name.class, entity.name.struct, entity.name.enum, entity.name.trait, entity.name.namespace, entity.other.inherited-class, support.type, support.class, storage.type.numeric, storage.type.primitive, entity.other.attribute-name", s.r#type),
    ];
    let scopes = rules
        .iter()
        .map(|(sel, c)| ThemeItem {
            scope: ScopeSelectors::from_str(sel).expect("selector de scope válido"),
            style: StyleModifier { foreground: Some(rgb_color(*c)), background: None, font_style: None },
        })
        .collect();
    Theme {
        name: Some("agcia-dark".into()),
        author: Some("AGCIA (tokens agm-theme)".into()),
        settings: ThemeSettings {
            foreground: Some(rgb_color(t.terminal.fg)),
            background: Some(rgb_color(t.terminal.bg)),
            caret: Some(rgb_color(t.terminal.cursor)),
            selection: Some(rgb_color(t.terminal.selection)),
            selection_foreground: Some(rgb_color(t.terminal.fg)),
            ..ThemeSettings::default()
        },
        scopes,
    }
}

/// Carga syntaxes y tema (idempotente, bloqueante). Se llama desde un hilo tras el primer frame.
pub fn preload() {
    let _ = assets();
}

/// Un tramo coloreado de una línea: rango en bytes y color `0xRRGGBB`.
pub type Span = (Range<usize>, u32);

/// Resaltador incremental de un fichero: se alimenta línea a línea (el estado de análisis es secuencial).
pub struct Highlighter {
    hl: Option<HighlightLines<'static>>,
    /// Nombre del lenguaje detectado (`Rust`, `Python`, `XML`…) o `Texto`.
    pub language: String,
}

impl Highlighter {
    /// Elige el lenguaje por extensión/nombre; si no, por la primera línea (`#!/usr/bin/env python`, `<?xml`).
    pub fn new(path: &str, first_line: &str) -> Self {
        let a = assets();
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        let ext = name.rsplit_once('.').map(|x| x.1).unwrap_or("");
        let syn: Option<&'static SyntaxReference> = a
            .ss
            .find_syntax_by_extension(ext)
            .or_else(|| a.ss.find_syntax_by_extension(name))
            .or_else(|| a.ss.find_syntax_by_first_line(first_line))
            .filter(|s| s.name != "Plain Text");
        match syn {
            Some(s) => Highlighter { hl: Some(HighlightLines::new(s, &a.theme)), language: s.name.clone() },
            None => Highlighter { hl: None, language: "Texto".into() },
        }
    }

    /// Spans de la siguiente línea (sin salto de línea). Texto plano => vacío (se pinta con el color por defecto).
    pub fn line(&mut self, text: &str) -> Vec<Span> {
        let Some(hl) = self.hl.as_mut() else { return Vec::new() };
        // Una línea cortada por `MAX_LINE_CHARS` no se analiza: evita el coste de minificados.
        if text.ends_with('…') && text.chars().count() > MAX_LINE_CHARS {
            return Vec::new();
        }
        let mut with_nl = String::with_capacity(text.len() + 1);
        with_nl.push_str(text);
        with_nl.push('\n');
        let Ok(parts) = hl.highlight_line(&with_nl, &assets().ss) else { return Vec::new() };
        let mut out = Vec::with_capacity(parts.len());
        let mut pos = 0;
        for (st, s) in parts {
            let end = (pos + s.len()).min(text.len());
            if end > pos {
                let c = st.foreground;
                out.push((pos..end, (c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32));
            }
            pos += s.len();
        }
        out
    }
}

/// Cada cuántas líneas se guarda un punto de reanudación del análisis (story 34, architecture §8.3).
pub const CHECKPOINT_EVERY: usize = 64;

/// Resaltador INCREMENTAL para el editor (story 34): guarda un punto de reanudación (`ParseState` + `HighlightState`)
/// cada [`CHECKPOINT_EVERY`] líneas. Tras una edición en la línea `L` solo se invalida desde el punto anterior a `L`;
/// el resto se recalcula bajo demanda (hasta donde se mira) y con presupuesto de tiempo por llamada.
pub struct IncHighlighter {
    syntax: Option<&'static SyntaxReference>,
    hl: syntect::highlighting::Highlighter<'static>,
    /// Nombre del lenguaje (`Rust`, `Texto`...).
    pub language: String,
    spans: Vec<Vec<Span>>,
    /// `ck[k]` = estado al empezar la línea `k * CHECKPOINT_EVERY`.
    ck: Vec<(syntect::parsing::ParseState, syntect::highlighting::HighlightState)>,
    /// Estado al empezar la línea `spans.len()`.
    cur: Option<(syntect::parsing::ParseState, syntect::highlighting::HighlightState)>,
}

impl IncHighlighter {
    /// Mismo criterio de lenguaje que [`Highlighter::new`].
    pub fn new(path: &str, first_line: &str) -> Self {
        let a = assets();
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        let ext = name.rsplit_once('.').map(|x| x.1).unwrap_or("");
        let syntax = a
            .ss
            .find_syntax_by_extension(ext)
            .or_else(|| a.ss.find_syntax_by_extension(name))
            .or_else(|| a.ss.find_syntax_by_first_line(first_line))
            .filter(|s| s.name != "Plain Text");
        let hl = syntect::highlighting::Highlighter::new(&a.theme);
        let language = syntax.map_or_else(|| "Texto".to_string(), |s| s.name.clone());
        let mut h = IncHighlighter { syntax, hl, language, spans: Vec::new(), ck: Vec::new(), cur: None };
        h.reset();
        h
    }

    fn fresh(&self) -> Option<(syntect::parsing::ParseState, syntect::highlighting::HighlightState)> {
        self.syntax.map(|s| (syntect::parsing::ParseState::new(s), syntect::highlighting::HighlightState::new(&self.hl, syntect::parsing::ScopeStack::new())))
    }

    fn reset(&mut self) {
        self.spans.clear();
        self.ck.clear();
        self.cur = self.fresh();
        if let Some(c) = self.cur.clone() {
            self.ck.push(c);
        }
    }

    /// Líneas `0..valid()` tienen resaltado calculado. Un texto plano no tiene nada que calcular.
    pub fn valid(&self) -> usize {
        self.spans.len()
    }

    /// `true` si el lenguaje no tiene sintaxis (nada que resaltar).
    pub fn is_plain(&self) -> bool {
        self.syntax.is_none()
    }

    /// Spans de la línea `i` si ya están calculados.
    pub fn spans(&self, i: usize) -> Option<&Vec<Span>> {
        self.spans.get(i)
    }

    /// Una edición tocó la línea `line` (o insertó/borró líneas a partir de ella): se descarta desde el punto de
    /// reanudación que la precede; lo anterior sigue siendo válido.
    pub fn invalidate_from(&mut self, line: usize) {
        if self.syntax.is_none() || line >= self.spans.len() {
            return; // nada calculado a partir de ahí
        }
        let k = (line / CHECKPOINT_EVERY).min(self.ck.len().saturating_sub(1));
        let keep = k * CHECKPOINT_EVERY;
        if keep >= self.spans.len() {
            return; // ya estaba invalidado por debajo
        }
        self.spans.truncate(keep);
        self.ck.truncate(k + 1);
        self.cur = self.ck.last().cloned();
    }

    /// Calcula líneas desde `valid()` hasta `until` (exclusiva) mientras quede `budget`. Devuelve `true` si llegó a
    /// `until` o se acabó el texto (`line_of` devuelve `None`). Las líneas se piden por número (sin copiar el texto entero).
    pub fn advance(&mut self, line_of: &mut dyn FnMut(usize) -> Option<String>, until: usize, budget: std::time::Duration) -> bool {
        if self.syntax.is_none() {
            return true;
        }
        let t0 = std::time::Instant::now();
        let a = assets();
        while self.spans.len() < until {
            let i = self.spans.len();
            let Some(text) = line_of(i) else { return true };
            let Some((ps, hs)) = self.cur.as_mut() else { return true };
            let sp = if text.chars().count() > MAX_LINE_CHARS {
                Vec::new() // minificados: ni se analizan (el estado sigue por la línea siguiente)
            } else {
                let mut with_nl = String::with_capacity(text.len() + 1);
                with_nl.push_str(&text);
                with_nl.push('\n');
                match ps.parse_line(&with_nl, &a.ss) {
                    Ok(ops) => {
                        let mut out = Vec::new();
                        let mut pos = 0;
                        for (st, s) in syntect::highlighting::HighlightIterator::new(hs, &ops, &with_nl, &self.hl) {
                            let end = (pos + s.len()).min(text.len());
                            if end > pos {
                                let c = st.foreground;
                                out.push((pos..end, (c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32));
                            }
                            pos += s.len();
                        }
                        out
                    }
                    Err(_) => Vec::new(),
                }
            };
            self.spans.push(sp);
            if self.spans.len() % CHECKPOINT_EVERY == 0 {
                if let Some(c) = self.cur.clone() {
                    self.ck.push(c);
                }
            }
            if t0.elapsed() >= budget && self.spans.len() < until {
                return false;
            }
        }
        true
    }
}

// ---------------------------------------------------------------------------------------------
// Búsqueda por nombre (Ctrl+P)
// ---------------------------------------------------------------------------------------------

/// Pliega un carácter para comparar: minúscula y sin marca diacrítica latina (`á`→`a`, `ñ`→`n`, `ü`→`u`, `ç`→`c`).
/// Cubre Latin-1 y Latin Extended-A, que es lo que aparece en nombres de archivo en español/portugués/francés/etc.
/// Es 1→1 (cada carácter da uno), así que las posiciones y la longitud de la ruta no cambian. Los demás alfabetos
/// (cirílico, CJK...) solo se pasan a minúscula.
#[inline]
pub fn fold_char(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    match c {
        'À'..='Å' | 'à'..='å' | 'Ā' | 'ā' | 'Ă' | 'ă' | 'Ą' | 'ą' => 'a',
        'Ç' | 'ç' | 'Ć' | 'ć' | 'Ĉ' | 'ĉ' | 'Ċ' | 'ċ' | 'Č' | 'č' => 'c',
        'Ď' | 'ď' | 'Đ' | 'đ' | 'Ð' | 'ð' => 'd',
        'È'..='Ë' | 'è'..='ë' | 'Ē' | 'ē' | 'Ĕ' | 'ĕ' | 'Ė' | 'ė' | 'Ę' | 'ę' | 'Ě' | 'ě' => 'e',
        'Ĝ' | 'ĝ' | 'Ğ' | 'ğ' | 'Ġ' | 'ġ' | 'Ģ' | 'ģ' => 'g',
        'Ĥ' | 'ĥ' | 'Ħ' | 'ħ' => 'h',
        'Ì'..='Ï' | 'ì'..='ï' | 'Ĩ' | 'ĩ' | 'Ī' | 'ī' | 'Ĭ' | 'ĭ' | 'Į' | 'į' | 'İ' | 'ı' => 'i',
        'Ĵ' | 'ĵ' => 'j',
        'Ķ' | 'ķ' => 'k',
        'Ĺ' | 'ĺ' | 'Ļ' | 'ļ' | 'Ľ' | 'ľ' | 'Ŀ' | 'ŀ' | 'Ł' | 'ł' => 'l',
        'Ñ' | 'ñ' | 'Ń' | 'ń' | 'Ņ' | 'ņ' | 'Ň' | 'ň' => 'n',
        'Ò'..='Ö' | 'ò'..='ö' | 'Ø' | 'ø' | 'Ō' | 'ō' | 'Ŏ' | 'ŏ' | 'Ő' | 'ő' => 'o',
        'Ŕ' | 'ŕ' | 'Ŗ' | 'ŗ' | 'Ř' | 'ř' => 'r',
        'Ś' | 'ś' | 'Ŝ' | 'ŝ' | 'Ş' | 'ş' | 'Š' | 'š' => 's',
        'Ţ' | 'ţ' | 'Ť' | 'ť' | 'Ŧ' | 'ŧ' => 't',
        'Ù'..='Ü' | 'ù'..='ü' | 'Ũ' | 'ũ' | 'Ū' | 'ū' | 'Ŭ' | 'ŭ' | 'Ů' | 'ů' | 'Ű' | 'ű' | 'Ų' | 'ų' => 'u',
        'Ŵ' | 'ŵ' => 'w',
        'Ý' | 'ý' | 'ÿ' | 'Ŷ' | 'ŷ' | 'Ÿ' => 'y',
        'Ź' | 'ź' | 'Ż' | 'ż' | 'Ž' | 'ž' => 'z',
        // otros alfabetos: solo minúscula
        _ => c.to_lowercase().next().unwrap_or(c),
    }
}

/// Clave de comparación: `fold_char` de cada carácter, sin espacios si `strip_ws`.
pub fn fold_key(s: &str, strip_ws: bool) -> Vec<char> {
    let mut v = Vec::with_capacity(s.len());
    for c in s.chars() {
        // Marcas combinantes U+0300..U+036F (NFD): se descartan, así `a\u{301}` ≡ `á` ≡ `a`.
        if ('\u{300}'..='\u{36f}').contains(&c) || (strip_ws && c.is_whitespace()) {
            continue;
        }
        v.push(fold_char(c));
    }
    v
}

/// Puntuación sobre claves ya plegadas (`p` = ruta, `name_start` = índice del nombre, `q` = consulta).
fn score_key(p: &[char], name_start: usize, q: &[char]) -> Option<i64> {
    if q.is_empty() {
        return Some(0);
    }
    let mut score = 0i64;
    let (mut qi, mut prev) = (0usize, None::<usize>);
    for (i, &c) in p.iter().enumerate() {
        if qi < q.len() && c == q[qi] {
            score += 1;
            if i > 0 && prev == Some(i - 1) {
                score += 5; // contiguo
            }
            if i == 0 || matches!(p[i - 1], '/' | '\\' | '_' | '-' | '.' | ' ') {
                score += 8; // inicio de palabra
            }
            if i >= name_start {
                score += 3; // dentro del nombre
            }
            prev = Some(i);
            qi += 1;
        }
    }
    if qi < q.len() {
        return None;
    }
    // el nombre contiene la consulta tal cual: gran premio
    let name = &p[name_start..];
    if name.windows(q.len()).any(|w| w == q) {
        score += 40;
    }
    if name.starts_with(q) {
        score += 20;
    }
    Some(score * 10 - p.len() as i64)
}

fn name_start_of(p: &[char]) -> usize {
    p.iter().rposition(|&c| c == '/' || c == '\\').map_or(0, |i| i + 1)
}

/// Puntuación de `query` (subsecuencia, sin distinguir mayúsculas ni acentos) sobre la ruta `path`; `None` si no coincide.
/// Premia coincidir en el nombre de archivo, el inicio de palabra y los caracteres contiguos, y penaliza rutas largas.
pub fn fuzzy_score(path: &str, query: &str) -> Option<i64> {
    let q = fold_key(query, true);
    let p = fold_key(path, false);
    score_key(&p, name_start_of(&p), &q)
}

/// Posiciones (índices de `char` en `path`) de las letras que casan con `query`, para resaltarlas en la paleta (story 25).
/// Misma regla que [`fuzzy_score`] (subsecuencia sin mayúsculas ni acentos), pero prefiere que todo case dentro del
/// nombre de archivo; si no cabe ahí, usa la primera subsecuencia de la ruta entera.
pub fn fuzzy_positions(path: &str, query: &str) -> Vec<usize> {
    let q = fold_key(query, true);
    if q.is_empty() {
        return Vec::new();
    }
    let chars: Vec<char> = path.chars().collect();
    let keys: Vec<(usize, char)> = chars.iter().enumerate().filter(|(_, c)| !('\u{300}'..='\u{36f}').contains(c)).map(|(i, &c)| (i, fold_char(c))).collect();
    let ns = name_start_of(&chars);
    let from = |start: usize| -> Option<Vec<usize>> {
        let mut out = Vec::with_capacity(q.len());
        for &(i, c) in keys.iter().filter(|(i, _)| *i >= start) {
            if out.len() < q.len() && c == q[out.len()] {
                out.push(i);
            }
        }
        (out.len() == q.len()).then_some(out)
    };
    from(ns).or_else(|| from(0)).unwrap_or_default()
}

/// Los `limit` mejores resultados (índices en `paths`), de mayor a menor puntuación.
pub fn fuzzy_filter(paths: &[String], query: &str, limit: usize) -> Vec<usize> {
    FuzzyIndex::new(paths).filter(query, limit, &|| false).unwrap_or_default()
}

/// Índice de búsqueda: la clave normalizada (minúsculas, sin acentos) de cada ruta se calcula UNA vez al listar, así cada
/// pulsación solo recorre claves ya plegadas (sin asignaciones por ruta).
pub struct FuzzyIndex {
    keys: Vec<Box<[char]>>,
    name_start: Vec<u32>,
}

impl FuzzyIndex {
    pub fn new(paths: &[String]) -> Self {
        let mut keys = Vec::with_capacity(paths.len());
        let mut name_start = Vec::with_capacity(paths.len());
        for p in paths {
            let k = fold_key(p, false);
            name_start.push(name_start_of(&k) as u32);
            keys.push(k.into_boxed_slice());
        }
        FuzzyIndex { keys, name_start }
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Los `limit` mejores índices; `None` si `cancelled()` devuelve `true` a mitad de la búsqueda (se consulta cada
    /// 1024 rutas: una pulsación nueva descarta la búsqueda anterior sin esperar a que termine).
    pub fn filter(&self, query: &str, limit: usize, cancelled: &dyn Fn() -> bool) -> Option<Vec<usize>> {
        let q = fold_key(query, true);
        let mut v: Vec<(i64, usize)> = Vec::new();
        for (i, k) in self.keys.iter().enumerate() {
            if i % 1024 == 0 && cancelled() {
                return None;
            }
            if let Some(s) = score_key(k, self.name_start[i] as usize, &q) {
                v.push((s, i));
            }
        }
        let cmp = |a: &(i64, usize), b: &(i64, usize)| b.0.cmp(&a.0).then(a.1.cmp(&b.1));
        if v.len() > limit {
            v.select_nth_unstable_by(limit, cmp);
            v.truncate(limit);
        }
        v.sort_by(cmp);
        Some(v.into_iter().map(|x| x.1).collect())
    }
}

#[cfg(test)]
mod tests {
    /// Story 34: el resaltado incremental tras una edición coincide con el resaltado completo desde cero, y solo se
    /// recalcula desde el punto de reanudación anterior a la edición.
    #[test]
    fn el_resaltado_incremental_coincide_con_el_completo() {
        let mut lines: Vec<String> = (0..300).map(|i| if i % 50 == 7 { format!("let s = \"cadena {i}\"; // fin") } else { format!("fn f{i}(x: u32) -> u32 {{ x + {i} }}") }).collect();
        let full = |ls: &Vec<String>| {
            let mut h = IncHighlighter::new("a.rs", &ls[0]);
            h.advance(&mut |i| ls.get(i).cloned(), usize::MAX, std::time::Duration::from_secs(60));
            (0..ls.len()).map(|i| h.spans(i).unwrap().clone()).collect::<Vec<_>>()
        };
        let mut h = IncHighlighter::new("a.rs", &lines[0]);
        h.advance(&mut |i| lines.get(i).cloned(), usize::MAX, std::time::Duration::from_secs(60));
        assert_eq!(h.valid(), 300);
        // abre un comentario de bloque en la línea 100: afecta a todo lo de debajo
        lines[100] = "/* abierto".to_string();
        h.invalidate_from(100);
        assert_eq!(h.valid(), 64, "se conserva todo lo anterior al punto de reanudación (línea 64)");
        h.advance(&mut |i| lines.get(i).cloned(), usize::MAX, std::time::Duration::from_secs(60));
        let want = full(&lines);
        for i in 0..300 {
            assert_eq!(h.spans(i).unwrap(), &want[i], "línea {i}");
        }
        // insertar una línea arriba desplaza todo: se invalida desde ahí
        lines.insert(3, "let a = 1;".to_string());
        h.invalidate_from(3);
        assert_eq!(h.valid(), 0);
        h.advance(&mut |i| lines.get(i).cloned(), 200, std::time::Duration::from_secs(60));
        let want = full(&lines);
        for i in 0..200 {
            assert_eq!(h.spans(i).unwrap(), &want[i], "línea {i} tras insertar");
        }
        // presupuesto: con 0 s avanza una línea por llamada y dice que no llegó
        h.invalidate_from(0);
        assert!(!h.advance(&mut |i| lines.get(i).cloned(), 50, std::time::Duration::ZERO));
        assert_eq!(h.valid(), 1);
    }

    use super::*;

    fn hl_all(path: &str, src: &str) -> (String, Vec<Vec<Span>>) {
        let lines = split_lines(src);
        let mut h = Highlighter::new(path, lines.first().map_or("", |s| s));
        let out = lines.iter().map(|l| h.line(l)).collect();
        (h.language.clone(), out)
    }

    #[test]
    fn posiciones_de_coincidencia_para_resaltar() {
        assert_eq!(fuzzy_positions("src/canción.rs", "cancion"), vec![4, 5, 6, 7, 8, 9, 10]);
        assert_eq!(fuzzy_positions("a/b/main.rs", "mr"), vec![4, 9]);
        // no cabe en el nombre: cae a la ruta entera
        assert_eq!(fuzzy_positions("src/main.rs", "sm"), vec![0, 4]);
        assert!(fuzzy_positions("a.rs", "zz").is_empty());
        assert!(fuzzy_positions("a.rs", "").is_empty());
    }

    #[test]
    fn lenguajes_rs_py_xml() {
        let (l, s) = hl_all("src/main.rs", "fn main() {\n    let x = \"hola\"; // c\n}\n");
        assert_eq!(l, "Rust");
        assert!(s[1].len() > 3, "{:?}", s[1]);
        let (l, s) = hl_all("a/b.py", "def f(x):\n    return 'a' + str(x)\n");
        assert_eq!(l, "Python");
        assert!(s[0].len() > 1);
        let (l, s) = hl_all("c.xml", "<?xml version=\"1.0\"?>\n<a b=\"c\"><d/></a>\n");
        assert_eq!(l, "XML");
        assert!(s[1].len() > 2);
        // distintos colores en una misma línea (palabra clave vs cadena)
        let cols: std::collections::HashSet<u32> = hl_all("m.rs", "let s = \"x\";\n").1[0].iter().map(|x| x.1).collect();
        assert!(cols.len() >= 2, "{cols:?}");
    }

    #[test]
    fn tema_desde_tokens_pasa_contraste_y_solo_usa_tokens() {
        use agm_theme::{contrast, dark};
        let t = dark();
        let th = theme_from_tokens(t);
        let s = &t.syntax;
        let hex = |c: Color| (c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32;
        assert_eq!(hex(th.settings.background.unwrap()), t.terminal.bg);
        assert_eq!(hex(th.settings.selection.unwrap()), t.terminal.selection);
        assert_eq!(hex(th.settings.caret.unwrap()), t.terminal.cursor);
        let allowed = [t.terminal.fg, s.comment, s.keyword, s.string, s.number, s.function, s.r#type, s.constant, s.punct];
        // Ningún token de sintaxis usa el acento (solo cursor/selección).
        assert!(allowed.iter().all(|c| *c != t.accent.base));
        let srcs = [
            ("a.rs", "use std::collections::HashMap;\n\n/// Doc\n#[derive(Debug)]\npub struct S<'a> { x: &'a str, n: u32 }\nimpl S<'_> {\n    pub fn f(&self, y: i64) -> Option<u32> {\n        let m: HashMap<String, u32> = HashMap::new();\n        println!(\"{}\\n\", 42 + y as i32); // fin\n        if self.n > 0x10 { return None }\n        Some(1)\n    }\n}\n"),
            ("b.py", "import os\n\n@dec\nclass A(Base):\n    def f(self, x: int = 3) -> str:\n        \"\"\"doc\"\"\"\n        return 'a' + str(x) if x is not None else True  # c\n"),
            ("c.xml", "<?xml version=\"1.0\"?>\n<!-- c -->\n<a b=\"c\" d='1'><d>texto &amp; 5</d></a>\n"),
        ];
        let mut used = std::collections::BTreeSet::new();
        for (path, src) in srcs {
            let (_, spans) = hl_all(path, src);
            for line in spans {
                for (_, c) in line {
                    assert!(allowed.contains(&c), "{path}: color {c:06x} no viene de los tokens");
                    used.insert(c);
                }
            }
        }
        for c in &used {
            for bg in [t.terminal.bg, t.bg.base, t.bg.surface, t.terminal.selection] {
                assert!(contrast(*c, bg) >= 4.5, "{c:06x} sobre {bg:06x}: {:.2}", contrast(*c, bg));
            }
        }
        // Neutros + matices: al menos 5 colores distintos en uso entre los tres lenguajes (incl. el texto por defecto).
        assert!(used.len() >= 5, "{used:06x?}");
    }

    #[test]
    fn spans_cubren_la_linea_en_fronteras_de_caracter() {
        let (_, s) = hl_all("m.rs", "let ñandú = \"añb€\"; // ü\n");
        let line = "let ñandú = \"añb€\"; // ü";
        let mut pos = 0;
        for (r, _) in &s[0] {
            assert_eq!(r.start, pos);
            assert!(line.is_char_boundary(r.start) && line.is_char_boundary(r.end));
            pos = r.end;
        }
        assert_eq!(pos, line.len());
    }

    #[test]
    fn lenguaje_por_primera_linea_y_texto_plano() {
        assert_eq!(hl_all("script", "#!/usr/bin/env python3\nprint(1)\n").0, "Python");
        let (l, s) = hl_all("notas.zzz", "nada\n");
        assert_eq!(l, "Texto");
        assert!(s[0].is_empty());
    }

    #[test]
    fn lineas_tabs_cr_y_corte() {
        assert_eq!(split_lines("a\tb\r\nc\n"), vec!["a   b", "c"]);
        let l = &split_lines(&"x".repeat(5000))[0];
        assert_eq!(l.chars().count(), MAX_LINE_CHARS + 1);
        let mut h = Highlighter::new("a.rs", "");
        assert!(h.line(l).is_empty());
    }

    #[test]
    fn decode_binario_y_truncado() {
        assert!(decode(vec![1, 0, 2], false, 3).binary);
        let d = decode(b"uno\ndos\ntre".to_vec(), true, 100);
        assert_eq!(d.text, "uno\ndos\n");
        assert!(d.truncated);
        assert_eq!(decode("é\n".as_bytes().to_vec(), false, 3).text, "é\n");
        assert!(decode(vec![0xff, b'a'], false, 2).text.contains('a')); // UTF-8 inválido: lossy, sin pánico
    }

    #[test]
    fn load_local_trunca_archivos_grandes() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("big.txt");
        std::fs::write(&p, "linea de relleno 0123456789\n".repeat(120_000)).unwrap(); // ~3,2 MB
        let pool = HelperPool::with_spawner(Box::new(|_| Err(crate::helper_client::HelperError::NoHello)));
        let root = Root::Local { path: d.path().to_string_lossy().into_owned() };
        let l = load(&root, &p.to_string_lossy(), &pool).unwrap();
        assert!(l.truncated && l.total > MAX_BYTES && l.text.len() as u64 <= MAX_BYTES && l.text.ends_with('\n'));
        assert!(load(&root, &d.path().to_string_lossy(), &pool).is_err());
        assert!(load(&root, &d.path().join("no").to_string_lossy(), &pool).is_err());
    }

    /// Lectura de una carpeta WSL por el pool con el helper real (si está compilado en target/debug).
    #[test]
    #[ignore = "requiere target/debug/agm-helper (Linux/WSL): scripts/check.sh usa --include-ignored"]
    fn load_wsl_por_helper_real() {
        let bin = crate::helper_client::tests::helper_debug_bin();
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f.rs");
        std::fs::write(&p, "fn main() {}\n".repeat(200_000)).unwrap(); // ~2,6 MB
        let pool = HelperPool::with_spawner(Box::new(move |_| crate::helper_client::HelperClient::spawn_isolated(bin, "t")));
        let root = Root::Wsl { distro: "x".into(), path: d.path().to_string_lossy().into_owned() };
        let l = load(&root, &p.to_string_lossy(), &pool).unwrap();
        assert!(l.truncated && l.total > MAX_BYTES && l.text.len() as u64 <= MAX_BYTES && !l.binary);
        assert!(load(&root, &d.path().to_string_lossy(), &pool).is_err());
        std::fs::write(d.path().join("b.bin"), [0u8, 1, 2]).unwrap();
        assert!(load(&root, &d.path().join("b.bin").to_string_lossy(), &pool).unwrap().binary);
        assert_eq!(pool.spawned(), 1);
    }

    #[test]
    fn fuzzy_prefiere_nombre_y_exige_subsecuencia() {
        let v: Vec<String> = ["src/main.rs", "src/domain/model.rs", "docs/maintenance.md", "README.md", "ñandú/mañana.txt"].map(String::from).to_vec();
        assert_eq!(v[fuzzy_filter(&v, "main", 5)[0]], "src/main.rs");
        assert_eq!(fuzzy_filter(&v, "readme", 5), vec![3]);
        assert!(fuzzy_filter(&v, "zzz", 5).is_empty());
        assert_eq!(fuzzy_filter(&v, "MAÑ", 5)[0], 4); // pliegue de acentos: "mañ" = "man" casa tambien main.rs, pero mañana va primero
        assert_eq!(fuzzy_filter(&v, "", 3).len(), 3);
        assert_eq!(v[fuzzy_filter(&v, "mdl", 5)[0]], "src/domain/model.rs");
    }

    #[test]
    fn fuzzy_ignora_acentos_y_mayusculas() {
        let v: Vec<String> = ["src/canción.rs", "src/cancion.rs", "docs/CANCIÓN-ñandú.md", "src/otro.rs"].iter().map(|s| s.to_string()).collect();
        for q in ["cancion", "canción", "CANCION", "CANCIÓN", "cancio\u{301}n"] {
            let r = fuzzy_filter(&v, q, 10);
            assert!(r.contains(&0) && r.contains(&1) && r.contains(&2) && !r.contains(&3), "{q:?} -> {r:?}");
        }
        assert_eq!(fuzzy_filter(&v, "nandu", 10), vec![2]);
        assert_eq!(fuzzy_filter(&v, "ñandú", 10), vec![2]);
        // ruta en NFD (macOS/WSL con marcas sueltas) también coincide con la consulta sin marcas
        let nfd = vec!["src/canci\u{f3}n.rs".to_string(), "src/cancio\u{301}n.rs".to_string()];
        assert_eq!(fuzzy_filter(&nfd, "cancion", 10).len(), 2);
        assert_eq!(fold_key("ÁÉÍÓÚÜÑ", false).into_iter().collect::<String>(), "aeiouun");
    }

    #[test]
    fn el_indice_se_cancela_y_coincide_con_fuzzy_filter() {
        let v: Vec<String> = (0..5000).map(|i| format!("src/m{i}/archivo_{i}.rs")).collect();
        let idx = FuzzyIndex::new(&v);
        assert_eq!(idx.filter("archivo_42", 5, &|| false).unwrap(), fuzzy_filter(&v, "archivo_42", 5));
        // cancelada desde el principio: no devuelve resultado
        assert!(idx.filter("archivo", 5, &|| true).is_none());
        // y si se cancela a mitad (tras unas cuantas consultas) tampoco
        let n = std::cell::Cell::new(0);
        assert!(idx.filter("archivo", 5, &|| { n.set(n.get() + 1); n.get() > 2 }).is_none());
        assert_eq!(idx.len(), 5000);
    }

    /// Tiempos de referencia (no falla): `cargo test -p agm-core --release viewer::tests::bench -- --nocapture`.
    #[test]
    fn bench_1mb() {
        use std::time::Instant;
        let t = Instant::now();
        preload();
        eprintln!("preload syntect: {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
        let rs = "use std::collections::HashMap;\n\n/// Doc\npub fn f(x: &str) -> Option<u32> {\n    let m: HashMap<String, u32> = HashMap::new();\n    for (k, v) in &m { println!(\"{k}={v}\"); }\n    x.parse().ok() // fin\n}\n".repeat(4500);
        let py = "def f(x):\n    return [i for i in range(x) if i % 2]  # c\n\nclass A:\n    pass\n".repeat(8000);
        let xml = "<a b=\"c\"><d>texto</d><!-- c --></a>\n".repeat(25000);
        for (name, src) in [("m.rs", rs), ("m.py", py), ("m.xml", xml)] {
            let t = Instant::now();
            let l = decode(src.clone().into_bytes(), false, src.len() as u64);
            let lines = split_lines(&l.text);
            let t_split = t.elapsed();
            let mut h = Highlighter::new(name, &lines[0]);
            let t1 = Instant::now();
            let first: Vec<_> = lines.iter().take(200).map(|x| h.line(x)).collect();
            let t_first = t1.elapsed();
            let all: Vec<_> = lines.iter().skip(200).map(|x| h.line(x)).collect();
            eprintln!("{name}: {} KB, {} lineas; trocear {:.1} ms; primeras 200 lineas {:.1} ms; todo {:.1} ms ({})", src.len() / 1024, lines.len(), t_split.as_secs_f64() * 1e3, t_first.as_secs_f64() * 1e3, t1.elapsed().as_secs_f64() * 1e3, first.len() + all.len());
        }
    }

    /// Medida (story 20): `cargo test --release -p agm-core -- --ignored --nocapture bench_fuzzy`.
    /// 21 000 rutas: construir el índice una vez y coste por pulsación (con y sin índice precalculado).
    #[test]
    #[ignore = "medida, no regresion"]
    fn bench_fuzzy_21k() {
        let v: Vec<String> = (0..21_000).map(|i| format!("crates/modulo{}/src/sub{}/archivo_{i}_canción.rs", i % 40, i % 300)).collect();
        let t = std::time::Instant::now();
        let idx = FuzzyIndex::new(&v);
        eprintln!("indice 21k: {:.2} ms", t.elapsed().as_secs_f64() * 1000.);
        for q in ["a", "arch", "cancion", "archivo_123", "moduloxsrc"] {
            let mut best = f64::MAX;
            for _ in 0..20 {
                let t = std::time::Instant::now();
                let r = idx.filter(q, 12, &|| false).unwrap();
                best = best.min(t.elapsed().as_secs_f64() * 1000.);
                std::hint::black_box(r);
            }
            let t = std::time::Instant::now();
            let r2 = fuzzy_filter(&v, q, 12); // construye el índice en cada llamada: coste de la ruta antigua sin precalcular
            eprintln!("consulta {q:>12}: indexada {best:.2} ms; sin precalcular {:.2} ms ({} res)", t.elapsed().as_secs_f64() * 1000., r2.len());
        }
    }
}
