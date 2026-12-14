//! Sección «Plantillas de layout» de Ajustes (story 163, FR-111, S333; architecture §18.2).
//!
//! - [`LayoutTplModel`] es puro y está probado sin GPUI: lista (globales + las del proyecto activo), guardado del
//!   layout de la pestaña activa, edición de nombre/ámbito/comandos iniciales (solo en paneles `bash`), borrado con
//!   doble pulsación de Supr y mensajes de `LibError`. Opera sobre `LibraryStore` (`library.json`).
//! - El botón «Aplicar» emite [`SettingsEvent::ApplyLayout`] para cerrar Ajustes y abrir el diálogo de aplicación
//!   (nueva pestaña o reemplazar pestaña actual tras confirmar).
use super::widgets;
use super::{SettingsEvent, SettingsView};
use crate::layout_modals::{layout_lib_error_msg, layout_summary, BashPaneCmd};
use crate::panes::pane_kind_from_str;
use crate::theme::{self as th, ActiveTheme};
use agm_core::layout::PaneKind;
use agm_core::library::{check_layout, LibError, Library, LibraryStore, MAX_CMD, MAX_NAME};
use agm_core::names::pane_label;
use agm_core::state::LayoutState;
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutRow {
    pub name: String,
    pub project: bool,
    pub layout: LayoutState,
    pub cmds: BTreeMap<u32, String>,
    pub summary: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutEField {
    Name,
    Cmd(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutEditor {
    pub orig: Option<(String, bool, LayoutState, BTreeMap<u32, String>)>,
    pub name: String,
    pub project: bool,
    pub layout: LayoutState,
    pub bash_panes: Vec<BashPaneCmd>,
    pub field: LayoutEField,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Msg {
    pub text: String,
    pub error: bool,
}

fn ok(text: impl Into<String>) -> Option<Msg> {
    Some(Msg {
        text: text.into(),
        error: false,
    })
}

fn err(text: impl Into<String>) -> Option<Msg> {
    Some(Msg {
        text: text.into(),
        error: true,
    })
}

#[derive(Default)]
pub struct LayoutTplModel {
    pub rows: Vec<LayoutRow>,
    pub sel: usize,
    pub focus: bool,
    pub edit: Option<LayoutEditor>,
    pub msg: Option<Msg>,
    pub arm_delete: bool,
    pub store: Option<Arc<LibraryStore>>,
    pub project: Option<String>,
    pub active_layout: Option<LayoutState>,
}

pub fn rows_of(lib: &Library, project: Option<&str>) -> Vec<LayoutRow> {
    lib.layouts_for(project)
        .into_iter()
        .map(|t| LayoutRow {
            name: t.name.clone(),
            project: t.project.is_some(),
            summary: layout_summary(&t.layout, &t.cmds),
            layout: t.layout.clone(),
            cmds: t.cmds.clone(),
        })
        .collect()
}

fn bash_panes_of(layout: &LayoutState, cmds: &BTreeMap<u32, String>) -> Vec<BashPaneCmd> {
    layout
        .panes
        .iter()
        .filter(|p| pane_kind_from_str(&p.kind) == PaneKind::Bash)
        .map(|p| BashPaneCmd {
            id: p.id,
            label: pane_label(PaneKind::Bash, &p.session, p.label.as_deref(), p.num),
            cmd: cmds.get(&p.id).cloned().unwrap_or_default(),
        })
        .collect()
}

fn valid_name_str(n: &str) -> bool {
    let t = n.trim();
    let c = t.chars().count();
    (1..=MAX_NAME).contains(&c) && !t.chars().any(char::is_control)
}

impl LayoutTplModel {
    #[cfg(test)]
    pub fn new(
        store: Option<Arc<LibraryStore>>,
        project: Option<String>,
        active_layout: Option<LayoutState>,
    ) -> Self {
        let mut m = LayoutTplModel {
            store,
            project,
            active_layout,
            ..Default::default()
        };
        m.refresh();
        m
    }

    pub fn set_source(
        &mut self,
        store: Option<Arc<LibraryStore>>,
        project: Option<String>,
        active_layout: Option<LayoutState>,
    ) {
        self.store = store;
        self.project = project;
        self.active_layout = active_layout;
        self.edit = None;
        self.arm_delete = false;
        self.refresh();
    }

    pub fn refresh(&mut self) {
        self.rows = match &self.store {
            Some(s) => rows_of(&s.snapshot(), self.project.as_deref()),
            None => vec![],
        };
        self.sel = self.sel.min(self.rows.len().saturating_sub(1));
    }

    pub fn store_note(&self) -> Option<String> {
        let s = self.store.as_ref()?;
        s.warning().map(str::to_string).or_else(|| {
            s.read_only()
                .then(|| "La biblioteca es de una versión más nueva: solo lectura".to_string())
        })
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn move_sel(&mut self, d: i32) {
        self.arm_delete = false;
        self.msg = None;
        let n = self.rows.len();
        if n > 0 {
            self.sel = (self.sel as i32 + d).clamp(0, n as i32 - 1) as usize;
        }
    }

    pub fn begin_save_current(&mut self) {
        self.arm_delete = false;
        self.msg = None;
        let Some(layout) = self.active_layout.clone() else {
            self.msg = err("Abre un proyecto para guardar su layout actual como plantilla");
            return;
        };
        let cmds = BTreeMap::new();
        let bash_panes = bash_panes_of(&layout, &cmds);
        self.edit = Some(LayoutEditor {
            orig: None,
            name: String::new(),
            project: self.project.is_some(),
            layout,
            bash_panes,
            field: LayoutEField::Name,
        });
    }

    pub fn begin_edit(&mut self) {
        self.arm_delete = false;
        self.msg = None;
        if let Some(r) = self.rows.get(self.sel) {
            self.edit = Some(LayoutEditor {
                orig: Some((r.name.clone(), r.project, r.layout.clone(), r.cmds.clone())),
                name: r.name.clone(),
                project: r.project,
                layout: r.layout.clone(),
                bash_panes: bash_panes_of(&r.layout, &r.cmds),
                field: LayoutEField::Name,
            });
        }
    }

    pub fn cancel_edit(&mut self) {
        self.edit = None;
    }

    pub fn switch_field(&mut self, delta: i32) {
        let Some(e) = self.edit.as_mut() else {
            return;
        };
        let total = 1 + e.bash_panes.len();
        let cur = match e.field {
            LayoutEField::Name => 0,
            LayoutEField::Cmd(i) => (1 + i).min(total - 1),
        };
        let next = (cur as isize + delta as isize).rem_euclid(total as isize) as usize;
        e.field = if next == 0 {
            LayoutEField::Name
        } else {
            LayoutEField::Cmd(next - 1)
        };
    }

    pub fn insert(&mut self, s: &str) {
        let Some(e) = self.edit.as_mut() else {
            return;
        };
        let clean: String = s.chars().filter(|c| !c.is_control()).collect();
        match e.field {
            LayoutEField::Name => {
                for c in clean.chars() {
                    if e.name.chars().count() < MAX_NAME {
                        e.name.push(c);
                    }
                }
            }
            LayoutEField::Cmd(i) => {
                if let Some(p) = e.bash_panes.get_mut(i) {
                    for c in clean.chars() {
                        if p.cmd.chars().count() < MAX_CMD {
                            p.cmd.push(c);
                        }
                    }
                }
            }
        }
    }

    pub fn backspace(&mut self) {
        let Some(e) = self.edit.as_mut() else {
            return;
        };
        match e.field {
            LayoutEField::Name => {
                e.name.pop();
            }
            LayoutEField::Cmd(i) => {
                if let Some(p) = e.bash_panes.get_mut(i) {
                    p.cmd.pop();
                }
            }
        }
    }

    pub fn toggle_scope(&mut self) {
        let has = self.project.is_some();
        if let Some(e) = self.edit.as_mut() {
            if has {
                e.project = !e.project;
            } else {
                self.msg = err("Abre un proyecto para crear plantillas propias de él");
            }
        }
    }

    pub fn save(&mut self) -> bool {
        let (Some(e), Some(store)) = (self.edit.clone(), self.store.clone()) else {
            self.msg = err("No hay biblioteca de plantillas (sin carpeta de estado)");
            return false;
        };
        let cmds: BTreeMap<u32, String> = e
            .bash_panes
            .iter()
            .filter_map(|p| {
                let t = p.cmd.trim();
                (!t.is_empty()).then(|| (p.id, t.to_string()))
            })
            .collect();
        let scope = e.project.then(|| self.project.clone()).flatten();
        let r = match &e.orig {
            None => store.add_layout(&e.name, scope.as_deref(), e.layout.clone(), &cmds),
            Some((old_name, was_project, old_layout, old_cmds)) => {
                let new_name = e.name.trim();
                if !valid_name_str(new_name) {
                    Err(LibError::BadName)
                } else if let Err(le) = check_layout(&e.layout, &cmds) {
                    Err(le)
                } else if store.read_only() {
                    Err(LibError::ReadOnly)
                } else if *was_project == e.project && cmds == *old_cmds {
                    store.rename_layout(old_name, scope.as_deref(), new_name)
                } else {
                    let old_scope = was_project.then(|| self.project.clone()).flatten();
                    let target_changed = *was_project != e.project || new_name != old_name;
                    if target_changed && store.snapshot().has_layout(new_name, scope.as_deref()) {
                        Err(LibError::Duplicate)
                    } else {
                        let del = store.delete_layout(old_name, old_scope.as_deref());
                        match del.and_then(|()| {
                            store.add_layout(new_name, scope.as_deref(), e.layout.clone(), &cmds)
                        }) {
                            Ok(()) => Ok(()),
                            Err(le) => {
                                let _ = store.add_layout(
                                    old_name,
                                    old_scope.as_deref(),
                                    old_layout.clone(),
                                    old_cmds,
                                );
                                Err(le)
                            }
                        }
                    }
                }
            }
        };
        match r {
            Ok(()) => {
                self.edit = None;
                self.refresh();
                if let Some(i) = self
                    .rows
                    .iter()
                    .position(|r| r.name == e.name.trim() && r.project == e.project)
                {
                    self.sel = i;
                }
                self.msg = ok(format!("Plantilla de layout «{}» guardada", e.name.trim()));
                true
            }
            Err(le) => {
                self.msg = err(layout_lib_error_msg(&le));
                false
            }
        }
    }

    pub fn delete(&mut self) {
        let Some(r) = self.rows.get(self.sel).cloned() else {
            return;
        };
        if !self.arm_delete {
            self.arm_delete = true;
            self.msg = err(format!(
                "¿Borrar plantilla «{}»? Supr otra vez confirma; cualquier otra tecla cancela",
                r.name
            ));
            return;
        }
        self.arm_delete = false;
        let Some(store) = self.store.clone() else {
            return;
        };
        let scope = r.project.then(|| self.project.clone()).flatten();
        match store.delete_layout(&r.name, scope.as_deref()) {
            Ok(()) => {
                self.refresh();
                self.msg = ok(format!("Plantilla de layout «{}» borrada", r.name));
            }
            Err(le) => self.msg = err(layout_lib_error_msg(&le)),
        }
    }
}

// --- Vista ----------------------------------------------------------------------------------------------------

impl SettingsView {
    pub(super) fn layouts_enter(&mut self, from_bottom: bool) {
        self.keys.focus = false;
        self.tpl.focus = false;
        self.tasks.focus = false;
        self.layouts.focus = true;
        self.layouts.msg = None;
        if from_bottom {
            self.layouts.sel = self.layouts.len().saturating_sub(1);
        } else {
            self.layouts.sel = 0;
        }
        self.scroll.scroll_to_bottom();
    }

    pub(super) fn layouts_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let ks = &ev.keystroke;
        let md = &ks.modifiers;
        let plain = !md.control && !md.alt && !md.platform;
        let key = ks.key.as_str();
        if self.layouts.edit.is_some() {
            match key {
                "escape" if plain => self.layouts.cancel_edit(),
                "enter" if md.control && !md.alt => {
                    self.layouts.save();
                }
                "enter" if plain => {
                    self.layouts.save();
                }
                "tab" if plain => self.layouts.switch_field(if md.shift { -1 } else { 1 }),
                "down" if plain => self.layouts.switch_field(1),
                "up" if plain => self.layouts.switch_field(-1),
                "backspace" if plain => self.layouts.backspace(),
                "g" if md.control && !md.alt && !md.shift => self.layouts.toggle_scope(),
                "v" if md.control && !md.alt && !md.shift => {
                    if let Some(t) = cx.read_from_clipboard().and_then(|c| c.text()) {
                        let line = t.lines().next().unwrap_or("");
                        self.layouts.insert(line);
                    }
                }
                _ => match super::typed(ev) {
                    Some(s) => self.layouts.insert(&s),
                    None => return false,
                },
            }
            self.scroll.scroll_to_bottom();
            cx.notify();
            return true;
        }
        if key != "delete" {
            self.layouts.arm_delete = false;
        }
        match key {
            "escape" if plain => cx.emit(SettingsEvent::Close),
            "down" | "tab" if plain && !md.shift => self.layouts.move_sel(1),
            "up" if plain || (key == "tab" && md.shift) => {
                if self.layouts.sel == 0 {
                    self.layouts.focus = false;
                    self.layouts.msg = None;
                    self.tasks_enter(true);
                } else {
                    self.layouts.move_sel(-1);
                }
            }
            "tab" if plain && md.shift => self.layouts.move_sel(-1),
            "home" if plain => self.layouts.sel = 0,
            "end" if plain => self.layouts.sel = self.layouts.len().saturating_sub(1),
            "n" if plain => self.layouts.begin_save_current(),
            "enter" | "f2" if plain => {
                if self.layouts.len() == 0 {
                    self.layouts.begin_save_current();
                } else {
                    self.layouts.begin_edit();
                }
            }
            "delete" if plain => self.layouts.delete(),
            _ => return false,
        }
        self.scroll.scroll_to_bottom();
        cx.notify();
        true
    }

    fn click_layout_row(&mut self, i: usize, cx: &mut Context<Self>) {
        self.keys.focus = false;
        self.tpl.focus = false;
        self.tpl.edit = None;
        self.tasks.focus = false;
        self.tasks.edit = None;
        self.layouts.focus = true;
        self.layouts.edit = None;
        self.layouts.arm_delete = false;
        self.layouts.sel = i.min(self.layouts.len().saturating_sub(1));
        cx.notify();
    }

    fn click_layout_save_current(&mut self, cx: &mut Context<Self>) {
        self.layouts_enter(false);
        self.layouts.begin_save_current();
        self.scroll.scroll_to_bottom();
        cx.notify();
    }

    pub(super) fn layouts_children(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = cx.theme();
        let c = th::color;
        let m = &self.layouts;
        let width = t.widths.palette + t.widths.term_list;
        let can_save = m.active_layout.is_some();
        let can_apply = m.project.is_some();

        let save_btn = th::control_button("ajustes-layout-guardar-actual", t)
            .px(th::px(t.space.s3))
            .flex_none()
            .on_click(
                cx.listener(|this, _e: &ClickEvent, _w, cx| this.click_layout_save_current(cx)),
            )
            .child(th::text(div(), t.text.sm).child("Guardar layout actual"));

        let head = div()
            .w_full()
            .max_w(th::px(width))
            .mx_auto()
            .pb(th::px(t.space.s2))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(th::px(t.space.s3))
            .px(th::px(t.space.s1))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .flex_col()
                    .gap(th::px(t.space.s1))
                    .child(
                        th::text(div(), t.text.lg)
                            .text_color(c(t.fg.primary))
                            .child("Plantillas de layout"),
                    )
                    .child(
                        th::text(div(), t.text.sm)
                            .text_color(c(t.fg.muted))
                            .child("Divisiones, proporciones y comandos iniciales en paneles bash. Paleta: «Guardar layout…» / «Aplicar plantilla…». Intro edita · N guarda actual · Supr borra"),
                    ),
            )
            .when(can_save, |d| d.child(save_btn))
            .into_any_element();

        let mut out = vec![head];
        let rows: Vec<AnyElement> = if m.rows.is_empty() {
            vec![th::text(div(), t.text.md)
                .px(th::px(t.space.s4))
                .py(th::px(t.space.s3))
                .text_color(c(t.fg.muted))
                .child("Aún no hay plantillas de layout. Usa «Guardar layout actual» o la paleta.")
                .into_any_element()]
        } else {
            m.rows
                .iter()
                .enumerate()
                .map(|(i, r)| {
                    let on = m.focus && m.sel == i;
                    let apply_name = r.name.clone();
                    let apply_proj = r.project;
                    div()
                        .id(("ajustes-layout", i))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(th::px(t.space.s2))
                        .px(th::px(t.space.s4))
                        .py(th::px(t.space.s2))
                        .border_l(th::px(t.borders.marker))
                        .border_color(c(if on { t.accent.base } else { t.bg.surface }))
                        .cursor_pointer()
                        .when(i > 0, |d| {
                            d.border_t(th::px(t.borders.hairline))
                                .border_color(c(t.border.subtle))
                        })
                        .when(on, |d| d.bg(c(t.bg.raised)))
                        .when(!on, |d| d.hover(|s| s.bg(c(t.bg.raised))))
                        .on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| {
                            this.click_layout_row(i, cx)
                        }))
                        .child(
                            th::text(div(), t.text.md)
                                .flex_none()
                                .text_color(c(t.fg.primary))
                                .child(r.name.clone()),
                        )
                        .child(widgets::chip(
                            t,
                            if r.project { "Proyecto" } else { "Global" },
                            t.fg.secondary,
                        ))
                        .child(
                            th::text(div(), t.text.sm)
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_color(c(t.fg.muted))
                                .child(r.summary.clone()),
                        )
                        .when(can_apply, |d| {
                            d.child(
                                th::control_button(("ajustes-layout-aplicar", i), t)
                                    .px(th::px(t.space.s2))
                                    .flex_none()
                                    .on_click(cx.listener(move |_this, _e: &ClickEvent, _w, cx| {
                                        cx.stop_propagation();
                                        cx.emit(SettingsEvent::ApplyLayout {
                                            name: apply_name.clone(),
                                            project: apply_proj,
                                        });
                                    }))
                                    .child(th::text(div(), t.text.xs).child("Aplicar")),
                            )
                        })
                        .into_any_element()
                })
                .collect()
        };

        out.push(
            div()
                .w_full()
                .max_w(th::px(width))
                .mx_auto()
                .flex_none()
                .flex()
                .flex_col()
                .overflow_hidden()
                .rounded(th::px(t.radii.lg))
                .border(th::px(t.borders.hairline))
                .border_color(c(t.border.subtle))
                .bg(c(t.bg.surface))
                .children(rows)
                .into_any_element(),
        );

        if let Some(e) = &m.edit {
            out.push(self.layout_editor(e, width, cx));
        }

        let note = m.store_note();
        if m.msg.is_some() || note.is_some() {
            let (text, bad) = match (&m.msg, &note) {
                (Some(x), _) => (x.text.clone(), x.error),
                (None, Some(n)) => (n.clone(), true),
                _ => unreachable!(),
            };
            let fg = if bad { t.status.error } else { t.status.ok };
            out.push(
                th::text(div(), t.text.md)
                    .id("ajustes-layouts-mensaje")
                    .w_full()
                    .max_w(th::px(width))
                    .mx_auto()
                    .mt(th::px(t.space.s2))
                    .px(th::px(t.space.s3))
                    .py(th::px(t.space.s2))
                    .rounded(th::px(t.radii.md))
                    .border(th::px(t.borders.hairline))
                    .border_color(c(fg.fg))
                    .bg(c(fg.tint))
                    .text_color(c(fg.fg))
                    .child(text)
                    .into_any_element(),
            );
        }

        out.push(div().h(th::px(t.space.s5)).into_any_element());
        out
    }

    fn layout_editor(&self, e: &LayoutEditor, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let c = th::color;
        let caret = || {
            div()
                .flex_none()
                .w(th::px(t.borders.marker))
                .h(th::px(t.text.base.size))
                .bg(c(t.accent.text))
        };
        let field_box =
            |id: (&'static str, usize), val: String, placeholder: &'static str, on: bool| {
                let empty = val.is_empty();
                th::text(div(), t.text.base)
                    .id(id)
                    .flex()
                    .flex_row()
                    .items_center()
                    .w_full()
                    .h(th::px(t.heights.button))
                    .px(th::px(t.space.s2))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .rounded(th::px(t.radii.sm))
                    .bg(c(t.bg.base))
                    .border(th::px(if on {
                        t.borders.marker
                    } else {
                        t.borders.hairline
                    }))
                    .border_color(c(if on { t.accent.base } else { t.control.border }))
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
                    .when(on, |d| d.child(caret()))
            };

        let name_on = e.field == LayoutEField::Name;
        let scope_label = if e.project {
            "Ámbito: este proyecto"
        } else {
            "Ámbito: global"
        };
        let mut box_ed = div()
            .id("ajustes-layout-editor")
            .w_full()
            .max_w(th::px(width))
            .mx_auto()
            .mt(th::px(t.space.s3))
            .flex()
            .flex_col()
            .gap(th::px(t.space.s2))
            .p(th::px(t.space.s3))
            .rounded(th::px(t.radii.lg))
            .border(th::px(t.borders.marker))
            .border_color(c(t.accent.base))
            .bg(c(t.bg.surface))
            .child(
                th::text(div(), t.text.md)
                    .text_color(c(t.fg.primary))
                    .child(if e.orig.is_some() {
                        "Editar plantilla de layout"
                    } else {
                        "Guardar layout actual como plantilla"
                    }),
            )
            .child(
                th::text(div(), t.text.sm)
                    .text_color(c(t.fg.secondary))
                    .child("Nombre"),
            )
            .child(
                field_box(
                    ("ajustes-layout-campo", 0),
                    e.name.clone(),
                    "p. ej. Dev 2x1",
                    name_on,
                )
                .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                    if let Some(ed) = this.layouts.edit.as_mut() {
                        ed.field = LayoutEField::Name;
                    }
                    cx.notify();
                })),
            );

        if !e.bash_panes.is_empty() {
            box_ed = box_ed.child(
                th::text(div(), t.text.sm)
                    .text_color(c(t.fg.secondary))
                    .child("Comandos iniciales en paneles bash (opcional)"),
            );
            for (i, bp) in e.bash_panes.iter().enumerate() {
                let on = e.field == LayoutEField::Cmd(i);
                box_ed = box_ed.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(th::px(t.space.s1))
                        .child(
                            th::text(div(), t.text.xs)
                                .text_color(c(t.fg.muted))
                                .child(bp.label.clone()),
                        )
                        .child(
                            field_box(
                                ("ajustes-layout-campo", i + 1),
                                bp.cmd.clone(),
                                "p. ej. pnpm dev",
                                on,
                            )
                            .on_click(cx.listener(
                                move |this, _e: &ClickEvent, _w, cx| {
                                    if let Some(ed) = this.layouts.edit.as_mut() {
                                        ed.field = LayoutEField::Cmd(i);
                                    }
                                    cx.notify();
                                },
                            )),
                        ),
                );
            }
        }

        box_ed
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(th::px(t.space.s3))
                    .child(
                        th::control_button("ajustes-layout-ambito", t)
                            .px(th::px(t.space.s3))
                            .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                                this.layouts.toggle_scope();
                                cx.notify();
                            }))
                            .child(th::text(div(), t.text.sm).child(scope_label)),
                    )
                    .child(
                        th::text(div(), t.text.xs)
                            .text_color(c(t.fg.muted))
                            .child("Tab/↑↓ campo · Ctrl+G ámbito · Intro guarda · Esc descarta"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(th::px(t.space.s2))
                            .child(
                                th::control_button("ajustes-layout-cancelar", t)
                                    .px(th::px(t.space.s3))
                                    .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                                        this.layouts.cancel_edit();
                                        cx.notify();
                                    }))
                                    .child(th::text(div(), t.text.sm).child("Cancelar")),
                            )
                            .child(
                                th::control_button("ajustes-layout-guardar", t)
                                    .px(th::px(t.space.s3))
                                    .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                                        this.layouts.save();
                                        cx.notify();
                                    }))
                                    .child(th::text(div(), t.text.sm).child("Guardar")),
                            ),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::LayoutTplModel;
    use agm_core::layout::{Axis, Layout};
    use agm_core::library::LibraryStore;
    use agm_core::state::{LayoutState, PaneState};
    use std::sync::Arc;

    fn tmp(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!(
            "agm-layout163-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn sample_layout() -> LayoutState {
        let mut l = Layout::new();
        l.split(Axis::Horizontal);
        l.split(Axis::Vertical);
        l.export(vec![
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
        ])
    }

    #[test]
    fn guardar_editar_borrar_y_persistir_plantilla_layout() {
        let d = tmp("crud");
        let store = Arc::new(LibraryStore::open(&d));
        let mut m = LayoutTplModel::new(
            Some(store.clone()),
            Some("/home/u/app".into()),
            Some(sample_layout()),
        );
        m.begin_save_current();
        m.insert("Dev 2x1");
        m.switch_field(1);
        m.insert("pnpm dev");
        assert!(m.save());
        assert_eq!(m.rows.len(), 1);
        assert_eq!(m.rows[0].name, "Dev 2x1");
        assert!(m.rows[0].project);
        assert_eq!(m.rows[0].cmds.get(&0).map(String::as_str), Some("pnpm dev"));

        // Editar nombre, ámbito y comando del segundo bash
        m.begin_edit();
        m.switch_field(2);
        m.insert("cargo test");
        m.toggle_scope();
        assert!(m.save());
        assert!(!m.rows[0].project);
        assert_eq!(
            m.rows[0].cmds.get(&2).map(String::as_str),
            Some("cargo test")
        );

        store.flush();
        let reloaded = LayoutTplModel::new(
            Some(Arc::new(LibraryStore::open(&d))),
            Some("/home/u/app".into()),
            None,
        );
        assert_eq!(reloaded.rows, m.rows);

        // Doble Supr para borrar
        m.delete();
        assert_eq!(m.rows.len(), 1);
        assert!(m.msg.as_ref().unwrap().error);
        m.delete();
        assert!(m.rows.is_empty());

        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn duplicado_conserva_original_y_edicion() {
        let d = tmp("dup");
        let store = Arc::new(LibraryStore::open(&d));
        let mut m = LayoutTplModel::new(
            Some(store),
            Some("/home/u/app".into()),
            Some(sample_layout()),
        );
        m.begin_save_current();
        m.insert("A");
        assert!(m.save());
        m.begin_save_current();
        m.insert("A");
        assert!(!m.save());
        assert!(m.msg.as_ref().unwrap().text.contains("Ya existe"));
        assert_eq!(m.edit.as_ref().unwrap().name, "A");
        let _ = std::fs::remove_dir_all(d);
    }
}
