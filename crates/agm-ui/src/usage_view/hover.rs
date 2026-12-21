//! Un solo reloj de animación para la vista, incluso con cientos de celdas.
//! Se reutiliza la identidad de GPUI y solo se interpolan colores.
use super::UsageView;
use crate::motion::{mix, Selection};
use crate::theme::{color, ActiveTheme};
use gpui::*;

pub(super) struct Hover {
    target: Option<ElementId>,
    levels: Selection<ElementId>,
}

impl Hover {
    pub fn new() -> Self {
        Self {
            target: None,
            levels: Selection::new(),
        }
    }

    pub fn update(&mut self, theme: &agm_theme::Theme, window: &Window) {
        self.levels.update(self.target.as_ref(), theme, window);
    }

    fn track(&mut self, key: &ElementId, over: bool) -> bool {
        // Al cruzar dos elementos GPUI puede notificar la salida después de la entrada.
        if over == (self.target.as_ref() == Some(key)) {
            return false;
        }
        self.target = over.then(|| key.clone());
        true
    }

    pub fn item(
        &self,
        cx: &Context<UsageView>,
        id: impl Into<ElementId>,
        element: Div,
    ) -> (Stateful<Div>, f32) {
        let key = id.into();
        let level = self.levels.level(|k| k == &key);
        let element =
            element
                .id(key.clone())
                .on_hover(cx.listener(move |view, over: &bool, _, cx| {
                    if view.hover.track(&key, *over) {
                        cx.notify();
                    }
                }));
        (element, level)
    }

    pub fn card(&self, cx: &Context<UsageView>, id: impl Into<ElementId>) -> Stateful<Div> {
        let t = cx.theme();
        let (card, level) = self.item(cx, id, div());
        card.bg(mix(color(t.bg.surface), color(t.bg.raised), level))
            .border(px(t.borders.hairline))
            .border_color(mix(
                color(t.border.subtle),
                color(t.accent.base),
                level * 0.8,
            ))
            .rounded(px(t.radii.md))
    }
}

#[cfg(test)]
mod tests {
    use super::{ElementId, Hover};

    #[test]
    fn salida_tardia_no_borra_el_nuevo_objetivo_ni_pide_otro_cuadro() {
        let mut hover = Hover::new();
        let a = ElementId::from(("uso-tab", 0usize));
        let b = ElementId::from(("uso-tab", 1usize));
        assert!(hover.track(&a, true));
        assert!(!hover.track(&a, true));
        assert!(hover.track(&b, true));
        assert!(!hover.track(&a, false));
        assert_eq!(hover.target.as_ref(), Some(&b));
        assert!(hover.track(&b, false));
        assert!(!hover.track(&b, false));
        assert_eq!(hover.target, None);
    }
}
