use crate::{Theme, Token};

pub const WHITE: u32 = 0xFFFFFF;

/// Mínimo WCAG 2.x del par: texto 4,5:1; componente (foco, borde de control, glifo, ANSI) 3:1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Min {
    Text,
    Component,
}

impl Min {
    pub fn ratio(self) -> f64 {
        match self {
            Min::Text => 4.5,
            Min::Component => 3.0,
        }
    }
}

/// Un par declarado `(primer plano, fondo, mínimo)` de NFR-8.
#[derive(Debug, Clone, Copy)]
pub struct Pair {
    pub fg: Token,
    pub bg: Token,
    pub min: Min,
}

/// Luminancia relativa WCAG de un color `0xRRGGBB`.
pub fn luminance(rgb: u32) -> f64 {
    static LINEAR: std::sync::OnceLock<[f64; 256]> = std::sync::OnceLock::new();
    let lookup = LINEAR.get_or_init(|| {
        std::array::from_fn(|value| {
            let c = value as f64 / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        })
    });
    let ch = |shift: u32| lookup[((rgb >> shift) & 0xFF) as usize];
    0.2126 * ch(16) + 0.7152 * ch(8) + 0.0722 * ch(0)
}

/// Razón de contraste WCAG entre dos colores (1..=21).
pub fn contrast(a: u32, b: u32) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

impl Pair {
    pub fn ratio(&self, t: &Theme) -> f64 {
        contrast(t.get(self.fg), t.get(self.bg))
    }
}

use Min::{Component as C, Text as T};
use Token::*;

const fn p(fg: Token, bg: Token, min: Min) -> Pair {
    Pair { fg, bg, min }
}

/// Pares de contraste declarados (NFR-8). Excepciones documentadas, que NO son pares:
/// - `border.strong` sobre `bg.overlay`: 2,97:1 (controles dentro de overlay llevan además texto/fondo propio).
/// - ANSI 0 («negro», `#3A3A3A`): fondo de selección de programas, no texto (1,66:1).
/// - `border.subtle`, `border.default`, `scrollbar`, `scrollbar_track`, `image.checker_a/b`: decorativos (ver `Token::role`).
/// - `accent.*` / `focus` / `status.waiting` NUNCA sobre blanco: no hay fondo claro en el tema.
pub const PAIRS: &[Pair] = &[
    // Texto sobre los 4 fondos.
    p(FgPrimary, BgBase, T),
    p(FgPrimary, BgSurface, T),
    p(FgPrimary, BgRaised, T),
    p(FgPrimary, BgOverlay, T),
    p(FgSecondary, BgBase, T),
    p(FgSecondary, BgSurface, T),
    p(FgSecondary, BgRaised, T),
    p(FgSecondary, BgOverlay, T),
    p(FgMuted, BgBase, T),
    p(FgMuted, BgSurface, T),
    p(FgMuted, BgRaised, T),
    p(FgMuted, BgOverlay, T),
    // Texto sobre selección y sobre tints de estado.
    p(FgPrimary, Selection, T),
    p(FgSecondary, Selection, T),
    p(FgMuted, Selection, T),
    // Fila seleccionada sin foco del árbol (story 76): texto primario/secundario ≥ 4,5:1.
    p(FgPrimary, SelectionDim, T),
    p(FgSecondary, SelectionDim, T),
    p(FgPrimary, TerminalSelection, T),
    p(FgSecondary, TerminalSelection, T),
    p(FgMuted, TerminalSelection, T),
    p(TerminalFg, TerminalSelection, T),
    p(FgPrimary, StatusOkTint, T),
    p(FgPrimary, StatusWarnTint, T),
    p(FgPrimary, StatusErrorTint, T),
    p(FgPrimary, StatusInfoTint, T),
    p(FgPrimary, StatusWorkingTint, T),
    p(FgPrimary, StatusWaitingTint, T),
    // Bordes de control (componente) sobre base, surface y raised (overlay: excepción documentada).
    p(BorderStrong, BgBase, C),
    p(BorderStrong, BgSurface, C),
    p(BorderStrong, BgRaised, C),
    // Acento.
    p(AccentBase, BgBase, C),
    p(AccentBase, BgSurface, C),
    p(AccentBase, BgRaised, C),
    p(AccentBase, BgOverlay, C),
    p(AccentHover, BgBase, C),
    p(AccentOnAccent, AccentBase, T),
    p(AccentText, BgBase, T),
    p(AccentText, BgSurface, T),
    p(AccentText, BgRaised, T),
    p(AccentText, BgOverlay, T),
    p(AccentText, Selection, T),
    // Foco (anillo): componente en los 4 fondos.
    p(Focus, BgBase, C),
    p(Focus, BgSurface, C),
    p(Focus, BgRaised, C),
    p(Focus, BgOverlay, C),
    // Estados: texto sobre base, surface, raised y su tint.
    p(StatusOkFg, BgBase, T),
    p(StatusOkFg, BgSurface, T),
    p(StatusOkFg, BgRaised, T),
    p(StatusOkFg, StatusOkTint, T),
    p(StatusWarnFg, BgBase, T),
    p(StatusWarnFg, BgSurface, T),
    p(StatusWarnFg, BgRaised, T),
    p(StatusWarnFg, StatusWarnTint, T),
    p(StatusErrorFg, BgBase, T),
    p(StatusErrorFg, BgSurface, T),
    p(StatusErrorFg, BgRaised, T),
    p(StatusErrorFg, StatusErrorTint, T),
    p(StatusInfoFg, BgBase, T),
    p(StatusInfoFg, BgSurface, T),
    p(StatusInfoFg, BgRaised, T),
    p(StatusInfoFg, StatusInfoTint, T),
    p(StatusWorkingFg, BgBase, T),
    p(StatusWorkingFg, BgSurface, T),
    p(StatusWorkingFg, BgRaised, T),
    p(StatusWorkingFg, StatusWorkingTint, T),
    p(StatusWaitingFg, BgBase, T),
    p(StatusWaitingFg, BgSurface, T),
    p(StatusWaitingFg, BgRaised, T),
    p(StatusWaitingFg, StatusWaitingTint, T),
    // Controles (FR-44, S102): glifo/texto sobre la superficie del botón en cada estado (4,5:1); trazo del botón sobre
    // cada superficie adyacente (3:1) y sobre el propio botón; foco sobre el botón.
    p(ControlFg, ControlBg, T),
    p(ControlFg, ControlBgHover, T),
    p(ControlFg, ControlBgPressed, T),
    p(ControlBorder, BgBase, C),
    p(ControlBorder, BgSurface, C),
    p(ControlBorder, BgRaised, C),
    p(ControlBorder, BgOverlay, C),
    p(ControlBorder, Selection, C),
    p(Focus, ControlBg, C),
    p(Focus, ControlBgHover, C),
    // Iconos de archivo (FR-40, S101): glifo (componente, 3:1) sobre superficie, fila hover (raised) y fila seleccionada.
    p(IconFile, BgSurface, C),
    p(IconFile, BgRaised, C),
    p(IconFile, Selection, C),
    p(IconLock, BgSurface, C),
    p(IconLock, BgRaised, C),
    p(IconLock, Selection, C),
    p(IconFolder, BgSurface, C),
    p(IconFolder, BgRaised, C),
    p(IconFolder, Selection, C),
    p(IconFolderSpecial, BgSurface, C),
    p(IconFolderSpecial, BgRaised, C),
    p(IconFolderSpecial, Selection, C),
    p(IconRust, BgSurface, C),
    p(IconRust, BgRaised, C),
    p(IconRust, Selection, C),
    p(IconHtml, BgSurface, C),
    p(IconHtml, BgRaised, C),
    p(IconHtml, Selection, C),
    p(IconCss, BgSurface, C),
    p(IconCss, BgRaised, C),
    p(IconCss, Selection, C),
    p(IconJs, BgSurface, C),
    p(IconJs, BgRaised, C),
    p(IconJs, Selection, C),
    p(IconTs, BgSurface, C),
    p(IconTs, BgRaised, C),
    p(IconTs, Selection, C),
    p(IconPython, BgSurface, C),
    p(IconPython, BgRaised, C),
    p(IconPython, Selection, C),
    p(IconJson, BgSurface, C),
    p(IconJson, BgRaised, C),
    p(IconJson, Selection, C),
    p(IconMarkdown, BgSurface, C),
    p(IconMarkdown, BgRaised, C),
    p(IconMarkdown, Selection, C),
    p(IconConfig, BgSurface, C),
    p(IconConfig, BgRaised, C),
    p(IconConfig, Selection, C),
    p(IconShell, BgSurface, C),
    p(IconShell, BgRaised, C),
    p(IconShell, Selection, C),
    p(IconImage, BgSurface, C),
    p(IconImage, BgRaised, C),
    p(IconImage, Selection, C),
    p(IconSql, BgSurface, C),
    p(IconSql, BgRaised, C),
    p(IconSql, Selection, C),
    p(IconNative, BgSurface, C),
    p(IconNative, BgRaised, C),
    p(IconNative, Selection, C),
    p(IconGo, BgSurface, C),
    p(IconGo, BgRaised, C),
    p(IconGo, Selection, C),
    p(IconJava, BgSurface, C),
    p(IconJava, BgRaised, C),
    p(IconJava, Selection, C),
    p(IconDocker, BgSurface, C),
    p(IconDocker, BgRaised, C),
    p(IconDocker, Selection, C),
    // Decoración git (FR-48): texto de nombre/letra en el árbol (surface, hover, selección) y en la cabecera del visor.
    p(GitNew, BgSurface, T),
    p(GitNew, BgRaised, T),
    p(GitNew, Selection, T),
    p(GitModified, BgSurface, T),
    p(GitModified, BgRaised, T),
    p(GitModified, Selection, T),
    p(GitDeleted, BgSurface, T),
    p(GitDeleted, BgRaised, T),
    p(GitDeleted, Selection, T),
    p(GitRenamed, BgSurface, T),
    p(GitRenamed, BgRaised, T),
    p(GitRenamed, Selection, T),
    p(GitConflict, BgSurface, T),
    p(GitConflict, BgRaised, T),
    p(GitConflict, Selection, T),
    p(GitIgnored, BgSurface, T),
    p(GitIgnored, BgRaised, T),
    p(GitIgnored, Selection, T),
    // Panel de uso (FR-46): barras, series y celdas del mapa de calor (componente, 3:1) sobre la base de la vista, la superficie de las
    // tarjetas y la fila hover.
    p(UsageInput, BgBase, C),
    p(UsageInput, BgSurface, C),
    p(UsageInput, BgRaised, C),
    p(UsageOutput, BgBase, C),
    p(UsageOutput, BgSurface, C),
    p(UsageOutput, BgRaised, C),
    p(UsageAnthropic, BgBase, C),
    p(UsageAnthropic, BgSurface, C),
    p(UsageAnthropic, BgRaised, C),
    p(UsageGoogle, BgBase, C),
    p(UsageGoogle, BgSurface, C),
    p(UsageGoogle, BgRaised, C),
    p(UsageOpenai, BgBase, C),
    p(UsageOpenai, BgSurface, C),
    p(UsageOpenai, BgRaised, C),
    p(UsageOther, BgBase, C),
    p(UsageOther, BgSurface, C),
    p(UsageOther, BgRaised, C),
    p(UsageHeat2, BgBase, C),
    p(UsageHeat2, BgSurface, C),
    p(UsageHeat2, BgRaised, C),
    p(UsageHeat3, BgBase, C),
    p(UsageHeat3, BgSurface, C),
    p(UsageHeat3, BgRaised, C),
    p(UsageHeat4, BgBase, C),
    p(UsageHeat4, BgSurface, C),
    p(UsageHeat4, BgRaised, C),
    // Barra de desplazamiento (story 69, FR-51): pulgar pleno y arrastrado (componente) sobre el árbol (surface), la base y el
    // fondo del visor/terminal, y sobre su propio canal.
    p(ScrollbarHover, BgSurface, C),
    p(ScrollbarHover, BgBase, C),
    p(ScrollbarHover, TerminalBg, C),
    p(ScrollbarHover, BgRaised, C),
    p(ScrollbarActive, BgSurface, C),
    p(ScrollbarActive, BgBase, C),
    p(ScrollbarActive, TerminalBg, C),
    p(ScrollbarActive, BgRaised, C),
    p(ScrollbarHover, ScrollbarTrack, C),
    p(ScrollbarActive, ScrollbarTrack, C),
    // Barra de estado (story 121): texto y texto atenuado sobre su fondo y su hover (4,5:1).
    p(StatusBarFg, StatusBarBg, T),
    p(StatusBarFgMuted, StatusBarBg, T),
    p(StatusBarFg, StatusBarHover, T),
    p(StatusBarFgMuted, StatusBarHover, T),
    // Terminal.
    p(TerminalFg, TerminalBg, T),
    p(TerminalCursor, TerminalBg, C),
    // Story 115 (FR-91): colores de pestaña (filete) sobre la barra de pestañas y sobre la pestaña activa.
    p(TabColor(0), BgBase, C),
    p(TabColor(1), BgBase, C),
    p(TabColor(2), BgBase, C),
    p(TabColor(3), BgBase, C),
    p(TabColor(4), BgBase, C),
    p(TabColor(5), BgBase, C),
    p(TabColor(6), BgBase, C),
    p(TabColor(7), BgBase, C),
    p(TabColor(0), BgRaised, C),
    p(TabColor(1), BgRaised, C),
    p(TabColor(2), BgRaised, C),
    p(TabColor(3), BgRaised, C),
    p(TabColor(4), BgRaised, C),
    p(TabColor(5), BgRaised, C),
    p(TabColor(6), BgRaised, C),
    p(TabColor(7), BgRaised, C),
    p(Ansi(1), TerminalBg, C),
    p(Ansi(2), TerminalBg, C),
    p(Ansi(3), TerminalBg, C),
    p(Ansi(4), TerminalBg, C),
    p(Ansi(5), TerminalBg, C),
    p(Ansi(6), TerminalBg, C),
    p(Ansi(7), TerminalBg, C),
    p(Ansi(8), TerminalBg, C),
    p(Ansi(9), TerminalBg, C),
    p(Ansi(10), TerminalBg, C),
    p(Ansi(11), TerminalBg, C),
    p(Ansi(12), TerminalBg, C),
    p(Ansi(13), TerminalBg, C),
    p(Ansi(14), TerminalBg, C),
    p(Ansi(15), TerminalBg, C),
    // Sintaxis: texto sobre base, surface y selección.
    p(SyntaxComment, BgBase, T),
    p(SyntaxComment, BgSurface, T),
    p(SyntaxComment, Selection, T),
    p(SyntaxKeyword, BgBase, T),
    p(SyntaxKeyword, BgSurface, T),
    p(SyntaxKeyword, Selection, T),
    p(SyntaxString, BgBase, T),
    p(SyntaxString, BgSurface, T),
    p(SyntaxString, Selection, T),
    p(SyntaxNumber, BgBase, T),
    p(SyntaxNumber, BgSurface, T),
    p(SyntaxNumber, Selection, T),
    p(SyntaxFunction, BgBase, T),
    p(SyntaxFunction, BgSurface, T),
    p(SyntaxFunction, Selection, T),
    p(SyntaxType, BgBase, T),
    p(SyntaxType, BgSurface, T),
    p(SyntaxType, Selection, T),
    p(SyntaxConstant, BgBase, T),
    p(SyntaxConstant, BgSurface, T),
    p(SyntaxConstant, Selection, T),
    p(SyntaxPunct, BgBase, T),
    p(SyntaxPunct, BgSurface, T),
    p(SyntaxPunct, Selection, T),
    // Tema `syntect` del visor (story 22): fondo = `terminal.bg`, texto por defecto = `terminal.fg`.
    p(SyntaxComment, TerminalBg, T),
    p(SyntaxKeyword, TerminalBg, T),
    p(SyntaxString, TerminalBg, T),
    p(SyntaxNumber, TerminalBg, T),
    p(SyntaxFunction, TerminalBg, T),
    p(SyntaxType, TerminalBg, T),
    p(SyntaxConstant, TerminalBg, T),
    p(SyntaxPunct, TerminalBg, T),
    // Sintaxis sobre el texto seleccionado del visor/terminal.
    p(SyntaxComment, TerminalSelection, T),
    p(SyntaxKeyword, TerminalSelection, T),
    p(SyntaxString, TerminalSelection, T),
    p(SyntaxNumber, TerminalSelection, T),
    p(SyntaxFunction, TerminalSelection, T),
    p(SyntaxType, TerminalSelection, T),
    p(SyntaxConstant, TerminalSelection, T),
    p(SyntaxPunct, TerminalSelection, T),
    // ANSI 1..15 sobre el texto seleccionado del terminal (0 es el fondo de selección de programas).
    p(Ansi(1), TerminalSelection, C),
    p(Ansi(2), TerminalSelection, C),
    p(Ansi(3), TerminalSelection, C),
    p(Ansi(4), TerminalSelection, C),
    p(Ansi(5), TerminalSelection, C),
    p(Ansi(6), TerminalSelection, C),
    p(Ansi(7), TerminalSelection, C),
    p(Ansi(8), TerminalSelection, C),
    p(Ansi(9), TerminalSelection, C),
    p(Ansi(10), TerminalSelection, C),
    p(Ansi(11), TerminalSelection, C),
    p(Ansi(12), TerminalSelection, C),
    p(Ansi(13), TerminalSelection, C),
    p(Ansi(14), TerminalSelection, C),
    p(Ansi(15), TerminalSelection, C),
];
