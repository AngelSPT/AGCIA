//! Sugerencias locales. Los rangos son de caracteres del documento, nunca bytes ni UTF-16.
//! El trabajo por tecla depende de una ventana fija, no del tamaño del proyecto.
mod catalog;

use crate::editor::Document;
use std::ops::Range;

const WINDOW: usize = 6144;
const HEADER: usize = 3072;
const MAX_WORD: usize = 96;
const LIMIT: usize = 8;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Source {
    Member,
    Document,
    Language,
    OpenFile,
}

#[derive(Debug)]
pub struct Candidate {
    pub word: String,
    pub source: Source,
}

#[derive(Debug)]
pub struct Suggestions {
    pub range: Range<usize>,
    pub items: Vec<Candidate>,
    cursor: usize,
    revision: u64,
}

impl Suggestions {
    pub fn current(&self, doc: &Document, cursor: usize) -> bool {
        self.cursor == cursor && self.revision == doc.revision()
    }
}

fn identifier(c: char, dash: bool) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '$' | '\u{300}'..='\u{36f}') || (dash && c == '-')
}

// Conserva el guion en atributos y propiedades, pero no en una resta como a-valor.
fn accepts_dash(language: &str) -> bool {
    let lang = language.to_ascii_lowercase();
    [
        "css",
        "html",
        "xml",
        "vue",
        "svelte",
        "astro",
        "powershell",
        "yaml",
        "sass",
        "less",
        "blade",
        "razor",
        "clojure",
        "lisp",
        "toml",
        "stylus",
        "django",
        "ejs",
        "mdx",
        "handlebars",
        "jinja",
    ]
    .iter()
    .any(|s| lang.contains(s))
}

struct Matches<'a> {
    prefix: &'a str,
    folded: String,
    original: &'a str,
    receiver: Option<&'a str>,
    dash: bool,
    ranked: Vec<((u8, u8, usize), Candidate)>,
}

impl Matches<'_> {
    fn consider(&mut self, word: &str, source: Source, distance: usize) {
        if word.is_empty()
            || word == self.original
            || word.len() > MAX_WORD * 4
            || word.starts_with(char::is_numeric)
            || word.chars().all(|c| c == '-' || c == '$')
        {
            return;
        }
        let case = if word.starts_with(self.prefix) {
            0
        } else if self.prefix.is_ascii() {
            if !word
                .as_bytes()
                .get(..self.prefix.len())
                .is_some_and(|s| s.eq_ignore_ascii_case(self.prefix.as_bytes()))
            {
                return;
            }
            1
        } else if word.to_lowercase().starts_with(&self.folded) {
            1
        } else {
            return;
        };
        if word.chars().count() > MAX_WORD {
            return;
        }
        let key = (case, source as u8, distance);
        let index = self.ranked.partition_point(|(k, _)| *k <= key);
        if index >= LIMIT {
            return;
        }
        if let Some(duplicate) = self.ranked.iter().position(|(_, item)| item.word == word) {
            if duplicate < index {
                return;
            }
            self.ranked.remove(duplicate);
        }
        self.ranked.insert(
            index,
            (
                key,
                Candidate {
                    word: word.into(),
                    source,
                },
            ),
        );
        self.ranked.truncate(LIMIT);
    }

    fn scan(&mut self, text: &str, cursor_bytes: Option<usize>, source: Source) {
        let dash = self.dash;
        let mut next = 0;
        for (pos, sep) in text
            .match_indices(|c| !identifier(c, dash))
            .chain(std::iter::once((text.len(), "")))
        {
            let start = next;
            next = pos + sep.len();
            if start == pos {
                continue;
            }
            let word = &text[start..pos];
            if cursor_bytes.is_some_and(|at| (start..=pos).contains(&at)) {
                continue;
            }
            let member = self.receiver.is_some_and(|r| {
                text[..start]
                    .strip_suffix(r)
                    .is_some_and(|before| !before.ends_with(|c| identifier(c, dash)))
            });
            if self.prefix.is_empty() && self.receiver.is_some() && !member {
                continue;
            }
            self.consider(
                word,
                if member { Source::Member } else { source },
                cursor_bytes.map_or(start, |at| at.abs_diff(start)),
            );
        }
    }
}

/// Se consideran solo archivos abiertos del mismo proyecto y lenguaje, suministrados por la vista.
pub fn suggest<'a>(
    doc: &Document,
    cursor: usize,
    language: &str,
    path: &str,
    explicit: bool,
    siblings: impl Iterator<Item = &'a Document>,
) -> Option<Suggestions> {
    if cursor > doc.len_chars() || doc.read_only.is_some() {
        return None;
    }
    let left = doc.slice(cursor.saturating_sub(MAX_WORD * 2 + 2)..cursor);
    let dash = accepts_dash(language)
        || left
            .rsplit(|c| !identifier(c, true))
            .next()
            .is_some_and(|word| word.starts_with("aria-") || word.starts_with("data-"));
    let prefix = left.rsplit(|c| !identifier(c, dash)).next()?;
    let len = prefix.chars().count();
    let before = &left[..left.len() - prefix.len()];
    let receiver = before.strip_suffix('.').and_then(|base| {
        let name = base.rsplit(|c| !identifier(c, dash)).next()?;
        (!name.is_empty()).then(|| &before[base.len() - name.len()..])
    });
    if len > MAX_WORD
        || prefix.starts_with(char::is_numeric)
        || (!explicit && len > 0 && prefix.chars().all(|c| c == '-'))
        || (!explicit && len < 2 && receiver.is_none())
        || (!explicit && doc.char_at(cursor).is_some_and(|c| identifier(c, dash)))
    {
        return None;
    }
    let right = doc.slice(cursor..cursor + MAX_WORD + 1);
    let suffix = right.split(|c| !identifier(c, dash)).next()?;
    let range = cursor - len..cursor + suffix.chars().count();
    if range.len() > MAX_WORD {
        return None;
    }
    let original = doc.slice(range.clone());
    let mut matches = Matches {
        prefix,
        folded: prefix.to_lowercase(),
        original: &original,
        receiver,
        dash,
        ranked: Vec::with_capacity(LIMIT + 1),
    };
    let start = cursor.saturating_sub(WINDOW);
    let mut context = doc.slice(start..cursor);
    let at = context.len();
    context.push_str(&doc.slice(cursor..cursor + WINDOW));
    matches.scan(&context, Some(at), Source::Document);
    if start > 0 {
        let header = doc.slice(0..HEADER.min(start));
        matches.scan(&header, None, Source::Document);
        context.push('\n');
        context.push_str(&header);
    }
    if let Some(receiver) = receiver {
        for (i, word) in catalog::members(language, receiver)
            .split_whitespace()
            .enumerate()
        {
            matches.consider(word, Source::Member, WINDOW * 4 + i);
        }
    }
    if !prefix.is_empty() || (explicit && receiver.is_none()) {
        for (i, word) in catalog::vocabulary(language, path, &context)
            .into_iter()
            .flat_map(str::split_whitespace)
            .enumerate()
        {
            matches.consider(word, Source::Language, i);
        }
    }
    for sibling in siblings.take(3) {
        matches.scan(&sibling.slice(0..HEADER), None, Source::OpenFile);
    }
    (!matches.ranked.is_empty()).then(|| Suggestions {
        range,
        cursor,
        revision: doc.revision(),
        items: matches.ranked.into_iter().map(|(_, item)| item).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn doc(text: &str) -> Document {
        Document::from_bytes(text.as_bytes(), false, text.len() as u64)
    }
    fn auto(text: &str, language: &str, path: &str) -> Option<Suggestions> {
        let d = doc(text);
        suggest(&d, d.len_chars(), language, path, false, std::iter::empty())
    }
    #[test]
    fn unknown_language_unicode_and_undo() {
        let mut d = doc("🙂 aquí árbolAzul: 3, árbolAzul\nÁR");
        let n = d.len_chars();
        let found = suggest(&d, n, "Texto", "mi.formato", false, std::iter::empty()).unwrap();
        assert!(found.current(&d, n));
        assert!(!found.current(&d, n - 1));
        assert_eq!(found.items.len(), 1);
        assert_eq!(found.items[0].word, "árbolAzul");
        assert_eq!(found.range, n - 2..n);
        d.replace(found.range.clone(), &found.items[0].word)
            .unwrap();
        assert!(!found.current(&d, n));
        assert_eq!(d.undo(), Some((n - 2, n)));
        assert!(d.text().ends_with("ÁR"));
    }
    #[test]
    fn distinguishes_member_from_other_receivers() {
        let result = auto(
            "preobj.loadFake(); obj.loadFile(); other.loadMore(); obj.",
            "Texto",
            "x",
        )
        .unwrap();
        assert_eq!(result.items.len(), 1);
        assert_eq!(result.items[0].word, "loadFile");
        assert_eq!(result.items[0].source, Source::Member);
        assert!(auto("other.fn(); obj.", "Texto", "x").is_none());
    }
    #[test]
    fn common_members_are_scoped_by_language_and_object() {
        let res = auto("console.", "TypeScript", "app.ts").unwrap();
        assert_eq!(res.items[0].word, "log");
        assert_eq!(res.range, 8..8);
        assert!(auto("console.", "Python", "app.py").is_none());
        assert_eq!(
            auto("Modifier.fillM", "Kotlin", "view.kt").unwrap().items[0].word,
            "fillMaxSize"
        );
        assert_eq!(
            auto("fields.Ma", "Python", "models.py").unwrap().items[0].word,
            "Many2one"
        );
    }
    #[test]
    fn explicit_replaces_entire_identifier_only() {
        let d = doc("🦀 printValue()\nprix()");
        let at = d.len_chars() - 3;
        assert!(suggest(&d, at, "Texto", "x", false, std::iter::empty()).is_none());
        let res = suggest(&d, at, "Texto", "x", true, std::iter::empty()).unwrap();
        assert_eq!(d.slice(res.range), "prix");
        assert_eq!(res.items[0].word, "printValue");
    }
    #[test]
    fn code_and_frameworks() {
        assert_eq!(
            auto(
                "import React from 'react';\nuseSt",
                "TypeScriptReact",
                "App.tsx"
            )
            .unwrap()
            .items[0]
                .word,
            "useState"
        );
        assert_eq!(
            auto("a { background-co", "CSS", "x.css").unwrap().items[0].word,
            "background-color"
        );
        assert_eq!(
            auto("let count = 3; a-co", "Rust", "x.rs").unwrap().items[0].word,
            "count"
        );
        assert!(auto("x", "Rust", "x.rs").is_none());
        assert!(auto("42", "Texto", "x").is_none());
    }
    #[test]
    fn open_files_and_bounded_results() {
        let sibling = doc("unNombre");
        let d = doc("un");
        let res = suggest(&d, 2, "Texto", "x", false, std::iter::once(&sibling)).unwrap();
        assert_eq!(res.items[0].source, Source::OpenFile);
        let words: String = (0..250).map(|i| format!("match{i} ")).collect();
        let res = auto(&(words + "ma"), "Texto", "x").unwrap();
        assert_eq!(res.items.len(), LIMIT);
        assert_eq!(res.items[0].word, "match249");
    }
    #[test]
    fn bounded_window_in_large_file_includes_imports() {
        let mut s = "import verySpecificName\n".to_owned();
        s.push_str(&"\n".repeat(100_000));
        s.push_str("veryS");
        assert_eq!(
            auto(&s, "Texto", "x").unwrap().items[0].word,
            "verySpecificName"
        );
    }
}
