//! Sección «Plantillas de prompt» de Ajustes (story 156, FR-106; S331, S332; architecture §18).
//!
//! - [`TplModel`] es puro y está probado: lista (globales + las del proyecto activo), editor de nombre/texto/ámbito,
//!   borrado con doble pulsación y los mensajes de error de `LibError` (duplicado, tope, solo lectura…). Opera sobre el
//!   `LibraryStore` (hilo escritor, `library.json`); no toca gpui.
//! - La vista (`impl SettingsView`) pinta la lista y el editor y traduce teclas/clics. Sin temporizadores.
use super::widgets;
use super::SettingsView;
use crate::theme::{self as th, ActiveTheme};
use agm_core::library::{Library, LibraryStore};
use agm_core::promptins::lib_error_msg;
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::sync::Arc;

/// Una fila de la lista.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub text: String,
    /// `true` = solo de este proyecto; `false` = global.
    pub project: bool,
}

/// Campo del editor con el foco.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EField {
    Name,
    Text,
}

/// Edición en curso: la plantilla original (`None` = nueva) y los campos.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Editor {
    pub orig: Option<(String, bool)>,
    pub name: String,
    pub text: String,
    pub project: bool,
    pub field: EField,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Msg {
    pub text: String,
    pub error: bool,
}

#[derive(Default)]
pub struct TplModel {
    pub rows: Vec<Row>,
    pub sel: usize,
    pub focus: bool,
    pub edit: Option<Editor>,
    pub msg: Option<Msg>,
    /// Borrado armado: la siguiente pulsación de Supr lo confirma.
    pub arm_delete: bool,
    pub store: Option<Arc<LibraryStore>>,
    /// Ruta del proyecto activo de Ajustes (ámbito de las plantillas «de proyecto»); `None` = sin proyecto.
    pub project: Option<String>,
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

/// Filas de `lib` aplicables al proyecto `project`: las globales y las de ese proyecto (orden de `prompts_for`).
pub fn rows_of(lib: &Library, project: Option<&str>) -> Vec<Row> {
    lib.prompts_for(project)
        .into_iter()
        .map(|p| Row {
            name: p.name.clone(),
            text: p.text.clone(),
            project: p.project.is_some(),
        })
        .collect()
}

impl TplModel {
    #[cfg(test)]
    pub fn new(store: Option<Arc<LibraryStore>>, project: Option<String>) -> Self {
        let mut m = TplModel {
            store,
            project,
            ..Default::default()
        };
        m.refresh();
        m
    }

    /// Cambia el almacén/proyecto (al abrir Ajustes) conservando el foco.
    pub fn set_source(&mut self, store: Option<Arc<LibraryStore>>, project: Option<String>) {
        self.store = store;
        self.project = project;
        self.edit = None;
        self.arm_delete = false;
        self.refresh();
    }

    /// Relee la lista del almacén y avisa si es de solo lectura o se recuperó de un archivo corrupto.
    pub fn refresh(&mut self) {
        self.rows = match &self.store {
            Some(s) => rows_of(&s.snapshot(), self.project.as_deref()),
            None => vec![],
        };
        self.sel = self.sel.min(self.rows.len().saturating_sub(1));
    }

    /// Aviso persistente del almacén (versión mayor ⇒ solo lectura; archivo corrupto ⇒ `.bad`).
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

    pub fn begin_new(&mut self) {
        self.arm_delete = false;
        self.msg = None;
        self.edit = Some(Editor {
            orig: None,
            name: String::new(),
            text: String::new(),
            project: false,
            field: EField::Name,
        });
    }

    pub fn begin_edit(&mut self) {
        self.arm_delete = false;
        self.msg = None;
        if let Some(r) = self.rows.get(self.sel) {
            self.edit = Some(Editor {
                orig: Some((r.name.clone(), r.project)),
                name: r.name.clone(),
                text: r.text.clone(),
                project: r.project,
                field: EField::Name,
            });
        }
    }

    pub fn cancel_edit(&mut self) {
        self.edit = None;
    }

    pub fn insert(&mut self, s: &str) {
        let Some(e) = self.edit.as_mut() else { return };
        match e.field {
            EField::Name => e.name.extend(s.chars().filter(|c| !c.is_control())),
            EField::Text => e.text.extend(
                s.chars()
                    .filter(|c| !c.is_control() || matches!(c, '\n' | '\t')),
            ),
        }
    }

    /// Intro: en el texto es un salto de línea; en el nombre pasa al texto.
    pub fn newline(&mut self) {
        let Some(e) = self.edit.as_mut() else { return };
        match e.field {
            EField::Text => e.text.push('\n'),
            EField::Name => e.field = EField::Text,
        }
    }

    pub fn backspace(&mut self) {
        let Some(e) = self.edit.as_mut() else { return };
        match e.field {
            EField::Name => e.name.pop(),
            EField::Text => e.text.pop(),
        };
    }

    pub fn switch_field(&mut self) {
        if let Some(e) = self.edit.as_mut() {
            e.field = match e.field {
                EField::Name => EField::Text,
                EField::Text => EField::Name,
            };
        }
    }

    /// Alterna global/proyecto (solo con un proyecto activo).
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

    /// Guarda el editor. `Err` ya queda en `msg` (el editor sigue abierto con lo tecleado).
    pub fn save(&mut self) -> bool {
        let (Some(e), Some(store)) = (self.edit.clone(), self.store.clone()) else {
            self.msg = err("No hay biblioteca de plantillas (sin carpeta de estado)");
            return false;
        };
        let scope = e.project.then(|| self.project.clone()).flatten();
        let r = match &e.orig {
            None => store.add_prompt(&e.name, &e.text, scope.as_deref()),
            Some((old, was_project)) => {
                if *was_project == e.project {
                    store.edit_prompt(old, scope.as_deref(), &e.name, &e.text)
                } else {
                    // cambia de ámbito: alta en el nuevo (puede fallar por duplicado) y baja del antiguo
                    let old_scope = was_project.then(|| self.project.clone()).flatten();
                    store
                        .add_prompt(&e.name, &e.text, scope.as_deref())
                        .and_then(|_| store.delete_prompt(old, old_scope.as_deref()))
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
                self.msg = ok(format!("Plantilla «{}» guardada", e.name.trim()));
                true
            }
            Err(le) => {
                self.msg = err(lib_error_msg(&le));
                false
            }
        }
    }

    /// Supr: la primera pulsación arma el borrado; la segunda borra.
    pub fn delete(&mut self) {
        let Some(r) = self.rows.get(self.sel).cloned() else {
            return;
        };
        if !self.arm_delete {
            self.arm_delete = true;
            self.msg = err(format!(
                "¿Borrar «{}»? Supr otra vez confirma; cualquier otra tecla cancela",
                r.name
            ));
            return;
        }
        self.arm_delete = false;
        let Some(store) = self.store.clone() else {
            return;
        };
        let scope = r.project.then(|| self.project.clone()).flatten();
        match store.delete_prompt(&r.name, scope.as_deref()) {
            Ok(()) => {
                self.refresh();
                self.msg = ok(format!("Plantilla «{}» borrada", r.name));
            }
            Err(le) => self.msg = err(lib_error_msg(&le)),
        }
    }
}

// --- Vista ----------------------------------------------------------------------------------------------------

fn first_line(s: &str) -> String {
    let l = s.lines().next().unwrap_or("");
    if l.chars().count() > 70 {
        format!("{}…", l.chars().take(70).collect::<String>())
    } else {
        l.to_string()
    }
}

impl SettingsView {
    /// Fija el almacén y el proyecto activo (al abrir Ajustes).
    pub fn set_library(
        &mut self,
        store: Option<Arc<LibraryStore>>,
        project: Option<String>,
        active_layout: Option<agm_core::state::LayoutState>,
        cx: &mut Context<Self>,
    ) {
        self.tpl.set_source(store.clone(), project.clone());
        self.layouts.set_source(store, project, active_layout);
        cx.notify();
    }

    pub(super) fn tpl_enter(&mut self) {
        self.keys.focus = false;
        self.tasks.focus = false;
        self.layouts.focus = false;
        self.tpl.focus = true;
        self.tpl.msg = None;
        self.scroll.scroll_to_bottom();
    }

    /// Teclado con el foco en las plantillas. `true` = consumida.
    pub(super) fn tpl_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let ks = &ev.keystroke;
        let md = &ks.modifiers;
        let plain = !md.control && !md.alt && !md.platform;
        let key = ks.key.as_str();
        if self.tpl.edit.is_some() {
            match key {
                "escape" if plain => self.tpl.cancel_edit(),
                "enter" if md.control && !md.alt => {
                    self.tpl.save();
                }
                "enter" if plain => self.tpl.newline(),
                "tab" if plain => self.tpl.switch_field(),
                "backspace" if plain => self.tpl.backspace(),
                "g" if md.control && !md.alt && !md.shift => self.tpl.toggle_scope(),
                _ => match super::typed(ev) {
                    Some(s) => self.tpl.insert(&s),
                    None => return false,
                },
            }
            self.scroll.scroll_to_bottom();
            cx.notify();
            return true;
        }
        if key != "delete" {
            self.tpl.arm_delete = false;
        }
        match key {
            "escape" if plain => cx.emit(super::SettingsEvent::Close),
            "down" | "tab" if plain && !md.shift && self.tpl.sel + 1 >= self.tpl.len() => {
                self.tpl.focus = false;
                self.tpl.msg = None;
                self.tasks_enter(false);
                cx.notify();
                return true;
            }
            "down" | "tab" if plain && !md.shift => self.tpl.move_sel(1),
            "up" if plain || (key == "tab" && md.shift) => {
                if self.tpl.sel == 0 {
                    // de vuelta a la lista de atajos: última fila
                    self.tpl.focus = false;
                    self.keys.focus = true;
                    self.keys.sel = self.keys.len() - 1;
                    self.keys.msg = None;
                    self.scroll_to_key();
                } else {
                    self.tpl.move_sel(-1);
                }
            }
            "tab" if plain && md.shift => self.tpl.move_sel(-1),
            "home" if plain => self.tpl.sel = 0,
            "end" if plain => self.tpl.sel = self.tpl.len().saturating_sub(1),
            "n" if plain => self.tpl.begin_new(),
            "enter" | "f2" if plain => {
                if self.tpl.len() == 0 {
                    self.tpl.begin_new();
                } else {
                    self.tpl.begin_edit();
                }
            }
            "delete" if plain => self.tpl.delete(),
            _ => return false,
        }
        self.scroll.scroll_to_bottom();
        cx.notify();
        true
    }

    fn click_tpl_row(&mut self, i: usize, cx: &mut Context<Self>) {
        self.keys.focus = false;
        self.tasks.focus = false;
        self.tasks.edit = None;
        self.layouts.focus = false;
        self.layouts.edit = None;
        self.tpl.focus = true;
        self.tpl.edit = None;
        self.tpl.arm_delete = false;
        self.tpl.sel = i.min(self.tpl.len().saturating_sub(1));
        cx.notify();
    }

    fn click_tpl_new(&mut self, cx: &mut Context<Self>) {
        self.tpl_enter();
        self.tpl.begin_new();
        cx.notify();
    }

    pub(super) fn tpl_children(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = cx.theme();
        let c = th::color;
        let m = &self.tpl;
        let width = t.widths.palette + t.widths.term_list;
        let new_btn = th::control_button("ajustes-plantilla-nueva", t)
            .px(th::px(t.space.s3))
            .flex_none()
            .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| this.click_tpl_new(cx)))
            .child(th::text(div(), t.text.sm).child("Nueva plantilla"));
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
                            .child("Plantillas de prompt"),
                    )
                    .child(
                        th::text(div(), t.text.sm)
                            .text_color(c(t.fg.muted))
                            .child("Variables: {archivo} {seleccion} {proyecto} · {{ y }} son llaves literales. Ctrl+Shift+I las inserta en el terminal sin Intro. Intro edita · N nueva · Supr borra"),
                    ),
            )
            .child(new_btn)
            .into_any_element();
        let mut out = vec![head];

        let rows: Vec<AnyElement> = if m.rows.is_empty() {
            vec![th::text(div(), t.text.md)
                .px(th::px(t.space.s4))
                .py(th::px(t.space.s3))
                .text_color(c(t.fg.muted))
                .child("Aún no hay plantillas. «Nueva plantilla» crea la primera.")
                .into_any_element()]
        } else {
            m.rows
                .iter()
                .enumerate()
                .map(|(i, r)| {
                    let on = m.focus && m.sel == i;
                    div()
                        .id(("ajustes-plantilla", i))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(th::px(t.space.s3))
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
                            this.click_tpl_row(i, cx)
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
                                .font_family(crate::fonts::terminal_family())
                                .text_color(c(t.fg.muted))
                                .child(first_line(&r.text)),
                        )
                        .into_any_element()
                })
                .collect()
        };
        out.push(
            div()
                .w_full()
                .max_w(th::px(width))
                .mx_auto()
                .flex_none() // sin esto el contenedor con scroll (flex_col) lo encoge a 0 por overflow_hidden (QA 156)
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
            out.push(self.tpl_editor(e, width, cx));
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
                    .id("ajustes-plantillas-mensaje")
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

    fn tpl_editor(&self, e: &Editor, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let c = th::color;
        let caret = || {
            div()
                .flex_none()
                .w(th::px(t.borders.marker))
                .h(th::px(t.text.base.size))
                .bg(c(t.accent.text))
        };
        let boxed = |on: bool| {
            th::text(div(), t.text.base)
                .flex()
                .flex_col()
                .w_full()
                .px(th::px(t.space.s2))
                .py(th::px(t.space.s1))
                .overflow_hidden()
                .rounded(th::px(t.radii.sm))
                .bg(c(t.bg.base))
                .border(th::px(if on {
                    t.borders.marker
                } else {
                    t.borders.hairline
                }))
                .border_color(c(if on { t.accent.base } else { t.control.border }))
                .font_family(crate::fonts::terminal_family())
                .text_color(c(t.fg.primary))
        };
        let name_on = e.field == EField::Name;
        let text_on = e.field == EField::Text;
        let name_box = boxed(name_on)
            .id("ajustes-plantilla-nombre")
            .h(th::px(t.heights.button))
            .justify_center()
            .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                if let Some(e) = this.tpl.edit.as_mut() {
                    e.field = EField::Name;
                }
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .whitespace_nowrap()
                    .child(e.name.clone())
                    .when(name_on, |d| d.child(caret())),
            );
        let lines: Vec<String> = e
            .text
            .split('\n')
            .map(|l| l.replace('\t', "    "))
            .collect();
        let last = lines.len() - 1;
        let text_box = boxed(text_on)
            .id("ajustes-plantilla-texto")
            .min_h(th::px(t.heights.button * 3.0))
            .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                if let Some(e) = this.tpl.edit.as_mut() {
                    e.field = EField::Text;
                }
                cx.notify();
            }))
            .children(lines.into_iter().enumerate().map(|(i, l)| {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .min_h(th::px(t.text.base.size + 2.0))
                    .child(l)
                    .when(text_on && i == last, |d| d.child(caret()))
            }));
        let scope_label = if e.project {
            "Ámbito: este proyecto"
        } else {
            "Ámbito: global"
        };
        let scope = th::control_button("ajustes-plantilla-ambito", t)
            .px(th::px(t.space.s3))
            .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                this.tpl.toggle_scope();
                cx.notify();
            }))
            .child(th::text(div(), t.text.sm).child(scope_label));
        let save = th::control_button("ajustes-plantilla-guardar", t)
            .px(th::px(t.space.s3))
            .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                this.tpl.save();
                cx.notify();
            }))
            .child(th::text(div(), t.text.sm).child("Guardar"));
        let cancel = th::control_button("ajustes-plantilla-cancelar", t)
            .px(th::px(t.space.s3))
            .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                this.tpl.cancel_edit();
                cx.notify();
            }))
            .child(th::text(div(), t.text.sm).child("Cancelar"));
        div()
            .id("ajustes-plantilla-editor")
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
                        "Editar plantilla"
                    } else {
                        "Nueva plantilla"
                    }),
            )
            .child(
                th::text(div(), t.text.sm)
                    .text_color(c(t.fg.secondary))
                    .child("Nombre"),
            )
            .child(name_box)
            .child(
                th::text(div(), t.text.sm)
                    .text_color(c(t.fg.secondary))
                    .child("Texto (máx. 8 KiB, varias líneas)"),
            )
            .child(text_box)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(th::px(t.space.s3))
                    .child(scope)
                    .child(
                        th::text(div(), t.text.xs)
                            .text_color(c(t.fg.muted))
                            .child("Tab cambia de campo · Intro en el texto = salto de línea · Ctrl+Intro guarda · Ctrl+G ámbito · Esc descarta"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(th::px(t.space.s2))
                            .child(cancel)
                            .child(save),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::TplModel;
    use agm_core::library::LibraryStore;
    use std::sync::Arc;

    fn tmp(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!(
            "agm-tpl156-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn model(tag: &str, project: Option<&str>) -> (TplModel, std::path::PathBuf) {
        let d = tmp(tag);
        let s = Arc::new(LibraryStore::open(&d));
        (TplModel::new(Some(s), project.map(Into::into)), d)
    }

    fn type_in(m: &mut TplModel, name: &str, text: &str) {
        m.begin_new();
        m.insert(name);
        m.newline();
        m.insert(text);
    }

    #[test]
    fn crear_editar_borrar_y_persistir() {
        let (mut m, d) = model("crud", None);
        type_in(&mut m, "Revisar", "Revisa {archivo}");
        assert!(m.save());
        assert_eq!(m.rows.len(), 1);
        assert_eq!(m.rows[0].text, "Revisa {archivo}");
        m.begin_edit();
        m.edit.as_mut().unwrap().text.push_str("\ncon calma");
        assert!(m.save());
        assert_eq!(m.rows[0].text, "Revisa {archivo}\ncon calma");
        m.store.as_ref().unwrap().flush();
        // persiste tras reabrir
        let again = TplModel::new(Some(Arc::new(LibraryStore::open(&d))), None);
        assert_eq!(again.rows, m.rows);
        // borrar necesita dos pulsaciones
        m.delete();
        assert_eq!(m.rows.len(), 1);
        assert!(m.msg.as_ref().unwrap().error);
        m.delete();
        assert!(m.rows.is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn duplicado_muestra_el_motivo_y_conserva_lo_tecleado() {
        let (mut m, d) = model("dup", None);
        type_in(&mut m, "A", "x");
        assert!(m.save());
        type_in(&mut m, "A", "y");
        assert!(!m.save());
        assert!(m.msg.as_ref().unwrap().text.contains("Ya existe"));
        assert_eq!(m.edit.as_ref().unwrap().text, "y");
        // renombrar a un nombre usado también se rechaza
        m.cancel_edit();
        type_in(&mut m, "B", "z");
        assert!(m.save());
        m.begin_edit();
        m.edit.as_mut().unwrap().name = "A".into();
        assert!(!m.save());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn ambitos_global_y_de_proyecto() {
        let (mut m, d) = model("ambito", Some("/home/u/p"));
        type_in(&mut m, "G", "global");
        assert!(m.save());
        type_in(&mut m, "G", "del proyecto");
        m.toggle_scope();
        // mismo nombre en otro ámbito: permitido
        assert!(m.save());
        assert_eq!(m.rows.len(), 2);
        assert_eq!(m.rows.iter().filter(|r| r.project).count(), 1);
        // otro proyecto solo ve la global
        let s = m.store.clone();
        let otro = TplModel::new(s, Some("/home/u/otro".into()));
        assert_eq!(otro.rows.len(), 1);
        assert!(!otro.rows[0].project);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn sin_proyecto_no_se_puede_elegir_ambito_de_proyecto() {
        let (mut m, d) = model("sinproy", None);
        m.begin_new();
        m.toggle_scope();
        assert!(!m.edit.as_ref().unwrap().project);
        assert!(m.msg.as_ref().unwrap().error);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn tope_de_plantillas_avisa() {
        let (mut m, d) = model("tope", None);
        for i in 0..500 {
            m.store
                .as_ref()
                .unwrap()
                .add_prompt(&format!("p{i}"), "t", None)
                .unwrap();
        }
        type_in(&mut m, "una-mas", "t");
        assert!(!m.save());
        assert!(m.msg.as_ref().unwrap().text.contains("tope"));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn nombre_y_texto_invalidos_se_rechazan_con_motivo() {
        let (mut m, d) = model("inval", None);
        type_in(&mut m, "   ", "x");
        assert!(!m.save());
        assert!(m.msg.as_ref().unwrap().text.contains("Nombre"));
        m.cancel_edit();
        type_in(&mut m, "ok", &"x".repeat(9000));
        assert!(!m.save());
        assert!(m.msg.as_ref().unwrap().text.contains("Texto"));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn el_editor_filtra_controles_y_navega_entre_campos() {
        let (mut m, d) = model("ed", None);
        m.begin_new();
        m.insert("a\x1bb\nc");
        assert_eq!(m.edit.as_ref().unwrap().name, "abc");
        m.switch_field();
        m.insert("l1\x1b");
        m.newline();
        m.insert("l2\ttab");
        assert_eq!(m.edit.as_ref().unwrap().text, "l1\nl2\ttab");
        m.backspace();
        assert_eq!(m.edit.as_ref().unwrap().text, "l1\nl2\tta");
        let _ = std::fs::remove_dir_all(d);
    }
}
