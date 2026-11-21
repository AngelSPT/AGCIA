use crate::Theme;

/// Cada color con significado del tema. El `match` de `Theme::get`/`role` es exhaustivo: añadir un
/// token obliga a decidir su papel y, por NFR-8, a declararle un par de contraste (o su exención).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Token {
    BgBase,
    BgSurface,
    BgRaised,
    BgOverlay,
    FgPrimary,
    FgSecondary,
    FgMuted,
    BorderSubtle,
    BorderDefault,
    BorderStrong,
    AccentBase,
    AccentHover,
    AccentOnAccent,
    AccentText,
    Focus,
    Selection,
    StatusOkFg,
    StatusOkTint,
    StatusWarnFg,
    StatusWarnTint,
    StatusErrorFg,
    StatusErrorTint,
    StatusInfoFg,
    StatusInfoTint,
    StatusWorkingFg,
    StatusWorkingTint,
    StatusWaitingFg,
    StatusWaitingTint,
    TerminalFg,
    TerminalBg,
    TerminalCursor,
    TerminalSelection,
    /// ANSI 0..=15.
    Ansi(u8),
    SyntaxComment,
    SyntaxKeyword,
    SyntaxString,
    SyntaxNumber,
    SyntaxFunction,
    SyntaxType,
    SyntaxConstant,
    SyntaxPunct,
    Scrollbar,
}

/// Papel de un token en NFR-8.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Se dibuja sobre fondos (texto, glifo, foco, sintaxis, ANSI): debe figurar como `fg` en algún par.
    Foreground,
    /// Es un fondo: debe figurar como `bg` en algún par.
    Background,
    /// Decoración sin requisito de contraste (WCAG 1.4.11 no aplica); lleva el motivo.
    Decorative(&'static str),
}

impl Token {
    /// Todos los tokens, en orden estable.
    pub fn all() -> Vec<Token> {
        use Token::*;
        let mut v = vec![
            BgBase, BgSurface, BgRaised, BgOverlay, FgPrimary, FgSecondary, FgMuted, BorderSubtle, BorderDefault,
            BorderStrong, AccentBase, AccentHover, AccentOnAccent, AccentText, Focus, Selection, StatusOkFg,
            StatusOkTint, StatusWarnFg, StatusWarnTint, StatusErrorFg, StatusErrorTint, StatusInfoFg, StatusInfoTint,
            StatusWorkingFg, StatusWorkingTint, StatusWaitingFg, StatusWaitingTint, TerminalFg, TerminalBg,
            TerminalCursor, TerminalSelection,
        ];
        v.extend((0..16).map(Ansi));
        v.extend([
            SyntaxComment, SyntaxKeyword, SyntaxString, SyntaxNumber, SyntaxFunction, SyntaxType, SyntaxConstant,
            SyntaxPunct, Scrollbar,
        ]);
        v
    }

    pub fn role(self) -> Role {
        use Token::*;
        match self {
            Ansi(0) => Role::Decorative(
                "ANSI 0 «negro» (#3A3A3A): fondo de selección de programas, no texto; 1,66:1 documentado (§8.1)",
            ),
            BgBase | BgSurface | BgRaised | BgOverlay | Selection | TerminalBg | TerminalSelection | StatusOkTint
            | StatusWarnTint | StatusErrorTint | StatusInfoTint | StatusWorkingTint | StatusWaitingTint => {
                Role::Background
            }
            FgPrimary | FgSecondary | FgMuted | BorderStrong | AccentBase | AccentHover | AccentOnAccent | AccentText
            | Focus | StatusOkFg | StatusWarnFg | StatusErrorFg | StatusInfoFg | StatusWorkingFg | StatusWaitingFg
            | TerminalFg | TerminalCursor | Ansi(_) | SyntaxComment | SyntaxKeyword | SyntaxString | SyntaxNumber
            | SyntaxFunction | SyntaxType | SyntaxConstant | SyntaxPunct => Role::Foreground,
            BorderSubtle => Role::Decorative("guías de sangría y divisor de cabecera: decoración (1,19:1 s/base)"),
            BorderDefault => Role::Decorative("separadores de paneles y bordes de tarjeta: decoración (1,39:1 s/base)"),
            Scrollbar => Role::Decorative("pulgar de scroll, visible solo al hover/scroll: decoración"),
        }
    }
}

impl Theme {
    /// Valor RGB de un token.
    pub fn get(&self, t: Token) -> u32 {
        use Token::*;
        match t {
            BgBase => self.bg.base,
            BgSurface => self.bg.surface,
            BgRaised => self.bg.raised,
            BgOverlay => self.bg.overlay,
            FgPrimary => self.fg.primary,
            FgSecondary => self.fg.secondary,
            FgMuted => self.fg.muted,
            BorderSubtle => self.border.subtle,
            BorderDefault => self.border.default,
            BorderStrong => self.border.strong,
            AccentBase => self.accent.base,
            AccentHover => self.accent.hover,
            AccentOnAccent => self.accent.on_accent,
            AccentText => self.accent.text,
            Focus => self.focus,
            Selection => self.selection,
            StatusOkFg => self.status.ok.fg,
            StatusOkTint => self.status.ok.tint,
            StatusWarnFg => self.status.warn.fg,
            StatusWarnTint => self.status.warn.tint,
            StatusErrorFg => self.status.error.fg,
            StatusErrorTint => self.status.error.tint,
            StatusInfoFg => self.status.info.fg,
            StatusInfoTint => self.status.info.tint,
            StatusWorkingFg => self.status.working.fg,
            StatusWorkingTint => self.status.working.tint,
            StatusWaitingFg => self.status.waiting.fg,
            StatusWaitingTint => self.status.waiting.tint,
            TerminalFg => self.terminal.fg,
            TerminalBg => self.terminal.bg,
            TerminalCursor => self.terminal.cursor,
            TerminalSelection => self.terminal.selection,
            Ansi(i) => self.terminal.ansi[i as usize],
            SyntaxComment => self.syntax.comment,
            SyntaxKeyword => self.syntax.keyword,
            SyntaxString => self.syntax.string,
            SyntaxNumber => self.syntax.number,
            SyntaxFunction => self.syntax.function,
            SyntaxType => self.syntax.r#type,
            SyntaxConstant => self.syntax.constant,
            SyntaxPunct => self.syntax.punct,
            Scrollbar => self.scrollbar,
        }
    }
}
