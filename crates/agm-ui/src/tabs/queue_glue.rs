//! Story 165 (v1.9, FR-107, S329/S330, R104/R105): cableado de la cola de prompts y el envío múltiple con `WorkspaceView`.
//!
//! - Sin sondeo. Cada despacho se reserva en disco antes de resolver el destino. El recibo del escritor de
//!   la PTY y las instantáneas de sesiones permiten reconocer el turno aunque lleguen en orden inverso.
//! - FR-117: la selección fija conversación, proyecto, proveedor y carpeta. Se comprueba el proceso en tmux
//!   al revisar y justo antes de escribir. Cualquier duda devuelve el texto al editor o a la cola en pausa.
mod conversations;

use super::*;
use crate::queue_modals::{
    PromptDestination, QueueModalEvent, QueueModalView, SendTarget, SendToEvent, SendToView,
    VerifiedTarget,
};
use agm_core::claude::{AgentId, AgentSession, AgentState};
#[cfg(test)]
use agm_core::diag::LockOk;
use agm_core::layout::PaneId;
use agm_core::panel::SessionView;
use agm_core::promptq::{
    error_msg, CloseAction, Dispatch, Item, QueueBook, QueueError, QueueStore, SendPlan,
    SessionQueue,
};
#[cfg(test)]
use std::sync::Mutex;

/// Almacén unificado de colas: usa `QueueStore` (`queues.json`) en producción o un `QueueBook` en memoria en pruebas.
pub(super) enum QueueBackend {
    Store(Arc<QueueStore>),
    Unavailable,
    #[cfg(test)]
    Memory(Mutex<QueueBook>),
}

impl QueueBackend {
    pub fn from_opt(store: Option<Arc<QueueStore>>) -> Self {
        match store {
            Some(s) => Self::Store(s),
            None => Self::Unavailable,
        }
    }

    #[cfg(test)]
    fn memory() -> Self {
        Self::Memory(Mutex::new(QueueBook::new()))
    }

    fn storage_notice(&self) -> Option<&'static str> {
        match self {
            Self::Store(s) if s.read_only() => Some(error_msg(&QueueError::ReadOnly)),
            Self::Unavailable => Some("Los prompts requieren almacenamiento persistente. Copia el texto y abre AGCIA en modo normal para enviarlo o encolarlo."),
            Self::Store(_) => None,
            #[cfg(test)]
            Self::Memory(_) => None,
        }
    }

    pub fn snapshot(&self) -> QueueBook {
        match self {
            Self::Store(s) => s.snapshot(),
            Self::Unavailable => QueueBook::new(),
            #[cfg(test)]
            Self::Memory(m) => m.lock_ok().clone(),
        }
    }

    pub fn queue(&self, session_id: &str) -> Option<SessionQueue> {
        match self {
            Self::Store(s) => s.queue(session_id),
            Self::Unavailable => None,
            #[cfg(test)]
            Self::Memory(m) => m.lock_ok().queue(session_id).cloned(),
        }
    }

    pub fn enqueue(&self, session_id: &str, text: &str) -> Result<u64, QueueError> {
        match self {
            Self::Store(s) => s.enqueue(session_id, text),
            #[cfg(test)]
            Self::Memory(m) => m.lock_ok().enqueue(session_id, text),
            Self::Unavailable => Err(QueueError::ReadOnly),
        }
    }

    pub fn edit_item(
        &self,
        session_id: &str,
        item_id: u64,
        new_text: &str,
    ) -> Result<(), QueueError> {
        match self {
            Self::Store(s) => s.edit_item(session_id, item_id, new_text),
            Self::Unavailable => Err(QueueError::ReadOnly),
            #[cfg(test)]
            Self::Memory(m) => m.lock_ok().edit_item(session_id, item_id, new_text),
        }
    }

    pub fn remove_item(&self, session_id: &str, item_id: u64) -> Result<bool, QueueError> {
        match self {
            Self::Store(s) => s.remove_item(session_id, item_id),
            Self::Unavailable => Err(QueueError::ReadOnly),
            #[cfg(test)]
            Self::Memory(m) => Ok(m.lock_ok().remove_item(session_id, item_id)),
        }
    }

    pub fn move_item(&self, session_id: &str, from: usize, to: usize) -> Result<bool, QueueError> {
        match self {
            Self::Store(s) => s.move_item(session_id, from, to),
            Self::Unavailable => Err(QueueError::ReadOnly),
            #[cfg(test)]
            Self::Memory(m) => Ok(m.lock_ok().move_item(session_id, from, to)),
        }
    }

    pub fn clear_session(&self, session_id: &str) -> Result<bool, QueueError> {
        match self {
            Self::Store(s) => s.clear_session(session_id),
            Self::Unavailable => Err(QueueError::ReadOnly),
            #[cfg(test)]
            Self::Memory(m) => Ok(m.lock_ok().clear_session(session_id)),
        }
    }

    pub fn set_paused(&self, session_id: &str, paused: bool) -> Result<bool, QueueError> {
        match self {
            Self::Store(s) => s.set_paused(session_id, paused),
            Self::Unavailable => Err(QueueError::ReadOnly),
            #[cfg(test)]
            Self::Memory(m) => Ok(m.lock_ok().set_paused(session_id, paused)),
        }
    }

    fn close_sessions(&self, sids: &[String], action: CloseAction) -> Result<(), QueueError> {
        if sids.is_empty() {
            return Ok(());
        }
        match self {
            Self::Store(s) => s.close_sessions(sids, action),
            Self::Unavailable => Err(QueueError::ReadOnly),
            #[cfg(test)]
            Self::Memory(m) => {
                let mut book = m.lock_ok();
                for sid in sids {
                    book.close_session(sid, action);
                }
                Ok(())
            }
        }
    }

    pub fn on_snapshot(
        &self,
        snap: &Snapshot,
        hooks_ok: impl agm_core::promptq::QueueHooks,
    ) -> Result<Vec<Dispatch>, QueueError> {
        match self {
            Self::Store(s) => s.try_on_snapshot(snap, hooks_ok),
            #[cfg(test)]
            Self::Memory(m) => Ok(m.lock_ok().on_snapshot(snap, hooks_ok)),
            Self::Unavailable => Ok(Vec::new()),
        }
    }

    fn begin_immediate(&self, sid: &str, text: &str) -> Result<Dispatch, QueueError> {
        match self {
            Self::Store(s) => s.begin_immediate(sid, text),
            #[cfg(test)]
            Self::Memory(m) => m.lock_ok().begin_immediate(sid, text),
            Self::Unavailable => Err(QueueError::ReadOnly),
        }
    }

    /// El acuse demuestra escritura completa en la PTY. El núcleo también exigirá evidencia
    /// del turno en la conversación a partir de la instantánea tomada justo antes de escribir.
    fn written(&self, before: &SessionView, id: u64, ack: bool) -> Result<(), QueueError> {
        let sid = &before.session_id;
        match (self, ack) {
            (Self::Store(s), true) => s.confirm_dispatch(sid, id, before),
            (Self::Unavailable, _) => Err(QueueError::ReadOnly),
            #[cfg(test)]
            (Self::Memory(m), true) => m.lock_ok().confirm_dispatch(sid, id, before),
            (Self::Store(s), false) => s.uncertain_dispatch(sid, id),
            #[cfg(test)]
            (Self::Memory(m), false) => m.lock_ok().uncertain_dispatch(sid, id),
        }
    }

    fn review(&self, sid: &str, id: u64, received: bool) -> Result<(), QueueError> {
        match self {
            Self::Store(s) => s.review(sid, id, received),
            Self::Unavailable => Err(QueueError::ReadOnly),
            #[cfg(test)]
            Self::Memory(m) => m.lock_ok().review(sid, id, received),
        }
    }

    fn reassign(
        &self,
        from: &str,
        snap: &Snapshot,
        target: &VerifiedTarget,
        panes: &[PaneCandidate],
    ) -> Result<(), &'static str> {
        if snap
            .projects
            .iter()
            .flat_map(|p| p.live())
            .any(|s| s.session_id == from)
        {
            return Err(
                "La sesión de origen volvió a estar disponible. Revisa su cola en el Panel.",
            );
        }
        validate_destination(snap, &target.dest, target.pid)?;
        if !same_pane(target, panes) {
            return Err("El panel de destino cambió. Vuelve a elegirlo.");
        }
        if self.queue(from).is_some_and(|q| q.unconfirmed()) {
            return Err("Revisa el envío sin confirmar antes de mover la cola.");
        }
        let to = &target.dest.session_id;
        match self {
            Self::Store(s) => s.reassign(from, to),
            Self::Unavailable => Err(QueueError::ReadOnly),
            #[cfg(test)]
            Self::Memory(m) => m.lock_ok().reassign(from, to),
        }
        .map_err(|e| error_msg(&e))
    }

    pub fn abort_dispatch(&self, session_id: &str, item: Item) -> Result<bool, QueueError> {
        match self {
            Self::Store(s) => s.abort_dispatch(session_id, item),
            Self::Unavailable => Err(QueueError::ReadOnly),
            #[cfg(test)]
            Self::Memory(m) => Ok(m.lock_ok().abort_dispatch(session_id, item)),
        }
    }

    pub fn plan_send_snapshot(
        &self,
        selected: &[&str],
        snap: &Snapshot,
        hooks_ok: &PanelStatus,
    ) -> SendPlan {
        match self {
            Self::Store(s) => s.plan_send_snapshot(selected, snap, hooks_ok),
            Self::Unavailable => SendPlan::default(),
            #[cfg(test)]
            Self::Memory(m) => m.lock_ok().plan_send_snapshot(selected, snap, hooks_ok),
        }
    }
}

pub(super) struct SendToSlot {
    view: Entity<SendToView>,
    _guard: ModalGuard,
    _sub: Subscription,
}

/// Los fallos llegan en segundo plano, incluso con otro diálogo ya abierto.
/// Un envío múltiple fallido solo debe dejar una copia de su texto.
#[derive(Default)]
pub(super) struct PromptDrafts(std::collections::VecDeque<String>);

impl PromptDrafts {
    fn keep(&mut self, text: &str) {
        if !self.0.iter().any(|s| s == text) {
            self.0.push_back(text.to_string());
        }
    }

    fn current(&self) -> Option<&str> {
        self.0.front().map(String::as_str)
    }

    fn submitted(&mut self, displayed: Option<&str>) {
        if displayed.is_some() && displayed == self.current() {
            self.0.pop_front();
        }
    }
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
        AgentId::Gemini => kind == PaneKind::Bash,
    }
}

impl PromptDestination {
    pub(super) fn from_session(project_id: &str, sv: &SessionView) -> Self {
        Self {
            session_id: sv.session_id.clone(),
            project_id: project_id.to_string(),
            agent: sv.agent,
            cwd: sv.cwd.clone(),
            pid: sv.pid,
        }
    }
}

impl SendTarget {
    fn from_session(
        project_id: &str,
        project_name: &str,
        session: &SessionView,
        queue: Option<&SessionQueue>,
        checked: bool,
    ) -> Self {
        Self {
            dest: PromptDestination::from_session(project_id, session),
            project_name: project_name.to_owned(),
            session_name: panel_view::session_name(session),
            state: session.queue_state(),
            has_pending: session.pending.is_some(),
            queue_len: queue.map_or(0, |q| q.len()),
            in_flight: queue.is_some_and(|q| q.in_flight),
            checked,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PaneCandidate {
    id: PaneId,
    session: String,
    view_id: u64,
    launch_nonce: String,
}

/// Las colas cargadas arrancan pausadas. Al añadir o reanudar se fija aquí su destino en memoria.
#[derive(Clone, Debug)]
pub(super) struct DeliveryRequest {
    dest: PromptDestination,
    pid: Option<u32>,
    panes: Vec<PaneCandidate>,
}

impl DeliveryRequest {
    fn confirmed(target: &VerifiedTarget) -> Self {
        Self {
            dest: target.dest.clone(),
            pid: Some(target.pid),
            panes: vec![PaneCandidate {
                id: target.pane_id,
                session: target.pane_session.clone(),
                view_id: target.view_id,
                launch_nonce: target.launch_nonce.clone(),
            }],
        }
    }

    fn accepts(&self, target: &VerifiedTarget) -> bool {
        self.dest == target.dest
            && self.pid.is_none_or(|pid| pid == target.pid)
            && same_pane(target, &self.panes)
    }

    fn resolve(
        &self,
        pool: &HelperPool,
        distro: &str,
        socket: &str,
        for_write: bool,
    ) -> Result<VerifiedTarget, &'static str> {
        self.resolve_in_batch(pool, distro, socket, for_write, &mut None)
    }

    /// Una consulta de agentes por lote de observaciones. Para escribir se vuelve a consultar.
    fn resolve_in_batch(
        &self,
        pool: &HelperPool,
        distro: &str,
        socket: &str,
        for_write: bool,
        agents: &mut Option<Event>,
    ) -> Result<VerifiedTarget, &'static str> {
        let pid = if matches!(self.dest.agent, AgentId::Claude | AgentId::Antigravity) {
            let Event::Agents(Ok(list)) =
                agents.get_or_insert_with(|| agm_core::monitor::fetch_agents(pool, distro))
            else {
                return Err("no se pudo actualizar el listado de conversaciones");
            };
            listed_pid(&self.dest, list, for_write)?
        } else {
            self.dest
                .pid
                .filter(|p| *p > 1)
                .ok_or("la conversación no tiene un PID verificable")?
        };
        let session =
            sessions::verified_agent_pane(distro, socket, pid, &self.dest.cwd, self.dest.agent);
        self.bind(pid, session.as_deref())
    }

    fn bind(&self, pid: u32, session: Option<&str>) -> Result<VerifiedTarget, &'static str> {
        if self.pid.is_some_and(|expected| expected != pid) {
            return Err("cambió el PID de la conversación");
        }
        let session = session.ok_or("proceso en primer plano, panel o carpeta sin verificar")?;
        let mut matches = self.panes.iter().filter(|p| p.session == session);
        let pane = matches
            .next()
            .ok_or("el proceso no pertenece al panel y proyecto elegidos")?;
        if matches.next().is_some() {
            return Err("varios paneles apuntan a la misma sesión");
        }
        Ok(VerifiedTarget {
            dest: self.dest.clone(),
            pid,
            pane_session: pane.session.clone(),
            pane_id: pane.id,
            view_id: pane.view_id,
            launch_nonce: pane.launch_nonce.clone(),
        })
    }
}

/// El listado del helper combina Claude y Antigravity. Un estado nuevo prevalece sobre
/// una instantánea «Done» anterior, pero una sesión ocupada aún puede recibir una cola.
pub(super) fn listed_pid(
    dest: &PromptDestination,
    list: &[AgentSession],
    for_write: bool,
) -> Result<u32, &'static str> {
    let mut candidates = list
        .iter()
        .filter(|a| a.session_id.as_deref() == Some(&dest.session_id));
    let a = candidates
        .next()
        .ok_or("la conversación ya no aparece en el listado")?;
    let pid = a
        .pid
        .filter(|p| *p > 1)
        .ok_or("la conversación no tiene un PID verificable")?;
    if a.agent != dest.agent
        || a.cwd != dest.cwd
        || candidates.next().is_some()
        || list.iter().filter(|a| a.pid == Some(pid)).count() != 1
    {
        return Err("el listado no identifica un único proceso para esta conversación y carpeta");
    }
    if for_write && !matches!(a.state, AgentState::Idle | AgentState::Done) {
        return Err("el agente ya no está listo para recibir el prompt");
    }
    Ok(pid)
}

pub(super) fn find_project_session<'a>(
    snap: &'a Snapshot,
    sid: &str,
) -> Option<(&'a str, &'a SessionView)> {
    let mut matches = snap
        .projects
        .iter()
        .flat_map(|p| p.sessions.iter().map(move |s| (p.id.as_str(), s)))
        .filter(|(_, s)| s.session_id == sid);
    let found = matches.next()?;
    (matches.next().is_none() && !snap.external.iter().any(|s| s.session_id == sid))
        .then_some(found)
}

/// La ruta se valida tanto al preparar la confirmación como al volver del trabajo en segundo plano.
fn validate_destination<'a>(
    snap: &'a Snapshot,
    dest: &PromptDestination,
    pid: u32,
) -> Result<&'a SessionView, &'static str> {
    let (project, sv) = find_project_session(snap, &dest.session_id)
        .ok_or("la conversación ya no está disponible o es ambigua")?;
    if !sv.is_live() || sv.external || dest.session_id.trim().is_empty() {
        return Err("la conversación ya no está activa en el proyecto");
    }
    if project != dest.project_id
        || sv.agent != dest.agent
        || sv.cwd != dest.cwd
        || !sv.cwd.starts_with('/')
    {
        return Err("cambió el proyecto, el agente o la carpeta");
    }
    if sv.pid != dest.pid || sv.pid.is_some_and(|p| p != pid) {
        return Err("cambió el PID de la conversación");
    }
    if pid <= 1 || (sv.pid.is_none() && dest.agent != AgentId::Claude) {
        return Err("la conversación no tiene un PID verificable");
    }
    if snap
        .live()
        .any(|s| s.session_id != dest.session_id && s.pid == Some(pid))
    {
        return Err("varias conversaciones comparten el proceso");
    }
    Ok(sv)
}

#[derive(Clone, Copy)]
enum DeliveryMode {
    Immediate { had_hooks: bool },
    Queued,
}

fn write_verified<'a>(
    snap: &'a Snapshot,
    target: &VerifiedTarget,
    panes: &[PaneCandidate],
    mode: DeliveryMode,
    hooks_ok: bool,
    reservation: (&SessionQueue, u64),
    write: impl FnOnce() -> bool,
) -> Result<&'a SessionView, &'static str> {
    let sv = validate_destination(snap, &target.dest, target.pid)?;
    if !agm_core::promptq::view_eligible(sv) {
        return Err("la conversación dejó de estar lista o tiene un permiso pendiente");
    }
    if !same_pane(target, panes) {
        return Err("el panel cambió, se cerró o dejó de ser único");
    }
    let (queue, id) = reservation;
    if !queue.can_write(id) {
        return Err("la cola se detuvo o cambió durante la comprobación");
    }
    if !hooks_ok && !matches!(mode, DeliveryMode::Immediate { had_hooks: false }) {
        return Err("se perdió el enlace con los hooks durante la comprobación");
    }
    write()
        .then_some(sv)
        .ok_or("la terminal ya no está disponible o su cola está llena")
}

fn same_pane(target: &VerifiedTarget, panes: &[PaneCandidate]) -> bool {
    let mut matches = panes.iter().filter(|p| p.session == target.pane_session);
    matches.next().is_some_and(|p| {
        p.id == target.pane_id
            && p.view_id == target.view_id
            && p.launch_nonce == target.launch_nonce
    }) && matches.next().is_none()
}

impl WorkspaceView {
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
                            unconfirmed: q.unconfirmed(),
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
                out.push(SendTarget::from_session(
                    &p.id,
                    &pname,
                    s,
                    book.queue(&s.session_id),
                    self.panel_checked.contains(&s.session_id),
                ));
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
        let draft = self.prompt_drafts.current().map(str::to_owned);
        let view = cx.new(|cx| {
            SendToView::new(
                targets,
                book,
                &status,
                can_install,
                draft.as_deref().unwrap_or(""),
                self.queues.storage_notice(),
                cx,
            )
        });
        let _guard = self.gate.block();
        let _sub = cx.subscribe_in(
            &view,
            window,
            move |this, view, ev: &SendToEvent, _w, cx| {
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
                    SendToEvent::Review(selected) => this.review_send(selected, cx),
                    SendToEvent::Resolve(sid, id, received) => {
                        let result = this.queues.review(sid, *id, *received);
                        this.sync_queue_modals(cx);
                        view.update(cx, |v, cx| {
                            v.recovery_result(result.map_err(|e| error_msg(&e)), false, cx)
                        });
                    }
                    SendToEvent::Reassign(from, target) => {
                        let result = this.reassign_queue(from, target, cx);
                        this.sync_queue_modals(cx);
                        view.update(cx, |v, cx| v.recovery_result(result, true, cx));
                    }
                    SendToEvent::Send {
                        text,
                        selected,
                        plan,
                    } => {
                        this.send_to = None;
                        this.restore = this.prev_focus;
                        this.focus_pending = true;
                        this.focus_now(this.prev_focus, cx);
                        this.prompt_drafts.submitted(draft.as_deref());
                        this.execute_multi_send(text, selected, plan, cx);
                    }
                }
                cx.notify();
            },
        );
        self.send_to = Some(SendToSlot { view, _guard, _sub });
        cx.notify();
    }

    /// La confirmación solo cambia el destino en disco. Nunca reanuda ni despacha la cola.
    fn reassign_queue(
        &mut self,
        from: &str,
        target: &VerifiedTarget,
        cx: &App,
    ) -> Result<(), &'static str> {
        let snap = self.snapshot.as_ref().ok_or("Sin sesiones disponibles.")?;
        self.queues
            .reassign(from, snap, target, &self.live_panes(&target.dest, cx))?;
        let to = &target.dest.session_id;
        self.queue_destinations.remove(from);
        self.queue_destinations
            .insert(to.clone(), DeliveryRequest::confirmed(target));
        Ok(())
    }

    /// Abre el editor de cola para `session_id`.
    pub(crate) fn open_queue_editor(&mut self, sid: &str, window: &Window, cx: &mut Context<Self>) {
        if self.confirm.is_some() {
            return;
        }
        let Some(snap) = &self.snapshot else {
            return;
        };
        let Some((proj_id, sv)) = find_project_session(snap, sid) else {
            self.notice =
                Some("Solo las sesiones en proyectos abiertos tienen cola de entrega.".into());
            cx.notify();
            return;
        };
        let dest = PromptDestination::from_session(proj_id, sv);
        let project_name = self
            .ws
            .tabs
            .iter()
            .find(|t| t.session == proj_id)
            .map(title)
            .unwrap_or_else(|| proj_id.to_string());
        let session_name = panel_view::session_name(sv);
        let (agent, state, has_pending) = (sv.agent, sv.queue_state(), sv.pending.is_some());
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
                self.queues.storage_notice(),
                cx,
            )
        });
        let _guard = self.gate.block();
        let _sub = cx.subscribe_in(
            &view,
            window,
            move |this, view, ev: &QueueModalEvent, _w, cx| {
                match ev {
                    QueueModalEvent::Close => {
                        this.queue_ed = None;
                        this.restore = this.prev_focus;
                        this.focus_pending = true;
                        this.focus_now(this.prev_focus, cx);
                    }
                    QueueModalEvent::InstallHooks => this.run_install_hooks(cx),
                    QueueModalEvent::Resolve(sid, id, received) => {
                        let result = this.queues.review(sid, *id, *received);
                        view.update(cx, |v, cx| v.review_result(result, cx));
                        this.sync_queue_modals(cx);
                    }
                    QueueModalEvent::TogglePause(sid, paused) => {
                        if *paused || this.panel_status.hooks_available(dest.agent) {
                            if !*paused && !this.queue_destinations.contains_key(sid) {
                                this.queue_destinations
                                    .insert(sid.clone(), this.delivery_request(&dest, cx));
                            }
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
                        let first = this
                            .queues
                            .queue(sid)
                            .is_none_or(|q| q.is_empty() && !q.in_flight);
                        let result = this.queues.enqueue(sid, text).map(|_| ());
                        view.update(cx, |v, cx| v.submission_result(result, cx));
                        if result.is_ok() {
                            if first || !this.queue_destinations.contains_key(sid) {
                                this.queue_destinations
                                    .insert(sid.clone(), this.delivery_request(&dest, cx));
                            }
                            if this.panel_status.hooks_available(dest.agent) {
                                this.dispatch_queues(cx);
                            }
                        }
                        this.sync_queue_modals(cx);
                    }
                    QueueModalEvent::Edit(sid, item_id, new_text) => {
                        let result = this.queues.edit_item(sid, *item_id, new_text);
                        view.update(cx, |v, cx| v.submission_result(result, cx));
                        this.sync_queue_modals(cx);
                    }
                }
                cx.notify();
            },
        );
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
                .map_or((SessionState::Unknown, false), |(_, sv)| {
                    (sv.queue_state(), sv.pending.is_some())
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

    fn delivery_request(&self, dest: &PromptDestination, cx: &App) -> DeliveryRequest {
        DeliveryRequest {
            dest: dest.clone(),
            pid: dest.pid,
            panes: self.live_panes(dest, cx),
        }
    }

    /// Nunca se cambia de pestaña por coincidencia de ruta, ni se elige el primer panel del proveedor.
    fn live_panes(&self, dest: &PromptDestination, cx: &App) -> Vec<PaneCandidate> {
        let mut tabs = self
            .ws
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, tab)| tab.session == dest.project_id);
        let Some((i, tab)) = tabs.next() else {
            return vec![];
        };
        if tabs.next().is_some() || !std::path::Path::new(&dest.cwd).starts_with(&tab.cwd) {
            return vec![];
        }
        let Some(tp) = self.views.get(i) else {
            return vec![];
        };
        tp.panes
            .iter()
            .filter(|(_, p)| {
                pane_matches_agent(p.kind, dest.agent) && p.view.read(cx).session_alive()
            })
            .map(|(id, p)| PaneCandidate {
                id: *id,
                session: p.session.clone(),
                view_id: p.view.entity_id().as_u64(),
                launch_nonce: p.view.read(cx).launch_nonce().to_owned(),
            })
            .collect()
    }

    fn review_send(&self, selected: &[PromptDestination], cx: &mut Context<Self>) {
        let Some(view) = self.send_to_view() else {
            return;
        };
        let Some(pc) = &self.cfg.panel else {
            view.update(cx, |v, cx| {
                v.reviewed(Err("Sin conexión para verificar el destino.".into()), cx)
            });
            return;
        };
        let requests: Vec<_> = selected
            .iter()
            .map(|d| self.delivery_request(d, cx))
            .collect();
        let (pool, distro, socket) = (pc.pool.clone(), pc.distro.clone(), pc.socket.clone());
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    requests
                        .iter()
                        .map(|r| {
                            r.resolve(&pool, &distro, &socket, false).map_err(|why| {
                                format!("{} · {} · {why}", r.dest.agent.label(), r.dest.session_id)
                            })
                        })
                        .collect::<Result<Vec<_>, _>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.send_to_view().as_ref() != Some(&view) {
                    return;
                }
                let result = result.and_then(|targets| {
                    let snap = this.snapshot.as_ref().ok_or("Sin sesiones disponibles")?;
                    for t in &targets {
                        validate_destination(snap, &t.dest, t.pid)?;
                        if !same_pane(t, &this.live_panes(&t.dest, cx)) {
                            return Err("El panel cambió durante la comprobación.".to_string());
                        }
                    }
                    Ok(targets)
                });
                view.update(cx, |v, cx| v.reviewed(result, cx));
            });
        })
        .detach();
    }

    /// Confirmación manual. No convertir una entrega inmediata en diferida sin que el usuario lo elija.
    fn execute_multi_send(
        &mut self,
        text: &str,
        selected: &[VerifiedTarget],
        plan: &SendPlan,
        cx: &mut Context<Self>,
    ) {
        let Some(snap) = self.snapshot.as_ref() else {
            self.keep_draft(text, "sin sesiones disponibles");
            return;
        };
        let ids: Vec<_> = selected
            .iter()
            .map(|t| t.dest.session_id.as_str())
            .collect();
        let current = self
            .queues
            .plan_send_snapshot(&ids, snap, &self.panel_status);
        if current.now != plan.now || current.queued != plan.queued || !current.skipped.is_empty() {
            self.keep_draft(text, "cambió el estado de la conversación o de su cola");
            return;
        }
        for target in selected {
            if let Err(why) = validate_destination(snap, &target.dest, target.pid) {
                self.keep_draft(text, why);
                return;
            }
            if !same_pane(target, &self.live_panes(&target.dest, cx)) {
                self.keep_draft(text, "el panel de destino ya no está disponible");
                return;
            }
            let sid = &target.dest.session_id;
            if plan.queued.contains(sid)
                && self.queues.queue(sid).is_some_and(|q| !q.is_empty())
                && self
                    .queue_destinations
                    .get(sid)
                    .is_some_and(|original| !original.accepts(target))
            {
                self.keep_draft(
                    text,
                    "la cola existente está vinculada a otro destino. Revisa su cola en el Panel",
                );
                return;
            }
        }
        if plan.now.is_empty() {
            self.notice = Some(format!(
                "Prompt encolado en {} sesión(es).",
                plan.queued.len()
            ));
        }
        for target in selected {
            let sid = &target.dest.session_id;
            let request = DeliveryRequest::confirmed(target);
            if plan.queued.contains(sid) {
                let first = self.queues.queue(sid).is_none_or(|q| q.is_empty());
                if let Err(e) = self.queues.enqueue(sid, text) {
                    self.keep_draft(text, error_msg(&e));
                } else if first {
                    self.queue_destinations.insert(sid.clone(), request);
                } else {
                    self.queue_destinations
                        .entry(sid.clone())
                        .or_insert(request);
                }
            } else {
                match self.queues.begin_immediate(sid, text) {
                    Ok(dispatch) => self.deliver_to_session(
                        request,
                        dispatch,
                        DeliveryMode::Immediate {
                            had_hooks: self.panel_status.hooks_available(target.dest.agent),
                        },
                        cx,
                    ),
                    Err(e) => self.keep_draft(text, error_msg(&e)),
                }
            }
        }
        self.sync_queue_modals(cx);
    }

    pub(super) fn dispatch_queues(&mut self, cx: &mut Context<Self>) {
        let Some(snap) = &self.snapshot else { return };
        let dispatches = match self.queues.on_snapshot(snap, &self.panel_status) {
            Ok(ds) => ds,
            Err(e) => {
                self.notice = Some(error_msg(&e).into());
                return;
            }
        };
        for d in dispatches {
            let Some(request) = self.queue_destinations.get(&d.session_id).cloned() else {
                self.reject_delivery(d, "revisa el destino al reanudar la cola", cx);
                continue;
            };
            self.deliver_to_session(request, d, DeliveryMode::Queued, cx);
        }
    }

    fn deliver_to_session(
        &mut self,
        request: DeliveryRequest,
        dispatch: Dispatch,
        mode: DeliveryMode,
        cx: &mut Context<Self>,
    ) {
        let Some(pc) = &self.cfg.panel else {
            self.reject_delivery(dispatch, "sin conexión para verificar el destino", cx);
            return;
        };
        let (pool, distro, socket) = (pc.pool.clone(), pc.distro.clone(), pc.socket.clone());
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { request.resolve(&pool, &distro, &socket, true) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let queued = result
                    .and_then(|target| this.finish_deliver(&target, &dispatch.item, mode, cx));
                if let Err(why) = queued {
                    this.reject_delivery(dispatch, why, cx);
                }
            });
        })
        .detach();
    }

    fn finish_deliver(
        &mut self,
        target: &VerifiedTarget,
        item: &Item,
        mode: DeliveryMode,
        cx: &mut Context<Self>,
    ) -> Result<(), &'static str> {
        let sid = &target.dest.session_id;
        let snap = self.snapshot.as_ref().ok_or("sin sesiones disponibles")?;
        let queue = self.queues.queue(sid).ok_or("la cola se cerró")?;
        let panes = self.live_panes(&target.dest, cx);
        let view = self
            .ws
            .tabs
            .iter()
            .position(|t| t.session == target.dest.project_id)
            .and_then(|i| self.views.get(i))
            .and_then(|tp| tp.panes.get(&target.pane_id))
            .map(|p| p.view.clone())
            .ok_or("el panel ya no existe")?;
        let id = item.id;
        let hooks = self.panel_status.hooks_available(target.dest.agent);
        let (sender, receipt) = futures::channel::oneshot::channel();
        let before = write_verified(snap, target, &panes, mode, hooks, (&queue, id), || {
            view.update(cx, |v, _| {
                let bytes = agm_core::promptq::send_bytes(&item.text, v.bracketed_paste());
                v.send_prompt_bytes(
                    &bytes,
                    Box::new(move |ok| {
                        let _ = sender.send(ok);
                    }),
                )
            })
        })?
        .clone();
        self.pane_sessions
            .insert(target.pane_session.clone(), sid.clone());
        self.queue_destinations
            .insert(sid.clone(), DeliveryRequest::confirmed(target));

        // Una desconexión del escritor, incluso sin acuse, puede haber escrito parte del prompt.
        // El turno puede haber llegado mientras esperábamos. Se evalúa desde la marca previa.
        let target = target.clone();
        cx.spawn(async move |this, cx| {
            let written = receipt.await.unwrap_or(false);
            let _ = this.update(cx, |this, cx| {
                let ack = written
                    && hooks
                    && this.panel_status.hooks_available(target.dest.agent)
                    && this
                        .snapshot
                        .as_ref()
                        .is_some_and(|s| validate_destination(s, &target.dest, target.pid).is_ok())
                    && same_pane(&target, &this.live_panes(&target.dest, cx));
                let result = this.queues.written(&before, id, ack);
                let sid = &before.session_id;
                if let Err(e) = result {
                    if e == QueueError::BadSession {
                        this.delivery_notice(sid, "Sin confirmar · La sesión cambió durante la escritura. Revisa la conversación.", cx);
                    } else if e != QueueError::NotFound {
                        this.delivery_notice(sid, error_msg(&e), cx);
                    }
                } else if !ack {
                    this.delivery_notice(
                        sid,
                        "Sin confirmar · Revisa la conversación y su cola.",
                        cx,
                    );
                } else {
                    (this.cfg.log)(format!(
                        "Escritura de prompt confirmada en panel {}",
                        target.pane_session
                    ));
                    this.dispatch_queues(cx);
                }
                this.sync_queue_modals(cx);
                cx.notify();
            });
        })
        .detach();
        self.sync_queue_modals(cx);
        cx.notify();
        Ok(())
    }

    fn keep_draft(&mut self, text: &str, why: &str) {
        self.prompt_drafts.keep(text);
        self.notice = Some(format!(
            "Envío bloqueado · {why}. Borrador en «Enviar a…» (Ctrl+Shift+Q)."
        ));
    }

    /// Solo se llama si el escritor rechazó el bloque entero o no llegamos a invocarlo.
    fn reject_delivery(&mut self, dispatch: Dispatch, why: &str, cx: &mut Context<Self>) {
        let sid = &dispatch.session_id;
        match self.queues.abort_dispatch(sid, dispatch.item) {
            Ok(true) => {
                // Tras un rechazo inequívoco se deberá volver a elegir la sesión al reanudar.
                self.queue_destinations.remove(sid);
                self.delivery_notice(sid, &format!("Pendiente · Cola en pausa · {why}"), cx)
            }
            Ok(false) => return, // La reserva ya no existe (p. ej., descarte explícito al cerrar).
            Err(e) => self.delivery_notice(sid, error_msg(&e), cx),
        }
        self.sync_queue_modals(cx);
        cx.notify();
    }

    fn delivery_notice(&mut self, sid: &str, why: &str, cx: &mut Context<Self>) {
        (self.cfg.log)(format!("cola/envío · {sid} · {why}"));
        self.notice = Some(why.into());
        if let Some(slot) = &self.queue_ed {
            if slot.view.read(cx).session_id() == sid {
                slot.view.update(cx, |v, cx| v.delivery_error(why, cx));
            }
        }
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
    pub(super) fn apply_close_queues(
        &self,
        sids: &[String],
        keep: bool,
    ) -> Result<(), &'static str> {
        let action = if keep {
            CloseAction::Keep
        } else {
            CloseAction::Discard
        };
        self.queues
            .close_sessions(sids, action)
            .map_err(|e| error_msg(&e))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        listed_pid, pane_matches_agent, write_verified, DeliveryMode, DeliveryRequest,
        PaneCandidate, PromptDestination, QueueBackend, SendTarget, VerifiedTarget,
    };
    use agm_core::claude::{parse_agents, AgentId, AgentState};
    use agm_core::layout::PaneKind;
    use agm_core::panel::{Pending, ProjectView, SessionState, SessionView, Snapshot, Source};
    use agm_core::promptq::{send_bytes, CloseAction, SessionQueue};

    fn sv(id: &str, agent: AgentId, st: SessionState) -> SessionView {
        SessionView {
            session_id: id.into(),
            agent,
            cwd: "/home/u/p".into(),
            name: None,
            state: st,
            turn: Default::default(),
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

    const DIRECT: DeliveryMode = DeliveryMode::Immediate { had_hooks: true };

    #[test]
    fn solo_listas_no_marca_el_fin_visual_de_codex() {
        use agm_core::promptq::{is_eligible, plan_send};

        let mut visible = sv("fg:codex:p-0", AgentId::Codex, SessionState::Done);
        visible.source = Source::Reconciled;
        let ready = sv("cx-hook", AgentId::Codex, SessionState::Done);
        let targets = [&visible, &ready]
            .map(|session| SendTarget::from_session("p", "Proyecto", session, None, false));
        let selected: Vec<_> = targets
            .iter()
            .filter(|t| is_eligible(t.state, t.has_pending))
            .map(|t| t.dest.session_id.as_str())
            .collect();
        assert_eq!(selected, ["cx-hook"]);
        let plan = plan_send(&selected, targets.iter().map(SendTarget::as_status), true);
        assert_eq!(plan.now, ["cx-hook"]);
        assert!(plan.queued.is_empty());
        assert!(plan.skipped.is_empty());
    }

    #[test]
    fn confirmar_otro_envio_no_borra_borradores_llegados_durante_el_dialogo() {
        let mut drafts = super::PromptDrafts::default();
        let open = drafts.current().map(str::to_owned);
        drafts.keep("primero\ncon tilde á");
        drafts.keep("primero\ncon tilde á");
        drafts.submitted(open.as_deref());
        assert_eq!(drafts.current(), Some("primero\ncon tilde á"));
        let recovering = drafts.current().map(str::to_owned);
        drafts.keep("segundo");
        drafts.submitted(recovering.as_deref());
        assert_eq!(drafts.current(), Some("segundo"));
        drafts.submitted(Some("segundo"));
        assert_eq!(drafts.current(), None);
    }

    /// Dos conversaciones del mismo proveedor y carpeta. El usuario eligió la segunda.
    pub(super) fn selected(agent: AgentId) -> (Snapshot, VerifiedTarget, Vec<PaneCandidate>) {
        let mut first = sv("a", agent, SessionState::Done);
        first.pid = Some(101);
        let mut second = sv("b", agent, SessionState::Done);
        second.pid = Some(102);
        let request = DeliveryRequest {
            dest: PromptDestination::from_session("p-0", &second),
            pid: second.pid,
            panes: (1..=2)
                .map(|id| PaneCandidate {
                    id,
                    session: format!("p-0-{id}"),
                    view_id: u64::from(id),
                    launch_nonce: format!("arranque-{id}"),
                })
                .collect(),
        };
        let snap = Snapshot {
            rev: 1,
            projects: vec![ProjectView {
                id: "p-0".into(),
                state: Some(SessionState::Done),
                since_ms: Some(0),
                sessions: vec![first, second],
            }],
            external: vec![],
        };
        let target = request.bind(102, Some("p-0-2")).unwrap();
        (snap, target, request.panes)
    }

    fn reserved() -> (SessionQueue, u64) {
        let qb = QueueBackend::memory();
        let id = qb.begin_immediate("b", "texto").unwrap().item.id;
        (qb.queue("b").unwrap(), id)
    }

    /// Usa la barrera final de producción y sustituye solo el escritor de la PTY.
    fn check_write(
        snap: &Snapshot,
        target: &VerifiedTarget,
        panes: &[PaneCandidate],
        mode: DeliveryMode,
        hooks_ok: bool,
        reservation: &(SessionQueue, u64),
        expected: usize,
    ) {
        let mut writes = 0;
        let mut bytes = Vec::new();
        let result = write_verified(
            snap,
            target,
            panes,
            mode,
            hooks_ok,
            (&reservation.0, reservation.1),
            || {
                writes += 1;
                bytes.extend(send_bytes("texto", false));
                true
            },
        );
        assert_eq!(writes, expected, "{result:?}");
        assert_eq!(bytes, b"texto\r".repeat(expected));
        if expected == 0 {
            assert!(!result.unwrap_err().is_empty());
        } else {
            result.unwrap();
        }
    }

    #[test]
    fn solo_escribe_una_vez_en_el_segundo_panel_confirmado() {
        for agent in [
            AgentId::Claude,
            AgentId::Antigravity,
            AgentId::Codex,
            AgentId::OpenCode,
            AgentId::Gemini,
        ] {
            let (snap, target, panes) = selected(agent);
            assert_eq!(target.pane_id, 2);
            check_write(&snap, &target, &panes, DIRECT, true, &reserved(), 1);
            let mut req = DeliveryRequest::confirmed(&target);
            assert!(req.accepts(&target));
            let mut changed = target.clone();
            changed.pid += 1;
            assert!(!req.accepts(&changed));
            changed = target.clone();
            changed.view_id += 1;
            assert!(!req.accepts(&changed));
            changed = target.clone();
            changed.dest.cwd.push_str("/otra");
            assert!(!req.accepts(&changed));
            assert_eq!(req.bind(102, Some("p-0-2")), Ok(target.clone()));
            assert!(req.bind(102, None).is_err()); // El proceso terminó durante la comprobación.
            assert!(req.bind(101, Some("p-0-2")).is_err());
            assert!(req.bind(102, Some("p-0-1")).is_err());
            req.panes.push(panes[1].clone());
            assert!(req.bind(102, Some("p-0-2")).is_err());
        }
    }

    #[test]
    fn gemini_desde_bash_sin_pid_no_escribe_aunque_solo_quede_un_panel() {
        assert!(pane_matches_agent(PaneKind::Bash, AgentId::Gemini));
        let (mut snap, mut target, panes) = selected(AgentId::Gemini);
        snap.projects[0].sessions[1].pid = None;
        target.dest.pid = None;
        check_write(&snap, &target, &panes[1..], DIRECT, true, &reserved(), 0);
    }

    #[test]
    fn cero_bytes_si_cambia_la_conversacion_o_su_estado() {
        let (snap, target, panes) = selected(AgentId::Codex);
        let blocked = |s: &Snapshot| check_write(s, &target, &panes, DIRECT, true, &reserved(), 0);
        let mut other_tab = snap.clone();
        other_tab.projects[0].id = "p-1".into(); // Misma carpeta en otra pestaña.
        blocked(&other_tab);
        let mut duplicate = snap.clone();
        let selected = snap.projects[0].sessions[1].clone();
        duplicate.projects[0].sessions.push(selected.clone());
        blocked(&duplicate);
        let mut external = snap.clone();
        external.external.push(selected);
        blocked(&external);
        let mut shared_pid = snap.clone();
        shared_pid.projects[0].sessions[0].pid = Some(102);
        blocked(&shared_pid);
        let changes: &[fn(&mut SessionView)] = &[
            |s| s.agent = AgentId::OpenCode,
            |s| s.session_id = "otra".into(),
            |s| s.cwd = "/home/u/p/sub".into(),
            |s| s.pid = Some(103),
            |s| s.pid = None,
            |s| s.external = true,
            |s| s.state = SessionState::Working,
            |s| s.state = SessionState::Ended,
            |s| s.state = SessionState::WaitingPermission,
            |s| s.state = SessionState::WaitingInput,
            |s| s.state = SessionState::Unknown,
            |s| {
                s.pending = Some(Pending {
                    tool: "Bash".into(),
                    summary: String::new(),
                    requested_ms: 0,
                    seq: 1,
                    gen: 1,
                    expired: false,
                })
            },
        ];
        for change in changes {
            let mut after = snap.clone();
            change(&mut after.projects[0].sessions[1]);
            blocked(&after);
        }
    }

    #[test]
    fn cero_bytes_si_el_panel_se_cierra_se_duplica_o_se_reinicia() {
        let (snap, target, panes) = selected(AgentId::OpenCode);
        let blocked =
            |p: &[PaneCandidate]| check_write(&snap, &target, p, DIRECT, true, &reserved(), 0);
        blocked(&panes[..1]);
        blocked(&[panes[1].clone(), panes[1].clone()]);
        let changes: &[fn(&mut PaneCandidate)] = &[
            |p| p.id += 1,
            |p| p.session = "p-1-2".into(),
            |p| p.view_id += 1,
            |p| p.launch_nonce = "reinicio".into(),
        ];
        for change in changes {
            let mut after = panes.clone();
            change(&mut after[1]);
            blocked(&after);
        }
        let (queue, id) = reserved();
        assert!(
            write_verified(&snap, &target, &panes, DIRECT, true, (&queue, id), || false).is_err()
        );
    }

    #[test]
    fn listado_fresco_exige_id_pid_carpeta_proveedor_unicos_y_agente_listo() {
        let mut list = parse_agents(
            br#"[
            {"sessionId":"a","pid":101,"cwd":"/home/u/p","status":"idle"},
            {"sessionId":"b","pid":102,"cwd":"/home/u/p","status":"idle"}
        ]"#,
        )
        .unwrap();
        let (mut snap, mut target, panes) = selected(AgentId::Claude);
        let dest = &mut target.dest;
        dest.pid = None;
        snap.projects[0].sessions[1].pid = None;
        assert_eq!(listed_pid(dest, &list, true), Ok(102));
        assert!(listed_pid(dest, &list[..1], true).is_err());
        let mut duplicate = list.clone();
        duplicate[0].session_id = Some("b".into());
        assert!(listed_pid(dest, &duplicate, false).is_err());
        duplicate[0] = list[0].clone();
        duplicate[0].pid = Some(102);
        assert!(listed_pid(dest, &duplicate, false).is_err());
        list[1].state = AgentState::Blocked;
        assert_eq!(listed_pid(dest, &list, false), Ok(102));
        assert!(listed_pid(dest, &list, true).is_err());
        list[1].state = AgentState::Idle;
        list[1].agent = AgentId::Antigravity;
        assert!(listed_pid(dest, &list, true).is_err());
        list[1].agent = AgentId::Claude;
        list[1].cwd.push_str("/sub");
        assert!(listed_pid(dest, &list, true).is_err());
        check_write(&snap, &target, &panes, DIRECT, true, &reserved(), 1);
    }

    #[test]
    fn cero_bytes_si_se_pierden_hooks_o_cambia_la_cola_antes_de_escribir() {
        let (snap, target, panes) = selected(AgentId::Antigravity);
        let qb = QueueBackend::memory();
        check_write(&snap, &target, &panes, DIRECT, false, &reserved(), 0);
        check_write(
            &snap,
            &target,
            &panes,
            DeliveryMode::Immediate { had_hooks: false },
            false,
            &reserved(),
            1,
        );
        let check = |id, hooks_ok, count| {
            check_write(
                &snap,
                &target,
                &panes,
                DeliveryMode::Queued,
                hooks_ok,
                &(qb.queue("b").unwrap(), id),
                count,
            );
        };
        let id = qb.enqueue("b", "texto").unwrap();
        check(id, true, 0);
        let dispatch = qb.on_snapshot(&snap, true).unwrap().pop().unwrap();
        assert!(qb.begin_immediate("b", "otro").is_err());
        check(id, false, 0);
        qb.set_paused("b", true).unwrap();
        check(id, true, 0);
        assert!(qb.abort_dispatch("b", dispatch.item).unwrap());
        assert_eq!(qb.queue("b").unwrap().items[0].text, "texto");
        qb.set_paused("b", false).unwrap();
        let next = qb.on_snapshot(&snap, true).unwrap().pop().unwrap();
        check(id, true, 0); // Un callback del intento anterior no puede usar la nueva reserva.
        check(next.item.id, true, 1);
    }

    #[test]
    fn rechazo_de_pty_y_perdida_de_acuse_no_duplica_el_prompt() {
        let (snap, target, panes) = selected(AgentId::Codex);
        let qb = QueueBackend::memory();
        let d = qb.begin_immediate("b", "primero").unwrap();
        let q = qb.queue("b").unwrap();
        // El texto ya existe al invocar el escritor, incluso para una entrega inmediata.
        let result = write_verified(
            &snap,
            &target,
            &panes,
            DIRECT,
            true,
            (&q, d.item.id),
            || {
                assert_eq!(qb.queue("b").unwrap().items[0].text, "primero");
                false
            },
        );
        assert!(result.is_err());
        assert!(qb.abort_dispatch("b", d.item).unwrap());
        let q = qb.queue("b").unwrap();
        assert!(q.paused && !q.unconfirmed());
        assert_eq!(q.len(), 1);
        assert!(qb.on_snapshot(&snap, true).unwrap().is_empty());
        qb.set_paused("b", false).unwrap();
        let d = qb.on_snapshot(&snap, true).unwrap().pop().unwrap();
        let q = qb.queue("b").unwrap();
        let before = write_verified(
            &snap,
            &target,
            &panes,
            DeliveryMode::Queued,
            true,
            (&q, d.item.id),
            || true,
        )
        .unwrap();
        qb.written(before, d.item.id, false).unwrap();
        let q = qb.queue("b").unwrap();
        assert!(q.paused && q.unconfirmed());
        assert!(!qb.set_paused("b", false).unwrap());
        assert!(qb.on_snapshot(&snap, true).unwrap().is_empty());
        qb.review("b", d.item.id, false).unwrap();
        let q = qb.queue("b").unwrap();
        assert!(q.paused && !q.unconfirmed());
        assert_eq!(q.len(), 1);
        assert_eq!(q.items[0].text, "primero");
    }

    #[test]
    fn antes_de_escribir_ya_se_recupera_el_texto_en_pausa_y_se_exige_revisar() {
        use agm_core::promptq::QueueStore;
        let (snap, target, panes) = selected(AgentId::Codex);
        let dir = std::env::temp_dir().join(format!(
            "agcia-ui-174-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let open = || QueueBackend::from_opt(Some(std::sync::Arc::new(QueueStore::open(&dir))));
        let qb = open();
        let d = qb.begin_immediate("b", "primero").unwrap();
        let q = qb.queue("b").unwrap();
        write_verified(
            &snap,
            &target,
            &panes,
            DIRECT,
            true,
            (&q, d.item.id),
            || {
                // El lector no comparte ni el mutex ni el libro del escritor.
                let recovered = open();
                let q = recovered.queue("b").unwrap();
                assert!(q.paused && q.unconfirmed());
                assert_eq!(q.items[0].text, "primero");
                assert!(recovered.on_snapshot(&snap, true).unwrap().is_empty());
                true
            },
        )
        .unwrap();
        let restarted = open();
        let mut next = snap.clone();
        next.projects[0].sessions[1].session_id = "nueva".into();
        let mut dest = target;
        dest.dest.session_id = "nueva".into();
        assert!(restarted.reassign("b", &next, &dest, &panes).is_err());
        let id = restarted.queue("b").unwrap().items[0].id;
        restarted.review("b", id, false).unwrap();
        assert!(restarted.reassign("b", &next, &dest, &[]).is_err());
        let mut changed = next.clone();
        changed.projects[0].sessions[1].pid = Some(300);
        assert!(restarted.reassign("b", &changed, &dest, &panes).is_err());
        changed = next.clone();
        changed.projects[0]
            .sessions
            .push(snap.projects[0].sessions[1].clone());
        assert!(restarted.reassign("b", &changed, &dest, &panes).is_err());
        assert_eq!(open().queue("b").unwrap().items[0].text, "primero");
        restarted.reassign("b", &next, &dest, &panes).unwrap();
        assert!(restarted.on_snapshot(&next, true).unwrap().is_empty());
        let after = open();
        assert!(after.queue("b").is_none());
        let moved = after.queue("nueva").unwrap();
        assert!(moved.paused && !moved.unconfirmed());
        assert_eq!(moved.items[0].text, "primero");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn codex_recibo_tardio_se_correlaciona_con_la_marca_previa_a_la_escritura() {
        let (mut snap, target, panes) = selected(AgentId::Codex);
        let qb = QueueBackend::memory();
        let d = qb.begin_immediate("b", "primero").unwrap();
        qb.enqueue("b", "segundo").unwrap();
        let q = qb.queue("b").unwrap();
        let before = write_verified(
            &snap,
            &target,
            &panes,
            DIRECT,
            true,
            (&q, d.item.id),
            || true,
        )
        .unwrap()
        .clone();
        let turn = &mut snap.projects[0].sessions[1].turn;
        turn.turn_id = Some([7; 32]);
        turn.seq = 2;
        turn.prompt = Some(agm_core::panel::prompt_hash("primero"));
        assert!(qb.on_snapshot(&snap, true).unwrap().is_empty());
        qb.written(&before, d.item.id, true).unwrap();
        let ds = qb.on_snapshot(&snap, true).unwrap();
        assert_eq!(ds.len(), 1);
        assert_eq!(ds[0].item.text, "segundo");
        qb.written(&snap.projects[0].sessions[1], ds[0].item.id, true)
            .unwrap();
        assert!(qb.on_snapshot(&snap, true).unwrap().is_empty());
        assert_eq!(qb.queue("b").unwrap().len(), 1);
        qb.set_paused("b", true).unwrap();
        qb.review("b", ds[0].item.id, true).unwrap();
        assert!(qb.queue("b").is_none());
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
    fn en_modo_temporal_no_se_reserva_ni_se_encola_sin_almacen() {
        let qb = QueueBackend::from_opt(None);
        let (snap, _, _) = selected(AgentId::Codex);
        assert!(qb.storage_notice().unwrap().contains("modo normal"));
        assert!(qb.begin_immediate("b", "texto").is_err());
        assert!(qb.enqueue("b", "texto").is_err());
        assert!(qb.on_snapshot(&snap, true).unwrap().is_empty());
        assert!(qb.snapshot().is_empty());
    }

    #[test]
    fn backend_en_memoria_encola_despacha_y_respeta_hooks_y_cierre() {
        let qb = QueueBackend::memory();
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
        assert!(qb.on_snapshot(&snap, false).unwrap().is_empty());
        assert_eq!(qb.queue("s-claude").unwrap().len(), 2);

        qb.set_paused("s-claude", false).unwrap();
        // Con hooks despacha solo la sesión en Done (s-claude), s-agy sigue Working
        let ds = qb.on_snapshot(&snap, true).unwrap();
        assert_eq!(ds.len(), 1);
        assert_eq!(ds[0].session_id, "s-claude");
        assert_eq!(ds[0].item.text, "uno");

        // Al cerrar conservando la cola se protege también el texto en tránsito.
        qb.close_sessions(&["s-claude".into()], CloseAction::Keep)
            .unwrap();
        let q = qb.queue("s-claude").unwrap();
        assert_eq!(q.len(), 2);
        assert!(q.unconfirmed() && q.paused && !q.in_flight);
        qb.close_sessions(&["s-agy".into()], CloseAction::Discard)
            .unwrap();
        assert!(qb.queue("s-agy").is_none());
    }

    #[test]
    fn revalidacion_y_abort_dispatch_conservan_orden_en_cola_multiagente() {
        let qb = QueueBackend::memory();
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
        let ds = qb.on_snapshot(&snap_done, true).unwrap();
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
        assert!(qb.on_snapshot(&snap_done, true).unwrap().is_empty());

        // Reanudar y mover el tercero arriba.
        qb.move_item("s-agy", 2, 0).unwrap();
        qb.set_paused("s-agy", false).unwrap();
        let ds2 = qb.on_snapshot(&snap_done, true).unwrap();
        assert_eq!(ds2.len(), 1);
        assert_eq!(ds2[0].item.text, "tercero");
    }
}
