//! Diálogo de confirmación genérico del editor (story 34). Mismo aspecto que el de cerrar pestaña (story 23; UX §5,
//! maqueta `Componentes`): nivel 2, ancho `widths.dialog`, radio `lg`, relleno `s5`, velo `scrim`; botones secundarios
//! (`bg.raised` + borde), el que destruye lleva el texto `status.error.fg` (nunca un botón relleno rojo). Esc elige la
//! salida «cancelar». Es una vista propia para pintarse sobre TODA la ventana (la aloja el espacio de trabajo) y
//! mantiene cerrado el `InputGate` mientras exista (el terminal no recibe texto).
use crate::code_view::DiffList;
use crate::input_gate::ModalGuard;
use crate::theme::{self as th, ActiveTheme};
use gpui::prelude::FluentBuilder;
use gpui::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    Normal,
    /// Acción que descarta datos o sobrescribe: texto en `status.error.fg`.
    Danger,
}

#[derive(Clone, Debug)]
pub struct Choice {
    pub label: String,
    pub tone: Tone,
}

impl Choice {
    pub fn new(label: &str, tone: Tone) -> Self {
        Choice {
            label: label.to_string(),
            tone,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DialogEvent {
    /// Índice del botón elegido (Esc elige `cancel`).
    Choose(usize),
}

pub struct DialogView {
    title: String,
    body: String,
    choices: Vec<Choice>,
    /// Botón con el foco (Enter lo activa).
    focus: usize,
    /// Botón que se elige con Esc o con un clic en el velo.
    cancel: usize,
    comparison: Option<Result<DiffList, ()>>,
    _guard: Option<ModalGuard>,
}

impl EventEmitter<DialogEvent> for DialogView {}

impl DialogView {
    pub fn new(
        title: String,
        body: String,
        choices: Vec<Choice>,
        focus: usize,
        cancel: usize,
        guard: Option<ModalGuard>,
    ) -> Self {
        let n = choices.len();
        DialogView {
            title,
            body,
            choices,
            focus: focus.min(n.saturating_sub(1)),
            cancel: cancel.min(n.saturating_sub(1)),
            comparison: None,
            _guard: guard,
        }
    }

    pub(crate) fn show_comparison(
        &mut self,
        result: Result<DiffList, String>,
        cx: &mut Context<Self>,
    ) {
        self.comparison = Some(match result {
            Ok(list) => {
                self.body =
                    "Solo lectura · − Disco · + Editor · Desplázate con las flechas o la rueda"
                        .into();
                Ok(list)
            }
            Err(e) => {
                self.body = format!("No se pudo comparar. {e}");
                Err(())
            }
        });
        cx.notify();
    }

    #[cfg(feature = "test-hooks")]
    pub(crate) fn comparison_state(&self) -> String {
        match &self.comparison {
            None => "cargando".into(),
            Some(Err(())) => "error".into(),
            Some(Ok(list)) => {
                let (lines, plus, minus) = list.counts();
                format!("lista líneas={lines} añadidas={plus} retiradas={minus}")
            }
        }
    }

    /// Teclas con el diálogo abierto: Esc cancela; Tab/flechas mueven el foco; Enter/Espacio activan el botón enfocado.
    pub fn key(&mut self, key: &str, shift: bool, cx: &mut Context<Self>) {
        if let Some(Ok(list)) = &self.comparison {
            if list.scroll_key(key) {
                return cx.notify();
            }
        }
        let n = self.choices.len().max(1);
        match key {
            "escape" => cx.emit(DialogEvent::Choose(self.cancel)),
            "tab" | "left" | "right" => {
                let back = (key == "tab" && shift) || key == "left";
                self.focus = if back {
                    (self.focus + n - 1) % n
                } else {
                    (self.focus + 1) % n
                };
                cx.notify();
            }
            "enter" | "space" => cx.emit(DialogEvent::Choose(self.focus)),
            _ => {}
        }
    }

    /// Elige un botón por su índice (ganchos de prueba).
    #[cfg(feature = "test-hooks")]
    pub fn choose(&mut self, i: usize, cx: &mut Context<Self>) {
        cx.emit(DialogEvent::Choose(
            i.min(self.choices.len().saturating_sub(1)),
        ));
    }
}

impl Render for DialogView {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let c = th::color;
        let large = matches!(self.comparison, Some(Ok(_)));
        let mut buttons = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .justify_end()
            .gap(px(t.space.s2));
        for (i, ch) in self.choices.iter().enumerate() {
            // FR-44: superficie `control.*`; la acción destructiva se marca con el borde de error (el texto sigue en
            // `control.fg`: `status.error.fg` sobre `control.bg` no llega a 4,5:1).
            let border = match ch.tone {
                Tone::Normal => t.control.border,
                Tone::Danger => t.status.error.fg,
            };
            let b = th::text(th::control_button(("dlg-btn", i), t), t.text.sm)
                .font_weight(th::weight(t.text.md.weight))
                .h(px(t.heights.button))
                .px(px(t.space.s3))
                .border_color(c(border))
                .child(ch.label.clone());
            let b = th::control_focus(b, t, self.focus == i);
            buttons = buttons.child(b.on_click(
                cx.listener(move |_this, _e: &ClickEvent, _w, cx| cx.emit(DialogEvent::Choose(i))),
            ));
        }
        let card = div()
            .id("dialogo-editor")
            .w(px(t.widths.dialog))
            .when(large, |d| d.size_full())
            .flex()
            .flex_col()
            .gap(px(t.space.s4))
            .p(px(t.space.s5))
            .bg(c(t.bg.overlay))
            .border(px(t.borders.hairline))
            .border_color(c(t.border.default))
            .rounded(px(t.radii.lg))
            .shadow(vec![th::shadow(t.elevation.level2)])
            .on_any_mouse_down(|_e, _w, cx| cx.stop_propagation())
            .child(
                th::text(div(), t.text.lg)
                    .text_color(c(t.fg.primary))
                    .child(self.title.clone()),
            )
            .child(
                th::text(div(), t.text.base)
                    .text_color(c(t.fg.secondary))
                    .child(self.body.clone()),
            )
            .when_some(
                self.comparison.as_ref().and_then(|r| r.as_ref().ok()),
                |d, list| d.child(list.render().bg(c(t.bg.base))),
            )
            .child(buttons);
        div()
            .id("velo-editor")
            .occlude()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .when(large, |d| d.p(px(t.space.s5)))
            .flex()
            .items_center()
            .justify_center()
            .bg(th::alpha(t.scrim))
            .on_any_mouse_down(cx.listener(|this, _e: &MouseDownEvent, _w, cx| {
                cx.emit(DialogEvent::Choose(this.cancel));
                cx.stop_propagation();
            }))
            .child(card)
    }
}
