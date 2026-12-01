//! Búsqueda en archivo (FR-95, story 128): núcleo puro, sin UI.
//!
//! Todos los rangos son en **caracteres** (no bytes), como el resto del editor. El motor es `regex`
//! (lineal, sin retroceso catastrófico). En modo literal el texto se escapa; con «palabra completa»
//! se exigen límites de palabra en los extremos. `\n` y `\r\n` cuentan según los caracteres reales del
//! texto (un CRLF son 2 caracteres); `^`/`$` reconocen ambos finales de línea.
use std::ops::Range;

use regex::{Regex, RegexBuilder};

/// Consulta tal como la teclea el usuario.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Query {
    pub text: String,
    /// Distinguir mayúsculas de minúsculas.
    pub case: bool,
    /// Palabra completa.
    pub word: bool,
    /// Interpretar `text` como expresión regular.
    pub regex: bool,
}

/// Consulta inválida (regex mal formada o demasiado grande).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryError(pub String);

impl std::fmt::Display for QueryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for QueryError {}

/// Consulta compilada. Una consulta vacía compila a un `Matcher` que no encuentra nada.
#[derive(Debug, Clone)]
pub struct Matcher {
    re: Option<Regex>,
    literal: bool,
}

/// Tope de tamaño del autómata compilado (evita regex enormes).
const SIZE_LIMIT: usize = 8 << 20;

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Compila la consulta. Nunca entra en pánico.
pub fn compile(q: &Query) -> Result<Matcher, QueryError> {
    if q.text.is_empty() {
        return Ok(Matcher {
            re: None,
            literal: !q.regex,
        });
    }
    let mut pat = if q.regex {
        q.text.clone()
    } else {
        regex::escape(&q.text)
    };
    if q.word {
        if q.regex {
            pat = format!(r"\b(?:{pat})\b");
        } else {
            // `\b` solo tiene sentido junto a un carácter de palabra.
            if q.text.chars().next().is_some_and(is_word) {
                pat = format!(r"\b{pat}");
            }
            if q.text.chars().next_back().is_some_and(is_word) {
                pat.push_str(r"\b");
            }
        }
    }
    let re = RegexBuilder::new(&pat)
        .case_insensitive(!q.case)
        .multi_line(true)
        .crlf(true)
        .size_limit(SIZE_LIMIT)
        .build()
        .map_err(|e| QueryError(last_line(&e.to_string())))?;
    Ok(Matcher {
        re: Some(re),
        literal: !q.regex,
    })
}

/// Último renglón del error de `regex` (el más útil: «error: …»); acotado.
fn last_line(s: &str) -> String {
    let line = s.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or(s);
    let line = line.trim().trim_start_matches("error:").trim();
    line.chars().take(200).collect()
}

/// Conversor monótono de desplazamientos en bytes a caracteres: O(n) en total.
struct CharCounter<'a> {
    text: &'a str,
    byte: usize,
    chars: usize,
}
impl<'a> CharCounter<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            byte: 0,
            chars: 0,
        }
    }
    fn at(&mut self, byte: usize) -> usize {
        debug_assert!(byte >= self.byte);
        self.chars += self.text[self.byte..byte].chars().count();
        self.byte = byte;
        self.chars
    }
}

/// Todas las coincidencias no vacías, en orden y sin solaparse, hasta `limit` (0 = nada).
pub fn find_all(text: &str, m: &Matcher, limit: usize) -> Vec<Range<usize>> {
    let Some(re) = &m.re else { return Vec::new() };
    let mut out = Vec::new();
    let mut cc = CharCounter::new(text);
    for found in re.find_iter(text) {
        if out.len() >= limit {
            break;
        }
        if found.is_empty() {
            continue;
        }
        let s = cc.at(found.start());
        let e = cc.at(found.end());
        out.push(s..e);
    }
    out
}

/// Índice de la siguiente coincidencia con `start >= from`; si no hay, da la vuelta a la primera.
pub fn next(matches: &[Range<usize>], from: usize) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    let i = matches.partition_point(|r| r.start < from);
    Some(if i >= matches.len() { 0 } else { i })
}

/// Índice de la coincidencia anterior con `start < from`; si no hay, da la vuelta a la última.
pub fn prev(matches: &[Range<usize>], from: usize) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    let i = matches.partition_point(|r| r.start < from);
    Some(if i == 0 { matches.len() - 1 } else { i - 1 })
}

/// Plan de «Reemplazar todo»: ediciones `(rango en caracteres, texto nuevo)` en orden y sobre posiciones
/// originales (listo para `Document::batch`). `$1`/`${name}` solo se expanden en modo regex.
pub fn replace_plan(
    text: &str,
    m: &Matcher,
    replacement: &str,
    limit: usize,
) -> Vec<(Range<usize>, String)> {
    let Some(re) = &m.re else { return Vec::new() };
    let mut out = Vec::new();
    let mut cc = CharCounter::new(text);
    for caps in re.captures_iter(text) {
        if out.len() >= limit {
            break;
        }
        let Some(whole) = caps.get(0) else { continue };
        if whole.is_empty() {
            continue;
        }
        let s = cc.at(whole.start());
        let e = cc.at(whole.end());
        let new = if m.literal {
            replacement.to_string()
        } else {
            let mut dst = String::new();
            caps.expand(replacement, &mut dst);
            dst
        };
        out.push((s..e, new));
    }
    out
}

/// Destino de «Ir a línea»: línea y columna **base 0** (la columna se acota luego a la línea).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Goto {
    pub line: usize,
    pub col: usize,
}

/// Interpreta «n[:col]» (base 1). `0` se acota a 1 y lo que excede se acota a la última línea
/// (`line_count`, mínimo 1). Vacío, sin dígitos o con basura ⇒ `None`.
pub fn parse_goto(input: &str, line_count: usize) -> Option<Goto> {
    let s = input.trim();
    let (l, c) = match s.split_once(':') {
        Some((l, c)) => (l.trim(), Some(c.trim())),
        None => (s, None),
    };
    let line = parse_num(l)?;
    let col = match c {
        None | Some("") => 1,
        Some(c) => parse_num(c)?,
    };
    let last = line_count.max(1);
    Some(Goto {
        line: line.clamp(1, last) - 1,
        col: col.max(1) - 1,
    })
}

/// Solo dígitos ASCII; desbordes saturan.
fn parse_num(s: &str) -> Option<usize> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(s.parse().unwrap_or(usize::MAX))
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;

    fn q(text: &str, case: bool, word: bool, regex: bool) -> Query {
        Query {
            text: text.into(),
            case,
            word,
            regex,
        }
    }
    fn found(text: &str, query: Query) -> Vec<Range<usize>> {
        find_all(text, &compile(&query).unwrap(), usize::MAX)
    }

    /// (texto, consulta, caso, palabra, regex, esperado)
    #[test]
    fn tabla_de_combinaciones() {
        #[allow(clippy::type_complexity)]
        let cases: &[(&str, &str, bool, bool, bool, &[Range<usize>])] = &[
            (
                "Foo foo FOO",
                "foo",
                false,
                false,
                false,
                &[0..3, 4..7, 8..11],
            ),
            ("Foo foo FOO", "foo", true, false, false, &[4..7]),
            ("foobar foo bar", "foo", false, true, false, &[7..10]),
            ("foobar foo bar", "foo", false, false, false, &[0..3, 7..10]),
            ("Foo foo FOO", "foo", true, true, false, &[4..7]),
            (
                "Foo foo FOO",
                "FOO",
                false,
                true,
                false,
                &[0..3, 4..7, 8..11],
            ),
            ("a.b axb", "a.b", false, false, false, &[0..3]),
            ("a.b axb", "a.b", false, false, true, &[0..3, 4..7]),
            ("a.b axb", r"a\.b", false, false, true, &[0..3]),
            (
                "cat concat cat_ cat",
                "cat",
                false,
                true,
                false,
                &[0..3, 16..19],
            ),
            (
                "cat concat cat_ cat",
                "cat",
                false,
                true,
                true,
                &[0..3, 16..19],
            ),
            (
                "x1 x22 x3",
                r"x\d+",
                false,
                false,
                true,
                &[0..2, 3..6, 7..9],
            ),
            ("x1 x22 x3", r"x\d", false, true, true, &[0..2, 7..9]),
            ("Ab ab", "ab", true, false, true, &[3..5]),
            ("Ab ab", "AB", false, false, true, &[0..2, 3..5]),
            ("(a) (b)", "(a)", false, false, false, &[0..3]),
            ("(a) (b)", "(a)", false, false, true, &[1..2]),
            ("foo.bar", ".", false, true, false, &[3..4]),
            ("a+b a+b", "a+b", false, false, false, &[0..3, 4..7]),
            ("a+b aab", "a+b", false, false, true, &[4..7]),
            ("línea\nLÍNEA", "línea", false, false, false, &[0..5, 6..11]),
            ("línea\nLÍNEA", "línea", true, false, false, &[0..5]),
            ("ñandú ñ", "ñ", false, true, false, &[6..7]),
            ("aaa", "aa", false, false, false, &[0..2]),
            ("", "a", false, false, false, &[]),
            ("abc", "", false, false, false, &[]),
            ("abc", "", false, false, true, &[]),
            ("a1 b2", "[a-z]", false, false, true, &[0..1, 3..4]),
            ("foo-bar", "foo-", false, true, false, &[0..4]),
            ("-foo-", "-foo-", false, true, false, &[0..5]),
        ];
        for (text, query, case, word, regex, want) in cases {
            let got = found(text, q(query, *case, *word, *regex));
            assert_eq!(
                &got[..],
                *want,
                "{text:?} / {query:?} case={case} word={word} regex={regex}"
            );
        }
        assert!(cases.len() >= 20);
    }

    #[test]
    fn rangos_en_caracteres_lf_y_crlf() {
        // «é» y «😀» ocupan 2 y 4 bytes pero son 1 carácter.
        let t = "é😀 x\nañb x\r\nzz x";
        let want: Vec<usize> = t
            .char_indices()
            .filter(|(_, c)| *c == 'x')
            .map(|(b, _)| t[..b].chars().count())
            .collect();
        let got = found(t, q("x", true, false, false));
        assert_eq!(got.iter().map(|r| r.start).collect::<Vec<_>>(), want);
        assert!(got.iter().all(|r| r.len() == 1));
        let chars: Vec<char> = t.chars().collect();
        for r in got {
            assert_eq!(chars[r], ['x']);
        }
        // CRLF: el \r cuenta como un carácter.
        assert_eq!(found("ab\r\ncd", q("cd", true, false, false)), vec![4..6]);
        assert_eq!(found("ab\ncd", q("cd", true, false, false)), vec![3..5]);
    }

    #[test]
    fn anclas_con_lf_y_crlf() {
        assert_eq!(
            found("ab\ncd\nef", q("^.", true, false, true)),
            vec![0..1, 3..4, 6..7]
        );
        assert_eq!(
            found("ab\r\ncd\r\n", q(r"b$", true, false, true)),
            vec![1..2]
        );
        assert_eq!(
            found("ab\r\ncd\r\n", q(r"d$", true, false, true)),
            vec![5..6]
        );
        assert_eq!(found("ab\r\ncd", q(r"^c", true, false, true)), vec![4..5]);
    }

    #[test]
    fn regex_invalida_da_error_sin_panico() {
        for bad in ["(", "[a-", "a{2,1}", r"\", "*a", "(?P<n>"] {
            let e = compile(&q(bad, false, false, true)).unwrap_err();
            assert!(!e.0.is_empty(), "{bad}");
            assert!(!e.to_string().contains('\n'));
        }
        // En modo literal, los mismos textos son válidos.
        for s in ["(", "[a-", "*a"] {
            assert!(compile(&q(s, false, false, false)).is_ok());
        }
    }

    #[test]
    fn regex_gigante_se_rechaza() {
        assert!(compile(&q(r"(\w{500}){500}", false, false, true)).is_err());
    }

    #[test]
    fn coincidencias_vacias_se_omiten() {
        assert_eq!(found("baab", q("a*", true, false, true)), vec![1..3]);
        assert!(found("xyz", q("a*", true, false, true)).is_empty());
    }

    #[test]
    fn limite_de_coincidencias() {
        let m = compile(&q("a", true, false, false)).unwrap();
        assert_eq!(find_all("aaaa", &m, 2), vec![0..1, 1..2]);
        assert!(find_all("aaaa", &m, 0).is_empty());
    }

    #[test]
    fn archivo_grande_es_funcional() {
        let line = "áé línea de texto con foo y bar\n";
        let t = line.repeat(50_000);
        let r = found(&t, q("foo", true, true, false));
        assert_eq!(r.len(), 50_000);
        let n = line.chars().count();
        assert_eq!(r[49_999].start, 49_999 * n + 22);
    }

    #[test]
    fn siguiente_y_anterior_con_vuelta() {
        let m = vec![2..4, 10..12, 20..22];
        assert_eq!(next(&m, 0), Some(0));
        assert_eq!(next(&m, 2), Some(0));
        assert_eq!(next(&m, 3), Some(1));
        assert_eq!(next(&m, 20), Some(2));
        assert_eq!(next(&m, 21), Some(0));
        assert_eq!(prev(&m, 21), Some(2));
        assert_eq!(prev(&m, 20), Some(1));
        assert_eq!(prev(&m, 10), Some(0));
        assert_eq!(prev(&m, 2), Some(2));
        assert_eq!(prev(&m, 0), Some(2));
        assert_eq!(next(&[], 0), None);
        assert_eq!(prev(&[], 0), None);
    }

    #[test]
    fn plan_literal_no_expande_dolares() {
        let m = compile(&q("a", true, false, false)).unwrap();
        let p = replace_plan("xa éa", &m, "$1", usize::MAX);
        assert_eq!(p, vec![(1..2, "$1".to_string()), (4..5, "$1".to_string())]);
    }

    #[test]
    fn plan_regex_expande_grupos() {
        let m = compile(&q(r"(\w+)=(?P<v>\d+)", true, false, true)).unwrap();
        let p = replace_plan("a=1 ñ=22", &m, "${v}:$1", usize::MAX);
        assert_eq!(
            p,
            vec![(0..3, "1:a".to_string()), (4..8, "22:ñ".to_string())]
        );
        let p = replace_plan("a=1 b=2", &m, "x", 1);
        assert_eq!(p.len(), 1);
        assert!(
            replace_plan("abc", &compile(&q("", true, false, true)).unwrap(), "x", 9).is_empty()
        );
    }

    #[test]
    fn plan_se_aplica_de_atras_hacia_delante() {
        let text = "é a é a";
        let m = compile(&q("a", true, true, false)).unwrap();
        let mut chars: Vec<char> = text.chars().collect();
        for (r, s) in replace_plan(text, &m, "zz", usize::MAX).into_iter().rev() {
            chars.splice(r, s.chars());
        }
        assert_eq!(chars.into_iter().collect::<String>(), "é zz é zz");
    }

    #[test]
    fn plan_compatible_con_document_batch() {
        use crate::editor::Document;
        let mut d = Document::from_bytes("é a\r\nñ a é a".as_bytes(), false, 0);
        let before = d.text();
        let m = compile(&q("a", true, true, false)).unwrap();
        let plan = replace_plan(&before, &m, "zz", usize::MAX);
        assert_eq!(plan.len(), 3);
        d.batch(&plan, (0, 0)).unwrap();
        assert_eq!(d.text(), before.replace(" a", " zz"));
        d.undo().unwrap();
        assert_eq!(d.text(), before);
    }

    #[test]
    fn goto_casos() {
        let g = |l, c| Some(Goto { line: l, col: c });
        assert_eq!(parse_goto("42:7", 100), g(41, 6));
        assert_eq!(parse_goto("42", 100), g(41, 0));
        assert_eq!(parse_goto(" 42 : 7 ", 100), g(41, 6));
        assert_eq!(parse_goto("9999", 100), g(99, 0));
        assert_eq!(parse_goto("9999:3", 100), g(99, 2));
        assert_eq!(parse_goto("0", 100), g(0, 0));
        assert_eq!(parse_goto("5:0", 100), g(4, 0));
        assert_eq!(parse_goto("5:", 100), g(4, 0));
        assert_eq!(parse_goto("1", 0), g(0, 0));
        assert_eq!(parse_goto("99999999999999999999999999", 7), g(6, 0));
        assert_eq!(parse_goto("", 100), None);
        assert_eq!(parse_goto("   ", 100), None);
        assert_eq!(parse_goto("abc", 100), None);
        assert_eq!(parse_goto("-3", 100), None);
        assert_eq!(parse_goto("4:x", 100), None);
        assert_eq!(parse_goto(":4", 100), None);
        assert_eq!(parse_goto("1:2:3", 100), None);
        assert_eq!(parse_goto("+3", 100), None);
    }
}
