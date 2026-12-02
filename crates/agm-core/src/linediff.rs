//! Story 139 (FR-98, S231, S315): núcleo puro del diff de líneas entre la base de `HEAD` y el texto actual.
//! Sin UI ni acceso al repositorio: recibe los dos textos. Deadline de 250 ms: si se supera, `None` (sin marcas)
//! en vez de bloquear.
use similar::{DiffOp, TextDiff};
use std::borrow::Cow;
use std::ops::Range;
use std::time::{Duration, Instant};

/// Plazo máximo del cálculo (S315).
pub const DEADLINE: Duration = Duration::from_millis(250);

/// Normaliza `\r\n` a `\n` (QA 139): una base con CRLF y un disco con LF (o al revés) no es un cambio.
fn norm(s: &str) -> Cow<'_, str> {
    if s.contains("\r\n") {
        Cow::Owned(s.replace("\r\n", "\n"))
    } else {
        Cow::Borrowed(s)
    }
}

/// Tipo de cambio de un hunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HunkKind {
    Added,
    Modified,
    Deleted,
}

/// Un cambio: `new_range` son líneas (base 0, semiabierto) del texto actual. En `Deleted` el rango es vacío y
/// `start` es la línea del texto actual ANTES de la cual se borró (la marca va en ese borde). `old_lines` son las
/// líneas de la base afectadas (vacío en `Added`), sin salto final.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    pub kind: HunkKind,
    pub new_range: Range<usize>,
    pub old_lines: Vec<String>,
}

/// Hunks entre `base` y `actual` con el plazo por defecto. `None` si se superó el plazo.
pub fn hunks(base: &str, actual: &str) -> Option<Vec<Hunk>> {
    hunks_with_deadline(base, actual, DEADLINE)
}

/// Como [`hunks`] con plazo explícito (los tests lo usan sin cronometrar umbrales: `Duration::ZERO` ⇒ `None`).
pub fn hunks_with_deadline(base: &str, actual: &str, limit: Duration) -> Option<Vec<Hunk>> {
    let (base, actual) = (norm(base), norm(actual));
    let (base, actual) = (&*base, &*actual);
    if base == actual {
        return Some(Vec::new());
    }
    let start = Instant::now();
    let diff = TextDiff::configure()
        .timeout(limit)
        .diff_lines(base, actual);
    if start.elapsed() >= limit {
        return None;
    }
    let old: Vec<&str> = base.split_inclusive('\n').collect();
    let take = |i: usize, n: usize| -> Vec<String> {
        old[i..i + n]
            .iter()
            .map(|l| l.trim_end_matches('\n').trim_end_matches('\r').to_string())
            .collect()
    };
    let mut out = Vec::new();
    for op in diff.ops() {
        match *op {
            DiffOp::Equal { .. } => {}
            DiffOp::Delete {
                old_index,
                old_len,
                new_index,
            } => out.push(Hunk {
                kind: HunkKind::Deleted,
                new_range: new_index..new_index,
                old_lines: take(old_index, old_len),
            }),
            DiffOp::Insert {
                new_index, new_len, ..
            } => out.push(Hunk {
                kind: HunkKind::Added,
                new_range: new_index..new_index + new_len,
                old_lines: Vec::new(),
            }),
            DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => out.push(Hunk {
                kind: HunkKind::Modified,
                new_range: new_index..new_index + new_len,
                old_lines: take(old_index, old_len),
            }),
        }
    }
    Some(out)
}

/// Diff unificado (contexto de 3 líneas, `@@ -a,b +c,d @@`). Vacío si no hay cambios. `None` si se superó el plazo.
pub fn unified(path: &str, base: &str, actual: &str) -> Option<String> {
    let (base, actual) = (norm(base), norm(actual));
    let (base, actual) = (&*base, &*actual);
    if base == actual {
        return Some(String::new());
    }
    let start = Instant::now();
    let diff = TextDiff::configure()
        .timeout(DEADLINE)
        .diff_lines(base, actual);
    if start.elapsed() >= DEADLINE {
        return None;
    }
    let (a, b) = (format!("a/{path}"), format!("b/{path}"));
    Some(
        diff.unified_diff()
            .context_radius(3)
            .header(&a, &b)
            .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(n: usize) -> String {
        (1..=n).map(|i| format!("l{i}\n")).collect()
    }

    #[test]
    fn iguales_sin_hunks_y_base_vacia_todo_anadido() {
        assert_eq!(hunks("a\nb\n", "a\nb\n"), Some(vec![]));
        let h = hunks("", "a\nb\nc\n").unwrap();
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].kind, HunkKind::Added);
        assert_eq!(h[0].new_range, 0..3);
        assert!(h[0].old_lines.is_empty());
    }

    #[test]
    fn editadas_anadidas_y_borrada() {
        let base = lines(30);
        // edita l3..l5; añade dos tras l14; borra l25.
        let mut v: Vec<String> = base.lines().map(String::from).collect();
        for i in [2, 3, 4] {
            v[i] = format!("EDIT{i}");
        }
        v.remove(24);
        v.insert(15, "NEW1".into());
        v.insert(16, "NEW2".into());
        let actual = v.join("\n") + "\n";
        let h = hunks(&base, &actual).unwrap();
        assert_eq!(h.len(), 3, "{h:?}");
        assert_eq!(h[0].kind, HunkKind::Modified);
        assert_eq!(h[0].new_range, 2..5);
        assert_eq!(h[0].old_lines, vec!["l3", "l4", "l5"]);
        assert_eq!(h[1].kind, HunkKind::Added);
        assert_eq!(h[1].new_range, 15..17);
        assert_eq!(h[2].kind, HunkKind::Deleted);
        assert!(h[2].new_range.is_empty());
        assert_eq!(h[2].old_lines, vec!["l25"]);
        assert_eq!(h[2].new_range.start, 26); // 24 líneas previas + 2 añadidas
    }

    #[test]
    fn plazo_superado_da_none() {
        assert_eq!(hunks_with_deadline("a\n", "b\n", Duration::ZERO), None);
        assert!(hunks_with_deadline("a\n", "b\n", Duration::from_secs(30)).is_some());
    }

    #[test]
    fn unified_formato() {
        let u = unified("src/x.rs", "a\nb\nc\n", "a\nB\nc\nd\n").unwrap();
        assert!(u.starts_with("--- a/src/x.rs\n+++ b/src/x.rs\n"), "{u}");
        assert!(u.contains("@@ -1,3 +1,4 @@"), "{u}");
        assert!(
            u.contains("\n-b\n") && u.contains("\n+B\n") && u.contains("\n+d\n"),
            "{u}"
        );
        assert!(u.contains("\n a\n"), "{u}");
        assert_eq!(unified("p", "x\n", "x\n"), Some(String::new()));
    }

    #[test]
    fn unified_base_vacia() {
        let u = unified("n.txt", "", "a\nb\n").unwrap();
        assert!(u.contains("@@ -0,0 +1,2 @@"), "{u}");
        assert!(u.contains("\n+a\n+b\n"), "{u}");
    }
}

#[cfg(test)]
mod tests_qa139 {
    use super::*;

    #[test]
    fn qa_crlf_en_base_lf_en_disco_sin_cambios() {
        assert_eq!(hunks("a\r\nb\r\nc\r\n", "a\nb\nc\n"), Some(vec![]));
        assert_eq!(hunks("a\nb\nc\n", "a\r\nb\r\nc\r\n"), Some(vec![]));
        let h = hunks("a\r\nb\r\nc\r\n", "a\nB\nc\n").unwrap();
        assert_eq!(h.len(), 1, "{h:?}");
        assert_eq!(h[0].new_range, 1..2);
        assert_eq!(h[0].old_lines, vec!["b"]);
    }

    #[test]
    fn qa_limites() {
        assert_eq!(hunks("", ""), Some(vec![]));
        let h = hunks("a\nb\n", "").unwrap();
        assert_eq!(
            (h[0].kind, h[0].new_range.clone()),
            (HunkKind::Deleted, 0..0)
        );
        assert_eq!(h[0].old_lines, vec!["a", "b"]);
        let h = hunks("a\nb\nc\n", "a\nb\n").unwrap();
        assert_eq!(
            (h[0].kind, h[0].new_range.clone()),
            (HunkKind::Deleted, 2..2)
        );
        let h = hunks("a\nb\nc\n", "b\nc\n").unwrap();
        assert_eq!(
            (h[0].kind, h[0].new_range.clone()),
            (HunkKind::Deleted, 0..0)
        );
        assert_eq!(h[0].old_lines, vec!["a"]);
        let h = hunks("a\nb", "a\nb\n").unwrap();
        assert_eq!(h.len(), 1, "{h:?}");
        let h = hunks("añ\n日本\n", "añ\n日本語\n😀\n").unwrap();
        assert_eq!(h.len(), 1, "{h:?}");
        assert_eq!(h[0].new_range, 1..3);
        assert_eq!(h[0].kind, HunkKind::Modified);
    }

    #[test]
    fn qa_unified_contexto_y_sin_salto_final() {
        let base: String = (1..=20).map(|i| format!("l{i}\n")).collect();
        let act = base.replace("l10\n", "X\n");
        let u = unified("f", &base, &act).unwrap();
        assert!(u.contains("@@ -7,7 +7,7 @@"), "{u}");
        let u = unified("f", "a\nb", "a\nc").unwrap();
        println!("{u}");
        assert!(u.contains("No newline"), "{u}");
    }
}
