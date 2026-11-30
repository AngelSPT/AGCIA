//! Divisores arrastrables comunes (story 57, FR-43, architecture §10.3 / S99): generaliza el patrón del separador de
//! `panes.rs` (`on_drag` en el separador + `on_drag_move` en el contenedor, con fantasma de tamaño 0).
//!
//! Dos divisores verticales: árbol↔principal (ancho en px, global por ventana, S93) y visor↔terminal (proporción por
//! pestaña, mínimos 240/320 px, S90). La aritmética es pura (`clamp_*`, `step_*`, `*_from_*`) y está probada aquí; el
//! resto solo pinta el asa y reparte los eventos. El recorte al cargar y al reducir la ventana es la misma función.
use crate::theme::{self as th, ActiveTheme};
use agm_core::layout::SEP;
use gpui::*;

/// Ancho mínimo del árbol (px lógicos) y fracción máxima de la ventana (S93).
pub const TREE_MIN: f32 = 160.;
pub const TREE_MAX_FRAC: f32 = 0.5;
/// Ancho mínimo del visor/editor y de la zona de terminales (S90).
pub const VIEWER_MIN: f32 = 240.;
/// Ancho mínimo de los PANELES de terminal (sin la lista de terminales).
pub const PANE_MIN: f32 = 320.;
/// Ancho de la columna de la lista de terminales (= token `widths.term_list`; lo verifica un test).
pub const TERM_LIST_W: f32 = 176.;
/// Mínimo de la zona de terminales = lista + paneles: el mínimo cuenta el área de paneles, no solo la zona (QA 56 D2: con solo 320
/// el panel quedaba en ~144 px y ninguna cabecera cabía).
pub const TERM_MIN: f32 = PANE_MIN + TERM_LIST_W;
/// Proporción por defecto del visor (mitad y mitad, como antes de la story 57).
pub const DEFAULT_SPLIT: f32 = 0.5;
/// Paso del teclado (px) y paso grande (con Mayús).
pub const KEY_STEP: f32 = 16.;
pub const KEY_STEP_BIG: f32 = 64.;

/// Cuál de los dos divisores.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DividerId {
    Tree,
    Viewer,
}

/// Valor del arrastre (`on_drag`).
#[derive(Clone, Copy)]
pub struct DivDrag(pub DividerId);

/// Fantasma de tamaño 0 (gpui exige una vista para el arrastre).
pub struct DivGhost;
impl Render for DivGhost {
    fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_0()
    }
}

/// Tamaño mínimo de la ventana (px lógicos; story 56, QA 57 D2): con 640 px el árbol (suelo 160) deja ≈ 476 px a visor
/// y terminal y las cabeceras («Abrir Claude aquí», «+», «×») siguen enteras.
pub const WINDOW_MIN: (f32, f32) = (640., 400.);

/// Ancho del árbol acotado a `[TREE_MIN, min(50 % de la ventana, ventana − mínimos de visor y terminal − 2 separadores)]`
/// (con ventana pequeña gana el suelo `TREE_MIN`; QA 57 D2). Un valor no finito se trata como el ancho por defecto.
pub fn clamp_tree(w: f32, default: f32, window_w: f32) -> f32 {
    let w = if w.is_finite() { w } else { default };
    let max = (window_w * TREE_MAX_FRAC)
        .min(window_w - (VIEWER_MIN + TERM_MIN + 2. * SEP))
        .max(TREE_MIN);
    w.clamp(TREE_MIN, max)
}

/// Paso del teclado sobre el ancho del árbol: `dir` = -1 (estrecha) o 1 (ensancha).
pub fn step_tree(w: f32, default: f32, window_w: f32, dir: i32, big: bool) -> f32 {
    let s = if big { KEY_STEP_BIG } else { KEY_STEP };
    clamp_tree(
        clamp_tree(w, default, window_w) + dir as f32 * s,
        default,
        window_w,
    )
}

/// Proporción del lado A (visor) acotada para que A mida ≥ `min_a` y B ≥ `min_b` sobre `avail` px (el ancho sin el
/// separador). Si no caben ambos mínimos se reparte en proporción a ellos. No finita o `avail` ≤ 0 → por defecto.
pub fn clamp_ratio(ratio: f32, avail: f32, min_a: f32, min_b: f32) -> f32 {
    let ratio = if ratio.is_finite() {
        ratio
    } else {
        DEFAULT_SPLIT
    };
    if !(avail.is_finite() && avail > 0.) {
        return ratio.clamp(0.05, 0.95);
    }
    if min_a + min_b >= avail {
        return min_a / (min_a + min_b);
    }
    ratio.clamp(min_a / avail, 1. - min_b / avail)
}

/// Proporción que corresponde a que el lado A mida `a_px` sobre `avail` px.
pub fn ratio_from_px(a_px: f32, avail: f32, min_a: f32, min_b: f32) -> f32 {
    if avail > 0. {
        clamp_ratio(a_px / avail, avail, min_a, min_b)
    } else {
        DEFAULT_SPLIT
    }
}

/// Paso del teclado sobre la proporción: mueve el divisor `dir` · paso px (-1 = a la izquierda).
pub fn step_key(ratio: f32, avail: f32, dir: i32, big: bool, min_a: f32, min_b: f32) -> f32 {
    let s = if big { KEY_STEP_BIG } else { KEY_STEP };
    let cur = clamp_ratio(ratio, avail, min_a, min_b);
    if avail > 0. {
        clamp_ratio(cur + dir as f32 * s / avail, avail, min_a, min_b)
    } else {
        cur
    }
}

/// Asa del divisor: zona de captura de `SEP` px con una línea de 1 px centrada (`border.default`; `border.strong` al
/// pasar el ratón y acento mientras se arrastra, igual que el separador de paneles). Doble clic = `on_reset`.
pub fn handle(
    id: DividerId,
    active: bool,
    on_reset: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let t = cx.theme();
    let name = match id {
        DividerId::Tree => "div-arbol",
        DividerId::Viewer => "div-visor",
    };
    let group: SharedString = format!("{name}-g").into();
    let line = div()
        .id(SharedString::from(format!("{name}-l")))
        .w(px(t.borders.hairline))
        .h_full()
        .bg(th::color(if active {
            t.accent.base
        } else {
            t.border.default
        }))
        .group_hover(group.clone(), |s| s.bg(th::color(t.border.strong)));
    div()
        .id(name)
        .group(group)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .w(px(SEP))
        .h_full()
        .bg(th::color(t.bg.base))
        .cursor_col_resize()
        .child(line)
        .on_click(move |e, w, app| {
            if e.click_count() >= 2 {
                on_reset(w, app)
            }
        })
        .on_drag(DivDrag(id), |_d, _pos, _w, cx| cx.new(|_| DivGhost))
}

#[cfg(test)]
mod tests {
    use super::{
        clamp_ratio, clamp_tree, ratio_from_px, step_key, step_tree, PANE_MIN, TERM_LIST_W,
        TERM_MIN, VIEWER_MIN,
    };

    #[test]
    fn arbol_respeta_minimo_y_mitad_de_ventana() {
        assert_eq!(clamp_tree(100., 240., 1200.), 160.);
        assert_eq!(
            clamp_tree(900., 240., 1200.),
            1200. - (VIEWER_MIN + TERM_MIN + 8.)
        );
        assert_eq!(clamp_tree(300., 240., 1200.), 300.);
        // ventana pequeña: 50 % < 160 -> gana el mínimo
        assert_eq!(clamp_tree(300., 240., 200.), 160.);
        // no finito -> por defecto (acotado)
        assert_eq!(clamp_tree(f32::NAN, 240., 1200.), 240.);
        assert_eq!(clamp_tree(f32::INFINITY, 240., 1200.), 240.);
        // al reducir la ventana se vuelve a acotar: 50 % (1000 px -> 500) y, más estrecha, lo que dejan visor y terminal
        assert_eq!(
            clamp_tree(900., 240., 1400.),
            1400. - (VIEWER_MIN + TERM_MIN + 8.)
        );
        assert_eq!(clamp_tree(500., 240., 800.), 160.);
        // QA 57 D2: a 640 px (tamaño mínimo) el árbol queda en el suelo y visor + terminal tienen ≥ 640 - 160 - 4 px
        assert_eq!(clamp_tree(438., 240., 640.), 160.);
        assert_eq!(clamp_tree(438., 240., 400.), 160.);
    }

    #[test]
    fn el_minimo_de_terminales_cuenta_el_area_de_paneles() {
        // QA 56 D2: con el visor al máximo el panel conserva PANE_MIN (320 px) una vez descontada la lista de terminales
        assert_eq!(TERM_LIST_W, agm_theme::active().widths.term_list);
        let avail = 1000.;
        let viewer = clamp_ratio(1.0, avail, VIEWER_MIN, TERM_MIN) * avail;
        assert!(
            avail - viewer - TERM_LIST_W >= PANE_MIN - 1e-3,
            "panel = {}",
            avail - viewer - TERM_LIST_W
        );
    }

    #[test]
    fn arbol_paso_de_teclado() {
        assert_eq!(step_tree(240., 240., 1200., 1, false), 256.);
        assert_eq!(step_tree(240., 240., 1200., -1, true), 176.);
        assert_eq!(step_tree(165., 240., 1200., -1, false), 160.);
        assert_eq!(
            step_tree(595., 240., 1200., 1, true),
            1200. - (VIEWER_MIN + TERM_MIN + 8.)
        );
    }

    #[test]
    fn proporcion_respeta_minimos() {
        // 1000 px: visor >= 240 (0,24), zona de terminales >= 496 = lista 176 + paneles 320 (0,504)
        assert!((clamp_ratio(0.1, 1000., VIEWER_MIN, TERM_MIN) - 0.24).abs() < 1e-6);
        assert!((clamp_ratio(0.9, 1000., VIEWER_MIN, TERM_MIN) - 0.504).abs() < 1e-6);
        assert_eq!(clamp_ratio(0.5, 1000., VIEWER_MIN, TERM_MIN), 0.5);
    }

    #[test]
    fn proporcion_con_ventana_pequena_reparte_segun_minimos() {
        let r = clamp_ratio(0.9, 400., VIEWER_MIN, TERM_MIN);
        assert!((r - 240. / 736.).abs() < 1e-6);
        assert_eq!(clamp_ratio(f32::NAN, 1000., VIEWER_MIN, TERM_MIN), 0.5);
        assert_eq!(clamp_ratio(0.5, 0., VIEWER_MIN, TERM_MIN), 0.5);
    }

    #[test]
    fn proporcion_desde_px_y_teclado() {
        assert!((ratio_from_px(500., 1000., VIEWER_MIN, TERM_MIN) - 0.5).abs() < 1e-6);
        assert!((ratio_from_px(10., 1000., VIEWER_MIN, TERM_MIN) - 0.24).abs() < 1e-6);
        // 16 px de 1000
        assert!((step_key(0.4, 1000., 1, false, VIEWER_MIN, TERM_MIN) - 0.416).abs() < 1e-6);
        assert!((step_key(0.4, 1000., -1, true, VIEWER_MIN, TERM_MIN) - 0.336).abs() < 1e-6);
        // tope: no pasa del mínimo del visor
        assert!((step_key(0.25, 1000., -1, true, VIEWER_MIN, TERM_MIN) - 0.24).abs() < 1e-6);
    }
}
