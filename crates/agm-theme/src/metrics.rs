//! Métricas compartidas por todos los temas (S276): fuentes, escala, espaciado, radios, alturas, anchuras, bordes y
//! movimiento. Cada tema escribe `Theme { colores…, ..METRICS }`: las métricas no pueden divergir. Los campos de color de
//! `METRICS` son un centinela (magenta) que ningún tema debe dejar sin sobrescribir (lo comprueba un test).
use crate::*;

/// Centinela de color no definido.
pub(crate) const PH: u32 = 0xFF00FF;

pub(crate) const fn sc(fg: u32, tint: u32) -> StatusColor {
    StatusColor { fg, tint }
}

pub(crate) const METRICS: Theme = Theme {
    bg: Bg {
        base: PH,
        surface: PH,
        raised: PH,
        overlay: PH,
    },
    fg: Fg {
        primary: PH,
        secondary: PH,
        muted: PH,
    },
    border: Border {
        subtle: PH,
        default: PH,
        strong: PH,
    },
    accent: Accent {
        base: PH,
        hover: PH,
        on_accent: PH,
        text: PH,
    },
    focus: PH,
    // FR-44 (S102): superficie un escalón MÁS CLARA que overlay (#262626) y trazo ≥ 3:1 sobre todas las superficies.
    control: Control {
        bg: PH,
        bg_hover: PH,
        bg_pressed: PH,
        bg_disabled: PH,
        fg: PH,
        fg_disabled: PH,
        border: PH,
    },
    // FR-40 (S101): color por familia de archivo; todos >= 3:1 sobre surface, raised (hover) y selection.
    icon: IconColors {
        file: PH,
        lock: PH,
        folder: PH,
        folder_special: PH,
        rust: PH,
        html: PH,
        css: PH,
        js: PH,
        ts: PH,
        python: PH,
        json: PH,
        markdown: PH,
        config: PH,
        shell: PH,
        image: PH,
        sql: PH,
        native: PH,
        go: PH,
        java: PH,
        docker: PH,
    },
    // FR-48 (S125): estado git estilo VS Code; texto >= 4,5:1 sobre surface, raised (hover) y selection.
    git: GitColors {
        new: PH,
        modified: PH,
        deleted: PH,
        renamed: PH,
        conflict: PH,
        ignored: PH,
    },
    // FR-46 (S92): series y mapa de calor del panel de uso; barras >= 3:1 sobre surface y base (heat 0 y 1: decorativos).
    usage: UsageColors {
        input: PH,
        output: PH,
        anthropic: PH,
        google: PH,
        openai: PH,
        other: PH,
        heat: [PH, PH, PH, PH, PH],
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
    selection: PH,
    selection_dim: PH,
    // Story 121 (FR-82): barra de estado. Oscuro/Claro = valores previos (bg.base, fg.secondary/muted); VS Code = azul con texto blanco (4,51:1).
    status_bar: StatusBar {
        bg: PH,
        fg: PH,
        fg_muted: PH,
        hover: PH,
        border: PH,
    },
    tab_colors: [PH; 8],
    status: Status {
        ok: sc(PH, PH),
        warn: sc(PH, PH),
        error: sc(PH, PH),
        info: sc(PH, PH),
        working: sc(PH, PH),
        // Beige aprobado (S43): «aquí y ahora».
        waiting: sc(PH, PH),
    },
    terminal: Terminal {
        fg: PH,
        bg: PH,
        cursor: PH,
        // Antes #3D3028: dejaba fg.muted/syntax.comment/punct a 3,98:1; misma familia, 18 % más oscuro (4,54:1).
        selection: PH,
        ansi: [
            PH, PH, PH, PH, PH, PH, PH, PH, // 0-7
            PH, PH, PH, PH, PH, PH, PH, PH, // 8-15
        ],
    },
    syntax: Syntax {
        comment: PH,
        keyword: PH,
        string: PH,
        number: PH,
        function: PH,
        r#type: PH,
        constant: PH,
        punct: PH,
    },
    scrollbar: PH,
    // Story 69 (FR-51): pulgar pleno/arrastrado >= 3:1 sobre surface (árbol) y terminal.bg (visor, terminal); canal tenue.
    scrollbar_hover: PH,
    scrollbar_active: PH,
    scrollbar_track: PH,
    // Story 74 (FR-55): ajedrezado tenue bajo las transparencias (decorativo; la imagen es el contenido).
    image: ImageColors {
        checker_a: PH,
        checker_b: PH,
        checker: 16.0,
    },
    scrim: Alpha { rgb: PH, a: 0.55 },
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
            color: Alpha { rgb: PH, a: 0.45 },
        },
        level2: Shadow {
            y: 16.0,
            blur: 48.0,
            color: Alpha { rgb: PH, a: 0.55 },
        },
    },
    motion: Motion {
        fast_ms: 110,
        base_ms: 140,
        ease_out: (0.22, 0.61, 0.36, 1.0),
        fade_delay_ms: 1000,
    },
    empty: EmptyState {
        column: 360.0,
        mark: 48.0,
        dim: Alpha { rgb: PH, a: 0.45 },
    },
};
