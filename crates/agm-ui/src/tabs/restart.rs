//! Reinicio de un panel (story 24).

use super::*;

impl WorkspaceView {
    /// Story 24: recrea el panel `id` de la pestaña activa (su sesión terminó o no se pudo abrir); la sesión tmux se
    /// reengancha o se crea con el mismo nombre.
    pub(crate) fn restart_pane(
        &mut self,
        id: agm_core::layout::PaneId,
        resume: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let a = self.ws.active;
        let Some(tab) = self.ws.tabs.get(a).cloned() else {
            return;
        };
        let Some(p) = self.views.get(a).and_then(|tp| tp.panes.get(&id)) else {
            return;
        };
        let first_args = if resume {
            let Some(args) = p
                .conversation_id
                .as_deref()
                .and_then(|sid| p.kind.resume_args(sid))
            else {
                self.open_history(window, cx);
                return;
            };
            args
        } else {
            Vec::new()
        };
        let pane_tab = Tab {
            session: p.session.clone(),
            cmd: panes::cmd_for(p.kind, &self.cfg.cmd),
            layout: None,
            file: None,
            first_args,
            ..tab
        };
        (self.cfg.log)(format!(
            "panel {id}: reiniciar sesion={} continuar={resume}",
            pane_tab.session
        ));
        // S47: si tmux conserva el panel muerto, relanzar su proceso en la misma vista.
        if p.view.read(cx).dead_in_tmux() {
            let view = p.view.clone();
            let nonce = agm_core::empty::new_nonce();
            let n2 = nonce.clone();
            view.update(cx, |v, cx| v.begin_respawn(n2, resume, cx));
            let f = self.cfg.respawn.clone();
            cx.spawn(async move |this, cx| {
                let launch = nonce.clone();
                let ok = cx
                    .background_executor()
                    .spawn(async move {
                        f(
                            &pane_tab.session,
                            &pane_tab.cmd,
                            resume,
                            &pane_tab.first_args,
                            &launch,
                        )
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    // La pestaña pudo cambiar de posición o el panel pudo cerrarse durante la llamada.
                    let Some(pane) = this
                        .views
                        .iter_mut()
                        .find_map(|tp| tp.panes.get_mut(&id).filter(|p| p.view == view))
                    else {
                        return;
                    };
                    if view.read(cx).launch_nonce() != nonce {
                        return;
                    }
                    view.update(cx, |v, cx| v.finish_respawn(ok, cx));
                    if ok && !resume {
                        if pane.conversation_id.take().is_some() {
                            this.save_now();
                            cx.notify();
                        }
                        this.capture_conversations(cx);
                    }
                });
            })
            .detach();
            self.restore = Restore::Terminal;
            self.focus_pending = true;
            cx.notify();
            return;
        }
        // Si se perdió tmux, el mismo ID viaja al nuevo terminal. Solo «Nueva» borra la referencia.
        if resume {
            (self.cfg.mark_restored)(std::slice::from_ref(&pane_tab.session));
        }
        let view = Self::new_term(
            (self.cfg.make_term)(&pane_tab),
            self.gate.clone(),
            window,
            cx,
        );
        if let Some(p) = self.views[a].panes.get_mut(&id) {
            p.view = view;
            p.started = false;
            if !resume && p.conversation_id.take().is_some() {
                self.save_now();
            }
        }
        self.ensure_started(cx);
        // QA 24 D4: el terminal nuevo recibe el foco.
        self.restore = Restore::Terminal;
        self.focus_pending = true;
        cx.notify();
    }
}
