//! Story 154 (v1.9, FR-105, S327/S328): cableado del selector «Historial de sesiones» con el espacio de trabajo.
//!
//! Abrirlo (Ctrl+Shift+A, comando de paleta o «Historial» de la tarjeta del Panel) pide la lista al helper en un hilo de fondo;
//! «Reanudar» abre un panel `claude` NUEVO del proyecto con `Tab.first_args = ["--resume", id]` (solo ese panel; el actual no cambia).

use super::*;
use crate::history_view::{Fetch, HistoryEvent, HistoryView};

pub(super) struct HistorySlot {
    view: Entity<HistoryView>,
    /// Sesión (clave) de la pestaña para la que se abrió: si deja de ser la activa el selector se descarta.
    pub(super) session: String,
    _guard: ModalGuard,
    _sub: Subscription,
}

impl WorkspaceView {
    /// Función de carga del historial de `tab`: `history` por el helper de la distro (hilo de fondo; sin carpeta = lista vacía).
    fn history_fetch(&self, cwd: String) -> Fetch {
        let pc = self
            .cfg
            .panel
            .as_ref()
            .map(|p| (p.pool.clone(), p.distro.clone()));
        Arc::new(move |count| {
            if cwd.is_empty() {
                return Ok(agm_core::history::Page::default());
            }
            match &pc {
                Some((pool, distro)) => agm_core::history::fetch(pool, distro, &cwd, count),
                None => Err(agm_core::history::Failure::Down("sin helper".into())),
            }
        })
    }

    /// Abre el historial del proyecto activo (no hace nada en el Panel, Ajustes, Uso…: sin proyecto no hay historial).
    pub(super) fn open_history(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.history.is_some() || self.confirm.is_some() || !self.cmd_ctx().has_project {
            return;
        }
        let Some(tab) = self.ws.tabs.get(self.ws.active).cloned() else {
            return;
        };
        // un solo modal a la vez (como la paleta y los menús)
        self.palette = None;
        self.prev_focus = self.focus_kind(window, cx);
        let name = tab.name.clone().unwrap_or_else(|| tab.project.clone());
        let log = self.cfg.log.clone();
        (log)(format!("historial: abierto ({name})"));
        let fetch = self.history_fetch(tab.cwd.clone());
        let view = cx.new(|cx| HistoryView::new(name, fetch, log, cx));
        let weak = view.downgrade();
        let sink: ModalSink = std::rc::Rc::new(move |t: ModalText<'_>, cx: &mut App| {
            let _ = weak.update(cx, |p, cx| match t {
                ModalText::Commit(s) => p.commit(s, cx),
                ModalText::Preedit(s) => p.preedit(s, cx),
            });
        });
        let _guard = self.gate.block_with(sink);
        let _sub = cx.subscribe_in(&view, window, |this, _v, ev: &HistoryEvent, window, cx| {
            (this.cfg.log)(match ev {
                HistoryEvent::Close => "historial: cerrado".to_string(),
                HistoryEvent::Resume(..) => "historial: reanudar".to_string(),
            });
            this.history = None; // soltar el selector suelta su ModalGuard: el terminal vuelve a recibir texto
            this.restore = this.prev_focus;
            this.focus_pending = true;
            this.focus_now(this.prev_focus, cx);
            if let HistoryEvent::Resume(id, agent, args) = ev {
                // panel NUEVO del proyecto activo con `claude --resume <id>` o `agy --resume <id>`; Gemini no soporta reanudar.
                if crate::panel_view::supports_resume(*agent)
                    && agm_core::history::resume_args(id).as_ref() == Some(args)
                {
                    let kind = match agent {
                        agm_core::claude::AgentId::Antigravity => PaneKind::Antigravity,
                        _ => PaneKind::Claude,
                    };
                    this.add_pane_with(None, kind, args.clone(), window, cx);
                }
            }
            cx.notify();
        });
        self.history = Some(HistorySlot {
            view,
            session: tab.session,
            _guard,
            _sub,
        });
        self.focus_pending = true;
        cx.notify();
    }

    /// «Historial» de la tarjeta del Panel: activa el proyecto y abre su historial.
    pub(crate) fn open_history_of(
        &mut self,
        project: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_session(project, None, cx);
        self.open_history(window, cx);
    }

    /// Tecla con el selector abierto: lo consume todo salvo el texto (que llega por WM_CHAR/IME).
    pub(super) fn history_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        match self.history.as_ref().map(|h| h.view.clone()) {
            Some(v) => v.update(cx, |v, cx| v.key(ev, cx)),
            None => false,
        }
    }

    /// Clic fuera de su caja: lo cierra (el clic sigue su curso).
    pub(super) fn dismiss_history(&mut self, cx: &mut Context<Self>) {
        if self.history.take().is_some() {
            (self.cfg.log)("historial: cerrado".to_string());
            cx.notify();
        }
    }

    pub(super) fn history_view(&self) -> Option<Entity<HistoryView>> {
        self.history.as_ref().map(|h| h.view.clone())
    }
}
