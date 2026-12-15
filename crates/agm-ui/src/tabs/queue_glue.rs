//! Story 165 (v1.9, FR-107, S329/S330, R104/R105): cableado de la cola de prompts y el envío múltiple con `WorkspaceView`.
//!
//! - Sin temporizadores ni sondeo: los despachos corren SOLO en respuesta a `Event::Sessions`/`Event::Panel` o tras
//!   reanudar/añadir manualmente en el editor de cola.
//! - Emparejado pid/cwd y multi-agente (`Claude` y `Antigravity`): antes de escribir en un panel `TermView`, se resuelve
//!   el panel por `pid` (`locate_pane` en hilo de fondo cuando hay `PanelConfig`) o de forma unívoca por agente+proyecto
//!   cuando solo hay una sesión y un panel de ese tipo, y se **revalida** el estado `Done` sin `pending` y `session_alive`
//!   inmediatamente antes de escribir `promptq::send_bytes(text, bracketed_paste)` (R104).
//! - Si la revalidación o el emparejado fallan para un despacho en vuelo, `abort_dispatch` devuelve el prompt al frente de
//!   la cola sin perderlo.
use super::*;
use crate::queue_modals::{
    hooks_ok_from_status, QueueModalEvent, QueueModalView, SendTarget, SendToEvent, SendToView,
};
use agm_core::claude::AgentId;
use agm_core::diag::LockOk;
use agm_core::layout::PaneId;
use agm_core::panel::SessionView;
use agm_core::promptq::{
    error_msg, CloseAction, Dispatch, Item, QueueBook, QueueError, QueueStore, SendPlan,
    SessionQueue,
};
use std::sync::Mutex;

/// Almacén unificado de colas: usa `QueueStore` (`queues.json`) en producción o un `QueueBook` en memoria en pruebas.
pub(super) enum QueueBackend {
    Store(Arc<QueueStore>),
    Memory(Mutex<QueueBook>),
}

impl QueueBackend {
    pub fn from_opt(store: Option<Arc<QueueStore>>) -> Self {
        match store {
            Some(s) => QueueBackend::Store(s),
            None => QueueBackend::Memory(Mutex::new(QueueBook::new())),
        }
    }

    pub fn snapshot(&self) -> QueueBook {
        match self {
            QueueBackend::Store(s) => s.snapshot(),
            QueueBackend::Memory(m) => m.lock_ok().clone(),
        }
    }

    pub fn queue(&self, session_id: &str) -> Option<SessionQueue> {
        match self {
            QueueBackend::Store(s) => s.queue(session_id),
            QueueBackend::Memory(m) => m.lock_ok().queue(session_id).cloned(),
        }
    }

    pub fn enqueue(&self, session_id: &str, text: &str) -> Result<u64, QueueError> {
        match self {
            QueueBackend::Store(s) => s.enqueue(session_id, text),
            QueueBackend::Memory(m) => m.lock_ok().enqueue(session_id, text),
        }
    }

    pub fn edit_item(
        &self,
        session_id: &str,
        item_id: u64,
        new_text: &str,
    ) -> Result<(), QueueError> {
        match self {
            QueueBackend::Store(s) => s.edit_item(session_id, item_id, new_text),
            QueueBackend::Memory(m) => m.lock_ok().edit_item(session_id, item_id, new_text),
        }
    }

    pub fn remove_item(&self, session_id: &str, item_id: u64) -> Result<bool, QueueError> {
        match self {
            QueueBackend::Store(s) => s.remove_item(session_id, item_id),
            QueueBackend::Memory(m) => Ok(m.lock_ok().remove_item(session_id, item_id)),
        }
    }

    pub fn move_item(&self, session_id: &str, from: usize, to: usize) -> Result<bool, QueueError> {
        match self {
            QueueBackend::Store(s) => s.move_item(session_id, from, to),
            QueueBackend::Memory(m) => Ok(m.lock_ok().move_item(session_id, from, to)),
        }
    }

    pub fn clear_session(&self, session_id: &str) -> Result<bool, QueueError> {
        match self {
            QueueBackend::Store(s) => s.clear_session(session_id),
            QueueBackend::Memory(m) => Ok(m.lock_ok().clear_session(session_id)),
        }
    }

    pub fn set_paused(&self, session_id: &str, paused: bool) -> Result<bool, QueueError> {
        match self {
            QueueBackend::Store(s) => s.set_paused(session_id, paused),
            QueueBackend::Memory(m) => Ok(m.lock_ok().set_paused(session_id, paused)),
        }
    }

    pub fn close_session(&self, session_id: &str, action: CloseAction) -> Result<bool, QueueError> {
        match self {
            QueueBackend::Store(s) => s.close_session(session_id, action),
            QueueBackend::Memory(m) => Ok(m.lock_ok().close_session(session_id, action)),
        }
    }

    pub fn on_snapshot(&self, snap: &Snapshot, hooks_ok: bool) -> Vec<Dispatch> {
        match self {
            QueueBackend::Store(s) => s.on_snapshot(snap, hooks_ok),
            QueueBackend::Memory(m) => m.lock_ok().on_snapshot(snap, hooks_ok),
        }
    }

    pub fn note_sent(&self, session_id: &str) {
        match self {
            QueueBackend::Store(s) => s.note_sent(session_id),
            QueueBackend::Memory(m) => m.lock_ok().note_sent(session_id),
        }
    }

    pub fn abort_dispatch(&self, session_id: &str, item: Item) -> Result<bool, QueueError> {
        match self {
            QueueBackend::Store(s) => s.abort_dispatch(session_id, item),
            QueueBackend::Memory(m) => Ok(m.lock_ok().abort_dispatch(session_id, item)),
        }
    }

    pub fn plan_send_snapshot(
        &self,
        selected: &[&str],
        snap: &Snapshot,
        hooks_ok: bool,
    ) -> SendPlan {
        match self {
            QueueBackend::Store(s) => s.plan_send_snapshot(selected, snap, hooks_ok),
            QueueBackend::Memory(m) => m.lock_ok().plan_send_snapshot(selected, snap, hooks_ok),
        }
    }
}

pub(super) struct SendToSlot {
    view: Entity<SendToView>,
    _guard: ModalGuard,
    _sub: Subscription,
}

pub(super) struct QueueEdSlot {
    view: Entity<QueueModalView>,
    _guard: ModalGuard,
    _sub: Subscription,
}

/// Correspondencia entre el agente de una sesión y el tipo de panel de terminal.
pub(crate) fn pane_matches_agent(kind: PaneKind, agent: AgentId) -> bool {
    match agent {
        AgentId::Claude => kind == PaneKind::Claude,
        AgentId::Antigravity => kind == PaneKind::Antigravity,
        AgentId::Codex => kind == PaneKind::Codex,
        AgentId::OpenCode => kind == PaneKind::OpenCode,
        AgentId::Gemini => kind.is_agent(),
    }
}

/// Resultado de buscar localmente el candidato dentro de la pestaña del proyecto.
enum ResolveLocal {
    /// No existe la sesión viva en proyectos abiertos o no tiene panel vivo de su agente.
    Unavailable,
    /// Único panel y única sesión viva de ese agente en el proyecto (si no hay `pid`, es unívoco).
    Single {
        tab_session: String,
        pane_id: PaneId,
        pane_session: String,
        pid: Option<u32>,
    },
    /// Hay varios paneles o varias sesiones de ese agente: requiere resolver por `pid` (`locate_pane`).
    NeedPid {
        tab_session: String,
        pid: Option<u32>,
    },
}

/// Encuentra una `SessionView` dentro de los proyectos abiertos (`snap.projects`, nunca `external`).
fn find_project_session<'a>(
    snap: &'a Snapshot,
    sid: &str,
) -> Option<(&'a str, &'a SessionView, &'a [SessionView])> {
    for p in &snap.projects {
        if let Some(sv) = p.sessions.iter().find(|s| s.session_id == sid) {
            return Some((p.id.as_str(), sv, p.sessions.as_slice()));
        }
    }
    None
}

impl WorkspaceView {
    pub(super) fn hooks_ok(&self) -> bool {
        hooks_ok_from_status(&self.panel_status)
    }

    pub(super) fn queue_badges(&self) -> HashMap<String, crate::panel_view::QueueBadge> {
        let book = self.queues.snapshot();
        book.session_ids()
            .into_iter()
            .filter_map(|sid| {
                book.queue(&sid).map(|q| {
                    (
                        sid,
                        crate::panel_view::QueueBadge {
                            len: q.len(),
                            paused: q.paused,
                            in_flight: q.in_flight,
                        },
                    )
                })
            })
            .collect()
    }

    pub(super) fn toggle_panel_check(&mut self, sid: &str, cx: &mut Context<Self>) {
        if !self.panel_checked.remove(sid) {
            self.panel_checked.insert(sid.to_string());
        }
        cx.notify();
    }

    /// Espacio en el Panel: marca/desmarca la casilla de la fila de sesión seleccionada.
    pub(super) fn panel_toggle_selected_check(&mut self, cx: &mut Context<Self>) -> bool {
        let d = self.panel_data(cx);
        let t = panel_view::targets(&d.cards);
        let Some((_, Some(sid))) = self.panel_sel.and_then(|i| t.get(i)) else {
            return false;
        };
        let sid = sid.clone();
        self.toggle_panel_check(&sid, cx);
        true
    }

    fn send_targets(&self) -> Vec<SendTarget> {
        let Some(snap) = &self.snapshot else {
            return Vec::new();
        };
        let book = self.queues.snapshot();
        let mut out = Vec::new();
        for p in &snap.projects {
            let pname = self
                .ws
                .tabs
                .iter()
                .find(|t| t.session == p.id)
                .map(title)
                .unwrap_or_else(|| p.id.clone());
            for s in p.live() {
                let q = book.queue(&s.session_id);
                out.push(SendTarget {
                    session_id: s.session_id.clone(),
                    project_id: p.id.clone(),
                    project_name: pname.clone(),
                    session_name: panel_view::session_name(s),
                    agent: s.agent,
                    state: s.state,
                    has_pending: s.pending.is_some(),
                    queue_len: q.map_or(0, |x| x.len()),
                    in_flight: q.is_some_and(|x| x.in_flight),
                    checked: self.panel_checked.contains(&s.session_id),
                });
            }
        }
        out
    }

    /// Abre el diálogo modal «Enviar a…» (`Ctrl+Shift+Q`, botón del Panel o paleta).
    pub(crate) fn open_send_to(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.send_to.is_some() || self.confirm.is_some() {
            return;
        }
        self.palette = None;
        self.history = None;
        self.file_menu = None;
        self.help_menu = None;
        self.queue_ed = None;
        let prev = self.focus_kind(window, cx);
        self.prev_focus = prev;
        let targets = self.send_targets();
        let book = self.queues.snapshot();
        let status = self.panel_status.clone();
        let can_install = self.cfg.helper.is_some();
        let view = cx.new(|cx| SendToView::new(targets, book, &status, can_install, cx));
        let _guard = self.gate.block();
        let _sub = cx.subscribe_in(&view, window, |this, _v, ev: &SendToEvent, _w, cx| {
            match ev {
                SendToEvent::Close => {
                    this.send_to = None;
                    this.restore = this.prev_focus;
                    this.focus_pending = true;
                    this.focus_now(this.prev_focus, cx);
                }
                SendToEvent::InstallHooks => {
                    this.run_install_hooks(cx);
                }
                SendToEvent::Send { text, selected } => {
                    this.send_to = None;
                    this.restore = this.prev_focus;
                    this.focus_pending = true;
                    this.focus_now(this.prev_focus, cx);
                    this.execute_multi_send(text, selected, cx);
                }
            }
            cx.notify();
        });
        self.send_to = Some(SendToSlot { view, _guard, _sub });
        cx.notify();
    }

    /// Abre el editor de cola para `session_id`.
    pub(crate) fn open_queue_editor(&mut self, sid: &str, window: &Window, cx: &mut Context<Self>) {
        if self.confirm.is_some() {
            return;
        }
        let Some(snap) = &self.snapshot else {
            return;
        };
        let Some((proj_id, sv, _)) = find_project_session(snap, sid) else {
            self.notice =
                Some("Solo las sesiones en proyectos abiertos tienen cola de entrega.".into());
            cx.notify();
            return;
        };
        let project_name = self
            .ws
            .tabs
            .iter()
            .find(|t| t.session == proj_id)
            .map(title)
            .unwrap_or_else(|| proj_id.to_string());
        let session_name = panel_view::session_name(sv);
        let (agent, state, has_pending) = (sv.agent, sv.state, sv.pending.is_some());
        let queue = self.queues.queue(sid);
        let status = self.panel_status.clone();
        let can_install = self.cfg.helper.is_some();

        self.palette = None;
        self.history = None;
        self.file_menu = None;
        self.help_menu = None;
        self.send_to = None;
        self.queue_ed = None;
        self.prev_focus = self.focus_kind(window, cx);

        let sid_owned = sid.to_string();
        let view = cx.new(|cx| {
            QueueModalView::new(
                sid_owned,
                project_name,
                session_name,
                agent,
                state,
                has_pending,
                queue,
                &status,
                can_install,
                cx,
            )
        });
        let _guard = self.gate.block();
        let _sub = cx.subscribe_in(&view, window, |this, _v, ev: &QueueModalEvent, _w, cx| {
            match ev {
                QueueModalEvent::Close => {
                    this.queue_ed = None;
                    this.restore = this.prev_focus;
                    this.focus_pending = true;
                    this.focus_now(this.prev_focus, cx);
                }
                QueueModalEvent::InstallHooks => this.run_install_hooks(cx),
                QueueModalEvent::TogglePause(sid, paused) => {
                    if *paused || this.hooks_ok() {
                        match this.queues.set_paused(sid, *paused) {
                            Ok(_) => {
                                if !*paused {
                                    this.dispatch_queues(cx);
                                }
                            }
                            Err(e) => this.notice = Some(error_msg(&e).into()),
                        }
                    }
                    this.sync_queue_modals(cx);
                }
                QueueModalEvent::Move(sid, from, to) => {
                    if let Err(e) = this.queues.move_item(sid, *from, *to) {
                        this.notice = Some(error_msg(&e).into());
                    }
                    this.sync_queue_modals(cx);
                }
                QueueModalEvent::Remove(sid, item_id) => {
                    if let Err(e) = this.queues.remove_item(sid, *item_id) {
                        this.notice = Some(error_msg(&e).into());
                    }
                    this.sync_queue_modals(cx);
                }
                QueueModalEvent::Clear(sid) => {
                    if let Err(e) = this.queues.clear_session(sid) {
                        this.notice = Some(error_msg(&e).into());
                    }
                    this.sync_queue_modals(cx);
                }
                QueueModalEvent::Add(sid, text) => {
                    match this.queues.enqueue(sid, text) {
                        Ok(_) => {
                            if this.hooks_ok() {
                                this.dispatch_queues(cx);
                            }
                        }
                        Err(e) => this.notice = Some(error_msg(&e).into()),
                    }
                    this.sync_queue_modals(cx);
                }
                QueueModalEvent::Edit(sid, item_id, new_text) => {
                    if let Err(e) = this.queues.edit_item(sid, *item_id, new_text) {
                        this.notice = Some(error_msg(&e).into());
                    }
                    this.sync_queue_modals(cx);
                }
            }
            cx.notify();
        });
        self.queue_ed = Some(QueueEdSlot { view, _guard, _sub });
        cx.notify();
    }

    pub(super) fn sync_queue_modals(&mut self, cx: &mut Context<Self>) {
        if let Some(slot) = &self.send_to {
            let targets = self.send_targets();
            let book = self.queues.snapshot();
            let st = self.panel_status.clone();
            let v = slot.view.clone();
            v.update(cx, |v, cx| v.sync_status(targets, book, &st, cx));
        }
        if let Some(slot) = &self.queue_ed {
            let v = slot.view.clone();
            let sid = v.read(cx).session_id().to_string();
            let q = self.queues.queue(&sid);
            let (st, pend) = self
                .snapshot
                .as_ref()
                .and_then(|s| find_project_session(s, &sid))
                .map_or((SessionState::Unknown, false), |(_, sv, _)| {
                    (sv.state, sv.pending.is_some())
                });
            let status = self.panel_status.clone();
            v.update(cx, |v, cx| v.sync(q, st, pend, &status, cx));
        }
    }

    pub(super) fn send_to_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        match self.send_to.as_ref().map(|s| s.view.clone()) {
            Some(v) => v.update(cx, |v, cx| v.key(ev, cx)),
            None => false,
        }
    }

    pub(super) fn queue_ed_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        match self.queue_ed.as_ref().map(|s| s.view.clone()) {
            Some(v) => v.update(cx, |v, cx| v.key(ev, cx)),
            None => false,
        }
    }

    pub(super) fn send_to_view(&self) -> Option<Entity<SendToView>> {
        self.send_to.as_ref().map(|s| s.view.clone())
    }

    pub(super) fn queue_ed_view(&self) -> Option<Entity<QueueModalView>> {
        self.queue_ed.as_ref().map(|s| s.view.clone())
    }

    /// Ejecuta un envío múltiple confirmado (AC1, AC2): re-planifica sobre el snapshot vigente.
    fn execute_multi_send(&mut self, text: &str, selected: &[String], cx: &mut Context<Self>) {
        let Some(snap) = self.snapshot.clone() else {
            self.notice = Some("Sin instantánea de sesiones disponible.".into());
            return;
        };
        let hooks_ok = self.hooks_ok();
        let sel: Vec<&str> = selected.iter().map(String::as_str).collect();
        let plan = self.queues.plan_send_snapshot(&sel, &snap, hooks_ok);
        let mut queued_ok = 0usize;
        let mut queue_errs = 0usize;
        for sid in &plan.queued {
            if self.queues.enqueue(sid, text).is_ok() {
                queued_ok += 1;
            } else {
                queue_errs += 1;
            }
        }
        for sid in &plan.now {
            self.deliver_to_session(sid.clone(), text.to_string(), None, cx);
        }
        (self.cfg.log)(format!(
            "envio multiple: inmediatas={} en_cola={} omitidas={} err_cola={queue_errs}",
            plan.now.len(),
            queued_ok,
            plan.skipped.len()
        ));
        if plan.now.is_empty() && queued_ok > 0 {
            self.notice = Some(format!(
                "Prompt encolado en {queued_ok} sesión(es) hasta que queden libres."
            ));
        } else if !plan.skipped.is_empty() || queue_errs > 0 {
            self.notice = Some(format!(
                "Envío: {} inmediata(s), {} en cola, {} omitida(s).",
                plan.now.len(),
                queued_ok,
                plan.skipped.len() + queue_errs
            ));
        }
        self.sync_queue_modals(cx);
    }

    /// Evalúa las colas tras cada `Event::Sessions` / `Event::Panel` o al reanudar (AC2, AC3, AC5, R105).
    pub(super) fn dispatch_queues(&mut self, cx: &mut Context<Self>) {
        let hooks_ok = self.hooks_ok();
        if !hooks_ok {
            return;
        }
        let Some(snap) = self.snapshot.clone() else {
            return;
        };
        let dispatches = self.queues.on_snapshot(&snap, hooks_ok);
        for d in dispatches {
            let text = d.item.text.clone();
            self.deliver_to_session(d.session_id.clone(), text, Some(d.item), cx);
        }
    }

    /// Paso 1 del emparejado pid/cwd para una sesión `sid`: clasifica si el panel es único o necesita `locate_pane`.
    fn classify_target(&self, sid: &str, cx: &App) -> ResolveLocal {
        let Some(snap) = &self.snapshot else {
            return ResolveLocal::Unavailable;
        };
        let Some((proj_id, sv, all_proj)) = find_project_session(snap, sid) else {
            return ResolveLocal::Unavailable;
        };
        let Some(tab_idx) = self.ws.tabs.iter().position(|t| t.session == proj_id) else {
            return ResolveLocal::Unavailable;
        };
        let Some(tp) = self.views.get(tab_idx) else {
            return ResolveLocal::Unavailable;
        };
        let candidates: Vec<(PaneId, String)> = tp
            .panes
            .iter()
            .filter(|(_, p)| {
                pane_matches_agent(p.kind, sv.agent)
                    && p.view.read(cx).session_alive()
                    && !p.view.read(cx).dead_in_tmux()
            })
            .map(|(id, p)| (*id, p.session.clone()))
            .collect();
        if candidates.is_empty() {
            return ResolveLocal::Unavailable;
        }
        let live_same_agent = all_proj
            .iter()
            .filter(|s| s.is_live() && s.agent == sv.agent)
            .count();
        if candidates.len() == 1 && live_same_agent <= 1 && sv.pid.is_none() {
            let (pane_id, pane_session) = candidates[0].clone();
            return ResolveLocal::Single {
                tab_session: proj_id.to_string(),
                pane_id,
                pane_session,
                pid: None,
            };
        }
        if candidates.len() == 1 && live_same_agent <= 1 {
            let (pane_id, pane_session) = candidates[0].clone();
            return ResolveLocal::Single {
                tab_session: proj_id.to_string(),
                pane_id,
                pane_session,
                pid: sv.pid,
            };
        }
        ResolveLocal::NeedPid {
            tab_session: proj_id.to_string(),
            pid: sv.pid,
        }
    }

    /// Entrega `text` al panel de `sid` emparejando por pid/cwd y revalidando inmediatamente antes de escribir (R104).
    /// Si `from_queue` es `Some(item)`, ante fallo devuelve el ítem al frente (`abort_dispatch`).
    fn deliver_to_session(
        &mut self,
        sid: String,
        text: String,
        from_queue: Option<Item>,
        cx: &mut Context<Self>,
    ) {
        match self.classify_target(&sid, cx) {
            ResolveLocal::Unavailable => {
                self.handle_deliver_fail(
                    &sid,
                    from_queue,
                    true,
                    "no hay panel vivo de agente para la sesión",
                    cx,
                );
            }
            ResolveLocal::Single {
                tab_session,
                pane_id,
                pane_session,
                pid,
            } => {
                // Si hay `pid` y helper, verificamos en segundo plano que `pid` realmente corre en nuestro servidor tmux
                // (evita entregar a un panel local si la sesión con el mismo cwd corre en otro terminal, R104).
                match (pid, self.cfg.panel.as_ref()) {
                    (Some(p), Some(pc)) => {
                        self.spawn_pid_deliver(sid, text, from_queue, tab_session, Some(p), pc, cx);
                    }
                    _ => {
                        self.finish_deliver(
                            &sid,
                            &text,
                            from_queue,
                            &tab_session,
                            Some((pane_id, pane_session)),
                            cx,
                        );
                    }
                }
            }
            ResolveLocal::NeedPid { tab_session, pid } => {
                let Some(pc) = self.cfg.panel.as_ref() else {
                    self.handle_deliver_fail(
                        &sid,
                        from_queue,
                        true,
                        "varias sesiones del agente sin driver para emparejar por pid",
                        cx,
                    );
                    return;
                };
                self.spawn_pid_deliver(sid, text, from_queue, tab_session, pid, pc, cx);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_pid_deliver(
        &self,
        sid: String,
        text: String,
        from_queue: Option<Item>,
        tab_session: String,
        known_pid: Option<u32>,
        pc: &PanelConfig,
        cx: &mut Context<Self>,
    ) {
        let (pool, distro, socket) = (pc.pool.clone(), pc.distro.clone(), pc.socket.clone());
        let sid_bg = sid.clone();
        cx.spawn(async move |this, cx| {
            let pane_sess = cx
                .background_executor()
                .spawn(async move {
                    let pid = known_pid.or_else(|| {
                        match agm_core::monitor::fetch_agents(&pool, &distro) {
                            Event::Agents(Ok(list)) => list
                                .into_iter()
                                .find(|a| a.session_id.as_deref() == Some(sid_bg.as_str()))
                                .and_then(|a| a.pid),
                            _ => None,
                        }
                    })?;
                    agm_core::sessions::locate_pane(&distro, &socket, pid)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let matched = pane_sess.and_then(|ps| {
                    let tab_idx = this.ws.tabs.iter().position(|t| t.session == tab_session)?;
                    let tp = this.views.get(tab_idx)?;
                    tp.panes
                        .iter()
                        .find(|(_, p)| p.session == ps && p.kind.is_agent())
                        .map(|(id, p)| (*id, p.session.clone()))
                });
                this.finish_deliver(&sid, &text, from_queue, &tab_session, matched, cx);
            });
        })
        .detach();
    }

    /// Revalidación final en el hilo de UI inmediatamente antes de escribir en el `TermView` (R104).
    fn finish_deliver(
        &mut self,
        sid: &str,
        text: &str,
        from_queue: Option<Item>,
        tab_session: &str,
        matched: Option<(PaneId, String)>,
        cx: &mut Context<Self>,
    ) {
        let Some((pane_id, pane_session)) = matched else {
            self.handle_deliver_fail(
                sid,
                from_queue,
                true,
                "no se pudo casar la sesión con un panel vivo de AGCIA",
                cx,
            );
            return;
        };
        let Some((agent, eligible, still_live, st, pend)) = self
            .snapshot
            .as_ref()
            .and_then(|s| find_project_session(s, sid))
            .filter(|(pid, _, _)| *pid == tab_session)
            .map(|(_, sv, _)| {
                let eligible = agm_core::promptq::view_eligible(sv);
                let still_live = sv.is_live()
                    && matches!(
                        sv.state,
                        SessionState::Working
                            | SessionState::WaitingPermission
                            | SessionState::WaitingInput
                    );
                (
                    sv.agent,
                    eligible,
                    still_live,
                    sv.state,
                    sv.pending.is_some(),
                )
            })
        else {
            self.handle_deliver_fail(
                sid,
                from_queue,
                true,
                "la sesión ya no pertenece al proyecto",
                cx,
            );
            return;
        };
        // Revalidación de estado (R104): SOLO `Done` sin `pending`.
        if !eligible {
            if let Some(item) = from_queue {
                let _ = self.queues.abort_dispatch(sid, item);
                self.sync_queue_modals(cx);
            } else if still_live && self.hooks_ok() {
                let _ = self.queues.enqueue(sid, text);
                self.notice =
                    Some("La sesión cambió de estado antes de enviar: quedó en cola.".into());
                self.sync_queue_modals(cx);
            } else {
                self.notice = Some(
                    "La sesión dejó de estar lista (Done) antes de entregar el prompt.".into(),
                );
            }
            (self.cfg.log)(format!(
                "cola/envio: revalidación rechazó {sid} (estado={st:?}, pending={pend})"
            ));
            cx.notify();
            return;
        }
        let Some(view) = self
            .ws
            .tabs
            .iter()
            .position(|t| t.session == tab_session)
            .and_then(|i| self.views.get(i))
            .and_then(|tp| tp.panes.get(&pane_id))
            .filter(|p| pane_matches_agent(p.kind, agent) && p.session == pane_session)
            .map(|p| p.view.clone())
        else {
            self.handle_deliver_fail(
                sid,
                from_queue,
                true,
                "el panel de destino ya no existe",
                cx,
            );
            return;
        };

        let ok = view.update(cx, |v, _cx| {
            let bracketed = v.bracketed_paste();
            let bytes = agm_core::promptq::send_bytes(text, bracketed);
            v.send_prompt_bytes(&bytes)
        });
        if ok {
            self.pane_sessions
                .insert(pane_session.clone(), sid.to_string());
            if from_queue.is_none() {
                self.queues.note_sent(sid);
            }
            (self.cfg.log)(format!(
                "cola/envio: entregado a {sid} ({}) en panel {pane_session}",
                agent.id()
            ));
            self.sync_queue_modals(cx);
            cx.notify();
        } else {
            self.handle_deliver_fail(sid, from_queue, true, "la PTY del panel no está viva", cx);
        }
    }

    fn handle_deliver_fail(
        &mut self,
        sid: &str,
        from_queue: Option<Item>,
        pause_on_fail: bool,
        why: &str,
        cx: &mut Context<Self>,
    ) {
        (self.cfg.log)(format!("cola/envio: fallo entregando a {sid}: {why}"));
        if let Some(item) = from_queue {
            let _ = self.queues.abort_dispatch(sid, item);
            if pause_on_fail {
                let _ = self.queues.set_paused(sid, true);
            }
            self.notice = Some(format!("Cola en pausa: {why}"));
            self.sync_queue_modals(cx);
        } else {
            self.notice = Some(format!("No se pudo entregar el prompt: {why}"));
        }
        cx.notify();
    }

    /// AC4: sesiones de agente con cola no vacía afectadas al cerrar la pestaña `i`.
    pub(super) fn affected_queues_for_tab(&self, i: usize) -> (Vec<String>, usize) {
        let Some(tab) = self.ws.tabs.get(i) else {
            return (Vec::new(), 0);
        };
        let book = self.queues.snapshot();
        let mut sids: Vec<String> = Vec::new();
        if let Some(snap) = &self.snapshot {
            if let Some(p) = snap.projects.iter().find(|p| p.id == tab.session) {
                for s in &p.sessions {
                    if book.queue_len(&s.session_id) > 0 && !sids.contains(&s.session_id) {
                        sids.push(s.session_id.clone());
                    }
                }
            }
        }
        if let Some(tp) = self.views.get(i) {
            for p in tp.panes.values() {
                if let Some(sid) = self.pane_sessions.get(&p.session) {
                    if book.queue_len(sid) > 0 && !sids.contains(sid) {
                        sids.push(sid.clone());
                    }
                }
            }
        }
        let items: usize = sids.iter().map(|s| book.queue_len(s)).sum();
        (sids, items)
    }

    /// AC4: sesiones con cola afectadas al cerrar el panel `pane_id` de la pestaña `i` (si se conoce de forma síncrona).
    /// Devuelve `None` si hay varios paneles/sesiones del mismo agente y conviene resolver por `pid` en segundo plano.
    pub(super) fn affected_queues_for_pane_sync(
        &self,
        i: usize,
        pane_id: PaneId,
    ) -> Option<(Vec<String>, usize)> {
        let tab = self.ws.tabs.get(i)?;
        let tp = self.views.get(i)?;
        let pane = tp.panes.get(&pane_id)?;
        if !pane.kind.is_agent() {
            return Some((Vec::new(), 0));
        }
        let book = self.queues.snapshot();
        if let Some(sid) = self.pane_sessions.get(&pane.session) {
            let n = book.queue_len(sid);
            return Some(if n > 0 {
                (vec![sid.clone()], n)
            } else {
                (Vec::new(), 0)
            });
        }
        let matching_panes = tp.panes.values().filter(|p| p.kind == pane.kind).count();
        let matching_queued: Vec<(String, usize)> = self
            .snapshot
            .as_ref()
            .and_then(|s| s.projects.iter().find(|p| p.id == tab.session))
            .map(|p| {
                p.sessions
                    .iter()
                    .filter(|s| pane_matches_agent(pane.kind, s.agent))
                    .filter_map(|s| {
                        let n = book.queue_len(&s.session_id);
                        (n > 0).then(|| (s.session_id.clone(), n))
                    })
                    .collect()
            })
            .unwrap_or_default();
        if matching_queued.is_empty() {
            return Some((Vec::new(), 0));
        }
        if matching_panes == 1 && matching_queued.len() == 1 {
            let (sid, n) = matching_queued[0].clone();
            return Some((vec![sid], n));
        }
        None
    }

    /// Aplica la elección del diálogo de cierre (AC4): descartar o conservar las colas afectadas.
    pub(super) fn apply_close_queues(&self, sids: &[String], keep: bool) {
        let action = if keep {
            CloseAction::Keep
        } else {
            CloseAction::Discard
        };
        for sid in sids {
            let _ = self.queues.close_session(sid, action);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{pane_matches_agent, QueueBackend};
    use agm_core::claude::AgentId;
    use agm_core::layout::PaneKind;
    use agm_core::panel::{ProjectView, SessionState, SessionView, Snapshot, Source};
    use agm_core::promptq::CloseAction;

    fn sv(id: &str, agent: AgentId, st: SessionState) -> SessionView {
        SessionView {
            session_id: id.into(),
            agent,
            cwd: "/home/u/p".into(),
            name: None,
            state: st,
            since_ms: 0,
            pending: None,
            external: false,
            source: Source::Hooks,
            permission_mode: None,
            detail: None,
            pid: None,
            ctx_tokens: None,
            ctx_window: None,
            ctx_stale: false,
        }
    }

    #[test]
    fn correspondencia_multiagente_entre_panekind_y_agentid() {
        assert!(pane_matches_agent(PaneKind::Claude, AgentId::Claude));
        assert!(!pane_matches_agent(PaneKind::Claude, AgentId::Antigravity));
        assert!(pane_matches_agent(
            PaneKind::Antigravity,
            AgentId::Antigravity
        ));
        assert!(!pane_matches_agent(PaneKind::Antigravity, AgentId::Claude));
        assert!(pane_matches_agent(PaneKind::Codex, AgentId::Codex));
        assert!(!pane_matches_agent(PaneKind::Codex, AgentId::OpenCode));
        assert!(pane_matches_agent(PaneKind::OpenCode, AgentId::OpenCode));
        assert!(!pane_matches_agent(PaneKind::OpenCode, AgentId::Codex));
        assert!(!pane_matches_agent(PaneKind::Bash, AgentId::Claude));
        assert!(!pane_matches_agent(PaneKind::Bash, AgentId::Antigravity));
        assert!(!pane_matches_agent(PaneKind::Bash, AgentId::Codex));
        assert!(!pane_matches_agent(PaneKind::Bash, AgentId::OpenCode));
    }

    #[test]
    fn backend_en_memoria_encola_despacha_y_respeta_hooks_y_cierre() {
        let qb = QueueBackend::from_opt(None);
        qb.enqueue("s-claude", "uno").unwrap();
        qb.enqueue("s-claude", "dos").unwrap();
        qb.enqueue("s-agy", "tres").unwrap();

        let snap = Snapshot {
            rev: 1,
            projects: vec![ProjectView {
                id: "p1".into(),
                state: Some(SessionState::Done),
                since_ms: Some(0),
                sessions: vec![
                    sv("s-claude", AgentId::Claude, SessionState::Done),
                    sv("s-agy", AgentId::Antigravity, SessionState::Working),
                ],
            }],
            external: vec![],
        };

        // AC5: sin hooks no despacha nada
        assert!(qb.on_snapshot(&snap, false).is_empty());
        assert_eq!(qb.queue("s-claude").unwrap().len(), 2);

        // Con hooks despacha solo la sesión en Done (s-claude), s-agy sigue Working
        let ds = qb.on_snapshot(&snap, true);
        assert_eq!(ds.len(), 1);
        assert_eq!(ds[0].session_id, "s-claude");
        assert_eq!(ds[0].item.text, "uno");

        // AC4: conservar cola deja el resto y limpia in_flight; descartar la borra
        qb.close_session("s-claude", CloseAction::Keep).unwrap();
        let q = qb.queue("s-claude").unwrap();
        assert_eq!(q.len(), 1);
        assert!(!q.in_flight);
        qb.close_session("s-agy", CloseAction::Discard).unwrap();
        assert!(qb.queue("s-agy").is_none());
    }

    #[test]
    fn revalidacion_y_abort_dispatch_conservan_orden_en_cola_multiagente() {
        let qb = QueueBackend::from_opt(None);
        qb.enqueue("s-agy", "primero").unwrap();
        qb.enqueue("s-agy", "segundo").unwrap();
        qb.enqueue("s-agy", "tercero").unwrap();

        let snap_done = Snapshot {
            rev: 1,
            projects: vec![ProjectView {
                id: "p1".into(),
                state: Some(SessionState::Done),
                since_ms: Some(0),
                sessions: vec![sv("s-agy", AgentId::Antigravity, SessionState::Done)],
            }],
            external: vec![],
        };
        let ds = qb.on_snapshot(&snap_done, true);
        assert_eq!(ds.len(), 1);
        assert_eq!(ds[0].item.text, "primero");
        // Simula revalidación fallida antes de escribir en la PTY: abort_dispatch devuelve al frente y libera in_flight.
        assert!(qb.abort_dispatch("s-agy", ds[0].item.clone()).unwrap());
        let q = qb.queue("s-agy").unwrap();
        assert!(!q.in_flight);
        assert_eq!(
            q.items.iter().map(|i| i.text.as_str()).collect::<Vec<_>>(),
            vec!["primero", "segundo", "tercero"]
        );

        // Pausar detiene el despacho aunque la sesión esté Done.
        qb.set_paused("s-agy", true).unwrap();
        assert!(qb.on_snapshot(&snap_done, true).is_empty());

        // Reanudar y mover el tercero arriba.
        qb.move_item("s-agy", 2, 0).unwrap();
        qb.set_paused("s-agy", false).unwrap();
        let ds2 = qb.on_snapshot(&snap_done, true);
        assert_eq!(ds2.len(), 1);
        assert_eq!(ds2[0].item.text, "tercero");
    }
}
