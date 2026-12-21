//! Tab «Trabajo» (story 65, FR-46; S123): una tarjeta por proyecto abierto con sesiones de Claude, tiempo activo, rama y commits
//! del día y estado de stories. Solo `div`s con tokens de `agm-theme` (sin colores ni medidas literales, S92) y solo cifras,
//! fechas y asuntos de commits: jamás texto de conversaciones.
use super::charts::{dot, section_title, tip};
use super::{Hover, UsageView};
use crate::theme as th;
use agm_core::agf::StoryCounts;
use agm_core::usage as um;
use agm_core::work::{fmt_time, ProjectWork, Work};
use agm_theme::Theme;
use gpui::prelude::FluentBuilder;
use gpui::*;

/// Asuntos de commits visibles por proyecto antes de «y N más».
const SUBJECTS_SHOWN: usize = 5;

fn muted(t: &Theme, size: agm_theme::TextStyle, s: impl Into<SharedString>) -> Div {
    th::text(div(), size)
        .text_color(th::color(t.fg.muted))
        .child(s.into())
}

/// Una cifra con su etiqueta.
fn stat(t: &Theme, label: &'static str, value: String) -> Div {
    div()
        .flex()
        .flex_col()
        .min_w(Pixels::ZERO)
        .child(muted(t, t.text.xs, label))
        .child(
            th::text(div(), t.text.lg)
                .text_color(th::color(t.fg.primary))
                .child(value),
        )
}

/// Barra de proporción de stories por estado y su leyenda.
fn stories(t: &Theme, label: String, s: &StoryCounts) -> Div {
    let c = th::color;
    let total = s.total().max(1) as f32;
    let parts: [(&'static str, u32, u32); 4] = [
        ("completadas", s.completada, t.status.ok.fg),
        ("en progreso", s.en_progreso, t.status.working.fg),
        ("bloqueadas", s.bloqueada, t.status.error.fg),
        ("pendientes", s.pendiente, t.fg.muted),
    ];
    div()
        .flex()
        .flex_col()
        .gap(px(t.space.s2))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(t.space.s3))
                .child(muted(t, t.text.xs, "STORIES"))
                .child(
                    muted(t, t.text.xs, label)
                        .min_w(Pixels::ZERO)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis(),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .w_full()
                .h(px(t.usage.bar_h))
                .rounded(px(t.radii.sm))
                .overflow_hidden()
                .bg(c(t.bg.raised))
                .children(
                    parts
                        .iter()
                        .filter(|p| p.1 > 0)
                        .map(|p| div().w(relative(p.1 as f32 / total)).h_full().bg(c(p.2))),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(t.space.s3))
                .children(parts.iter().map(|(name, n, col)| {
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(t.space.s1))
                        .child(dot(t, *col))
                        .child(
                            th::text(div(), t.text.xs)
                                .text_color(c(t.fg.secondary))
                                .child(format!("{} {name}", um::fmt_int(u64::from(*n)))),
                        )
                })),
        )
}

/// Rama y commits del día. `None` si no hay nada que decir (helper antiguo).
fn commits(t: &Theme, p: &ProjectWork) -> Div {
    let c = th::color;
    let head = |right: String| {
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(t.space.s3))
            .child(muted(t, t.text.xs, "COMMITS DE HOY"))
            .child(muted(t, t.text.xs, right))
    };
    let Some(r) = &p.repo else {
        return div()
            .flex()
            .flex_col()
            .gap(px(t.space.s1))
            .child(head("n/d".into()))
            .child(muted(
                t,
                t.text.sm,
                "El helper instalado no informa de git: reinstálalo con scripts/install-helper.sh",
            ));
    };
    match r.state.as_str() {
        "ok" => {
            let branch = if r.detached {
                format!("HEAD desacoplado en {}", r.branch)
            } else if r.branch.is_empty() {
                "sin rama".to_string()
            } else {
                format!("rama {}", r.branch)
            };
            let n = r.commits as usize;
            div()
                .flex()
                .flex_col()
                .gap(px(t.space.s1))
                .child(head(branch))
                .when(n == 0, |d| d.child(muted(t, t.text.sm, "Sin commits hoy")))
                .children(r.subjects.iter().take(SUBJECTS_SHOWN).map(|s| {
                    th::text(div(), t.text.sm)
                        .min_w(Pixels::ZERO)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_color(c(t.fg.secondary))
                        .child(s.clone())
                }))
                .when(n > SUBJECTS_SHOWN, |d| {
                    d.child(muted(t, t.text.xs, format!("y {} más", n - SUBJECTS_SHOWN)))
                })
        }
        "norepo" => div()
            .flex()
            .flex_col()
            .gap(px(t.space.s1))
            .child(head("sin git".into()))
            .child(muted(t, t.text.sm, "La carpeta no es un repositorio git")),
        "nogit" => div()
            .flex()
            .flex_col()
            .gap(px(t.space.s1))
            .child(head("sin git".into()))
            .child(muted(t, t.text.sm, "git no está instalado")),
        _ => div()
            .flex()
            .flex_col()
            .gap(px(t.space.s1))
            .child(head("n/d".into()))
            .child(muted(t, t.text.sm, "No se pudo consultar git")),
    }
}

/// Últimas sesiones de Claude (fecha, tiempo activo y turnos; sin texto).
fn sessions(t: &Theme, p: &ProjectWork, off_min: i64) -> Div {
    let c = th::color;
    let right = if p.last.len() as u32 == p.sessions {
        String::new()
    } else {
        format!(
            "últimas {} de {}",
            p.last.len(),
            um::fmt_int(u64::from(p.sessions))
        )
    };
    let empty = if p.ambiguous {
        "Carpeta ambigua: otro proyecto abierto comparte su nombre de carpeta de transcripts, así que no se pueden repartir sus sesiones"
    } else {
        "Sin sesiones de IA en WSL para esta carpeta"
    };
    div()
        .flex()
        .flex_col()
        .gap(px(t.space.s1))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(t.space.s3))
                .child(muted(t, t.text.xs, "ÚLTIMAS SESIONES"))
                .child(muted(t, t.text.xs, right)),
        )
        .when(p.last.is_empty(), |d| d.child(muted(t, t.text.sm, empty)))
        .children(p.last.iter().map(|s| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(t.space.s3))
                .child(
                    th::text(div(), t.text.sm)
                        .flex_none()
                        .text_color(c(t.fg.primary))
                        .child(fmt_time(s.start_ms, off_min)),
                )
                .child(
                    th::text(div(), t.text.sm)
                        .text_color(c(t.fg.secondary))
                        .child(format!("{} activos", um::fmt_dur(s.active_ms))),
                )
                .child(muted(
                    t,
                    t.text.sm,
                    format!(
                        "{} {}",
                        um::fmt_int(s.turns),
                        if s.turns == 1 { "turno" } else { "turnos" }
                    ),
                ))
        }))
}

fn card(
    t: &Theme,
    i: usize,
    p: &ProjectWork,
    off_min: i64,
    hover: &Hover,
    cx: &Context<UsageView>,
) -> AnyElement {
    let c = th::color;
    let active = if p.sessions == 0 {
        "—".to_string()
    } else {
        um::fmt_dur(p.active_ms)
    };
    let today = p
        .repo
        .as_ref()
        .filter(|r| r.state == "ok")
        .map_or("—".to_string(), |r| um::fmt_int(u64::from(r.commits)));
    hover
        .card(cx, ("trabajo-proyecto", i))
        .flex_1()
        .min_w(px(t.usage.section_min))
        .flex()
        .flex_col()
        .gap(px(t.space.s3))
        .p(px(t.space.s3))
        .child(
            div()
                .flex()
                .flex_col()
                .min_w(Pixels::ZERO)
                .child(
                    th::text(div(), t.text.md)
                        .min_w(Pixels::ZERO)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_color(c(t.fg.primary))
                        .child(p.name.clone()),
                )
                .child(
                    th::text(div(), t.text.xs)
                        .id(("trabajo-ruta", i))
                        .min_w(Pixels::ZERO)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_color(c(t.fg.muted))
                        .tooltip(tip(p.path.clone()))
                        .child(p.path.clone()),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .gap(px(t.space.s5))
                .child(stat(t, "sesiones", um::fmt_int(u64::from(p.sessions))))
                .child(stat(t, "tiempo activo", active))
                .child(stat(t, "commits hoy", today)),
        )
        .child(sessions(t, p, off_min))
        .child(commits(t, p))
        .children(
            p.stories
                .as_ref()
                .filter(|s| s.stories.total() > 0)
                .map(|s| stories(t, s.label(), &s.stories)),
        )
        .into_any_element()
}

/// Lista de proyectos (o el aviso de que no hay ninguno abierto).
pub(super) fn list(t: &Theme, w: &Work, hover: &Hover, cx: &Context<UsageView>) -> AnyElement {
    let n = w.rows.len();
    let right = if n == 1 {
        "1 proyecto".to_string()
    } else {
        format!("{n} proyectos")
    };
    let right = if w.truncated {
        format!("{right} · sesiones ≈ (lista truncada)")
    } else {
        right
    };
    div()
        .flex()
        .flex_col()
        .gap(px(t.space.s4))
        .child(section_title(t, "PROYECTOS DE AGCIA", Some(right)))
        .when(n == 0, |d| {
            d.child(muted(t, t.text.sm, "No hay proyectos abiertos en AGCIA."))
        })
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(t.space.s4))
                .children(
                    w.rows
                        .iter()
                        .enumerate()
                        .map(|(i, p)| card(t, i, p, w.off_min, hover, cx)),
                ),
        )
        .into_any_element()
}
