//! Render de miniaturas del monitor. Solo lee la rejilla existente: no consume damage ni toca el PTY.
use super::rows::{build_row, rgb_h};
use super::{font_size, pad, paint::shape_run, TermView};
use agm_core::diag::LockOk;
use agm_core::term::appearance::{Highlight, PaintColors};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::vte::ansi::CursorShape;
use gpui::*;

#[derive(Clone, Copy, Debug, PartialEq)]
struct PreviewLayout {
    first_row: usize,
    first_col: usize,
    rows: usize,
    cols: usize,
    scale: f32,
}

/// Reduce hasta el 72 % y conserva el contexto anterior al cursor al recortar.
fn preview_layout(
    width: f32,
    height: f32,
    cw: f32,
    ch: f32,
    rows: usize,
    cols: usize,
    cursor: Option<(usize, usize)>,
) -> PreviewLayout {
    let aw = (width - 2. * pad()).max(0.);
    let ah = (height - 2. * pad()).max(0.);
    let scale = (aw / (cols.max(1) as f32 * cw))
        .min(ah / (rows.max(1) as f32 * ch))
        .clamp(0.72, 1.);
    let cw = cw * scale;
    let ch = ch * scale;
    let visible_rows = (ah / ch).floor() as usize;
    let visible_cols = (aw / cw).floor() as usize;
    let count = rows.min(visible_rows);
    let col_count = cols.min(visible_cols);
    let (row, col) = cursor.unwrap_or_default();
    let first_row = (row + 1).saturating_sub(count).min(rows - count);
    let first_col = (col + 1).saturating_sub(col_count).min(cols - col_count);
    PreviewLayout {
        first_row,
        first_col,
        rows: count,
        cols: col_count,
        scale,
    }
}

impl TermView {
    pub(crate) fn monitor_preview(&self) -> AnyElement {
        let slot = self.slot.clone();
        let font = font(crate::fonts::terminal_family());
        canvas(
            |bounds, _, _| bounds,
            move |bounds, _, window, cx| {
                // Una pestaña oculta puede no tener medidas o conservar las de otro nivel de zoom.
                let (cw, ch) = super::paint::measure(window, &font);
                let slot_guard = slot.lock_ok();
                let Some(session) = slot_guard.as_ref() else {
                    return;
                };
                let ts = session.term.lock_ok();
                let term = &ts.term;
                let nrows = term.screen_lines();
                let ncols = term.columns();
                let cp = term.grid().cursor.point;
                let offset = 0; // La miniatura siempre sigue la pantalla viva, aunque el original esté en scrollback.
                let cursor_row = cp.line.0.max(0) as usize;
                let cursor = (term.mode().contains(TermMode::SHOW_CURSOR)
                    && term.cursor_style().shape != CursorShape::Hidden)
                    .then_some((cursor_row, cp.column.0));
                let layout = preview_layout(
                    f32::from(bounds.size.width),
                    f32::from(bounds.size.height),
                    cw,
                    ch,
                    nrows,
                    ncols,
                    cursor,
                );
                let cw = cw * layout.scale;
                let ch = ch * layout.scale;
                let origin = bounds.origin + point(px(pad()), px(pad()));
                let fsize = px(font_size() * layout.scale);
                let (rows_data, canvas_bg, cursor_data) = {
                    let mut colors = PaintColors::new(agm_theme::active(), term.colors(), false);
                    let mut rows_data = Vec::with_capacity(layout.rows);
                    for visible_row in 0..layout.rows {
                        let row = layout.first_row + visible_row;
                        let mut data = build_row(
                            term,
                            row,
                            offset,
                            layout.first_col + layout.cols,
                            None,
                            &[],
                            &mut colors,
                        );
                        let end_col = layout.first_col + layout.cols;
                        data.runs
                            .retain(|run| run.col < end_col && run.end_col > layout.first_col);
                        data.bgs = data
                            .bgs
                            .into_iter()
                            .filter_map(|(start, end, color)| {
                                let start = start.max(layout.first_col);
                                let end = end.min(end_col);
                                (start < end).then_some((start, end, color))
                            })
                            .collect();
                        rows_data.push(data);
                    }
                    let cursor_data = cursor.and_then(|(row, col)| {
                        if row < layout.first_row
                            || row >= layout.first_row + layout.rows
                            || col < layout.first_col
                            || col >= layout.first_col + layout.cols
                        {
                            return None;
                        }
                        let cell = &term.grid()[Line(cp.line.0)][Column(col)];
                        let (_, bg) = colors.cell(cell, Highlight::None);
                        let (fg, _) = colors.cursor_colors(bg);
                        Some((row - layout.first_row, col - layout.first_col, fg))
                    });
                    (rows_data, rgb_h(colors.background()), cursor_data)
                };
                drop(ts);
                drop(slot_guard);
                window.paint_quad(fill(bounds, canvas_bg));
                for (visible_row, data) in rows_data.into_iter().enumerate() {
                    for (c0, c1, color) in data.bgs {
                        let rect = Bounds::new(
                            point(
                                origin.x + px(c0.saturating_sub(layout.first_col) as f32 * cw),
                                origin.y + px(visible_row as f32 * ch),
                            ),
                            size(px((c1 - c0) as f32 * cw), px(ch)),
                        );
                        window.paint_quad(fill(rect, color));
                    }
                    for run in data.runs {
                        let line = shape_run(window.text_system(), &font, fsize, cw, &run);
                        let pos = point(
                            origin.x
                                + px((run.col as isize - layout.first_col as isize) as f32 * cw),
                            origin.y + px(visible_row as f32 * ch),
                        );
                        let _ = line.paint(pos, px(ch), TextAlign::Left, None, window, cx);
                    }
                }

                // Igual que en una terminal sin foco, el cursor es un contorno.
                if let Some((row, col, cursor)) = cursor_data {
                    let rect = Bounds::new(
                        point(
                            origin.x + px(col as f32 * cw),
                            origin.y + px(row as f32 * ch),
                        ),
                        size(px(cw), px(ch)),
                    );
                    window.paint_quad(outline(rect, rgb_h(cursor), BorderStyle::Solid));
                }
            },
        )
        .size_full()
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{build_row, preview_layout, PaintColors};

    #[test]
    fn preview_crops_to_the_available_area_at_the_legibility_floor() {
        let layout = preview_layout(42.0, 42.0, 8.0, 16.0, 5, 20, None);
        assert_eq!(layout.first_row, 0);
        assert_eq!(layout.rows, 2);
        assert_eq!(layout.cols, 5);
    }

    #[test]
    fn preview_keeps_all_rows_when_the_cell_fits() {
        let layout = preview_layout(100.0, 100.0, 8.0, 16.0, 4, 10, None);
        assert_eq!(layout.first_row, 0);
        assert_eq!(layout.rows, 4);
        assert_eq!(layout.cols, 10);
    }

    #[test]
    fn preview_keeps_cursor_inside_vertical_and_horizontal_crop() {
        let layout = preview_layout(42.0, 42.0, 8.0, 16.0, 5, 20, Some((1, 18)));
        assert_eq!(layout.first_row, 0);
        assert_eq!(layout.first_col, 14);
        assert!(layout.first_col <= 18 && 18 < layout.first_col + layout.cols);
    }

    #[test]
    fn preview_reads_live_cells_with_original_scrolled_back() {
        use agm_core::term::{Listener, TermState};

        let mut state = TermState::new(12, 2, Listener::default());
        use alacritty_terminal::grid::Scroll;
        state.advance(b"before\r\nbefore\r\nagent-live\r\n");
        state.term.scroll_display(Scroll::Top);
        let offset = state.term.grid().display_offset();
        assert!(offset > 0);
        let mut colors = PaintColors::new(agm_theme::active(), state.term.colors(), false);
        let row = build_row(&state.term, 0, 0, 12, None, &[], &mut colors);
        let text = row.runs.into_iter().map(|run| run.text).collect::<String>();

        assert!(text.starts_with("agent-live"));
        assert_eq!(state.term.grid().display_offset(), offset);
    }
}
