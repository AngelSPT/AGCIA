//! Conversión de `agm-theme` a tipos GPUI y tema activo como global (`cx.theme()`).
//!
//! `agm-theme` es datos puros; aquí solo se traducen colores y medidas. Cambiar de tema = llamar a
//! `set_theme` con otro `&'static Theme` (v1 solo trae el oscuro).
use agm_theme::{Alpha, Shadow, TextStyle, Theme};
use gpui::{point, rgb, App, BoxShadow, FontWeight, Global, Hsla, Pixels, Styled};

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
    BoxShadow { color: alpha(s.color), offset: point(Pixels::ZERO, px(s.y)), blur_radius: px(s.blur), spread_radius: Pixels::ZERO, inset: false }
}

/// Anillo de foco de 1 px alrededor de un control (sombra sin desenfoque ni desplazamiento), para no cambiar su tamaño.
pub fn ring(color: Hsla, width: f32) -> BoxShadow {
    BoxShadow { color, offset: point(Pixels::ZERO, Pixels::ZERO), blur_radius: Pixels::ZERO, spread_radius: px(width), inset: false }
}

/// Aplica una entrada de la escala tipográfica: tamaño, interlínea y peso.
pub fn text<E: Styled>(e: E, t: TextStyle) -> E {
    e.text_size(px(t.size)).line_height(px(t.line)).font_weight(weight(t.weight))
}

/// Instala `theme` como tema activo y repinta las ventanas.
pub fn set_theme(cx: &mut App, theme: &'static Theme) {
    cx.set_global(Active(theme));
    cx.refresh_windows();
}

/// Acceso al tema activo: `cx.theme()`. Sin tema instalado devuelve el oscuro de v1.
pub trait ActiveTheme {
    fn theme(&self) -> &'static Theme;
}

impl ActiveTheme for App {
    fn theme(&self) -> &'static Theme {
        self.try_global::<Active>().map(|a| a.0).unwrap_or_else(agm_theme::dark)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn convierte_color_y_alfa() {
        let c = color(0xD9A07A);
        let r = c.to_rgb();
        assert!((r.r - 0xD9 as f32 / 255.0).abs() < 1e-3 && (r.b - 0x7A as f32 / 255.0).abs() < 1e-3);
        assert_eq!(alpha(Alpha { rgb: 0x000000, a: 0.55 }).a, 0.55);
        assert_eq!(f32::from(px(4.0)), 4.0);
    }
}
