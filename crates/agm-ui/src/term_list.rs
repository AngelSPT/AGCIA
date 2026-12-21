//! Lista de terminales de una pestaña y botones «+» / «Claude» (story 41, FR-28, S63). Es una VISTA sobre el `Layout`:
//! una fila por panel en orden de `PaneId` (creación, estable al mover divisiones); no guarda nada propio. Con un solo
//! panel no hay columna (sin perder columnas, NFR-1): los botones van en la cabecera del panel.
use crate::action_icon::{button, glyph, Icon};
use crate::panes::TabPanes;
use crate::tabs::WorkspaceView;
use crate::theme::{self as th, ActiveTheme};
use agm_core::layout::{PaneId, PaneKind};
use agm_core::panel::SessionState;
use gpui::prelude::FluentBuilder;
use gpui::*;

/// Etiqueta de una fila: tipo + (sufijo `n` de la sesión `<slug>-<n>` + 1) (`bash 1`, `claude 2`; numeración desde 1 como
/// una lista de VS Code, QA 41 D1; el nombre de la sesión tmux no cambia). Sin sufijo reconocible se muestra el nombre tal cual.
pub fn label(kind: PaneKind, session: &str) -> String {
    agm_core::names::pane_label(kind, session, None, None)
}

/// Una fila de la lista.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: PaneId,
    pub kind: PaneKind,
    pub label: String,
    pub active: bool,
}

/// Filas de la pestaña: una por panel del `Layout`, ordenadas por `PaneId`.
pub fn rows(tp: &TabPanes) -> Vec<Row> {
    let mut ids = tp.layout.panes();
    ids.sort_unstable();
    let focus = tp.layout.focus();
    ids.into_iter()
        .filter_map(|id| {
            tp.panes.get(&id).map(|p| Row {
                id,
                kind: p.kind,
                label: agm_core::names::pane_label(p.kind, &p.session, p.label.as_deref(), p.num),
                active: id == focus,
            })
        })
        .collect()
}

/// Acciones de la pestaña. Los mismos iconos en cabecera y en columna estrecha.
pub fn actions(scope: usize, compact: bool, cx: &mut Context<WorkspaceView>) -> Div {
    let t = cx.theme();
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(t.space.s1))
        .child(
            button(
                ("terminal-mas", scope),
                Icon::Plus,
                agm_core::file_menu::NEW_TERMINAL,
                t,
            )
            .on_click(cx.listener(|this, _e: &ClickEvent, w, cx| this.add_terminal(w, cx))),
        )
        .when(!compact, |d| {
            d.child(
                div()
                    .h(px(t.space.s4))
                    .w(px(t.borders.hairline))
                    .bg(th::color(t.border.default)),
            )
        })
        .child(
            button(
                ("claude-aqui", scope),
                PaneKind::Claude.into(),
                agm_core::empty::CLAUDE_HERE,
                t,
            )
            .on_click(cx.listener(|this, _e: &ClickEvent, w, cx| this.open_claude_here(w, cx))),
        )
        .child(
            button(
                ("agy-aqui", scope),
                PaneKind::Antigravity.into(),
                agm_core::empty::ANTIGRAVITY_HERE,
                t,
            )
            .on_click(
                cx.listener(|this, _e: &ClickEvent, w, cx| this.open_antigravity_here(w, cx)),
            ),
        )
        .child(
            button(
                ("codex-aqui", scope),
                PaneKind::Codex.into(),
                agm_core::empty::CODEX_HERE,
                t,
            )
            .on_click(cx.listener(|this, _e: &ClickEvent, w, cx| this.open_codex_here(w, cx))),
        )
        .child(
            button(
                ("opencode-aqui", scope),
                PaneKind::OpenCode.into(),
                agm_core::empty::OPENCODE_HERE,
                t,
            )
            .on_click(cx.listener(|this, _e: &ClickEvent, w, cx| this.open_opencode_here(w, cx))),
        )
}

/// Columna fija a la derecha (con ≥ 2 terminales). `agg`: estado agregado de la pestaña para el glifo de las filas
/// `claude` (el listado de agentes no dice qué panel es cuál: nunca se casa por `pid` en reposo).
pub fn column(
    tp: &TabPanes,
    agg: Option<SessionState>,
    editing: Option<(PaneId, Entity<crate::tree_view::name_input::NameInput>)>,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let t = cx.theme();
    let list = rows(tp).into_iter().map(|r| {
        let id = r.id;
        let edit = editing
            .as_ref()
            .filter(|(e, _)| *e == id)
            .map(|(_, i)| i.clone());
        th::text(div(), t.text.sm)
            .id(("term-fila", id as usize))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(t.space.s2))
            .h(px(t.heights.tree_row))
            .px(px(t.space.s3))
            .border_l(px(t.borders.marker))
            .border_color(th::color(if r.active {
                t.accent.base
            } else {
                t.bg.surface
            }))
            .when(r.active, |d| d.bg(th::color(t.bg.raised)))
            .text_color(th::color(if r.active {
                t.fg.primary
            } else {
                t.fg.secondary
            }))
            .cursor_pointer()
            .hover(|s| s.bg(th::color(t.bg.raised)))
            // Story 115 (FR-91): doble clic = renombrar/renumerar en la propia fila (sin temporizadores).
            .on_click(cx.listener(move |this, e: &ClickEvent, w, cx| {
                this.focus_pane(id, cx);
                if e.click_count() >= 2 {
                    this.start_rename_pane(id, w, cx);
                }
            }))
            .child(glyph(r.kind.into()))
            .when_some(agg.filter(|_| r.kind.is_agent()), |d, st| {
                d.child(
                    div()
                        .flex_none()
                        .text_color(th::color(crate::panel_view::state_colors(t, st).0))
                        .child(st.glyph()),
                )
            })
            .child(match edit {
                Some(input) => div().flex_1().min_w_0().h_full().child(input),
                None => div().flex_1().min_w_0().overflow_hidden().child(r.label),
            })
            .child(
                // «×» por terminal (story 42): `muted` -> `primary` al pasar por encima; no activa la fila (stop_propagation).
                button(
                    ("term-cerrar", id as usize),
                    Icon::Close,
                    "Cerrar terminal",
                    t,
                )
                .on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| {
                    cx.stop_propagation();
                    this.request_close_pane(id, cx)
                })),
            )
    });
    let list: Vec<_> = list.collect();
    div()
        .id("term-lista")
        .flex_none()
        .w(px(t.widths.term_list))
        .h_full()
        .flex()
        .flex_col()
        .bg(th::color(t.bg.surface))
        .border_l(px(t.borders.hairline))
        .border_color(th::color(t.border.subtle))
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .h(px(t.heights.pane_header))
                .px(px(t.space.s2))
                .border_b(px(t.borders.hairline))
                .border_color(th::color(t.border.subtle))
                .child(actions(0, true, cx)),
        )
        .child(div().flex_1().min_h_0().overflow_hidden().children(list))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{label, PaneKind};

    #[test]
    fn etiqueta_tipo_mas_sufijo_de_la_sesion() {
        assert_eq!(label(PaneKind::Bash, "proyecto-0"), "bash 1");
        assert_eq!(label(PaneKind::Bash, "proyecto-1"), "bash 2");
        assert_eq!(label(PaneKind::Claude, "mi-proyecto-12"), "claude 13");
        assert_eq!(label(PaneKind::Antigravity, "mi-proyecto-1"), "agy 2");
        assert_eq!(label(PaneKind::Codex, "mi-proyecto-2"), "codex 3");
        assert_eq!(label(PaneKind::OpenCode, "mi-proyecto-3"), "opencode 4");
        assert_eq!(label(PaneKind::Bash, "rara"), "bash rara");
    }
}
