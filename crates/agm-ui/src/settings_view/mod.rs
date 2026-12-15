//! Vista especial «Ajustes» (story 104, FR-83/FR-81; S215, S274; architecture §16): formulario sobre `config.toml` con
//! aplicación inmediata. Ocupa el área principal como Manual/Uso (vista única: reabrir no duplica).
//!
//! - El modelo ([`model::Settings`]) es puro y está probado; aquí solo se pinta y se traducen teclas/clics en cambios.
//! - Cada cambio sale como [`SettingsEvent::Change`]; el anfitrión (`WorkspaceView`) lo aplica (`set_theme`, comando, ajuste
//!   de línea…) y lo encola en el `ConfigWriter` (guardado con `toml_edit`, que conserva comentarios y claves desconocidas).
//! - Sin temporizadores: ni cursor parpadeante ni animaciones (0 wakeups en reposo).
//! - Teclado completo: ↑/↓ (o Tab) cambian de campo, ←/→ eligen tema, Espacio/Intro conmutan o editan, Esc vuelve.
mod keys_tab;
mod layout_tab;
pub mod model;
mod tasks_tab;
mod tpl_tab;
mod widgets;

use crate::theme::{self as th, ActiveTheme};
use agm_core::settings::{ConfigIssue, SettingValue};
use agm_core::shortcuts::KeyMap;
use agm_core::state::Config;
use gpui::prelude::FluentBuilder;
use gpui::*;
use model::{Field, Group, Kind, ProjectCtx, Settings, FIELDS};

/// «No molestar» (S289): `AtomicBool` global que consulta el `ToastHost` antes de enviar un aviso (story 112). Aquí solo se
/// mantiene al día al cambiar el ajuste; el valor inicial lo fija quien arranque las notificaciones desde `config.toml`.
static DND: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_dnd(on: bool) {
    DND.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn dnd() -> bool {
    DND.load(std::sync::atomic::Ordering::Relaxed)
}

/// Story 158 (FR-112): ¿se confirma el pegado multilínea? Global como `dnd`; lo fija el arranque y el ajuste en vivo.
static PASTE_CONFIRM: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn set_paste_confirm(on: bool) {
    PASTE_CONFIRM.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn paste_confirm() -> bool {
    PASTE_CONFIRM.load(std::sync::atomic::Ordering::Relaxed)
}

/// Lo que la vista le pide a quien la aloja.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsEvent {
    /// Esc o «×»: volver a donde estaba el usuario.
    Close,
    /// Un ajuste cambió (ya validado): aplicarlo y guardarlo.
    Change(Field, SettingValue),
    /// Story 107: atajos reasignados. La tabla efectiva resultante y los cambios a guardar en `[keys]` (`None` = restablecer).
    Keys(KeyMap, Vec<keys_tab::KeyChange>),
    /// Story 162 (FR-110): guardar `.agcia/tasks.toml` editado desde «Tareas».
    SaveTasks {
        bytes: Vec<u8>,
        expect_sha256: Option<String>,
    },
    /// Story 162 (FR-110): ejecutar una tarea desde Ajustes (cierra Ajustes y abre el diálogo de panel/confianza).
    RunTask(usize),
    /// Story 162 (FR-110): revocar la confianza guardada para el proyecto activo.
    RevokeTaskTrust,
    /// Story 163 (FR-111): aplicar una plantilla de layout desde Ajustes (cierra Ajustes y abre el diálogo).
    ApplyLayout { name: String, project: bool },
}

pub struct SettingsView {
    m: Settings,
    keys: keys_tab::KeysModel,
    /// Story 156: plantillas de prompt.
    tpl: tpl_tab::TplModel,
    /// Story 162: tareas por proyecto y sugerencias.
    tasks: tasks_tab::TasksModel,
    /// Story 163: plantillas de layout por proyecto y globales.
    layouts: layout_tab::LayoutTplModel,
    scroll: ScrollHandle,
    scrollbar: Option<crate::scrollbar::ScrollbarState>,
}

impl EventEmitter<SettingsEvent> for SettingsView {}

impl SettingsView {
    /// Tabla efectiva de `[keys]` y los avisos de lo que no se pudo aplicar (comando desconocido, conflicto, reservado…).
    fn keymap_of(cfg: &Config, issues: &mut Vec<ConfigIssue>) -> KeyMap {
        let (map, bad) = KeyMap::from_config(&cfg.keys);
        issues.extend(bad.into_iter().map(|(k, r)| ConfigIssue::new(k, r)));
        map
    }

    pub fn new(cfg: &Config, mut issues: Vec<ConfigIssue>) -> Self {
        let map = Self::keymap_of(cfg, &mut issues);
        agm_core::shortcuts::set_active(map.clone());
        SettingsView {
            m: Settings::from_config(cfg, issues),
            keys: keys_tab::KeysModel::new(map),
            tpl: tpl_tab::TplModel::default(),
            tasks: tasks_tab::TasksModel::default(),
            layouts: layout_tab::LayoutTplModel::default(),
            scroll: ScrollHandle::new(),
            scrollbar: None,
        }
    }

    /// Vuelve a leer `config.toml` (el anfitrión lo hace al abrir): refleja ediciones a mano y avisos actuales.
    pub fn reload(&mut self, cfg: &Config, mut issues: Vec<ConfigIssue>, cx: &mut Context<Self>) {
        let map = Self::keymap_of(cfg, &mut issues);
        // una edición a mano de `[keys]` rige desde que se abre Ajustes
        agm_core::shortcuts::set_active(map.clone());
        let (focus, sel) = (self.keys.focus, self.keys.sel);
        self.keys = keys_tab::KeysModel::new(map);
        self.keys.focus = focus;
        self.keys.sel = sel;
        self.m.reload(cfg, issues);
        self.scroll_to_selected();
        cx.notify();
    }

    /// Story 124: proyecto activo de Ajustes y sus patrones propios (de `cfg`).
    pub fn set_project(
        &mut self,
        project: Option<ProjectCtx>,
        cfg: &Config,
        cx: &mut Context<Self>,
    ) {
        self.m.set_project(project, cfg);
        cx.notify();
    }

    /// El proyecto activo de Ajustes.
    pub fn project(&self) -> Option<ProjectCtx> {
        self.m.project.clone()
    }

    /// Story 124: lleva el foco a «Patrones de este proyecto» y empieza a editarlo (desde el menú del árbol).
    pub fn edit_project_patterns(&mut self, cx: &mut Context<Self>) {
        self.keys.focus = false;
        if self.m.edit.is_none() {
            self.m.select(Field::ProjectPatterns);
            self.m.begin_edit();
            self.scroll_to_selected();
        }
        cx.notify();
    }

    /// Story 112: «No molestar» cambió desde la barra o la paleta con Ajustes abierto: el interruptor lo refleja.
    pub fn sync_dnd(&mut self, on: bool, cx: &mut Context<Self>) {
        self.m.dnd = on;
        cx.notify();
    }

    /// El guardado falló (o ya no falla): se muestra bajo la cabecera.
    pub fn set_save_error(&mut self, e: Option<String>, cx: &mut Context<Self>) {
        self.m.save_error = e;
        cx.notify();
    }

    #[cfg(feature = "test-hooks")]
    pub fn model(&self) -> &Settings {
        &self.m
    }

    /// Cuántos hijos directos de la zona desplazable preceden a la primera sección (el aviso de config, si hay).
    fn lead_children(&self) -> usize {
        self.banner_visible() as usize
    }

    fn banner_visible(&self) -> bool {
        !self.m.issues.is_empty() || self.m.save_error.is_some()
    }

    fn scroll_to_selected(&self) {
        let g = Group::ALL
            .iter()
            .position(|g| *g == self.m.field().group())
            .unwrap_or(0);
        self.scroll.scroll_to_item(self.lead_children() + g);
    }

    fn emit(&mut self, change: Option<(Field, SettingValue)>, cx: &mut Context<Self>) {
        if let Some((f, v)) = change {
            cx.emit(SettingsEvent::Change(f, v));
        }
        cx.notify();
    }

    fn commit(&mut self, cx: &mut Context<Self>) {
        let r = self.m.commit();
        if let Ok(ch) = r {
            self.emit(ch, cx);
        } else {
            cx.notify();
        }
    }

    /// Teclado de la vista. Devuelve `true` si la tecla se consumió.
    pub fn key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let ks = &ev.keystroke;
        let md = &ks.modifiers;
        let plain = !md.control && !md.alt && !md.platform;
        let key = ks.key.as_str();
        if self.m.edit.is_some() {
            return self.key_editing(ev, cx);
        }
        if self.keys.focus {
            return self.keys_key(ev, cx);
        }
        if self.tpl.focus {
            return self.tpl_key(ev, cx);
        }
        if self.tasks.focus {
            return self.tasks_key(ev, cx);
        }
        if self.layouts.focus {
            return self.layouts_key(ev, cx);
        }
        match key {
            "escape" if plain => cx.emit(SettingsEvent::Close),
            "down" if plain => {
                if self.m.sel + 1 >= FIELDS.len() {
                    // pasado el último campo del formulario: la lista de atajos
                    self.keys.focus = true;
                    self.keys.sel = 0;
                    self.keys.msg = None;
                    self.scroll_to_key();
                } else {
                    self.m.move_sel(1);
                    self.scroll_to_selected();
                }
            }
            "up" if plain => {
                self.m.move_sel(-1);
                self.scroll_to_selected();
            }
            "tab" if !md.control && !md.alt && !md.platform => {
                if !md.shift && self.m.sel + 1 >= FIELDS.len() {
                    self.keys.focus = true;
                    self.keys.sel = 0;
                    self.keys.msg = None;
                    self.scroll_to_key();
                } else {
                    self.m.move_sel(if md.shift { -1 } else { 1 });
                    self.scroll_to_selected();
                }
            }
            "home" if plain => {
                self.m.first();
                self.scroll_to_selected();
            }
            "end" if plain => {
                self.m.last();
                self.scroll_to_selected();
            }
            "left" | "right" if plain && !md.shift => {
                let d = if key == "left" { -1 } else { 1 };
                match self.m.field().kind() {
                    Kind::Theme => {
                        let ch = self.m.step_theme(d);
                        self.emit(ch, cx);
                        return true;
                    }
                    // ←/→ también fijan el interruptor (←/No, →/Sí)
                    Kind::Toggle => {
                        if self.m.toggle_of(self.m.field()) != (d > 0) {
                            let ch = self.m.toggle();
                            self.emit(ch, cx);
                        }
                        return true;
                    }
                    Kind::Text => {}
                }
            }
            "enter" | "space" if plain => {
                let ch = self.m.activate();
                self.emit(ch, cx);
                return true;
            }
            "f2" if plain => {
                self.m.begin_edit();
            }
            _ => {
                // teclear sobre un campo de texto empieza a editarlo con esa letra
                if self.m.field().kind() == Kind::Text {
                    if let Some(s) = typed(ev) {
                        self.m.begin_edit();
                        self.m.insert(&s);
                        cx.notify();
                        return true;
                    }
                }
                return false;
            }
        }
        cx.notify();
        true
    }

    fn key_editing(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let ks = &ev.keystroke;
        let md = &ks.modifiers;
        let plain = !md.control && !md.alt && !md.platform;
        match ks.key.as_str() {
            "enter" if plain => {
                self.commit(cx);
                return true;
            }
            "escape" if plain => {
                self.m.cancel_edit();
            }
            "left" if plain => self.m.cursor_by(-1),
            "right" if plain => self.m.cursor_by(1),
            "home" if plain => self.m.cursor_home(),
            "end" if plain => self.m.cursor_end(),
            "backspace" if plain => self.m.backspace(),
            "delete" if plain => self.m.delete(),
            // pegar texto (solo texto; se descartan los saltos de línea)
            "v" if md.control && !md.alt && !md.shift => {
                if let Some(t) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    self.m.insert(&t);
                }
            }
            _ => match typed(ev) {
                Some(s) => self.m.insert(&s),
                // una combinación sin texto (Ctrl+Shift+T…) sigue su camino
                None => return false,
            },
        }
        cx.notify();
        true
    }

    fn click_field(&mut self, f: Field, cx: &mut Context<Self>) {
        if self.keys.recording {
            self.keys.cancel();
        }
        self.keys.focus = false;
        self.tpl.focus = false;
        self.tpl.edit = None;
        self.tasks.focus = false;
        self.tasks.edit = None;
        self.layouts.focus = false;
        self.layouts.edit = None;
        if let Some(e) = &self.m.edit {
            if e.field != f {
                // cambiar de campo confirma lo tecleado; si es inválido se queda donde está
                self.commit(cx);
                if self.m.edit.is_some() {
                    return;
                }
            }
        }
        self.m.select(f);
        self.scroll_to_selected();
        cx.notify();
    }

    fn click_text(&mut self, f: Field, cx: &mut Context<Self>) {
        self.click_field(f, cx);
        if self.m.field() == f {
            self.m.begin_edit();
        }
        cx.notify();
    }

    fn click_toggle(&mut self, f: Field, cx: &mut Context<Self>) {
        self.click_field(f, cx);
        if self.m.field() == f {
            let ch = self.m.toggle();
            self.emit(ch, cx);
        }
    }

    fn click_theme(&mut self, id: agm_theme::ThemeId, cx: &mut Context<Self>) {
        self.click_field(Field::Theme, cx);
        if self.m.field() == Field::Theme {
            let ch = self.m.set_theme(id);
            self.emit(ch, cx);
        }
    }

    // ------------------------------------------------------------ pintado
    fn header(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let esc = th::control_button("ajustes-esc", t)
            .px(th::px(t.space.s2))
            .on_click(cx.listener(|_this, _e: &ClickEvent, _w, cx| cx.emit(SettingsEvent::Close)))
            .child(
                th::text(div(), t.text.xs)
                    .font_family(crate::fonts::terminal_family())
                    .child("esc"),
            );
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(th::px(t.space.s3))
            .flex_none()
            .h(th::px(t.heights.tab_bar))
            .px(th::px(t.space.s4))
            .border_b(th::px(t.borders.hairline))
            .border_color(th::color(t.border.subtle))
            .child(
                th::text(div(), t.text.lg)
                    .text_color(th::color(t.fg.primary))
                    .child("Ajustes"),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(th::px(t.space.s3))
                    .child(
                        th::text(div(), t.text.sm)
                            .text_color(th::color(t.fg.muted))
                            .child("Los cambios se guardan en config.toml al instante"),
                    )
                    .child(esc),
            )
            .into_any_element()
    }

    /// Cuadro de avisos: sintaxis rota, valores inválidos del archivo (campo y motivo) y fallo de guardado.
    fn banner(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let c = th::color;
        let warn = t.status.warn;
        let err = t.status.error;
        let lines = self.m.issues.iter().enumerate().map(|(i, it)| {
            th::text(div(), t.text.sm)
                .id(("ajustes-aviso", i))
                .flex()
                .flex_row()
                .gap(th::px(t.space.s2))
                .child(
                    div()
                        .flex_none()
                        .font_family(crate::fonts::terminal_family())
                        .child(it.key.clone()),
                )
                .child(div().min_w_0().child(it.reason.clone()))
        });
        div()
            .id("ajustes-avisos")
            .mb(th::px(t.space.s5))
            .w_full()
            .max_w(th::px(t.widths.palette + t.widths.term_list))
            .mx_auto()
            .flex()
            .flex_col()
            .gap(th::px(t.space.s1))
            .p(th::px(t.space.s3))
            .rounded(th::px(t.radii.lg))
            .border(th::px(t.borders.hairline))
            .border_color(c(warn.fg))
            .bg(c(warn.tint))
            .text_color(c(warn.fg))
            .when(!self.m.issues.is_empty(), |d| {
                d.child(
                    th::text(div(), t.text.md)
                        .child("config.toml tiene valores que no se pudieron aplicar"),
                )
                .children(lines)
            })
            .when_some(self.m.save_error.clone(), |d, e| {
                d.child(
                    th::text(div(), t.text.sm)
                        .text_color(c(err.fg))
                        .child(format!("No se pudo guardar: {e}")),
                )
            })
            .into_any_element()
    }

    fn row_shell(&self, f: Field, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = cx.theme();
        // con el foco en la lista de atajos (story 107) ningún campo del formulario aparece seleccionado
        let on = self.m.field() == f
            && !self.keys.focus
            && !self.tpl.focus
            && !self.tasks.focus
            && !self.layouts.focus;
        let mut r = div()
            .id(("ajustes-fila", f as usize))
            .relative()
            .flex()
            .flex_col()
            .gap(th::px(t.space.s2))
            .px(th::px(t.space.s4))
            .py(th::px(t.space.s3))
            .border_l(th::px(t.borders.marker))
            .border_color(th::color(if on { t.accent.base } else { t.bg.surface }))
            .cursor_pointer()
            .when(on, |d| {
                d.bg(th::color(t.bg.raised))
                    .shadow(vec![th::ring(th::color(t.focus), t.borders.marker)])
            })
            .when(!on, |d| d.hover(|s| s.bg(th::color(t.bg.raised))));
        r = r.on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| this.click_field(f, cx)));
        r
    }

    /// Etiqueta con su ayuda, y las marcas «Al reiniciar» / aviso del archivo.
    fn label(&self, f: Field, cx: &mut Context<Self>) -> Div {
        let t = cx.theme();
        let c = th::color;
        div()
            .flex()
            .flex_col()
            .gap(th::px(t.space.s1))
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(th::px(t.space.s2))
                    .child(
                        th::text(div(), t.text.md)
                            .text_color(c(t.fg.primary))
                            .child(f.label()),
                    )
                    .when(!f.live(), |d| {
                        d.child(widgets::chip(t, "Al reiniciar", t.fg.secondary))
                    })
                    .when(self.m.issue_for(f).is_some(), |d| {
                        d.child(widgets::chip(
                            t,
                            "Valor inválido en el archivo",
                            t.status.warn.fg,
                        ))
                    }),
            )
            .child(
                th::text(div(), t.text.sm)
                    .text_color(c(t.fg.secondary))
                    .child(match (f, &self.m.project) {
                        (Field::ProjectPatterns, Some(p)) => format!(
                            "Además de los globales, solo para «{}». Vacío = ninguno propio.",
                            p.name
                        ),
                        (Field::ProjectPatterns, None) => {
                            "Abre un proyecto para definir sus patrones.".to_string()
                        }
                        _ => f.help(),
                    }),
            )
    }

    fn field_row(&self, f: Field, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let c = th::color;
        match f.kind() {
            Kind::Theme => {
                let cards = agm_theme::ThemeId::ALL
                    .iter()
                    .map(|id| {
                        let id = *id;
                        let p = agm_theme::THEMES[id as usize];
                        let sel = self.m.theme == id;
                        div()
                            .id(("ajustes-tema", id as usize))
                            .flex_1()
                            .min_w(th::px(t.widths.tab_min))
                            .flex()
                            .flex_col()
                            .gap(th::px(t.space.s2))
                            .p(th::px(t.space.s2))
                            .rounded(th::px(t.radii.md))
                            .border(th::px(t.borders.marker))
                            .border_color(c(if sel { t.accent.base } else { t.border.subtle }))
                            .bg(c(if sel { t.bg.overlay } else { t.bg.surface }))
                            .cursor_pointer()
                            .when(!sel, |d| d.hover(|s| s.bg(c(t.bg.raised))))
                            .on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| {
                                this.click_theme(id, cx)
                            }))
                            .child(widgets::theme_preview(p, t))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(th::px(t.space.s2))
                                    .child(widgets::radio(sel, t))
                                    .child(
                                        th::text(div(), t.text.md)
                                            .text_color(c(if sel {
                                                t.fg.primary
                                            } else {
                                                t.fg.secondary
                                            }))
                                            .child(model::theme_label(id)),
                                    ),
                            )
                    })
                    .collect::<Vec<_>>();
                self.row_shell(f, cx)
                    .child(self.label(f, cx))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap(th::px(t.space.s3))
                            .children(cards),
                    )
                    .into_any_element()
            }
            Kind::Toggle => {
                let on = self.m.toggle_of(f);
                self.row_shell(f, cx)
                    .flex_row()
                    .items_center()
                    .gap(th::px(t.space.s4))
                    .on_click(
                        cx.listener(move |this, _e: &ClickEvent, _w, cx| this.click_toggle(f, cx)),
                    )
                    .child(self.label(f, cx))
                    .child(widgets::switch(on, t))
                    .into_any_element()
            }
            Kind::Text => {
                let edit = self.m.edit.as_ref().filter(|e| e.field == f);
                let bad = self
                    .m
                    .error
                    .as_ref()
                    .filter(|(ef, _)| *ef == f)
                    .map(|(_, why)| why.clone());
                let value = self.m.text_of(f);
                let boxed = widgets::text_box(t, value, f.placeholder(), edit, bad.is_some());
                self.row_shell(f, cx)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_start()
                            .gap(th::px(t.space.s4))
                            .child(self.label(f, cx))
                            .child(
                                div()
                                    .id(("ajustes-texto", f as usize))
                                    .flex()
                                    .flex_col()
                                    .flex_none()
                                    .gap(th::px(t.space.s1))
                                    .w(th::px(t.widths.card_min))
                                    .on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| {
                                        cx.stop_propagation();
                                        this.click_text(f, cx)
                                    }))
                                    .child(boxed)
                                    .when_some(bad, |d, why| {
                                        d.child(
                                            th::text(div(), t.text.sm)
                                                .text_color(c(t.status.error.fg))
                                                .child(why),
                                        )
                                    })
                                    .when(edit.is_some() && self.m.error.is_none(), |d| {
                                        d.child(
                                            th::text(div(), t.text.xs)
                                                .text_color(c(t.fg.muted))
                                                .child("Intro guarda · Esc descarta"),
                                        )
                                    }),
                            ),
                    )
                    .into_any_element()
            }
        }
    }

    fn section(&self, g: Group, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let c = th::color;
        let rows: Vec<AnyElement> = FIELDS
            .iter()
            .filter(|f| f.group() == g)
            .map(|f| self.field_row(*f, cx))
            .collect();
        div()
            .w_full()
            .max_w(th::px(t.widths.palette + t.widths.term_list))
            .mx_auto()
            .pb(th::px(t.space.s5))
            .flex()
            .flex_col()
            .gap(th::px(t.space.s2))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_baseline()
                    .gap(th::px(t.space.s3))
                    .px(th::px(t.space.s1))
                    .child(
                        th::text(div(), t.text.lg)
                            .text_color(c(t.fg.primary))
                            .child(g.title()),
                    )
                    .child(
                        th::text(div(), t.text.sm)
                            .text_color(c(t.fg.muted))
                            .child(g.hint()),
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
                    .children(rows.into_iter().enumerate().map(|(i, r)| {
                        div()
                            .when(i > 0, |d| {
                                d.border_t(th::px(t.borders.hairline))
                                    .border_color(c(t.border.subtle))
                            })
                            .child(r)
                    })),
            )
            .into_any_element()
    }
}

/// Texto que produce una pulsación (letras, espacio, AltGr), o `None` si es una combinación de mando (Ctrl/Alt solos, Win).
fn typed(ev: &KeyDownEvent) -> Option<String> {
    let ks = &ev.keystroke;
    let m = &ks.modifiers;
    if m.platform || (m.control && !m.alt) || (m.alt && !m.control) {
        return None;
    }
    ks.key_char
        .as_ref()
        .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
        .cloned()
}

impl Render for SettingsView {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let c = th::color;
        let bar = self
            .scrollbar
            .get_or_insert_with(|| crate::scrollbar::ScrollbarState::new(cx))
            .clone();
        let sections: Vec<AnyElement> = Group::ALL.iter().map(|g| self.section(*g, cx)).collect();
        let scroll = div()
            .id("ajustes-scroll")
            .flex_1()
            .min_h(Pixels::ZERO)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .p(th::px(t.space.s5))
            .when(self.banner_visible(), |d| d.child(self.banner(cx)))
            .children(sections)
            .children(self.keys_children(cx))
            .children(self.tpl_children(cx))
            .children(self.tasks_children(cx))
            .children(self.layouts_children(cx));
        div()
            .id("ajustes-vista")
            .size_full()
            .flex()
            .flex_col()
            .bg(c(t.bg.base))
            .text_color(c(t.fg.primary))
            .font_family(crate::fonts::ui_family())
            .child(self.header(cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h(Pixels::ZERO)
                    .flex()
                    .flex_col()
                    .child(scroll)
                    .child(crate::scrollbar::scrollbar(
                        &bar,
                        self.scroll.clone(),
                        Axis::Vertical,
                    )),
            )
            .children(self.keys_footer(cx))
    }
}
