//! Piezas visuales de «Ajustes» (story 104): interruptor, caja de texto, etiqueta y MUESTRA de un tema. Solo tokens
//! (NFR-9); los colores de la muestra son los del propio tema que se dibuja, no los del tema activo.
use super::model::Edit;
use crate::theme::{self as th};
use agm_theme::Theme;
use gpui::prelude::FluentBuilder;
use gpui::*;

fn c(rgb: u32) -> Hsla {
    th::color(rgb)
}

/// Interruptor (pastilla con bola): `on` = acento, la bola a la derecha. Lleva además el texto «Sí/No» al lado.
pub fn switch(on: bool, t: &Theme) -> Div {
    let track = div()
        .flex()
        .flex_row()
        .items_center()
        .flex_none()
        .w(th::px(t.space.s6))
        .h(th::px(t.space.s4))
        .p(th::px(t.borders.marker))
        .rounded(th::px(t.radii.lg))
        .border(th::px(t.borders.hairline))
        .border_color(c(if on { t.accent.base } else { t.control.border }))
        .bg(c(if on { t.accent.base } else { t.bg.base }))
        .when(on, |d| d.justify_end())
        .when(!on, |d| d.justify_start());
    let knob = div()
        .flex_none()
        .size(th::px(t.space.s3))
        .rounded(th::px(t.radii.lg))
        .bg(c(if on {
            t.accent.on_accent
        } else {
            t.control.border
        }));
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(th::px(t.space.s2))
        .child(track.child(knob))
        .child(
            th::text(div(), t.text.sm)
                .w(th::px(t.space.s6 + t.space.s3))
                .text_color(c(if on { t.fg.primary } else { t.fg.secondary }))
                .child(if on { "Sí" } else { "No" }),
        )
}

/// Caja de texto de un campo. Reposo: valor (o marcador atenuado). Edición: borde de acento y cursor fijo (sin
/// parpadeo: ningún temporizador, AC4 de FR-81).
pub fn text_box(
    t: &Theme,
    value: Option<&str>,
    placeholder: &str,
    edit: Option<&Edit>,
    invalid: bool,
) -> Div {
    let border = if invalid {
        t.status.error.fg
    } else if edit.is_some() {
        t.accent.base
    } else {
        t.control.border
    };
    let mut b = th::text(div(), t.text.base)
        .flex()
        .flex_row()
        .items_center()
        .flex_1()
        .min_w_0()
        .h(th::px(t.heights.button))
        .px(th::px(t.space.s2))
        .overflow_hidden()
        .whitespace_nowrap()
        .rounded(th::px(t.radii.sm))
        .bg(c(t.bg.base))
        .border(th::px(if edit.is_some() || invalid {
            t.borders.marker
        } else {
            t.borders.hairline
        }))
        .border_color(c(border))
        .font_family(crate::fonts::terminal_family());
    b = match edit {
        Some(e) => {
            let (a, z) = e.split();
            b.text_color(c(t.fg.primary))
                .child(a.to_string())
                .child(
                    div()
                        .flex_none()
                        .w(th::px(t.borders.marker))
                        .h(th::px(t.text.base.size))
                        .bg(c(t.accent.text)),
                )
                .child(z.to_string())
        }
        None => match value {
            Some(v) => b.text_color(c(t.fg.primary)).child(v.to_string()),
            None => b.text_color(c(t.fg.muted)).child(placeholder.to_string()),
        },
    };
    b
}

/// Etiqueta pequeña (p. ej. «Al reiniciar»).
pub fn chip(t: &Theme, text: &str, color: u32) -> Div {
    th::text(div(), t.text.xs)
        .flex_none()
        .px(th::px(t.space.s2))
        .rounded(th::px(t.radii.sm))
        .border(th::px(t.borders.hairline))
        .border_color(c(color))
        .text_color(c(color))
        .child(text.to_string())
}

/// Punto de selección tipo «radio».
pub fn radio(on: bool, t: &Theme) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_none()
        .size(th::px(t.space.s4))
        .rounded(th::px(t.radii.lg))
        .border(th::px(t.borders.marker))
        .border_color(c(if on { t.accent.base } else { t.control.border }))
        .when(on, |d| {
            d.child(
                div()
                    .size(th::px(t.space.s2))
                    .rounded(th::px(t.radii.lg))
                    .bg(c(t.accent.base)),
            )
        })
}

/// Miniatura de la ventana con los colores del tema `p`: barra de título con acento, terminal con paleta ANSI y código
/// resaltado, y la barra de estado. `ui` es el tema activo (solo para medidas y tipografía compartidas).
pub fn theme_preview(p: &Theme, ui: &Theme) -> Div {
    let sp = |x: f32| th::px(x);
    let bar = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(sp(ui.space.s1))
        .h(sp(ui.space.s4))
        .px(sp(ui.space.s2))
        .bg(c(p.bg.surface))
        .child(
            div()
                .w(sp(ui.space.s5))
                .h(sp(ui.space.s1))
                .rounded(sp(ui.radii.sm))
                .bg(c(p.accent.base)),
        )
        .child(
            div()
                .w(sp(ui.space.s6))
                .h(sp(ui.space.s1))
                .rounded(sp(ui.radii.sm))
                .bg(c(p.fg.muted)),
        );
    let ansi = (1..=6).map(|i| {
        div()
            .size(sp(ui.space.s2))
            .rounded(sp(ui.radii.sm))
            .bg(c(p.terminal.ansi[i]))
    });
    let term = th::text(div(), ui.text.xs)
        .flex()
        .flex_col()
        .gap(sp(ui.space.s1))
        .p(sp(ui.space.s2))
        .bg(c(p.terminal.bg))
        .font_family(crate::fonts::terminal_family())
        .child(
            div()
                .flex()
                .flex_row()
                .gap(sp(ui.space.s2))
                .child(div().text_color(c(p.accent.text)).child("$"))
                .child(div().text_color(c(p.terminal.fg)).child("claude")),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .gap(sp(ui.space.s1))
                .child(div().text_color(c(p.syntax.keyword)).child("fn"))
                .child(div().text_color(c(p.syntax.function)).child("main"))
                .child(div().text_color(c(p.syntax.string)).child("\"ok\"")),
        )
        .child(div().flex().flex_row().gap(sp(ui.space.s1)).children(ansi));
    let status = th::text(div(), ui.text.xs)
        .flex()
        .flex_row()
        .items_center()
        .h(sp(ui.heights.status_bar))
        .px(sp(ui.space.s2))
        .bg(c(p.status_bar.bg))
        .text_color(c(p.status_bar.fg))
        .child("main · 3 sesiones");
    div()
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(sp(ui.radii.md))
        .border(sp(ui.borders.hairline))
        .border_color(c(p.border.default))
        .bg(c(p.bg.base))
        .child(bar)
        .child(term)
        .child(status)
}
