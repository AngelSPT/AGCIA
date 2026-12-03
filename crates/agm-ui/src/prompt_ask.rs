//! Diálogo de la inserción de plantillas de prompt (story 156, FR-106; S332, S336): pide el valor de las variables que
//! falten (`{archivo}`, `{seleccion}`, `{proyecto}`) y confirma el pegado de texto multilínea sin bracketed paste.
//!
//! El flujo (qué pedir, cuándo confirmar, saneado) es `agm_core::promptins::Flow` (puro y probado); aquí solo se pinta y se
//! traducen teclas. El texto tecleado llega por WM_CHAR/IME (`InputGate`), como en la paleta; nunca se lee el portapapeles.
use crate::theme::{self as th, ActiveTheme};
use agm_core::library::VarFalta;
use agm_core::promptins::{self, Flow, Prepared, Step};
use gpui::*;

/// Líneas de la vista previa del texto a confirmar.
const PREVIEW_LINES: usize = 8;
/// Caracteres máximos del valor tecleado (la plantilla ya acota el total al insertar).
const MAX_VALUE: usize = 2000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AskEvent {
    /// Texto saneado listo para escribir en el terminal (sin Intro).
    Insert(Prepared),
    /// Esc, o nada que insertar tras sanear.
    Cancel,
}

pub struct PromptAskView {
    name: String,
    flow: Flow,
    step: Step,
    input: String,
    preedit: String,
}

impl EventEmitter<AskEvent> for PromptAskView {}

impl PromptAskView {
    /// `step` = el primer paso (`Ask` o `Confirm`) que ya calculó el anfitrión.
    pub fn new(name: &str, flow: Flow, step: Step) -> Self {
        PromptAskView {
            name: name.to_string(),
            flow,
            step,
            input: String::new(),
            preedit: String::new(),
        }
    }

    /// Texto confirmado por WM_CHAR/IME (solo cuando se pide un valor).
    pub fn commit(&mut self, text: &str, cx: &mut Context<Self>) {
        self.preedit.clear();
        if matches!(self.step, Step::Ask(_)) {
            let t: String = text.chars().filter(|c| !c.is_control()).collect();
            if self.input.chars().count() + t.chars().count() <= MAX_VALUE {
                self.input.push_str(&t);
            }
        }
        cx.notify();
    }

    pub fn preedit(&mut self, text: &str, cx: &mut Context<Self>) {
        self.preedit = text.chars().filter(|c| !c.is_control()).collect();
        cx.notify();
    }

    /// Siguiente paso tras un valor o una confirmación.
    fn advance(&mut self, cx: &mut Context<Self>) {
        self.step = self.flow.step();
        match &self.step {
            Step::Insert(p) => cx.emit(AskEvent::Insert(p.clone())),
            Step::Empty => cx.emit(AskEvent::Cancel),
            Step::Ask(_) | Step::Confirm(_) => {}
        }
        cx.notify();
    }

    /// Teclas con el diálogo abierto: consume todo salvo las de texto (llegan por WM_CHAR/IME).
    pub fn key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        match ks.key.as_str() {
            "escape" => cx.emit(AskEvent::Cancel),
            "enter" => match self.step.clone() {
                Step::Ask(v) => {
                    self.flow.answer(v, &self.input);
                    self.input.clear();
                    self.advance(cx);
                }
                Step::Confirm(_) => {
                    self.flow.confirm();
                    self.advance(cx);
                }
                Step::Insert(_) | Step::Empty => {}
            },
            "backspace" if matches!(self.step, Step::Ask(_)) && self.preedit.is_empty() => {
                if m.control {
                    self.input.clear();
                } else {
                    self.input.pop();
                }
            }
            _ if crate::keys::is_text_key(ks) => return false,
            _ => {}
        }
        cx.notify();
        true
    }

    /// Paso actual (ganchos de prueba).
    #[cfg(feature = "test-hooks")]
    pub fn step(&self) -> &Step {
        &self.step
    }
}

fn preview(p: &Prepared) -> Vec<String> {
    let mut v: Vec<String> = p
        .text
        .split('\n')
        .take(PREVIEW_LINES)
        .map(|l| {
            let l = l.replace('\t', "    ");
            if l.chars().count() > 100 {
                format!("{}…", l.chars().take(100).collect::<String>())
            } else {
                l
            }
        })
        .collect();
    if p.lines() > PREVIEW_LINES {
        v.push(format!("… (+{} líneas)", p.lines() - PREVIEW_LINES));
    }
    v
}

impl Render for PromptAskView {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let c = th::color;
        let title = format!("Plantilla: {}", self.name);
        let mut card = div()
            .id("dialogo-plantilla")
            .w(px(t.widths.dialog))
            .flex()
            .flex_col()
            .gap(px(t.space.s3))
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
                    .child(title),
            );
        let hint;
        match &self.step {
            Step::Ask(v) => {
                let v: VarFalta = *v;
                card = card
                    .child(
                        th::text(div(), t.text.base)
                            .text_color(c(t.fg.secondary))
                            .child(format!("Falta un valor: {}", promptins::var_label(v))),
                    )
                    .child(
                        th::text(div(), t.text.base)
                            .id("plantilla-valor")
                            .flex()
                            .flex_row()
                            .items_center()
                            .h(px(t.heights.button))
                            .px(px(t.space.s2))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .rounded(px(t.radii.sm))
                            .bg(c(t.bg.base))
                            .border(px(t.borders.marker))
                            .border_color(c(t.accent.base))
                            .font_family(crate::fonts::terminal_family())
                            .text_color(c(t.fg.primary))
                            .child(self.input.clone())
                            .child(
                                div()
                                    .flex_none()
                                    .child(self.preedit.clone())
                                    .underline(),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(t.borders.marker))
                                    .h(px(t.text.base.size))
                                    .bg(c(t.accent.text)),
                            ),
                    );
                hint = "Intro continúa · Esc cancela";
            }
            Step::Confirm(p) => {
                card = card
                    .child(
                        th::text(div(), t.text.base)
                            .text_color(c(t.fg.secondary))
                            .child(format!(
                                "Son {} líneas y la aplicación no activó el pegado entre corchetes: cada salto de línea llegará como Intro.",
                                p.lines()
                            )),
                    )
                    .child(
                        th::text(div(), t.text.sm)
                            .id("plantilla-vista-previa")
                            .flex()
                            .flex_col()
                            .p(px(t.space.s2))
                            .overflow_hidden()
                            .rounded(px(t.radii.sm))
                            .bg(c(t.bg.base))
                            .font_family(crate::fonts::terminal_family())
                            .text_color(c(t.fg.primary))
                            .children(preview(p).into_iter().map(|l| {
                                div().whitespace_nowrap().overflow_hidden().child(if l.is_empty() {
                                    " ".to_string()
                                } else {
                                    l
                                })
                            })),
                    )
                    .when_some(p.truncated.then_some(()), |d, _| {
                        d.child(
                            th::text(div(), t.text.sm)
                                .text_color(c(t.status.warn.fg))
                                .child("El texto se recortó al tope de inserción."),
                        )
                    });
                hint = "Intro inserta (sin Intro final) · Esc cancela";
            }
            Step::Insert(_) | Step::Empty => hint = "",
        }
        card = card.child(
            th::text(div(), t.text.xs)
                .text_color(c(t.fg.muted))
                .child(hint),
        );
        div()
            .id("velo-plantilla")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(th::alpha(t.scrim))
            .on_any_mouse_down(cx.listener(|_this, _e: &MouseDownEvent, _w, cx| {
                cx.emit(AskEvent::Cancel);
                cx.stop_propagation();
            }))
            .child(card)
    }
}

use gpui::prelude::FluentBuilder;
