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
        let pane_tab = Tab {
            session: p.session.clone(),
            cmd: panes::cmd_for(p.kind, &self.cfg.cmd),
            layout: None,
            file: None,
            first_args: Vec::new(), // S328: nunca se hereda
            ..tab
        };
        (self.cfg.log)(format!(
            "panel {id}: reiniciar sesion={} continuar={resume}",
            pane_tab.session
        ));
        // S47: el panel murió pero tmux lo conserva con su salida: `respawn-pane -k` relanza el proceso en el mismo panel
        // (la vista y su rejilla siguen; la banda se oculta). El hilo de fondo evita bloquear la UI con `wsl.exe`.
        if p.view.read(cx).dead_in_tmux() {
            let view = p.view.clone();
            let nonce = agm_core::empty::new_nonce();
            let n2 = nonce.clone();
            view.update(cx, |v, cx| v.begin_respawn(n2, cx));
            let (f, session, cmd) = (
                self.cfg.respawn.clone(),
                pane_tab.session.clone(),
                pane_tab.cmd.clone(),
            );
            cx.background_executor()
                .spawn(async move { f(&session, &cmd, resume, &nonce) })
                .detach();
            self.restore = Restore::Terminal;
            self.focus_pending = true;
            cx.notify();
            return;
        }
        // «Continuar»: la sesión se recrea con `claude --continue` (como tras reiniciar WSL, story 11); «Nueva»: `claude` limpio.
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
        }
        self.ensure_started(cx);
        // QA 24 D4: el terminal nuevo recibe el foco.
        self.restore = Restore::Terminal;
        self.focus_pending = true;
        cx.notify();
    }
}
