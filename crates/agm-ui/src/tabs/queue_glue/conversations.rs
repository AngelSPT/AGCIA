//! Story 177. Guardar la identidad de una conversación nueva solo tras comprobar su
//! proceso en tmux. Las sesiones sintéticas de primer plano carecen de ID reanudable.
use super::*;

fn candidate(snap: &Snapshot, project: &str, sv: &SessionView) -> Option<PromptDestination> {
    if !sv.is_live()
        || sv.external
        || agm_core::history::resume_args_for(sv.agent, &sv.session_id).is_none()
    {
        return None;
    }
    let dest = PromptDestination::from_session(project, sv);
    if let Some(pid) = sv.pid {
        validate_destination(snap, &dest, pid).ok()?;
    } else if sv.agent == AgentId::Claude {
        // El listado actualizado de Claude puede aportar el PID que falta en el hook.
        find_project_session(snap, &sv.session_id)?;
    } else {
        return None;
    }
    Some(dest)
}

/// La vista puede haber cambiado mientras se consultaba tmux. Dos procesos que
/// apunten al mismo panel tampoco permiten decidir qué conversación restaurar.
fn record_id(
    snap: &Snapshot,
    batch: &[VerifiedTarget],
    target: &VerifiedTarget,
    panes: &[PaneCandidate],
    slot: &mut Option<String>,
) -> bool {
    if slot.is_some()
        || batch
            .iter()
            .filter(|t| t.pane_session == target.pane_session)
            .count()
            != 1
        || validate_destination(snap, &target.dest, target.pid).is_err()
        || !same_pane(target, panes)
    {
        return false;
    }
    *slot = Some(target.dest.session_id.clone());
    true
}

impl WorkspaceView {
    /// Solo por evento. Si llega otra instantánea durante el trabajo, procesar la última
    /// al terminar. Las consultas de agentes y de procesos siempre corren fuera de la UI.
    pub(in crate::tabs) fn capture_conversations(&mut self, cx: &mut Context<Self>) {
        if self.conversation_check_running {
            self.conversation_check_pending = true;
            return;
        }
        let (Some(pc), Some(snap)) = (&self.cfg.panel, &self.snapshot) else {
            return;
        };
        let waiting: HashSet<_> = self
            .views
            .iter()
            .flat_map(|tp| tp.panes.values())
            .filter(|p| p.kind.is_agent() && p.conversation_id.is_none())
            .map(|p| p.view.entity_id().as_u64())
            .collect();
        if waiting.is_empty() {
            return;
        }
        let mut requests = Vec::new();
        for project in &snap.projects {
            for sv in project.live() {
                let Some(dest) = candidate(snap, &project.id, sv) else {
                    continue;
                };
                let mut request = self.delivery_request(&dest, cx);
                request.panes.retain(|p| waiting.contains(&p.view_id));
                if !request.panes.is_empty() {
                    requests.push(request);
                }
            }
        }
        if requests.is_empty() {
            return;
        }
        self.conversation_check_running = true;
        let (pool, distro, socket) = (pc.pool.clone(), pc.distro.clone(), pc.socket.clone());
        cx.spawn(async move |this, cx| {
            let targets = cx
                .background_executor()
                .spawn(async move {
                    let mut agents = None;
                    requests
                        .iter()
                        .filter_map(|r| {
                            r.resolve_in_batch(&pool, &distro, &socket, false, &mut agents)
                                .ok()
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.conversation_check_running = false;
                this.store_conversations(&targets, cx);
                if std::mem::take(&mut this.conversation_check_pending) {
                    this.capture_conversations(cx);
                }
            });
        })
        .detach();
    }

    fn store_conversations(&mut self, targets: &[VerifiedTarget], cx: &mut Context<Self>) {
        let Some(snap) = &self.snapshot else { return };
        let mut saved = false;
        for t in targets {
            let panes = self.live_panes(&t.dest, cx);
            let Some(pane) = self
                .ws
                .tabs
                .iter()
                .position(|tab| tab.session == t.dest.project_id)
                .and_then(|i| self.views.get_mut(i))
                .and_then(|tp| tp.panes.get_mut(&t.pane_id))
            else {
                continue;
            };
            saved |= record_id(snap, targets, t, &panes, &mut pane.conversation_id);
        }
        if saved {
            // La asociación no debe mover el foco al terminar en segundo plano.
            let focus_pending = self.focus_pending;
            self.changed(cx);
            self.focus_pending = focus_pending;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::selected;
    use super::{candidate, record_id, AgentId, DeliveryRequest, SessionView, Snapshot};

    #[test]
    fn dos_conversaciones_de_igual_carpeta_se_guardan_por_proceso_y_panel() {
        for agent in [
            AgentId::Claude,
            AgentId::Antigravity,
            AgentId::Codex,
            AgentId::OpenCode,
        ] {
            let (snap, _, panes) = selected(agent);
            let project = &snap.projects[0];
            let resolve = |sv: &SessionView, session| {
                DeliveryRequest {
                    dest: candidate(&snap, &project.id, sv).unwrap(),
                    pid: sv.pid,
                    panes: panes.clone(),
                }
                .bind(sv.pid.unwrap(), Some(session))
                .unwrap()
            };
            // El orden de los eventos es opuesto al de los paneles.
            let batch = [
                resolve(&project.sessions[0], "p-0-2"),
                resolve(&project.sessions[1], "p-0-1"),
            ];
            let mut ids = [None, None];
            for t in &batch {
                let slot = &mut ids[t.pane_id as usize - 1];
                assert!(record_id(&snap, &batch, t, &panes, slot));
                assert!(!record_id(&snap, &batch, t, &panes, slot));
            }
            assert_eq!(ids, [Some("b".into()), Some("a".into())]);
        }
    }

    #[test]
    fn no_captura_id_sintetico_invalido_externo_o_sin_pid_verificable() {
        let (mut snap, _, _) = selected(AgentId::Codex);
        let check = |snap: &Snapshot| candidate(snap, "p-0", &snap.projects[0].sessions[1]);
        for id in ["", "fg:codex:p-0-2", "codex:b", "--last", "a"] {
            snap.projects[0].sessions[1].session_id = id.into();
            assert!(check(&snap).is_none());
        }
        snap.projects[0].sessions[1].session_id = "b".into();
        snap.external.push(snap.projects[0].sessions[1].clone());
        assert!(check(&snap).is_none());
        snap.external.clear();
        for pid in [None, Some(0), Some(1), Some(101)] {
            snap.projects[0].sessions[1].pid = pid;
            assert!(check(&snap).is_none());
        }
        assert!(check(&selected(AgentId::Gemini).0).is_none());
    }

    #[test]
    fn un_resultado_tardio_o_ambiguo_no_sustituye_referencias() {
        let (snap, t, panes) = selected(AgentId::Claude);
        let batch = std::slice::from_ref(&t);
        let mut id = Some("elegida-en-historial".into());
        assert!(!record_id(&snap, batch, &t, &panes, &mut id));
        assert_eq!(id.as_deref(), Some("elegida-en-historial"));
        let mut id = None;
        let mut other = t.clone();
        other.dest.session_id = "a".into();
        other.pid = 101;
        other.dest.pid = Some(101);
        assert!(!record_id(&snap, &[t.clone(), other], &t, &panes, &mut id));
        let mut changed = snap.clone();
        changed.projects[0].sessions[1].pid = Some(200);
        assert!(!record_id(&changed, batch, &t, &panes, &mut id));
        changed = snap.clone();
        changed.projects[0].id = "otra-pestana".into();
        assert!(!record_id(&changed, batch, &t, &panes, &mut id));
        let mut new_panes = panes.clone();
        new_panes[1].launch_nonce = "reinicio".into();
        assert!(!record_id(&snap, batch, &t, &new_panes, &mut id));
        assert_eq!(id, None);
    }
}
