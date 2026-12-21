//! Gráficos del panel «Uso de IA» (story 64): tarjetas KPI con mini-barras, tokens por día, mapa de calor y tabla de
//! modelos. Solo `div`s con tokens de `agm-theme` (`usage.*`, S92): ni crates de gráficos ni colores/medidas literales.
use super::{Hover, UsageView};
use crate::motion::mix;
use crate::tabs::DragGhost;
use crate::theme as th;
use agm_core::usage::{self as um, Deltas, Provider, Summary, Totals};
use agm_theme::Theme;
use gpui::prelude::FluentBuilder;
use gpui::*;

/// Color de la serie de un proveedor.
pub fn provider_color(t: &Theme, p: Provider) -> u32 {
    match p {
        Provider::Anthropic => t.usage.anthropic,
        Provider::Google => t.usage.google,
        Provider::OpenAi => t.usage.openai,
        Provider::Other => t.usage.other,
    }
}

/// Color de un agente: el de su proveedor natural (`claude`→Anthropic, `codex`→OpenAI, `gemini`/`antigravity`→Google, `opencode`→Other).
pub fn agent_color(t: &Theme, id: &str) -> u32 {
    match id {
        "claude" => t.usage.anthropic,
        "codex" => t.usage.openai,
        "gemini" | "antigravity" => t.usage.google,
        "opencode" => t.usage.other,
        _ => t.usage.other,
    }
}

pub(super) fn tip(text: String) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |_w, cx| cx.new(|_| DragGhost(text.clone())).into()
}

/// Altura de una barra: proporcional al máximo, con un mínimo visible si el valor no es cero.
fn bar_h(v: u64, max: u64, full: f32, min: f32) -> f32 {
    if v == 0 || max == 0 {
        0.
    } else {
        (full * (v as f32 / max as f32)).max(min)
    }
}

/// Mini-barras por día de una tarjeta.
fn sparkline(t: &Theme, series: &[u64], color: u32) -> Div {
    let max = series.iter().copied().max().unwrap_or(0);
    div()
        .flex()
        .flex_row()
        .items_end()
        .gap(px(t.borders.hairline))
        .h(px(t.usage.spark_h))
        .w_full()
        .children(series.iter().map(|v| {
            let h = bar_h(*v, max, t.usage.spark_h, t.borders.marker);
            // día sin actividad: una marca tenue en la línea base
            div()
                .flex_1()
                .min_w(Pixels::ZERO)
                .h(px(if h > 0. { h } else { t.borders.hairline }))
                .bg(th::color(if h > 0. { color } else { t.usage.heat[1] }))
        }))
}

/// Chip de variación. Con el periodo anterior sin cobertura (`unavailable`) no hay porcentaje: «—» atenuado.
fn delta_chip(t: &Theme, d: Option<i32>, unavailable: bool) -> Option<AnyElement> {
    if unavailable {
        return Some(
            th::text(div(), t.text.xs)
                .id("delta-sin-datos")
                .flex_none()
                .px(px(t.space.s2))
                .text_color(th::color(t.fg.muted))
                .tooltip(tip(
                    "sin datos del periodo anterior (los transcripts antiguos ya no existen)"
                        .into(),
                ))
                .child("—")
                .into_any_element(),
        );
    }
    let d = d?;
    let st = if d >= 0 { t.status.ok } else { t.status.error };
    Some(
        th::text(div(), t.text.xs)
            .flex_none()
            .px(px(t.space.s2))
            .rounded(px(t.radii.sm))
            .bg(th::color(st.tint))
            .text_color(th::color(st.fg))
            .child(um::fmt_delta(d))
            .into_any_element(),
    )
}

#[allow(clippy::too_many_arguments)]
fn card(
    t: &Theme,
    hover: &Hover,
    cx: &Context<UsageView>,
    id: &'static str,
    label: &'static str,
    value: String,
    sub: String,
    chip: Option<AnyElement>,
    series: Vec<u64>,
    color: u32,
    hint: Option<String>,
) -> AnyElement {
    let c = th::color;
    hover
        .card(cx, id)
        .flex_1()
        .min_w(px(t.usage.card_min))
        .flex()
        .flex_col()
        .gap(px(t.space.s2))
        .p(px(t.space.s3))
        .when_some(hint, |d, h| d.tooltip(tip(h)))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    th::text(div(), t.text.xs)
                        .text_color(c(t.fg.muted))
                        .child(label),
                )
                .children(chip),
        )
        .child(
            th::text(div(), t.text.xl)
                .text_color(c(t.fg.primary))
                .child(value),
        )
        .child(
            th::text(div(), t.text.sm)
                .text_color(c(t.fg.secondary))
                .min_h(px(t.text.sm.line))
                .child(sub),
        )
        .child(sparkline(t, &series, color))
        .into_any_element()
}

/// Las 4 tarjetas KPI (S121, S120 y recomendaciones de QA 63): entrada con % desde caché, salida por turno, tareas/turnos y
/// tiempo de agente con «X reales · máx. N en paralelo». `approx` = cifras de tareas/tiempo calculadas con la lista truncada.
pub(super) fn kpi_cards(
    t: &Theme,
    s: &Summary,
    d: &Deltas,
    hover: &Hover,
    cx: &Context<UsageView>,
) -> AnyElement {
    let tot: &Totals = &s.totals;
    let ser = |f: fn(&um::Day) -> u64| -> Vec<u64> { s.days.iter().map(f).collect() };
    let approx = if tot.approx { "≈ " } else { "" };
    let input_sub = tot.cache_pct().map_or("sin datos".to_string(), |p| {
        format!("{} desde caché", um::fmt_pct(p))
    });
    let out_sub = tot.out_per_turn().map_or("sin datos".to_string(), |o| {
        format!("{} por turno", um::fmt_tokens(o))
    });
    let time_sub = match (tot.wall_ms, tot.max_conc) {
        (Some(w), Some(n)) => format!("{} reales · máx. {} en paralelo", um::fmt_dur(w), n),
        _ => "estimado (sin reloj real por agente)".to_string(),
    };
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(t.space.s3))
        .child(card(t, hover, cx, "kpi-in", "TOKENS DE ENTRADA", um::fmt_tokens(tot.input), input_sub, delta_chip(t, d.input, d.unavailable), ser(|x| x.input), t.usage.input, Some("entrada + caché creada + caché leída".into())))
        .child(card(t, hover, cx, "kpi-out", "TOKENS DE SALIDA", um::fmt_tokens(tot.output), out_sub, delta_chip(t, d.output, d.unavailable), ser(|x| x.output), t.usage.output, None))
        .child(card(t, hover, cx, "kpi-tasks", "TAREAS", format!("{approx}{}", um::fmt_int(u64::from(tot.tasks))), format!("{} turnos", um::fmt_int(tot.turns)), delta_chip(t, d.tasks, d.unavailable), ser(|x| x.turns), t.usage.input, Some("tarea = sesión; turno = respuesta del asistente".into())))
        .child(card(t, hover, cx, "kpi-time", "TIEMPO DE AGENTE", format!("{approx}{}", um::fmt_dur(tot.agent_ms)), time_sub, delta_chip(t, d.agent, d.unavailable), ser(|x| x.agent_ms), t.usage.input, Some("Estimado: suma del tiempo activo de cada sesión y subagente (huecos de hasta 5 min); con agentes en paralelo supera al reloj".into())))
        .into_any_element()
}

pub(super) fn section_title(t: &Theme, title: &'static str, right: Option<String>) -> Div {
    let c = th::color;
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(t.space.s3))
        .pb(px(t.space.s2))
        .border_b(px(t.borders.hairline))
        .border_color(c(t.border.subtle))
        .child(
            th::text(div(), t.text.xs)
                .text_color(c(t.fg.muted))
                .child(title),
        )
        .children(right.map(|r| {
            th::text(div(), t.text.xs)
                .text_color(c(t.fg.muted))
                .child(r)
        }))
}

pub(super) fn section(t: &Theme) -> Div {
    div()
        .flex_1()
        .min_w(px(t.usage.section_min))
        .flex()
        .flex_col()
        .gap(px(t.space.s3))
}

/// «Tokens por día»: entrada hacia arriba y salida hacia abajo de un eje central, cada una con su escala.
pub(super) fn tokens_by_day(
    t: &Theme,
    s: &Summary,
    hover: &Hover,
    cx: &Context<UsageView>,
) -> AnyElement {
    let c = th::color;
    let (max_in, max_out) = s.max_day_tokens();
    let (top_h, bot_h) = (t.usage.chart_h * 2. / 3., t.usage.chart_h / 3.);
    let n = s.days.len();
    let active = s.active_days;
    let tot = s.totals.input + s.totals.output;
    let right = if active > 0 {
        format!(
            "{active} de {n} días con actividad · {}/día",
            um::fmt_tokens(tot / u64::from(active))
        )
    } else {
        format!("0 de {n} días con actividad")
    };
    let cols =
        s.days.iter().enumerate().map(|(i, d)| {
            let hi = bar_h(d.input, max_in, top_h, t.borders.marker);
            let ho = bar_h(d.output, max_out, bot_h, t.borders.marker);
            let text = format!(
                "{} · entrada {} · salida {} · {} turnos",
                um::fmt_day(d.day),
                um::fmt_tokens(d.input),
                um::fmt_tokens(d.output),
                um::fmt_int(d.turns)
            );
            let (column, level) = hover.item(cx, ("dia", i), div());
            column
                .bg(mix(c(t.bg.base), c(t.bg.raised), level))
                .flex_1()
                .min_w(Pixels::ZERO)
                .h_full()
                .flex()
                .flex_col()
                .tooltip(tip(text))
                .child(
                    div().h(px(top_h)).flex().flex_col().justify_end().child(
                        div()
                            .w_full()
                            .h(px(hi))
                            .bg(mix(c(t.usage.input), c(t.accent.text), level)),
                    ),
                )
                .child(div().h(px(bot_h)).flex().flex_col().child(
                    div().w_full().h(px(ho)).bg(mix(
                        c(t.usage.output),
                        c(t.fg.primary),
                        level * 0.4,
                    )),
                ))
        });
    let mid = s
        .days
        .get(n / 2)
        .map(|d| um::fmt_day(d.day))
        .unwrap_or_default();
    let label = |txt: String| {
        th::text(div(), t.text.xs)
            .text_color(c(t.fg.muted))
            .child(txt)
    };
    section(t)
        .child(section_title(t, "TOKENS POR DÍA", Some(right)))
        .child(
            div()
                .flex()
                .flex_row()
                .gap(px(t.space.s2))
                .child(
                    div()
                        .flex_none()
                        .w(px(t.usage.num_w))
                        .h(px(t.usage.chart_h))
                        .flex()
                        .flex_col()
                        .justify_between()
                        .child(
                            div().child(label(um::fmt_tokens(max_in))).child(
                                th::text(div(), t.text.xs)
                                    .text_color(c(t.usage.input))
                                    .child("entrada"),
                            ),
                        )
                        .child(
                            div().child(label(um::fmt_tokens(max_out))).child(
                                th::text(div(), t.text.xs)
                                    .text_color(c(t.usage.output))
                                    .child("salida"),
                            ),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(Pixels::ZERO)
                        .h(px(t.usage.chart_h))
                        .flex()
                        .flex_row()
                        .gap(px(t.borders.hairline))
                        .children(cols),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .justify_between()
                .pl(px(t.usage.num_w + t.space.s2))
                .child(label(
                    s.days
                        .first()
                        .map(|d| um::fmt_day(d.day))
                        .unwrap_or_default(),
                ))
                .child(label(mid))
                .child(label("hoy".into())),
        )
        .into_any_element()
}

/// «Cuándo trabajas»: día de la semana (lunes arriba) × hora local; el nivel sale de turnos relativos al máximo.
pub(super) fn heatmap(
    t: &Theme,
    s: &Summary,
    hover: &Hover,
    cx: &Context<UsageView>,
) -> AnyElement {
    let c = th::color;
    let max = s.heat_max();
    let rows = (0..7).map(|wd| {
        let cells = (0..24).map(move |h| {
            let v = s.heat[wd][h];
            let lvl = um::heat_level(v, max);
            let text = if v == 0 {
                format!("{} {h} h · sin actividad", um::WEEKDAYS[wd])
            } else {
                format!("{} {h} h · {} turnos", um::WEEKDAYS[wd], um::fmt_int(v))
            };
            let (cell, level) = hover.item(cx, ("celda", wd * 24 + h), div());
            cell.border(px(t.borders.hairline))
                .border_color(c(t.fg.primary).opacity(level))
                .flex_1()
                .min_w(Pixels::ZERO)
                .h(px(t.usage.heat_row_h))
                .bg(c(t.usage.heat[lvl]))
                .tooltip(tip(text))
        });
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(t.borders.hairline))
            .child(
                th::text(div(), t.text.xs)
                    .flex_none()
                    .w(px(t.usage.heat_label_w))
                    .text_color(c(t.fg.muted))
                    .child(um::WEEKDAY_INITIALS[wd]),
            )
            .children(cells)
    });
    let hours = div()
        .flex()
        .flex_row()
        .pl(px(t.usage.heat_label_w + t.borders.hairline))
        .children([0, 6, 12, 18].map(|h| {
            th::text(div(), t.text.xs)
                .flex_1()
                .text_color(c(t.fg.muted))
                .child(h.to_string())
        }));
    let legend = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .gap(px(t.space.s1))
        .child(
            th::text(div(), t.text.xs)
                .text_color(c(t.fg.muted))
                .child("menos"),
        )
        .children(
            t.usage.heat[1..]
                .iter()
                .map(|col| div().size(px(t.usage.heat_row_h)).bg(c(*col))),
        )
        .child(
            th::text(div(), t.text.xs)
                .text_color(c(t.fg.muted))
                .child("más"),
        );
    section(t)
        .child(section_title(
            t,
            "CUÁNDO TRABAJAS",
            s.peak_label().map(|p| format!("más activo {p}")),
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(t.borders.hairline))
                .children(rows),
        )
        .child(hours)
        .child(legend)
        .into_any_element()
}

fn proportion_bar(t: &Theme, parts: &[(u32, f32)]) -> Div {
    div()
        .flex()
        .flex_row()
        .w_full()
        .h(px(t.usage.bar_h))
        .rounded(px(t.radii.sm))
        .overflow_hidden()
        .bg(th::color(t.bg.raised))
        .children(
            parts
                .iter()
                .map(|(col, f)| div().w(relative(*f)).h_full().bg(th::color(*col))),
        )
}

/// Cabecera de columnas numéricas de una tabla.
pub fn num_head(t: &Theme, cols: &[&'static str]) -> Div {
    let c = th::color;
    div()
        .flex()
        .flex_row()
        .gap(px(t.space.s3))
        .child(div().flex_1())
        .child(div().flex_none().w(px(t.usage.bar_w)))
        .children(cols.iter().map(|h| {
            th::text(div(), t.text.xs)
                .flex_none()
                .w(px(t.usage.num_w))
                .text_right()
                .text_color(c(t.fg.muted))
                .child(*h)
        }))
}

/// Celda numérica alineada a la derecha.
pub fn num_cell(t: &Theme, text: String, dim: bool) -> Div {
    th::text(div(), t.text.sm)
        .flex_none()
        .w(px(t.usage.num_w))
        .text_right()
        .text_color(th::color(if dim { t.fg.muted } else { t.fg.secondary }))
        .child(text)
}

/// Barra de proporción de una fila (ancho fijo de columna; relleno proporcional al máximo de la tabla).
pub fn row_bar(t: &Theme, v: u64, max: u64, color: u32) -> Div {
    let f = if max == 0 {
        0.
    } else {
        (v as f32 / max as f32).clamp(0., 1.)
    };
    let fill = if v > 0 {
        f.max(t.borders.hairline / t.usage.bar_w)
    } else {
        0.
    };
    div()
        .flex_none()
        .w(px(t.usage.bar_w))
        .h(px(t.usage.bar_h))
        .rounded(px(t.radii.sm))
        .bg(th::color(t.bg.raised))
        .overflow_hidden()
        .child(div().w(relative(fill)).h_full().bg(th::color(color)))
}

pub fn dot(t: &Theme, color: u32) -> Div {
    div()
        .flex_none()
        .size(px(t.usage.dot))
        .rounded(px(t.radii.lg))
        .bg(th::color(color))
}

/// «Modelos»: barra de proporción por proveedor (por entrada), leyenda y tabla con los 6 primeros y «N más».
pub(super) fn models(t: &Theme, s: &Summary, hover: &Hover, cx: &Context<UsageView>) -> AnyElement {
    let c = th::color;
    let total: u64 = s.providers.iter().map(|(_, v)| *v).sum();
    let parts: Vec<(u32, f32)> = s
        .providers
        .iter()
        .map(|(p, v)| (provider_color(t, *p), *v as f32 / total.max(1) as f32))
        .collect();
    let (top, more) = s.models_top(um::MODEL_ROWS);
    let max = top.first().map_or(0, |m| m.input);
    let count = s.models.len();
    let row = |i: usize,
               label: String,
               color: u32,
               m_in: u64,
               m_out: u64,
               turns: u64,
               bar: u64,
               dim: bool| {
        let (row, level) = hover.item(cx, ("uso-modelo", i), div());
        row.bg(mix(c(t.bg.base), c(t.bg.raised), level))
            .rounded(px(t.radii.sm))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(t.space.s3))
            .h(px(t.heights.session_row))
            .child(
                div()
                    .flex_1()
                    .min_w(Pixels::ZERO)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(t.space.s2))
                    .child(dot(t, color))
                    .child(
                        th::text(div(), t.text.base)
                            .min_w(Pixels::ZERO)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_color(c(if dim { t.fg.muted } else { t.fg.primary }))
                            .child(label),
                    ),
            )
            .child(row_bar(t, bar, max, color))
            .child(num_cell(t, um::fmt_tokens(m_in), dim))
            .child(num_cell(t, um::fmt_tokens(m_out), dim))
            .child(num_cell(t, um::fmt_int(turns), dim))
    };
    section(t)
        .child(section_title(
            t,
            "MODELOS",
            Some(if count == 1 {
                "1 modelo".into()
            } else {
                format!("{count} modelos")
            }),
        ))
        .when(total > 0, |d| {
            d.child(proportion_bar(t, &parts)).child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(t.space.s3))
                    .children(s.providers.iter().map(|(p, v)| {
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(t.space.s1))
                            .child(dot(t, provider_color(t, *p)))
                            .child(
                                th::text(div(), t.text.xs)
                                    .text_color(c(t.fg.secondary))
                                    .child(format!(
                                        "{} {}",
                                        p.name(),
                                        um::fmt_pct(*v as f64 / total as f64 * 100.)
                                    )),
                            )
                    })),
            )
        })
        .child(num_head(t, &["entrada", "salida", "turnos"]))
        .children(top.iter().enumerate().map(|(i, m)| {
            row(
                i,
                m.label.clone(),
                provider_color(t, m.provider),
                m.input,
                m.output,
                m.turns,
                m.input,
                false,
            )
        }))
        .children(more.map(|m| {
            row(
                top.len(),
                m.label,
                t.fg.muted,
                m.input,
                m.output,
                m.turns,
                0,
                true,
            )
        }))
        .when(count == 0, |d| {
            d.child(
                th::text(div(), t.text.sm)
                    .text_color(c(t.fg.muted))
                    .child("Sin modelos en este periodo"),
            )
        })
        .into_any_element()
}
