use crate::metrics::{sc, METRICS};
use crate::*;

/// Tema VS Code (story 100, FR-82): referencia Dark+ (`#1E1E1E/#252526`, acento `#007ACC`). Donde Dark+ no cumple NFR-8
/// (S214: el contraste manda sobre la fidelidad) el tono se ajusta lo justo; los pares ajustados van en el informe.
pub static VSCODE: Theme = Theme {
    bg: Bg {
        base: 0x1E1E1E,
        surface: 0x252526,
        raised: 0x28282A,
        overlay: 0x2B2B2D,
    },
    fg: Fg {
        primary: 0xD4D4D4,
        secondary: 0xB0B0B0,
        muted: 0xA2A2A2,
    },
    border: Border {
        subtle: 0x2B2B2B,
        default: 0x3C3C3C,
        strong: 0x858585,
    },
    accent: Accent {
        base: 0x007ACC,
        hover: 0x1C97EA,
        on_accent: 0xFFFFFF,
        text: 0x499EFF,
    },
    focus: 0x479FDA,
    control: Control {
        bg: 0x3C3C3C,
        bg_hover: 0x4A4A4C,
        bg_pressed: 0x2E2E30,
        bg_disabled: 0x2A2A2B,
        fg: 0xF0F0F0,
        fg_disabled: 0x6E6E6E,
        border: 0x858585,
    },
    icon: IconColors {
        file: 0x9D9D9D,
        lock: 0x7E8794,
        folder: 0xDCB67A,
        folder_special: 0x4EC9B0,
        rust: 0xE0865C,
        html: 0xE5533D,
        css: 0x8F7AE0,
        js: 0xE8D44D,
        ts: 0x3B82D6,
        python: 0x8EC1E8,
        json: 0xCBCB41,
        markdown: 0x5FD3E8,
        config: 0xB26FC9,
        shell: 0x7BC96F,
        image: 0xE070B0,
        sql: 0xF0A8D0,
        native: 0x6A7FD6,
        go: 0x00ADD8,
        java: 0xCF5A55,
        docker: 0x1FA8F0,
    },
    git: GitColors {
        new: 0x73C991,
        modified: 0xE2C08D,
        deleted: 0xD98778,
        renamed: 0x73C991,
        conflict: 0xE87B7E,
        ignored: 0x9B9B9B,
    },
    usage: UsageColors {
        input: 0x858585,
        output: 0x3794FF,
        anthropic: 0xD9A07A,
        google: 0x7FA6CC,
        openai: 0x8DB48E,
        other: 0x909090,
        heat: [0x2A2A2B, 0x3C3C3C, 0x727272, 0xA8A8A8, 0xE6E6E6],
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
    selection: 0x1A3550,
    selection_dim: 0x1E2D3E,
    // Story 121 (FR-82): barra de estado. Oscuro/Claro = valores previos (bg.base, fg.secondary/muted); VS Code = azul con texto blanco (4,51:1).
    status_bar: StatusBar {
        bg: 0x007ACC,
        fg: 0xFFFFFF,
        fg_muted: 0xFFFFFF,
        hover: 0x0062A3,
        border: 0x007ACC,
    },
    status: Status {
        ok: sc(0x89D185, 0x313A31),
        warn: sc(0xCCA700, 0x393521),
        error: sc(0xF48771, 0x3E312F),
        info: sc(0x75BEFF, 0x2F3740),
        working: sc(0x4EC9B0, 0x2A3937),
        waiting: sc(0x479DFF, 0x293340),
    },
    // Story 115 (FR-91): colores de pestaña (rojo, naranja, amarillo, verde, turquesa, azul, violeta, rosa).
    tab_colors: [
        0xE06C75, 0xE5A25C, 0xD8C25C, 0x8DB48E, 0x5FBFB0, 0x6FA3E0, 0xB48EE0, 0xE08EBB,
    ],
    terminal: Terminal {
        fg: 0xCCCCCC,
        bg: 0x1E1E1E,
        cursor: 0xAEAFAD,
        selection: 0x1D3B55,
        ansi: [
            0x2E2E2E, 0xD75A5A, 0x0DBC79, 0xE5E510, 0x4386D0, 0xC456C4, 0x11A8CD,
            0xE5E5E5, // 0-7
            0x828282, 0xF14C4C, 0x23D18B, 0xF5F543, 0x3B8EEA, 0xD670D6, 0x29B8DB,
            0xFFFFFF, // 8-15
        ],
    },
    syntax: Syntax {
        comment: 0x88AD77,
        keyword: 0x6AA8DB,
        string: 0xCF947C,
        number: 0xB5CEA8,
        function: 0xDCDCAA,
        r#type: 0x4EC9B0,
        constant: 0x4FC1FF,
        punct: 0xA2A2A2,
    },
    scrollbar: 0x424242,
    scrollbar_hover: 0x79797F,
    scrollbar_active: 0xA0A0A6,
    scrollbar_track: 0x2A2A2B,
    image: ImageColors {
        checker_a: 0x2D2D30,
        checker_b: 0x3A3A3D,
        checker: 16.0,
    },
    scrim: Alpha {
        rgb: 0x000000,
        a: 0.55,
    },
    elevation: Elevation {
        level1: Shadow {
            y: 8.0,
            blur: 24.0,
            color: Alpha {
                rgb: 0x000000,
                a: 0.45,
            },
        },
        level2: Shadow {
            y: 16.0,
            blur: 48.0,
            color: Alpha {
                rgb: 0x000000,
                a: 0.55,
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
