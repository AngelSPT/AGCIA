//! Sección «Tareas» de Ajustes (story 162, FR-110, S335; architecture §18.2).
//!
//! - [`TasksModel`] es puro y está probado sin GPUI: lista las tareas de `.agcia/tasks.toml`, muestra avisos de
//!   sintaxis/entradas/atajos rechazados, permite crear/editar/borrar/grabar atajo y añadir sugerencias detectadas
//!   (`package.json`, `Makefile`, `Cargo.toml`) **sin ejecutarlas**.
//! - Al guardar, serializa el TOML validado y emite [`SettingsEvent::SaveTasks`] para escritura atómica en disco.
use super::keys_tab::Pressed;
use super::widgets;
use super::{SettingsEvent, SettingsView};
use crate::theme::{self as th, ActiveTheme};
use agm_core::shortcuts::{self, KeyChord, Reject};
use agm_core::tasks::{
    valid_command, valid_dir, valid_name, Issue, Origin, Parsed, Suggestion, Task, MAX_FILE,
    MAX_TASKS,
};
use gpui::prelude::FluentBuilder;
use gpui::*;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskEField {
    Name,
    Command,
    Dir,
    Key,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskEditor {
    pub orig_name: Option<String>,
    pub name: String,
    pub command: String,
    pub dir: String,
    pub key: String,
    pub field: TaskEField,
    pub recording: bool,
}

#[derive(Default)]
pub struct TasksModel {
    pub project: Option<String>,
    pub tasks: Vec<Task>,
    pub issues: Vec<Issue>,
    pub warning: Option<String>,
    pub exists: bool,
    pub sha256: Option<String>,
    pub trust_note: Option<String>,
    pub suggestions: Vec<Suggestion>,
    pub suggestions_loading: bool,
    pub focus: bool,
    pub sel: usize,
    pub edit: Option<TaskEditor>,
    pub arm_delete: bool,
    pub msg: Option<Msg>,
    pub saving: bool,
}

fn toml_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Serializa una lista de tareas a TOML (`[[task]]`). Lista vacía = archivo vacío.
pub fn serialize_tasks(tasks: &[Task]) -> Result<Vec<u8>, String> {
    if tasks.is_empty() {
        return Ok(Vec::new());
    }
    let mut s = String::new();
    for (i, t) in tasks.iter().enumerate() {
        if i > 0 {
            s.push('\n');
        }
        s.push_str("[[task]]\n");
        s.push_str("name = ");
        s.push_str(&toml_str(&t.name));
        s.push('\n');
        s.push_str("command = ");
        s.push_str(&toml_str(&t.command));
        s.push('\n');
        if let Some(d) = &t.dir {
            s.push_str("dir = ");
            s.push_str(&toml_str(d));
            s.push('\n');
        }
        if let Some(k) = &t.key {
            s.push_str("key = ");
            s.push_str(&toml_str(&k.to_config()));
            s.push('\n');
        }
    }
    let bytes = s.into_bytes();
    if bytes.len() > MAX_FILE {
        return Err(format!(
            "tasks.toml supera el tope de {} KiB",
            MAX_FILE / 1024
        ));
    }
    Ok(bytes)
}

fn extra_taken_from_active() -> Vec<KeyChord> {
    shortcuts::active()
        .overrides()
        .map(|(_, c)| c.clone())
        .collect()
}

fn origin_label(o: Origin) -> &'static str {
    match o {
        Origin::PackageJson => "package.json",
        Origin::Makefile => "Makefile",
        Origin::Cargo => "Cargo.toml",
    }
}

impl TasksModel {
    pub fn set_project_state(
        &mut self,
        project: Option<String>,
        exists: bool,
        parsed: Parsed,
        trust_note: Option<String>,
    ) {
        self.project = project;
        self.exists = exists;
        self.sha256 = exists.then_some(parsed.sha256);
        self.tasks = parsed.tasks;
        self.issues = parsed.issues;
        self.warning = parsed.warning;
        self.trust_note = trust_note;
        self.edit = None;
        self.arm_delete = false;
        self.saving = false;
        self.sel = self.sel.min(self.tasks.len().saturating_sub(1));
    }

    pub fn update_parsed(&mut self, exists: bool, parsed: Parsed, saved_notice: Option<String>) {
        self.exists = exists;
        self.sha256 = exists.then_some(parsed.sha256);
        self.tasks = parsed.tasks;
        self.issues = parsed.issues;
        self.warning = parsed.warning;
        self.saving = false;
        self.sel = self.sel.min(self.tasks.len().saturating_sub(1));
        if let Some(m) = saved_notice {
            self.msg = ok(m);
        }
    }

    pub fn set_suggestions(&mut self, list: Vec<Suggestion>) {
        self.suggestions_loading = false;
        self.suggestions = list;
    }

    pub fn is_recording(&self) -> bool {
        self.edit.as_ref().is_some_and(|e| e.recording)
    }

    pub fn len(&self) -> usize {
        self.tasks.len()
    }

    pub fn move_sel(&mut self, d: i32) {
        self.arm_delete = false;
        self.msg = None;
        let n = self.tasks.len();
        if n > 0 {
            self.sel = (self.sel as i32 + d).clamp(0, n as i32 - 1) as usize;
        }
    }

    fn check_editable(&mut self) -> bool {
        if self.project.is_none() {
            self.msg = err("Abre un proyecto para configurar sus tareas");
            return false;
        }
        if self.warning.is_some() {
            self.msg =
                err("Corrige la sintaxis de .agcia/tasks.toml antes de editar desde Ajustes");
            return false;
        }
        if self.saving {
            self.msg = err("Guardado en curso…");
            return false;
        }
        true
    }

    pub fn begin_new(&mut self) {
        self.arm_delete = false;
        self.msg = None;
        if !self.check_editable() {
            return;
        }
        if self.tasks.len() >= MAX_TASKS {
            self.msg = err(format!("Se alcanzó el tope de {MAX_TASKS} tareas"));
            return;
        }
        self.edit = Some(TaskEditor {
            orig_name: None,
            name: String::new(),
            command: String::new(),
            dir: String::new(),
            key: String::new(),
            field: TaskEField::Name,
            recording: false,
        });
    }

    pub fn begin_edit(&mut self) {
        self.arm_delete = false;
        self.msg = None;
        if !self.check_editable() {
            return;
        }
        if let Some(t) = self.tasks.get(self.sel) {
            self.edit = Some(TaskEditor {
                orig_name: Some(t.name.clone()),
                name: t.name.clone(),
                command: t.command.clone(),
                dir: t.dir.clone().unwrap_or_default(),
                key: t.key.as_ref().map(KeyChord::display).unwrap_or_default(),
                field: TaskEField::Name,
                recording: false,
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
        e.recording = false;
        let order = [
            TaskEField::Name,
            TaskEField::Command,
            TaskEField::Dir,
            TaskEField::Key,
        ];
        let pos = order.iter().position(|f| *f == e.field).unwrap_or(0) as i32;
        let next = (pos + delta).rem_euclid(order.len() as i32) as usize;
        e.field = order[next];
    }

    pub fn insert(&mut self, s: &str) {
        let Some(e) = self.edit.as_mut() else {
            return;
        };
        if e.recording {
            return;
        }
        let clean: String = s.chars().filter(|c| !c.is_control()).collect();
        if clean.is_empty() {
            return;
        }
        match e.field {
            TaskEField::Name => e.name.push_str(&clean),
            TaskEField::Command => e.command.push_str(&clean),
            TaskEField::Dir => e.dir.push_str(&clean),
            TaskEField::Key => e.key.push_str(&clean),
        }
    }

    pub fn backspace(&mut self) {
        let Some(e) = self.edit.as_mut() else {
            return;
        };
        if e.recording {
            return;
        }
        match e.field {
            TaskEField::Name => {
                e.name.pop();
            }
            TaskEField::Command => {
                e.command.pop();
            }
            TaskEField::Dir => {
                e.dir.pop();
            }
            TaskEField::Key => {
                e.key.pop();
            }
        }
    }

    fn taken_for_editor(&self, orig_name: Option<&str>, extra_taken: &[KeyChord]) -> Vec<KeyChord> {
        let mut taken = extra_taken.to_vec();
        for t in &self.tasks {
            if Some(t.name.as_str()) != orig_name {
                if let Some(k) = &t.key {
                    taken.push(k.clone());
                }
            }
        }
        taken
    }

    pub fn record_key(&mut self, p: &Pressed, extra_taken: &[KeyChord]) -> bool {
        let Some(orig) = self.edit.as_ref().and_then(|e| e.orig_name.clone()) else {
            let taken = self.taken_for_editor(None, extra_taken);
            return self.record_key_with_taken(p, &taken);
        };
        let taken = self.taken_for_editor(Some(&orig), extra_taken);
        self.record_key_with_taken(p, &taken)
    }

    fn record_key_with_taken(&mut self, p: &Pressed, taken: &[KeyChord]) -> bool {
        let Some(e) = self.edit.as_mut() else {
            return false;
        };
        if !e.recording {
            return false;
        }
        if p.key == "escape" && !(p.ctrl || p.alt || p.shift || p.platform) {
            e.recording = false;
            self.msg = None;
            return true;
        }
        if matches!(p.key.as_str(), "backspace" | "delete")
            && !(p.ctrl || p.alt || p.shift || p.platform)
        {
            e.key.clear();
            e.recording = false;
            self.msg = None;
            return true;
        }
        let Some(chord) = KeyChord::from_keystroke(p.ctrl, p.alt, p.shift, p.platform, &p.key)
        else {
            return true;
        };
        let rejected =
            if shortcuts::is_altgr_text(p.ctrl, p.alt, p.key_char.as_deref()) && p.ctrl && p.alt {
                Some(Reject::AltGr)
            } else {
                shortcuts::check_dynamic(&chord, taken).err()
            };
        if let Some(r) = rejected {
            self.msg = err(r.message(&chord));
            return true;
        }
        e.key = chord.display();
        e.recording = false;
        self.msg = None;
        true
    }

    /// Valida el editor y genera los bytes TOML + `expect_sha256`.
    pub fn prepare_save(&mut self, extra_taken: &[KeyChord]) -> Option<(Vec<u8>, Option<String>)> {
        let e = self.edit.clone()?;
        if !self.check_editable() {
            return None;
        }
        let name = e.name.trim_matches(' ');
        if !valid_name(name) {
            self.msg = err("Nombre vacío, de más de 60 caracteres o con caracteres de control");
            return None;
        }
        if self
            .tasks
            .iter()
            .any(|t| t.name == name && Some(t.name.as_str()) != e.orig_name.as_deref())
        {
            self.msg = err(format!("Ya existe una tarea llamada «{name}»"));
            return None;
        }
        let command = e.command.trim_matches(' ');
        if !valid_command(command) {
            self.msg = err(
                "Comando vacío, de más de 500 caracteres, de varias líneas o con caracteres de control",
            );
            return None;
        }
        let dir_raw = e.dir.trim_matches(' ');
        let dir = if dir_raw.is_empty() {
            None
        } else if valid_dir(dir_raw) {
            Some(dir_raw.to_string())
        } else {
            self.msg = err("Directorio inválido: debe ser relativo a la raíz y sin «..»");
            return None;
        };
        let key_raw = e.key.trim();
        let key = if key_raw.is_empty() {
            None
        } else {
            let chord = match KeyChord::parse(key_raw) {
                Ok(c) => c,
                Err(m) => {
                    self.msg = err(format!("Atajo no válido: {m}"));
                    return None;
                }
            };
            let taken = self.taken_for_editor(e.orig_name.as_deref(), extra_taken);
            if let Err(r) = shortcuts::check_dynamic(&chord, &taken) {
                self.msg = err(r.message(&chord));
                return None;
            }
            Some(chord)
        };
        let new_task = Task {
            name: name.to_string(),
            command: command.to_string(),
            dir,
            key,
        };
        let mut next = self.tasks.clone();
        match e.orig_name.as_deref() {
            Some(old) => {
                if let Some(slot) = next.iter_mut().find(|t| t.name == old) {
                    *slot = new_task;
                } else {
                    next.push(new_task);
                }
            }
            None => {
                if next.len() >= MAX_TASKS {
                    self.msg = err(format!("Se admiten como máximo {MAX_TASKS} tareas"));
                    return None;
                }
                next.push(new_task);
            }
        }
        let bytes = match serialize_tasks(&next) {
            Ok(b) => b,
            Err(m) => {
                self.msg = err(m);
                return None;
            }
        };
        self.edit = None;
        self.msg = None;
        self.saving = true;
        Some((bytes, self.sha256.clone()))
    }

    /// Añade la sugerencia `idx` a `.agcia/tasks.toml` sin ejecutarla (AC3).
    pub fn prepare_add_suggestion(&mut self, idx: usize) -> Option<(Vec<u8>, Option<String>)> {
        self.arm_delete = false;
        self.msg = None;
        if !self.check_editable() {
            return None;
        }
        let s = self.suggestions.get(idx)?.clone();
        if self.tasks.len() >= MAX_TASKS {
            self.msg = err(format!("Se admiten como máximo {MAX_TASKS} tareas"));
            return None;
        }
        if self.tasks.iter().any(|t| t.name == s.name) {
            self.msg = err(format!("Ya existe una tarea llamada «{}»", s.name));
            return None;
        }
        if !valid_name(&s.name) || !valid_command(&s.command) {
            self.msg = err("La sugerencia no cumple las reglas de validación de tareas");
            return None;
        }
        let mut next = self.tasks.clone();
        next.push(Task {
            name: s.name,
            command: s.command,
            dir: None,
            key: None,
        });
        let bytes = match serialize_tasks(&next) {
            Ok(b) => b,
            Err(m) => {
                self.msg = err(m);
                return None;
            }
        };
        self.saving = true;
        Some((bytes, self.sha256.clone()))
    }

    /// Supr: la primera pulsación arma el borrado; la segunda borra y prepara el guardado.
    pub fn prepare_delete(&mut self) -> Option<(Vec<u8>, Option<String>)> {
        let t = self.tasks.get(self.sel)?.clone();
        if !self.arm_delete {
            self.arm_delete = true;
            self.msg = err(format!(
                "¿Borrar «{}»? Supr otra vez confirma; cualquier otra tecla cancela",
                t.name
            ));
            return None;
        }
        self.arm_delete = false;
        if !self.check_editable() {
            return None;
        }
        let mut next = self.tasks.clone();
        next.remove(self.sel);
        let bytes = match serialize_tasks(&next) {
            Ok(b) => b,
            Err(m) => {
                self.msg = err(m);
                return None;
            }
        };
        self.saving = true;
        Some((bytes, self.sha256.clone()))
    }
}

// --- Vista ----------------------------------------------------------------------------------------------------

impl SettingsView {
    pub fn set_tasks_state(
        &mut self,
        project: Option<String>,
        exists: bool,
        parsed: Parsed,
        trust_note: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.tasks
            .set_project_state(project, exists, parsed, trust_note);
        cx.notify();
    }

    pub fn set_tasks_suggestions(&mut self, list: Vec<Suggestion>, cx: &mut Context<Self>) {
        self.tasks.set_suggestions(list);
        cx.notify();
    }

    pub fn set_tasks_loading(&mut self, loading: bool, cx: &mut Context<Self>) {
        self.tasks.suggestions_loading = loading;
        cx.notify();
    }

    pub fn tasks_saved(&mut self, exists: bool, parsed: Parsed, cx: &mut Context<Self>) {
        self.tasks.update_parsed(
            exists,
            parsed,
            Some("Tareas guardadas en .agcia/tasks.toml".into()),
        );
        cx.notify();
    }

    pub fn tasks_save_failed(&mut self, message: String, cx: &mut Context<Self>) {
        self.tasks.saving = false;
        self.tasks.msg = err(message);
        cx.notify();
    }

    pub(super) fn tasks_enter(&mut self, from_bottom: bool) {
        self.keys.focus = false;
        self.tpl.focus = false;
        self.layouts.focus = false;
        self.tasks.focus = true;
        self.tasks.msg = None;
        if from_bottom {
            self.tasks.sel = self.tasks.len().saturating_sub(1);
        } else {
            self.tasks.sel = 0;
        }
        self.scroll.scroll_to_bottom();
    }

    fn emit_save_tasks(&mut self, res: Option<(Vec<u8>, Option<String>)>, cx: &mut Context<Self>) {
        if let Some((bytes, expect_sha256)) = res {
            cx.emit(SettingsEvent::SaveTasks {
                bytes,
                expect_sha256,
            });
        }
        cx.notify();
    }

    /// Teclado con el foco en la sección «Tareas». `true` = consumida.
    pub(super) fn tasks_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let ks = &ev.keystroke;
        let md = &ks.modifiers;
        let plain = !md.control && !md.alt && !md.platform;
        let key = ks.key.as_str();
        if self.tasks.edit.is_some() {
            if self.tasks.is_recording() {
                let p = Pressed {
                    ctrl: md.control,
                    alt: md.alt,
                    shift: md.shift,
                    platform: md.platform,
                    key: ks.key.clone(),
                    key_char: ks.key_char.clone(),
                };
                self.tasks.record_key(&p, &extra_taken_from_active());
                self.scroll.scroll_to_bottom();
                cx.notify();
                return true;
            }
            match key {
                "escape" if plain => self.tasks.cancel_edit(),
                "enter" if md.control && !md.alt => {
                    let r = self.tasks.prepare_save(&extra_taken_from_active());
                    self.emit_save_tasks(r, cx);
                    self.scroll.scroll_to_bottom();
                    return true;
                }
                "enter" if plain => {
                    if self
                        .tasks
                        .edit
                        .as_ref()
                        .is_some_and(|e| e.field == TaskEField::Key)
                    {
                        if let Some(e) = self.tasks.edit.as_mut() {
                            e.recording = true;
                        }
                        self.tasks.msg = None;
                    } else {
                        self.tasks.switch_field(1);
                    }
                }
                "tab" if !md.control && !md.alt && !md.platform => {
                    self.tasks.switch_field(if md.shift { -1 } else { 1 });
                }
                "backspace" if plain => self.tasks.backspace(),
                "delete"
                    if plain
                        && self
                            .tasks
                            .edit
                            .as_ref()
                            .is_some_and(|e| e.field == TaskEField::Key) =>
                {
                    if let Some(e) = self.tasks.edit.as_mut() {
                        e.key.clear();
                    }
                }
                _ => match super::typed(ev) {
                    Some(s) => self.tasks.insert(&s),
                    None => return false,
                },
            }
            self.scroll.scroll_to_bottom();
            cx.notify();
            return true;
        }
        if key != "delete" {
            self.tasks.arm_delete = false;
        }
        match key {
            "escape" if plain => cx.emit(SettingsEvent::Close),
            "down" | "tab" if plain && !md.shift && self.tasks.sel + 1 >= self.tasks.len() => {
                self.tasks.focus = false;
                self.tasks.msg = None;
                self.layouts_enter(false);
                cx.notify();
                return true;
            }
            "down" | "tab" if plain && !md.shift => self.tasks.move_sel(1),
            "up" if plain || (key == "tab" && md.shift) => {
                if self.tasks.sel == 0 {
                    // vuelve a Plantillas de prompt
                    self.tasks.focus = false;
                    self.tasks.msg = None;
                    self.tpl.focus = true;
                    self.tpl.sel = self.tpl.len().saturating_sub(1);
                    self.tpl.msg = None;
                } else {
                    self.tasks.move_sel(-1);
                }
            }
            "tab" if plain && md.shift => self.tasks.move_sel(-1),
            "home" if plain => self.tasks.sel = 0,
            "end" if plain => self.tasks.sel = self.tasks.len().saturating_sub(1),
            "n" if plain => self.tasks.begin_new(),
            "enter" | "f2" if plain => {
                if self.tasks.len() == 0 {
                    self.tasks.begin_new();
                } else {
                    self.tasks.begin_edit();
                }
            }
            "delete" if plain => {
                let r = self.tasks.prepare_delete();
                self.emit_save_tasks(r, cx);
                return true;
            }
            _ => return false,
        }
        self.scroll.scroll_to_bottom();
        cx.notify();
        true
    }

    fn click_task_row(&mut self, i: usize, cx: &mut Context<Self>) {
        self.keys.focus = false;
        self.tpl.focus = false;
        self.layouts.focus = false;
        self.layouts.edit = None;
        self.tasks.focus = true;
        self.tasks.edit = None;
        self.tasks.arm_delete = false;
        self.tasks.sel = i.min(self.tasks.len().saturating_sub(1));
        cx.notify();
    }

    fn click_task_new(&mut self, cx: &mut Context<Self>) {
        self.tasks_enter(false);
        self.tasks.begin_new();
        self.scroll.scroll_to_bottom();
        cx.notify();
    }

    pub(super) fn tasks_children(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = cx.theme();
        let c = th::color;
        let m = &self.tasks;
        let width = t.widths.palette + t.widths.term_list;
        let has_proj = m.project.is_some();

        let new_btn = th::control_button("ajustes-tarea-nueva", t)
            .px(th::px(t.space.s3))
            .flex_none()
            .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| this.click_task_new(cx)))
            .child(th::text(div(), t.text.sm).child("Nueva tarea"));
        let revoke_btn = th::control_button("ajustes-tarea-revocar", t)
            .px(th::px(t.space.s3))
            .flex_none()
            .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                this.tasks.msg = ok("Confianza del proyecto revocada");
                cx.emit(SettingsEvent::RevokeTaskTrust);
                cx.notify();
            }))
            .child(th::text(div(), t.text.sm).child("Revocar confianza"));

        let subtitle = match &m.project {
            Some(p) => format!(
                "De .agcia/tasks.toml de «{p}». Paleta (tarea: …) o atajo. Intro edita · N nueva · Supr borra"
            ),
            None => "Abre un proyecto para configurar y ejecutar sus tareas (.agcia/tasks.toml)."
                .to_string(),
        };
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
                            .child("Tareas del proyecto"),
                    )
                    .child(
                        th::text(div(), t.text.sm)
                            .text_color(c(t.fg.muted))
                            .child(subtitle),
                    ),
            )
            .when(has_proj, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(th::px(t.space.s2))
                        .child(revoke_btn)
                        .child(new_btn),
                )
            })
            .into_any_element();
        let mut out = vec![head];

        if m.warning.is_some() || !m.issues.is_empty() || m.trust_note.is_some() {
            let warn = t.status.warn;
            let mut box_w = div()
                .id("ajustes-tareas-avisos")
                .w_full()
                .max_w(th::px(width))
                .mx_auto()
                .mb(th::px(t.space.s2))
                .p(th::px(t.space.s3))
                .rounded(th::px(t.radii.lg))
                .border(th::px(t.borders.hairline))
                .border_color(c(warn.fg))
                .bg(c(warn.tint))
                .text_color(c(warn.fg))
                .flex()
                .flex_col()
                .gap(th::px(t.space.s1));
            if let Some(w) = &m.warning {
                box_w = box_w.child(th::text(div(), t.text.md).child(w.clone()));
            }
            for it in &m.issues {
                let prefix = match &it.name {
                    Some(n) => format!("#{} ({n})", it.index),
                    None => format!("#{}", it.index),
                };
                box_w = box_w
                    .child(th::text(div(), t.text.sm).child(format!("{prefix}: {}", it.reason)));
            }
            if let Some(tn) = &m.trust_note {
                box_w = box_w.child(th::text(div(), t.text.sm).child(tn.clone()));
            }
            out.push(box_w.into_any_element());
        }

        let rows: Vec<AnyElement> = if !has_proj {
            vec![th::text(div(), t.text.md)
                .px(th::px(t.space.s4))
                .py(th::px(t.space.s3))
                .text_color(c(t.fg.muted))
                .child("Sin proyecto activo.")
                .into_any_element()]
        } else if m.tasks.is_empty() {
            vec![th::text(div(), t.text.md)
                .px(th::px(t.space.s4))
                .py(th::px(t.space.s3))
                .text_color(c(t.fg.muted))
                .child("Aún no hay tareas en .agcia/tasks.toml.")
                .into_any_element()]
        } else {
            m.tasks
                .iter()
                .enumerate()
                .map(|(i, task)| {
                    let on = m.focus && m.sel == i;
                    div()
                        .id(("ajustes-tarea", i))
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
                            this.click_task_row(i, cx)
                        }))
                        .child(
                            th::text(div(), t.text.md)
                                .flex_none()
                                .text_color(c(t.fg.primary))
                                .child(task.name.clone()),
                        )
                        .when_some(task.dir.as_ref(), |d, dir| {
                            d.child(widgets::chip(t, dir, t.fg.secondary))
                        })
                        .when_some(task.key.as_ref(), |d, k| {
                            d.child(widgets::chip(t, &k.display(), t.accent.text))
                        })
                        .child(
                            th::text(div(), t.text.sm)
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .font_family(crate::fonts::terminal_family())
                                .text_color(c(t.fg.muted))
                                .child(task.command.clone()),
                        )
                        .child(
                            th::control_button(("ajustes-tarea-ejecutar", i), t)
                                .px(th::px(t.space.s2))
                                .flex_none()
                                .on_click(cx.listener(move |_this, _e: &ClickEvent, _w, cx| {
                                    cx.stop_propagation();
                                    cx.emit(SettingsEvent::RunTask(i));
                                }))
                                .child(th::text(div(), t.text.xs).child("Ejecutar")),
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
            out.push(self.task_editor(e, width, cx));
        }

        if let Some(msg) = &m.msg {
            let fg = if msg.error {
                t.status.error
            } else {
                t.status.ok
            };
            out.push(
                th::text(div(), t.text.md)
                    .id("ajustes-tareas-mensaje")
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
                    .child(msg.text.clone())
                    .into_any_element(),
            );
        }

        if has_proj {
            out.push(self.task_suggestions(width, cx));
        }

        out.push(div().h(th::px(t.space.s5)).into_any_element());
        out
    }

    fn task_suggestions(&self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let c = th::color;
        let m = &self.tasks;
        let rows: Vec<AnyElement> = if m.suggestions_loading {
            vec![th::text(div(), t.text.sm)
                .px(th::px(t.space.s4))
                .py(th::px(t.space.s2))
                .text_color(c(t.fg.muted))
                .child("Leyendo package.json, Makefile y Cargo.toml…")
                .into_any_element()]
        } else if m.suggestions.is_empty() {
            vec![th::text(div(), t.text.sm)
                .px(th::px(t.space.s4))
                .py(th::px(t.space.s2))
                .text_color(c(t.fg.muted))
                .child("No se detectaron scripts ni objetivos en la raíz del proyecto.")
                .into_any_element()]
        } else {
            m.suggestions
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let already = m
                        .tasks
                        .iter()
                        .any(|t| t.name == s.name || t.command == s.command);
                    div()
                        .id(("ajustes-tarea-sug", i))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(th::px(t.space.s2))
                        .px(th::px(t.space.s4))
                        .py(th::px(t.space.s2))
                        .when(i > 0, |d| {
                            d.border_t(th::px(t.borders.hairline))
                                .border_color(c(t.border.subtle))
                        })
                        .child(widgets::chip(t, origin_label(s.origin), t.fg.secondary))
                        .child(
                            th::text(div(), t.text.sm)
                                .flex_none()
                                .text_color(c(t.fg.primary))
                                .child(s.name.clone()),
                        )
                        .child(
                            th::text(div(), t.text.sm)
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .font_family(crate::fonts::terminal_family())
                                .text_color(c(t.fg.muted))
                                .child(s.command.clone()),
                        )
                        .child(if already {
                            widgets::chip(t, "En tareas", t.fg.muted).into_any_element()
                        } else {
                            th::control_button(("ajustes-sug-anadir", i), t)
                                .px(th::px(t.space.s2))
                                .flex_none()
                                .on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| {
                                    let r = this.tasks.prepare_add_suggestion(i);
                                    this.emit_save_tasks(r, cx);
                                }))
                                .child(th::text(div(), t.text.xs).child("Añadir"))
                                .into_any_element()
                        })
                        .into_any_element()
                })
                .collect()
        };

        div()
            .w_full()
            .max_w(th::px(width))
            .mx_auto()
            .mt(th::px(t.space.s3))
            .flex()
            .flex_col()
            .gap(th::px(t.space.s2))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_baseline()
                    .gap(th::px(t.space.s2))
                    .px(th::px(t.space.s1))
                    .child(
                        th::text(div(), t.text.md)
                            .text_color(c(t.fg.primary))
                            .child("Sugerencias detectadas"),
                    )
                    .child(
                        th::text(div(), t.text.xs)
                            .text_color(c(t.fg.muted))
                            .child("Solo lectura (no se ejecutan sin tu acción)"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(th::px(t.radii.lg))
                    .border(th::px(t.borders.hairline))
                    .border_color(c(t.border.subtle))
                    .bg(c(t.bg.surface))
                    .children(rows),
            )
            .into_any_element()
    }

    fn task_editor(&self, e: &TaskEditor, width: f32, cx: &mut Context<Self>) -> AnyElement {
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
            |id: &'static str, field: TaskEField, val: String, placeholder: &'static str| {
                let on = e.field == field;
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
                    .text_color(c(if val.is_empty() && !on {
                        t.fg.muted
                    } else {
                        t.fg.primary
                    }))
                    .on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| {
                        if let Some(ed) = this.tasks.edit.as_mut() {
                            ed.field = field;
                            ed.recording = false;
                        }
                        cx.notify();
                    }))
                    .child(if val.is_empty() && !on {
                        placeholder.to_string()
                    } else {
                        val
                    })
                    .when(on, |d| d.child(caret()))
            };

        let key_on = e.field == TaskEField::Key;
        let key_text = if e.recording {
            "Pulsa la combinación… (Esc cancela)".to_string()
        } else if e.key.is_empty() {
            "Sin atajo (p. ej. Ctrl+Shift+F5)".to_string()
        } else {
            e.key.clone()
        };
        let key_row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(th::px(t.space.s2))
            .child(
                th::text(div(), t.text.base)
                    .id("ajustes-tarea-atajo")
                    .flex_1()
                    .min_w_0()
                    .h(th::px(t.heights.button))
                    .px(th::px(t.space.s2))
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .rounded(th::px(t.radii.sm))
                    .bg(c(t.bg.base))
                    .border(th::px(if key_on || e.recording {
                        t.borders.marker
                    } else {
                        t.borders.hairline
                    }))
                    .border_color(c(if e.recording {
                        t.status.warn.fg
                    } else if key_on {
                        t.accent.base
                    } else {
                        t.control.border
                    }))
                    .font_family(crate::fonts::terminal_family())
                    .text_color(c(if e.recording {
                        t.status.warn.fg
                    } else if e.key.is_empty() {
                        t.fg.muted
                    } else {
                        t.fg.primary
                    }))
                    .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                        if let Some(ed) = this.tasks.edit.as_mut() {
                            ed.field = TaskEField::Key;
                        }
                        cx.notify();
                    }))
                    .child(key_text),
            )
            .child(
                th::control_button("ajustes-tarea-grabar", t)
                    .px(th::px(t.space.s2))
                    .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                        if let Some(ed) = this.tasks.edit.as_mut() {
                            ed.field = TaskEField::Key;
                            ed.recording = !ed.recording;
                        }
                        this.tasks.msg = None;
                        cx.notify();
                    }))
                    .child(th::text(div(), t.text.xs).child(if e.recording {
                        "Cancelar"
                    } else {
                        "Grabar"
                    })),
            )
            .when(!e.key.is_empty(), |d| {
                d.child(
                    th::control_button("ajustes-tarea-quitar-atajo", t)
                        .px(th::px(t.space.s2))
                        .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                            if let Some(ed) = this.tasks.edit.as_mut() {
                                ed.key.clear();
                                ed.recording = false;
                            }
                            cx.notify();
                        }))
                        .child(th::text(div(), t.text.xs).child("Quitar")),
                )
            });

        let save = th::control_button("ajustes-tarea-guardar", t)
            .px(th::px(t.space.s3))
            .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                let r = this.tasks.prepare_save(&extra_taken_from_active());
                this.emit_save_tasks(r, cx);
            }))
            .child(th::text(div(), t.text.sm).child("Guardar"));
        let cancel = th::control_button("ajustes-tarea-cancelar", t)
            .px(th::px(t.space.s3))
            .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                this.tasks.cancel_edit();
                cx.notify();
            }))
            .child(th::text(div(), t.text.sm).child("Cancelar"));

        div()
            .id("ajustes-tarea-editor")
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
                    .child(if e.orig_name.is_some() {
                        "Editar tarea"
                    } else {
                        "Nueva tarea"
                    }),
            )
            .child(
                th::text(div(), t.text.sm)
                    .text_color(c(t.fg.secondary))
                    .child("Nombre"),
            )
            .child(field_box(
                "ajustes-tarea-nombre",
                TaskEField::Name,
                e.name.clone(),
                "p. ej. dev",
            ))
            .child(
                th::text(div(), t.text.sm)
                    .text_color(c(t.fg.secondary))
                    .child("Comando (una línea)"),
            )
            .child(field_box(
                "ajustes-tarea-comando",
                TaskEField::Command,
                e.command.clone(),
                "p. ej. pnpm dev",
            ))
            .child(
                th::text(div(), t.text.sm)
                    .text_color(c(t.fg.secondary))
                    .child("Directorio relativo (opcional)"),
            )
            .child(field_box(
                "ajustes-tarea-dir",
                TaskEField::Dir,
                e.dir.clone(),
                "vacío = raíz del proyecto",
            ))
            .child(
                th::text(div(), t.text.sm)
                    .text_color(c(t.fg.secondary))
                    .child("Atajo opcional (global)"),
            )
            .child(key_row)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(th::px(t.space.s3))
                    .child(
                        th::text(div(), t.text.xs)
                            .text_color(c(t.fg.muted))
                            .child("Tab cambia de campo · Ctrl+Intro guarda · Esc descarta"),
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
    use super::{Pressed, TasksModel};
    use agm_core::shortcuts::KeyChord;
    use agm_core::tasks::{parse, Origin, Suggestion};

    fn model_with(toml: &str) -> TasksModel {
        let p = parse(toml.as_bytes(), &[]);
        let mut m = TasksModel::default();
        m.set_project_state(Some("demo".into()), !toml.is_empty(), p, None);
        m
    }

    #[test]
    fn crear_editar_borrar_y_serializar_tareas() {
        let mut m = model_with("");
        m.begin_new();
        m.insert("dev");
        m.switch_field(1);
        m.insert("pnpm dev");
        m.switch_field(1);
        m.insert("apps/web");
        m.switch_field(1);
        m.insert("Ctrl+Shift+F5");
        let (bytes, expect) = m.prepare_save(&[]).expect("válida");
        assert!(expect.is_none());
        let parsed = parse(&bytes, &[]);
        assert!(parsed.warning.is_none() && parsed.issues.is_empty());
        assert_eq!(parsed.tasks.len(), 1);
        assert_eq!(parsed.tasks[0].name, "dev");
        assert_eq!(parsed.tasks[0].command, "pnpm dev");
        assert_eq!(parsed.tasks[0].dir.as_deref(), Some("apps/web"));
        assert_eq!(parsed.tasks[0].key, KeyChord::parse("Ctrl+Shift+F5").ok());

        m.update_parsed(true, parsed, None);
        // Editar cambiando el comando
        m.begin_edit();
        m.switch_field(1);
        m.insert(" --port 3000");
        let (bytes2, expect2) = m.prepare_save(&[]).expect("válida");
        assert!(expect2.is_some());
        let parsed2 = parse(&bytes2, &[]);
        assert_eq!(parsed2.tasks[0].command, "pnpm dev --port 3000");
        m.update_parsed(true, parsed2, None);

        // Borrar necesita dos pulsaciones
        assert!(m.prepare_delete().is_none());
        assert!(m.msg.as_ref().unwrap().error);
        let (bytes3, _) = m.prepare_delete().expect("confirma borrado");
        assert!(bytes3.is_empty());
    }

    #[test]
    fn rechaza_atajos_duplicados_y_altgr() {
        let mut m = model_with("[[task]]\nname='a'\ncommand='x'\nkey='Ctrl+Shift+F5'\n");
        m.begin_new();
        m.insert("b");
        m.switch_field(1);
        m.insert("y");
        m.switch_field(1);
        m.switch_field(1);
        m.insert("Ctrl+Shift+F5");
        assert!(m.prepare_save(&[]).is_none());
        assert!(m.msg.as_ref().unwrap().error);

        // Grabación rechaza AltGr y atajos duplicados
        let ed = m.edit.as_mut().unwrap();
        ed.recording = true;
        m.record_key(
            &Pressed {
                ctrl: true,
                alt: true,
                shift: false,
                platform: false,
                key: "1".into(),
                key_char: Some("|".into()),
            },
            &[],
        );
        assert!(m.is_recording());
        assert!(m.msg.as_ref().unwrap().text.contains("AltGr"));
    }

    #[test]
    fn sugerencia_se_anade_sin_ejecutar_y_respeta_duplicados() {
        let mut m = model_with("");
        m.set_suggestions(vec![Suggestion {
            origin: Origin::PackageJson,
            name: "dev".into(),
            command: "pnpm run dev".into(),
        }]);
        let (bytes, _) = m.prepare_add_suggestion(0).expect("añade sugerencia");
        let parsed = parse(&bytes, &[]);
        assert_eq!(parsed.tasks.len(), 1);
        assert_eq!(parsed.tasks[0].command, "pnpm run dev");
        m.update_parsed(true, parsed, None);
        assert!(m.prepare_add_suggestion(0).is_none());
        assert!(m.msg.as_ref().unwrap().text.contains("Ya existe"));
    }

    #[test]
    fn toml_roto_bloquea_edicion_hasta_corregirse() {
        let mut m = model_with("[[task\nname=");
        assert!(m.warning.is_some());
        m.begin_new();
        assert!(m.edit.is_none());
        assert!(m.msg.as_ref().unwrap().error);
    }

    #[test]
    fn qa162_graba_alt_shift_y_rechaza_dir_y_hostiles() {
        let mut m = model_with("");
        m.begin_new();
        m.insert("dev");
        m.switch_field(1);
        m.insert("pnpm dev");
        m.switch_field(1);
        m.insert("../escape");
        m.switch_field(1);
        let ed = m.edit.as_mut().unwrap();
        ed.recording = true;
        assert!(m.record_key(
            &Pressed {
                ctrl: false,
                alt: true,
                shift: true,
                platform: false,
                key: "r".into(),
                key_char: None,
            },
            &[],
        ));
        assert!(!m.is_recording());
        assert_eq!(m.edit.as_ref().unwrap().key, "Alt+Shift+R");
        // `..` en dir se rechaza al guardar
        assert!(m.prepare_save(&[]).is_none());
        assert!(m.msg.as_ref().unwrap().error);
        // Nombre con carácter bidi/ancho cero se rechaza
        m.edit.as_mut().unwrap().dir = "apps/web".into();
        m.edit.as_mut().unwrap().name = "dev\u{202E}".into();
        assert!(m.prepare_save(&[]).is_none());
        assert!(m.msg.as_ref().unwrap().error);
        // Al corregir el nombre, guarda válido con Alt+Mayús+R
        m.edit.as_mut().unwrap().name = "dev".into();
        let (bytes, _) = m.prepare_save(&[]).expect("válida");
        let parsed = parse(&bytes, &[]);
        assert_eq!(parsed.tasks[0].key, KeyChord::parse("Alt+Shift+R").ok());
    }
}
