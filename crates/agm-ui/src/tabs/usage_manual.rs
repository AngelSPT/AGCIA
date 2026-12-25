//! Vistas especiales de `WorkspaceView`: Panel, «Uso de IA y trabajo» y manual.

use super::*;

/// Salir del Panel (pestaña de proyecto u otra vista) descarta la tarea y las
/// suscripciones. Volver al Panel no debe reabrir el monitor por sí solo.
fn panel_visibility(active: bool, overlay: bool, monitor: &mut Option<monitor::Monitor>) -> bool {
    let visible = active && !overlay;
    if !visible {
        *monitor = None;
    }
    visible
}

impl WorkspaceView {
    /// El área principal no muestra un proyecto: Panel o «Uso de IA y trabajo» (story 64).
    pub(super) fn special(&self) -> bool {
        self.panel_active
            || self.usage_active
            || self.manual_active
            || self.settings_active
            || self.search_active
            || self.opening_shown().is_some()
    }

    /// Story 94: la apertura en curso que ocupa el área principal (si no la tapa el Panel ni una vista especial).
    pub(super) fn opening_shown(&self) -> Option<u64> {
        self.opening_view
            .filter(|g| self.openings.get(*g).is_some())
            .filter(|_| !self.panel_active && !self.overlay_view())
    }

    /// Una vista especial (uso de IA, manual o ajustes) tapa al Panel y a los proyectos.
    pub(super) fn overlay_view(&self) -> bool {
        self.usage_active || self.manual_active || self.settings_active || self.search_active
    }

    /// Informa al driver de que el Panel se muestra u oculta (consulta inmediata al mostrarlo; sondeo solo mientras es visible).
    /// Cualquier cambio de pestaña (Panel o proyecto) cierra la vista de uso que estuviera encima (story 64).
    pub(super) fn set_panel_active(&mut self, on: bool, cx: &mut Context<Self>) {
        self.focus_gen += 1;
        self.opening_view = None; // cualquier cambio de pestaña sale de la apertura en curso (que sigue en la barra)
        let was_usage = self.usage_active;
        if was_usage {
            self.close_usage(cx);
        }
        self.close_manual(false, cx);
        self.close_settings(false, cx);
        self.close_search(false, true, cx);
        if self.panel_active == on {
            if was_usage && on {
                self.sync_panel_visible(cx); // el Panel vuelve a verse tras cerrar la vista de uso
            }
            return;
        }
        self.panel_active = on;
        self.sync_panel_visible(cx);
        if on {
            self.refresh_project_info();
        }
    }

    /// El driver del Panel solo sondea mientras el Panel es visible (y no está tapado por la vista de uso).
    /// Al pasar de oculto a visible, lanza una consulta puntual (`self.cfg.fg` -> `apply_fg`, sin temporizadores).
    pub(super) fn sync_panel_visible(&mut self, cx: &mut Context<Self>) {
        self.check_remote_project(cx);
        self.check_android_project(cx);
        let visible = panel_visibility(self.panel_active, self.overlay_view(), &mut self.monitor);
        if let Some(d) = &self.panel_driver {
            d.set_panel_visible(visible);
        }
        if visible && !self.panel_was_visible {
            self.refresh_panel_fg(cx);
        }
        self.panel_was_visible = visible;
    }

    /// Abre la vista «Uso de IA y trabajo» (menú «Archivo» o `Ctrl+Shift+U`); si ya está abierta, la cierra.
    pub(super) fn toggle_usage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.usage_active {
            self.close_usage(cx);
        } else {
            self.open_usage(window, cx);
        }
    }

    pub(super) fn open_usage(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.confirm.is_some() {
            return;
        }
        let Some(pc) = &self.cfg.panel else {
            self.notice = Some("Sin helper de WSL: no hay datos de uso de IA".into());
            cx.notify();
            return;
        };
        self.palette = None; // un solo modal a la vez
        if self.usage.is_none() {
            let view = cx.new(|_| {
                UsageView::new(
                    pc.pool.clone(),
                    pc.distro.clone(),
                    self.cfg.log.clone(),
                    self.ws.usage.as_ref(),
                )
            });
            self._usage_sub = Some(
                cx.subscribe(&view, |this, v, ev: &UsageEvent, cx| match ev {
                    UsageEvent::Close => this.close_usage(cx),
                    UsageEvent::Prefs => {
                        this.ws.usage = Some(v.read(cx).prefs());
                        this.save_soon(cx);
                    }
                }),
            );
            self.usage = Some(view);
        }
        self.close_manual(false, cx); // Story 67: una sola vista especial a la vez
        self.close_settings(false, cx);
        self.close_search(false, true, cx);
        self.usage_active = true;
        self.sync_panel_visible(cx);
        let on = window.is_window_active();
        if let Some(v) = self.usage.clone() {
            let projects = self.work_projects();
            v.update(cx, |v, cx| v.open(on, projects, cx));
        }
        self.focus_pending = true;
        cx.notify();
    }

    /// Story 67 (FR-49): abre el manual de usuario en su vista especial. Con la vista ya abierta no se duplica: solo se enfoca.
    /// `prev` = quién tenía el foco antes (Esc/× lo devuelven ahí).
    pub(super) fn open_manual(&mut self, prev: Restore, cx: &mut Context<Self>) {
        if self.confirm.is_some() {
            return;
        }
        self.palette = None; // un solo modal a la vez
        if !self.manual_active {
            self.manual_prev = prev;
            self.close_usage(cx);
            self.close_settings(false, cx);
            self.close_search(false, true, cx);
        }
        if self.manual.is_none() {
            let view = cx.new(ManualView::new);
            self._manual_sub = Some(cx.subscribe(
                &view,
                |this, _v, ev: &ManualEvent, cx| match ev {
                    // Esc (sin el campo de búsqueda enfocado): cierra la vista y devuelve el foco
                    ManualEvent::Close => this.close_manual(true, cx),
                },
            ));
            self.manual = Some(view);
        }
        (self.cfg.log)("manual: abierto".to_string());
        self.manual_active = true;
        self.sync_panel_visible(cx);
        self.focus_pending = true;
        cx.notify();
    }

    /// Cierra el manual. `restore`: devolver el foco a quien lo tenía (Esc, ×); un cambio de pestaña lo decide por sí mismo.
    pub(super) fn close_manual(&mut self, restore: bool, cx: &mut Context<Self>) {
        if !self.manual_active {
            return;
        }
        self.manual_active = false;
        (self.cfg.log)("manual: cerrado".to_string());
        self.sync_panel_visible(cx);
        self.focus_pending = true;
        if restore {
            let to = self.manual_prev;
            self.restore = to;
            self.focus_now(to, cx);
        }
        cx.notify();
    }

    /// Proyectos abiertos en AGCIA para el tab «Trabajo» (story 65): su raíz (WSL o Windows) y su nombre visible.
    fn work_projects(&self) -> Vec<agm_core::work::WorkProject> {
        let Some(tc) = &self.cfg.tree else {
            return vec![];
        };
        self.ws
            .tabs
            .iter()
            .filter_map(|t| {
                (tc.root_for)(t).map(|root| agm_core::work::WorkProject {
                    name: t.project.clone(),
                    root,
                })
            })
            .collect()
    }

    /// Cierra la vista de uso: cancela su petición y suelta su temporizador (cerrada = 0 wakeups, S108) y vuelve al área anterior.
    pub(super) fn close_usage(&mut self, cx: &mut Context<Self>) {
        if !self.usage_active {
            return;
        }
        self.usage_active = false;
        if let Some(v) = self.usage.clone() {
            v.update(cx, |v, cx| v.close(cx));
        }
        self.sync_panel_visible(cx);
        self.focus_pending = true;
        cx.notify();
    }

    /// Envía las raíces de proyecto y la pestaña propietaria de cada terminal tmux.
    pub(super) fn sync_projects(&self) {
        if let Some(d) = &self.panel_driver {
            let pane_projects = self
                .ws
                .tabs
                .iter()
                .zip(&self.views)
                .flat_map(|(tab, group)| {
                    group
                        .panes
                        .values()
                        .map(|pane| (pane.session.clone(), tab.session.clone()))
                })
                .collect();
            d.set_projects_with_panes(
                self.ws
                    .tabs
                    .iter()
                    .map(|t| ProjectRoot {
                        id: t.session.clone(),
                        path: if t.cwd.is_empty() {
                            t.origin.clone()
                        } else {
                            t.cwd.clone()
                        },
                    })
                    .collect(),
                pane_projects,
            );
        }
    }
}

#[cfg(test)]
mod monitor_lifecycle {
    use super::{monitor::Monitor, panel_visibility};

    #[test]
    fn leaving_for_a_project_or_an_overlay_drops_the_monitor_until_reopened() {
        for (active, overlay) in [(false, false), (true, true), (false, true)] {
            let mut monitor = Some(Monitor::default());
            assert!(panel_visibility(true, false, &mut monitor));
            assert!(monitor.is_some());
            assert!(!panel_visibility(active, overlay, &mut monitor));
            assert!(monitor.is_none());
            assert!(panel_visibility(true, false, &mut monitor));
            assert!(monitor.is_none());
        }
    }
}
