//! Conversión de `agm-theme` a tipos GPUI y tema activo como global (`cx.theme()`).
//!
//! `agm-theme` es datos puros; aquí solo se traducen colores y medidas. Cambiar de tema = llamar a
//! `set_theme` con otro `&'static Theme` (v1 solo trae el oscuro).
use agm_theme::{Alpha, Theme};
use gpui::{rgb, App, Global, Hsla, Pixels};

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
