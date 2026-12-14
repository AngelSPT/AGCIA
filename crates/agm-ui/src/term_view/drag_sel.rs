//! Búfer de selección con scroll durante el arrastre (`DragScrollBuf`).
//!
//! Con tmux, `alacritty_terminal` tiene `scrolling_history = 0` (story 91), por lo que solo retiene las filas
//! visibles. Al mantener el clic izquierdo y hacer scroll (rueda o arrastre fuera de los bordes superior/inferior),
//! `DragScrollBuf` detecta el desplazamiento exacto comparando las filas visibles contra la instantánea previa
//! (ignorando la fila 0 por la insignia `[x/y]` de copy-mode de tmux), acumula las filas reveladas y permite copiar
//! el texto completo sin cortes.
use agm_core::term::Listener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point as GridPoint, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Term, SEMANTIC_ESCAPE_CHARS};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ColSlot {
    /// Rango de bytes `(start, end)` dentro de `CapturedRow::text`.
    Char(u32, u32),
    /// Espaciador de carácter de doble ancho (`WIDE_CHAR_SPACER` / `LEADING_WIDE_CHAR_SPACER`).
    Spacer,
    /// Celda vacía tras el último carácter no blanco de una fila no envuelta.
    Empty,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CapturedRow {
    pub(super) text: String,
    pub(super) wrapped: bool,
    slots: Vec<ColSlot>,
}

impl CapturedRow {
    #[cfg(test)]
    pub(super) fn new(text: impl Into<String>, wrapped: bool) -> Self {
        let mut text = text.into();
        if !wrapped {
            while text.ends_with(' ') {
                text.pop();
            }
        }
        let mut slots = Vec::with_capacity(text.chars().count());
        for (idx, ch) in text.char_indices() {
            slots.push(ColSlot::Char(idx as u32, (idx + ch.len_utf8()) as u32));
        }
        Self {
            text,
            wrapped,
            slots,
        }
    }

    pub(super) fn from_term_row(term: &Term<Listener>, r: usize, off: i32, ncols: usize) -> Self {
        let line = &term.grid()[Line(r as i32 - off)];
        let wrapped = ncols > 0 && line[Column(ncols - 1)].flags.contains(Flags::WRAPLINE);
        let mut text = String::with_capacity(ncols);
        let mut slots = Vec::with_capacity(ncols);
        for col in 0..ncols {
            let cell = &line[Column(col)];
            let fl = cell.flags;
            if fl.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                slots.push(ColSlot::Spacer);
                continue;
            }
            let start = text.len() as u32;
            let ch = if cell.c == '\0' { ' ' } else { cell.c };
            text.push(ch);
            if let Some(z) = cell.zerowidth() {
                text.extend(z.iter());
            }
            let end = text.len() as u32;
            slots.push(ColSlot::Char(start, end));
        }
        if !wrapped {
            while text.ends_with(' ') {
                text.pop();
            }
            let trimmed = text.len() as u32;
            for s in &mut slots {
                if let ColSlot::Char(start, _) = *s {
                    if start >= trimmed {
                        *s = ColSlot::Empty;
                    }
                }
            }
        }
        Self {
            text,
            wrapped,
            slots,
        }
    }

    fn cmp_text(&self) -> &str {
        self.text.trim_end_matches(' ')
    }

    fn char_at(&self, col: usize) -> Option<char> {
        match self.slots.get(col).copied().unwrap_or(ColSlot::Empty) {
            ColSlot::Char(s, _) => self.text[s as usize..].chars().next(),
            ColSlot::Spacer => None,
            ColSlot::Empty => Some(' '),
        }
    }

    fn is_spacer(&self, col: usize) -> bool {
        matches!(self.slots.get(col), Some(ColSlot::Spacer))
    }

    fn append_slice(&self, mut c0: usize, c1: usize, out: &mut String) {
        if c0 > c1 || self.slots.is_empty() {
            return;
        }
        if self.is_spacer(c0) && c0 > 0 {
            c0 -= 1;
        }
        let c1 = c1.min(self.slots.len() - 1);
        let mut byte_start: Option<u32> = None;
        let mut byte_end: Option<u32> = None;
        for col in c0..=c1 {
            if let Some(ColSlot::Char(s, e)) = self.slots.get(col).copied() {
                if byte_start.is_none() {
                    byte_start = Some(s);
                }
                byte_end = Some(e);
            }
        }
        if let (Some(s), Some(e)) = (byte_start, byte_end) {
            out.push_str(&self.text[s as usize..e as usize]);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct DragPoint {
    pub(super) row: usize,
    pub(super) col: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DragAnchor {
    row: usize,
    col: usize,
    side: Side,
}

impl Default for DragAnchor {
    fn default() -> Self {
        Self {
            row: 0,
            col: 0,
            side: Side::Left,
        }
    }
}

pub(super) struct DragScrollBuf {
    pub(super) active: bool,
    dragging: bool,
    ty: SelectionType,
    cols: usize,
    visible_rows: usize,
    viewport_top: usize,
    rows: VecDeque<CapturedRow>,
    prev_visible: Vec<CapturedRow>,
    anchor: DragAnchor,
    end: DragAnchor,
    cursor: (usize, usize, Side),
    last_hint_dir: i8,
    semantic_escape_chars: String,
}

impl Default for DragScrollBuf {
    fn default() -> Self {
        Self {
            active: false,
            dragging: false,
            ty: SelectionType::Simple,
            cols: 0,
            visible_rows: 0,
            viewport_top: 0,
            rows: VecDeque::new(),
            prev_visible: Vec::new(),
            anchor: DragAnchor::default(),
            end: DragAnchor::default(),
            cursor: (0, 0, Side::Left),
            last_hint_dir: 0,
            semantic_escape_chars: SEMANTIC_ESCAPE_CHARS.to_owned(),
        }
    }
}

impl DragScrollBuf {
    pub(super) fn clear(&mut self) -> bool {
        let had = self.active || self.dragging || !self.rows.is_empty();
        self.active = false;
        self.dragging = false;
        self.viewport_top = 0;
        self.rows.clear();
        self.prev_visible.clear();
        self.last_hint_dir = 0;
        had
    }

    pub(super) fn start(
        &mut self,
        visible: Vec<CapturedRow>,
        cols: usize,
        ty: SelectionType,
        row: usize,
        col: usize,
        side: Side,
        semantic_escape_chars: &str,
    ) {
        self.visible_rows = visible.len();
        self.cols = cols;
        self.ty = ty;
        self.viewport_top = 0;
        self.prev_visible = visible.clone();
        self.rows = VecDeque::from(visible);
        let row = row.min(self.visible_rows.saturating_sub(1));
        let col = col.min(self.cols.saturating_sub(1));
        let pt = DragAnchor { row, col, side };
        self.anchor = pt;
        self.end = pt;
        self.cursor = (row, col, side);
        self.active = false;
        self.dragging = true;
        self.last_hint_dir = 0;
        self.semantic_escape_chars = semantic_escape_chars.to_owned();
    }

    pub(super) fn start_from_term(
        &mut self,
        term: &Term<Listener>,
        ty: SelectionType,
        pt: GridPoint,
        side: Side,
    ) {
        let off = term.grid().display_offset() as i32;
        let nrows = term.screen_lines();
        let ncols = term.columns();
        let visible = (0..nrows)
            .map(|r| CapturedRow::from_term_row(term, r, off, ncols))
            .collect();
        let row = (pt.line.0 + off).max(0) as usize;
        self.start(
            visible,
            ncols,
            ty,
            row,
            pt.column.0,
            side,
            term.semantic_escape_chars(),
        );
    }

    pub(super) fn on_scroll_hint(&mut self, lines: i32) {
        if !self.dragging || lines == 0 {
            return;
        }
        self.active = true;
        self.last_hint_dir = if lines > 0 { 1 } else { -1 };
    }

    pub(super) fn update_cursor(&mut self, vis_row: usize, vis_col: usize, side: Side) {
        if !self.dragging {
            return;
        }
        let vis_row = vis_row.min(self.visible_rows.saturating_sub(1));
        let vis_col = vis_col.min(self.cols.saturating_sub(1));
        self.cursor = (vis_row, vis_col, side);
        self.end = DragAnchor {
            row: self.viewport_top + vis_row,
            col: vis_col,
            side,
        };
    }

    pub(super) fn should_sync(&self) -> bool {
        self.dragging && self.active
    }

    pub(super) fn finish(&mut self) {
        self.dragging = false;
    }

    pub(super) fn sync_grid(&mut self, curr: &[CapturedRow]) {
        if !self.dragging || !self.active || curr.is_empty() {
            return;
        }
        let n = curr.len();
        if n != self.visible_rows || self.prev_visible.len() != n {
            // Un cambio de tamaño reajusta el grid: resincronizamos sin inventar desplazamiento.
            self.visible_rows = n;
            while self.rows.len() < self.viewport_top + n {
                let idx = self.rows.len().saturating_sub(self.viewport_top);
                self.rows.push_back(curr[idx.min(n - 1)].clone());
            }
            for (r, row) in curr.iter().enumerate() {
                if self.viewport_top + r < self.rows.len() {
                    self.rows[self.viewport_top + r] = row.clone();
                }
            }
            self.prev_visible = curr.to_vec();
            let (cr, cc, cs) = self.cursor;
            let cr = cr.min(n.saturating_sub(1));
            self.end = DragAnchor {
                row: self.viewport_top + cr,
                col: cc.min(self.cols.saturating_sub(1)),
                side: cs,
            };
            return;
        }

        let delta = detect_delta(&self.prev_visible, curr, self.last_hint_dir);
        let interior_ok = delta != 0
            || (1..n)
                .filter(|&r| self.prev_visible[r].cmp_text() == curr[r].cmp_text())
                .count()
                * 2
                >= n.saturating_sub(1);
        if delta > 0 {
            let d = delta as usize;
            if d > self.viewport_top {
                let need_front = d - self.viewport_top;
                for i in (0..need_front).rev() {
                    self.rows.push_front(curr[i].clone());
                }
                self.viewport_top = 0;
                self.anchor.row += need_front;
            } else {
                self.viewport_top -= d;
            }
        } else if delta < 0 {
            let d = (-delta) as usize;
            let new_top = self.viewport_top + d;
            let avail_after = self.rows.len().saturating_sub(self.viewport_top + n);
            if d > avail_after {
                let need_back = d - avail_after;
                let start_idx = n.saturating_sub(need_back);
                for r in &curr[start_idx..n] {
                    self.rows.push_back(r.clone());
                }
            }
            self.viewport_top = new_top;
        }

        // Refresca las filas interiores 1..n para que cualquier fila que antes estuvo en fila 0
        // recupere su texto real sin la insignia `[x/y]` de tmux.
        if interior_ok {
            for (r, row) in curr.iter().enumerate().skip(1) {
                if self.viewport_top + r < self.rows.len() {
                    self.rows[self.viewport_top + r] = row.clone();
                }
            }
        }

        self.prev_visible = curr.to_vec();
        let (cr, cc, cs) = self.cursor;
        let cr = cr.min(n.saturating_sub(1));
        self.end = DragAnchor {
            row: self.viewport_top + cr,
            col: cc.min(self.cols.saturating_sub(1)),
            side: cs,
        };
    }

    pub(super) fn is_empty(&self) -> bool {
        self.resolved_range().is_none()
    }

    fn resolved_range(&self) -> Option<(DragPoint, DragPoint)> {
        if self.rows.is_empty() || self.cols == 0 {
            return None;
        }
        let max_row = self.rows.len() - 1;
        let max_col = self.cols - 1;
        let mut a = DragAnchor {
            row: self.anchor.row.min(max_row),
            col: self.anchor.col.min(max_col),
            side: self.anchor.side,
        };
        let mut b = DragAnchor {
            row: self.end.row.min(max_row),
            col: self.end.col.min(max_col),
            side: self.end.side,
        };
        if (a.row, a.col) > (b.row, b.col) {
            std::mem::swap(&mut a, &mut b);
        }
        match self.ty {
            SelectionType::Simple | SelectionType::Block => {
                if a == b
                    || (a.side == Side::Right
                        && b.side == Side::Left
                        && a.row == b.row
                        && a.col + 1 == b.col)
                {
                    return None;
                }
                let mut start = DragPoint {
                    row: a.row,
                    col: a.col,
                };
                let mut end = DragPoint {
                    row: b.row,
                    col: b.col,
                };
                if b.side == Side::Left && start != end {
                    if end.col == 0 {
                        if end.row == 0 {
                            return None;
                        }
                        end.row -= 1;
                        end.col = max_col;
                    } else {
                        end.col -= 1;
                    }
                }
                if a.side == Side::Right && start != end {
                    start.col += 1;
                    if start.col >= self.cols {
                        start.col = 0;
                        start.row += 1;
                    }
                }
                if start > end || end.row >= self.rows.len() {
                    return None;
                }
                Some((start, end))
            }
            SelectionType::Semantic => {
                let start = self.semantic_search_left(DragPoint {
                    row: a.row,
                    col: a.col,
                });
                let end = self.semantic_search_right(DragPoint {
                    row: b.row,
                    col: b.col,
                });
                if start > end {
                    return None;
                }
                Some((start, end))
            }
            SelectionType::Lines => {
                let start = self.line_search_left(a.row);
                let end = self.line_search_right(b.row);
                Some((start, end))
            }
        }
    }

    fn prev_point(&self, pt: DragPoint) -> Option<DragPoint> {
        if pt.col > 0 {
            Some(DragPoint {
                row: pt.row,
                col: pt.col - 1,
            })
        } else if pt.row > 0 && self.rows[pt.row - 1].wrapped {
            Some(DragPoint {
                row: pt.row - 1,
                col: self.cols - 1,
            })
        } else {
            None
        }
    }

    fn next_point(&self, pt: DragPoint) -> Option<DragPoint> {
        if pt.col + 1 < self.cols {
            Some(DragPoint {
                row: pt.row,
                col: pt.col + 1,
            })
        } else if self.rows[pt.row].wrapped && pt.row + 1 < self.rows.len() {
            Some(DragPoint {
                row: pt.row + 1,
                col: 0,
            })
        } else {
            None
        }
    }

    fn skip_spacer_forward(&self, mut pt: DragPoint) -> DragPoint {
        while self.rows[pt.row].is_spacer(pt.col) {
            let Some(next) = self.next_point(pt) else {
                break;
            };
            pt = next;
        }
        pt
    }

    fn semantic_search_left(&self, start: DragPoint) -> DragPoint {
        let mut pt = start;
        while let Some(prev) = self.prev_point(pt) {
            if !self.rows[prev.row].is_spacer(prev.col) {
                let ch = self.rows[prev.row].char_at(prev.col).unwrap_or(' ');
                if self.semantic_escape_chars.contains(ch) {
                    return self.skip_spacer_forward(pt);
                }
            }
            pt = prev;
        }
        self.skip_spacer_forward(pt)
    }

    fn semantic_search_right(&self, end: DragPoint) -> DragPoint {
        let mut cur = end;
        loop {
            if !self.rows[cur.row].is_spacer(cur.col) {
                let ch = self.rows[cur.row].char_at(cur.col).unwrap_or(' ');
                if self.semantic_escape_chars.contains(ch) {
                    return self.prev_point(cur).unwrap_or(cur);
                }
            }
            match self.next_point(cur) {
                Some(next) => cur = next,
                None => return cur,
            }
        }
    }

    fn line_search_left(&self, mut row: usize) -> DragPoint {
        while row > 0 && self.rows[row - 1].wrapped {
            row -= 1;
        }
        DragPoint { row, col: 0 }
    }

    fn line_search_right(&self, mut row: usize) -> DragPoint {
        while row + 1 < self.rows.len() && self.rows[row].wrapped {
            row += 1;
        }
        DragPoint {
            row,
            col: self.cols.saturating_sub(1),
        }
    }

    pub(super) fn selected_text(&self) -> Option<String> {
        let (start, end) = self.resolved_range()?;
        let mut out = String::new();
        for r in start.row..=end.row {
            let row = &self.rows[r];
            let c0 = if r == start.row { start.col } else { 0 };
            let c1 = if r == end.row {
                end.col
            } else {
                self.cols.saturating_sub(1)
            };
            if c0 <= c1 {
                row.append_slice(c0, c1, &mut out);
            }
            if c1 >= self.cols.saturating_sub(1) && !row.wrapped {
                out.push('\n');
            }
        }
        let out = if self.ty == SelectionType::Lines {
            if !out.ends_with('\n') {
                out.push('\n');
            }
            out
        } else {
            out.strip_suffix('\n').map(str::to_owned).unwrap_or(out)
        };
        (!out.is_empty()).then_some(out)
    }

    pub(super) fn visible_alacritty_selection(&self, off: i32) -> Option<Selection> {
        let (start, end) = self.resolved_range()?;
        if self.visible_rows == 0 || self.cols == 0 {
            return None;
        }
        let v_top = self.viewport_top;
        let v_bot = v_top + self.visible_rows;
        if end.row < v_top || start.row >= v_bot {
            return None;
        }
        let (sr, sc) = if start.row < v_top {
            (0, 0)
        } else {
            (start.row - v_top, start.col)
        };
        let (er, ec) = if end.row >= v_bot {
            (self.visible_rows - 1, self.cols - 1)
        } else {
            (end.row - v_top, end.col)
        };
        let p0 = GridPoint::new(Line(sr as i32 - off), Column(sc));
        let p1 = GridPoint::new(Line(er as i32 - off), Column(ec));
        let mut sel = Selection::new(SelectionType::Simple, p0, Side::Left);
        sel.update(p1, Side::Right);
        Some(sel)
    }
}

/// Detecta el desplazamiento `delta` (positivo = arriba / filas nuevas al frente; negativo = abajo)
/// emparejando el solapamiento entre `prev` y `curr` e **ignorando siempre la fila 0** en ambos lados
/// (en copy-mode de tmux la fila 0 lleva la insignia `[x/y]` arriba a la derecha).
pub(super) fn detect_delta(prev: &[CapturedRow], curr: &[CapturedRow], hint_dir: i8) -> isize {
    let n = prev.len();
    if n < 2 || curr.len() != n {
        return 0;
    }
    if (1..n).all(|r| prev[r].cmp_text() == curr[r].cmp_text()) {
        return 0;
    }
    let min_overlap = if n >= 8 {
        3
    } else if n >= 4 {
        2
    } else {
        1
    };
    let max_shift = n.saturating_sub(1 + min_overlap);
    for d in 1..=max_shift {
        let up_ok = (1..(n - d)).all(|r| prev[r].cmp_text() == curr[r + d].cmp_text());
        let down_ok = ((d + 1)..n).all(|r| prev[r].cmp_text() == curr[r - d].cmp_text());
        match (up_ok, down_ok) {
            (true, false) => return d as isize,
            (false, true) => return -(d as isize),
            (true, true) => {
                return if hint_dir < 0 {
                    -(d as isize)
                } else {
                    d as isize
                };
            }
            (false, false) => {}
        }
    }
    let count_up = |d: usize| -> usize {
        (1..(n - d))
            .filter(|&r| prev[r].cmp_text() == curr[r + d].cmp_text())
            .count()
    };
    let count_down = |d: usize| -> usize {
        ((d + 1)..n)
            .filter(|&r| prev[r].cmp_text() == curr[r - d].cmp_text())
            .count()
    };
    let mut best_delta: isize = 0;
    let mut best_score = (1..n)
        .filter(|&r| prev[r].cmp_text() == curr[r].cmp_text())
        .count();
    let mut best_abs: usize = 0;
    for d in 1..=max_shift {
        let overlap = n - 1 - d;
        let threshold = (overlap * 3).div_ceil(4).max(min_overlap);
        let u = count_up(d);
        let dn = count_down(d);
        if u >= threshold && (u > best_score || (u == best_score && d == best_abs && hint_dir > 0))
        {
            best_score = u;
            best_delta = d as isize;
            best_abs = d;
        }
        if dn >= threshold
            && (dn > best_score
                || (dn == best_score && (d < best_abs || (d == best_abs && hint_dir < 0))))
        {
            best_score = dn;
            best_delta = -(d as isize);
            best_abs = d;
        }
    }
    best_delta
}

/// Pasos de auto-scroll (`+1..=+3` arriba, `-1..=-3` abajo, `0` dentro de `top..=bottom`).
pub(super) fn autoscroll_steps(pos_y: f32, top: f32, bottom: f32, cell_h: f32) -> i32 {
    let ch = cell_h.max(1.0);
    if pos_y < top {
        ((top - pos_y) / ch).ceil().clamp(1.0, 3.0) as i32
    } else if pos_y > bottom {
        -(((pos_y - bottom) / ch).ceil().clamp(1.0, 3.0) as i32)
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agm_core::term::TermState;

    fn make_lines(count: usize, cols: usize, badge_at: Option<(usize, &str)>) -> Vec<CapturedRow> {
        (0..count)
            .map(|i| CapturedRow::new(format!("line {:03}", i), false))
            .collect::<Vec<_>>()
            .into_iter()
            .enumerate()
            .map(|(idx, r)| {
                if let Some((b_idx, badge)) = badge_at {
                    if idx == b_idx {
                        let pad = cols.saturating_sub(r.text.len() + badge.len());
                        return CapturedRow::new(
                            format!("{}{}{}", r.text, " ".repeat(pad), badge),
                            false,
                        );
                    }
                }
                r
            })
            .collect()
    }

    fn slice_with_badge(
        all: &[String],
        top: usize,
        nrows: usize,
        cols: usize,
        badge: Option<&str>,
    ) -> Vec<CapturedRow> {
        (0..nrows)
            .map(|r| {
                let text = &all[top + r];
                if r == 0 {
                    if let Some(b) = badge {
                        let pad = cols.saturating_sub(text.len() + b.len());
                        return CapturedRow::new(
                            format!("{}{}{}", text, " ".repeat(pad), b),
                            false,
                        );
                    }
                }
                CapturedRow::new(text.clone(), false)
            })
            .collect()
    }

    #[test]
    fn scroll_arriba_varios_pasos_y_copiar_completo_con_insignia_tmux() {
        let cols = 40;
        let nrows = 10;
        let all: Vec<String> = (0..30).map(|i| format!("linea numero {:02}", i)).collect();

        // Empezamos viendo líneas 20..30, ancla en fila visible 7 (linea 27, col 6)
        let mut buf = DragScrollBuf::default();
        let initial = slice_with_badge(&all, 20, nrows, cols, None);
        buf.start(
            initial,
            cols,
            SelectionType::Simple,
            7,
            6,
            Side::Left,
            SEMANTIC_ESCAPE_CHARS,
        );
        assert!(!buf.active);

        // Scroll arriba 4 pasos -> ahora vemos 16..26 con insignia [4/30] en fila 0
        buf.on_scroll_hint(4);
        buf.update_cursor(0, 0, Side::Left);
        buf.sync_grid(&slice_with_badge(&all, 16, nrows, cols, Some("[4/30]")));

        // Scroll arriba 6 pasos más -> ahora vemos 10..20 con insignia [10/30] en fila 0
        // (la antigua fila 0 "linea numero 16" con [4/30] pasa a fila 6 y debe limpiarse!)
        buf.on_scroll_hint(6);
        buf.update_cursor(1, 5, Side::Right); // col 5 de linea 11 ("linea")
        buf.sync_grid(&slice_with_badge(&all, 10, nrows, cols, Some("[10/30]")));

        // Scroll arriba 3 pasos más -> ahora vemos 7..17 con insignia [13/30] en fila 0
        buf.on_scroll_hint(3);
        buf.update_cursor(2, 0, Side::Left); // linea 9, col 0
        buf.sync_grid(&slice_with_badge(&all, 7, nrows, cols, Some("[13/30]")));

        buf.finish();
        let got = buf.selected_text().expect("debe haber selección");
        // Desde (linea 9, col 0) hasta (linea 27, col 5 porque Side::Left en col 6 excluye col 6)
        let mut expected = String::new();
        for line in &all[9..27] {
            expected.push_str(line);
            expected.push('\n');
        }
        expected.push_str(&all[27][..6]); // "linea "
        assert_eq!(got, expected);
        assert!(!got.contains("[4/30]"));
        assert!(!got.contains("[10/30]"));
    }

    #[test]
    fn scroll_abajo_varios_pasos_y_copiar_completo() {
        let cols = 40;
        let nrows = 10;
        let all: Vec<String> = (0..30).map(|i| format!("item-{:02}-abc", i)).collect();

        let mut buf = DragScrollBuf::default();
        buf.start(
            slice_with_badge(&all, 0, nrows, cols, Some("[30/30]")),
            cols,
            SelectionType::Simple,
            1,
            0,
            Side::Left,
            SEMANTIC_ESCAPE_CHARS,
        );

        // Scroll abajo 5 pasos -> vemos 5..15 con insignia [25/30]
        buf.on_scroll_hint(-5);
        buf.update_cursor(9, 10, Side::Right);
        buf.sync_grid(&slice_with_badge(&all, 5, nrows, cols, Some("[25/30]")));

        // Scroll abajo 5 pasos -> vemos 10..20 con insignia [20/30]
        buf.on_scroll_hint(-5);
        buf.update_cursor(8, 3, Side::Right); // col 3 de linea 18 ("item")
        buf.sync_grid(&slice_with_badge(&all, 10, nrows, cols, Some("[20/30]")));

        buf.finish();
        let got = buf.selected_text().unwrap();
        let mut expected = String::new();
        for line in &all[1..18] {
            expected.push_str(line);
            expected.push('\n');
        }
        expected.push_str(&all[18][..=3]);
        assert_eq!(got, expected);
    }

    #[test]
    fn scroll_arriba_y_luego_vuelta_abajo_conserva_ancla() {
        let cols = 40;
        let nrows = 12;
        let all: Vec<String> = (0..32).map(|i| format!("row {:02} payload", i)).collect();

        let mut buf = DragScrollBuf::default();
        // Inicio en ventana 8..20, ancla en fila 6 (row 14), col 4 ("4")
        buf.start(
            slice_with_badge(&all, 8, nrows, cols, None),
            cols,
            SelectionType::Simple,
            6,
            4,
            Side::Left,
            SEMANTIC_ESCAPE_CHARS,
        );

        // Subimos 6 líneas a ventana 2..14: ancla (row 14) queda fuera por abajo, resalta hasta el borde inferior
        buf.on_scroll_hint(6);
        buf.update_cursor(0, 0, Side::Left);
        buf.sync_grid(&slice_with_badge(&all, 2, nrows, cols, Some("[6/32]")));
        let vis_up = buf.visible_alacritty_selection(0).unwrap();
        let mut ts =
            TermState::with_history(cols as u16, nrows as u16, Listener::default(), Some(0));
        ts.term.selection = Some(vis_up);
        let r_up = ts
            .term
            .selection
            .as_ref()
            .unwrap()
            .to_range(&ts.term)
            .unwrap();
        assert_eq!(r_up.start, GridPoint::new(Line(0), Column(0)));
        assert_eq!(
            r_up.end,
            GridPoint::new(Line(nrows as i32 - 1), Column(cols - 1))
        );

        // Bajamos en dos pasos más allá del ancla hasta ventana 16..28 (solapamientos de 4 y 6 líneas)
        buf.on_scroll_hint(-8);
        buf.update_cursor(7, 5, Side::Right);
        buf.sync_grid(&slice_with_badge(&all, 10, nrows, cols, Some("[2/32]")));
        buf.on_scroll_hint(-6);
        buf.update_cursor(4, 5, Side::Right); // row 20, col 5
        buf.sync_grid(&slice_with_badge(&all, 16, nrows, cols, Some("[0/32]")));

        // Ancla estaba en row 14 (< 16), así que la selección visible empieza en borde superior (fila 0 col 0)
        let vis_down = buf.visible_alacritty_selection(0).unwrap();
        ts.term.selection = Some(vis_down);
        let r_down = ts
            .term
            .selection
            .as_ref()
            .unwrap()
            .to_range(&ts.term)
            .unwrap();
        assert_eq!(r_down.start, GridPoint::new(Line(0), Column(0)));
        assert_eq!(r_down.end, GridPoint::new(Line(4), Column(5)));

        // El texto copiado va exactamente desde row 14 col 4 hasta row 20 col 5
        let got = buf.selected_text().unwrap();
        let mut expected = String::from(&all[14][4..]);
        expected.push('\n');
        for line in &all[15..20] {
            expected.push_str(line);
            expected.push('\n');
        }
        expected.push_str(&all[20][..=5]);
        assert_eq!(got, expected);
    }

    #[test]
    fn lineas_envueltas_unidas_sin_salto_de_linea_falso() {
        let cols = 10;
        let all = [
            CapturedRow::new("0123456789", true),
            CapturedRow::new("abcdefghij", true),
            CapturedRow::new("klmno", false),
            CapturedRow::new("otra   ", false),
            CapturedRow::new("ultima", false),
            CapturedRow::new("extra1", false),
            CapturedRow::new("extra2", false),
        ];

        let mut buf = DragScrollBuf::default();
        buf.start(
            all[2..7].to_vec(),
            cols,
            SelectionType::Simple,
            2, // "ultima"
            5,
            Side::Right,
            SEMANTIC_ESCAPE_CHARS,
        );
        buf.on_scroll_hint(2);
        buf.update_cursor(0, 0, Side::Left);
        buf.sync_grid(&all[0..5]);

        let got = buf.selected_text().unwrap();
        assert_eq!(got, "0123456789abcdefghijklmno\notra\nultima");
    }

    #[test]
    fn seleccion_simple_palabra_y_linea_con_scroll() {
        let cols = 20;
        let all = [
            CapturedRow::new("primera_palabra dos", false),
            CapturedRow::new("tres cuatro", false),
            CapturedRow::new("cinco seis", false),
            CapturedRow::new("siete ocho", false),
            CapturedRow::new("nueve diez", false),
            CapturedRow::new("once doce", false),
            CapturedRow::new("trece catorce", false),
            CapturedRow::new("quince dieciseis", false),
        ];

        // 1. Selección de palabra (Semantic) con scroll arriba (6 filas visibles, scroll +2 -> 3 filas de solapamiento)
        let mut sem = DragScrollBuf::default();
        sem.start(
            all[2..8].to_vec(),
            cols,
            SelectionType::Semantic,
            1, // "siete ocho" -> col 7 ('c' en "ocho")
            7,
            Side::Left,
            SEMANTIC_ESCAPE_CHARS,
        );
        sem.on_scroll_hint(2);
        sem.update_cursor(0, 3, Side::Left); // "primera_palabra" -> col 3
        sem.sync_grid(&all[0..6]);
        assert_eq!(
            sem.selected_text().unwrap(),
            "primera_palabra dos\ntres cuatro\ncinco seis\nsiete ocho"
        );

        // Doble clic sin mover de palabra pero tras scroll (misma palabra)
        let mut sem_word = DragScrollBuf::default();
        sem_word.start(
            all[2..8].to_vec(),
            cols,
            SelectionType::Semantic,
            1, // row 3: "siete ocho"
            1, // en "siete"
            Side::Left,
            SEMANTIC_ESCAPE_CHARS,
        );
        sem_word.on_scroll_hint(2);
        sem_word.update_cursor(3, 3, Side::Right); // tras scroll +2, row 3 queda en fila visible 3 ("siete")
        sem_word.sync_grid(&all[0..6]);
        assert_eq!(sem_word.selected_text().unwrap(), "siete");

        // 2. Selección de línea (Lines) con scroll
        let mut lines = DragScrollBuf::default();
        lines.start(
            all[2..8].to_vec(),
            cols,
            SelectionType::Lines,
            1, // row 3: "siete ocho"
            3,
            Side::Left,
            SEMANTIC_ESCAPE_CHARS,
        );
        lines.on_scroll_hint(2);
        lines.update_cursor(1, 2, Side::Left); // row 1: "tres cuatro"
        lines.sync_grid(&all[0..6]);
        assert_eq!(
            lines.selected_text().unwrap(),
            "tres cuatro\ncinco seis\nsiete ocho\n"
        );
    }

    #[test]
    fn detect_delta_ignora_insignia_en_fila_0_sin_desplazamiento() {
        let prev = make_lines(10, 30, Some((0, "[0/50]")));
        let curr = make_lines(10, 30, Some((0, "[1/50]")));
        assert_eq!(detect_delta(&prev, &curr, 1), 0);
    }

    #[test]
    fn captura_desde_term_con_wrapline_y_caracter_ancho() {
        let mut ts = TermState::with_history(10, 4, Listener::default(), Some(0));
        ts.advance(b"0123456789abc\r\n");
        ts.advance("中x\r\nfin".as_bytes());
        let mut buf = DragScrollBuf::default();
        buf.start_from_term(
            &ts.term,
            SelectionType::Simple,
            GridPoint::new(Line(3), Column(2)),
            Side::Right,
        );
        buf.on_scroll_hint(1);
        // Simulamos que el scroll arriba movió las filas existentes hacia abajo 1 línea y reveló "header" arriba
        let mut shifted = vec![CapturedRow::new("header", false)];
        for r in 0..3 {
            shifted.push(CapturedRow::from_term_row(&ts.term, r, 0, 10));
        }
        buf.update_cursor(0, 0, Side::Left);
        buf.sync_grid(&shifted);
        assert_eq!(
            buf.selected_text().unwrap(),
            "header\n0123456789abc\n中x\nfin"
        );
    }

    #[test]
    fn autoscroll_steps_acotado_y_cero_dentro() {
        assert_eq!(autoscroll_steps(15.0, 10.0, 100.0, 18.0), 0);
        assert_eq!(autoscroll_steps(10.0, 10.0, 100.0, 18.0), 0);
        assert_eq!(autoscroll_steps(100.0, 10.0, 100.0, 18.0), 0);
        assert_eq!(autoscroll_steps(5.0, 10.0, 100.0, 18.0), 1);
        assert_eq!(autoscroll_steps(-20.0, 10.0, 100.0, 18.0), 2);
        assert_eq!(autoscroll_steps(-200.0, 10.0, 100.0, 18.0), 3);
        assert_eq!(autoscroll_steps(105.0, 10.0, 100.0, 18.0), -1);
        assert_eq!(autoscroll_steps(130.0, 10.0, 100.0, 18.0), -2);
        assert_eq!(autoscroll_steps(300.0, 10.0, 100.0, 18.0), -3);
    }
}
