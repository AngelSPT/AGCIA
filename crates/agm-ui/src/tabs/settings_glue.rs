//! Vista especial «Ajustes» en `WorkspaceView` (story 104, FR-83; S215): abrir/cerrar, aplicar cada cambio al instante y
//! encolarlo en el `ConfigWriter`. Mismo patrón que el manual (vista única, pestaña propia, `Esc`/`×` vuelven).

use super::*;
use crate::settings_view::model::{Field, ProjectCtx};
use agm_core::settings::{self, SettingValue};

impl WorkspaceView {
    /// Abre «Ajustes» (menú «Archivo» o paleta). Con la vista ya abierta no se duplica: solo se enfoca.
    /// `prev` = quién tenía el foco antes (Esc/× lo devuelven ahí).
    pub(super) fn open_settings(&mut self, prev: Restore, cx: &mut Context<Self>) {
        if self.confirm.is_some() {
            return;
        }
        self.palette = None; // un solo modal a la vez
        if !self.settings_active {
            self.settings_prev = prev;
            self.close_usage(cx);
            self.close_manual(false, cx);
            self.close_search(false, true, cx);
        }
        // Lo guardado en este arranque llega al archivo antes de releerlo (así la vista refleja la verdad del disco, incluidas
        // las ediciones a mano y los avisos actuales).
        if let Some(sc) = &self.cfg.settings {
            sc.writer.flush(std::time::Duration::from_millis(500));
        }
        let (cfg, issues) = match &self.cfg.settings {
            Some(sc) => settings::load_config_checked(&sc.dir),
            None => Default::default(),
        };
        match self.settings.clone() {
            Some(v) => v.update(cx, |v, cx| v.reload(&cfg, issues, cx)),
            None => {
                let view = cx.new(|_| SettingsView::new(&cfg, issues));
                let ws = cx.entity().downgrade();
                self._settings_sub = Some(cx.subscribe(
                    &view,
                    move |this, _v, ev: &SettingsEvent, cx| match ev {
                        SettingsEvent::Close => this.close_settings(true, cx),
                        SettingsEvent::Change(f, v) => this.apply_setting(*f, v, cx),
                        SettingsEvent::Keys(map, changes) => this.apply_keys(map, changes, cx),
                        SettingsEvent::SaveTasks {
                            bytes,
                            expect_sha256,
                        } => {
                            this.save_tasks_from_settings(bytes.clone(), expect_sha256.clone(), cx)
                        }
                        SettingsEvent::RunTask(i) => {
                            let i = *i;
                            let ws = ws.clone();
                            this.close_settings(false, cx);
                            if let Some(w) = cx.windows().into_iter().next() {
                                cx.defer(move |cx| {
                                    let _ = w.update(cx, |_root, window, cx| {
                                        let _ = ws.update(cx, |this, cx| {
                                            this.trigger_task(i, window, cx)
                                        });
                                    });
                                });
                            }
                        }
                        SettingsEvent::RevokeTaskTrust => this.revoke_task_trust(cx),
                        SettingsEvent::ApplyLayout { name, project } => {
                            let name = name.clone();
                            let project = *project;
                            let ws = ws.clone();
                            this.close_settings(false, cx);
                            if let Some(w) = cx.windows().into_iter().next() {
                                cx.defer(move |cx| {
                                    let _ = w.update(cx, |_root, window, cx| {
                                        let _ = ws.update(cx, |this, cx| {
                                            this.open_apply_layout_by_name(
                                                &name, project, window, cx,
                                            )
                                        });
                                    });
                                });
                            }
                        }
                    },
                ));
                self.settings = Some(view);
            }
        }
        // Story 124: el proyecto activo (el de la pestaña que abre Ajustes) para «Patrones de este proyecto».
        let project = self.active_root().map(|r| ProjectCtx::of(&r));
        // Story 156: biblioteca de plantillas y su ámbito de proyecto; story 163: layout de la pestaña activa.
        let (lib, lib_project) = (
            self.cfg.library.clone(),
            project.as_ref().map(|p| p.path.clone()),
        );
        let active_layout = (!self.panel_active
            && !self.usage_active
            && !self.manual_active
            && !self.search_active
            && self.opening_shown().is_none())
        .then(|| self.views.get(self.ws.active).map(TabPanes::export))
        .flatten();
        if let Some(v) = self.settings.clone() {
            v.update(cx, |v, cx| v.set_project(project, &cfg, cx));
            v.update(cx, |v, cx| {
                v.set_library(lib, lib_project, active_layout, cx)
            });
        }
        // Story 162: tareas y sugerencias del proyecto activo
        self.load_settings_tasks(cx);
        if self.cfg.settings.is_none() {
            self.set_settings_error(Some("no hay carpeta de configuración".into()), cx);
        }
        (self.cfg.log)("ajustes: abierto".to_string());
        self.settings_active = true;
        self.sync_panel_visible(cx);
        self.focus_pending = true;
        cx.notify();
    }

    /// Cierra «Ajustes». `restore`: devolver el foco a quien lo tenía (Esc, ×); un cambio de pestaña lo decide por sí mismo.
    pub(super) fn close_settings(&mut self, restore: bool, cx: &mut Context<Self>) {
        if !self.settings_active {
            return;
        }
        self.settings_active = false;
        (self.cfg.log)("ajustes: cerrado".to_string());
        self.sync_panel_visible(cx);
        self.focus_pending = true;
        if restore {
            let to = self.settings_prev;
            self.restore = to;
            self.focus_now(to, cx);
        }
        cx.notify();
    }

    fn set_settings_error(&mut self, e: Option<String>, cx: &mut Context<Self>) {
        if let Some(v) = self.settings.clone() {
            v.update(cx, |v, cx| v.set_save_error(e, cx));
        }
    }

    /// Story 112 (FR-88): alterna «No molestar» desde la barra de estado o la paleta (mismo camino que Ajustes: estado global,
    /// guardado en `config.toml`, y el interruptor de Ajustes si está abierta).
    pub(super) fn toggle_dnd(&mut self, cx: &mut Context<Self>) {
        let v = !crate::settings_view::dnd();
        self.apply_setting(Field::Dnd, &SettingValue::Bool(v), cx);
        if let Some(s) = self.settings.clone() {
            s.update(cx, |s, cx| s.sync_dnd(v, cx));
        }
        cx.notify();
    }

    /// Un ajuste cambió: se aplica ya (sin reiniciar) y se guarda.
    pub(super) fn apply_setting(&mut self, f: Field, v: &SettingValue, cx: &mut Context<Self>) {
        match (f, v) {
            (Field::Theme, SettingValue::Str(name)) => {
                if let Some(id) = settings::theme_from_name(name) {
                    th::set_theme(id, cx);
                }
            }
            (Field::Cmd, SettingValue::Str(c)) => self.cfg.cmd = c.clone(),
            (Field::Wrap, SettingValue::Bool(b)) => crate::code_view::set_wrap_code_pref(*b),
            (Field::Dnd, SettingValue::Bool(b)) => crate::settings_view::set_dnd(*b),
            (Field::PasteConfirm, SettingValue::Bool(b)) => {
                crate::settings_view::set_paste_confirm(*b)
            }
            // Story 114: rigen al instante en todos los árboles (cada `TreeView` ve el cambio de generación al pintar).
            (Field::HideIgnored, SettingValue::Bool(b)) => {
                crate::tree_view::filter::set_hide_ignored(*b);
            }
            (Field::HiddenPatterns, SettingValue::List(l)) => {
                crate::tree_view::filter::set_patterns(l);
            }
            // Story 124: solo cambia la lista del proyecto activo; su clave de guardado es `projects:<ruta>`.
            (Field::ProjectPatterns, SettingValue::List(l)) => {
                let Some(p) = self.settings.as_ref().and_then(|s| s.read(cx).project()) else {
                    return;
                };
                crate::tree_view::filter::set_project_patterns(&p.fold, l);
                (self.cfg.log)(format!("ajustes: patrones de {} guardados", p.name));
                let v = if l.is_empty() {
                    SettingValue::Unset
                } else {
                    v.clone()
                };
                self.persist_setting_key(&p.save_key, &v, cx);
                return;
            }
            // cwd, socket, sesión y distro rigen al abrir la próxima ventana: aquí solo se guardan
            _ => {}
        }
        (self.cfg.log)(format!("ajustes: {} guardado", f.key()));
        self.persist_setting_key(f.key(), v, cx);
    }

    /// Abre Ajustes con «Patrones de este proyecto» en edición (menú del vacío del árbol, story 124).
    pub(super) fn edit_project_patterns(&mut self, prev: Restore, cx: &mut Context<Self>) {
        self.open_settings(prev, cx);
        if let Some(v) = self.settings.clone() {
            v.update(cx, |v, cx| v.edit_project_patterns(cx));
        }
    }

    /// Story 107: atajos reasignados desde Ajustes. La tabla efectiva rige YA (menús, paleta y teclado leen de ella) y cada
    /// cambio se guarda en `[keys]` (`None` = quitar la clave: vuelve al defecto).
    pub(super) fn apply_keys(
        &mut self,
        map: &agm_core::shortcuts::KeyMap,
        changes: &[(&'static str, Option<String>)],
        cx: &mut Context<Self>,
    ) {
        agm_core::shortcuts::set_active(map.clone());
        let mut err = None;
        for (id, v) in changes {
            let key = format!("keys.{id}");
            (self.cfg.log)(format!(
                "ajustes: atajo {id} = {}",
                v.as_deref().unwrap_or("(por defecto)")
            ));
            err = self.persist_key(&key, v.as_deref(), cx).or(err);
        }
        self.set_settings_error(err, cx);
        self.refresh_all_tasks(true, cx);
        cx.notify();
    }

    /// Como `persist_setting`, para una clave de `[keys]`. Devuelve el error a mostrar.
    fn persist_key(
        &mut self,
        key: &str,
        v: Option<&str>,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let sc = match &self.cfg.settings {
            None => return Some("no hay carpeta de configuración".to_string()),
            Some(sc) => sc,
        };
        if let Some(i) = settings::load_config_checked(&sc.dir)
            .1
            .into_iter()
            .find(|i| i.key == settings::CONFIG_FILE)
        {
            let e = format!(
                "{i}. Corrige el archivo y vuelve a abrir Ajustes; el cambio rige hasta cerrar AGCIA"
            );
            (self.cfg.log)(format!("ajustes: no se guardó {key}: {e}"));
            return Some(e);
        }
        sc.writer.submit(
            key,
            match v {
                Some(c) => SettingValue::Str(c.to_string()),
                None => SettingValue::Unset,
            },
        );
        None
    }

    /// Encola el guardado. Si `config.toml` tiene la sintaxis rota NO se toca (el usuario lo está editando): el cambio rige
    /// hasta cerrar la app y la vista lo dice.
    fn persist_setting_key(&mut self, key: &str, v: &SettingValue, cx: &mut Context<Self>) {
        let err = match &self.cfg.settings {
            None => Some("no hay carpeta de configuración".to_string()),
            Some(sc) => {
                let broken = settings::load_config_checked(&sc.dir)
                    .1
                    .into_iter()
                    .find(|i| i.key == settings::CONFIG_FILE);
                match broken {
                    Some(i) => Some(format!(
                        "{i}. Corrige el archivo y vuelve a abrir Ajustes; el cambio rige hasta cerrar AGCIA"
                    )),
                    None => {
                        sc.writer.submit(key, v.clone());
                        None
                    }
                }
            }
        };
        if let Some(e) = &err {
            (self.cfg.log)(format!("ajustes: no se guardó {key}: {e}"));
        }
        self.set_settings_error(err, cx);
    }

    /// Puerta de teclado de la ventana: con «Ajustes» abierto las teclas son suyas (campos, edición de texto); solo pasan a
    /// `on_key` abrir carpeta, los menús «Archivo»/«Ayuda», el menú del sistema, «Uso de IA» (Ctrl+Shift+U, story 106) y el cambio de pestaña.
    /// Los atajos de proyecto (dividir, cerrar panel…) NO deben actuar sobre una pestaña que no se ve.
    pub(super) fn on_key_gate(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let modal = self.confirm.is_some()
            || self.diag_ui.guard.is_some()
            || self.git_review.is_some()
            || self.help_menu.is_some()
            || self.file_menu.is_some()
            || self.palette.is_some()
            || self.history.is_some()
            || self.ask.is_some()
            || self.send_to.is_some()
            || self.queue_ed.is_some()
            || self.task_run.is_some()
            || self.layout_save.is_some()
            || self.layout_apply.is_some()
            || self.rename.is_some()
            || self.tab_menu.is_some();
        // Story 107: grabando un atajo, TODAS las teclas (incluidos los atajos de AGCIA) son de la vista de Ajustes.
        if self.settings_active && !modal {
            if let Some(v) = self.settings.clone().filter(|v| v.read(cx).recording()) {
                v.update(cx, |v, cx| v.key(ev, cx));
                cx.stop_propagation();
                return;
            }
        }
        // Story 107: atajos reasignados. Una pulsación que es el atajo nuevo de un comando se trata como su atajo por defecto
        // (así actúan todas las guardas de foco/ámbito de `on_key`); el chord por defecto de un comando que se movió ya no hace nada.
        let remapped = crate::keys::remap_event(ev);
        if remapped
            .as_ref()
            .is_some_and(|e| e.keystroke.key.is_empty())
            && crate::keys::swallow_freed(&ev.keystroke)
        {
            cx.stop_propagation(); // QA 107: el Ctrl+Mayús+letra liberado no llega a la PTY como ^letra
        }
        let ev = remapped.as_ref().unwrap_or(ev);
        if !self.settings_active || modal {
            return self.on_key(ev, window, cx);
        }
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        let key = ks.key.as_str();
        let ctrl_nav = m.control
            && !m.alt
            && !m.platform
            && matches!(
                (key, m.shift),
                ("t", true)
                    | ("o", true)
                    | ("pageup", false)
                    | ("pagedown", false)
                    | ("tab", _)
                    | ("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9", false)
            );
        let menus = (key == "f1" && !m.control && !m.alt && !m.shift && !m.platform)
            || (matches!(key, "f" | "h") && m.alt && !m.control && !m.shift && !m.platform)
            || (key == "u" && m.control && m.shift && !m.alt && !m.platform);
        if ctrl_nav || menus || crate::window_frame::is_system_menu_chord(ks) {
            return self.on_key(ev, window, cx);
        }
        if let Some(v) = self.settings.clone() {
            if v.update(cx, |v, cx| v.key(ev, cx)) {
                cx.stop_propagation();
            }
        }
    }
}
