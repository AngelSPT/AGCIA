//! Escala de `md_view` y del manual por el zoom de fuente (story 123, FR-84/FR-92; condición de QA 109).
//!
//! `Theme` es `Copy`: en vez de un `&'static Theme` escalado (fuga por paso de zoom), cada vista guarda UN `Rc<Theme>`
//! derivado del tema activo y del zoom (`scale_theme`), recalculado solo cuando cambia `(generación de tema, zoom)` (clave
//! de `ZoomTheme`). Todos los pintores y el estimador de alturas leen ese valor, nunca `cx.theme()`; los colores son los
//! del tema activo. A 13 px (zoom por defecto) la escala es 1 y el resultado es idéntico al tema. Sin coste en reposo:
//! `get` son dos cargas atómicas y una comparación.
use agm_theme::{TextStyle, Theme};
use std::rc::Rc;

/// Factor de escala de un zoom `px` respecto al tamaño por defecto.
pub fn factor(px: u32) -> f32 {
    px as f32 / crate::zoom::DEFAULT_PX as f32
}

fn text(s: TextStyle, k: f32) -> TextStyle {
    TextStyle {
        size: s.size * k,
        // Interlínea entera (como `zoom::line`): evita costuras fraccionarias entre líneas.
        line: (s.line * k).round().max(1.0),
        weight: s.weight,
    }
}

/// Copia de `base` con tipografía, espaciados y medidas de contenido escalados para el zoom `px` (8–32). Colores, pesos,
/// grosores de línea, radios y sombras no cambian.
pub fn scale_theme(base: &Theme, px: u32) -> Theme {
    let k = factor(px);
    let mut t = *base;
    if (k - 1.0).abs() < f32::EPSILON {
        return t;
    }
    let ty = &mut t.text;
    for s in [
        &mut ty.xs,
        &mut ty.sm,
        &mut ty.base,
        &mut ty.md,
        &mut ty.lg,
        &mut ty.xl,
        &mut ty.terminal,
    ] {
        *s = text(*s, k);
    }
    let sp = &mut t.space;
    for v in [
        &mut sp.s1, &mut sp.s2, &mut sp.s3, &mut sp.s4, &mut sp.s5, &mut sp.s6,
    ] {
        *v *= k;
    }
    let h = &mut t.heights;
    for v in [
        &mut h.button,
        &mut h.icon_button,
        &mut h.viewer_header,
        &mut h.pane_header,
        &mut h.checkbox,
    ] {
        *v = (*v * k).round();
    }
    // El área mínima de clic (FR-44, 24×24) nunca baja con un zoom menor.
    h.hit_min *= k.max(1.0);
    let w = &mut t.widths;
    for v in [
        &mut w.tree,
        &mut w.card_max,
        &mut w.badge_min,
        &mut w.badge_max,
        &mut w.palette,
    ] {
        *v *= k;
    }
    t
}

/// Tema escalado cacheado por `(generación de tema, zoom)`.
pub struct ZoomTheme {
    key: Option<(u64, u32)>,
    theme: Rc<Theme>,
    /// Cuántas veces se recalculó (observabilidad de las pruebas: en reposo no debe crecer).
    #[cfg_attr(not(test), allow(dead_code))]
    pub rebuilds: u32,
}

impl Default for ZoomTheme {
    fn default() -> Self {
        Self::new()
    }
}

impl ZoomTheme {
    pub fn new() -> Self {
        ZoomTheme {
            key: None,
            theme: Rc::new(*agm_theme::active()),
            rebuilds: 0,
        }
    }

    /// Tema escalado vigente (recalcula solo si cambió la clave).
    pub fn get(&mut self) -> Rc<Theme> {
        self.get_for(
            agm_theme::generation(),
            crate::zoom::size(),
            agm_theme::active(),
        )
    }

    /// Núcleo puro de `get`.
    pub fn get_for(&mut self, generation: u64, px: u32, base: &Theme) -> Rc<Theme> {
        if self.key != Some((generation, px)) {
            self.key = Some((generation, px));
            self.theme = Rc::new(scale_theme(base, px));
            self.rebuilds += 1;
        }
        self.theme.clone()
    }

    /// Zoom con el que se calculó el tema vigente.
    #[cfg(test)]
    pub fn zoom(&self) -> Option<u32> {
        self.key.map(|k| k.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn a_13_el_tema_es_identico() {
        let b = agm_theme::active();
        let t = scale_theme(b, 13);
        assert_eq!(t.text.md, b.text.md);
        assert_eq!(t.space.s4, b.space.s4);
        assert_eq!(t.widths.card_max, b.widths.card_max);
    }

    #[test]
    fn escala_proporcional_en_los_extremos() {
        let b = agm_theme::active();
        for px in [8u32, 24, 32] {
            let k = px as f32 / 13.0;
            let t = scale_theme(b, px);
            assert!((t.text.md.size - b.text.md.size * k).abs() < 1e-3);
            assert!((t.text.terminal.size - b.text.terminal.size * k).abs() < 1e-3);
            assert_eq!(t.text.md.line, (b.text.md.line * k).round().max(1.0));
            assert!((t.space.s3 - b.space.s3 * k).abs() < 1e-3);
            assert!((t.widths.card_max - b.widths.card_max * k).abs() < 1e-2);
            // Lo que no es tipografía ni espaciado queda igual.
            assert_eq!(t.borders.hairline, b.borders.hairline);
            assert_eq!(t.text.md.weight, b.text.md.weight);
            assert_eq!(t.bg.base, b.bg.base);
            // Interlínea no menor que el cuerpo (sin solapes de líneas).
            assert!(t.text.md.line >= t.text.md.size * 0.9);
        }
        assert!(scale_theme(b, 8).heights.hit_min >= b.heights.hit_min);
    }

    #[test]
    fn crece_monotonamente_con_el_zoom() {
        let b = agm_theme::active();
        let mut prev = scale_theme(b, 8);
        for px in 9..=32 {
            let t = scale_theme(b, px);
            assert!(t.text.base.size > prev.text.base.size);
            assert!(t.text.base.line >= prev.text.base.line);
            assert!(t.space.s5 > prev.space.s5);
            prev = t;
        }
    }

    #[test]
    fn la_cache_se_invalida_por_generacion_y_zoom_y_no_en_reposo() {
        let b = agm_theme::active();
        let mut z = ZoomTheme::new();
        let a = z.get_for(1, 13, b);
        let a2 = z.get_for(1, 13, b);
        assert!(Rc::ptr_eq(&a, &a2), "misma clave: mismo Rc");
        assert_eq!(z.rebuilds, 1);
        let c = z.get_for(1, 24, b);
        assert!(!Rc::ptr_eq(&a, &c));
        assert_eq!(z.rebuilds, 2);
        assert_eq!(z.zoom(), Some(24));
        z.get_for(2, 24, b);
        assert_eq!(z.rebuilds, 3, "otra generación de tema");
        for _ in 0..100 {
            z.get_for(2, 24, b);
        }
        assert_eq!(z.rebuilds, 3);
    }
}
