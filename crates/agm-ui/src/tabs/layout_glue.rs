//! Plantillas de layout en `WorkspaceView` (story 163, FR-111, S333; architecture §18.2):
//!
//! - «Guardar layout como plantilla» (`Cmd::SaveLayout`): abre [`LayoutSaveView`] con la estructura actual y campos
//!   opcionales de comando inicial para cada panel `bash`.
//! - «Aplicar plantilla de layout: …» (`Cmd::ApplyLayout(i)` o desde Ajustes): abre [`LayoutApplyView`] para elegir
//!   entre abrir otra pestaña de la misma carpeta (`open_folder_in`) o reemplazar la pestaña actual (exige confirmación
//!   antes de matar sus sesiones vivas). Siempre crea sesiones tmux con nombres frescos.
use super::*;
use crate::layout_modals::{
    ApplyTarget, LayoutApplyEvent, LayoutApplyModel, LayoutApplyView, LayoutSaveEvent,
    LayoutSaveModel, LayoutSaveView,
};
use agm_core::library::LayoutTpl;

pub(super) struct LayoutSaveSlot {
    view: Entity<LayoutSaveView>,
    pub(super) session: String,
    _guard: ModalGuard,
    _sub: Subscription,
}

pub(super) struct LayoutApplySlot {
    view: Entity<LayoutApplyView>,
    pub(super) session: String,
    _guard: ModalGuard,
    _sub: Subscription,
}

impl WorkspaceView {
    fn layout_scope(&self) -> Option<String> {
        if self.special() {
            return None;
        }
        self.ws
            .tabs
            .get(self.ws.active)
            .map(|t| t.origin_or_cwd().to_string())
    }

    /// Nombres de las plantillas de layout aplicables (globales + del proyecto), en el orden de `Library::layouts_for`.
    pub(super) fn layout_names(&self) -> Vec<String> {
        let (Some(lib), scope) = (&self.cfg.library, self.layout_scope()) else {
            return vec![];
        };
        lib.snapshot()
            .layouts_for(scope.as_deref())
            .into_iter()
            .map(|l| l.name.clone())
            .collect()
    }

    pub(super) fn open_save_layout(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.special() || self.confirm.is_some() {
            return;
        }
        let Some(lib) = self.cfg.library.clone() else {
            self.notice = Some("No hay biblioteca de plantillas (sin carpeta de estado)".into());
            cx.notify();
            return;
        };
        let (Some(tab), Some(tp)) = (
            self.ws.tabs.get(self.ws.active).cloned(),
            self.views.get(self.ws.active),
        ) else {
            return;
        };
        self.palette = None;
        self.history = None;
        self.file_menu = None;
        self.help_menu = None;
        self.prev_focus = self.focus_kind(window, cx);

        let project_path = tab.origin_or_cwd().to_string();
        let project_name = file_menu::display_name(&project_path);
        let model = LayoutSaveModel::new(tp.export(), project_name, true);
        let view = cx.new(|_| LayoutSaveView::new(model, lib, Some(project_path)));
        let weak = view.downgrade();
        let sink: ModalSink = std::rc::Rc::new(move |t: ModalText<'_>, cx: &mut App| {
            let _ = weak.update(cx, |v, cx| match t {
                ModalText::Commit(s) => v.commit(s, cx),
                ModalText::Preedit(s) => v.preedit(s, cx),
            });
        });
        let _guard = self.gate.block_with(sink);
        let _sub = cx.subscribe(&view, |this, _v, ev: &LayoutSaveEvent, cx| {
            this.layout_save = None;
            this.restore = this.prev_focus;
            this.focus_pending = true;
            this.focus_now(this.prev_focus, cx);
            if let LayoutSaveEvent::Saved {
                name,
                project_scope,
            } = ev
            {
                let scope_lbl = if *project_scope {
                    "de este proyecto"
                } else {
                    "global"
                };
                (this.cfg.log)(format!("layout: plantilla «{name}» guardada ({scope_lbl})"));
                this.notice = Some(format!(
                    "Plantilla de layout «{name}» guardada ({scope_lbl})"
                ));
            }
            cx.notify();
        });
        self.layout_save = Some(LayoutSaveSlot {
            view,
            session: tab.session,
            _guard,
            _sub,
        });
        self.focus_pending = true;
        cx.notify();
    }

    pub(super) fn open_apply_layout_idx(
        &mut self,
        i: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(lib), scope) = (&self.cfg.library, self.layout_scope()) else {
            return;
        };
        let Some(tpl) = lib
            .snapshot()
            .layouts_for(scope.as_deref())
            .get(i)
            .map(|t| (*t).clone())
        else {
            (self.cfg.log)(format!("layout: índice {i} ya no existe; ignorado"));
            return;
        };
        self.open_apply_layout_tpl(tpl, window, cx);
    }

    pub(super) fn open_apply_layout_by_name(
        &mut self,
        name: &str,
        project_scope: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(lib), scope) = (&self.cfg.library, self.layout_scope()) else {
            return;
        };
        let target_scope = project_scope.then_some(scope.as_deref()).flatten();
        let Some(tpl) = lib.snapshot().layout(name, target_scope).cloned() else {
            self.notice = Some(format!("La plantilla de layout «{name}» ya no existe"));
            cx.notify();
            return;
        };
        self.open_apply_layout_tpl(tpl, window, cx);
    }

    fn open_apply_layout_tpl(&mut self, tpl: LayoutTpl, window: &Window, cx: &mut Context<Self>) {
        if self.special() || self.confirm.is_some() {
            return;
        }
        if agm_core::layout::Layout::import(&tpl.layout).is_none() {
            self.notice = Some("La plantilla de layout no es válida".into());
            cx.notify();
            return;
        }
        let (Some(tab), Some(tp)) = (
            self.ws.tabs.get(self.ws.active).cloned(),
            self.views.get(self.ws.active),
        ) else {
            return;
        };
        self.palette = None;
        self.history = None;
        self.file_menu = None;
        self.help_menu = None;
        self.prev_focus = self.focus_kind(window, cx);

        let current_sessions = tp.panes.len().max(1);
        let current_alive = tp
            .panes
            .values()
            .filter(|p| !p.view.read(cx).dead_in_tmux())
            .count();
        let model = LayoutApplyModel::new(
            tpl,
            file_menu::display_name(tab.origin_or_cwd()),
            title(&tab),
            current_sessions,
            current_alive,
        );
        let view = cx.new(|_| LayoutApplyView::new(model));
        let _guard = self.gate.block();
        let tab_session = tab.session.clone();
        let _sub = cx.subscribe_in(
            &view,
            window,
            move |this, _v, ev: &LayoutApplyEvent, window, cx| {
                this.layout_apply = None;
                this.restore = this.prev_focus;
                this.focus_pending = true;
                this.focus_now(this.prev_focus, cx);
                match ev {
                    LayoutApplyEvent::Cancel => {
                        (this.cfg.log)("layout: aplicación cancelada".into());
                    }
                    LayoutApplyEvent::Apply { tpl, target } => {
                        this.apply_layout_target(
                            tab_session.clone(),
                            tpl.clone(),
                            *target,
                            window,
                            cx,
                        );
                    }
                }
                cx.notify();
            },
        );
        self.layout_apply = Some(LayoutApplySlot {
            view,
            session: tab.session,
            _guard,
            _sub,
        });
        self.focus_pending = true;
        cx.notify();
    }

    fn apply_layout_target(
        &mut self,
        tab_session: String,
        tpl: LayoutTpl,
        target: ApplyTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let live_fn = self.cfg.live.clone();
        cx.spawn_in(window, async move |this, cx| {
            let live = cx.background_executor().spawn(async move { live_fn() }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(tab_idx) = this.ws.tabs.iter().position(|t| t.session == tab_session)
                else {
                    return;
                };
                let tab = this.ws.tabs[tab_idx].clone();
                let mut used = this.reserved_pane_sessions();

                match target {
                    ApplyTarget::NewTab => {
                        let distro = this
                            .cfg
                            .panel
                            .as_ref()
                            .map(|p| p.distro.clone())
                            .unwrap_or_default();
                        let mut extra = used.clone();
                        for l in &live {
                            if !extra.contains(&l.name) {
                                extra.push(l.name.clone());
                            }
                        }
                        let input = tab.origin_or_cwd().to_string();
                        let opened = this
                            .ws
                            .open_folder_in(&distro, &input, panes::SHELL_CMD, &live, &extra)
                            .or_else(|_| {
                                this.ws.open_folder_in(
                                    &distro,
                                    &tab.cwd,
                                    panes::SHELL_CMD,
                                    &live,
                                    &extra,
                                )
                            });
                        let new_idx = match opened {
                            Ok(i) => i,
                            Err(e) => {
                                this.notice = Some(e);
                                cx.notify();
                                return;
                            }
                        };
                        let new_tab = this.ws.tabs[new_idx].clone();
                        let gate = this.gate.clone();
                        let make = &this.cfg.make_term;
                        let Some((tp, init_cmds)) = TabPanes::from_state(
                            &tpl.layout,
                            &tpl.cmds,
                            &new_tab,
                            &this.cfg.cmd,
                            &mut used,
                            &live,
                            |pt| Self::new_term(make(pt), gate.clone(), window, cx),
                        ) else {
                            this.ws.close(new_idx);
                            this.notice = Some("La plantilla de layout no es válida".into());
                            cx.notify();
                            return;
                        };
                        let sess = tp
                            .primary_session()
                            .unwrap_or_else(|| new_tab.session.clone());
                        this.ws.tabs[new_idx].session = sess.clone();
                        this.views.push(tp);
                        for (eid, cmd) in init_cmds {
                            this.pending_tasks.insert(
                                eid,
                                agm_core::tasks::Task {
                                    name: String::new(),
                                    command: cmd,
                                    dir: None,
                                    key: None,
                                },
                            );
                        }
                        this.set_panel_active(false, cx);
                        this.refresh_tasks_for_session(&sess, false, false, cx);
                        (this.cfg.log)(format!(
                            "layout: aplicada «{}» en nueva pestaña sesion={sess} paneles={}",
                            tpl.name,
                            this.views[new_idx].layout.len()
                        ));
                        this.notice = None;
                        this.restore = Restore::Terminal;
                        this.changed(cx);
                    }
                    ApplyTarget::ReplaceCurrent => {
                        let gate = this.gate.clone();
                        let make = &this.cfg.make_term;
                        let Some((tp, init_cmds)) = TabPanes::from_state(
                            &tpl.layout,
                            &tpl.cmds,
                            &tab,
                            &this.cfg.cmd,
                            &mut used,
                            &live,
                            |pt| Self::new_term(make(pt), gate.clone(), window, cx),
                        ) else {
                            this.notice = Some("La plantilla de layout no es válida".into());
                            cx.notify();
                            return;
                        };
                        let old_tp = std::mem::replace(&mut this.views[tab_idx], tp);
                        for p in old_tp.panes.values() {
                            this.pending_tasks.remove(&p.view.entity_id());
                        }
                        let old_sessions = old_tp.sessions();
                        drop(old_tp);
                        let c = sessions::close_sessions(
                            &this.cfg.tracker,
                            old_sessions.clone(),
                            this.cfg.kill.clone(),
                        );
                        for r in c.rejected {
                            (this.cfg.log)(format!(
                                "kill-session: nombre no válido {r:?}; no se mata nada con él"
                            ));
                        }
                        let new_sess = this.views[tab_idx]
                            .primary_session()
                            .unwrap_or_else(|| tab.session.clone());
                        if new_sess != tab.session {
                            this.ws.tabs[tab_idx].session = new_sess.clone();
                            this.rekey_tab_session(&tab.session, new_sess.clone());
                        }
                        for (eid, cmd) in init_cmds {
                            this.pending_tasks.insert(
                                eid,
                                agm_core::tasks::Task {
                                    name: String::new(),
                                    command: cmd,
                                    dir: None,
                                    key: None,
                                },
                            );
                        }
                        this.set_panel_active(false, cx);
                        if this.ws.active != tab_idx {
                            this.ws.activate(tab_idx);
                        }
                        (this.cfg.log)(format!(
                            "layout: aplicada «{}» en pestaña actual sesion={new_sess} paneles={} cerradas={old_sessions:?}",
                            tpl.name,
                            this.views[tab_idx].layout.len()
                        ));
                        this.notice = None;
                        this.restore = Restore::Terminal;
                        this.changed(cx);
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn layout_save_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        match self.layout_save.as_ref().map(|s| s.view.clone()) {
            Some(v) => v.update(cx, |v, cx| v.key(ev, cx)),
            None => false,
        }
    }

    pub(super) fn layout_apply_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        match self.layout_apply.as_ref().map(|s| s.view.clone()) {
            Some(v) => v.update(cx, |v, cx| v.key(ev, cx)),
            None => false,
        }
    }

    pub(super) fn layout_save_view(&self) -> Option<Entity<LayoutSaveView>> {
        self.layout_save.as_ref().map(|s| s.view.clone())
    }

    pub(super) fn layout_apply_view(&self) -> Option<Entity<LayoutApplyView>> {
        self.layout_apply.as_ref().map(|s| s.view.clone())
    }
}
