use agm_core::term::{ansi, def_bg, def_fg, indexed, rgb3, Listener, Rgb3};
use alacritty_terminal::index::{Column, Line, Point as GridPoint};
use alacritty_terminal::selection::SelectionRange;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::Term;
use alacritty_terminal::vte::ansi::{Color, NamedColor};
use gpui::*;

pub(super) struct Run {
    pub(super) col: usize,
    pub(super) text: String,
    pub(super) fg: Hsla,
    pub(super) bold: bool,
    pub(super) italic: bool,
    pub(super) ul: bool,
    pub(super) strike: bool,
    pub(super) wide: bool,
}

#[derive(Default)]
pub(super) struct RowData {
    pub(super) runs: Vec<Run>,
    /// (col inicial, col final exclusivo, color)
    pub(super) bgs: Vec<(usize, usize, Hsla)>,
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
}

pub(super) fn build_row(
    term: &Term<Listener>,
    r: usize,
    off: i32,
    ncols: usize,
    sel: Option<SelectionRange>,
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
        if sel.is_some_and(|s| s.contains(GridPoint::new(Line(r as i32 - off), Column(col)))) {
            fg = selected_fg(fg, fl.contains(Flags::INVERSE) || bg != def_bg());
            bg = rgb3(agm_theme::dark().terminal.selection);
        }
        if fl.contains(Flags::DIM) {
            fg = dim(fg);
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
        let can_join = !wide
            && rd.runs.last().is_some_and(|r| {
                !r.wide
                    && r.fg == fgh
                    && r.bold == bold
                    && r.italic == italic
                    && r.ul == ul
                    && r.strike == strike
                    && r.col + r.text.chars().count() == col
            });
        if can_join {
            rd.runs.last_mut().unwrap().text.push_str(&text);
        } else {
            rd.runs.push(Run {
                col,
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

// ------------------------------------------------------------------ colores
/// Color del texto de una celda seleccionada (QA 23 D1): con vídeo inverso o fondo propio el `fg` suele ser oscuro
/// (1,3:1 sobre `terminal.selection`), así que pasa a `terminal.fg`; igual si su contraste con la selección no llega a
/// 4,5:1 (NFR-8). La selección normal conserva el color del texto.
pub(super) fn selected_fg(fg: Rgb3, own_bg: bool) -> Rgb3 {
    let th = &agm_theme::dark().terminal;
    let fg_u32 = (fg.0 as u32) << 16 | (fg.1 as u32) << 8 | fg.2 as u32;
    if own_bg || agm_theme::contrast(fg_u32, th.selection) < agm_theme::Min::Text.ratio() {
        rgb3(th.fg)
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
                NamedColor::DimForeground => rgb3(agm_theme::dark().fg.muted),
                NamedColor::Cursor => rgb3(agm_theme::dark().terminal.cursor),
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

/// Atenúa un color (SGR 2) a 2/3; se calcula en u16 (en u8, `255 * 2` desbordaba).
pub(super) fn dim(c: Rgb3) -> Rgb3 {
    let f = |v: u8| (v as u16 * 2 / 3) as u8;
    (f(c.0), f(c.1), f(c.2))
}

pub fn rgb_h(c: Rgb3) -> Hsla {
    rgb((c.0 as u32) << 16 | (c.1 as u32) << 8 | c.2 as u32).into()
}
