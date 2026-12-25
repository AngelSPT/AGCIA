//! Lista independiente del mosaico. Conserva las filas ocultas para poder recuperarlas.
use super::*;

pub(super) fn render(entries: &[Entry], width: f32, cx: &mut Context<WorkspaceView>) -> AnyElement {
    let t = cx.theme();
    let c = th::color;
    let mut rows = div()
        .id("monitor-sidebar-scroll")
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .gap(px(t.space.s1))
        .px(px(t.space.s2))
        .pb(px(t.space.s2))
        .overflow_y_scroll();
    for entry in entries {
        let (key, agent) = (entry.key, entry.agent);
        let id = key.view.as_u64() as usize;
        let detail = entry.detail.clone();
        let (icon, tip) = if entry.hidden {
            (Icon::EyeOff, "Mostrar en el monitor")
        } else {
            (Icon::Eye, "Ocultar del monitor")
        };
        let label = div()
            .id(("monitor-row-label", id))
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(t.space.s1))
            .tooltip(move |_, cx| cx.new(|_| DragGhost(detail.clone())).into())
            .when(!entry.hidden, |d| {
                d.cursor_pointer()
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.select_monitor_terminal(key, agent, window, cx)
                    }))
            })
            .child(div().truncate().child(entry.project.clone()))
            .child(
                th::text(div(), t.text.xs)
                    .flex()
                    .items_center()
                    .gap(px(t.space.s1))
                    .text_color(c(t.fg.secondary))
                    .child(panel_view::agent_tag(t, agent))
                    .child(div().min_w_0().truncate().child(entry.name.clone())),
            );
        let eye = button(("monitor-eye", id), icon, tip, t)
            .when(entry.hidden, |d| d.text_color(c(t.fg.muted)))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                cx.stop_propagation();
                this.toggle_monitor_visibility(key, agent, window, cx);
            }));
        rows = rows.child(
            th::text(div(), t.text.sm)
                .w_full()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(t.space.s1))
                .pl(px(t.space.s2))
                .py(px(t.space.s2))
                .rounded(px(t.radii.sm))
                .border_l(px(t.borders.hairline))
                .border_color(c(if entry.active {
                    t.accent.base
                } else {
                    t.border.subtle
                }))
                .text_color(c(if entry.hidden {
                    t.fg.muted
                } else {
                    t.fg.primary
                }))
                .when(entry.active, |d| d.bg(c(t.bg.raised)))
                .child(label)
                .child(eye),
        );
    }
    let hidden = entries.iter().filter(|e| e.hidden).count();
    let heading = th::text(div(), t.text.sm)
        .flex_none()
        .flex()
        .items_center()
        .justify_between()
        .px(px(t.space.s3))
        .py(px(t.space.s2))
        .text_color(c(t.fg.primary))
        .child("Terminales")
        .when(hidden > 0, |d| {
            d.child(
                th::text(div(), t.text.xs)
                    .text_color(c(t.fg.secondary))
                    .child(if hidden == 1 {
                        "1 oculta".into()
                    } else {
                        format!("{hidden} ocultas")
                    }),
            )
        });
    div()
        .w(px(width))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .overflow_hidden()
        .border_l(px(t.borders.hairline))
        .border_color(c(t.border.subtle))
        .bg(c(t.bg.surface))
        .child(heading)
        .child(rows)
        .into_any_element()
}
