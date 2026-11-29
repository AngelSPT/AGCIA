use crate::*;

const fn sc(fg: u32, tint: u32) -> StatusColor {
    StatusColor { fg, tint }
}

/// Tema oscuro de v1 (valores de `docs/ux-direccion-visual.md` §2–§4).
pub static DARK: Theme = Theme {
    bg: Bg {
        base: 0x111111,
        surface: 0x171717,
        raised: 0x1E1E1E,
        overlay: 0x262626,
    },
    fg: Fg {
        primary: 0xEDEDED,
        secondary: 0xB4B4B4,
        muted: 0x909090,
    },
    border: Border {
        subtle: 0x222222,
        default: 0x2E2E2E,
        strong: 0x6E6E6E,
    },
    accent: Accent {
        base: 0xD9A07A,
        hover: 0xE6B895,
        on_accent: 0x111111,
        text: 0xD9A07A,
    },
    focus: 0xD9A07A,
    // FR-44 (S102): superficie un escalón MÁS CLARA que overlay (#262626) y trazo ≥ 3:1 sobre todas las superficies.
    control: Control {
        bg: 0x3A3A3A,
        bg_hover: 0x474747,
        bg_pressed: 0x2B2B2B,
        bg_disabled: 0x1E1E1E,
        fg: 0xF2F2F2,
        fg_disabled: 0x6E6E6E,
        border: 0x808080,
    },
    // FR-40 (S101): color por familia de archivo; todos >= 3:1 sobre surface, raised (hover) y selection.
    icon: IconColors {
        file: 0x9A9A9A,
        lock: 0x7E8794,
        folder: 0xC8A165,
        folder_special: 0x4DB6AC,
        rust: 0xE0865C,
        html: 0xE5533D,
        css: 0x8F7AE0,
        js: 0xE8D44D,
        ts: 0x3B82D6,
        python: 0x8EC1E8,
        json: 0xA9C25D,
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
    // FR-48 (S125): estado git estilo VS Code; texto >= 4,5:1 sobre surface, raised (hover) y selection.
    git: GitColors {
        new: 0x73C991,
        modified: 0xE5A04B,
        deleted: 0xE5786D,
        renamed: 0x5FC8D0,
        conflict: 0xF0749E,
        ignored: 0x949494,
    },
    // FR-46 (S92): series y mapa de calor del panel de uso; barras >= 3:1 sobre surface y base (heat 0 y 1: decorativos).
    usage: UsageColors {
        input: 0x7A7A7A,
        output: 0x5B9BF0,
        anthropic: 0xD9A07A,
        google: 0x7FA6CC,
        openai: 0x8DB48E,
        other: 0x909090,
        heat: [0x1F1F1F, 0x3A3A3A, 0x6E6E6E, 0xA8A8A8, 0xE6E6E6],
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
    selection: 0x2D2520,
    selection_dim: 0x28211D,
    status: Status {
        ok: sc(0x8DB48E, 0x252A25),
        warn: sc(0xD8B45C, 0x2E2A1F),
        error: sc(0xE07A6E, 0x2F2321),
        info: sc(0x7FA6CC, 0x23282D),
        working: sc(0x8FB3B0, 0x252A29),
        // Beige aprobado (S43): «aquí y ahora».
        waiting: sc(0xD9A07A, 0x2E2723),
    },
    terminal: Terminal {
        fg: 0xEDEDED,
        bg: 0x111111,
        cursor: 0xD9A07A,
        // Antes #3D3028: dejaba fg.muted/syntax.comment/punct a 3,98:1; misma familia, 18 % más oscuro (4,54:1).
        selection: 0x322721,
        ansi: [
            0x3A3A3A, 0xE07A6E, 0x8DB48E, 0xD8B45C, 0x7FA6CC, 0xB99BC9, 0x7FB5B0,
            0xC8C8C8, // 0-7
            0x737373, 0xEE9488, 0xA6C9A6, 0xE6C77E, 0x9BBCDB, 0xCDB4DA, 0x9CCBC6,
            0xEDEDED, // 8-15
        ],
    },
    syntax: Syntax {
        comment: 0x909090,
        keyword: 0xB7A3D1,
        string: 0xA3BE8C,
        number: 0xD6B27A,
        function: 0x8FB3D9,
        r#type: 0x8FB3B0,
        constant: 0xE0907F,
        punct: 0x909090,
    },
    scrollbar: 0x3A3A3A,
    // Story 69 (FR-51): pulgar pleno/arrastrado >= 3:1 sobre surface (árbol) y terminal.bg (visor, terminal); canal tenue.
    scrollbar_hover: 0x6E6E6E,
    scrollbar_active: 0x8C8C8C,
    scrollbar_track: 0x1F1F1F,
    // Story 74 (FR-55): ajedrezado tenue bajo las transparencias (decorativo; la imagen es el contenido).
    image: ImageColors {
        checker_a: 0x262626,
        checker_b: 0x333333,
        checker: 16.0,
    },
    scrim: Alpha {
        rgb: 0x000000,
        a: 0.55,
    },
    fonts: Fonts {
        ui: "Space Grotesk",
        mono: "JetBrainsMonoNL Nerd Font Mono",
        mono_advance: 0.6,
    },
    text: TypeScale {
        xs: TextStyle {
            size: 11.0,
            line: 16.0,
            weight: 400,
        },
        sm: TextStyle {
            size: 12.0,
            line: 18.0,
            weight: 400,
        },
        base: TextStyle {
            size: 13.0,
            line: 20.0,
            weight: 400,
        },
        md: TextStyle {
            size: 14.0,
            line: 22.0,
            weight: 500,
        },
        lg: TextStyle {
            size: 16.0,
            line: 24.0,
            weight: 500,
        },
        xl: TextStyle {
            size: 20.0,
            line: 28.0,
            weight: 700,
        },
        terminal: TextStyle {
            size: 13.0,
            line: 18.0,
            weight: 400,
        },
    },
    space: Space {
        s1: 4.0,
        s2: 8.0,
        s3: 12.0,
        s4: 16.0,
        s5: 24.0,
        s6: 32.0,
    },
    radii: Radii {
        sm: 4.0,
        md: 6.0,
        lg: 10.0,
        thumb: 3.0,
    },
    heights: Heights {
        tab_bar: 36.0,
        tab: 28.0,
        status_bar: 24.0,
        tree_row: 24.0,
        palette_row: 28.0,
        palette_field: 44.0,
        session_row: 28.0,
        button: 28.0,
        viewer_header: 32.0,
        pane_header: 28.0,
        icon_button: 24.0,
        checkbox: 14.0,
        title_bar: 32.0,
        hit_min: 24.0,
        menu_max: 420.0,
        scrollbar_thumb_min: 24.0,
    },
    widths: Widths {
        tab_min: 120.0,
        tab_max: 200.0,
        tree: 240.0,
        palette: 560.0,
        dialog: 400.0,
        palette_top: 0.15,
        icon: 14.0,
        icon_glyph: 18.0,
        card_min: 320.0,
        card_max: 420.0,
        badge_min: 48.0,
        badge_max: 200.0,
        window_button: 46.0,
        window_glyph: 10.0,
        term_list: 176.0,
        menu: 380.0,
        menu_name: 0.4,
        ctx_menu: 232.0,
        scrollbar: 6.0,
        scrollbar_hover: 10.0,
    },
    borders: Borders {
        hairline: 1.0,
        marker: 2.0,
        glyph: 1.5,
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
    motion: Motion {
        fast_ms: 90,
        base_ms: 150,
        ease_out: (0.0, 0.0, 0.2, 1.0),
        fade_delay_ms: 1000,
    },
    empty: EmptyState {
        column: 360.0,
        mark: 48.0,
        dim: Alpha {
            rgb: 0x000000,
            a: 0.45,
        },
    },
};

/// El único tema de v1.
pub fn dark() -> &'static Theme {
    &DARK
}
