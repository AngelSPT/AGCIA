//! Sistema visual de AGCIA como datos puros (arquitectura §8.1, `docs/ux-direccion-visual.md`).
//!
//! Sin dependencias ni `gpui`: permite el test de contraste (NFR-8) y el de literales (NFR-9) sin abrir
//! ventana, y que `agm-core` construya el tema de `syntect` sin depender de la UI. v1 entrega solo el
//! tema oscuro (S32/S43); la story 100 añade Claro y VS Code. v1.7 (story 99): tema ACTIVO conmutable (`active()`, `set_active`, `generation()`); `dark()` queda
//! solo para tests y ejemplos (S275). Los colores son `u32` RGB (`0xRRGGBB`).

mod clay;
mod contrast;
mod dark;
mod light;
mod metrics;
mod token;
mod vscode;

pub use clay::CLAY;
pub use contrast::{contrast, luminance, Min, Pair, PAIRS, WHITE};
pub use dark::{dark, DARK};
pub use light::LIGHT;
pub use token::{Role, Token};
pub use vscode::VSCODE;

use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};

/// Identificador de un tema registrado: Oscuro (el normal), Claro, VS Code (story 100) y Arcilla. `Test` existe solo
/// en los tests (y con la feature `test-theme`) para probar la conmutación (S273); va siempre el último.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ThemeId {
    Dark = 0,
    Light = 1,
    VsCode = 2,
    Clay = 3,
    #[cfg(any(test, feature = "test-theme"))]
    Test = 4,
}

impl ThemeId {
    /// Los temas de producción, en el orden de `BUILTIN`.
    pub const ALL: [ThemeId; 4] = [
        ThemeId::Dark,
        ThemeId::Light,
        ThemeId::VsCode,
        ThemeId::Clay,
    ];

    fn from_u8(v: u8) -> ThemeId {
        match v {
            1 => ThemeId::Light,
            2 => ThemeId::VsCode,
            3 => ThemeId::Clay,
            #[cfg(any(test, feature = "test-theme"))]
            4 => ThemeId::Test,
            _ => ThemeId::Dark,
        }
    }
}

/// Los cuatro temas reales, indexados por `ThemeId as usize`. Los tests de contraste/literales/paridad recorren ESTA
/// lista (no `THEMES`, que con la feature `test-theme` lleva además el tema de prueba, ilegible a propósito).
pub static BUILTIN: [&Theme; 4] = [&DARK, &LIGHT, &VSCODE, &CLAY];

/// Temas registrados, indexados por `ThemeId as usize`.
#[cfg(not(any(test, feature = "test-theme")))]
pub static THEMES: [&Theme; 4] = BUILTIN;
#[cfg(any(test, feature = "test-theme"))]
pub static THEMES: [&Theme; 5] = [&DARK, &LIGHT, &VSCODE, &CLAY, &test_theme::ALT];

#[cfg(any(test, feature = "test-theme"))]
mod test_theme {
    use super::*;
    /// Cuarto tema, solo de prueba: el Oscuro con otros colores de terminal.
    pub static ALT: Theme = Theme {
        terminal: Terminal {
            fg: 0x010203,
            bg: 0x040506,
            cursor: 0x070809,
            selection: 0x0A0B0C,
            ansi: [0x0D0E0F; 16],
        },
        ..DARK
    };
}

static ACTIVE: AtomicU8 = AtomicU8::new(ThemeId::Dark as u8);
static GEN: AtomicU64 = AtomicU64::new(0);

/// Tema activo. Una carga atómica `Relaxed` + indexado: sin lock ni asignación (apto para el camino caliente).
#[inline]
pub fn active() -> &'static Theme {
    THEMES[usize::from(ACTIVE.load(Ordering::Relaxed)).min(THEMES.len() - 1)]
}

/// Identificador del tema activo.
pub fn active_id() -> ThemeId {
    ThemeId::from_u8(ACTIVE.load(Ordering::Relaxed))
}

/// Activa un tema. Devuelve `false` (y no sube la generación) si ya era el activo.
pub fn set_active(id: ThemeId) -> bool {
    let prev = ACTIVE.swap(id as u8, Ordering::AcqRel);
    if prev == id as u8 {
        return false;
    }
    GEN.fetch_add(1, Ordering::AcqRel);
    true
}

/// Generación del tema: sube una vez por cada cambio efectivo. Las cachés con color resuelto la comparan para invalidarse.
#[inline]
pub fn generation() -> u64 {
    GEN.load(Ordering::Acquire)
}

/// Serializa los tests (de este crate) que cambian el tema global.
#[cfg(test)]
pub(crate) static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    /// Story 121: Oscuro conserva la barra de estado de antes (bg.base, fg.secondary/muted, borde subtle); Claro armoniza con
    /// `bg.surface` (`#F0EEE6`); VS Code es `#007ACC` con texto blanco >= 4,5:1; ningún tema deja el centinela magenta.
    #[test]
    fn barra_de_estado_paridad_y_vscode_azul() {
        assert_eq!(DARK.status_bar.bg, DARK.bg.base);
        assert_eq!(DARK.status_bar.fg, DARK.fg.secondary);
        assert_eq!(DARK.status_bar.fg_muted, DARK.fg.muted);
        assert_eq!(DARK.status_bar.hover, DARK.bg.raised);
        assert_eq!(DARK.status_bar.border, DARK.border.subtle);
        assert_eq!(LIGHT.status_bar.bg, LIGHT.bg.surface);
        assert_eq!(LIGHT.status_bar.hover, LIGHT.bg.raised);
        assert_eq!(VSCODE.status_bar.bg, 0x007ACC);
        assert_eq!(VSCODE.status_bar.fg, 0xFFFFFF);
        assert!(contrast(VSCODE.status_bar.fg, VSCODE.status_bar.bg) >= 4.5);
        for t in BUILTIN {
            let sb = t.status_bar;
            for v in [sb.bg, sb.fg, sb.fg_muted, sb.hover, sb.border] {
                assert_ne!(v, 0xFF00FF);
            }
        }
    }

    #[test]
    fn solo_oscuro_registrado_set_active_es_idempotente() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_active(ThemeId::Dark);
        let g = generation();
        assert!(std::ptr::eq(active(), &DARK));
        assert!(!set_active(ThemeId::Dark));
        assert_eq!(generation(), g);
        assert_eq!(active_id(), ThemeId::Dark);
    }

    #[test]
    fn conmutar_sube_la_generacion_una_vez_y_cambia_los_colores() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_active(ThemeId::Dark);
        let g = generation();
        let h = std::thread::spawn(|| set_active(ThemeId::Test));
        assert!(h.join().unwrap());
        assert_eq!(generation(), g + 1);
        assert_eq!(active_id(), ThemeId::Test);
        assert_eq!(active().terminal.bg, 0x040506);
        assert_eq!(active().terminal.ansi[3], 0x0D0E0F);
        assert!(!set_active(ThemeId::Test));
        assert_eq!(generation(), g + 1);
        assert!(set_active(ThemeId::Dark));
        assert_eq!(generation(), g + 2);
        assert!(std::ptr::eq(active(), &DARK));
    }

    #[test]
    fn los_cuatro_temas_reales_estan_registrados_y_se_pueden_activar() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(BUILTIN.len(), ThemeId::ALL.len());
        set_active(ThemeId::Dark);
        for id in ThemeId::ALL {
            assert!(std::ptr::eq(THEMES[id as usize], BUILTIN[id as usize]));
            set_active(id);
            assert_eq!(active_id(), id);
            assert!(std::ptr::eq(active(), BUILTIN[id as usize]));
        }
        // Los cuatro son distintos entre sí (fondo y acento).
        let (d, l, v, c) = (&DARK, &LIGHT, &VSCODE, &CLAY);
        assert!(
            d.bg.base != l.bg.base
                && l.bg.base != v.bg.base
                && d.bg.base != v.bg.base
                && c.bg.base != d.bg.base
                && c.bg.base != l.bg.base
                && c.bg.base != v.bg.base
        );
        assert!(
            d.accent.base != v.accent.base
                && d.accent.base != l.accent.base
                && c.accent.base != d.accent.base
                && c.accent.base != l.accent.base
                && c.accent.base != v.accent.base
        );
        // Referencias de cada tema: Claro Claude Desktop (#FAF9F5 / #F0EEE6 / terracota #B8532A), VS Code Dark+ (#1E1E1E / #252526 / acento azul #007ACC), Arcilla cálido.
        assert_eq!(
            (l.bg.base, l.bg.surface, l.accent.base),
            (0xFAF9F5, 0xF0EEE6, 0xB8532A)
        );
        assert_eq!(
            (v.bg.base, v.bg.surface, v.accent.base),
            (0x1E1E1E, 0x252526, 0x007ACC)
        );
        assert_eq!(
            (c.bg.base, c.bg.surface, c.accent.base),
            (0xECDBC8, 0xE0C8B0, 0x7D3A18)
        );
        set_active(ThemeId::Dark);
    }

    #[test]
    fn la_huella_de_dark_no_cambia() {
        assert_eq!(
            (
                DARK.bg.base,
                DARK.bg.surface,
                DARK.bg.raised,
                DARK.bg.overlay
            ),
            (0x111111, 0x171717, 0x1E1E1E, 0x262626)
        );
        assert_eq!(
            (DARK.accent.base, DARK.terminal.bg, DARK.terminal.selection),
            (0xD9A07A, 0x111111, 0x322721)
        );
    }

    #[test]
    fn metricas_compartidas_y_sin_centinelas() {
        for t in THEMES {
            assert_eq!(format!("{:?}", t.fonts), format!("{:?}", DARK.fonts));
            assert_eq!(format!("{:?}", t.text), format!("{:?}", DARK.text));
            assert_eq!(format!("{:?}", t.space), format!("{:?}", DARK.space));
            assert_eq!(format!("{:?}", t.radii), format!("{:?}", DARK.radii));
            assert_eq!(format!("{:?}", t.heights), format!("{:?}", DARK.heights));
            assert_eq!(format!("{:?}", t.widths), format!("{:?}", DARK.widths));
            assert_eq!(format!("{:?}", t.borders), format!("{:?}", DARK.borders));
            assert_eq!(format!("{:?}", t.motion), format!("{:?}", DARK.motion));
        }
        // Ningún color de NINGÚN tema registrado quedó con el centinela de METRICS (QA 99: antes solo se miraba DARK).
        for (i, t) in THEMES.iter().enumerate() {
            let dbg = format!("{:?}", t);
            assert!(
                !dbg.contains(&metrics::PH.to_string()),
                "tema {i}: color sin sobrescribir (centinela)"
            );
        }
    }
}

/// Color con opacidad (scrim, sombras): RGB más alfa en `0.0..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Alpha {
    pub rgb: u32,
    pub a: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct Bg {
    pub base: u32,
    pub surface: u32,
    pub raised: u32,
    pub overlay: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct Fg {
    pub primary: u32,
    pub secondary: u32,
    pub muted: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct Border {
    /// Decorativo (guías, divisor de cabecera): exento de NFR-8.
    pub subtle: u32,
    /// Decorativo (separadores, tarjetas): exento de NFR-8.
    pub default: u32,
    /// Controles (botones, campos, chips): componente, ≥ 3:1.
    pub strong: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct Accent {
    pub base: u32,
    pub hover: u32,
    pub on_accent: u32,
    /// Solo sobre fondos oscuros. Prohibido sobre blanco (≈ 2,3:1).
    pub text: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct StatusColor {
    pub fg: u32,
    /// `fg` al 12 % sobre `bg.surface`, precalculado.
    pub tint: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct StatusBar {
    pub bg: u32,
    pub fg: u32,
    pub fg_muted: u32,
    pub hover: u32,
    /// Borde superior (decorativo): se funde con `bg` si el tema pinta la barra con color propio.
    pub border: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct Status {
    pub ok: StatusColor,
    pub warn: StatusColor,
    pub error: StatusColor,
    pub info: StatusColor,
    pub working: StatusColor,
    pub waiting: StatusColor,
}

/// Controles accionables (FR-44, S102): superficie y trazo MÁS CLAROS que las superficies estáticas para que un
/// botón se distinga de su cabecera. Hover/pressed son tokens propios (no se mezclan en ejecución).
#[derive(Debug, Clone, Copy)]
pub struct Control {
    pub bg: u32,
    pub bg_hover: u32,
    pub bg_pressed: u32,
    /// Desactivado: exento de contraste (WCAG 1.4.3 no aplica a componentes inactivos), pero distinguible del reposo.
    pub bg_disabled: u32,
    pub fg: u32,
    pub fg_disabled: u32,
    /// Borde/trazo del botón: ≥ 3:1 sobre las superficies adyacentes.
    pub border: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct Terminal {
    pub fg: u32,
    pub bg: u32,
    pub cursor: u32,
    /// Texto seleccionado en terminal/visor (acento al 22 %).
    pub selection: u32,
    pub ansi: [u32; 16],
}

#[derive(Debug, Clone, Copy)]
pub struct Syntax {
    pub comment: u32,
    pub keyword: u32,
    pub string: u32,
    pub number: u32,
    pub function: u32,
    pub r#type: u32,
    pub constant: u32,
    pub punct: u32,
}

/// Una entrada de la escala tipográfica: tamaño y alto de línea en px lógicos, y peso.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub line: f32,
    pub weight: u16,
}

#[derive(Debug, Clone, Copy)]
pub struct Fonts {
    /// Familia de la interfaz.
    pub ui: &'static str,
    /// Familia de código, etiquetas técnicas y terminal.
    pub mono: &'static str,
    /// Avance de un carácter de la familia mono en em (JetBrains Mono: 0,6): da el ancho de columna del visor.
    pub mono_advance: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct TypeScale {
    pub xs: TextStyle,
    pub sm: TextStyle,
    pub base: TextStyle,
    pub md: TextStyle,
    pub lg: TextStyle,
    pub xl: TextStyle,
    /// Terminal: tamaño 13 y celda de 18 px (geometría).
    pub terminal: TextStyle,
}

#[derive(Debug, Clone, Copy)]
pub struct Space {
    pub s1: f32,
    pub s2: f32,
    pub s3: f32,
    pub s4: f32,
    pub s5: f32,
    pub s6: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct Radii {
    pub sm: f32,
    pub md: f32,
    pub lg: f32,
    /// Pulgar de la barra de desplazamiento.
    pub thumb: f32,
}

/// Alturas de componentes en px lógicos.
#[derive(Debug, Clone, Copy)]
pub struct Heights {
    pub tab_bar: f32,
    pub tab: f32,
    pub status_bar: f32,
    pub tree_row: f32,
    pub palette_row: f32,
    pub palette_field: f32,
    pub session_row: f32,
    pub button: f32,
    pub viewer_header: f32,
    /// Cabecera de cada panel de terminal (maqueta `Workspace`).
    pub pane_header: f32,
    /// Botón de icono (× de pestaña, «+»): cuadrado.
    pub icon_button: f32,
    /// Casilla de verificación (lado).
    pub checkbox: f32,
    /// Barra de título propia (S54, story 38), encima de la barra de pestañas.
    pub title_bar: f32,
    /// Área de clic mínima de un control accionable (FR-44: ≥ 24×24 px).
    pub hit_min: f32,
    /// Alto máximo del desplegable «Archivo» (story 44): más allá, la lista se desplaza.
    pub menu_max: f32,
    /// Largo mínimo del pulgar de la barra de desplazamiento (story 69, FR-51: mínimo táctil razonable).
    pub scrollbar_thumb_min: f32,
}

/// Anchuras de componentes en px lógicos (`docs/ux-direccion-visual.md` §5).
#[derive(Debug, Clone, Copy)]
pub struct Widths {
    pub tab_min: f32,
    pub tab_max: f32,
    pub tree: f32,
    pub palette: f32,
    pub dialog: f32,
    /// Posición vertical de la paleta como fracción del alto de la ventana (UX §5: 15 %).
    pub palette_top: f32,
    /// Lado de la caja del icono de tipo del árbol y de la lupa de la paleta (UX §5: 14).
    pub icon: f32,
    /// Tamaño de fuente del glifo del icono de tipo: la Nerd Font *Mono* encoge los glifos a una celda, así que se pinta
    /// mayor que la caja para igualar el trazo de la maqueta (QA 25 D2).
    pub icon_glyph: f32,
    /// Ancho mínimo y máximo de una tarjeta del panel global (UX §5: 320–420).
    pub card_min: f32,
    pub card_max: f32,
    /// Ancho mínimo y máximo de la insignia de `agf` de la tarjeta del Panel (FR-31, S66): el nombre manda, la insignia cede.
    pub badge_min: f32,
    pub badge_max: f32,
    /// Ancho de cada botón de ventana de la barra de título (minimizar, maximizar/restaurar, cerrar; S54).
    pub window_button: f32,
    /// Lado de la caja de los glifos de esos botones (S54).
    pub window_glyph: f32,
    /// Ancho de la columna de lista de terminales (story 41, FR-28, S63): aparece con 2 o más terminales en la pestaña.
    pub term_list: f32,
    /// Ancho del desplegable «Archivo» de la barra de título (story 44, S70).
    pub menu: f32,
    /// Fracción del ancho de una fila del desplegable que puede ocupar el nombre de la carpeta (el resto, la ruta atenuada).
    pub menu_name: f32,
    /// Ancho del menú contextual del árbol (story 47, FR-35).
    pub ctx_menu: f32,
    /// Grosor de la barra de desplazamiento en reposo y con el ratón encima (story 69, FR-51, S152).
    pub scrollbar: f32,
    pub scrollbar_hover: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct Borders {
    /// Grosor fino, 1 px lógico.
    pub hairline: f32,
    /// Foco interior en controles y marcador de selección / pestaña activa.
    pub marker: f32,
    /// Trazo de los glifos de los botones de ventana (S54: 1,5 px lógicos).
    pub glyph: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct Shadow {
    pub y: f32,
    pub blur: f32,
    pub color: Alpha,
}

/// Elevación solo para overlays: superficie `bg.overlay` + borde `default` + sombra.
#[derive(Debug, Clone, Copy)]
pub struct Elevation {
    /// Menús.
    pub level1: Shadow,
    /// Paleta y diálogos.
    pub level2: Shadow,
}

/// Medidas de los estados vacíos (UX §5: columna centrada de ancho máximo 360, marca de 48 px).
#[derive(Debug, Clone, Copy)]
pub struct EmptyState {
    pub column: f32,
    pub mark: f32,
    /// Velo sobre la salida conservada de un panel sin proceso (S47): ≤ 45 % para que el texto atenuado cumpla 4,5:1.
    pub dim: Alpha,
}

#[derive(Debug, Clone, Copy)]
pub struct Motion {
    /// Hover, color de pestaña (ms).
    pub fast_ms: u32,
    /// Aparición de paleta/diálogo (ms); tope del PRD.
    pub base_ms: u32,
    /// Curva ease-out como bézier cúbico `(x1, y1, x2, y2)`.
    pub ease_out: (f32, f32, f32, f32),
    /// Retardo hasta atenuar la barra de desplazamiento tras la última actividad (ms; story 69, S148/S152).
    pub fade_delay_ms: u32,
}

/// Colores de icono de archivo por familia (FR-40, S101): glifo ≥ 3:1 sobre superficie, hover y fila seleccionada.
#[derive(Debug, Clone, Copy)]
pub struct IconColors {
    pub file: u32,
    pub lock: u32,
    pub folder: u32,
    pub folder_special: u32,
    pub rust: u32,
    pub html: u32,
    pub css: u32,
    pub js: u32,
    pub ts: u32,
    pub python: u32,
    pub json: u32,
    pub markdown: u32,
    pub config: u32,
    pub shell: u32,
    pub image: u32,
    pub sql: u32,
    pub native: u32,
    pub go: u32,
    pub java: u32,
    pub docker: u32,
}

/// Decoración git de archivos y carpetas (FR-48, S125): texto ≥ 4,5:1 sobre surface, hover (raised) y fila seleccionada.
#[derive(Debug, Clone, Copy)]
pub struct GitColors {
    /// Nuevo / sin seguimiento (U, A).
    pub new: u32,
    pub modified: u32,
    pub deleted: u32,
    pub renamed: u32,
    pub conflict: u32,
    /// Ignorado: atenuado.
    pub ignored: u32,
}

/// Visor de imágenes (story 74, FR-55): ajedrezado de transparencias (casillas de 16 px alternas; decorativo).
#[derive(Debug, Clone, Copy)]
pub struct ImageColors {
    pub checker_a: u32,
    pub checker_b: u32,
    /// Lado de una casilla del ajedrezado (px lógicos).
    pub checker: f32,
}

/// Panel «Uso de IA» (FR-46, S92): colores de series y medidas de los gráficos. Las barras y celdas son componentes gráficos
/// (≥ 3:1 sobre surface y base); los niveles bajos del mapa de calor son decorativos (el valor exacto va en el tooltip).
#[derive(Debug, Clone, Copy)]
pub struct UsageColors {
    /// Barras de entrada (arriba del eje) y de los mini-gráficos.
    pub input: u32,
    /// Barras de salida (abajo del eje).
    pub output: u32,
    pub anthropic: u32,
    pub google: u32,
    pub openai: u32,
    pub other: u32,
    /// Mapa de calor: 0 = sin actividad … 4 = máxima.
    pub heat: [u32; 5],
    /// Alto del gráfico «Tokens por día» (px lógicos).
    pub chart_h: f32,
    /// Alto de las mini-barras de las tarjetas.
    pub spark_h: f32,
    /// Alto de una fila del mapa de calor.
    pub heat_row_h: f32,
    /// Ancho de la columna de etiquetas de días del mapa de calor.
    pub heat_label_w: f32,
    /// Grosor de las barras de proporción (proveedor/modelo/agente).
    pub bar_h: f32,
    /// Ancho de la columna de barra de las tablas.
    pub bar_w: f32,
    /// Ancho de las columnas numéricas de las tablas.
    pub num_w: f32,
    /// Ancho mínimo de una tarjeta KPI.
    pub card_min: f32,
    /// Ancho mínimo de una sección de gráfico.
    pub section_min: f32,
    /// Diámetro del punto de proveedor.
    pub dot: f32,
    /// Ancho máximo del contenido de la vista.
    pub max_w: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub bg: Bg,
    pub fg: Fg,
    pub border: Border,
    pub accent: Accent,
    pub focus: u32,
    pub control: Control,
    /// Iconos de archivo por familia (FR-40).
    pub icon: IconColors,
    /// Decoración git (FR-48).
    pub git: GitColors,
    /// Panel «Uso de IA» (FR-46).
    pub usage: UsageColors,
    /// Fila seleccionada (acento al 14 % sobre base).
    pub selection: u32,
    /// Fila seleccionada con el foco fuera del árbol (story 76, FR-58): mezcla de `bg.surface` y `selection` (~70 %); se
    /// distingue del hover (`bg.raised`) cuando hay varias filas.
    pub selection_dim: u32,
    pub status: Status,
    /// Barra de estado inferior (story 121, FR-82).
    pub status_bar: StatusBar,
    /// Story 115 (FR-91, S222): 8 colores de pestaña de proyecto (índice guardado en `state.json`); >= 3:1 sobre `bg.base` (barra)
    /// y `bg.raised` (pestaña activa) en cada tema (NFR-8). Se pintan como filete superior de la pestaña.
    pub tab_colors: [u32; 8],
    pub terminal: Terminal,
    pub syntax: Syntax,
    /// Pulgar de scroll atenuado en reposo (decorativo, exento de NFR-8).
    pub scrollbar: u32,
    /// Pulgar con el ratón en la vista o desplazando (story 69, FR-51): componente, ≥ 3:1 sobre `bg.surface` y el terminal.
    pub scrollbar_hover: u32,
    /// Pulgar mientras se arrastra (≥ 3:1, igual que `scrollbar_hover`).
    pub scrollbar_active: u32,
    /// Canal de la barra con el ratón encima (decorativo).
    pub scrollbar_track: u32,
    /// Story 74 (FR-55): visor de imágenes.
    pub image: ImageColors,
    /// Velo tras diálogos.
    pub scrim: Alpha,
    pub fonts: Fonts,
    pub text: TypeScale,
    pub space: Space,
    pub radii: Radii,
    pub heights: Heights,
    pub widths: Widths,
    pub borders: Borders,
    pub elevation: Elevation,
    pub motion: Motion,
    /// Estados vacíos (story 24).
    pub empty: EmptyState,
}
