use agm_core::term::{ansi, def_bg, def_fg, indexed, rgb3, Listener, Rgb3};
use alacritty_terminal::index::{Column, Line, Point as GridPoint};
use alacritty_terminal::selection::SelectionRange;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::Term;
use alacritty_terminal::vte::ansi::{Color, NamedColor};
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
) -> RowData {
    let line = &term.grid()[Line(r as i32 - off)];
    let colors = term.colors();
    let mut rd = RowData::default();
    for col in 0..ncols {
        let cell = &line[Column(col)];
        let fl = cell.flags;
        if fl.contains(Flags::WIDE_CHAR_SPACER) || fl.contains(Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        let mut fg = resolve(
            cell.fg,
            colors,
            true,
            fl.contains(Flags::BOLD) && !fl.contains(Flags::DIM),
        );
        let mut bg = resolve(cell.bg, colors, false, false);
        if fl.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        // Texto seleccionado: fondo `terminal.selection` (acento al 22 % oscurecido, NFR-8 sobre todo el texto) y el texto
        // conserva su color (decisión de la story 23 con capturas: docs/qa/capturas-23); antes se invertía el vídeo.
        let in_sel =
            sel.is_some_and(|s| s.contains(GridPoint::new(Line(r as i32 - off), Column(col))));
        let hl = hls
            .iter()
            .filter(|h| h.row == r && col >= h.c0 && col < h.c1)
            .fold(None, |acc, h| match acc {
                Some(true) => Some(true),
                _ => Some(h.current),
            });
        let th = agm_theme::active();
        if in_sel {
            fg = selected_fg(fg, fl.contains(Flags::INVERSE) || bg != def_bg());
            bg = rgb3(th.terminal.selection);
        } else if let Some(is_cur) = hl {
            (fg, bg) = hl_colors(
                th,
                fg,
                fl.contains(Flags::INVERSE) || bg != def_bg(),
                is_cur,
            );
        }
        let theme_fg = rgb3(th.terminal.fg);
        if fl.contains(Flags::DIM) {
            if agm_theme::luminance(pack_rgb(bg)) > 0.25 {
                fg = mix_rgb(fg, bg, 0.3);
                fg = ensure_light_contrast(fg, bg, theme_fg, 4.0);
            } else {
                fg = dim(fg);
            }
        } else {
            fg = ensure_light_contrast(fg, bg, theme_fg, 4.6);
        }
        let wide = fl.contains(Flags::WIDE_CHAR);
        if bg != def_bg() {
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

/// Colores `(fg, bg)` de una celda resaltada por búsqueda (story 160): la coincidencia actual usa
/// `accent.on_accent`/`accent.base` y el resto `selected_fg`/`terminal.selection`.
pub(super) fn hl_colors(
    th: &agm_theme::Theme,
    fg: Rgb3,
    own_bg: bool,
    current: bool,
) -> (Rgb3, Rgb3) {
    if current {
        (rgb3(th.accent.on_accent), rgb3(th.accent.base))
    } else {
        (selected_fg_in(th, fg, own_bg), rgb3(th.terminal.selection))
    }
}

/// Color del texto de una celda seleccionada (QA 23 D1): con vídeo inverso o fondo propio el `fg` suele ser oscuro
/// (1,3:1 sobre `terminal.selection`), así que pasa a `terminal.fg`; igual si su contraste con la selección no llega a
/// 4,5:1 (NFR-8). La selección normal conserva el color del texto.
pub(super) fn selected_fg(fg: Rgb3, own_bg: bool) -> Rgb3 {
    selected_fg_in(agm_theme::active(), fg, own_bg)
}

fn selected_fg_in(th: &agm_theme::Theme, fg: Rgb3, own_bg: bool) -> Rgb3 {
    let t = &th.terminal;
    let fg_u32 = (fg.0 as u32) << 16 | (fg.1 as u32) << 8 | fg.2 as u32;
    if own_bg || agm_theme::contrast(fg_u32, t.selection) < agm_theme::Min::Text.ratio() {
        rgb3(t.fg)
    } else {
        fg
    }
}

pub(super) fn resolve(
    c: Color,
    colors: &alacritty_terminal::term::color::Colors,
    fg: bool,
    bold: bool,
) -> Rgb3 {
    match c {
        Color::Spec(r) => (r.r, r.g, r.b),
        Color::Indexed(i) => {
            let i = i as usize;
            if let Some(r) = colors[i] {
                return (r.r, r.g, r.b);
            }
            if bold && i < 8 && fg {
                indexed(i + 8)
            } else {
                indexed(i)
            }
        }
        Color::Named(n) => {
            let idx = n as usize;
            if let Some(r) = colors[idx] {
                return (r.r, r.g, r.b);
            }
            match n {
                NamedColor::Foreground | NamedColor::BrightForeground => def_fg(),
                NamedColor::Background => def_bg(),
                NamedColor::DimForeground => rgb3(agm_theme::active().fg.muted),
                NamedColor::Cursor => rgb3(agm_theme::active().terminal.cursor),
                _ if idx < 16 => {
                    if bold && idx < 8 && fg {
                        ansi(idx + 8)
                    } else {
                        ansi(idx)
                    }
                }
                _ if (259..=266).contains(&idx) => {
                    let b = ansi(idx - 259);
                    dim(b)
                }
                _ => def_fg(),
            }
        }
    }
}

#[inline]
fn pack_rgb(c: Rgb3) -> u32 {
    ((c.0 as u32) << 16) | ((c.1 as u32) << 8) | c.2 as u32
}

#[inline]
fn mix_rgb(a: Rgb3, b: Rgb3, t: f64) -> Rgb3 {
    let ch = |x: u8, y: u8| {
        (f64::from(x) + (f64::from(y) - f64::from(x)) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    (ch(a.0, b.0), ch(a.1, b.1), ch(a.2, b.2))
}

#[inline]
fn scale_rgb(c: Rgb3, k: f64) -> Rgb3 {
    let ch = |x: u8| (f64::from(x) * k).round().clamp(0.0, 255.0) as u8;
    (ch(c.0), ch(c.1), ch(c.2))
}

/// Garantiza contraste legible sobre fondos claros (`luminance(bg) > 0.25`) sin alterar temas oscuros ni píldoras
/// con fondo oscuro explícito. Textos neutros se interpolan hacia `theme_fg`; cromáticos se oscurecen escalando RGB
/// para preservar el matiz exacto.
pub(super) fn ensure_light_contrast(fg: Rgb3, bg: Rgb3, theme_fg: Rgb3, min_ratio: f64) -> Rgb3 {
    let bg_u32 = pack_rgb(bg);
    if agm_theme::luminance(bg_u32) <= 0.25 {
        return fg;
    }
    if agm_theme::contrast(pack_rgb(fg), bg_u32) >= min_ratio {
        return fg;
    }
    let spread = fg.0.max(fg.1).max(fg.2) - fg.0.min(fg.1).min(fg.2);
    if spread <= 28 {
        let target = min_ratio.max(5.5);
        let ink = if agm_theme::contrast(pack_rgb(theme_fg), bg_u32) >= target {
            theme_fg
        } else {
            (0, 0, 0)
        };
        let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
        let mut best = ink;
        for _ in 0..7 {
            let mid = 0.5 * (lo + hi);
            let cand = mix_rgb(fg, ink, mid);
            if agm_theme::contrast(pack_rgb(cand), bg_u32) >= target {
                best = cand;
                hi = mid;
            } else {
                lo = mid;
            }
        }
        best
    } else {
        if agm_theme::contrast(0, bg_u32) < min_ratio {
            return theme_fg;
        }
        let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
        let mut best = (0, 0, 0);
        for _ in 0..7 {
            let mid = 0.5 * (lo + hi);
            let cand = scale_rgb(fg, mid);
            if agm_theme::contrast(pack_rgb(cand), bg_u32) >= min_ratio {
                best = cand;
                lo = mid;
            } else {
                hi = mid;
            }
        }
        best
    }
}

/// Atenúa un color (SGR 2) a 2/3; se calcula en u16 (en u8, `255 * 2` desbordaba).
pub(super) fn dim(c: Rgb3) -> Rgb3 {
    let f = |v: u8| (v as u16 * 2 / 3) as u8;
    (f(c.0), f(c.1), f(c.2))
}

pub fn rgb_h(c: Rgb3) -> Hsla {
    rgb((c.0 as u32) << 16 | (c.1 as u32) << 8 | c.2 as u32).into()
}

#[cfg(test)]
mod tests {
    use super::{build_row, key_invalidates, plan_shape, shape_rows, RowCache, RowData, ShapeKey};
    use agm_core::term::Listener;
    use agm_core::term::TermState;
    use gpui::ShapedLine;

    fn grid(cols: u16, rows: u16, bytes: &[u8]) -> TermState {
        let mut ts = TermState::new(cols, rows, Listener::default());
        ts.advance(bytes);
        ts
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

    /// Story 160: el resalte de coincidencia usa tokens de tema (actual = `accent.base`/`on_accent`, resto =
    /// `terminal.selection`/`selected_fg`) y cumple contraste NFR-8 en Oscuro, Claro y VS Code.
    #[test]
    fn resalte_de_busqueda_cumple_contraste_en_los_tres_temas() {
        use super::{hl_colors, rgb_h, SearchHl};
        use agm_theme::{contrast, BUILTIN};
        let to_u32 = |c: (u8, u8, u8)| ((c.0 as u32) << 16) | ((c.1 as u32) << 8) | c.2 as u32;
        for th in BUILTIN {
            let (fg_c, bg_c) = hl_colors(th, agm_core::term::rgb3(th.terminal.fg), false, true);
            assert_eq!(
                (to_u32(fg_c), to_u32(bg_c)),
                (th.accent.on_accent, th.accent.base)
            );
            assert!(contrast(to_u32(fg_c), to_u32(bg_c)) >= 4.5);
            let (fg_o, bg_o) = hl_colors(th, agm_core::term::rgb3(th.terminal.fg), false, false);
            assert_eq!(to_u32(bg_o), th.terminal.selection);
            assert!(contrast(to_u32(fg_o), to_u32(bg_o)) >= 4.5);
            // con fondo propio también garantiza contraste
            let (fg_inv, bg_inv) = hl_colors(th, agm_core::term::rgb3(th.terminal.bg), true, false);
            assert!(contrast(to_u32(fg_inv), to_u32(bg_inv)) >= 4.5);
        }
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

    #[test]
    fn contraste_adaptativo_no_toca_oscuro_ni_pildoras_y_protege_claros() {
        use super::{ensure_light_contrast, pack_rgb, rgb_h};
        use agm_core::term::rgb3;
        use agm_theme::{contrast, CLAY, DARK, LIGHT};

        let dark_bg = rgb3(DARK.terminal.bg);
        let dark_fg = rgb3(DARK.terminal.fg);
        let light_gray = (0xD8, 0xDC, 0xE8);
        let pale_yellow = (0xF5, 0xDC, 0x7A);
        let dim_gray = (0x55, 0x55, 0x55);

        // En tema oscuro (#111111) no altera ningún color.
        for c in [light_gray, pale_yellow, dim_gray, dark_fg] {
            assert_eq!(ensure_light_contrast(c, dark_bg, dark_fg, 4.6), c);
        }

        // Píldora de código con fondo oscuro explícito (#1E1E2E) conserva intacto su texto claro (#E0E4F0).
        let pill_bg = (0x1E, 0x1E, 0x2E);
        let pill_fg = (0xE0, 0xE4, 0xF0);
        assert_eq!(
            ensure_light_contrast(pill_fg, pill_bg, rgb3(LIGHT.terminal.fg), 4.6),
            pill_fg
        );

        // Sobre Claro (#FAF9F5) y Arcilla (#ECDBC8): gris claro y amarillo pálido alcanzan >= 4.6.
        for th in [&LIGHT, &CLAY] {
            let bg = rgb3(th.terminal.bg);
            let theme_fg = rgb3(th.terminal.fg);
            let adj_gray = ensure_light_contrast(light_gray, bg, theme_fg, 4.6);
            assert!(
                contrast(pack_rgb(adj_gray), th.terminal.bg) >= 4.6,
                "gris claro sobre {:06X}",
                th.terminal.bg
            );
            let adj_yellow = ensure_light_contrast(pale_yellow, bg, theme_fg, 4.6);
            assert!(
                contrast(pack_rgb(adj_yellow), th.terminal.bg) >= 4.6,
                "amarillo pálido sobre {:06X}",
                th.terminal.bg
            );
            // Conserva matiz amarillo (R >= G > B).
            assert!(
                adj_yellow.0 >= adj_yellow.1 && adj_yellow.1 > adj_yellow.2,
                "matiz amarillo perdido: {adj_yellow:?}"
            );
        }

        // Integración en build_row: fondo claro explícito (#FAF9F5) con SGR normal y DIM, y píldora oscura (#1E1E2E).
        let seq = concat!(
            "\x1b[48;2;250;249;245m",
            "\x1b[38;2;216;220;232mA",
            "\x1b[2;38;2;26;25;21mB",
            "\x1b[48;2;30;30;46m\x1b[22;38;2;224;228;240mC"
        );
        let ts = grid(10, 1, seq.as_bytes());
        let rd = build_row(&ts.term, 0, 0, 10, None, &[]);
        assert_eq!(rd.runs.len(), 3);
        // 'A': ya no es gris claro #D8DCE8; fue adaptado a tinta legible.
        assert_ne!(rd.runs[0].fg, rgb_h(light_gray));
        // 'B': DIM sobre fondo claro se suaviza hacia el fondo (más claro que #1A1915, no más oscuro).
        assert_ne!(rd.runs[1].fg, rgb_h((0x1A, 0x19, 0x15)));
        assert_ne!(rd.runs[1].fg, rgb_h(super::dim((0x1A, 0x19, 0x15))));
        // 'C': píldora oscura conserva su texto claro #E0E4F0 intacto.
        assert_eq!(rd.runs[2].fg, rgb_h(pill_fg));
    }
}
