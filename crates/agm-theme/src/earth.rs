use crate::metrics::sc;
use crate::*;

/// Tierra. Las superficies cálidas enmarcan una terminal más neutra y oscura.
/// Conserva las métricas, sombras y velos de Oscuro.
pub static EARTH: Theme = Theme {
    bg: Bg {
        base: 0x2F2824,
        surface: 0x382F29,
        raised: 0x493C33,
        overlay: 0x40362F,
    },
    fg: Fg {
        primary: 0xF5EDE2,
        secondary: 0xD9C9BB,
        muted: 0xC0AD9F,
    },
    border: Border {
        subtle: 0x504238,
        default: 0x695548,
        strong: 0xAC9280,
    },
    accent: Accent {
        base: 0xE89D72,
        hover: 0xF6B68B,
        on_accent: 0x281A12,
        text: 0xFFBC91,
    },
    focus: 0xF1AD80,
    control: Control {
        bg: 0x514238,
        bg_hover: 0x635044,
        bg_pressed: 0x372A23,
        bg_disabled: 0x403630,
        fg: 0xF8F0E6,
        fg_disabled: 0xA89586,
        border: 0xB39A86,
    },
    icon: IconColors {
        file: 0xC7B6A6,
        lock: 0xB9B7BC,
        folder: 0xEBB97D,
        folder_special: 0x87C9B8,
        rust: 0xEB976C,
        html: 0xFE8C74,
        css: 0xBFABEF,
        js: 0xEBD078,
        ts: 0x86B8EB,
        python: 0xA7CDEE,
        json: 0xC1D68D,
        markdown: 0x86CCDA,
        config: 0xD8A6D8,
        shell: 0xAACD92,
        image: 0xF2A4C1,
        sql: 0xEFC3D6,
        native: 0xA1B1F4,
        go: 0x78C8DE,
        java: 0xEE9185,
        docker: 0x77BDEF,
    },
    git: GitColors {
        new: 0xADD198,
        modified: 0xF3BB7A,
        deleted: 0xFF9E91,
        renamed: 0x90D3D4,
        conflict: 0xF8A6C3,
        ignored: 0xC0AD9F,
    },
    usage: UsageColors {
        input: 0xB6A090,
        output: 0x87BDD9,
        anthropic: 0xE89D72,
        google: 0x9DBDEE,
        openai: 0x9EC7A1,
        other: 0xC9AFD9,
        heat: [0x463831, 0x704936, 0xC47F54, 0xE99B68, 0xFFD09B],
        ..DARK.usage
    },
    selection: 0x573C2D,
    selection_dim: 0x463730,
    status_bar: StatusBar {
        bg: 0x29231F,
        fg: 0xD9C9BB,
        fg_muted: 0xC0AD9F,
        hover: 0x493C33,
        border: 0x504238,
    },
    status: Status {
        ok: sc(0xADD198, 0x313D2F),
        warn: sc(0xF1CC80, 0x493B27),
        error: sc(0xFF9E91, 0x502F2D),
        info: sc(0xA6C9EF, 0x303944),
        working: sc(0x96D4CB, 0x2C3E3A),
        waiting: sc(0xFFB383, 0x503426),
    },
    tab_colors: [
        0xF59489, 0xF3AE72, 0xE6CB76, 0xA8CC98, 0x84CABB, 0x91B9E6, 0xC3A4E6, 0xF09FBC,
    ],
    terminal: Terminal {
        fg: 0xF0E8DE,
        bg: 0x151312,
        cursor: 0xFFB481,
        selection: 0x503929,
        ansi: [
            0x3B332E, 0xF28B80, 0x9EC68E, 0xE1B96D, 0x8AB6E4, 0xC6A2D7, 0x84C8C1, 0xD8CABD,
            0xAB998B, 0xFFACA1, 0xBDDBA6, 0xF8D38B, 0xACD3FB, 0xE3BDEB, 0xA7E1D7, 0xFFF7ED,
        ],
    },
    syntax: Syntax {
        comment: 0xC0AD9F,
        keyword: 0xD5B5E9,
        string: 0xB9D59F,
        number: 0xF3C581,
        function: 0xA3CCF2,
        r#type: 0x99D6CC,
        constant: 0xFFAD92,
        punct: 0xD0BCAB,
    },
    scrollbar: 0x6D5A4C,
    scrollbar_hover: 0xAA8F79,
    scrollbar_active: 0xD3AF92,
    scrollbar_track: 0x312923,
    image: ImageColors {
        checker_a: 0x3D332C,
        checker_b: 0x53443A,
        ..DARK.image
    },
    ..DARK
};
