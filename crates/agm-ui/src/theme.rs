//! Conversión de `agm-theme` a tipos GPUI y tema activo como global (`cx.theme()`).
//!
//! `agm-theme` es datos puros; aquí solo se traducen colores y medidas. Cambiar de tema = llamar a
//! `set_theme(id, cx)` (v1.7 registra solo el oscuro).
use agm_theme::{Alpha, Shadow, TextStyle, Theme};
use gpui::{
    div, point, rgb, App, BoxShadow, Div, ElementId, FontWeight, Global, Hsla, InteractiveElement,
    Pixels, Stateful, StatefulInteractiveElement, Styled,
};

struct Active(&'static Theme);
impl Global for Active {}

/// `0xRRGGBB` -> `Hsla`.
pub fn color(rgb_u32: u32) -> Hsla {
    rgb(rgb_u32).into()
}

/// Color con opacidad (scrim, sombras) -> `Hsla`.
pub fn alpha(a: Alpha) -> Hsla {
    let mut c = color(a.rgb);
    c.a = a.a;
    c
}

/// Medida del tema (px lógicos) -> `Pixels`.
pub fn px(v: f32) -> Pixels {
    gpui::px(v)
}

/// Peso de fuente del tema (`400`, `500`, `700`).
pub fn weight(w: u16) -> FontWeight {
    FontWeight(f32::from(w))
}

/// Sombra de overlay del tema (solo vertical: sin desplazamiento horizontal ni expansión).
pub fn shadow(s: Shadow) -> BoxShadow {
    BoxShadow {
        color: alpha(s.color),
        offset: point(Pixels::ZERO, px(s.y)),
        blur_radius: px(s.blur),
        spread_radius: Pixels::ZERO,
        inset: false,
    }
}

/// Anillo de foco de 1 px alrededor de un control (sombra sin desenfoque ni desplazamiento), para no cambiar su tamaño.
pub fn ring(color: Hsla, width: f32) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(Pixels::ZERO, Pixels::ZERO),
        blur_radius: Pixels::ZERO,
        spread_radius: px(width),
        inset: false,
    }
}

/// Botón accionable (FR-44, S102): superficie y trazo `control.*` (más claros que la cabecera sobre la que van), estados
/// hover/pressed por token, área de clic ≥ `heights.hit_min` × `hit_min` y puntero de mano. Centra su contenido; el
/// llamador añade texto/tamaño (`th::text`), `.px(..)`, `.child(..)` y `.on_click(..)`. Para el foco por teclado, el
/// llamador que tenga `FocusHandle` aplica además `control_focus` (anillo `focus` sin cambiar el tamaño).
pub fn control_button(id: impl Into<ElementId>, t: &Theme) -> Stateful<Div> {
    control_button_if(id, t, true)
}

/// `control_button` con estado: `enabled = false` fija superficie y glifo `control.*_disabled`, sin hover/pressed ni
/// puntero de mano. Los estilos hover/active se fijan UNA sola vez aquí (GPUI en debug rechaza fijarlos dos veces:
/// «hover style already set»), por eso NO existe un helper que "desactive" un botón ya creado.
pub fn control_button_if(id: impl Into<ElementId>, t: &Theme, enabled: bool) -> Stateful<Div> {
    let (bg, hover, pressed) = (
        color(t.control.bg),
        color(t.control.bg_hover),
        color(t.control.bg_pressed),
    );
    let base = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .min_w(px(t.heights.hit_min))
        .min_h(px(t.heights.hit_min))
        .rounded(px(t.radii.sm))
        .border(px(t.borders.hairline))
        .border_color(color(t.control.border));
    if enabled {
        base.bg(bg)
            .text_color(color(t.control.fg))
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .active(move |s| s.bg(pressed))
    } else {
        base.bg(color(t.control.bg_disabled))
            .text_color(color(t.control.fg_disabled))
            .cursor_default()
    }
}

/// Botón de icono (×, «+»): `control_button` cuadrado de `heights.icon_button` (≥ 24 px).
pub fn control_icon(id: impl Into<ElementId>, t: &Theme) -> Stateful<Div> {
    control_icon_if(id, t, true)
}

/// `control_icon` activable/desactivable (ver `control_button_if`).
pub fn control_icon_if(id: impl Into<ElementId>, t: &Theme, enabled: bool) -> Stateful<Div> {
    control_button_if(id, t, enabled).size(px(t.heights.icon_button))
}

/// Anillo de foco de 1 px alrededor de un control (sombra sin desenfoque ni desplazamiento), para no cambiar su tamaño.
pub fn ring(color: Hsla, width: f32) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(Pixels::ZERO, Pixels::ZERO),
        blur_radius: Pixels::ZERO,
        spread_radius: px(width),
        inset: false,
    }
}

/// Botón accionable (FR-44, S102): superficie y trazo `control.*` (más claros que la cabecera sobre la que van), estados
/// hover/pressed por token, área de clic ≥ `heights.hit_min` × `hit_min` y puntero de mano. Centra su contenido; el
/// llamador añade texto/tamaño (`th::text`), `.px(..)`, `.child(..)` y `.on_click(..)`. Para el foco por teclado, el
/// llamador que tenga `FocusHandle` aplica además `control_focus` (anillo `focus` sin cambiar el tamaño).
pub fn control_button(id: impl Into<ElementId>, t: &Theme) -> Stateful<Div> {
    control_button_if(id, t, true)
}

/// `control_button` con estado: `enabled = false` fija superficie y glifo `control.*_disabled`, sin hover/pressed ni
/// puntero de mano. Los estilos hover/active se fijan UNA sola vez aquí (GPUI en debug rechaza fijarlos dos veces:
/// «hover style already set»), por eso NO existe un helper que "desactive" un botón ya creado.
pub fn control_button_if(id: impl Into<ElementId>, t: &Theme, enabled: bool) -> Stateful<Div> {
    let (bg, hover, pressed) = (
        color(t.control.bg),
        color(t.control.bg_hover),
        color(t.control.bg_pressed),
    );
    let base = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .min_w(px(t.heights.hit_min))
        .min_h(px(t.heights.hit_min))
        .rounded(px(t.radii.sm))
        .border(px(t.borders.hairline))
        .border_color(color(t.control.border));
    if enabled {
        base.bg(bg)
            .text_color(color(t.control.fg))
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .active(move |s| s.bg(pressed))
    } else {
        base.bg(color(t.control.bg_disabled))
            .text_color(color(t.control.fg_disabled))
            .cursor_default()
    }
}

/// Botón de icono (×, «+»): `control_button` cuadrado de `heights.icon_button` (≥ 24 px).
pub fn control_icon(id: impl Into<ElementId>, t: &Theme) -> Stateful<Div> {
    control_icon_if(id, t, true)
}

/// `control_icon` activable/desactivable (ver `control_button_if`).
pub fn control_icon_if(id: impl Into<ElementId>, t: &Theme, enabled: bool) -> Stateful<Div> {
    control_button_if(id, t, enabled).size(px(t.heights.icon_button))
}

/// Botón desactivado: superficie y glifo `control.*_disabled`, sin hover/pressed ni puntero de mano. Se aplica DESPUÉS de
/// `control_button` (los estilos de hover/active del helper se anulan con los del reposo).
pub fn control_disabled(b: Stateful<Div>, t: &Theme) -> Stateful<Div> {
    let (bg, fg) = (color(t.control.bg_disabled), color(t.control.fg_disabled));
    b.bg(bg)
        .text_color(fg)
        .cursor_default()
        .hover(move |s| s.bg(bg))
        .active(move |s| s.bg(bg))
}

/// Anillo de foco de teclado de un control (`ring` con el token `focus`, ancho `borders.marker`).
pub fn control_focus(b: Stateful<Div>, t: &Theme, on: bool) -> Stateful<Div> {
    if on {
        b.shadow(vec![ring(color(t.focus), t.borders.marker)])
    } else {
        b
    }
}

/// Aplica una entrada de la escala tipográfica: tamaño, interlínea y peso.
pub fn text<E: Styled>(e: E, t: TextStyle) -> E {
    e.text_size(px(t.size))
        .line_height(px(t.line))
        .font_weight(weight(t.weight))
}

/// Activa el tema `id` (story 99, S274): `agm_theme::set_active` (la verdad, sin gpui) + el `Global` espejo que lee
/// `cx.theme()` + UN solo `refresh_windows`. Idempotente: si ya era el activo no repinta. Devuelve si cambió. Sin
/// temporizadores ni bucles: las cachés se invalidan solas al ver la nueva `agm_theme::generation()`.
pub fn set_theme(id: agm_theme::ThemeId, cx: &mut App) -> bool {
    let changed = agm_theme::set_active(id);
    cx.set_global(Active(agm_theme::active()));
    if changed {
        cx.refresh_windows();
    }
    changed
}

/// Acceso al tema activo: `cx.theme()`. Sin `Global` instalado devuelve `agm_theme::active()`.
pub trait ActiveTheme {
    fn theme(&self) -> &'static Theme;
}

impl ActiveTheme for App {
    fn theme(&self) -> &'static Theme {
        self.try_global::<Active>()
            .map(|a| a.0)
            .unwrap_or_else(agm_theme::active)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn convierte_color_y_alfa() {
        let c = color(0xD9A07A);
        let r = c.to_rgb();
        assert!(
            (r.r - 0xD9 as f32 / 255.0).abs() < 1e-3 && (r.b - 0x7A as f32 / 255.0).abs() < 1e-3
        );
        assert_eq!(
            alpha(Alpha {
                rgb: 0x000000,
                a: 0.55
            })
            .a,
            0.55
        );
        assert_eq!(f32::from(px(4.0)), 4.0);
    }
}
