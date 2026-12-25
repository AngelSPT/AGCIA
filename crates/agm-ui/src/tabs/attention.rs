//! Story 180. El evento elige la conversación. Solo el ID exacto del panel o su
//! proceso verificado permiten el salto, incluso en pestañas con la misma raíz.
use super::*;
use crate::queue_modals::PromptDestination;
use agm_core::{claude::AgentId, layout::PaneId};

const NONE: &str = "No hay sesiones que requieran atención.";
const AMBIGUOUS: &str = "No se pudo identificar un único terminal para esta sesión.";
const EXTERNAL: &str = "La sesión pendiente está fuera de los proyectos abiertos.";
const CHANGED: &str = "La sesión o el terminal cambió durante la comprobación.";

/// Solo metadatos. No se copia al hilo de trabajo el contenido de la tarjeta.
#[derive(PartialEq, Eq)]
struct Request {
    dest: PromptDestination,
    state: SessionState,
    since: u64,
    permission: Option<(usize, u64)>,
}

impl Request {
    fn new(snap: &Snapshot, sid: &str) -> Option<Self> {
        let (project, live) = queue_glue::find_project_session(snap, sid)?;
        if live.external || !live.needs_attention() || live.session_id.trim().is_empty() {
            return None;
        }
        Some(Self {
            dest: PromptDestination::from_session(project, live),
            state: live.state,
            since: live.since_ms,
            permission: live.pending.as_ref().map(|p| (p.gen, p.seq)),
        })
    }

    fn current(&self, snap: &Snapshot, pid: u32) -> bool {
        let Some(mut current) = Self::new(snap, &self.dest.session_id) else {
            return false;
        };
        // El mismo PID puede llegar por el listado mientras se consulta tmux.
        if self.dest.pid.is_none() && current.dest.pid == Some(pid) {
            current.dest.pid = None;
        }
        pid > 1
            && self.dest.pid.is_none_or(|old| old == pid)
            && *self == current
            && !snap
                .live()
                .any(|s| s.pid == Some(pid) && s.session_id != self.dest.session_id)
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Terminal {
    tab: usize,
    id: PaneId,
    tmux: String,
    view: u64,
    nonce: String,
    agent: Option<AgentId>,
    conversation: Option<String>,
    root: String,
}

impl Terminal {
    fn still_open(&self, current: &Self) -> bool {
        self.tab == current.tab
            && self.id == current.id
            && self.tmux == current.tmux
            && self.view == current.view
            && self.nonce == current.nonce
            && self.root == current.root
            && self.agent == current.agent
            // La captura del ID verificado puede acabar durante la consulta.
            && (self.conversation.is_none() || self.conversation == current.conversation)
    }
}

/// Nunca escoger por carpeta ni por posición. Si hay dos referencias al
/// mismo ID, o si el PID contradice la referencia guardada, no mover el foco.
fn target<'a>(
    dest: &PromptDestination,
    panes: &'a [Terminal],
    verified: Option<&str>,
) -> Option<&'a Terminal> {
    let mut by_id = panes.iter().filter(|p| {
        p.agent == Some(dest.agent) && p.conversation.as_deref() == Some(&dest.session_id)
    });
    let exact = by_id.next();
    if by_id.next().is_some() {
        return None;
    }
    let pane = match verified {
        Some(name) => {
            let pane = panes.iter().find(|p| p.tmux == name)?;
            if pane.agent.is_some_and(|a| a != dest.agent)
                || pane
                    .conversation
                    .as_ref()
                    .is_some_and(|id| id != &dest.session_id)
                || exact.is_some_and(|p| p != pane)
            {
                return None;
            }
            pane
        }
        None if dest.pid.is_none() => exact?,
        None => return None,
    };
    (panes.iter().filter(|p| p.tmux == pane.tmux).count() == 1
        && agm_core::panel::in_project(&dest.cwd, &pane.root))
    .then_some(pane)
}

impl WorkspaceView {
    fn attention_terminals(&self, cx: &App) -> Vec<Terminal> {
        let mut out = Vec::new();
        for (tab, (project, tp)) in self.ws.tabs.iter().zip(&self.views).enumerate() {
            for (&id, pane) in &tp.panes {
                let term = pane.view.read(cx);
                if term.session_alive() {
                    out.push(Terminal {
                        tab,
                        id,
                        tmux: pane.session.clone(),
                        view: pane.view.entity_id().as_u64(),
                        nonce: term.launch_nonce().to_owned(),
                        agent: pane.kind.agent(),
                        conversation: pane.conversation_id.clone(),
                        root: project.cwd.clone(),
                    });
                }
            }
        }
        out
    }

    fn attention_notice(&mut self, msg: &str, cx: &mut Context<Self>) {
        self.notice = Some(format!("Atención · {msg}"));
        cx.notify();
    }

    pub(crate) fn next_attention(&mut self, cx: &mut Context<Self>) {
        self.focus_gen += 1;
        let generation = self.focus_gen;
        if self.focus_pending {
            // La paleta ya se cerró. Restaurar el foco anterior mientras se consulta tmux.
            self.focus_now(self.restore, cx);
        }
        let after = self.attention_after.as_ref().map(|(a, s)| (*a, s.as_str()));
        let Some((snap, next)) = self
            .snapshot
            .as_ref()
            .and_then(|s| s.next_attention(after).map(|session| (s, session)))
        else {
            self.attention_after = None;
            return self.attention_notice(NONE, cx);
        };
        // Avanzar también ante una asociación ambigua para que no bloquee el recorrido.
        self.attention_after = Some((next.agent, next.session_id.clone()));
        if next.external {
            return self.attention_notice(EXTERNAL, cx);
        }
        if panel_view::is_codex_approval(next) {
            // El diálogo ya se verificó en esta vista, incluso si Codex se inició desde Bash.
            let Some((project, _)) = queue_glue::find_project_session(snap, &next.session_id)
            else {
                return self.attention_notice(AMBIGUOUS, cx);
            };
            let (project, sid) = (project.to_owned(), next.session_id.clone());
            return self.focus_session(&project, Some(&sid), cx);
        }
        let Some(request) = Request::new(snap, &next.session_id) else {
            return self.attention_notice(AMBIGUOUS, cx);
        };
        let panes = self.attention_terminals(cx);
        if let Some(pane) = target(&request.dest, &panes, None) {
            return self.focus_attention(pane, cx);
        }
        let Some(pc) = &self.cfg.panel else {
            return self.attention_notice(AMBIGUOUS, cx);
        };
        let (pool, distro, socket) = (pc.pool.clone(), pc.distro.clone(), pc.socket.clone());
        let dest = request.dest.clone();
        cx.spawn(async move |this, cx| {
            let process = cx
                .background_executor()
                .spawn(async move {
                    let pid = match dest.pid {
                        Some(pid) if pid > 1 => pid,
                        None if matches!(dest.agent, AgentId::Claude | AgentId::Antigravity) => {
                            let Event::Agents(Ok(list)) =
                                agm_core::monitor::fetch_agents(&pool, &distro)
                            else {
                                return None;
                            };
                            queue_glue::listed_pid(&dest, &list, false).ok()?
                        }
                        _ => return None,
                    };
                    let tmux = sessions::verified_agent_pane(
                        &distro, &socket, pid, &dest.cwd, dest.agent,
                    )?;
                    Some((pid, tmux))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.focus_gen != generation || this.gate.blocked() {
                    return;
                }
                let Some((pid, tmux)) = process else {
                    return this.attention_notice(AMBIGUOUS, cx);
                };
                let Some(pane) = target(&request.dest, &panes, Some(&tmux)) else {
                    return this.attention_notice(AMBIGUOUS, cx);
                };
                if !this
                    .snapshot
                    .as_ref()
                    .is_some_and(|snap| request.current(snap, pid))
                    || !target(&request.dest, &this.attention_terminals(cx), Some(&tmux))
                        .is_some_and(|live| pane.still_open(live))
                {
                    return this.attention_notice(CHANGED, cx);
                }
                this.focus_attention(pane, cx);
            });
        })
        .detach();
    }

    fn focus_attention(&mut self, pane: &Terminal, cx: &mut Context<Self>) {
        self.focus_terminal(pane.tab, pane.id, cx);
    }

    pub(super) fn focus_terminal(&mut self, tab: usize, id: PaneId, cx: &mut Context<Self>) {
        if !self.views[tab].layout.set_focus(id) {
            return self.attention_notice(CHANGED, cx);
        }
        self.views[tab].sync_zoom();
        let project = &self.ws.tabs[tab].session;
        if self.viewer_maximized.remove(project) {
            if let Some(v) = self.viewers.get(project) {
                v.update(cx, |v, _| v.set_maximized(false));
            }
        }
        self.notice = None;
        self.restore = Restore::Terminal;
        self.activate(tab, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{target, AgentId, PromptDestination, Request, SessionState, Snapshot, Terminal};
    use agm_core::panel::{ProjectView, SessionView, Source};

    fn snapshot() -> Snapshot {
        Snapshot {
            rev: 1,
            projects: vec![ProjectView {
                id: "p-0".into(),
                state: Some(SessionState::WaitingInput),
                since_ms: Some(12),
                sessions: vec![SessionView {
                    session_id: "pregunta".into(),
                    agent: AgentId::Claude,
                    cwd: "/p".into(),
                    name: None,
                    state: SessionState::WaitingInput,
                    turn: Default::default(),
                    since_ms: 12,
                    pending: None,
                    external: false,
                    source: Source::Hooks,
                    permission_mode: None,
                    detail: None,
                    pid: None,
                    ctx_tokens: None,
                    ctx_window: None,
                    ctx_stale: false,
                }],
            }],
            external: vec![],
        }
    }

    fn pane(tab: usize, sid: Option<&str>) -> Terminal {
        Terminal {
            tab,
            id: 0,
            tmux: format!("p-{tab}"),
            view: tab as u64,
            nonce: "inicial".into(),
            agent: Some(AgentId::Claude),
            conversation: sid.map(str::to_owned),
            root: "/p".into(),
        }
    }

    fn dest() -> PromptDestination {
        Request::new(&snapshot(), "pregunta").unwrap().dest
    }

    #[test]
    fn dos_pestanas_de_la_misma_carpeta_exigen_id_o_proceso_exacto() {
        let mut d = dest();
        let mut panes = [pane(0, None), pane(1, None)];
        assert!(target(&d, &panes, None).is_none());
        assert!(target(&d, &panes[..1], None).is_none());
        assert_eq!(target(&d, &panes, Some("p-1")), Some(&panes[1]));
        panes[1].conversation = Some(d.session_id.clone());
        assert_eq!(target(&d, &panes, None), Some(&panes[1]));
        d.pid = Some(123);
        assert!(target(&d, &panes, None).is_none());
        assert!(target(&d, &panes, Some("p-0")).is_none());
        assert_eq!(target(&d, &panes, Some("p-1")), Some(&panes[1]));
        panes[1].agent = Some(AgentId::Codex);
        assert!(target(&d, &panes, Some("p-1")).is_none());
    }

    #[test]
    fn un_id_o_un_nombre_tmux_duplicado_impide_el_salto() {
        let d = dest();
        let mut panes = [pane(0, Some("pregunta")), pane(1, Some("pregunta"))];
        for process in [None, Some("p-1")] {
            assert!(target(&d, &panes, process).is_none());
        }
        panes[0].conversation = None;
        panes[0].tmux = "p-1".into();
        for process in [None, Some("p-1")] {
            assert!(target(&d, &panes, process).is_none());
        }
    }

    #[test]
    fn el_destino_debe_pertenecer_a_la_raiz_del_terminal() {
        let mut d = dest();
        let mut panes = [pane(0, Some("pregunta"))];
        for cwd in ["/p2", "/p/../q", "/P"] {
            d.cwd = cwd.into();
            assert!(target(&d, &panes, None).is_none());
        }
        panes[0].root = "/mnt/c/Proyecto".into();
        d.cwd = "/mnt/c/proyecto/sub".into();
        assert!(target(&d, &panes, None).is_some());
    }

    #[test]
    fn no_se_aceptan_respuestas_tardias_ni_pid_compartido() {
        let mut snap = snapshot();
        let request = Request::new(&snap, "pregunta").unwrap();
        assert!(request.current(&snap, 123));
        snap.projects[0].sessions[0].pid = Some(123);
        assert!(request.current(&snap, 123));
        assert!(!request.current(&snap, 124));
        let mut other = snap.projects[0].sessions[0].clone();
        other.session_id = "otra".into();
        snap.external.push(other);
        assert!(!request.current(&snap, 123));
        snap.external.clear();
        snap.projects[0].sessions[0].state = SessionState::Done;
        assert!(!request.current(&snap, 123));
        snap.projects[0].sessions[0].state = SessionState::WaitingInput;
        snap.projects[0].sessions[0].since_ms += 1;
        assert!(!request.current(&snap, 123));

        let initial = pane(0, None);
        let mut captured = pane(0, Some("pregunta"));
        assert!(initial.still_open(&captured));
        captured.nonce = "otro arranque".into();
        assert!(!initial.still_open(&captured));
        assert!(!initial.still_open(&pane(1, None)));
    }
}
