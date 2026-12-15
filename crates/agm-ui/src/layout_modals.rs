//! Diálogos modales de plantillas de layout (story 163, FR-111, S333):
//!
//! - [`LayoutSaveModel`] / [`LayoutSaveView`]: «Guardar layout como plantilla» (nombre, ámbito global/proyecto,
//!   comandos iniciales opcionales por cada panel `bash`).
//! - [`LayoutApplyModel`] / [`LayoutApplyView`]: «Aplicar plantilla» en otra pestaña de la misma carpeta o en la
//!   pestaña actual (exige confirmación explícita antes de reemplazar sesiones vivas y nunca mata nada sin ella).
use crate::panes::pane_kind_from_str;
use crate::theme::{self as th, ActiveTheme};
use agm_core::layout::PaneKind;
use agm_core::library::{LayoutTpl, LibError, LibraryStore, MAX_CMD, MAX_NAME};
use agm_core::names::pane_label;
use agm_core::state::LayoutState;
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Mensaje legible para errores de `Library` al guardar o editar plantillas de layout.
pub fn layout_lib_error_msg(e: &LibError) -> &'static str {
    match e {
        LibError::BadName => "Nombre no válido (1 a 60 caracteres, sin controles)",
        LibError::Duplicate => "Ya existe una plantilla de layout con ese nombre en este ámbito",
        LibError::NotFound => "La plantilla de layout ya no existe",
        LibError::BadLayout => "El layout no es válido (máximo 32 paneles y 16 niveles)",
        LibError::BadCmd => {
            "Comando inicial no válido (máx. 200 caracteres, sin controles, solo en paneles bash)"
        }
        LibError::ReadOnly => "La biblioteca es de una versión más nueva: solo lectura",
        LibError::Full => {
            "Se alcanzó el tope de 200 plantillas de layout: borra alguna antes de crear otra"
        }
        LibError::BadText => "Plantilla de layout no válida",
    }
}

/// Resumen legible de los paneles y comandos de un `LayoutState`.
pub fn layout_summary(layout: &LayoutState, cmds: &BTreeMap<u32, String>) -> String {
    let total = layout.panes.len();
    let counts = [
        ("bash", "bash"),
        ("claude", "claude"),
        ("antigravity", "agy"),
        ("codex", "codex"),
        ("opencode", "opencode"),
    ];
    let mut parts = Vec::new();
    for (kind, label) in counts {
        let n = layout.panes.iter().filter(|p| p.kind == kind).count();
        if n > 0 {
            parts.push(format!("{n} {label}"));
        }
    }
    let n_cmds = cmds.values().filter(|c| !c.trim().is_empty()).count();
    let cmd_part = match n_cmds {
        0 => String::new(),
        1 => " · 1 comando inicial".to_string(),
        n => format!(" · {n} comandos iniciales"),
    };
    let word = if total == 1 { "panel" } else { "paneles" };
    if parts.is_empty() {
        format!("{total} {word}{cmd_part}")
    } else {
        format!("{total} {word} ({}){cmd_part}", parts.join(", "))
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Modal «Guardar layout como plantilla»
// ---------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BashPaneCmd {
    pub id: u32,
    pub label: String,
    pub cmd: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveField {
    Name,
    Cmd(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutSaveModel {
    pub layout: LayoutState,
    pub project_name: String,
    pub has_project: bool,
    pub project_scope: bool,
    pub name: String,
    pub preedit: String,
    pub bash_panes: Vec<BashPaneCmd>,
    pub summary: String,
    pub focus: SaveField,
    pub error: Option<String>,
}

impl LayoutSaveModel {
    pub fn new(layout: LayoutState, project_name: String, has_project: bool) -> Self {
        let bash_panes = layout
            .panes
            .iter()
            .filter(|p| pane_kind_from_str(&p.kind) == PaneKind::Bash)
            .map(|p| BashPaneCmd {
                id: p.id,
                label: pane_label(PaneKind::Bash, &p.session, p.label.as_deref(), p.num),
                cmd: String::new(),
            })
            .collect();
        let summary = layout_summary(&layout, &BTreeMap::new());
        LayoutSaveModel {
            layout,
            project_name,
            has_project,
            project_scope: has_project,
            name: String::new(),
            preedit: String::new(),
            bash_panes,
            summary,
            focus: SaveField::Name,
            error: None,
        }
    }

    pub fn step_field(&mut self, delta: i32) {
        let total = 1 + self.bash_panes.len();
        let cur = match self.focus {
            SaveField::Name => 0,
            SaveField::Cmd(i) => (1 + i).min(total - 1),
        };
        let next = (cur as isize + delta as isize).rem_euclid(total as isize) as usize;
        self.focus = if next == 0 {
            SaveField::Name
        } else {
            SaveField::Cmd(next - 1)
        };
    }

    pub fn toggle_scope(&mut self) {
        if self.has_project {
            self.project_scope = !self.project_scope;
            self.error = None;
        }
    }

    pub fn insert(&mut self, s: &str) {
        self.error = None;
        let clean: String = s.chars().filter(|c| !c.is_control()).collect();
        if clean.is_empty() {
            return;
        }
        match self.focus {
            SaveField::Name => {
                for c in clean.chars() {
                    if self.name.chars().count() < MAX_NAME {
                        self.name.push(c);
                    }
                }
            }
            SaveField::Cmd(i) => {
                if let Some(p) = self.bash_panes.get_mut(i) {
                    for c in clean.chars() {
                        if p.cmd.chars().count() < MAX_CMD {
                            p.cmd.push(c);
                        }
                    }
                }
            }
        }
    }

    pub fn backspace(&mut self, clear_all: bool) {
        self.error = None;
        let target = match self.focus {
            SaveField::Name => &mut self.name,
            SaveField::Cmd(i) => match self.bash_panes.get_mut(i) {
                Some(p) => &mut p.cmd,
                None => return,
            },
        };
        if clear_all {
            target.clear();
        } else {
            target.pop();
        }
    }

    pub fn build_cmds(&self) -> BTreeMap<u32, String> {
        self.bash_panes
            .iter()
            .filter_map(|p| {
                let t = p.cmd.trim();
                (!t.is_empty()).then(|| (p.id, t.to_string()))
            })
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayoutSaveEvent {
    Saved { name: String, project_scope: bool },
    Cancel,
}

pub struct LayoutSaveView {
    m: LayoutSaveModel,
    store: Arc<LibraryStore>,
    project_path: Option<String>,
    appear: crate::motion::Motion,
}

impl EventEmitter<LayoutSaveEvent> for LayoutSaveView {}

impl LayoutSaveView {
    pub fn new(m: LayoutSaveModel, store: Arc<LibraryStore>, project_path: Option<String>) -> Self {
        LayoutSaveView {
            m,
            store,
            project_path,
            appear: crate::motion::entrance_motion(agm_theme::active()),
        }
    }

    pub fn commit(&mut self, text: &str, cx: &mut Context<Self>) {
        self.m.preedit.clear();
        self.m.insert(text);
        cx.notify();
    }

    pub fn preedit(&mut self, text: &str, cx: &mut Context<Self>) {
        self.m.preedit = text.chars().filter(|c| !c.is_control()).collect();
        cx.notify();
    }

    fn try_save(&mut self, cx: &mut Context<Self>) {
        let scope = self
            .m
            .project_scope
            .then(|| self.project_path.clone())
            .flatten();
        let cmds = self.m.build_cmds();
        match self
            .store
            .add_layout(&self.m.name, scope.as_deref(), self.m.layout.clone(), &cmds)
        {
            Ok(()) => cx.emit(LayoutSaveEvent::Saved {
                name: self.m.name.trim().to_string(),
                project_scope: scope.is_some(),
            }),
            Err(e) => self.m.error = Some(layout_lib_error_msg(&e).to_string()),
        }
    }

    /// Teclas con el diálogo abierto: consume todo salvo el texto (llega por WM_CHAR/IME).
    pub fn key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        let plain = !m.control && !m.alt && !m.platform;
        match ks.key.as_str() {
            "escape" if plain => cx.emit(LayoutSaveEvent::Cancel),
            "enter" if !m.alt && !m.platform => self.try_save(cx),
            "tab" if plain => self.m.step_field(if m.shift { -1 } else { 1 }),
            "down" if plain => self.m.step_field(1),
            "up" if plain => self.m.step_field(-1),
            "g" if m.control && !m.alt && !m.shift => self.m.toggle_scope(),
            "v" if m.control && !m.alt && !m.shift => {
                if let Some(t) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    let line = t.lines().next().unwrap_or("");
                    self.m.insert(line);
                }
            }
            "backspace" if self.m.preedit.is_empty() && !m.alt && !m.platform => {
                self.m.backspace(m.control)
            }
            _ if crate::keys::is_text_key(ks) => return false,
            _ => {}
        }
        cx.notify();
        true
    }
}

impl Render for LayoutSaveView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let v = crate::motion::step(&mut self.appear, window);
        let t = cx.theme();
        let c = th::color;
        let caret = || {
            div()
                .flex_none()
                .w(px(t.borders.marker))
                .h(px(t.text.base.size))
                .bg(c(t.accent.text))
        };
        let input_box =
            |id: (&'static str, usize), val: String, placeholder: &'static str, on: bool| {
                let empty = val.is_empty();
                th::text(div(), t.text.base)
                    .id(id)
                    .flex()
                    .flex_row()
                    .items_center()
                    .w_full()
                    .h(px(t.heights.button))
                    .px(px(t.space.s2))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .rounded(px(t.radii.sm))
                    .bg(c(t.bg.base))
                    .border(px(if on {
                        t.borders.marker
                    } else {
                        t.borders.hairline
                    }))
                    .border_color(c(if on { t.accent.base } else { t.border.default }))
                    .font_family(crate::fonts::terminal_family())
                    .text_color(c(if empty && !on {
                        t.fg.muted
                    } else {
                        t.fg.primary
                    }))
                    .child(if empty && !on {
                        placeholder.to_string()
                    } else {
                        val
                    })
                    .when(on && !self.m.preedit.is_empty(), |d| {
                        d.child(div().flex_none().underline().child(self.m.preedit.clone()))
                    })
                    .when(on, |d| d.child(caret()))
            };

        let name_on = self.m.focus == SaveField::Name;
        let mut card = div()
            .id("dialogo-guardar-layout")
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
                    .child("Guardar layout como plantilla"),
            )
            .child(
                th::text(div(), t.text.sm)
                    .text_color(c(t.fg.secondary))
                    .child(self.m.summary.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(t.space.s1))
                    .child(
                        th::text(div(), t.text.sm)
                            .text_color(c(t.fg.secondary))
                            .child("Nombre de la plantilla"),
                    )
                    .child(
                        input_box(
                            ("guardar-layout-campo", 0),
                            self.m.name.clone(),
                            "p. ej. Dev 2x1",
                            name_on,
                        )
                        .on_click(cx.listener(
                            |this, _e: &ClickEvent, _w, cx| {
                                this.m.focus = SaveField::Name;
                                cx.notify();
                            },
                        )),
                    ),
            );

        if !self.m.bash_panes.is_empty() {
            let mut cmds_box = div().flex().flex_col().gap(px(t.space.s2)).child(
                th::text(div(), t.text.sm)
                    .text_color(c(t.fg.secondary))
                    .child("Comandos iniciales en paneles bash (opcional)"),
            );
            for (i, bp) in self.m.bash_panes.iter().enumerate() {
                let on = self.m.focus == SaveField::Cmd(i);
                cmds_box = cmds_box.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(t.space.s1))
                        .child(
                            th::text(div(), t.text.xs)
                                .text_color(c(t.fg.muted))
                                .child(bp.label.clone()),
                        )
                        .child(
                            input_box(
                                ("guardar-layout-campo", i + 1),
                                bp.cmd.clone(),
                                "p. ej. pnpm dev (opcional)",
                                on,
                            )
                            .on_click(cx.listener(
                                move |this, _e: &ClickEvent, _w, cx| {
                                    this.m.focus = SaveField::Cmd(i);
                                    cx.notify();
                                },
                            )),
                        ),
                );
            }
            card = card.child(cmds_box);
        }

        let scope_label = if self.m.project_scope {
            format!("Ámbito: este proyecto ({})", self.m.project_name)
        } else {
            "Ámbito: global".to_string()
        };
        card = card
            .when_some(self.m.error.clone(), |d, err| {
                d.child(
                    th::text(div(), t.text.sm)
                        .px(px(t.space.s3))
                        .py(px(t.space.s2))
                        .rounded(px(t.radii.md))
                        .border(px(t.borders.hairline))
                        .border_color(c(t.status.error.fg))
                        .bg(c(t.status.error.tint))
                        .text_color(c(t.status.error.fg))
                        .child(err),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(t.space.s2))
                    .child(
                        th::control_button("guardar-layout-ambito", t)
                            .px(px(t.space.s3))
                            .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                                this.m.toggle_scope();
                                cx.notify();
                            }))
                            .child(th::text(div(), t.text.xs).child(scope_label)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(t.space.s2))
                            .child(
                                th::control_button("guardar-layout-cancelar", t)
                                    .px(px(t.space.s3))
                                    .on_click(cx.listener(|_this, _e: &ClickEvent, _w, cx| {
                                        cx.emit(LayoutSaveEvent::Cancel);
                                    }))
                                    .child(th::text(div(), t.text.sm).child("Cancelar")),
                            )
                            .child(
                                th::text(div(), t.text.sm)
                                    .id("guardar-layout-aceptar")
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
                                        this.try_save(cx);
                                        cx.notify();
                                    }))
                                    .child("Guardar"),
                            ),
                    ),
            )
            .child(
                th::text(div(), t.text.xs)
                    .text_color(c(t.fg.muted))
                    .child("Tab/↑↓ campo · Ctrl+G ámbito · Intro guarda · Esc cancela"),
            );

        div()
            .id("velo-guardar-layout")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(th::alpha(t.scrim))
            .on_any_mouse_down(cx.listener(|_this, _e: &MouseDownEvent, _w, cx| {
                cx.emit(LayoutSaveEvent::Cancel);
                cx.stop_propagation();
            }))
            .child(card)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Modal «Aplicar plantilla» (nueva pestaña o reemplazar actual con confirmación)
// ---------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyTarget {
    NewTab,
    ReplaceCurrent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyStep {
    /// Elegir destino: 0 = nueva pestaña de esta carpeta; 1 = reemplazar la pestaña actual.
    Choose { sel: usize },
    /// Confirmación obligatoria antes de matar las sesiones vivas de la pestaña actual (`0` = Cancelar).
    ConfirmReplace { focus: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyAction {
    Apply(ApplyTarget),
    Cancel,
    Stay,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutApplyModel {
    pub tpl: LayoutTpl,
    pub project_name: String,
    pub tab_title: String,
    pub current_sessions: usize,
    pub current_alive: usize,
    pub summary: String,
    pub step: ApplyStep,
}

impl LayoutApplyModel {
    pub fn new(
        tpl: LayoutTpl,
        project_name: String,
        tab_title: String,
        current_sessions: usize,
        current_alive: usize,
    ) -> Self {
        let summary = layout_summary(&tpl.layout, &tpl.cmds);
        LayoutApplyModel {
            tpl,
            project_name,
            tab_title,
            current_sessions,
            current_alive,
            summary,
            step: ApplyStep::Choose { sel: 0 },
        }
    }

    pub fn choose_move(&mut self, delta: i32) {
        if let ApplyStep::Choose { sel } = &mut self.step {
            *sel = (*sel as i32 + delta).clamp(0, 1) as usize;
        }
    }

    pub fn choose_select(&mut self, i: usize) {
        if let ApplyStep::Choose { sel } = &mut self.step {
            *sel = i.min(1);
        }
    }

    pub fn confirm_toggle_focus(&mut self) {
        if let ApplyStep::ConfirmReplace { focus } = &mut self.step {
            *focus = usize::from(*focus == 0);
        }
    }

    pub fn activate(&mut self) -> ApplyAction {
        match self.step {
            ApplyStep::Choose { sel: 0 } => ApplyAction::Apply(ApplyTarget::NewTab),
            ApplyStep::Choose { .. } => {
                if self.current_alive > 0 {
                    // S333 / AC3: pide confirmación con Cancelar enfocado y deja vivas las sesiones antiguas.
                    self.step = ApplyStep::ConfirmReplace { focus: 0 };
                    ApplyAction::Stay
                } else {
                    ApplyAction::Apply(ApplyTarget::ReplaceCurrent)
                }
            }
            ApplyStep::ConfirmReplace { focus: 0 } => ApplyAction::Cancel,
            ApplyStep::ConfirmReplace { .. } => ApplyAction::Apply(ApplyTarget::ReplaceCurrent),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum LayoutApplyEvent {
    Apply { tpl: LayoutTpl, target: ApplyTarget },
    Cancel,
}

pub struct LayoutApplyView {
    m: LayoutApplyModel,
    appear: crate::motion::Motion,
}

impl EventEmitter<LayoutApplyEvent> for LayoutApplyView {}

impl LayoutApplyView {
    pub fn new(m: LayoutApplyModel) -> Self {
        LayoutApplyView {
            m,
            appear: crate::motion::entrance_motion(agm_theme::active()),
        }
    }

    fn dispatch_activate(&mut self, cx: &mut Context<Self>) {
        match self.m.activate() {
            ApplyAction::Apply(target) => cx.emit(LayoutApplyEvent::Apply {
                tpl: self.m.tpl.clone(),
                target,
            }),
            ApplyAction::Cancel => cx.emit(LayoutApplyEvent::Cancel),
            ApplyAction::Stay => {}
        }
    }

    pub fn key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let ks = &ev.keystroke;
        let md = &ks.modifiers;
        let plain = !md.control && !md.alt && !md.platform;
        match self.m.step {
            ApplyStep::Choose { .. } => match ks.key.as_str() {
                "escape" if plain => cx.emit(LayoutApplyEvent::Cancel),
                "down" if plain => self.m.choose_move(1),
                "up" if plain => self.m.choose_move(-1),
                "tab" if plain => self.m.choose_move(if md.shift { -1 } else { 1 }),
                "home" if plain => self.m.choose_select(0),
                "end" if plain => self.m.choose_select(1),
                "enter" | "space" if plain && !md.shift => self.dispatch_activate(cx),
                _ => {}
            },
            ApplyStep::ConfirmReplace { .. } => match ks.key.as_str() {
                "escape" if plain => cx.emit(LayoutApplyEvent::Cancel),
                "tab" | "left" | "right" if plain => self.m.confirm_toggle_focus(),
                "enter" | "space" if plain && !md.shift => self.dispatch_activate(cx),
                _ => {}
            },
        }
        cx.notify();
        true
    }
}

impl Render for LayoutApplyView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let v = crate::motion::step(&mut self.appear, window);
        let t = cx.theme();
        let c = th::color;
        let mut card = div()
            .id("dialogo-aplicar-layout")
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
            .on_any_mouse_down(|_e, _w, cx| cx.stop_propagation());

        match self.m.step {
            ApplyStep::Choose { sel } => {
                let cmd_lines: Vec<(u32, String)> = self
                    .m
                    .tpl
                    .cmds
                    .iter()
                    .map(|(id, cmd)| (*id, cmd.clone()))
                    .collect();
                let option_row =
                    |id: (&'static str, usize), label: String, meta: String, on: bool| {
                        th::text(div(), t.text.base)
                            .id(id)
                            .pl(px(if on {
                                t.space.s3 - t.borders.marker
                            } else {
                                t.space.s3
                            }))
                            .pr(px(t.space.s3))
                            .py(px(t.space.s2))
                            .flex()
                            .flex_col()
                            .gap(px(t.space.s1))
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
                                    .text_color(c(if on { t.fg.primary } else { t.fg.secondary }))
                                    .child(label),
                            )
                            .child(
                                th::text(div(), t.text.xs)
                                    .text_color(c(t.fg.muted))
                                    .child(meta),
                            )
                    };
                let list = div()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(px(t.radii.md))
                    .border(px(t.borders.hairline))
                    .border_color(c(t.border.subtle))
                    .bg(c(t.bg.base))
                    .child(
                        option_row(
                            ("aplicar-layout-op", 0),
                            "Nueva pestaña de esta carpeta".into(),
                            format!(
                                "Abre otra pestaña de «{}» con sesiones tmux nuevas",
                                self.m.project_name
                            ),
                            sel == 0,
                        )
                        .on_click(cx.listener(
                            |this, e: &ClickEvent, _w, cx| {
                                this.m.choose_select(0);
                                if e.click_count() >= 2 {
                                    this.dispatch_activate(cx);
                                }
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        div()
                            .border_t(px(t.borders.hairline))
                            .border_color(c(t.border.subtle))
                            .child(
                                option_row(
                                    ("aplicar-layout-op", 1),
                                    "Reemplazar la pestaña actual".into(),
                                    format!(
                                        "Reemplaza «{}» tras confirmar (terminará {} sesión/es)",
                                        self.m.tab_title, self.m.current_sessions
                                    ),
                                    sel == 1,
                                )
                                .on_click(cx.listener(
                                    |this, e: &ClickEvent, _w, cx| {
                                        this.m.choose_select(1);
                                        if e.click_count() >= 2 {
                                            this.dispatch_activate(cx);
                                        }
                                        cx.notify();
                                    },
                                )),
                            ),
                    );
                card = card
                    .child(
                        th::text(div(), t.text.lg)
                            .text_color(c(t.fg.primary))
                            .child(format!("Aplicar plantilla: {}", self.m.tpl.name)),
                    )
                    .child(
                        th::text(div(), t.text.sm)
                            .text_color(c(t.fg.secondary))
                            .child(self.m.summary.clone()),
                    )
                    .when(!cmd_lines.is_empty(), |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(t.space.s1))
                                .p(px(t.space.s2))
                                .rounded(px(t.radii.sm))
                                .border(px(t.borders.hairline))
                                .border_color(c(t.border.subtle))
                                .bg(c(t.bg.base))
                                .children(cmd_lines.into_iter().map(|(id, cmd)| {
                                    th::text(div(), t.text.xs)
                                        .font_family(crate::fonts::terminal_family())
                                        .text_color(c(t.fg.secondary))
                                        .child(format!("bash #{}: {cmd}", id + 1))
                                })),
                        )
                    })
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
                                    .child("↑↓ elegir · Intro aplicar · Esc cancelar"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap(px(t.space.s2))
                                    .child(
                                        th::control_button("aplicar-layout-cancelar", t)
                                            .px(px(t.space.s3))
                                            .on_click(cx.listener(
                                                |_this, _e: &ClickEvent, _w, cx| {
                                                    cx.emit(LayoutApplyEvent::Cancel);
                                                },
                                            ))
                                            .child(th::text(div(), t.text.sm).child("Cancelar")),
                                    )
                                    .child(
                                        th::text(div(), t.text.sm)
                                            .id("aplicar-layout-continuar")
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
                                            .on_click(cx.listener(
                                                |this, _e: &ClickEvent, _w, cx| {
                                                    this.dispatch_activate(cx);
                                                    cx.notify();
                                                },
                                            ))
                                            .child("Aplicar"),
                                    ),
                            ),
                    );
            }
            ApplyStep::ConfirmReplace { focus } => {
                let button = |id: &'static str,
                              label: &'static str,
                              focused: bool,
                              color: u32,
                              border: u32| {
                    let mut b = th::text(div().id(id), t.text.sm)
                        .font_weight(th::weight(t.text.md.weight))
                        .flex()
                        .items_center()
                        .h(px(t.heights.button))
                        .px(px(t.space.s3))
                        .rounded(px(t.radii.md))
                        .border(px(t.borders.hairline))
                        .border_color(c(border))
                        .bg(c(t.bg.raised))
                        .text_color(c(color))
                        .cursor_pointer()
                        .hover(|s| s.bg(c(t.bg.overlay)))
                        .child(label);
                    if focused {
                        b = b.shadow(vec![th::ring(c(t.focus), t.borders.marker)]);
                    }
                    b
                };
                let body = format!(
                    "Se terminarán {} sesión(es) de terminal vivas de «{}» para aplicar «{}» con sesiones nuevas.",
                    self.m.current_alive, self.m.tab_title, self.m.tpl.name
                );
                card = card
                    .child(
                        th::text(div(), t.text.lg)
                            .text_color(c(t.fg.primary))
                            .child(format!("¿Reemplazar «{}»?", self.m.tab_title)),
                    )
                    .child(
                        th::text(div(), t.text.base)
                            .text_color(c(t.fg.secondary))
                            .child(body),
                    )
                    .child(
                        th::text(div(), t.text.sm)
                            .px(px(t.space.s3))
                            .py(px(t.space.s2))
                            .rounded(px(t.radii.md))
                            .border(px(t.borders.hairline))
                            .border_color(c(t.status.warn.fg))
                            .bg(c(t.status.warn.tint))
                            .text_color(c(t.status.warn.fg))
                            .child("Los procesos en ejecución en esos terminales se cerrarán al confirmar."),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap(px(t.space.s2))
                            .child(
                                button(
                                    "reemplazar-layout-cancelar",
                                    "Cancelar",
                                    focus == 0,
                                    t.fg.primary,
                                    t.border.strong,
                                )
                                .on_click(cx.listener(|_this, _e: &ClickEvent, _w, cx| {
                                    cx.emit(LayoutApplyEvent::Cancel);
                                })),
                            )
                            .child(
                                button(
                                    "reemplazar-layout-confirmar",
                                    "Reemplazar y terminar",
                                    focus == 1,
                                    t.status.error.fg,
                                    t.status.error.fg,
                                )
                                .on_click(cx.listener(|_this, _e: &ClickEvent, _w, cx| {
                                    cx.emit(LayoutApplyEvent::Apply {
                                        tpl: _this.m.tpl.clone(),
                                        target: ApplyTarget::ReplaceCurrent,
                                    });
                                })),
                            ),
                    );
            }
        }

        div()
            .id("velo-aplicar-layout")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(th::alpha(t.scrim))
            .on_any_mouse_down(cx.listener(|_this, _e: &MouseDownEvent, _w, cx| {
                cx.emit(LayoutApplyEvent::Cancel);
                cx.stop_propagation();
            }))
            .child(card)
    }
}

#[cfg(test)]
mod tests {
    use super::{ApplyAction, ApplyStep, ApplyTarget, LayoutApplyModel, LayoutSaveModel};
    use agm_core::layout::{Axis, Layout};
    use agm_core::library::LayoutTpl;
    use agm_core::state::PaneState;
    use std::collections::BTreeMap;

    fn sample_tpl() -> LayoutTpl {
        let mut l = Layout::new();
        l.split(Axis::Horizontal);
        l.split(Axis::Vertical);
        let st = l.export(vec![
            PaneState {
                id: 0,
                session: "p-0".into(),
                kind: "bash".into(),
                ..Default::default()
            },
            PaneState {
                id: 1,
                session: "p-1".into(),
                kind: "claude".into(),
                ..Default::default()
            },
            PaneState {
                id: 2,
                session: "p-2".into(),
                kind: "bash".into(),
                ..Default::default()
            },
        ]);
        let mut cmds = BTreeMap::new();
        cmds.insert(0, "pnpm dev".into());
        LayoutTpl {
            name: "Dev 2x1".into(),
            project: None,
            layout: st,
            cmds,
        }
    }

    #[test]
    fn save_model_edita_nombre_comandos_y_ambito() {
        let tpl = sample_tpl();
        let mut m = LayoutSaveModel::new(tpl.layout, "mi-app".into(), true);
        assert_eq!(m.bash_panes.len(), 2);
        assert!(m.project_scope);
        m.insert("Dev 2x1");
        assert_eq!(m.name, "Dev 2x1");
        m.step_field(1);
        m.insert("pnpm dev");
        m.step_field(1);
        m.insert("cargo watch");
        m.toggle_scope();
        assert!(!m.project_scope);
        let cmds = m.build_cmds();
        assert_eq!(cmds.get(&0).map(String::as_str), Some("pnpm dev"));
        assert_eq!(cmds.get(&2).map(String::as_str), Some("cargo watch"));
        assert!(!cmds.contains_key(&1));
    }

    #[test]
    fn apply_model_pide_confirmacion_con_sesiones_vivas_y_cancela_por_defecto() {
        let tpl = sample_tpl();
        // Opción 0 (nueva pestaña): aplica directo sin matar nada
        let mut m = LayoutApplyModel::new(tpl.clone(), "mi-app".into(), "mi-app".into(), 2, 2);
        assert_eq!(m.activate(), ApplyAction::Apply(ApplyTarget::NewTab));

        // Opción 1 (reemplazar pestaña actual con sesiones vivas): exige confirmación primero
        let mut m = LayoutApplyModel::new(tpl.clone(), "mi-app".into(), "mi-app".into(), 2, 2);
        m.choose_select(1);
        assert_eq!(m.activate(), ApplyAction::Stay);
        assert_eq!(m.step, ApplyStep::ConfirmReplace { focus: 0 });
        // Intro con el foco inicial (Cancelar) NO reemplaza ni mata
        assert_eq!(m.activate(), ApplyAction::Cancel);

        // Solo al mover el foco a confirmar y activar, aplica el reemplazo
        let mut m = LayoutApplyModel::new(tpl, "mi-app".into(), "mi-app".into(), 2, 2);
        m.choose_select(1);
        assert_eq!(m.activate(), ApplyAction::Stay);
        m.confirm_toggle_focus();
        assert_eq!(m.step, ApplyStep::ConfirmReplace { focus: 1 });
        assert_eq!(
            m.activate(),
            ApplyAction::Apply(ApplyTarget::ReplaceCurrent)
        );
    }

    #[test]
    fn apply_model_sin_sesiones_vivas_reemplaza_sin_confirmacion_extra() {
        let mut m = LayoutApplyModel::new(sample_tpl(), "mi-app".into(), "mi-app".into(), 1, 0);
        m.choose_select(1);
        assert_eq!(
            m.activate(),
            ApplyAction::Apply(ApplyTarget::ReplaceCurrent)
        );
    }

    #[test]
    fn resumen_de_layout_cuenta_codex_y_opencode() {
        use agm_core::state::{LayoutState, NodeState};
        let layout = LayoutState {
            root: NodeState::Leaf { id: 0 },
            focus: 0,
            next: 4,
            panes: vec![
                PaneState {
                    id: 0,
                    session: "s-0".into(),
                    kind: "bash".into(),
                    ..Default::default()
                },
                PaneState {
                    id: 1,
                    session: "s-1".into(),
                    kind: "codex".into(),
                    ..Default::default()
                },
                PaneState {
                    id: 2,
                    session: "s-2".into(),
                    kind: "opencode".into(),
                    ..Default::default()
                },
            ],
            maximized: None,
        };
        assert_eq!(
            super::layout_summary(&layout, &BTreeMap::new()),
            "3 paneles (1 bash, 1 codex, 1 opencode)"
        );
    }
}
