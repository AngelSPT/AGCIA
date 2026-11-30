use crate::Theme;

/// Declara `Token` y `Token::all()` desde UNA sola lista de variantes: imposible olvidar un token en `all()`.
/// `Ansi(u8)` (0..=15) se añade aparte.
macro_rules! tokens {
    (before_ansi: [$($a:ident),* $(,)?], after_ansi: [$($z:ident),* $(,)?]) => {
        /// Cada color con significado del tema. El `match` de `Theme::get`/`role` es exhaustivo: añadir un
        /// token obliga a decidir su papel y, por NFR-8, a declararle un par de contraste (o su exención).
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Token {
            $($a,)*
            /// ANSI 0..=15.
            Ansi(u8),
            /// Color de pestaña 0..=7 (story 115).
            TabColor(u8),
            $($z,)*
        }

        impl Token {
            /// Todos los tokens, en orden estable (generado con el `enum`: no puede quedar uno fuera).
            pub fn all() -> Vec<Token> {
                let mut v = vec![$(Token::$a),*];
                v.extend((0..16).map(Token::Ansi));
                v.extend((0..8).map(Token::TabColor));
                v.extend([$(Token::$z),*]);
                v
            }
        }
    };
}

tokens! {
    before_ansi: [
        BgBase, BgSurface, BgRaised, BgOverlay, FgPrimary, FgSecondary, FgMuted, BorderSubtle, BorderDefault, BorderStrong,
        AccentBase, AccentHover, AccentOnAccent, AccentText, Focus, Selection, StatusOkFg, StatusOkTint, StatusWarnFg, StatusWarnTint,
        StatusErrorFg, StatusErrorTint, StatusInfoFg, StatusInfoTint, StatusWorkingFg, StatusWorkingTint, StatusWaitingFg, StatusWaitingTint, TerminalFg, TerminalBg, TerminalCursor, TerminalSelection
    ],
    after_ansi: [
        SyntaxComment, SyntaxKeyword, SyntaxString, SyntaxNumber, SyntaxFunction, SyntaxType, SyntaxConstant, SyntaxPunct, Scrollbar,
        ControlBg, ControlBgHover, ControlBgPressed, ControlBgDisabled, ControlFg, ControlFgDisabled, ControlBorder,
        IconFile, IconLock, IconFolder, IconFolderSpecial, IconRust, IconHtml, IconCss, IconJs, IconTs, IconPython, IconJson, IconMarkdown, IconConfig, IconShell, IconImage, IconSql, IconNative, IconGo, IconJava, IconDocker,
        GitNew, GitModified, GitDeleted, GitRenamed, GitConflict, GitIgnored,
        UsageInput, UsageOutput, UsageAnthropic, UsageGoogle, UsageOpenai, UsageOther, UsageHeat0, UsageHeat1, UsageHeat2, UsageHeat3, UsageHeat4,
        ScrollbarHover, ScrollbarActive, ScrollbarTrack, ImageCheckerA, ImageCheckerB, SelectionDim, StatusBarBg, StatusBarFg, StatusBarFgMuted, StatusBarHover, StatusBarBorder
    ]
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
    pub fn role(self) -> Role {
        use Token::*;
        match self {
            Ansi(0) => Role::Decorative(
                "ANSI 0 «negro» (#3A3A3A): fondo de selección de programas, no texto; 1,66:1 documentado (§8.1)",
            ),
            BgBase | BgSurface | BgRaised | BgOverlay | Selection | SelectionDim | TerminalBg | TerminalSelection | StatusBarBg | StatusBarHover | StatusOkTint
            | StatusWarnTint | StatusErrorTint | StatusInfoTint | StatusWorkingTint | StatusWaitingTint | ControlBg | ControlBgHover | ControlBgPressed => {
                Role::Background
            }
            FgPrimary | FgSecondary | FgMuted | BorderStrong | AccentBase | AccentHover | AccentOnAccent | AccentText
            | Focus | StatusOkFg | StatusWarnFg | StatusErrorFg | StatusInfoFg | StatusWorkingFg | StatusWaitingFg
            | TerminalFg | TerminalCursor | Ansi(_) | TabColor(_) | SyntaxComment | SyntaxKeyword | SyntaxString | SyntaxNumber
            | SyntaxFunction | SyntaxType | SyntaxConstant | SyntaxPunct | ControlFg | ControlBorder
            | IconFile | IconLock | IconFolder | IconFolderSpecial | IconRust | IconHtml | IconCss | IconJs | IconTs | IconPython | IconJson | IconMarkdown | IconConfig | IconShell | IconImage | IconSql | IconNative | IconGo | IconJava | IconDocker
            | GitNew | GitModified | GitDeleted | GitRenamed | GitConflict | GitIgnored
            | UsageInput | UsageOutput | UsageAnthropic | UsageGoogle | UsageOpenai | UsageOther | UsageHeat2 | UsageHeat3 | UsageHeat4
            | ScrollbarHover | ScrollbarActive | StatusBarFg | StatusBarFgMuted => Role::Foreground,
            StatusBarBorder => Role::Decorative("borde superior de la barra de estado: decoración (se funde con el fondo en VS Code)"),
            UsageHeat0 => Role::Decorative("mapa de calor: celda sin actividad (ausencia de dato; el tooltip dice «sin actividad»)"),
            UsageHeat1 => Role::Decorative("mapa de calor: nivel bajo; la intensidad exacta va en el tooltip y en «más activo»; los niveles 2-4 sí cumplen 3:1"),
            BorderSubtle => Role::Decorative("guías de sangría y divisor de cabecera: decoración (1,19:1 s/base)"),
            BorderDefault => Role::Decorative("separadores de paneles y bordes de tarjeta: decoración (1,39:1 s/base)"),
            ControlBgDisabled => Role::Decorative("control desactivado: WCAG 1.4.3/1.4.11 no exige contraste a componentes inactivos"),
            ControlFgDisabled => Role::Decorative("glifo de control desactivado: exento (componente inactivo)"),
            Scrollbar => Role::Decorative("pulgar de scroll atenuado (reposo): decoración; con hover/arrastre usa scrollbar_hover/active (≥ 3:1)"),
            ScrollbarTrack => Role::Decorative("canal de la barra, visible solo con el ratón encima: decoración (el pulgar es el control)"),
            ImageCheckerA | ImageCheckerB => Role::Decorative("ajedrezado bajo las transparencias del visor de imágenes: fondo decorativo (el contenido es la imagen)"),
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
            SelectionDim => self.selection_dim,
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
            TabColor(i) => self.tab_colors[i as usize],
            SyntaxComment => self.syntax.comment,
            SyntaxKeyword => self.syntax.keyword,
            SyntaxString => self.syntax.string,
            SyntaxNumber => self.syntax.number,
            SyntaxFunction => self.syntax.function,
            SyntaxType => self.syntax.r#type,
            SyntaxConstant => self.syntax.constant,
            SyntaxPunct => self.syntax.punct,
            Scrollbar => self.scrollbar,
            ControlBg => self.control.bg,
            ControlBgHover => self.control.bg_hover,
            ControlBgPressed => self.control.bg_pressed,
            ControlBgDisabled => self.control.bg_disabled,
            ControlFg => self.control.fg,
            ControlFgDisabled => self.control.fg_disabled,
            ControlBorder => self.control.border,
            IconFile => self.icon.file,
            IconLock => self.icon.lock,
            IconFolder => self.icon.folder,
            IconFolderSpecial => self.icon.folder_special,
            IconRust => self.icon.rust,
            IconHtml => self.icon.html,
            IconCss => self.icon.css,
            IconJs => self.icon.js,
            IconTs => self.icon.ts,
            IconPython => self.icon.python,
            IconJson => self.icon.json,
            IconMarkdown => self.icon.markdown,
            IconConfig => self.icon.config,
            IconShell => self.icon.shell,
            IconImage => self.icon.image,
            IconSql => self.icon.sql,
            IconNative => self.icon.native,
            IconGo => self.icon.go,
            IconJava => self.icon.java,
            IconDocker => self.icon.docker,
            GitNew => self.git.new,
            GitModified => self.git.modified,
            GitDeleted => self.git.deleted,
            GitRenamed => self.git.renamed,
            GitConflict => self.git.conflict,
            GitIgnored => self.git.ignored,
            UsageInput => self.usage.input,
            UsageOutput => self.usage.output,
            UsageAnthropic => self.usage.anthropic,
            UsageGoogle => self.usage.google,
            UsageOpenai => self.usage.openai,
            UsageOther => self.usage.other,
            UsageHeat0 => self.usage.heat[0],
            UsageHeat1 => self.usage.heat[1],
            UsageHeat2 => self.usage.heat[2],
            UsageHeat3 => self.usage.heat[3],
            UsageHeat4 => self.usage.heat[4],
            ScrollbarHover => self.scrollbar_hover,
            ScrollbarActive => self.scrollbar_active,
            ScrollbarTrack => self.scrollbar_track,
            ImageCheckerA => self.image.checker_a,
            ImageCheckerB => self.image.checker_b,
            StatusBarBg => self.status_bar.bg,
            StatusBarFg => self.status_bar.fg,
            StatusBarFgMuted => self.status_bar.fg_muted,
            StatusBarHover => self.status_bar.hover,
            StatusBarBorder => self.status_bar.border,
        }
    }
}
