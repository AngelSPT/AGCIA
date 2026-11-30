use crate::metrics::{sc, METRICS};
use crate::*;

/// Tema claro (story 100, FR-82): fondos `#FFFFFF/#F3F3F3`, texto oscuro y acentos de marca oscurecidos. Todo par se
/// verifica en `tests/contrast.rs` (NFR-8); lo que quedó ajustado respecto al tono de partida se documenta en el informe.
pub static LIGHT: Theme = Theme {
    bg: Bg {
        base: 0xFFFFFF,
        surface: 0xF3F3F3,
        raised: 0xE8E8E8,
        overlay: 0xFAFAFA,
    },
    fg: Fg {
        primary: 0x1F1F1F,
        secondary: 0x4D4D4D,
        muted: 0x616161,
    },
    border: Border {
        subtle: 0xEBEBEB,
        default: 0xDADADA,
        strong: 0x767676,
    },
    accent: Accent {
        base: 0x964D26,
        hover: 0x7E3F1D,
        on_accent: 0xFFFFFF,
        text: 0x964D26,
    },
    focus: 0x964D26,
    control: Control {
        bg: 0xDCDCDC,
        bg_hover: 0xCFCFCF,
        bg_pressed: 0xC2C2C2,
        bg_disabled: 0xEFEFEF,
        fg: 0x1F1F1F,
        fg_disabled: 0x8C8C8C,
        border: 0x6E6E6E,
    },
    icon: IconColors {
        file: 0x6E6E6E,
        lock: 0x5F6B7A,
        folder: 0x9A6B00,
        folder_special: 0x00796B,
        rust: 0xC2410C,
        html: 0xD13F26,
        css: 0x6B4FD1,
        js: 0x8F7A00,
        ts: 0x1F6FBF,
        python: 0x2F73A8,
        json: 0x5B7F00,
        markdown: 0x0E7490,
        config: 0x8E44AD,
        shell: 0x2E7D32,
        image: 0xC2307A,
        sql: 0xB0386F,
        native: 0x4A5FC1,
        go: 0x00799E,
        java: 0xB03A35,
        docker: 0x0B73C2,
    },
    git: GitColors {
        new: 0x2C763B,
        modified: 0x8F5300,
        deleted: 0xB3261E,
        renamed: 0x00706F,
        conflict: 0xB01E5C,
        ignored: 0x616161,
    },
    usage: UsageColors {
        input: 0x767676,
        output: 0x1F6FD0,
        anthropic: 0x964D26,
        google: 0x3F7CAC,
        openai: 0x4F8A55,
        other: 0x767676,
        heat: [0xF0F0F0, 0xCFCFCF, 0x767676, 0x4D4D4D, 0x1F1F1F],
        chart_h: 132.0,
        spark_h: 28.0,
        heat_row_h: 14.0,
        heat_label_w: 16.0,
        bar_h: 6.0,
        bar_w: 160.0,
        num_w: 72.0,
        card_min: 200.0,
        section_min: 320.0,
        dot: 8.0,
        max_w: 1280.0,
    },
    selection: 0xF2E7E1,
    selection_dim: 0xF2EAE6,
    // Story 121 (FR-82): barra de estado. Oscuro/Claro = valores previos (bg.base, fg.secondary/muted); VS Code = azul con texto blanco (4,51:1).
    status_bar: StatusBar {
        bg: 0xFFFFFF,
        fg: 0x4D4D4D,
        fg_muted: 0x616161,
        hover: 0xE8E8E8,
        border: 0xEBEBEB,
    },
    status: Status {
        ok: sc(0x2A722E, 0xDBE4DB),
        warn: sc(0x8A5A00, 0xE6E1D6),
        error: sc(0xB3261E, 0xEBDAD9),
        info: sc(0x0F5FA8, 0xD8E1EA),
        working: sc(0x00706A, 0xD6E3E3),
        waiting: sc(0x964D26, 0xE8DFDA),
    },
    // Story 115 (FR-91): colores de pestaña (rojo, naranja, amarillo, verde, turquesa, azul, violeta, rosa).
    tab_colors: [
        0xC62F3B, 0xB04F00, 0x806400, 0x2E7D32, 0x00796B, 0x1F5FBF, 0x7B3FB5, 0xB02A78,
    ],
    terminal: Terminal {
        fg: 0x1F1F1F,
        bg: 0xFFFFFF,
        cursor: 0x964D26,
        selection: 0xEEE0D8,
        ansi: [
            0x2B2B2B, 0xC62828, 0x2E7D32, 0x8A6D00, 0x1F5FBF, 0x9C2BA8, 0x00728A,
            0x5A5A5A, // 0-7
            0x6B6B6B, 0xD32F2F, 0x388E3C, 0x9A7700, 0x1976D2, 0xAB47BC, 0x00838F,
            0x3A3A3A, // 8-15
        ],
    },
    syntax: Syntax {
        comment: 0x00700F,
        keyword: 0xA800D2,
        string: 0xA31515,
        number: 0x08734C,
        function: 0x795E26,
        r#type: 0x216D84,
        constant: 0x0067B2,
        punct: 0x616161,
    },
    scrollbar: 0xC8C8C8,
    scrollbar_hover: 0x767676,
    scrollbar_active: 0x5A5A5A,
    scrollbar_track: 0xEFEFEF,
    image: ImageColors {
        checker_a: 0xFFFFFF,
        checker_b: 0xE6E6E6,
        checker: 16.0,
    },
    scrim: Alpha {
        rgb: 0x000000,
        a: 0.35,
    },
    elevation: Elevation {
        level1: Shadow {
            y: 8.0,
            blur: 24.0,
            color: Alpha {
                rgb: 0x000000,
                a: 0.18,
            },
        },
        level2: Shadow {
            y: 16.0,
            blur: 48.0,
            color: Alpha {
                rgb: 0x000000,
                a: 0.22,
            },
        },
    },
    empty: EmptyState {
        column: 360.0,
        mark: 48.0,
        dim: Alpha {
            rgb: 0x000000,
            a: 0.35,
        },
    },
    ..METRICS
};
