//! Session-scoped, live Desktop RPC. No remote IDs are persisted.
use super::*;
use serde_json::{json, Value};
mod files;

pub(super) struct Bridge {
    instance: String,
    projects: HashMap<String, String>,
    terminals: HashMap<(String, EntityId, u64), String>,
    project_anchors: HashMap<String, HashSet<EntityId>>,
    destinations: HashMap<String, String>,
}
impl Default for Bridge {
    fn default() -> Self {
        Self {
            instance: fresh(),
            projects: HashMap::new(),
            terminals: HashMap::new(),
            project_anchors: HashMap::new(),
            destinations: HashMap::new(),
        }
    }
}
impl Bridge {
    fn sync_terminals(&mut self, live: HashSet<(String, EntityId, u64)>) {
        self.terminals.retain(|key, _| live.contains(key));
        for key in live {
            self.terminals.entry(key).or_insert_with(fresh);
        }
    }
    fn sync_projects(&mut self, anchors: HashMap<String, HashSet<EntityId>>) {
        self.projects.retain(|session, _| {
            anchors.get(session).is_some_and(|current| {
                self.project_anchors
                    .get(session)
                    .is_some_and(|old| !current.is_disjoint(old))
            })
        });
        self.project_anchors = anchors;
        for session in self.project_anchors.keys() {
            self.projects.entry(session.clone()).or_insert_with(fresh);
        }
    }
}
fn fresh() -> String {
    let mut bytes = [0u8; 24];
    getrandom::fill(&mut bytes).expect("OS random source unavailable");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn fail(code: &str) -> Value {
    json!({"ok":false,"error":code})
}
fn bounded(value: Value) -> Value {
    if serde_json::to_vec(&value).map_or(true, |b| b.len() > 400 * 1024) {
        fail("response_too_large")
    } else {
        value
    }
}
fn label(path: &str) -> String {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("Proyecto")
        .to_owned()
}
impl WorkspaceView {
    fn bridge_refresh(&mut self, cx: &App) {
        let anchors: HashMap<String, HashSet<EntityId>> = self
            .ws
            .tabs
            .iter()
            .enumerate()
            .map(|(i, t)| {
                (
                    t.session.clone(),
                    self.views
                        .get(i)
                        .map(|v| v.panes.values().map(|p| p.view.entity_id()).collect())
                        .unwrap_or_default(),
                )
            })
            .collect();
        self.bridge.sync_projects(anchors);
        let live = self
            .ws
            .tabs
            .iter()
            .enumerate()
            .flat_map(|(index, tab)| {
                self.views.get(index).into_iter().flat_map(move |views| {
                    views.panes.values().filter_map(move |pane| {
                        let view = pane.view.read(cx);
                        view.workspace_present().then(|| {
                            (
                                tab.session.clone(),
                                pane.view.entity_id(),
                                view.workspace_generation(),
                            )
                        })
                    })
                })
            })
            .collect();
        self.bridge.sync_terminals(live);
        let book = self
            .cfg
            .folders
            .as_ref()
            .map(|s| s.snapshot())
            .unwrap_or_default();
        let paths: HashSet<String> = book
            .favorites
            .into_iter()
            .map(|f| f.path)
            .chain(book.recents.into_iter().map(|r| r.path))
            .collect();
        self.bridge.destinations.retain(|p, _| paths.contains(p));
        for path in paths {
            self.bridge.destinations.entry(path).or_insert_with(fresh);
        }
    }
    pub(super) fn workspace_rpc(
        &mut self,
        request: Value,
        permissions: agm_proto::remote::Permissions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<Value> {
        let Some(op) = request.get("op").and_then(Value::as_str) else {
            return Task::ready(fail("invalid_request"));
        };
        if !permissions.allows(op) {
            return Task::ready(fail("permission_denied"));
        }
        self.bridge_refresh(cx);
        if op == "projects.list" {
            let projects: Vec<_> = self
                .ws
                .tabs
                .iter()
                .enumerate()
                .map(|(index, tab)| {
                    let terminals: Vec<_> = self
                        .views
                        .get(index)
                        .filter(|_| permissions.screen)
                        .map(|views| {
                            views.panes.iter().filter_map(|(pane_id, pane)| {
                                let view = pane.view.read(cx);
                                let id = self.bridge.terminals.get(&(
                                    tab.session.clone(),
                                    pane.view.entity_id(),
                                    view.workspace_generation(),
                                ))?;
                                let agent_state = if view.codex_approval() {
                                    Some("permission")
                                } else if view.codex_turn_done() {
                                    Some("done")
                                } else {
                                    None
                                };
                                Some(json!({
                                    "id":id,
                                    "name":pane.label.clone().unwrap_or_else(||format!("{:?}",pane.kind)),
                                    "focused":*pane_id==views.layout.focus(),
                                    "kind":format!("{:?}",pane.kind).to_ascii_lowercase(),
                                    "agent_state":agent_state,
                                    "state":view.workspace_state()
                                }))
                            }).collect()
                        })
                        .unwrap_or_default();
                    json!({
                        "id":self.bridge.projects[&tab.session],
                        "name":tab.name.clone().unwrap_or_else(||label(&tab.project)),
                        "active":index==self.ws.active && !self.panel_active,
                        "terminals":terminals
                    })
                })
                .collect();
            let destinations: Vec<_> =
                self.bridge
                    .destinations
                    .iter()
                    .filter(|_| permissions.open)
                    .map(|(path, id)| {
                        let project = self.ws.find_open(path).and_then(|index| {
                            self.bridge.projects.get(&self.ws.tabs[index].session)
                        });
                        let state = if project.is_some() {
                            "open"
                        } else {
                            match self.openings.find(path).map(|opening| &opening.state) {
                                Some(OpenState::Probing) => "opening",
                                Some(OpenState::Failed(_)) => "failed",
                                None => "closed",
                            }
                        };
                        json!({
                            "id":id,"name":label(path),"state":state,"project":project,
                            "error":if state=="failed" {Some("open_failed")} else {None}
                        })
                    })
                    .collect();
            return Task::ready(bounded(json!({
                "ok":true,"projects":projects,"destinations":destinations
            })));
        }
        let Some(project) = request.get("project").and_then(Value::as_str) else {
            return Task::ready(fail("invalid_request"));
        };
        if op == "project.open" {
            if self.gate.blocked() {
                return Task::ready(fail("desktop_busy"));
            }
            let Some(path) = self
                .bridge
                .destinations
                .iter()
                .find_map(|(p, id)| (id == project).then(|| p.clone()))
            else {
                return Task::ready(fail("stale_project"));
            };
            self.open_or_focus(&path, window, cx);
            let instance = self.bridge.instance.clone();
            return cx.spawn(async move |this, cx| {
                let started = std::time::Instant::now();
                loop {
                    let result = this
                        .update(cx, |view, cx| {
                            if view.bridge.instance != instance {
                                return Some(fail("stale_session"));
                            }
                            if let Some(index) = view.ws.find_open(&path) {
                                view.bridge_refresh(cx);
                                let project = &view.bridge.projects[&view.ws.tabs[index].session];
                                return Some(json!({"ok":true,"state":"opened","project":project}));
                            }
                            match view.openings.find(&path).map(|opening| &opening.state) {
                                Some(OpenState::Failed(_)) => Some(fail("open_failed")),
                                Some(OpenState::Probing) => None,
                                None => Some(fail("open_cancelled")),
                            }
                        })
                        .unwrap_or(Some(fail("desktop_closed")));
                    if let Some(value) = result {
                        return value;
                    }
                    if started.elapsed() > std::time::Duration::from_millis(1500) {
                        return json!({"ok":true,"state":"requested"});
                    }
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(50))
                        .await;
                }
            });
        }
        let Some(index) = self.ws.tabs.iter().position(|t| {
            self.bridge
                .projects
                .get(&t.session)
                .is_some_and(|id| id == project)
        }) else {
            return Task::ready(fail("stale_project"));
        };
        if matches!(op, "files.list" | "files.read") {
            let Some(root) = self
                .cfg
                .tree
                .as_ref()
                .and_then(|cfg| (cfg.root_for)(&self.ws.tabs[index]))
            else {
                return Task::ready(fail("files_unavailable"));
            };
            let request = request.clone();
            let instance = self.bridge.instance.clone();
            let project = project.to_owned();
            return cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { bounded(files::dispatch(root, request)) })
                    .await;
                this.update(cx, |v, cx| {
                    if v.bridge.instance != instance {
                        return fail("stale_session");
                    }
                    v.bridge_refresh(cx);
                    if !v.bridge.projects.values().any(|id| id == &project) {
                        return fail("stale_project");
                    }
                    result
                })
                .unwrap_or_else(|_| fail("desktop_closed"))
            });
        }
        let Some(terminal) = request.get("terminal").and_then(Value::as_str) else {
            return Task::ready(fail("invalid_request"));
        };
        let session = &self.ws.tabs[index].session;
        let view = self
            .views
            .get(index)
            .and_then(|v| {
                v.panes.values().find(|p| {
                    self.bridge
                        .terminals
                        .get(&(
                            session.clone(),
                            p.view.entity_id(),
                            p.view.read(cx).workspace_generation(),
                        ))
                        .is_some_and(|id| id == terminal)
                })
            })
            .map(|p| p.view.clone());
        let Some(view) = view else {
            return Task::ready(fail("stale_terminal"));
        };
        if op == "terminal.input" {
            let connection = self.sharing.connection();
            return view.update(cx, |view, cx| {
                view.workspace_input(&request, connection, cx)
            });
        }
        let result = match op {
            "terminal.screen" => view.read(cx).workspace_screen(),
            _ => fail("unknown_operation"),
        };
        Task::ready(bounded(result))
    }
}

#[cfg(test)]
mod tests {
    use super::{bounded, fresh, json, Bridge, EntityId, HashMap, HashSet};
    #[test]
    fn project_identity_survives_updates_but_not_reopen_between_polls() {
        let anchors =
            |id: u64| HashMap::from([("same-session".into(), HashSet::from([EntityId::from(id)]))]);
        let mut bridge = Bridge::default();
        bridge.sync_projects(anchors(1));
        let first = bridge.projects["same-session"].clone();
        bridge.sync_projects(anchors(1));
        assert_eq!(bridge.projects["same-session"], first);
        bridge.sync_projects(anchors(2));
        assert_ne!(bridge.projects["same-session"], first);
        let replaced = bridge.projects["same-session"].clone();
        bridge.sync_projects(HashMap::new());
        assert!(bridge.projects.is_empty());
        bridge.sync_projects(anchors(2));
        assert_ne!(bridge.projects["same-session"], replaced);
    }
    #[test]
    fn terminal_ids_expire_on_suspend_close_or_pty_replacement() {
        let key = |generation| ("session".into(), EntityId::from(1), generation);
        let mut bridge = Bridge::default();
        bridge.sync_terminals(HashSet::from([key(1)]));
        let original = bridge.terminals[&key(1)].clone();
        bridge.sync_terminals(HashSet::from([key(1)]));
        assert_eq!(bridge.terminals[&key(1)], original);
        bridge.sync_terminals(HashSet::from([key(2)]));
        assert!(!bridge.terminals.values().any(|id| id == &original));
        let replacement = bridge.terminals[&key(2)].clone();
        bridge.sync_terminals(HashSet::new());
        bridge.sync_terminals(HashSet::from([key(2)]));
        assert_ne!(bridge.terminals[&key(2)], replacement);
        assert_ne!(bridge.instance, Bridge::default().instance);
    }
    #[test]
    fn ids_are_opaque_and_fresh() {
        let a = fresh();
        assert_eq!(a.len(), 48);
        assert_ne!(a, fresh());
    }
    #[test]
    fn serialized_budget_is_enforced() {
        assert_eq!(
            bounded(json!({"ok":true,"text":"\u{1}".repeat(100000)}))["error"],
            "response_too_large"
        );
    }
}
