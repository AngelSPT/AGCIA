//! Diálogo de ejecución y confirmación de confianza de una tarea por proyecto (story 162, FR-110, S335).
//!
//! - [`TaskRunModel`] es puro y está probado sin GPUI: elige entre abrir un panel nuevo (por defecto, índice 0) o
//!   reutilizar un panel existente de la pestaña, y controla la confirmación de confianza por `sha256`.
//! - [`TaskRunView`] muestra siempre el **comando exacto** (sin interpolar el nombre) y el directorio antes de ejecutar.
use crate::theme::{self as th, ActiveTheme};
use agm_core::layout::PaneId;
use agm_core::tasks::Task;
use gpui::prelude::FluentBuilder;
use gpui::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetChoice {
    NewPanel,
    Pane(PaneId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelOption {
    pub id: PaneId,
    pub label: String,
    pub alive: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskRunModel {
    pub task: Task,
    pub dir_label: String,
    pub trusted: bool,
    pub read_only_trust: bool,
    pub options: Vec<PanelOption>,
    /// `0` = nuevo terminal (shell); `1..=options.len()` = panel existente `options[sel - 1]`.
    pub sel: usize,
}

impl TaskRunModel {
    pub fn new(
        task: Task,
        dir_label: String,
        trusted: bool,
        read_only_trust: bool,
        options: Vec<PanelOption>,
    ) -> Self {
        TaskRunModel {
            task,
            dir_label,
            trusted,
            read_only_trust,
            options,
            sel: 0,
        }
    }

    #[cfg(test)]
    pub fn count(&self) -> usize {
        1 + self.options.len()
    }

    pub fn move_sel(&mut self, delta: i32) {
        let max = self.options.len() as i32;
        self.sel = (self.sel as i32 + delta).clamp(0, max) as usize;
    }

    pub fn select(&mut self, i: usize) {
        self.sel = i.min(self.options.len());
    }

    pub fn target(&self) -> TargetChoice {
        if self.sel == 0 {
            TargetChoice::NewPanel
        } else {
            self.options
                .get(self.sel - 1)
                .map_or(TargetChoice::NewPanel, |o| TargetChoice::Pane(o.id))
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskRunEvent {
    Run {
        task: Task,
        target: TargetChoice,
        confirm_trust: bool,
    },
    Cancel,
}

pub struct TaskRunView {
    m: TaskRunModel,
    appear: crate::motion::Motion,
}

impl EventEmitter<TaskRunEvent> for TaskRunView {}

impl TaskRunView {
    pub fn new(m: TaskRunModel) -> Self {
        TaskRunView {
            m,
            appear: crate::motion::entrance_motion(agm_theme::active()),
        }
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        cx.emit(TaskRunEvent::Run {
            task: self.m.task.clone(),
            target: self.m.target(),
            confirm_trust: !self.m.trusted,
        });
    }

    /// Teclas con el diálogo abierto: consume todas las pulsaciones para que nada llegue al terminal.
    pub fn key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let ks = &ev.keystroke;
        let md = &ks.modifiers;
        let plain = !md.control && !md.alt && !md.platform;
        match ks.key.as_str() {
            "escape" if plain => cx.emit(TaskRunEvent::Cancel),
            "enter" | "space" if plain && !md.shift => self.confirm(cx),
            "down" if plain => self.m.move_sel(1),
            "up" if plain => self.m.move_sel(-1),
            "tab" if plain => self.m.move_sel(if md.shift { -1 } else { 1 }),
            "home" if plain => self.m.select(0),
            "end" if plain => self.m.select(self.m.options.len()),
            _ => {}
        }
        cx.notify();
        true
    }
}

impl Render for TaskRunView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let v = crate::motion::step(&mut self.appear, window);
        let t = cx.theme();
        let c = th::color;
        let title = if self.m.trusted {
            format!("Ejecutar tarea: {}", self.m.task.name)
        } else {
            format!("Confirmar tarea: {}", self.m.task.name)
        };
        let row_box =
            |id: (&'static str, usize), label: String, meta: String, warn_meta: bool, on: bool| {
                th::text(div(), t.text.base)
                    .id(id)
                    .h(px(t.heights.palette_row))
                    .pl(px(if on {
                        t.space.s3 - t.borders.marker
                    } else {
                        t.space.s3
                    }))
                    .pr(px(t.space.s3))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(t.space.s3))
                    .cursor_pointer()
                    .border_l(px(if on {
                        t.borders.marker
                    } else {
                        t.borders.hairline
                    }))
                    .border_color(c(if on { t.accent.base } else { t.border.subtle }))
                    .when(on, |d| d.bg(c(t.selection)))
                    .when(!on, |d| d.hover(|s| s.bg(c(t.bg.raised))))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_color(c(if on { t.fg.primary } else { t.fg.secondary }))
                            .child(label),
                    )
                    .child(
                        th::text(div(), t.text.xs)
                            .flex_none()
                            .text_color(c(if warn_meta {
                                t.status.error.fg
                            } else {
                                t.fg.muted
                            }))
                            .child(meta),
                    )
            };

        let mut list = div()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(t.radii.md))
            .border(px(t.borders.hairline))
            .border_color(c(t.border.subtle))
            .bg(c(t.bg.base))
            .child(
                row_box(
                    ("tarea-destino", 0),
                    "Nuevo terminal (shell)".into(),
                    if self.m.task.dir.is_some() {
                        format!("en {}", self.m.dir_label)
                    } else {
                        "panel nuevo en la raíz".into()
                    },
                    false,
                    self.m.sel == 0,
                )
                .on_click(cx.listener(|this, e: &ClickEvent, _w, cx| {
                    this.m.select(0);
                    if e.click_count() >= 2 {
                        this.confirm(cx);
                    }
                    cx.notify();
                })),
            );
        for (idx, opt) in self.m.options.iter().enumerate() {
            let row_idx = idx + 1;
            let on = self.m.sel == row_idx;
            let meta = if !opt.alive {
                "sin sesión viva".into()
            } else if self.m.task.dir.is_some() {
                "panel existente (su carpeta)".into()
            } else {
                "panel existente".into()
            };
            list = list.child(
                div()
                    .border_t(px(t.borders.hairline))
                    .border_color(c(t.border.subtle))
                    .child(
                        row_box(
                            ("tarea-destino", row_idx),
                            opt.label.clone(),
                            meta,
                            !opt.alive,
                            on,
                        )
                        .on_click(cx.listener(
                            move |this, e: &ClickEvent, _w, cx| {
                                this.m.select(row_idx);
                                if e.click_count() >= 2 {
                                    this.confirm(cx);
                                }
                                cx.notify();
                            },
                        )),
                    ),
            );
        }

        let dir_note = if self.m.task.dir.is_some() && self.m.sel > 0 {
            format!(
                "Directorio configurado: {} (solo aplica al abrir un panel nuevo)",
                self.m.dir_label
            )
        } else {
            format!("Directorio: {}", self.m.dir_label)
        };

        let run_label = if self.m.trusted {
            "Ejecutar"
        } else {
            "Confiar y ejecutar"
        };
        let mut card = div()
            .id("dialogo-tarea")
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
            .when(v < 1.0, |d| {
                d.opacity(v)
                    .mt(px(crate::motion::slide_offset(v, t.space.s2)))
            })
            .on_any_mouse_down(|_e, _w, cx| cx.stop_propagation())
            .child(
                th::text(div(), t.text.lg)
                    .text_color(c(t.fg.primary))
                    .child(title),
            );
        if !self.m.trusted {
            let warn_text = if self.m.read_only_trust {
                "Primera ejecución o tasks.toml cambió. Confirma el comando exacto antes de ejecutar (tasks-trust.json es de solo lectura: volverá a preguntar)."
            } else {
                "Primera ejecución o tasks.toml cambió. Confirma que deseas ejecutar exactamente este comando:"
            };
            card = card.child(
                th::text(div(), t.text.sm)
                    .px(px(t.space.s3))
                    .py(px(t.space.s2))
                    .rounded(px(t.radii.md))
                    .border(px(t.borders.hairline))
                    .border_color(c(t.status.warn.fg))
                    .bg(c(t.status.warn.tint))
                    .text_color(c(t.status.warn.fg))
                    .child(warn_text),
            );
        }
        card = card
            .child(
                th::text(div(), t.text.sm)
                    .id("tarea-comando")
                    .p(px(t.space.s2))
                    .rounded(px(t.radii.sm))
                    .border(px(t.borders.hairline))
                    .border_color(c(t.border.subtle))
                    .bg(c(t.bg.base))
                    .font_family(crate::fonts::terminal_family())
                    .text_color(c(t.fg.primary))
                    .child(self.m.task.command.clone()),
            )
            .child(
                th::text(div(), t.text.sm)
                    .text_color(c(t.fg.secondary))
                    .child(dir_note),
            )
            .child(
                th::text(div(), t.text.sm)
                    .text_color(c(t.fg.secondary))
                    .child("¿Dónde ejecutar?"),
            )
            .child(list)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(t.space.s2))
                    .child(
                        th::text(div(), t.text.xs)
                            .text_color(c(t.fg.muted))
                            .child("↑↓ elegir · Intro ejecutar · Esc cancelar"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(t.space.s2))
                            .child(
                                th::control_button("tarea-cancelar", t)
                                    .px(px(t.space.s3))
                                    .on_click(cx.listener(|_this, _e: &ClickEvent, _w, cx| {
                                        cx.emit(TaskRunEvent::Cancel);
                                    }))
                                    .child(th::text(div(), t.text.sm).child("Cancelar")),
                            )
                            .child(
                                th::text(div(), t.text.sm)
                                    .id("tarea-ejecutar")
                                    .h(px(t.heights.button))
                                    .px(px(t.space.s3))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(t.radii.md))
                                    .cursor_pointer()
                                    .bg(c(t.accent.base))
                                    .hover(|s| s.bg(c(t.accent.hover)))
                                    .text_color(c(t.accent.on_accent))
                                    .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                                        this.confirm(cx);
                                    }))
                                    .child(run_label),
                            ),
                    ),
            );
        div()
            .id("velo-tarea")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(th::alpha(t.scrim))
            .on_any_mouse_down(cx.listener(|_this, _e: &MouseDownEvent, _w, cx| {
                cx.emit(TaskRunEvent::Cancel);
                cx.stop_propagation();
            }))
            .child(card)
    }
}

#[cfg(test)]
mod tests {
    use super::{PanelOption, TargetChoice, TaskRunModel};
    use agm_core::tasks::Task;

    fn sample_task() -> Task {
        Task {
            name: "a; rm -rf ~".into(),
            command: "pnpm dev".into(),
            dir: Some("apps/web".into()),
            key: None,
        }
    }

    #[test]
    fn seleccion_de_panel_y_confirmacion() {
        let mut m = TaskRunModel::new(
            sample_task(),
            "Raíz / apps/web".into(),
            false,
            false,
            vec![
                PanelOption {
                    id: 1,
                    label: "bash 1".into(),
                    alive: true,
                },
                PanelOption {
                    id: 2,
                    label: "claude 2".into(),
                    alive: false,
                },
            ],
        );
        assert_eq!(m.count(), 3);
        assert_eq!(m.target(), TargetChoice::NewPanel);
        m.move_sel(1);
        assert_eq!(m.target(), TargetChoice::Pane(1));
        m.move_sel(1);
        assert_eq!(m.target(), TargetChoice::Pane(2));
        m.move_sel(5);
        assert_eq!(m.sel, 2);
        m.move_sel(-5);
        assert_eq!(m.target(), TargetChoice::NewPanel);
    }
}
