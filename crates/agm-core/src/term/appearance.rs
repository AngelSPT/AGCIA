//! Resolve terminal colors after SGR inversion, selection and search overlays.

use super::{indexed_in, rgb3, Rgb3};
use agm_theme::{luminance, Theme};
use alacritty_terminal::term::{
    cell::{Cell, Flags},
    color::Colors,
};
use alacritty_terminal::vte::ansi::{Color, NamedColor};

const MIN_TEXT: f64 = 4.5;
const CACHE_SIZE: usize = 128;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Highlight {
    None,
    Selection,
    Search,
    CurrentMatch,
}

pub struct PaintColors<'a> {
    theme: &'a Theme,
    palette: &'a Colors,
    background: Rgb3,
    selection: Rgb3,
    adaptive: bool,
    // Bounded, per rebuild. Repeated stylesheet colors and default text avoid
    // recalculating contrast or the RGB interpolation for every cell.
    cache: [Option<(u64, Rgb3)>; CACHE_SIZE],
}

impl<'a> PaintColors<'a> {
    pub fn new(theme: &'a Theme, palette: &'a Colors, focused: bool) -> Self {
        let background = palette[NamedColor::Background as usize]
            .map_or_else(|| rgb3(theme.terminal.bg), |c| (c.r, c.g, c.b));
        let selection = rgb3(theme.terminal.selection);
        Self {
            theme,
            palette,
            background,
            selection: if focused {
                selection
            } else {
                mix(selection, rgb3(theme.terminal.bg), 0.38)
            },
            adaptive: luminance(theme.terminal.bg) > 0.25,
            cache: [None; CACHE_SIZE],
        }
    }

    pub fn background(&self) -> Rgb3 {
        self.background
    }

    pub fn default_ink(&self) -> Rgb3 {
        self.readable(
            self.resolve(Color::Named(NamedColor::Foreground), false),
            self.background,
            false,
        )
    }

    pub fn cursor_colors(&self, background: Rgb3) -> (Rgb3, Rgb3) {
        let color = self.resolve(Color::Named(NamedColor::Cursor), false);
        let ink = rgb3(self.theme.terminal.fg);
        let color = legible_ink(color, luminance(packed(background)), ink, 3.0);
        let block_text = legible_ink(background, luminance(packed(color)), ink, MIN_TEXT);
        (color, block_text)
    }

    pub fn cell(&mut self, cell: &Cell, highlight: Highlight) -> (Rgb3, Rgb3) {
        if highlight == Highlight::CurrentMatch {
            return (
                rgb3(self.theme.accent.on_accent),
                rgb3(self.theme.accent.base),
            );
        }
        let dimmed = cell.flags.contains(Flags::DIM);
        let bold = cell.flags.contains(Flags::BOLD) && !dimmed;
        let mut fg = self.resolve(cell.fg, bold);
        let mut bg = self.resolve(cell.bg, false);
        if cell.flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        match highlight {
            Highlight::Selection => bg = self.selection,
            Highlight::Search => bg = rgb3(self.theme.terminal.selection),
            _ => {}
        }

        // Blank cells still paint SGR backgrounds, but have no ink to adjust.
        if cell.c != ' ' && cell.c != '\0' && !cell.flags.contains(Flags::HIDDEN) {
            let key = ((packed(bg) as u64) << 25) | ((packed(fg) as u64) << 1) | u64::from(dimmed);
            let slot = ((key ^ (key >> 16) ^ (key >> 32)).wrapping_mul(0x9E37_79B9) >> 24) as usize
                % CACHE_SIZE;
            fg = match self.cache[slot] {
                Some((cached, color)) if cached == key => color,
                _ => {
                    let color = self.readable(fg, bg, dimmed);
                    self.cache[slot] = Some((key, color));
                    color
                }
            };
        }
        (fg, bg)
    }

    fn resolve(&self, color: Color, bold: bool) -> Rgb3 {
        let index = match color {
            Color::Spec(color) => return (color.r, color.g, color.b),
            Color::Indexed(index) => index as usize,
            Color::Named(color) => color as usize,
        };
        let index = if bold && index < 8 { index + 8 } else { index };
        if let Some(color) = self.palette[index] {
            return (color.r, color.g, color.b);
        }
        match index {
            0..=255 => indexed_in(self.theme, index),
            n if n == NamedColor::Background as usize => self.background,
            n if n == NamedColor::Cursor as usize => rgb3(self.theme.terminal.cursor),
            n if n == NamedColor::DimForeground as usize => rgb3(self.theme.fg.muted),
            259..=266 => dim(indexed_in(self.theme, index - 259)),
            _ => rgb3(self.theme.terminal.fg),
        }
    }

    fn readable(&self, fg: Rgb3, bg: Rgb3, dimmed: bool) -> Rgb3 {
        let bg_light = luminance(packed(bg));
        // The established dark palettes keep their SGR dim behavior. In the
        // light palettes, including their explicit dark TUI surfaces, dim
        // moves toward the actual background and observes the same text floor.
        let adjust = self.adaptive
            || bg_light > 0.25
            || bg == self.selection
            || bg == rgb3(self.theme.terminal.selection);
        if !adjust {
            return if dimmed { dim(fg) } else { fg };
        }
        let fg = if dimmed { mix(fg, bg, 0.25) } else { fg };
        legible_ink(fg, bg_light, rgb3(self.theme.terminal.fg), MIN_TEXT)
    }
}

pub fn dim(color: Rgb3) -> Rgb3 {
    let channel = |v: u8| (u16::from(v) * 2 / 3) as u8;
    (channel(color.0), channel(color.1), channel(color.2))
}

const fn packed(color: Rgb3) -> u32 {
    ((color.0 as u32) << 16) | ((color.1 as u32) << 8) | color.2 as u32
}

fn mix(from: Rgb3, to: Rgb3, amount: f64) -> Rgb3 {
    let channel = |from: u8, to: u8| {
        (f64::from(from) + (f64::from(to) - f64::from(from)) * amount).round() as u8
    };
    (
        channel(from.0, to.0),
        channel(from.1, to.1),
        channel(from.2, to.2),
    )
}

fn legible_ink(fg: Rgb3, bg_light: f64, theme_ink: Rgb3, minimum: f64) -> Rgb3 {
    let low = (bg_light + 0.05) / minimum - 0.05;
    let high = (bg_light + 0.05) * minimum - 0.05;
    let fg_light = luminance(packed(fg));
    if fg_light <= low || fg_light >= high {
        return fg;
    }

    // Pick the pole that can reach the larger contrast. At least one pole
    // can reach 4.5:1 for every sRGB background. Mixing toward a gray pole
    // keeps the original channel ordering for chromatic colors.
    let darken = (bg_light + 0.05) / 0.05 >= 1.05 / (bg_light + 0.05);
    let reaches = |color| {
        let ink = luminance(packed(color));
        if darken {
            ink <= low
        } else {
            ink >= high
        }
    };
    let spread = fg.0.max(fg.1).max(fg.2) - fg.0.min(fg.1).min(fg.2);
    let target = if darken && spread <= 12 && reaches(theme_ink) {
        theme_ink
    } else if darken {
        (0, 0, 0)
    } else {
        (255, 255, 255)
    };

    let mut best = target;
    let (mut start, mut end) = (0.0, 1.0);
    for _ in 0..8 {
        let mid = (start + end) * 0.5;
        let candidate = mix(fg, target, mid);
        if reaches(candidate) {
            best = candidate;
            end = mid;
        } else {
            start = mid;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::term::{Listener, TermState};
    use agm_theme::{contrast, CLAY, LIGHT};
    use alacritty_terminal::index::{Column, Line};

    fn parsed(bytes: &[u8]) -> TermState {
        let mut term = TermState::new(20, 2, Listener::default());
        term.advance(bytes);
        term
    }

    fn assert_text(fg: Rgb3, bg: Rgb3) {
        assert!(
            contrast(packed(fg), packed(bg)) >= MIN_TEXT,
            "{fg:?} sobre {bg:?}"
        );
    }

    #[test]
    fn claro_y_arcilla_corrigen_tinta_sobre_fondos_rgb_claros_y_oscuros() {
        let term = parsed(
            concat!(
                "\x1b[38;2;216;220;232mA",
                "\x1b[48;2;30;30;46m\x1b[38;2;39;38;48mB",
                "\x1b[38;2;224;228;240mC",
                "\x1b[48;2;119;119;119m\x1b[38;2;128;128;128mD",
                "\x1b[49;38;2;245;220;122mE",
                "\x1b[0mF\x1b[2mG"
            )
            .as_bytes(),
        );
        let row = &term.term.grid()[Line(0)];
        for theme in [&LIGHT, &CLAY] {
            let mut colors = PaintColors::new(theme, term.term.colors(), true);
            let canvas = rgb3(theme.terminal.bg);
            let dark_panel = (30, 30, 46);
            let original = (224, 228, 240);
            let mut pairs = Vec::new();
            for col in 0..7 {
                let pair = colors.cell(&row[Column(col)], Highlight::None);
                assert_text(pair.0, pair.1);
                pairs.push(pair);
            }
            assert_eq!(pairs[0].1, canvas);
            assert_eq!(pairs[1].1, dark_panel);
            assert_eq!(pairs[2], (original, dark_panel));
            assert_eq!(pairs[3].1, (119, 119, 119));
            let (r, g, b) = pairs[4].0;
            assert!(r >= g && g > b, "amarillo {r}, {g}, {b}");
            assert_ne!(pairs[5].0, pairs[6].0, "SGR 2 se distingue");
        }
    }

    #[test]
    fn ansi_osc_inversion_y_seleccion_usan_la_composicion_final() {
        let term = parsed(
            concat!(
                "\x1b]4;9;#9c2211\x07\x1b]11;#f5eadd\x07",
                "\x1b[1;31mA\x1b[0;38;5;141;48;5;240mB",
                "\x1b[7;38;2;11;28;41;48;2;15;25;30mC",
                "\x1b[0mD",
            )
            .as_bytes(),
        );
        let row = &term.term.grid()[Line(0)];
        for theme in [&LIGHT, &CLAY] {
            let mut focused = PaintColors::new(theme, term.term.colors(), true);
            let mut unfocused = PaintColors::new(theme, term.term.colors(), false);
            assert_eq!(focused.background(), (245, 234, 221));
            let bold = focused.cell(&row[Column(0)], Highlight::None);
            assert_eq!(bold, ((156, 34, 17), focused.background()));
            assert_text(bold.0, bold.1);

            let (fg, bg) = focused.cell(&row[Column(1)], Highlight::None);
            assert_eq!(bg, indexed_in(theme, 240));
            assert_text(fg, bg);
            let (fg, bg) = focused.cell(&row[Column(2)], Highlight::None);
            assert_eq!(bg, (11, 28, 41));
            assert_text(fg, bg);

            for col in 0..4 {
                let cell = &row[Column(col)];
                let (sel_fg, sel_bg) = focused.cell(cell, Highlight::Selection);
                let (dim_fg, dim_bg) = unfocused.cell(cell, Highlight::Selection);
                assert_eq!(sel_bg, rgb3(theme.terminal.selection));
                assert_ne!(dim_bg, sel_bg);
                assert_ne!(dim_bg, focused.background());
                assert_text(sel_fg, sel_bg);
                assert_text(dim_fg, dim_bg);
                let (match_fg, match_bg) = focused.cell(cell, Highlight::CurrentMatch);
                assert_eq!(match_bg, rgb3(theme.accent.base));
                assert_text(match_fg, match_bg);
            }
        }
    }

    #[test]
    fn toda_la_paleta_indexada_sigue_legible_con_y_sin_seleccion() {
        for theme in [&LIGHT, &CLAY] {
            for focused in [true, false] {
                let palette = Colors::default();
                let mut colors = PaintColors::new(theme, &palette, focused);
                for index in 0..=255 {
                    let cell = Cell {
                        c: 'a',
                        fg: Color::Indexed(index),
                        ..Cell::default()
                    };
                    for highlight in [Highlight::None, Highlight::Selection] {
                        let (fg, bg) = colors.cell(&cell, highlight);
                        assert_text(fg, bg);
                    }
                }
            }
        }
    }

    #[test]
    fn contraste_adaptativo_alcanza_el_minimo_en_toda_la_escala_de_grises() {
        for v in 0..=255 {
            let bg = (v, v, v);
            let light = luminance(packed(bg));
            for fg in [bg, (142, 96, 125), (249, 230, 147)] {
                let resolved = legible_ink(fg, light, rgb3(CLAY.terminal.fg), MIN_TEXT);
                assert_text(resolved, bg);
                if contrast(packed(fg), packed(bg)) >= MIN_TEXT {
                    assert_eq!(resolved, fg);
                }
            }
        }
    }
}
