//! Session-scoped, live Desktop RPC. No remote IDs are persisted.
use super::*;
use serde_json::{json, Value};
mod files;

pub(super) struct Bridge {
    instance: String,
    projects: HashMap<EntityId, String>,
    terminals: HashMap<(EntityId, EntityId, u64), String>,
    destinations: HashMap<String, String>,
}
impl Default for Bridge {
    fn default() -> Self {
        Self {
            instance: fresh(),
            projects: HashMap::new(),
            terminals: HashMap::new(),
            destinations: HashMap::new(),
        }
    }
}
impl Bridge {
    fn sync_terminals(&mut self, live: HashSet<(EntityId, EntityId, u64)>) {
        self.terminals.retain(|key, _| live.contains(key));
        for key in live {
            self.terminals.entry(key).or_insert_with(fresh);
        }
    }
    fn sync_projects(&mut self, anchors: HashSet<EntityId>) {
        self.projects.retain(|anchor, _| anchors.contains(anchor));
        for anchor in anchors {
            self.projects.entry(anchor).or_insert_with(fresh);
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
fn catalog_terminals(
    layout: &agm_core::layout::Layout,
    screen: bool,
    describe: impl FnMut(agm_core::layout::PaneId) -> Option<Value>,
) -> Vec<Value> {
    if !screen {
        return Vec::new();
    }
    layout.order().into_iter().filter_map(describe).collect()
}

fn terminal_name(kind: PaneKind, session: &str, label: Option<&str>, num: Option<u32>) -> String {
    // Ante una sesión no estándar, omitir su identificador interno en el catálogo.
    if label.is_none_or(str::is_empty)
        && num.is_none()
        && !matches!(agm_core::model::parse_session(session), Some((_, n)) if n < u32::MAX)
    {
        return format!("{kind:?}").to_ascii_lowercase();
    }
    agm_core::names::pane_label(kind, session, label, num)
}

impl WorkspaceView {
    fn bridge_refresh(&mut self, cx: &App) {
        let views = self.views.iter().take(self.ws.tabs.len());
        self.bridge
            .sync_projects(views.clone().map(|v| v.remote_anchor).collect());
        let live = views
            .flat_map(|views| {
                views.panes.values().filter_map(move |pane| {
                    let view = pane.view.read(cx);
                    view.workspace_present().then(|| {
                        (
                            views.remote_anchor,
                            pane.view.entity_id(),
                            view.workspace_generation(),
                        )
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
            let projects: Vec<_> = self.ws.tabs.iter().zip(&self.views).enumerate()
                .map(|(index, (tab, views))| {
                    let terminals = catalog_terminals(&views.layout, permissions.screen, |pane_id| {
                        let pane = views.panes.get(&pane_id)?;
                        let view = pane.view.read(cx);
                        let id = self.bridge.terminals.get(&(
                            views.remote_anchor, pane.view.entity_id(), view.workspace_generation()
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
                            "name":terminal_name(pane.kind, &pane.session, pane.label.as_deref(), pane.num),
                            "focused":pane_id==views.layout.focus(),
                            "kind":format!("{:?}",pane.kind).to_ascii_lowercase(),
                            "agent_state":agent_state,
                            "state":view.workspace_state()
                        }))
                    });
                    json!({
                        "id":self.bridge.projects[&views.remote_anchor],
                        "name":tab.name.clone().unwrap_or_else(||label(&tab.project)),
                        "active":index==self.ws.active && !self.panel_active,
                        "terminals":terminals
                    })
                }).collect();
            let destinations: Vec<_> = self
                .bridge
                .destinations
                .iter()
                .filter(|_| permissions.open)
                .map(|(path, id)| {
                    let project = self.ws.find_open(path).and_then(|index| {
                        self.views
                            .get(index)
                            .and_then(|v| self.bridge.projects.get(&v.remote_anchor))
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
                                let project = view
                                    .views
                                    .get(index)
                                    .and_then(|v| view.bridge.projects.get(&v.remote_anchor));
                                return Some(match project {
                                    Some(id) => json!({"ok":true,"state":"opened","project":id}),
                                    None => fail("stale_project"),
                                });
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
        let Some((tab, views)) = self.ws.tabs.iter().zip(&self.views).find(|(_, v)| {
            self.bridge
                .projects
                .get(&v.remote_anchor)
                .is_some_and(|id| id == project)
        }) else {
            return Task::ready(fail("stale_project"));
        };
        if matches!(op, "files.list" | "files.read") {
            let Some(root) = self.cfg.tree.as_ref().and_then(|cfg| (cfg.root_for)(tab)) else {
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
        let view = views
            .panes
            .values()
            .find(|p| {
                self.bridge
                    .terminals
                    .get(&(
                        views.remote_anchor,
                        p.view.entity_id(),
                        p.view.read(cx).workspace_generation(),
                    ))
                    .is_some_and(|id| id == terminal)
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
    use super::{bounded, fresh, json, Bridge, EntityId, HashSet};
    #[test]
    fn project_identity_survives_primary_pane_promotion_and_expires_on_tab_reopen() {
        let mut bridge = Bridge::default();
        let tab = EntityId::from(1);
        bridge.sync_projects(HashSet::from([tab]));
        let project = bridge.projects[&tab].clone();

        // Changing the primary tmux session doesn't change the TabPanes anchor.
        bridge.sync_projects(HashSet::from([tab]));
        assert_eq!(bridge.projects[&tab], project);

        bridge.sync_projects(HashSet::new());
        assert!(bridge.projects.is_empty());
        let reopened_tab = EntityId::from(2);
        bridge.sync_projects(HashSet::from([reopened_tab]));
        assert_ne!(bridge.projects[&reopened_tab], project);
    }
    #[test]
    fn terminal_ids_survive_promotion_but_closed_and_replaced_ptys_expire() {
        let tab = EntityId::from(10);
        let first_pane = EntityId::from(1);
        let survivor = EntityId::from(2);
        let key = |pane, generation| (tab, pane, generation);
        let mut bridge = Bridge::default();
        bridge.sync_terminals(HashSet::from([key(first_pane, 1), key(survivor, 1)]));
        let closed_id = bridge.terminals[&key(first_pane, 1)].clone();
        let survivor_id = bridge.terminals[&key(survivor, 1)].clone();

        // Promotion changes the tab's session, but the surviving pane keeps its identity.
        bridge.sync_terminals(HashSet::from([key(survivor, 1)]));
        assert_eq!(bridge.terminals[&key(survivor, 1)], survivor_id);
        assert!(!bridge.terminals.values().any(|id| id == &closed_id));

        // Replacing the PTY for the same pane entity increments its generation.
        bridge.sync_terminals(HashSet::from([key(survivor, 2)]));
        assert!(!bridge.terminals.values().any(|id| id == &survivor_id));
        let replacement = bridge.terminals[&key(survivor, 2)].clone();
        bridge.sync_terminals(HashSet::new());
        bridge.sync_terminals(HashSet::from([key(survivor, 2)]));
        assert_ne!(bridge.terminals[&key(survivor, 2)], replacement);
        assert_ne!(bridge.instance, Bridge::default().instance);
    }
    #[test]
    fn remote_catalog_uses_desktop_pane_order() {
        let mut layout = agm_core::layout::Layout::new();
        for _ in 0..2 {
            let (rects, _) = layout.rects(1200., 800.);
            layout.add_balanced(&rects);
        }
        assert_eq!(layout.panes(), vec![0, 2, 1]);
        let describe = |id| Some(json!(id));
        assert_eq!(
            super::catalog_terminals(&layout, true, describe),
            vec![0, 1, 2]
        );
        assert!(super::catalog_terminals(&layout, false, |_| panic!()).is_empty());
        assert_eq!(
            super::catalog_terminals(&layout, true, |id| (id != 1).then(|| json!(id))),
            vec![0, 2]
        );
    }
    #[test]
    fn remote_terminal_names_match_desktop_without_exposing_internal_ids() {
        use super::{terminal_name, PaneKind::Codex};
        assert_eq!(terminal_name(Codex, "private-2", None, None), "codex 3");
        assert_eq!(
            terminal_name(Codex, "private-2", Some("QA"), Some(5)),
            "QA 5"
        );
        assert_eq!(terminal_name(Codex, "private", None, None), "codex");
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
