//! Estado y operaciones del modo edición del visor (story 34, FR-17; architecture §8.3). Sin GPUI: cursor, selección,
//! movimiento por caracteres/palabras/líneas, inserción y borrado sobre el [`Document`] del núcleo, y la correspondencia
//! entre posiciones del texto y columnas de pantalla (tabuladores expandidos). El pintado y el teclado viven en `code_view`.
use agm_core::editor::{Document, SaveError};
use agm_core::viewer::{IncHighlighter, Span};
use std::ops::Range;
use std::time::Duration;

/// Ancho del tabulador al mostrarlo (igual que el visor de solo lectura).
pub const TAB: usize = 4;
/// Por encima de esta longitud de línea (en columnas) el editor ligero no edita: ni se resalta ni se pinta con soltura.
pub const MAX_EDIT_COLS: usize = 10_000;
/// Presupuesto de resaltado por fotograma.
pub const HL_BUDGET: Duration = Duration::from_millis(4);
/// Líneas de margen resaltadas por debajo de la última visible.
pub const HL_MARGIN: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Class {
    Space,
    Word,
    Other,
}

fn class(c: char) -> Class {
    if c.is_whitespace() {
        Class::Space
    } else if c.is_alphanumeric() || c == '_' {
        Class::Word
    } else {
        Class::Other
    }
}

/// Columna de pantalla tras `k` caracteres de `line` (los tabuladores avanzan hasta el siguiente múltiplo de [`TAB`]).
pub fn display_col(line: &str, k: usize) -> usize {
    let mut col = 0;
    for ch in line.chars().take(k) {
        col += if ch == '\t' { TAB - col % TAB } else { 1 };
    }
    col
}

/// Caracteres de `line` que caben antes de la columna de pantalla `col` (redondeando al borde más cercano).
pub fn char_at_col(line: &str, col: f32) -> usize {
    let mut c = 0usize;
    for (i, ch) in line.chars().enumerate() {
        let w = if ch == '\t' { TAB - c % TAB } else { 1 };
        if col < c as f32 + w as f32 / 2. {
            return i;
        }
        c += w;
    }
    line.chars().count()
}

/// Línea lista para pintar: tabuladores expandidos y los spans reubicados (los rangos son bytes).
pub fn expand_line(raw: &str, spans: &[Span]) -> (String, Vec<Span>) {
    if !raw.contains('\t') {
        return (raw.to_string(), spans.to_vec());
    }
    let mut out = String::with_capacity(raw.len() + 8);
    // `map[b]` = byte de `out` que corresponde al byte `b` de `raw` (solo en los límites de carácter)
    let mut map = vec![0usize; raw.len() + 1];
    let mut col = 0;
    for (b, ch) in raw.char_indices() {
        map[b] = out.len();
        if ch == '\t' {
            let n = TAB - col % TAB;
            out.extend(std::iter::repeat_n(' ', n));
            col += n;
        } else {
            out.push(ch);
            col += 1;
        }
    }
    map[raw.len()] = out.len();
    let sp = spans.iter().map(|(r, c)| (map[r.start.min(raw.len())]..map[r.end.min(raw.len())], *c)).filter(|(r, _)| r.start < r.end).collect();
    (out, sp)
}

pub struct EditState {
    pub doc: Document,
    pub hl: IncHighlighter,
    /// Posiciones en caracteres del documento.
    pub cursor: usize,
    pub anchor: usize,
    /// Columna (en caracteres) a la que intenta volver el cursor al subir/bajar por líneas más cortas.
    want_col: Option<usize>,
    /// Texto en composición del IME (no forma parte del documento hasta confirmarse).
    pub preedit: String,
    /// Columna más larga conocida (acota el desplazamiento horizontal).
    pub max_cols: usize,
}

impl EditState {
    /// Abre el documento para editar. `Err` = no se puede editar con comodidad (líneas gigantes) o es solo lectura.
    pub fn new(doc: Document, path: &str) -> Result<Self, String> {
        if let Some(r) = &doc.read_only {
            return Err(r.to_string());
        }
        let mut max_cols = 0;
        for i in 0..doc.len_lines() {
            max_cols = max_cols.max(doc.line_len(i));
        }
        if max_cols > MAX_EDIT_COLS {
            return Err(format!("hay una línea de {max_cols} caracteres: el editor ligero no edita líneas de más de {MAX_EDIT_COLS} (solo lectura)"));
        }
        let first = doc.line(0).unwrap_or_default();
        let hl = IncHighlighter::new(path, &first);
        Ok(EditState { doc, hl, cursor: 0, anchor: 0, want_col: None, preedit: String::new(), max_cols })
    }

    // ----- selección y posiciones -----
    pub fn sel(&self) -> Range<usize> {
        self.cursor.min(self.anchor)..self.cursor.max(self.anchor)
    }
    pub fn has_sel(&self) -> bool {
        self.cursor != self.anchor
    }
    pub fn selected_text(&self) -> String {
        self.doc.slice(self.sel())
    }
    /// (línea, columna en caracteres) de una posición.
    pub fn line_col(&self, ch: usize) -> (usize, usize) {
        let l = self.doc.char_to_line(ch);
        (l, ch.saturating_sub(self.doc.line_to_char(l)))
    }
    pub fn cursor_line(&self) -> usize {
        self.line_col(self.cursor).0
    }
    fn len(&self) -> usize {
        self.doc.len_chars()
    }

    pub fn set_cursor(&mut self, ch: usize, extend: bool) {
        self.cursor = ch.min(self.len());
        if !extend {
            self.anchor = self.cursor;
        }
        self.want_col = None;
    }

    // ----- movimiento -----
    pub fn left(&mut self, word: bool, extend: bool) {
        if !extend && self.has_sel() {
            let s = self.sel().start;
            return self.set_cursor(s, false);
        }
        let to = if word { self.word_left(self.cursor) } else { self.cursor.saturating_sub(1) };
        self.set_cursor(to, extend);
    }
    pub fn right(&mut self, word: bool, extend: bool) {
        if !extend && self.has_sel() {
            let e = self.sel().end;
            return self.set_cursor(e, false);
        }
        let to = if word { self.word_right(self.cursor) } else { (self.cursor + 1).min(self.len()) };
        self.set_cursor(to, extend);
    }
    fn word_left(&self, from: usize) -> usize {
        let mut i = from;
        if i > 0 && self.doc.char_at(i - 1) == Some('\n') {
            return i - 1; // el salto de línea es un paso por sí solo
        }
        while i > 0 && self.doc.char_at(i - 1).is_some_and(|c| class(c) == Class::Space && c != '\n') {
            i -= 1;
        }
        if i > 0 && self.doc.char_at(i - 1) != Some('\n') {
            let k = class(self.doc.char_at(i - 1).unwrap_or(' '));
            while i > 0 && self.doc.char_at(i - 1).is_some_and(|c| class(c) == k) {
                i -= 1;
            }
        }
        i
    }
    fn word_right(&self, from: usize) -> usize {
        let n = self.len();
        let mut i = from;
        if let Some(c) = self.doc.char_at(i) {
            let k = class(c);
            if k != Class::Space {
                while i < n && self.doc.char_at(i).is_some_and(|c| class(c) == k) {
                    i += 1;
                }
            }
        }
        while i < n && self.doc.char_at(i).is_some_and(|c| class(c) == Class::Space && c != '\n') {
            i += 1;
        }
        if i == from && i < n {
            i += 1; // un salto de línea suelto
        }
        i
    }
    /// Mueve `n` líneas (negativo = arriba) conservando la columna deseada.
    pub fn vertical(&mut self, n: isize, extend: bool) {
        let (l, c) = self.line_col(self.cursor);
        let want = *self.want_col.get_or_insert(c);
        let last = self.doc.len_lines().saturating_sub(1);
        let t = (l as isize + n).clamp(0, last as isize) as usize;
        let to = self.doc.line_to_char(t) + want.min(self.doc.line_len(t));
        self.cursor = to;
        if !extend {
            self.anchor = to;
        }
    }
    pub fn home(&mut self, whole_doc: bool, extend: bool) {
        let to = if whole_doc {
            0
        } else {
            let l = self.cursor_line();
            let s = self.doc.line_to_char(l);
            // Inicio inteligente: primero tras la sangría; si ya está ahí, columna 0
            let ind = self.doc.line(l).unwrap_or_default().chars().take_while(|c| *c == ' ' || *c == '\t').count();
            if self.cursor == s + ind { s } else { s + ind }
        };
        self.set_cursor(to, extend);
    }
    pub fn end(&mut self, whole_doc: bool, extend: bool) {
        let to = if whole_doc {
            self.len()
        } else {
            let l = self.cursor_line();
            self.doc.line_to_char(l) + self.doc.line_len(l)
        };
        self.set_cursor(to, extend);
    }
    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.cursor = self.len();
        self.want_col = None;
    }
    pub fn select_word_at(&mut self, ch: usize) {
        let ch = ch.min(self.len());
        let k = self.doc.char_at(ch).map(class).or_else(|| ch.checked_sub(1).and_then(|p| self.doc.char_at(p)).map(class));
        let Some(k) = k else { return self.set_cursor(ch, false) };
        let (mut s, mut e) = (ch, ch);
        while s > 0 && self.doc.char_at(s - 1).is_some_and(|c| class(c) == k && c != '\n') {
            s -= 1;
        }
        while e < self.len() && self.doc.char_at(e).is_some_and(|c| class(c) == k && c != '\n') {
            e += 1;
        }
        self.anchor = s;
        self.cursor = e;
        self.want_col = None;
    }
    pub fn select_line_at(&mut self, ch: usize) {
        let l = self.doc.char_to_line(ch.min(self.len()));
        let s = self.doc.line_to_char(l);
        self.anchor = s;
        self.cursor = (s + self.doc.line_len(l) + 1).min(self.len());
        self.want_col = None;
    }

    // ----- edición -----
    fn note_edit(&mut self, from_char: usize) {
        let l = self.doc.char_to_line(from_char.min(self.len()));
        self.hl.invalidate_from(l);
        self.want_col = None;
    }
    fn grow_cols(&mut self, around: usize) {
        let l = self.doc.char_to_line(around.min(self.len()));
        self.max_cols = self.max_cols.max(self.doc.line_len(l));
    }

    /// Sustituye la selección (o inserta en el cursor) por `text`; el cursor queda tras lo insertado.
    pub fn insert(&mut self, text: &str) -> Result<(), SaveError> {
        let r = self.sel();
        self.replace(r, text)
    }
    /// Sustituye el rango `r` por `text` y deja el cursor tras lo insertado.
    pub fn replace(&mut self, r: Range<usize>, text: &str) -> Result<(), SaveError> {
        let (start, before) = (r.start.min(self.len()), self.len());
        self.doc.replace(r.clone(), text)?;
        // el texto se normaliza a `\n`: la longitud insertada sale de la diferencia
        let removed = r.end.min(before).saturating_sub(start);
        let inserted = (self.len() + removed).saturating_sub(before);
        self.cursor = start + inserted;
        self.anchor = self.cursor;
        self.note_edit(start);
        self.grow_cols(self.cursor);
        self.preedit.clear();
        Ok(())
    }
    pub fn backspace(&mut self, word: bool) -> Result<(), SaveError> {
        if self.has_sel() {
            return self.insert("");
        }
        let from = if word { self.word_left(self.cursor) } else { self.cursor.saturating_sub(1) };
        self.replace(from..self.cursor, "")
    }
    pub fn delete(&mut self, word: bool) -> Result<(), SaveError> {
        if self.has_sel() {
            return self.insert("");
        }
        let to = if word { self.word_right(self.cursor) } else { (self.cursor + 1).min(self.len()) };
        self.replace(self.cursor..to, "")
    }
    pub fn undo(&mut self) -> bool {
        match self.doc.undo() {
            Some((at, cur)) => {
                self.cursor = cur;
                self.anchor = cur;
                self.note_edit(at);
                self.grow_cols(cur);
                true
            }
            None => false,
        }
    }
    pub fn redo(&mut self) -> bool {
        match self.doc.redo() {
            Some((at, cur)) => {
                self.cursor = cur;
                self.anchor = cur;
                self.note_edit(at);
                self.grow_cols(cur);
                true
            }
            None => false,
        }
    }

    // ----- resaltado -----
    /// Resalta hasta `until` (exclusiva) con presupuesto de tiempo. `true` = completo hasta ahí.
    pub fn highlight(&mut self, until: usize, budget: Duration) -> bool {
        let doc = &self.doc;
        self.hl.advance(&mut |i| doc.line(i), until.min(doc.len_lines()), budget)
    }

    /// Línea `i` lista para pintar (tabuladores expandidos y spans reubicados).
    pub fn display_line(&self, i: usize) -> (String, Vec<Span>) {
        let raw = self.doc.line(i).unwrap_or_default();
        let spans = self.hl.spans(i).map_or(&[][..], |v| v.as_slice());
        expand_line(&raw, spans)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(t: &str) -> EditState {
        EditState::new(Document::from_bytes(t.as_bytes(), false, t.len() as u64), "a.txt").unwrap()
    }

    #[test]
    fn columnas_con_tabuladores() {
        assert_eq!(display_col("a\tb", 0), 0);
        assert_eq!(display_col("a\tb", 2), TAB);
        assert_eq!(display_col("\t\tx", 2), 2 * TAB);
        assert_eq!(char_at_col("a\tb", 1.), 1);
        assert_eq!(char_at_col("a\tb", 2.9), 2);
        assert_eq!(char_at_col("a\tb", 99.), 3);
        let (s, sp) = expand_line("\tfn x", &[(1..3, 7)]);
        assert_eq!(s, "    fn x");
        assert_eq!(sp, vec![(4..6, 7)]);
    }

    #[test]
    fn mover_por_palabras_y_lineas() {
        let mut s = st("hola mundo\n  otra_linea x\n\nfin");
        s.end(false, false);
        assert_eq!(s.cursor, 10);
        s.vertical(1, false);
        assert_eq!(s.line_col(s.cursor), (1, 10));
        s.home(false, false);
        assert_eq!(s.line_col(s.cursor), (1, 2), "primero tras la sangría");
        s.home(false, false);
        assert_eq!(s.line_col(s.cursor), (1, 0));
        s.right(true, false);
        assert_eq!(s.line_col(s.cursor).1, 2, "desde un blanco salta hasta la palabra");
        s.right(true, false);
        assert_eq!(s.line_col(s.cursor).1, 2 + "otra_linea ".len(), "salta la palabra y los blancos que la siguen");
        s.vertical(1, false); // línea vacía
        assert_eq!(s.line_col(s.cursor), (2, 0));
        s.vertical(1, false);
        assert_eq!(s.line_col(s.cursor), (3, 3), "conserva la columna deseada (13) acotada a la línea");
        s.vertical(-1, false);
        s.vertical(-1, false);
        assert_eq!(s.line_col(s.cursor).0, 1);
        s.end(true, false);
        s.left(true, false);
        assert_eq!(s.doc.slice(s.cursor..s.len()), "fin");
    }

    #[test]
    fn columna_deseada_al_cruzar_lineas_cortas() {
        let mut s = st("abcdefgh\nxy\nabcdefgh");
        s.set_cursor(6, false);
        s.vertical(1, false);
        assert_eq!(s.line_col(s.cursor), (1, 2));
        s.vertical(1, false);
        assert_eq!(s.line_col(s.cursor), (2, 6));
    }

    #[test]
    fn insertar_borrar_y_deshacer_con_cursor_y_seleccion() {
        let mut s = st("abc\ndef");
        s.set_cursor(3, false);
        s.insert("X").unwrap();
        assert_eq!((s.doc.text().as_str(), s.cursor), ("abcX\ndef", 4));
        s.insert("\r\nY").unwrap(); // CRLF pegado se normaliza y el cursor cuenta lo insertado
        assert_eq!((s.doc.text().as_str(), s.cursor), ("abcX\nY\ndef", 6));
        s.select_word_at(8);
        assert_eq!(s.selected_text(), "def");
        s.insert("").unwrap();
        assert_eq!(s.doc.text(), "abcX\nY\n");
        s.backspace(false).unwrap();
        s.backspace(false).unwrap();
        assert_eq!(s.doc.text(), "abcX\n");
        s.backspace(true).unwrap();
        assert_eq!(s.doc.text(), "abcX");
        s.backspace(true).unwrap();
        assert_eq!(s.doc.text(), "");
        assert!(s.undo());
        assert!(s.doc.dirty);
        assert!(s.doc.text().starts_with("abcX"));
        s.set_cursor(0, false);
        s.delete(false).unwrap();
        assert!(s.doc.text().starts_with("bcX"));
    }

    #[test]
    fn lineas_gigantes_y_solo_lectura_no_se_editan() {
        let big = "x".repeat(MAX_EDIT_COLS + 1);
        assert!(EditState::new(Document::from_bytes(big.as_bytes(), false, big.len() as u64), "a.txt").is_err());
        assert!(EditState::new(Document::from_bytes(b"\0\0\0", false, 3), "a.bin").is_err());
    }

    #[test]
    fn el_resaltado_se_invalida_desde_la_linea_editada() {
        let src: String = (0..200).map(|i| format!("fn f{i}() {{}}\n")).collect();
        let mut s = EditState::new(Document::from_bytes(src.as_bytes(), false, src.len() as u64), "a.rs").unwrap();
        assert!(s.highlight(200, Duration::from_secs(30)));
        assert_eq!(s.hl.valid(), 200);
        let p = s.doc.line_to_char(100);
        s.set_cursor(p, false);
        s.insert("// ").unwrap();
        assert_eq!(s.hl.valid(), 64, "se conserva hasta el punto de reanudación anterior a la línea 100");
        assert!(s.highlight(120, Duration::from_secs(30)));
        let (txt, sp) = s.display_line(100);
        assert!(txt.starts_with("// fn"));
        assert!(!sp.is_empty());
    }
}
