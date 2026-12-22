//! Estado y operaciones del modo edición del visor (story 34, FR-17; architecture §8.3). Sin GPUI: cursor, selección,
//! movimiento por caracteres/palabras/líneas, inserción y borrado sobre el [`Document`] del núcleo, y la correspondencia
//! entre posiciones del texto y columnas de pantalla (tabuladores expandidos). El pintado y el teclado viven en `code_view`.
use agm_core::cursors::{CursorSet, Sel};
use agm_core::editor::{Document, SaveError};
use agm_core::viewer::{IncHighlighter, Span};
use agm_core::wrap::{self, WrapMap};
use std::ops::Range;
use std::time::Duration;

/// Ancho del tabulador al mostrarlo (igual que el visor de solo lectura).
pub const TAB: usize = wrap::TAB;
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
/// Los anchos son los de [`wrap::cell_w`] (CJK y emoji = 2 celdas): el mismo criterio que el ajuste de línea.
pub fn display_col(line: &str, k: usize) -> usize {
    let mut col = 0;
    for ch in line.chars().take(k) {
        col += wrap::cell_w(ch, col);
    }
    col
}

/// Caracteres de `line` que caben antes de la columna de pantalla `col` (redondeando al borde más cercano).
pub fn char_at_col(line: &str, col: f32) -> usize {
    wrap::char_at_cells(&line.chars().collect::<Vec<_>>(), col)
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
    let sp = spans
        .iter()
        .map(|(r, c)| (map[r.start.min(raw.len())]..map[r.end.min(raw.len())], *c))
        .filter(|(r, _)| r.start < r.end)
        .collect();
    (out, sp)
}

/// Fila visual lista para pintar con el ajuste de línea activo (story 58).
pub struct RowView {
    /// Línea lógica y si la fila es la primera / la última de su línea.
    pub line: usize,
    pub first: bool,
    pub last: bool,
    /// Caracteres de la línea que cubre la fila.
    pub seg: Range<usize>,
    /// Caracteres de la fila (para medir celdas de selección y cursor con [`wrap::cells_of`]).
    pub chars: Vec<char>,
    /// Texto de la fila con los tabuladores expandidos y sus spans.
    pub text: String,
    pub spans: Vec<Span>,
}

/// Fila de texto `seg` (en caracteres) de `raw`, con los tabuladores expandidos (relativos al inicio de la fila) y los
/// spans de la línea recortados y reubicados.
pub fn row_display(raw: &str, spans: &[Span], seg: Range<usize>) -> (String, Vec<Span>) {
    let (mut b0, mut b1) = (raw.len(), raw.len());
    for (i, (b, _)) in raw.char_indices().enumerate() {
        if i == seg.start {
            b0 = b;
        }
        if i == seg.end {
            b1 = b;
            break;
        }
    }
    let clipped: Vec<Span> = spans
        .iter()
        .map(|(r, c)| (r.start.max(b0).min(b1) - b0..r.end.max(b0).min(b1) - b0, *c))
        .filter(|(r, _)| r.start < r.end)
        .collect();
    expand_line(&raw[b0..b1], &clipped)
}

pub struct EditState {
    pub doc: Document,
    pub hl: IncHighlighter,
    /// Posiciones en caracteres del documento.
    pub cursor: usize,
    pub anchor: usize,
    /// Story 134 (FR-101, S318): cursores EXTRA además del principal (`cursor/anchor`). Siempre normalizado (ordenado,
    /// disjunto). Vacío = camino de un solo cursor sin ningún coste añadido.
    pub extra: Vec<Sel>,
    /// Ancla (línea, columna) de una selección en columna en curso (Alt+Mayús+clic/arrastre).
    col_anchor: Option<(usize, usize)>,
    /// Columna (en caracteres) a la que intenta volver el cursor al subir/bajar por líneas más cortas.
    want_col: Option<usize>,
    /// Texto en composición del IME (no forma parte del documento hasta confirmarse).
    pub preedit: String,
    /// Columna más larga conocida (acota el desplazamiento horizontal).
    pub max_cols: usize,
    /// Story 58: filas visuales con el ajuste de línea activo (`None` = sin ajuste) y primera línea editada desde la
    /// última sincronización (para recalcular solo las líneas tocadas).
    pub wrap: Option<WrapMap>,
    wrap_dirty: Option<usize>,
    /// QA 92 D1: ediciones desde la última sincronización; con más de una el mapa se reconstruye (el splice y el
    /// rango `lo..=hi` solo cubren UNA edición).
    wrap_edits: u32,
    /// QA 92 D1: última línea que tocó una edición (el cursor puede moverse antes de la sincronización).
    wrap_hi: usize,
    /// Story 92 (FR-74c): reconstrucciones COMPLETAS del `WrapMap` con el ajuste ya activo (no cuenta la primera).
    #[cfg(any(test, feature = "test-hooks"))]
    pub wrap_full_rebuilds: u32,
    /// Columna en celdas a la que intenta volver el cursor al subir/bajar por filas visuales.
    want_x: Option<usize>,
    /// Posición del cursor que se dibuja al final de la fila de arriba (tras `Fin` en una fila ajustada) y no al
    /// inicio de la siguiente, que es donde cae por defecto el inicio de una fila.
    caret_up: Option<usize>,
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
        Ok(EditState {
            doc,
            hl,
            cursor: 0,
            anchor: 0,
            extra: Vec::new(),
            col_anchor: None,
            want_col: None,
            preedit: String::new(),
            max_cols,
            wrap: None,
            wrap_dirty: None,
            wrap_edits: 0,
            wrap_hi: 0,
            #[cfg(any(test, feature = "test-hooks"))]
            wrap_full_rebuilds: 0,
            want_x: None,
            caret_up: None,
        })
    }

    // ----- selección y posiciones -----
    pub fn sel(&self) -> Range<usize> {
        self.cursor.min(self.anchor)..self.cursor.max(self.anchor)
    }
    pub fn preedit_active(&self) -> bool {
        !self.preedit.is_empty()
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
        self.collapse_cursors();
        self.cursor = ch.min(self.len());
        if !extend {
            self.anchor = self.cursor;
        }
        self.want_col = None;
        self.want_x = None;
        self.caret_up = None;
    }

    // ----- movimiento -----
    pub fn left(&mut self, word: bool, extend: bool) {
        if !extend && self.has_sel() {
            let s = self.sel().start;
            return self.set_cursor(s, false);
        }
        let to = if word {
            self.word_left(self.cursor)
        } else {
            self.cursor.saturating_sub(1)
        };
        self.set_cursor(to, extend);
    }
    pub fn right(&mut self, word: bool, extend: bool) {
        if !extend && self.has_sel() {
            let e = self.sel().end;
            return self.set_cursor(e, false);
        }
        let to = if word {
            self.word_right(self.cursor)
        } else {
            (self.cursor + 1).min(self.len())
        };
        self.set_cursor(to, extend);
    }
    fn word_left(&self, from: usize) -> usize {
        let mut i = from;
        if i > 0 && self.doc.char_at(i - 1) == Some('\n') {
            return i - 1; // el salto de línea es un paso por sí solo
        }
        while i > 0
            && self
                .doc
                .char_at(i - 1)
                .is_some_and(|c| class(c) == Class::Space && c != '\n')
        {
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
        while i < n
            && self
                .doc
                .char_at(i)
                .is_some_and(|c| class(c) == Class::Space && c != '\n')
        {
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
            let ind = self
                .doc
                .line(l)
                .unwrap_or_default()
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .count();
            if self.cursor == s + ind {
                s
            } else {
                s + ind
            }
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
        self.collapse_cursors();
        self.anchor = 0;
        self.cursor = self.len();
        self.want_col = None;
        self.want_x = None;
    }
    pub fn select_word_at(&mut self, ch: usize) {
        self.collapse_cursors();
        let ch = ch.min(self.len());
        let k = self.doc.char_at(ch).map(class).or_else(|| {
            ch.checked_sub(1)
                .and_then(|p| self.doc.char_at(p))
                .map(class)
        });
        let Some(k) = k else {
            return self.set_cursor(ch, false);
        };
        let (mut s, mut e) = (ch, ch);
        while s > 0
            && self
                .doc
                .char_at(s - 1)
                .is_some_and(|c| class(c) == k && c != '\n')
        {
            s -= 1;
        }
        while e < self.len()
            && self
                .doc
                .char_at(e)
                .is_some_and(|c| class(c) == k && c != '\n')
        {
            e += 1;
        }
        self.anchor = s;
        self.cursor = e;
        self.want_col = None;
        self.want_x = None;
    }
    pub fn select_line_at(&mut self, ch: usize) {
        self.collapse_cursors();
        let l = self.doc.char_to_line(ch.min(self.len()));
        let s = self.doc.line_to_char(l);
        self.anchor = s;
        self.cursor = (s + self.doc.line_len(l) + 1).min(self.len());
        self.want_col = None;
        self.want_x = None;
    }

    // ----- edición -----
    fn note_edit(&mut self, from_char: usize) {
        let l = self.doc.char_to_line(from_char.min(self.len()));
        self.hl.invalidate_from(l);
        self.want_col = None;
        self.want_x = None;
        self.caret_up = None;
        self.wrap_dirty = Some(self.wrap_dirty.map_or(l, |d| d.min(l)));
        self.wrap_edits = self.wrap_edits.saturating_add(1);
        let end = self
            .doc
            .char_to_line(self.cursor.max(self.anchor).min(self.len()));
        self.wrap_hi = if self.wrap_edits == 1 {
            end
        } else {
            self.wrap_hi.max(end)
        };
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
        self.finish_replacement(start, start + inserted);
        Ok(())
    }

    /// Una sola palabra, incluso sin prefijo tras un punto. El lote separa el
    /// deshacer de la escritura, pero basta volver a medir una línea.
    pub(crate) fn complete_word(
        &mut self,
        range: Range<usize>,
        word: &str,
    ) -> Result<(), SaveError> {
        let start = range.start;
        let end = start + word.chars().count();
        self.doc.batch(&[(range, word.to_owned())], (end, end))?;
        self.finish_replacement(start, end);
        Ok(())
    }

    fn finish_replacement(&mut self, start: usize, end: usize) {
        self.collapse_cursors();
        self.cursor = end;
        self.anchor = self.cursor;
        self.note_edit(start);
        self.grow_cols(self.cursor);
        self.preedit.clear();
    }
    pub fn backspace(&mut self, word: bool) -> Result<(), SaveError> {
        if self.has_sel() {
            return self.insert("");
        }
        let from = if word {
            self.word_left(self.cursor)
        } else {
            self.cursor.saturating_sub(1)
        };
        self.replace(from..self.cursor, "")
    }
    pub fn delete(&mut self, word: bool) -> Result<(), SaveError> {
        if self.has_sel() {
            return self.insert("");
        }
        let to = if word {
            self.word_right(self.cursor)
        } else {
            (self.cursor + 1).min(self.len())
        };
        self.replace(self.cursor..to, "")
    }
    /// Aplica varias ediciones como UN paso de deshacer (`Document::batch`; story 130) y deja la selección en `sel_after`
    /// `(ancla, cursor)`. Las posiciones de los rangos son las del texto original. Fuerza la reconstrucción del ajuste.
    pub fn batch(
        &mut self,
        edits: &[(Range<usize>, String)],
        sel_after: (usize, usize),
    ) -> Result<(), SaveError> {
        self.batch_keep(edits, sel_after, false)?;
        self.collapse_cursors();
        Ok(())
    }

    /// Como [`EditState::batch`] pero sin tocar los cursores extra (los recoloca quien llama: multicursor).
    fn batch_keep(
        &mut self,
        edits: &[(Range<usize>, String)],
        sel_after: (usize, usize),
        typing: bool,
    ) -> Result<(), SaveError> {
        let from = edits.iter().map(|e| e.0.start).min().unwrap_or(0);
        if typing {
            self.doc.batch_typing(edits, sel_after)?;
        } else {
            self.doc.batch(edits, sel_after)?;
        }
        self.anchor = sel_after.0.min(self.len());
        self.cursor = sel_after.1.min(self.len());
        self.note_edit(from);
        self.wrap_edits = self.wrap_edits.saturating_add(1); // más de una edición: el mapa se rehace entero
        self.max_cols = (0..self.doc.len_lines())
            .map(|i| self.doc.line_len(i))
            .max()
            .unwrap_or(0);
        self.preedit.clear();
        Ok(())
    }
    /// Story 132: aplica un [`Plan`] de edición asistida como UN paso de deshacer. La selección única del editor es la
    /// primera de `sel_after`. Un plan sin ediciones solo mueve la selección.
    pub fn apply_plan(&mut self, plan: &agm_core::assist::Plan) -> Result<(), SaveError> {
        if self.multi() {
            // Story 134: con varios cursores el plan trae una selección final por cada una; el principal conserva su sitio.
            let cs0 = self.cursor_set();
            let cs = if plan.sel_after.is_empty() {
                cs0
            } else {
                CursorSet::from_pairs(&plan.sel_after, cs0.primary_index())
            };
            if !plan.edits.is_empty() {
                let p = cs.primary();
                self.batch_keep(&plan.edits, (p.anchor, p.head), false)?;
            }
            self.set_cursor_set(&cs);
            return Ok(());
        }
        let sel = plan
            .sel_after
            .first()
            .copied()
            .unwrap_or((self.anchor, self.cursor));
        if plan.edits.is_empty() {
            self.anchor = sel.0.min(self.len());
            self.cursor = sel.1.min(self.len());
            return Ok(());
        }
        self.batch(&plan.edits, sel)
    }

    // ----- multicursor (story 134, FR-101; architecture §17.2 h) -----
    /// ¿Hay cursores extra?
    pub fn multi(&self) -> bool {
        !self.extra.is_empty()
    }
    /// Esc: deja solo el principal.
    pub fn collapse_cursors(&mut self) {
        self.extra.clear();
        self.col_anchor = None;
    }
    /// Todas las selecciones (extras + principal), normalizadas; el principal es el de `cursor/anchor`.
    pub fn cursor_set(&self) -> CursorSet {
        let prim = Sel::new(self.anchor, self.cursor);
        if self.extra.is_empty() {
            return CursorSet::new(prim);
        }
        let mut v = Vec::with_capacity(self.extra.len() + 1);
        v.extend_from_slice(&self.extra);
        v.push(prim);
        CursorSet::from_sels(&v, self.extra.len())
    }
    /// Instala un conjunto: el principal pasa a `cursor/anchor` y el resto a `extra`.
    pub fn set_cursor_set(&mut self, cs: &CursorSet) {
        let n = self.len();
        let clamp = |s: &Sel| Sel::new(s.anchor.min(n), s.head.min(n));
        let (p, prim) = (cs.primary_index(), clamp(&cs.primary()));
        self.anchor = prim.anchor;
        self.cursor = prim.head;
        self.extra = cs
            .sels()
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != p)
            .map(|(_, s)| clamp(s))
            .collect();
        self.want_col = None;
        self.want_x = None;
        self.caret_up = None;
    }
    /// Selecciones `(ancla, cabeza)` para `assist` y el índice del principal entre ellas.
    pub fn assist_sels(&self) -> (Vec<(usize, usize)>, usize) {
        if self.extra.is_empty() {
            return (vec![(self.anchor, self.cursor)], 0);
        }
        let cs = self.cursor_set();
        (cs.to_pairs(), cs.primary_index())
    }
    /// Ctrl+clic: añade un cursor en `at` (pasa a ser el principal).
    pub fn add_cursor_at(&mut self, at: usize) {
        let mut cs = self.cursor_set();
        cs.add(Sel::caret(at.min(self.len())));
        self.col_anchor = None;
        self.set_cursor_set(&cs);
    }
    /// Alt+Mayús+clic: empieza una selección en columna en `at`.
    pub fn begin_column(&mut self, at: usize) {
        self.col_anchor = Some(self.line_col(at.min(self.len())));
        self.column_to(at);
    }
    /// Alt+Mayús+arrastre: la columna rectangular desde el ancla hasta `at`. `false` si no hay columna en curso.
    pub fn column_to(&mut self, at: usize) -> bool {
        let Some(from) = self.col_anchor else {
            return false;
        };
        let to = self.line_col(at.min(self.len()));
        let cs = CursorSet::column(&self.doc, from, to);
        self.set_cursor_set(&cs);
        true
    }
    /// Arrastre normal: mueve la cabeza del principal sin tocar los extras.
    pub fn drag_to(&mut self, at: usize) {
        self.cursor = at.min(self.len());
        self.want_col = None;
        self.want_x = None;
        self.caret_up = None;
    }
    /// Ctrl+D: añade la siguiente coincidencia (o selecciona la palabra bajo el cursor). `false` si no cambió nada.
    pub fn select_next(&mut self) -> bool {
        let mut cs = self.cursor_set();
        let changed = cs.add_next_occurrence(&self.doc);
        if changed {
            self.col_anchor = None;
            self.set_cursor_set(&cs);
        }
        changed
    }
    /// Alt+Mayús+L: una selección por cada aparición del texto seleccionado (o de la palabra bajo el cursor).
    pub fn select_all_occurrences(&mut self) -> usize {
        let mut cs = self.cursor_set();
        let n = cs.add_all_occurrences(&self.doc, usize::MAX);
        self.col_anchor = None;
        self.set_cursor_set(&cs);
        n
    }
    /// Selecciona todos los `ranges` (coincidencias de la banda de buscar; Alt+Intro). Vacío = no cambia nada.
    pub fn select_ranges(&mut self, ranges: &[Range<usize>]) -> usize {
        if ranges.is_empty() {
            return self.extra.len() + 1;
        }
        let v: Vec<Sel> = ranges.iter().map(|r| Sel::new(r.start, r.end)).collect();
        let cs = CursorSet::from_sels(&v, v.len() - 1);
        self.col_anchor = None;
        self.set_cursor_set(&cs);
        cs.len()
    }
    /// Cursores extra que tocan `lo..=hi` (búsqueda binaria: los extras están ordenados y son disjuntos), para pintar
    /// solo lo visible.
    pub fn extra_in(&self, lo: usize, hi: usize) -> &[Sel] {
        let a = self.extra.partition_point(|s| s.end() < lo);
        let b = self.extra.partition_point(|s| s.start() <= hi);
        &self.extra[a..b.max(a)]
    }
    /// ¿Hay texto seleccionado en alguno de los cursores?
    pub fn has_any_sel(&self) -> bool {
        self.has_sel() || self.extra.iter().any(|s| !s.is_empty())
    }
    /// Texto de todas las selecciones no vacías unidas por saltos de línea (con un cursor, la selección).
    pub fn selected_texts(&self) -> String {
        if !self.multi() {
            return self.selected_text();
        }
        let cs = self.cursor_set();
        let v: Vec<String> = cs
            .sels()
            .iter()
            .filter(|s| !s.is_empty())
            .map(|s| self.doc.slice(s.range()))
            .collect();
        v.join("\n")
    }
    /// Aplica `f` (un movimiento) a cada cursor y renormaliza (los que coinciden se fusionan).
    pub fn each_sel(&mut self, f: impl Fn(&mut EditState)) {
        let extras = std::mem::take(&mut self.extra);
        self.col_anchor = None;
        let prim = (self.anchor, self.cursor);
        let mut out = Vec::with_capacity(extras.len() + 1);
        for s in &extras {
            (self.anchor, self.cursor) = (s.anchor.min(self.len()), s.head.min(self.len()));
            self.want_col = None;
            self.want_x = None;
            self.caret_up = None;
            f(self);
            out.push(Sel::new(self.anchor, self.cursor));
        }
        (self.anchor, self.cursor) = prim;
        self.want_col = None;
        self.want_x = None;
        self.caret_up = None;
        f(self);
        out.push(Sel::new(self.anchor, self.cursor));
        let cs = CursorSet::from_sels(&out, out.len() - 1);
        self.set_cursor_set(&cs);
    }
    /// Escribe `text` en todos los cursores (sustituye cada selección) como UN paso de deshacer; cada cursor queda
    /// colapsado tras lo insertado (nota de QA 131). Con tantas líneas como cursores, reparte una línea a cada uno.
    pub fn insert_all(&mut self, text: &str) -> Result<(), SaveError> {
        self.insert_all_as(text, false)
    }
    /// Como [`EditState::insert_all`] para texto TECLEADO: las pulsaciones seguidas forman un solo paso de deshacer,
    /// como con un cursor (QA 134). Pegar y Tab no se agrupan.
    pub fn insert_typed(&mut self, text: &str) -> Result<(), SaveError> {
        self.insert_all_as(text, true)
    }
    fn insert_all_as(&mut self, text: &str, typing: bool) -> Result<(), SaveError> {
        let cs = self.cursor_set();
        let t = text.replace("\r\n", "\n").replace('\r', "\n");
        let lines: Vec<&str> = t.split('\n').collect();
        let dist = cs.len() > 1 && lines.len() == cs.len();
        let items: Vec<(Range<usize>, String)> = cs
            .sels()
            .iter()
            .enumerate()
            .map(|(i, s)| {
                (
                    s.range(),
                    if dist {
                        lines[i].to_string()
                    } else {
                        t.clone()
                    },
                )
            })
            .collect();
        self.edit_collapse(items, cs.primary_index(), typing)
    }
    /// Retroceso/Supr en todos los cursores: borra la selección o el carácter/palabra de cada uno (un paso).
    pub fn delete_all(&mut self, word: bool, forward: bool) -> Result<(), SaveError> {
        let cs = self.cursor_set();
        let n = self.len();
        let items: Vec<(Range<usize>, String)> = cs
            .sels()
            .iter()
            .map(|s| {
                let r = if !s.is_empty() {
                    s.range()
                } else if forward {
                    let to = if word {
                        self.word_right(s.head)
                    } else {
                        (s.head + 1).min(n)
                    };
                    s.head..to
                } else {
                    let from = if word {
                        self.word_left(s.head)
                    } else {
                        s.head.saturating_sub(1)
                    };
                    from..s.head
                };
                (r, String::new())
            })
            .collect();
        self.edit_collapse(items, cs.primary_index(), false)
    }
    /// Aplica `items` (una edición por cursor, en el orden de los cursores; pueden solaparse al borrar por palabras:
    /// se unen) con `batch` y deja un cursor colapsado al final de lo insertado por cada una.
    fn edit_collapse(
        &mut self,
        items: Vec<(Range<usize>, String)>,
        primary: usize,
        typing: bool,
    ) -> Result<(), SaveError> {
        let mut order: Vec<usize> = (0..items.len()).collect();
        order.sort_by_key(|&i| (items[i].0.start, items[i].0.end));
        let mut merged: Vec<(Range<usize>, String)> = Vec::with_capacity(items.len());
        let mut owner = vec![0usize; items.len()];
        for &i in &order {
            let (r, t) = &items[i];
            match merged.last_mut() {
                Some(l) if r.start < l.0.end => {
                    l.0.end = l.0.end.max(r.end);
                    l.1.push_str(t);
                }
                _ => merged.push((r.clone(), t.clone())),
            }
            owner[i] = merged.len() - 1;
        }
        let mut delta: isize = 0;
        let mut carets = Vec::with_capacity(merged.len());
        for (r, t) in &merged {
            let ins = t.chars().count();
            carets.push((r.start as isize + delta) as usize + ins);
            delta += ins as isize - (r.end - r.start) as isize;
        }
        let sels: Vec<Sel> = owner.iter().map(|&j| Sel::caret(carets[j])).collect();
        let cs = CursorSet::from_sels(&sels, primary);
        let p = cs.primary();
        self.batch_keep(&merged, (p.anchor, p.head), typing)?;
        self.set_cursor_set(&cs);
        Ok(())
    }
    pub fn undo(&mut self) -> bool {
        let multi = self.doc.undo_step_edits() > 1;
        match self.doc.undo() {
            Some((at, cur)) => {
                self.collapse_cursors();
                self.cursor = cur;
                self.anchor = cur;
                self.note_edit(at);
                if multi {
                    self.wrap_edits = self.wrap_edits.saturating_add(1);
                }
                self.grow_cols(cur);
                true
            }
            None => false,
        }
    }
    pub fn redo(&mut self) -> bool {
        let multi = self.doc.redo_step_edits() > 1;
        match self.doc.redo() {
            Some((at, cur)) => {
                self.collapse_cursors();
                self.cursor = cur;
                self.anchor = cur;
                self.note_edit(at);
                if multi {
                    self.wrap_edits = self.wrap_edits.saturating_add(1);
                }
                self.grow_cols(cur);
                true
            }
            None => false,
        }
    }

    // ----- ajuste de línea (story 58) -----
    /// Pone el ajuste a `cols` columnas (`None` = sin ajuste) y lo deja al día: reconstruye si cambió el ancho o el
    /// número de líneas; si no, recalcula solo las líneas que la última edición pudo tocar (de la primera editada a la
    /// del cursor/ancla).
    pub fn sync_wrap(&mut self, cols: Option<usize>) {
        let Some(cols) = cols else {
            self.wrap = None;
            self.wrap_dirty = None;
            self.wrap_edits = 0;
            return;
        };
        let n = self.doc.len_lines();
        // QA 92 D1: varias ediciones entre dos sincronizaciones (varias teclas en un fotograma) no son recuperables
        // con un único splice/rango: se descarta el mapa y se reconstruye entero.
        let multi = std::mem::take(&mut self.wrap_edits) > 1;
        // Story 92: si solo cambió el número de líneas (Enter, pegado, borrar saltos) y el ancho es el mismo, se
        // inserta/quita el hueco en el mapa a partir de la primera línea editada y se recalculan solo las tocadas.
        let mut grown = 0;
        if let (Some(w), Some(lo)) = (self.wrap.as_mut(), self.wrap_dirty) {
            if !multi && w.cols() == cols.max(1) && w.lines() != n && lo < w.lines() && lo < n {
                let delta = n as isize - w.lines() as isize;
                grown = delta.max(0) as usize;
                w.splice_lines(lo, delta);
            }
        }
        let doc = &self.doc;
        let stale = self
            .wrap
            .as_ref()
            .is_none_or(|w| multi || w.cols() != cols.max(1) || w.lines() != n);
        if stale {
            #[cfg(any(test, feature = "test-hooks"))]
            if self.wrap.is_some() {
                self.wrap_full_rebuilds += 1;
            }
            self.wrap = Some(WrapMap::new(cols, n, &|i| doc.line_len(i), &|i| {
                doc.line(i).unwrap_or_default()
            }));
            self.wrap_dirty = None;
        } else if let (Some(lo), Some(w)) = (self.wrap_dirty.take(), self.wrap.as_mut()) {
            let mut hi = doc
                .char_to_line(self.cursor)
                .max(doc.char_to_line(self.anchor))
                .max(self.wrap_hi)
                .max(lo)
                .min(n.saturating_sub(1));
            hi = hi.max((lo + grown).min(n.saturating_sub(1)));
            for l in lo..=hi {
                w.update_line(l, doc.line_len(l), &|| doc.line(l).unwrap_or_default());
            }
        }
    }

    /// (fila visual, columna en celdas) de una posición del documento con el ajuste activo.
    fn visual_of(&self, ch: usize, up: bool) -> Option<(usize, usize)> {
        let w = self.wrap.as_ref()?;
        let (l, c) = self.line_col(ch);
        let text = self.doc.line(l)?;
        let (row, x) = w.to_visual(l, c, &text);
        if up && row > w.first_row(l) {
            // al final de la fila de arriba
            let seg = w.segment(l, row - w.first_row(l) - 1, text.chars().count());
            let chars: Vec<char> = text.chars().skip(seg.start).take(seg.len()).collect();
            return Some((row - 1, wrap::cells_of(&chars)));
        }
        Some((row, x))
    }

    /// Fila visual y celda del cursor (`None` sin ajuste).
    pub fn cursor_visual(&self) -> Option<(usize, usize)> {
        self.visual_of(self.cursor, self.caret_up == Some(self.cursor))
    }

    /// Fila visual `row` lista para pintar (`None` sin ajuste o fuera de rango).
    pub fn display_row(&self, row: usize) -> Option<RowView> {
        let w = self.wrap.as_ref()?;
        if row >= w.rows() {
            return None;
        }
        let (line, k) = w.locate(row);
        let raw = self.doc.line(line).unwrap_or_default();
        let seg = w.segment(line, k, raw.chars().count());
        let spans = self.hl.spans(line).map_or(&[][..], |v| v.as_slice());
        let (text, spans) = row_display(&raw, spans, seg.clone());
        let chars = raw.chars().skip(seg.start).take(seg.len()).collect();
        Some(RowView {
            line,
            first: k == 0,
            last: k + 1 == w.rows_of(line),
            seg,
            chars,
            text,
            spans,
        })
    }

    /// Mueve `n` FILAS visuales (flechas, RePág) conservando la celda. `false` si no hay ajuste.
    pub fn vertical_visual(&mut self, n: isize, extend: bool) -> bool {
        let Some((row, x)) = self.cursor_visual() else {
            return false;
        };
        let want = *self.want_x.get_or_insert(x);
        let Some(w) = self.wrap.as_ref() else {
            return false;
        };
        let t = (row as isize + n).clamp(0, w.rows().saturating_sub(1) as isize) as usize;
        let (l, _) = w.locate(t);
        let (_, col) = w.to_logical(t, want as f32, &self.doc.line(l).unwrap_or_default());
        let to = self.doc.line_to_char(l) + col;
        self.cursor = to;
        self.caret_up = None;
        if !extend {
            self.anchor = to;
        }
        true
    }

    /// `Inicio` sobre filas ajustadas: inicio de la fila visual (en la primera, el Inicio inteligente de siempre).
    pub fn home_visual(&mut self, extend: bool) -> bool {
        let Some((row, _)) = self.cursor_visual() else {
            return false;
        };
        let Some(w) = self.wrap.as_ref() else {
            return false;
        };
        let (l, k) = w.locate(row);
        if k == 0 {
            self.home(false, extend);
        } else {
            let seg = w.segment(l, k, self.doc.line_len(l));
            let to = self.doc.line_to_char(l) + seg.start;
            self.set_cursor(to, extend);
        }
        true
    }

    /// `Fin` sobre filas ajustadas: final de la fila visual (se dibuja al final de esa fila, no al inicio de la siguiente).
    pub fn end_visual(&mut self, extend: bool) -> bool {
        let Some((row, _)) = self.cursor_visual() else {
            return false;
        };
        let Some(w) = self.wrap.as_ref() else {
            return false;
        };
        let (l, k) = w.locate(row);
        let seg = w.segment(l, k, self.doc.line_len(l));
        let to = self.doc.line_to_char(l) + seg.end;
        let soft = k + 1 < w.rows_of(l);
        self.set_cursor(to, extend);
        if soft {
            self.caret_up = Some(to);
        }
        true
    }

    // ----- resaltado -----
    /// Resalta hasta `until` (exclusiva) con presupuesto de tiempo. `true` = completo hasta ahí.
    pub fn highlight(&mut self, until: usize, budget: Duration) -> bool {
        let doc = &self.doc;
        self.hl
            .advance(&mut |i| doc.line(i), until.min(doc.len_lines()), budget)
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
        EditState::new(
            Document::from_bytes(t.as_bytes(), false, t.len() as u64),
            "a.txt",
        )
        .unwrap()
    }

    /// Story 130: «Reemplazar todo» es un `batch`; con el ajuste de línea activo, hacerlo y deshacerlo deja el mapa de filas
    /// idéntico al de un mapa nuevo (aunque el número de líneas no cambie).
    #[test]
    fn batch_y_su_deshacer_mantienen_el_ajuste_de_linea() {
        let src = "aaaa bbbb cccc dddd eeee\nfoo\nzzzz yyyy xxxx wwww vvvv uuuu\nfoo";
        let mut s = st(src);
        s.sync_wrap(Some(10));
        let rows = |s: &EditState| s.wrap.as_ref().map(|w| w.rows());
        let fresh = |s: &EditState| {
            let mut n = st(&s.doc.text());
            n.sync_wrap(Some(10));
            rows(&n)
        };
        // alarga unas líneas y acorta otras sin cambiar el número de líneas
        let e = vec![
            (0..4, "a".to_string()),
            (30..34, "zzzzzzzzzzzzzzzzzzzz".to_string()),
        ];
        s.batch(&e, (0, 0)).unwrap();
        s.sync_wrap(Some(10));
        assert_eq!(rows(&s), fresh(&s));
        assert!(s.undo());
        s.sync_wrap(Some(10));
        assert_eq!(s.doc.text(), src);
        assert_eq!(rows(&s), fresh(&s));
        assert!(!s.undo(), "un solo paso");
        assert!(s.redo());
        s.sync_wrap(Some(10));
        assert_eq!(rows(&s), fresh(&s));
    }

    /// Story 132: cada comando asistido es un único paso de deshacer y deja la selección del plan.
    #[test]
    fn comandos_asistidos_son_un_paso_de_deshacer() {
        use agm_core::assist::{self, Dir, Lang};
        let mut s = st("fn a() {}\nb\nc");
        s.set_cursor(8, false); // entre `{` y `}`
        let p = assist::enter(&s.doc, &[(s.anchor, s.cursor)], Some(Lang::Rust));
        s.apply_plan(&p).unwrap();
        assert_eq!(s.doc.text(), "fn a() {\n    \n}\nb\nc");
        assert_eq!(s.cursor, 13);
        assert!(s.undo());
        assert_eq!(s.doc.text(), "fn a() {}\nb\nc");
        assert!(!s.undo(), "un solo paso");
        // comentar 3 líneas y descomentar
        s.set_cursor(0, false);
        s.set_cursor(14, true);
        let sel = [(s.anchor, s.cursor)];
        let p = assist::toggle_comment(&s.doc, &sel, Some(Lang::Rust)).unwrap();
        s.apply_plan(&p).unwrap();
        assert_eq!(s.doc.text(), "// fn a() {}\n// b\n// c");
        let sel = [(s.anchor, s.cursor)];
        let p = assist::toggle_comment(&s.doc, &sel, Some(Lang::Rust)).unwrap();
        s.apply_plan(&p).unwrap();
        assert_eq!(s.doc.text(), "fn a() {}\nb\nc");
        assert!(s.undo() && s.undo());
        assert!(!s.undo());
        // mover y duplicar
        s.set_cursor(10, false); // línea `b`
        let p = assist::move_lines(&s.doc, &[(s.anchor, s.cursor)], Dir::Down);
        s.apply_plan(&p).unwrap();
        assert_eq!(s.doc.text(), "fn a() {}\nc\nb");
        assert!(s.undo());
        assert_eq!(s.doc.text(), "fn a() {}\nb\nc");
        s.set_cursor(10, false);
        let p = assist::dup_lines(&s.doc, &[(s.anchor, s.cursor)], Dir::Down);
        s.apply_plan(&p).unwrap();
        assert_eq!(s.doc.text(), "fn a() {}\nb\nb\nc");
        assert!(s.undo());
        assert!(!s.undo());
    }

    /// Story 132: pares de cierre: `(` inserta `()`, `)` sobrescribe y Retroceso borra el par vacío.
    #[test]
    fn pares_de_cierre() {
        use agm_core::assist;
        let mut s = st("");
        let p = assist::type_char(&s.doc, &[(0, 0)], '(', None).unwrap();
        s.apply_plan(&p).unwrap();
        assert_eq!((s.doc.text().as_str(), s.cursor), ("()", 1));
        let p = assist::type_char(&s.doc, &[(s.anchor, s.cursor)], ')', None).unwrap();
        s.apply_plan(&p).unwrap();
        assert_eq!((s.doc.text().as_str(), s.cursor), ("()", 2));
        s.set_cursor(1, false);
        let p = assist::backspace_pair(&s.doc, &[(s.anchor, s.cursor)]).unwrap();
        s.apply_plan(&p).unwrap();
        assert_eq!((s.doc.text().as_str(), s.cursor), ("", 0));
        assert!(assist::type_char(&s.doc, &[(0, 0)], '@', None).is_none());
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
        assert_eq!(
            s.line_col(s.cursor).1,
            2,
            "desde un blanco salta hasta la palabra"
        );
        s.right(true, false);
        assert_eq!(
            s.line_col(s.cursor).1,
            2 + "otra_linea ".len(),
            "salta la palabra y los blancos que la siguen"
        );
        s.vertical(1, false); // línea vacía
        assert_eq!(s.line_col(s.cursor), (2, 0));
        s.vertical(1, false);
        assert_eq!(
            s.line_col(s.cursor),
            (3, 3),
            "conserva la columna deseada (13) acotada a la línea"
        );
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
        assert!(EditState::new(
            Document::from_bytes(big.as_bytes(), false, big.len() as u64),
            "a.txt"
        )
        .is_err());
        assert!(EditState::new(Document::from_bytes(b"\0\0\0", false, 3), "a.bin").is_err());
    }

    #[test]
    fn el_resaltado_se_invalida_desde_la_linea_editada() {
        let src: String = (0..200).map(|i| format!("fn f{i}() {{}}\n")).collect();
        let mut s = EditState::new(
            Document::from_bytes(src.as_bytes(), false, src.len() as u64),
            "a.rs",
        )
        .unwrap();
        assert!(s.highlight(200, Duration::from_secs(30)));
        assert_eq!(s.hl.valid(), 200);
        let p = s.doc.line_to_char(100);
        s.set_cursor(p, false);
        s.insert("// ").unwrap();
        assert_eq!(
            s.hl.valid(),
            64,
            "se conserva hasta el punto de reanudación anterior a la línea 100"
        );
        assert!(s.highlight(120, Duration::from_secs(30)));
        let (txt, sp) = s.display_line(100);
        assert!(txt.starts_with("// fn"));
        assert!(!sp.is_empty());
    }
    // ----- ajuste de línea (story 58) -----
    fn wrapped(t: &str, cols: usize) -> EditState {
        let mut s = st(t);
        s.sync_wrap(Some(cols));
        s
    }

    #[test]
    fn filas_visuales_y_cursor() {
        // "uno dos tres cuatro" a 8 columnas: "uno dos ", "tres ", "cuatro"; luego una línea corta
        let mut s = wrapped("uno dos tres cuatro\ncorta", 8);
        assert_eq!(s.wrap.as_ref().unwrap().rows(), 4);
        let rv = s.display_row(1).unwrap();
        assert_eq!(
            (rv.line, rv.first, rv.last, rv.text.as_str()),
            (0, false, false, "tres ")
        );
        assert_eq!(s.display_row(3).unwrap().text, "corta");
        s.set_cursor(0, false);
        s.vertical_visual(1, false); // misma celda 0 en la fila 1
        assert_eq!(s.cursor, 8);
        s.vertical_visual(1, false);
        assert_eq!(s.cursor, 13);
        s.vertical_visual(1, false);
        assert_eq!(s.cursor_line(), 1);
        s.vertical_visual(99, false);
        assert_eq!(
            s.cursor, 20,
            "no pasa de la última fila (celda 0 de \"corta\")"
        );
        // sin ajuste no se atiende (el llamador cae a `vertical`)
        s.sync_wrap(None);
        assert!(!s.vertical_visual(1, false));
    }

    #[test]
    fn inicio_y_fin_por_fila_visual() {
        let mut s = wrapped("uno dos tres cuatro", 8);
        s.set_cursor(10, false); // dentro de "tres "
        s.home_visual(false);
        assert_eq!(s.cursor, 8);
        s.end_visual(false);
        assert_eq!(s.cursor, 13, "fin de la fila = inicio de la siguiente...");
        assert_eq!(
            s.cursor_visual(),
            Some((1, 5)),
            "...pero se dibuja al final de la fila de arriba"
        );
        s.right(false, false);
        assert_eq!(s.cursor_visual().map(|v| v.0), Some(2));
        s.end_visual(false); // última fila: fin de la línea
        assert_eq!(s.cursor, 19);
        assert_eq!(s.cursor_visual(), Some((2, 6)));
        s.home_visual(true); // selecciona hasta el inicio de la fila
        assert_eq!(s.sel(), 13..19);
    }

    #[test]
    fn celda_deseada_al_subir_y_bajar_con_multibyte() {
        let mut s = wrapped("日本語日本語日本語\nabcdefghijkl", 6);
        // filas: "日本語", "日本語", "日本語", luego "abcdef", "ghijkl"
        assert_eq!(s.wrap.as_ref().unwrap().rows(), 5);
        s.set_cursor(2, false); // tras "日本": celda 4
        s.vertical_visual(1, false);
        assert_eq!(s.cursor, 5, "misma celda 4 en la fila siguiente");
        s.vertical_visual(2, false);
        assert_eq!(s.cursor_line(), 1);
        assert_eq!(s.line_col(s.cursor).1, 4, "celda 4 sobre ASCII = columna 4");
        s.vertical_visual(-2, false);
        assert_eq!(
            s.cursor, 5,
            "de vuelta a la celda 4 de la fila 2 (sin saltarse caracteres)"
        );
    }

    #[test]
    fn el_ajuste_sigue_a_la_edicion_sin_reconstruir() {
        let mut s = wrapped("a b c d e f g h i j k l m n o p\nfin", 8);
        let rows = s.wrap.as_ref().unwrap().rows();
        s.set_cursor(0, false);
        s.insert("x").unwrap();
        s.sync_wrap(Some(8));
        let fresh = wrapped(&s.doc.slice(0..s.doc.len_chars()), 8);
        assert_eq!(s.wrap, fresh.wrap);
        // enter parte una línea: cambia el número de líneas y se reconstruye
        s.set_cursor(4, false);
        s.insert("\n").unwrap();
        s.sync_wrap(Some(8));
        assert_eq!(s.wrap, wrapped(&s.doc.slice(0..s.doc.len_chars()), 8).wrap);
        assert!(s.wrap.as_ref().unwrap().rows() >= rows - 1);
        // deshacer
        assert!(s.undo());
        s.sync_wrap(Some(8));
        assert_eq!(s.wrap, wrapped(&s.doc.slice(0..s.doc.len_chars()), 8).wrap);
        // cambiar el ancho reconstruye
        s.sync_wrap(Some(20));
        assert_eq!(s.wrap.as_ref().unwrap().cols(), 20);
    }

    /// Story 92 (FR-74 AC4): Enter y pegado multilínea en 50 000 líneas con ajuste no reconstruyen el `WrapMap` entero.
    #[test]
    fn enter_y_pegado_no_reconstruyen_el_mapa_de_50000_lineas() {
        let texto: String = (0..50_000)
            .map(|i| {
                if i % 7 == 0 {
                    format!("l{i} a b c d e f g h i j k l m n o p\n")
                } else {
                    format!("l{i}\n")
                }
            })
            .collect();
        let mut s = wrapped(&texto, 8);
        assert_eq!(s.wrap_full_rebuilds, 0);
        for (pos, ins) in [
            (30_000usize * 4, "\n"),
            (25_000 * 4, "uno\ndos tres cuatro cinco seis\n\nsiete"),
        ] {
            s.set_cursor(pos, false);
            s.insert(ins).unwrap();
            s.sync_wrap(Some(8));
            assert_eq!(s.wrap, wrapped(&s.doc.slice(0..s.doc.len_chars()), 8).wrap);
        }
        // deshacer (quita líneas) y rehacer (las devuelve)
        assert!(s.undo());
        s.sync_wrap(Some(8));
        assert!(s.redo());
        s.sync_wrap(Some(8));
        assert_eq!(s.wrap, wrapped(&s.doc.slice(0..s.doc.len_chars()), 8).wrap);
        assert_eq!(s.wrap_full_rebuilds, 0, "sin reconstrucciones completas");
    }

    /// QA 58 (punto 3): edición aleatoria (insertar con saltos y multibyte, Retroceso/Supr cruzando cortes, deshacer/rehacer)
    /// sobre filas ajustadas: el texto coincide con un modelo `String` (lo que Ctrl+S escribe) y el mapa incremental con uno nuevo.
    #[test]
    fn fuzz_edicion_sobre_filas_ajustadas() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut rnd = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let frags = [
            "x",
            "palabra larga de prueba ",
            "\n",
            "日本語",
            "a\nb\nc",
            "  ",
            "é ñ",
            "una linea sin espacios ni cortes.....................",
        ];
        for cols in [5usize, 8, 13] {
            let mut s = wrapped(
                "uno dos tres cuatro cinco\n\nseis siete ocho nueve diez once\nfin",
                cols,
            );
            let mut model: Vec<char> = s.doc.slice(0..s.doc.len_chars()).chars().collect();
            let mut hist: Vec<Vec<char>> = vec![model.clone()];
            let mut pos = 0usize;
            for step in 0..400 {
                let len = model.len();
                s.set_cursor(rnd(len + 1), false);
                match rnd(5) {
                    0 | 1 => {
                        let f = frags[rnd(frags.len())];
                        let a = s.cursor;
                        let b = if rnd(4) == 0 {
                            (a + rnd(6)).min(len)
                        } else {
                            a
                        };
                        s.set_cursor(a, false);
                        s.set_cursor(b, true);
                        let (lo, hi) = (a.min(b), a.max(b));
                        s.insert(f).unwrap();
                        model.splice(lo..hi, f.chars());
                        hist.truncate(pos + 1);
                        hist.push(model.clone());
                        pos += 1;
                    }
                    2 => {
                        let c = s.cursor;
                        s.backspace(false).unwrap();
                        if c > 0 {
                            model.remove(c - 1);
                            hist.truncate(pos + 1);
                            hist.push(model.clone());
                            pos += 1;
                        }
                    }
                    3 => {
                        let c = s.cursor;
                        s.delete(false).unwrap();
                        if c < len {
                            model.remove(c);
                            hist.truncate(pos + 1);
                            hist.push(model.clone());
                            pos += 1;
                        }
                    }
                    _ => {
                        if rnd(2) == 0 {
                            if s.undo() {
                                pos -= 1;
                                model = hist[pos].clone();
                            }
                        } else if s.redo() {
                            pos += 1;
                            model = hist[pos].clone();
                        }
                    }
                }
                s.sync_wrap(Some(cols));
                let text = s.doc.slice(0..s.doc.len_chars());
                assert_eq!(
                    text,
                    model.iter().collect::<String>(),
                    "texto (cols {cols}, paso {step})"
                );
                assert_eq!(
                    s.wrap,
                    wrapped(&text, cols).wrap,
                    "mapa (cols {cols}, paso {step})"
                );
            }
        }
    }

    /// QA 92 (riesgo 1): equivalencia «splice incremental == reconstrucción completa» con varias ediciones entre
    /// sincronizaciones, cambios de ancho entre ediciones, archivo vacío, última línea sin salto, CJK/emoji y tabuladores,
    /// selecciones que cruzan líneas ajustadas, pegados multilínea y deshacer/rehacer de bloques.
    #[test]
    fn qa92_fuzz_splice_equivale_a_reconstruir() {
        let frags = [
            "x",
            "\n",
            "\n\n",
            "\t",
            "a\tb ",
            "日本語日本語日本語",
            "😀😀 😀",
            "a\nb\nc",
            "\r\n",
            "  ",
            "palabra larga de prueba ",
            "linea sin cortes.....................................",
            "uno\ndos tres cuatro\ncinco\n",
        ];
        let inicios = [
            "",
            "\n",
            "sin salto final largo largo largo",
            "uno dos tres cuatro cinco\n\nseis siete ocho nueve diez once\nfin\n",
            "日本語日本語日本語日本語\n😀😀😀😀😀😀\n\tx\ty\tz\tw\n",
        ];
        for (ini_i, ini) in inicios.iter().enumerate() {
            for seed0 in 1..=10u64 {
                let mut seed = 0x9e37_79b9_7f4a_7c15u64
                    ^ seed0.wrapping_mul(0x1234_5678_9abc_def1)
                    ^ ini_i as u64;
                let mut rnd = |n: usize| {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    (seed % n as u64) as usize
                };
                let mut cols = [4usize, 7, 12][rnd(3)];
                let mut s = wrapped(ini, cols);
                for step in 0..300 {
                    let lote = 1 + rnd(3);
                    let prev = s.doc.slice(0..s.doc.len_chars());
                    let mut ops: Vec<String> = vec![];
                    for _ in 0..lote {
                        let len = s.doc.len_chars();
                        let a = rnd(len + 1);
                        let b = if rnd(3) == 0 {
                            (a + rnd(40)).min(len)
                        } else {
                            a
                        };
                        s.set_cursor(a, false);
                        s.set_cursor(b, true);
                        ops.push(format!("sel {a}..{b} cur {}", s.cursor));
                        match rnd(7) {
                            0..=2 => {
                                let f = frags[rnd(frags.len())];
                                ops.push(format!("ins {f:?}"));
                                let _ = s.insert(f);
                            }
                            3 => {
                                ops.push("bs".into());
                                let _ = s.backspace(false);
                            }
                            4 => {
                                ops.push("del".into());
                                let _ = s.delete(false);
                            }
                            5 => {
                                ops.push("undo".into());
                                let _ = s.undo();
                            }
                            _ => {
                                ops.push("redo".into());
                                let _ = s.redo();
                            }
                        }
                    }
                    if rnd(8) == 0 {
                        cols = [4usize, 7, 12][rnd(3)];
                    }
                    s.sync_wrap(Some(cols));
                    let doc = &s.doc;
                    let reference =
                        WrapMap::new(cols, doc.len_lines(), &|i| doc.line_len(i), &|i| {
                            doc.line(i).unwrap_or_default()
                        });
                    assert_eq!(
                        s.wrap.as_ref(),
                        Some(&reference),
                        "mapa (inicio {ini_i}, semilla {seed0}, cols {cols}, paso {step}, previo {prev:?}, ops {ops:?}, texto {:?})",
                        s.doc.slice(0..s.doc.len_chars())
                    );
                }
            }
        }
    }

    #[test]
    fn fila_con_tabuladores_y_spans_recortados() {
        let (t, sp) = row_display("ab\tcd ef", &[(0..2, 1), (3..5, 2), (6..8, 3)], 3..8);
        assert_eq!(t, "cd ef");
        assert_eq!(sp, vec![(0..2, 2), (3..5, 3)]);
        // el tabulador al inicio de una fila continúa desde la columna 0 de la fila
        let (t, _) = row_display("abcd\tx", &[], 4..6);
        assert_eq!(t, "    x");
    }

    // ---- story 134: multicursor ----
    #[test]
    fn ctrl_d_tres_veces_escribir_y_un_solo_deshacer() {
        let mut s = st("foo x foo y foo z");
        assert!(!s.multi());
        s.set_cursor(1, false);
        assert!(s.select_next()); // palabra bajo el cursor
        assert!(!s.multi());
        assert!(s.select_next() && s.select_next());
        assert_eq!(s.extra.len(), 2);
        s.insert_all("bar").unwrap();
        assert_eq!(s.doc.text(), "bar x bar y bar z");
        // cada cursor queda colapsado al final de lo insertado (nota QA 131)
        assert!(!s.has_sel() && s.extra.iter().all(|x| x.is_empty()));
        let mut all: Vec<usize> = s.extra.iter().map(|x| x.head).collect();
        all.push(s.cursor);
        all.sort();
        assert_eq!(all, vec![3, 9, 15]);
        assert!(s.undo());
        assert_eq!(s.doc.text(), "foo x foo y foo z");
        assert!(!s.undo(), "un solo Ctrl+Z");
        assert!(!s.multi());
    }

    #[test]
    fn teclear_con_varios_cursores_se_agrupa_en_un_paso() {
        let mut s = st("foo x foo y foo z");
        s.set_cursor(1, false);
        assert!(s.select_next() && s.select_next() && s.select_next());
        // como el teclado: una pulsación por carácter
        for c in ["b", "a", "r"] {
            s.insert_typed(c).unwrap();
        }
        assert_eq!(s.doc.text(), "bar x bar y bar z");
        assert!(s.undo()); // revierte lo tecleado tras sustituir la selección (como con un cursor)
        assert_eq!(s.doc.text(), "b x b y b z");
        assert!(s.undo());
        assert_eq!(s.doc.text(), "foo x foo y foo z");
        assert!(!s.undo());
        assert!(s.redo() && s.redo());
        assert_eq!(s.doc.text(), "bar x bar y bar z");
        // pegar/teclear después de mover el cursor no se fusiona; un salto de línea corta el agrupado
        let mut s = st("a\nb");
        s.set_cursor(1, false);
        s.add_cursor_at(3);
        s.insert_typed("x").unwrap();
        s.insert_typed("\n\n").unwrap();
        s.insert_typed("y").unwrap();
        assert!(s.undo());
        assert_eq!(s.doc.text(), "ax\n\n\nbx\n\n");
        assert!(s.undo() && s.undo());
        assert_eq!(s.doc.text(), "a\nb");
    }

    #[test]
    fn copiar_con_varios_cursores_une_las_selecciones() {
        let mut s = st("foo x foo y foo z");
        s.set_cursor(1, false);
        assert!(s.select_next() && s.select_next());
        assert!(s.has_any_sel());
        assert_eq!(s.selected_texts(), "foo\nfoo");
        // sin selecciones no hay nada que copiar
        s.collapse_cursors();
        s.set_cursor(0, false);
        assert!(!s.has_any_sel());
    }

    #[test]
    fn ctrl_d_no_añade_una_aparicion_adyacente_y_da_la_vuelta() {
        let mut s = st("aa");
        s.set_cursor(0, false);
        s.set_cursor(1, true); // «a»
        assert!(
            !s.select_next(),
            "la segunda «a» es adyacente: se fusionaría (nota QA 131)"
        );
        assert!(!s.multi());
    }

    #[test]
    fn ctrl_clic_anade_cursores_y_pegar_escribe_en_todos() {
        let mut s = st("ab\ncd\nef");
        s.set_cursor(0, false);
        s.add_cursor_at(3);
        s.add_cursor_at(6);
        assert_eq!(s.extra.len(), 2);
        s.insert_all("X").unwrap();
        assert_eq!(s.doc.text(), "Xab\nXcd\nXef");
        // reparte una línea a cada cursor si coinciden
        s.insert_all("1\n2\n3").unwrap();
        assert_eq!(s.doc.text(), "X1ab\nX2cd\nX3ef");
        assert!(s.undo() && s.undo());
        assert_eq!(s.doc.text(), "ab\ncd\nef");
    }

    #[test]
    fn borrar_en_todos_y_retroceso_fusiona_solapes() {
        let mut s = st("abc\nabc\nabc");
        s.set_cursor(2, false);
        s.add_cursor_at(6);
        s.add_cursor_at(10);
        s.delete_all(false, false).unwrap();
        assert_eq!(s.doc.text(), "ac\nac\nac");
        s.delete_all(false, true).unwrap();
        assert_eq!(s.doc.text(), "a\na\na");
        // dos cursores en la misma palabra: borrar por palabras no solapa
        let mut s = st("hola mundo");
        s.set_cursor(3, false);
        s.add_cursor_at(8);
        s.delete_all(true, false).unwrap();
        assert_eq!(s.doc.text(), "a do");
    }

    #[test]
    fn columna_es_rectangular_y_esc_deja_uno() {
        let mut s = st("abcd\nefgh\nij\nklmn");
        s.begin_column(1); // línea 0, columna 1
        assert!(s.column_to(s.doc.line_to_char(3) + 3));
        assert_eq!(s.extra.len() + 1, 4);
        s.insert_all("").unwrap();
        assert_eq!(s.doc.text(), "ad\neh\ni\nkn");
        s.collapse_cursors();
        assert!(!s.multi());
    }

    #[test]
    fn movimiento_en_todos_y_fusion_de_coincidentes() {
        let mut s = st("ab\ncd");
        s.set_cursor(0, false);
        s.add_cursor_at(3);
        s.each_sel(|e| e.right(false, false));
        let mut v: Vec<usize> = s.extra.iter().map(|x| x.head).collect();
        v.push(s.cursor);
        v.sort();
        assert_eq!(v, vec![1, 4]);
        s.collapse_cursors();
        s.set_cursor(0, false);
        s.add_cursor_at(1);
        s.each_sel(|e| e.left(false, false)); // ambos acaban en 0
        assert!(!s.multi(), "cursores coincidentes se fusionan");
    }

    #[test]
    fn comando_asistido_con_varios_cursores_es_un_paso() {
        use agm_core::assist::{self, Lang};
        let mut s = st("a\nb\nc");
        s.set_cursor(0, false);
        s.add_cursor_at(2);
        s.add_cursor_at(4);
        let (sels, _) = s.assist_sels();
        let p = assist::toggle_comment(&s.doc, &sels, Some(Lang::Rust)).unwrap();
        s.apply_plan(&p).unwrap();
        assert_eq!(s.doc.text(), "// a\n// b\n// c");
        assert!(s.undo());
        assert_eq!(s.doc.text(), "a\nb\nc");
        assert!(!s.undo());
    }

    #[test]
    fn todas_las_apariciones_y_mil_cursores() {
        let body = "x ".repeat(1000);
        let mut s = st(&body);
        s.set_cursor(0, false);
        s.set_cursor(1, true);
        assert_eq!(s.select_all_occurrences(), 1000);
        assert_eq!(s.extra.len(), 999);
        s.insert_all("yy").unwrap();
        assert_eq!(s.doc.text(), "yy ".repeat(1000));
        assert_eq!(s.extra_in(0, 5).len(), 2);
        assert!(s.undo());
        assert_eq!(s.doc.text(), body);
    }
}
