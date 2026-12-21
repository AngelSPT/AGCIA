use agm_core::term::appearance::{Highlight, PaintColors};
use agm_core::term::{Listener, Rgb3};
use alacritty_terminal::index::{Column, Line, Point as GridPoint};
use alacritty_terminal::selection::SelectionRange;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::Term;
use gpui::*;

pub(super) struct Run {
    pub(super) col: usize,
    /// Columna (exclusiva) donde acaba el texto del tramo; se mantiene al añadir (P4: sin `chars().count()` por celda).
    pub(super) end_col: usize,
    pub(super) text: String,
    pub(super) fg: Hsla,
    pub(super) bold: bool,
    pub(super) italic: bool,
    pub(super) ul: bool,
    pub(super) strike: bool,
    pub(super) wide: bool,
}

/// Tramo ya formado (FR-73 P3): la línea de GPUI y su columna inicial.
pub(super) struct ShapedRun {
    pub(super) col: usize,
    pub(super) line: ShapedLine,
}

#[derive(Default)]
pub(super) struct RowData {
    pub(super) runs: Vec<Run>,
    /// `None` = hay que formar la fila; `Some` = reutilizable tal cual mientras no cambie `RowCache::shape_key`.
    pub(super) lines: Option<Vec<ShapedRun>>,
    /// (col inicial, col final exclusivo, color)
    pub(super) bgs: Vec<(usize, usize, Hsla)>,
}

/// Tramo resaltado de una coincidencia visible en la rejilla (story 160).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SearchHl {
    pub(super) row: usize,
    pub(super) c0: usize,
    pub(super) c1: usize,
    pub(super) current: bool,
}

#[derive(Default)]
pub(super) struct RowCache {
    pub(super) rows: Vec<RowData>,
    pub(super) offset: i32,
    pub(super) force_full: bool,
    /// filas reconstruidas en el último paint (diagnóstico/tests)
    pub(super) rebuilt_last: usize,
    /// selección con la que se construyeron las filas (si cambia, se reconstruye todo)
    pub(super) sel: Option<SelectionRange>,
    pub(super) focused_selection: bool,
    /// Coincidencias de búsqueda visibles con las que se construyeron las filas (story 160).
    pub(super) search_hl: Vec<SearchHl>,
    /// Con qué se formaron las líneas: si cambia, todas las filas se vuelven a formar (una vez).
    pub(super) shape_key: Option<ShapeKey>,
    /// Filas pedidas a `plan_shape` en total y en el último frame (tests/diagnóstico; NO es medición de rendimiento).
    pub(super) shape_requests: usize,
    pub(super) shaped_last: usize,
}

/// Todo lo que, además del contenido de la fila, cambia el resultado de dar forma al texto.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct ShapeKey {
    pub(super) font_px: u32,
    pub(super) cell_w: u32,
    pub(super) scale: u32,
    pub(super) theme_gen: u64,
    pub(super) family: &'static str,
}

impl ShapeKey {
    pub(super) fn new(font_px: f32, cell_w: f32, scale: f32, family: &'static str) -> Self {
        Self {
            font_px: font_px.to_bits(),
            cell_w: cell_w.to_bits(),
            scale: scale.to_bits(),
            theme_gen: agm_theme::generation(),
            family,
        }
    }
}

/// `true` si la clave de forma cambió respecto al último frame: `paint` reconstruye entonces TODAS las filas (tramos con
/// colores resueltos incluidos, no solo las líneas formadas; QA 89 D1, story 99 R76).
pub(super) fn key_invalidates(c: &RowCache, key: ShapeKey) -> bool {
    c.shape_key.is_some_and(|k| k != key)
}

/// Plan puro de FR-73 P3: qué filas hay que formar este frame. Si la clave cambió, descarta todas las líneas; devuelve las
/// filas sin línea formada (sucias por damage/force_full/selección/resize llegan con `lines: None`). Cuenta las peticiones.
pub(super) fn plan_shape(c: &mut RowCache, key: ShapeKey) -> Vec<usize> {
    if c.shape_key != Some(key) {
        c.shape_key = Some(key);
        for r in &mut c.rows {
            r.lines = None;
        }
    }
    let plan: Vec<usize> = c
        .rows
        .iter()
        .enumerate()
        .filter(|(_, r)| r.lines.is_none())
        .map(|(i, _)| i)
        .collect();
    c.shape_requests += plan.len();
    c.shaped_last = plan.len();
    plan
}

/// Forma las filas del plan con `shape` (en el pintado, `shape_line` de GPUI; en los tests, un doble).
pub(super) fn shape_rows(
    c: &mut RowCache,
    plan: &[usize],
    mut shape: impl FnMut(&Run) -> ShapedLine,
) {
    for &r in plan {
        let rd = &mut c.rows[r];
        let lines = rd
            .runs
            .iter()
            .map(|run| ShapedRun {
                col: run.col,
                line: shape(run),
            })
            .collect();
        rd.lines = Some(lines);
    }
}

pub(super) fn build_row(
    term: &Term<Listener>,
    r: usize,
    off: i32,
    ncols: usize,
    sel: Option<SelectionRange>,
    hls: &[SearchHl],
    colors: &mut PaintColors<'_>,
) -> RowData {
    let line = &term.grid()[Line(r as i32 - off)];
    let mut rd = RowData::default();
    for col in 0..ncols {
        let cell = &line[Column(col)];
        let fl = cell.flags;
        if fl.contains(Flags::WIDE_CHAR_SPACER) || fl.contains(Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        let highlight =
            if sel.is_some_and(|s| s.contains(GridPoint::new(Line(r as i32 - off), Column(col)))) {
                Highlight::Selection
            } else {
                hls.iter()
                    .filter(|h| h.row == r && col >= h.c0 && col < h.c1)
                    .fold(Highlight::None, |highlight, h| match highlight {
                        Highlight::CurrentMatch => highlight,
                        _ if h.current => Highlight::CurrentMatch,
                        _ => Highlight::Search,
                    })
            };
        let (fg, bg) = colors.cell(cell, highlight);
        let wide = fl.contains(Flags::WIDE_CHAR);
        if bg != colors.background() {
            let w = if wide { 2 } else { 1 };
            let bh = rgb_h(bg);
            match rd.bgs.last_mut() {
                Some(l) if l.1 == col && l.2 == bh => l.1 += w,
                _ => rd.bgs.push((col, col + w, bh)),
            }
        }
        let ch = if fl.contains(Flags::HIDDEN) {
            ' '
        } else {
            cell.c
        };
        if ch == ' ' || ch == '\0' {
            continue;
        }
        let fgh = rgb_h(fg);
        let bold = fl.contains(Flags::BOLD);
        let italic = fl.contains(Flags::ITALIC);
        let ul = fl.intersects(Flags::ALL_UNDERLINES);
        let strike = fl.contains(Flags::STRIKEOUT);
        let mut text = String::new();
        text.push(ch);
        if let Some(z) = cell.zerowidth() {
            text.extend(z.iter());
        }
        // QA 89 D2: tras una celda con combinantes el tramo se cierra (como antes de `end_col`): la forma de la línea
        // con `force_width` no garantiza que el combinante no avance una celda y desplazaría a las siguientes.
        let closed = cell.zerowidth().is_some();
        let can_join = !wide
            && rd.runs.last().is_some_and(|r| {
                !r.wide
                    && r.fg == fgh
                    && r.bold == bold
                    && r.italic == italic
                    && r.ul == ul
                    && r.strike == strike
                    && r.end_col == col
            });
        if can_join {
            let l = rd.runs.last_mut().unwrap();
            l.text.push_str(&text);
            l.end_col = if closed { usize::MAX } else { col + 1 };
        } else {
            rd.runs.push(Run {
                col,
                end_col: if closed {
                    usize::MAX
                } else {
                    col + if wide { 2 } else { 1 }
                },
                text,
                fg: fgh,
                bold,
                italic,
                ul,
                strike,
                wide,
            });
        }
    }
    rd
}

pub fn rgb_h(c: Rgb3) -> Hsla {
    rgb((c.0 as u32) << 16 | (c.1 as u32) << 8 | c.2 as u32).into()
}

#[cfg(test)]
mod tests {
    use super::{key_invalidates, plan_shape, shape_rows, RowCache, RowData, SearchHl, ShapeKey};
    use agm_core::term::Listener;
    use agm_core::term::TermState;
    use gpui::ShapedLine;

    fn grid(cols: u16, rows: u16, bytes: &[u8]) -> TermState {
        let mut ts = TermState::new(cols, rows, Listener::default());
        ts.advance(bytes);
        ts
    }

    fn build_row(
        term: &alacritty_terminal::term::Term<Listener>,
        row: usize,
        off: i32,
        cols: usize,
        sel: Option<alacritty_terminal::selection::SelectionRange>,
        hls: &[SearchHl],
    ) -> RowData {
        let mut colors = super::PaintColors::new(agm_theme::active(), term.colors(), true);
        super::build_row(term, row, off, cols, sel, hls, &mut colors)
    }

    fn row_texts(ts: &TermState, r: usize, ncols: usize) -> Vec<(usize, String)> {
        build_row(&ts.term, r, 0, ncols, None, &[])
            .runs
            .into_iter()
            .map(|r| (r.col, r.text))
            .collect()
    }

    fn key(font: f32) -> ShapeKey {
        ShapeKey::new(font, 8.0, 1.0, "Mono")
    }

    fn cache_con_filas(n: usize) -> RowCache {
        let mut c = RowCache::default();
        c.rows.resize_with(n, RowData::default);
        c
    }

    /// QA 89 / FR-73 AC1: dos frames seguidos sin filas sucias no vuelven a dar forma a nada; solo las sucias (lines None).
    #[test]
    fn filas_limpias_no_se_vuelven_a_formar() {
        let mut c = cache_con_filas(5);
        let p = plan_shape(&mut c, key(14.0));
        assert_eq!(p, vec![0, 1, 2, 3, 4]);
        shape_rows(&mut c, &p, |_| ShapedLine::default());
        // frame 2: nada sucio
        assert!(plan_shape(&mut c, key(14.0)).is_empty());
        assert_eq!(c.shaped_last, 0);
        // una fila sucia (reconstruida con lines None): solo esa
        c.rows[2] = RowData::default();
        assert_eq!(plan_shape(&mut c, key(14.0)), vec![2]);
        assert_eq!(c.shape_requests, 6);
    }

    /// R61: cada eje de la clave (fuente, ancho de celda, DPI, familia, tema) invalida todas las líneas, una vez.
    #[test]
    fn cada_eje_de_la_clave_invalida() {
        let base = key(14.0);
        let variantes = [
            ShapeKey::new(15.0, 8.0, 1.0, "Mono"),
            ShapeKey::new(14.0, 9.0, 1.0, "Mono"),
            ShapeKey::new(14.0, 8.0, 1.5, "Mono"),
            ShapeKey::new(14.0, 8.0, 1.0, "Otra"),
            ShapeKey {
                theme_gen: base.theme_gen ^ 1,
                ..base
            },
        ];
        for v in variantes {
            let mut c = cache_con_filas(3);
            assert!(!key_invalidates(&c, base), "sin clave previa no invalida");
            let p = plan_shape(&mut c, base);
            assert!(!key_invalidates(&c, base));
            assert!(
                key_invalidates(&c, v),
                "{v:?}: paint debe reconstruir los tramos"
            );
            shape_rows(&mut c, &p, |_| ShapedLine::default());
            assert!(plan_shape(&mut c, base).is_empty());
            assert_eq!(plan_shape(&mut c, v).len(), 3, "{v:?}");
            shape_rows(&mut c, &[0, 1, 2], |_| ShapedLine::default());
            assert!(plan_shape(&mut c, v).is_empty(), "solo una vez");
        }
    }

    /// QA 89 (2): las posiciones de los tramos coinciden con las columnas reales tras diacríticos, CJK y emoji: el tramo
    /// se cierra tras una celda con combinantes (igual que antes de `end_col`) y nada se desplaza.
    #[test]
    fn columnas_de_tramos_con_combinantes_y_anchos() {
        let ts = grid(20, 2, "e\u{301}xy".as_bytes());
        assert_eq!(
            row_texts(&ts, 0, 20),
            vec![(0, "e\u{301}".to_string()), (1, "xy".to_string())]
        );
        let ts = grid(20, 2, "a漢b".as_bytes());
        assert_eq!(
            row_texts(&ts, 0, 20),
            vec![
                (0, "a".to_string()),
                (1, "漢".to_string()),
                (3, "b".to_string())
            ]
        );
        let ts = grid(20, 2, "o\u{308}\u{301} z\u{300}w".as_bytes());
        assert_eq!(
            row_texts(&ts, 0, 20),
            vec![
                (0, "o\u{308}\u{301}".to_string()),
                (2, "z\u{300}".to_string()),
                (3, "w".to_string())
            ]
        );
        // emoji con VS16 (celda estrecha en alacritty): lo siguiente arranca en su columna exacta
        let ts = grid(20, 2, "x\u{2764}\u{fe0f}y".as_bytes());
        let r = row_texts(&ts, 0, 20);
        assert_eq!(r.last().unwrap(), &(2, "y".to_string()));
        // sin combinantes se sigue uniendo (un tramo)
        let ts = grid(20, 2, "abcdef".as_bytes());
        assert_eq!(row_texts(&ts, 0, 20), vec![(0, "abcdef".to_string())]);
    }

    /// FR-73 AC2: `build_row` con 500 columnas y 250 runs; el resultado es exacto (el tiempo es cosa del bench).
    #[test]
    fn build_row_500_runs() {
        let mut s = String::new();
        for i in 0..250 {
            s.push_str(&format!("\x1b[{}mab", 31 + i % 2));
        }
        let ts = grid(500, 1, s.as_bytes());
        let t = std::time::Instant::now();
        let rd = build_row(&ts.term, 0, 0, 500, None, &[]);
        assert_eq!(rd.runs.len(), 250);
        assert!(rd.runs.iter().all(|r| r.end_col - r.col == 2));
        assert!(t.elapsed().as_millis() < 50, "lineal, holgado para debug");
    }

    #[test]
    fn seleccion_tiene_prioridad_sobre_el_resalte_de_busqueda() {
        use super::rgb_h;
        let ts = grid(20, 2, b"hola mundo hola");
        let th = agm_theme::active();
        let hls = vec![
            SearchHl {
                row: 0,
                c0: 0,
                c1: 4,
                current: false,
            },
            SearchHl {
                row: 0,
                c0: 11,
                c1: 15,
                current: true,
            },
        ];
        let rd = build_row(&ts.term, 0, 0, 20, None, &hls);
        assert_eq!(
            rd.bgs,
            vec![
                (0, 4, rgb_h(agm_core::term::rgb3(th.terminal.selection))),
                (11, 15, rgb_h(agm_core::term::rgb3(th.accent.base))),
            ]
        );
        // La selección tiene prioridad sobre el resalte actual cuando se solapan.
        use alacritty_terminal::index::{Column, Line, Point};
        let sel = alacritty_terminal::selection::SelectionRange::new(
            Point::new(Line(0), Column(11)),
            Point::new(Line(0), Column(12)),
            false,
        );
        let rd_sel = build_row(&ts.term, 0, 0, 20, Some(sel), &hls);
        assert_eq!(
            rd_sel.bgs,
            vec![
                (0, 4, rgb_h(agm_core::term::rgb3(th.terminal.selection))),
                (11, 13, rgb_h(agm_core::term::rgb3(th.terminal.selection))),
                (13, 15, rgb_h(agm_core::term::rgb3(th.accent.base))),
            ]
        );
    }
}
