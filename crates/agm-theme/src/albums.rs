//! Paletas inspiradas en las portadas. Las mezclas se resuelven al compilar,
//! nunca en el render de los controles, el editor o las celdas de terminal.
use crate::*;

struct Album {
    bg: Bg,
    fg: Fg,
    accent: Accent,
    terminal: Terminal,
    syntax: Syntax,
    tab_colors: [u32; 8],
}

/// Porcentaje del segundo color, en sRGB como los tokens de la interfaz.
const fn mix(a: u32, b: u32, percent: u32) -> u32 {
    const fn channel(a: u32, b: u32, p: u32) -> u32 {
        ((a & 255) * (100 - p) + (b & 255) * p + 50) / 100
    }
    channel(a >> 16, b >> 16, percent) << 16
        | channel(a >> 8, b >> 8, percent) << 8
        | channel(a, b, percent)
}

const fn status(fg: u32, bg: u32) -> StatusColor {
    StatusColor {
        fg,
        tint: mix(bg, fg, 12),
    }
}

impl Album {
    /// Mantiene las métricas, sombras y velos del tema de referencia.
    const fn theme(self, base: &Theme) -> Theme {
        let Self {
            bg,
            fg,
            accent,
            terminal,
            syntax,
            tab_colors,
        } = self;
        let [red, orange, yellow, green, cyan, blue, violet, pink] = tab_colors;
        let border = Border {
            subtle: mix(bg.surface, fg.primary, 12),
            default: mix(bg.surface, fg.primary, 24),
            strong: mix(bg.surface, fg.primary, 62),
        };
        let selection = mix(bg.base, accent.base, 18);
        Theme {
            bg,
            fg,
            accent,
            terminal,
            syntax,
            tab_colors,
            border,
            focus: accent.base,
            selection,
            selection_dim: mix(bg.surface, selection, 65),
            control: Control {
                bg: mix(bg.surface, fg.primary, 15),
                bg_hover: mix(bg.surface, fg.primary, 24),
                bg_pressed: mix(bg.surface, fg.primary, 8),
                bg_disabled: bg.raised,
                fg: fg.primary,
                fg_disabled: mix(bg.surface, fg.primary, 42),
                border: border.strong,
            },
            status_bar: StatusBar {
                bg: bg.base,
                fg: fg.secondary,
                fg_muted: fg.muted,
                hover: bg.raised,
                border: border.subtle,
            },
            status: Status {
                ok: status(green, bg.surface),
                warn: status(yellow, bg.surface),
                error: status(red, bg.surface),
                info: status(blue, bg.surface),
                working: status(cyan, bg.surface),
                waiting: status(orange, bg.surface),
            },
            icon: IconColors {
                file: fg.muted,
                lock: fg.secondary,
                folder: accent.base,
                folder_special: cyan,
                rust: orange,
                html: red,
                css: violet,
                js: yellow,
                ts: blue,
                python: terminal.ansi[12],
                json: terminal.ansi[10],
                markdown: terminal.ansi[14],
                config: terminal.ansi[5],
                shell: green,
                image: pink,
                sql: terminal.ansi[13],
                native: mix(blue, violet, 50),
                go: cyan,
                java: terminal.ansi[9],
                docker: terminal.ansi[4],
            },
            git: GitColors {
                new: green,
                modified: orange,
                deleted: red,
                renamed: cyan,
                conflict: pink,
                ignored: fg.muted,
            },
            usage: UsageColors {
                input: fg.muted,
                output: cyan,
                anthropic: orange,
                google: blue,
                openai: green,
                other: violet,
                heat: [
                    bg.raised,
                    mix(bg.surface, accent.base, 32),
                    mix(bg.surface, accent.base, 80),
                    accent.base,
                    accent.hover,
                ],
                ..base.usage
            },
            scrollbar: border.default,
            scrollbar_hover: border.strong,
            scrollbar_active: fg.muted,
            scrollbar_track: bg.surface,
            image: ImageColors {
                checker_a: bg.surface,
                checker_b: border.subtle,
                ..base.image
            },
            ..*base
        }
    }
}

/// Sabrina Carpenter. Marfil de las cortinas, sombras malva, cobre y carmín.
/// El marrón casi negro del vestido enmarca la barra de estado.
pub static MANS_BEST_FRIEND: Theme = Theme {
    status_bar: StatusBar {
        bg: 0x311B1A,
        fg: 0xFBFBF5,
        fg_muted: 0xF0BCAC,
        hover: 0x55302D,
        border: 0xD27C6D,
    },
    ..Album {
        bg: Bg {
            base: 0xFAF7F0,
            surface: 0xECE9EC,
            raised: 0xEDC8BB,
            overlay: 0xFFFCF8,
        },
        fg: Fg {
            primary: 0x311B1A,
            secondary: 0x4B2B2B,
            muted: 0x68474B,
        },
        accent: Accent {
            base: 0x92303B,
            hover: 0x641E2C,
            on_accent: 0xFBFBF5,
            text: 0x842331,
        },
        terminal: Terminal {
            fg: 0x321C1B,
            bg: 0xFBFBF5,
            cursor: 0x92303B,
            selection: 0xF2CFC6,
            ansi: [
                0x311B1A, 0x92303B, 0x375E47, 0x8B4E1D, 0x45567A, 0x82395C, 0x345E62, 0x533632,
                0x775559, 0xB62E3D, 0x466E4E, 0x9C4F42, 0x536597, 0x9B446D, 0x396F74, 0x211314,
            ],
        },
        syntax: Syntax {
            comment: 0x704F54,
            keyword: 0x92303B,
            string: 0x803B20,
            number: 0x704270,
            function: 0x414B71,
            r#type: 0x245650,
            constant: 0x812D54,
            punct: 0x55302D,
        },
        tab_colors: [
            0x931E2A, 0x893D27, 0x714604, 0x27573A, 0x205459, 0x384C77, 0x643F75, 0x8A2652,
        ],
    }
    .theme(&LIGHT)
};

/// Tainy. Metal grafito, pelo rosa pastel y cableado de colores eléctricos.
pub static DATA: Theme = Album {
    bg: Bg {
        base: 0x191821,
        surface: 0x24232D,
        raised: 0x333240,
        overlay: 0x302C39,
    },
    fg: Fg {
        primary: 0xFFF2EE,
        secondary: 0xE5D4DD,
        muted: 0xC3B5C5,
    },
    accent: Accent {
        base: 0xFFA3CC,
        hover: 0xFFD5E3,
        on_accent: 0x20151B,
        text: 0xFFB7D4,
    },
    terminal: Terminal {
        fg: 0xFFF0E7,
        bg: 0x13131A,
        cursor: 0xFC9BCC,
        selection: 0x50304A,
        ansi: [
            0x353441, 0xFF8284, 0x7CEAAE, 0xFFCA5C, 0x74A7FF, 0xED8ED3, 0x67DADC, 0xE5D2DD,
            0xAA99AC, 0xFFA59D, 0xB9F8AE, 0xFFE68A, 0xA5CBFF, 0xFFB3DB, 0x90F6EF, 0xFFF4EE,
        ],
    },
    syntax: Syntax {
        comment: 0xC0AFC2,
        keyword: 0xFF9BC5,
        string: 0xFFDD82,
        number: 0xC4AAFF,
        function: 0x90BFFF,
        r#type: 0x7BE6DB,
        constant: 0xFFA086,
        punct: 0xE0CCDC,
    },
    tab_colors: [
        0xFF9191, 0xFFAF71, 0xFFDF70, 0x8DE89D, 0x62E5E5, 0x8EBFFF, 0xCAAEFF, 0xFF9BCD,
    ],
}
.theme(&DARK);

/// Suei. Cielo azul tinta, ocre, verde oliva y detalles rosa empolvado.
pub static TESELIA: Theme = Album {
    bg: Bg {
        base: 0x10191F,
        surface: 0x1A262D,
        raised: 0x2C393A,
        overlay: 0x243137,
    },
    fg: Fg {
        primary: 0xFFF6DF,
        secondary: 0xE7D9C5,
        muted: 0xB8C3BD,
    },
    accent: Accent {
        base: 0xE9BC65,
        hover: 0xFFE199,
        on_accent: 0x171813,
        text: 0xF7CD79,
    },
    terminal: Terminal {
        fg: 0xFBF0DC,
        bg: 0x0B131B,
        cursor: 0xEDB0BB,
        selection: 0x43402B,
        ansi: [
            0x33393D, 0xE48E81, 0xBAC56D, 0xE9BC65, 0x8AB4DB, 0xDB97A9, 0x88C9BC, 0xDFD3BF,
            0xABAFA8, 0xF3AE99, 0xD3E18F, 0xF9D88A, 0xB6CEE8, 0xF7BCCE, 0xB3E3CE, 0xFFF3DB,
        ],
    },
    syntax: Syntax {
        comment: 0xAFBCAE,
        keyword: 0xF0A9B7,
        string: 0xCDD786,
        number: 0xF3AE89,
        function: 0xF6C772,
        r#type: 0xA7CFF1,
        constant: 0x9FDBCD,
        punct: 0xD4CAB6,
    },
    tab_colors: [
        0xF5968C, 0xF5AF79, 0xF5CD72, 0xC5D17D, 0x94D1C6, 0x92BDE9, 0xC5ABDC, 0xEFA7B4,
    ],
}
.theme(&DARK);

/// RMAND. Negro profundo con planos de cobalto y reflejos azules.
pub static MUSU: Theme = Album {
    bg: Bg {
        base: 0x070B15,
        surface: 0x121E43,
        raised: 0x182E5C,
        overlay: 0x15264E,
    },
    fg: Fg {
        primary: 0xEFF6FF,
        secondary: 0xCBDEFF,
        muted: 0xA8BEE7,
    },
    accent: Accent {
        base: 0x80ACFF,
        hover: 0xBFDAFF,
        on_accent: 0x070B15,
        text: 0xA1C6FF,
    },
    terminal: Terminal {
        fg: 0xDFEBFF,
        bg: 0x030303,
        cursor: 0x78AFFF,
        selection: 0x1D3F7C,
        ansi: [
            0x182E5C, 0xF58C9C, 0x83CDAF, 0xE8C878, 0x719EFF, 0xC39BEF, 0x67CDFA, 0xBBCFEF,
            0x95A8D2, 0xFFACB8, 0xAEF5D5, 0xFFE2A2, 0xA7CEFF, 0xDFC2FF, 0x9FE5FF, 0xF4F9FF,
        ],
    },
    syntax: Syntax {
        comment: 0xABBFDF,
        keyword: 0x97C2FF,
        string: 0x94E7D9,
        number: 0xDDC2FF,
        function: 0x73DBFF,
        r#type: 0xBBC2FF,
        constant: 0xF9CB89,
        punct: 0xBDCEF4,
    },
    tab_colors: [
        0xFF96A7, 0xFFB78F, 0xEED381, 0x89D6AE, 0x73DCF8, 0x8BB5FF, 0xC1ADFF, 0xFFAFDB,
    ],
}
.theme(&DARK);
