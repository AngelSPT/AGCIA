//! Una terminal interactiva en su propia celda y vistas pasivas para el resto.
mod sidebar;
use super::*;
use crate::action_icon::{button, glyph, Icon};
use agm_core::claude::AgentId;
use std::time::Duration;

/// Una entidad puede sobrevivir al reinicio de su PTY.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Source {
    view: EntityId,
    generation: u64,
}

impl Source {
    fn live(pane: &panes::Pane, cx: &App) -> Option<Self> {
        let term = pane.view.read(cx);
        term.session_alive().then(|| Self {
            view: pane.view.entity_id(),
            generation: term.workspace_generation(),
        })
    }
}

type Roster = HashMap<Source, Option<AgentId>>;

/// Vive en la ventana, independientemente del sondeo y de las vistas del Monitor.
#[derive(Default)]
pub(super) struct Preferences {
    hidden: HashSet<Source>,
    sidebar: bool,
}

struct Entry {
    key: Source,
    agent: AgentId,
    project: String,
    name: String,
    detail: String,
    hidden: bool,
    active: bool,
    view: Entity<TermView>,
}

#[derive(Default)]
pub(super) struct Monitor {
    selected: Option<(Source, AgentId)>,
    poll: Option<Task<()>>,
    roster: Roster,
    unavailable: bool,
    previews: HashMap<Source, Entity<Preview>>,
    appearance: (u64, u32),
}

fn detect(kind: PaneKind, command: Option<&str>) -> Option<AgentId> {
    let command = command?;
    if sessions::is_shell(command) {
        return None;
    }
    // Algunos lanzadores se identifican con el runtime en lugar del agente.
    sessions::command_agent(command).or_else(|| kind.agent())
}

fn survey(sources: Vec<(Source, String, PaneKind)>, procs: &[PaneProc]) -> Roster {
    let commands: HashMap<_, _> = procs
        .iter()
        .map(|p| (p.session.as_str(), p.command.as_str()))
        .collect();
    sources
        .into_iter()
        .map(|(key, session, kind)| (key, detect(kind, commands.get(session.as_str()).copied())))
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum KeyAction {
    Terminal,
    Back,
    Ignore,
}

/// Con foco, la captura del Panel deja que TermView procese tanto teclas como texto IME.
pub(super) fn key_action(key: &str, terminal_focused: bool) -> KeyAction {
    if terminal_focused {
        KeyAction::Terminal
    } else if matches!(key, "escape" | "m") {
        KeyAction::Back
    } else {
        KeyAction::Ignore
    }
}

impl Monitor {
    pub(super) fn pause(&mut self) {
        self.selected = None;
        self.poll = None;
        self.previews.clear();
        self.roster.clear();
        self.unavailable = false;
    }

    fn select(&mut self, prefs: &Preferences, key: Source, agent: AgentId) -> bool {
        if prefs.hidden.contains(&key) {
            return false;
        }
        self.selected = Some((key, agent));
        true
    }

    /// Devuelve true si hay que retirar el foco. Mostrar nunca activa una terminal.
    fn toggle(&mut self, prefs: &mut Preferences, key: Source) -> bool {
        if prefs.hidden.remove(&key) {
            return false;
        }
        prefs.hidden.insert(key);
        if self.selected.is_some_and(|(selected, _)| selected == key) {
            self.selected = None;
            return true;
        }
        false
    }

    fn is_selected(&self, key: Source, agent: AgentId) -> bool {
        self.selected == Some((key, agent))
    }

    fn agent(&self, key: Source, kind: PaneKind) -> Option<AgentId> {
        self.roster
            .get(&key)
            .copied()
            .unwrap_or_else(|| kind.agent())
    }
}

/// Una ráfaga de salida invalida solo esta miniatura y como máximo diez veces por segundo.
struct Preview {
    source: WeakEntity<TermView>,
    generation: u64,
    _watch: Subscription,
    pending: Option<Task<()>>,
}

impl Preview {
    fn new(view: &Entity<TermView>, cx: &mut Context<Self>) -> Self {
        let watch = cx.observe(view, |this, _, cx| {
            if this.pending.is_some() {
                return;
            }
            this.pending = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.pending = None;
                    cx.notify();
                });
            }));
        });
        Self {
            source: view.downgrade(),
            generation: view.read(cx).workspace_generation(),
            _watch: watch,
            pending: None,
        }
    }
}

impl Render for Preview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.source
            .upgrade()
            .filter(|view| {
                let term = view.read(cx);
                term.workspace_generation() == self.generation && term.session_alive()
            })
            .map(|view| view.read(cx).monitor_preview())
            .unwrap_or_else(|| div().into_any_element())
    }
}

/// Reparte también las filas incompletas. Se prefieren celdas apaisadas para el texto.
fn row_lengths(n: usize, width: f32, height: f32) -> Vec<usize> {
    if n == 0 {
        return Vec::new();
    }
    let aspect = width.max(1.) / height.max(1.);
    let cost = |rows: usize| {
        let ratio = aspect * (rows as f32).powi(2) / n as f32;
        (ratio / 1.65).ln().abs() + if n % rows == 0 { 0. } else { 0.15 }
    };
    let rows = (1..=n)
        .min_by(|&a, &b| cost(a).total_cmp(&cost(b)))
        .unwrap();
    (0..rows)
        .map(|i| n / rows + usize::from(i < n % rows))
        .collect()
}

impl WorkspaceView {
    pub(crate) fn open_monitor(&mut self, cx: &mut Context<Self>) {
        if self.monitor.is_some()
            || !self.panel_active
            || self.overlay_view()
            || self.gate.blocked()
        {
            return;
        }
        self.monitor = Some(Monitor::default());
        self.focus_pending = true;
        self.restore = Restore::Terminal;
        cx.notify();
    }

    fn monitor_poll(&self, cx: &mut Context<Self>) -> Task<()> {
        let fg = self.cfg.fg.clone();
        // El Task pertenece solo a esta apertura y se cancela al salir del Panel.
        cx.spawn(async move |this, cx| loop {
            let Ok(Some(sources)) = this.update(cx, |this, cx| {
                if !this.panel_active || this.overlay_view() || this.monitor.is_none() {
                    return None;
                }
                Some(
                    this.views
                        .iter()
                        .flat_map(|tab| tab.panes.values())
                        .filter_map(|p| Some((Source::live(p, cx)?, p.session.clone(), p.kind)))
                        .collect::<Vec<_>>(),
                )
            }) else {
                break;
            };
            let fg = fg.clone();
            let result = if sources.is_empty() {
                Ok(Roster::new())
            } else {
                cx.background_executor()
                    .spawn(async move {
                        let names: Vec<_> = sources.iter().map(|(_, s, _)| s.clone()).collect();
                        fg(&names).map(|procs| survey(sources, &procs))
                    })
                    .await
            };
            if !matches!(
                this.update(cx, |this, cx| {
                    let Some(monitor) = &mut this.monitor else {
                        return false;
                    };
                    let unavailable = result.is_err();
                    let roster = result.unwrap_or_default();
                    if monitor.roster != roster || monitor.unavailable != unavailable {
                        monitor.roster = roster;
                        monitor.unavailable = unavailable;
                        cx.notify();
                    }
                    true
                }),
                Ok(true)
            ) {
                break;
            }
            cx.background_executor().timer(Duration::from_secs(3)).await;
        })
    }

    pub(super) fn close_monitor(&mut self, cx: &mut Context<Self>) {
        self.monitor = None;
        self.focus_pending = true;
        cx.notify();
    }

    /// Revalida la generación y el agente de la celda, incluso si cambió el orden.
    fn monitor_target(&self, key: Source, agent: AgentId, cx: &App) -> Option<&panes::Pane> {
        let monitor = self.monitor.as_ref()?;
        let pane = self
            .views
            .iter()
            .flat_map(|group| group.panes.values())
            .find(|p| p.view.entity_id() == key.view)?;
        (Source::live(pane, cx) == Some(key) && monitor.agent(key, pane.kind) == Some(agent))
            .then_some(pane)
    }

    /// Al desmontar una terminal hay que darle la oportunidad de cancelar un
    /// pegado pendiente, incluso si su propio diálogo mantiene el InputGate.
    pub(super) fn release_monitor_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((key, _)) = self.monitor.as_ref().and_then(|m| m.selected) else {
            return;
        };
        let focused = self
            .views
            .iter()
            .flat_map(|group| group.panes.values())
            .any(|pane| {
                pane.view.entity_id() == key.view
                    && pane.view.read(cx).focus_handle().is_focused(window)
            });
        if focused {
            self.focus.focus(window, cx);
        }
    }

    pub(super) fn monitor_terminal_focused(&self, window: &Window, cx: &App) -> bool {
        self.monitor
            .as_ref()
            .and_then(|m| m.selected)
            .and_then(|(key, agent)| self.monitor_target(key, agent, cx))
            .is_some_and(|pane| pane.view.read(cx).focus_handle().is_focused(window))
    }

    fn select_monitor_terminal(
        &mut self,
        key: Source,
        agent: AgentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.gate.blocked() {
            return;
        }
        let Some(pane) = self.monitor_target(key, agent, cx) else {
            return;
        };
        let handle = pane.view.read(cx).focus_handle();
        if self
            .monitor
            .as_mut()
            .is_some_and(|m| m.select(&self.monitor_preferences, key, agent))
        {
            self.focus_pending = false;
            handle.focus(window, cx);
            cx.notify();
        }
    }

    fn toggle_monitor_visibility(
        &mut self,
        key: Source,
        agent: AgentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.gate.blocked() || self.monitor_target(key, agent, cx).is_none() {
            return;
        }
        if let Some(monitor) = &mut self.monitor {
            if monitor.toggle(&mut self.monitor_preferences, key) {
                self.focus.focus(window, cx);
            }
            cx.notify();
        }
    }

    fn monitor_entries(&mut self, cx: &App) -> Vec<Entry> {
        let Some(monitor) = &self.monitor else {
            return vec![];
        };
        let mut entries = Vec::new();
        let mut live = HashSet::new();
        let projects = distinct_names(self.ws.tabs.iter().map(title).collect());
        for ((tab, group), project) in self.ws.tabs.iter().zip(&self.views).zip(projects) {
            let panes: Vec<_> = group
                .layout
                .order()
                .into_iter()
                .filter_map(|id| group.panes.get(&id))
                .collect();
            let labels = distinct_names(
                panes
                    .iter()
                    .map(|pane| {
                        agm_core::names::pane_label(
                            pane.kind,
                            &pane.session,
                            pane.label.as_deref(),
                            pane.num,
                        )
                    })
                    .collect(),
            );
            for (pane, name) in panes.into_iter().zip(labels) {
                let Some(key) = Source::live(pane, cx) else {
                    continue;
                };
                if !live.insert(key) {
                    continue;
                }
                let Some(agent) = monitor.agent(key, pane.kind) else {
                    continue;
                };
                let hidden = self.monitor_preferences.hidden.contains(&key);
                let path = if tab.origin.is_empty() {
                    &tab.cwd
                } else {
                    &tab.origin
                };
                entries.push(Entry {
                    key,
                    agent,
                    project: project.clone(),
                    detail: format!("{project} · {name} · {}\n{path}", agent.label()),
                    name,
                    hidden,
                    active: !hidden && monitor.is_selected(key, agent),
                    view: pane.view.clone(),
                });
            }
        }
        // El sondeo puede fallar sin que cambie la PTY. Solo la baja real elimina la preferencia.
        self.monitor_preferences
            .hidden
            .retain(|key| live.contains(key));
        entries
    }

    pub(super) fn render_monitor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.theme();
        let c = th::color;
        if !window.is_visible() {
            return div().into_any_element();
        }
        if self.monitor.as_ref().is_some_and(|m| m.poll.is_none()) {
            let poll = self.monitor_poll(cx);
            self.monitor.as_mut().unwrap().poll = Some(poll);
        }
        let mut entries = self.monitor_entries(cx);
        if !entries.iter().any(|entry| entry.active) {
            self.release_monitor_focus(window, cx);
        }
        let monitor = self.monitor.as_mut().unwrap();
        let appearance = (agm_theme::generation(), crate::zoom::size());
        if monitor.appearance != appearance {
            monitor.previews.clear();
            monitor.appearance = appearance;
        }
        if let Some(entry) = entries.iter_mut().find(|entry| entry.active) {
            if !entry.view.read(cx).focus_handle().is_focused(window) {
                monitor.selected = None;
                entry.active = false;
            }
        } else {
            monitor.selected = None;
        }
        let mut passive = HashSet::new();
        let mut tiles = Vec::new();
        for entry in entries.iter().filter(|e| !e.hidden) {
            let key = entry.key;
            let body = if entry.active {
                entry.view.clone().into_any_element()
            } else {
                passive.insert(key);
                let preview = monitor
                    .previews
                    .entry(key)
                    .or_insert_with(|| cx.new(|cx| Preview::new(&entry.view, cx)))
                    .clone();
                let agent = entry.agent;
                div()
                    .id(("monitor-preview", key.view.as_u64() as usize))
                    .size_full()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                        this.select_monitor_terminal(key, agent, w, cx);
                    }))
                    .child(preview.cached(StyleRefinement::default().size_full()))
                    .into_any_element()
            };
            tiles.push(tile(entry, body, cx));
        }
        monitor.previews.retain(|key, _| passive.contains(key));
        let size = window.viewport_size();
        let width = f32::from(size.width);
        let n = tiles.len();
        let total = entries.len();
        let all_hidden = n == 0 && total > 0;
        let sidebar_open = self.monitor_preferences.sidebar;
        let sidebar_width = if sidebar_open {
            (width * 0.23).clamp(218., 320.).min(width * 0.55)
        } else {
            0.
        };
        let back = th::text(th::control_button("monitor-back", t), t.text.sm)
            .h(px(t.heights.button))
            .px(px(t.space.s2))
            .gap(px(t.space.s1))
            .child(glyph(Icon::Left))
            .child("Panel")
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_monitor(cx)));
        let list = th::text(th::control_button("monitor-list", t), t.text.sm)
            .ml_auto()
            .h(px(t.heights.button))
            .px(px(t.space.s2))
            .gap(px(t.space.s2))
            .when(sidebar_open, |d| d.border_color(c(t.accent.base)))
            .child(glyph(Icon::Eye))
            .when(width > 470., |d| d.child("Terminales"))
            .child(format!("{n}/{total}"))
            .child(glyph(if sidebar_open {
                Icon::Right
            } else {
                Icon::Left
            }))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.monitor_preferences.sidebar = !this.monitor_preferences.sidebar;
                cx.notify();
            }));
        let hint = if monitor.unavailable {
            "No se pudieron consultar las consolas"
        } else if monitor.selected.is_some() {
            "Esc se envía a la terminal"
        } else {
            "Haz clic en una terminal para escribir"
        };
        let heading = th::text(div(), t.text.base)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(t.space.s3))
            .text_color(c(t.fg.primary))
            .child(back)
            .child(div().min_w_0().truncate().child("Monitor de agentes"))
            .when(monitor.unavailable || (width >= 800. && n > 0), |d| {
                d.child(
                    th::text(div(), t.text.sm)
                        .min_w_0()
                        .truncate()
                        .text_color(c(t.fg.secondary))
                        .child(hint),
                )
            })
            .child(list);
        let mut grid = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .gap(px(t.space.s2));
        if n == 0 {
            let empty = div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(t.space.s2))
                .text_color(c(t.fg.primary));
            grid = grid.child(if all_hidden {
                empty.child("Todas las terminales están ocultas").child(
                    th::text(th::control_button("monitor-show-all", t), t.text.sm)
                        .h(px(t.heights.button))
                        .px(px(t.space.s3))
                        .child("Mostrar todas")
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.monitor_preferences.hidden.clear();
                            cx.notify();
                        })),
                )
            } else {
                empty.child("Sin agentes activos").child(
                    th::text(div(), t.text.sm)
                        .text_color(c(t.fg.secondary))
                        .child("Al iniciar un agente en un proyecto abierto, aparecerá aquí."),
                )
            });
        }
        let mut tiles = tiles.into_iter();
        for count in row_lengths(
            n,
            width - sidebar_width,
            f32::from(size.height) - t.heights.button,
        ) {
            grid = grid.child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .gap(px(t.space.s2))
                    .children(tiles.by_ref().take(count)),
            );
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .p(px(t.space.s2))
            .gap(px(t.space.s2))
            // Los controles del monitor no deben transferir el foco al contenedor
            // de WorkspaceView al pulsar un ojo o desplegar el listado.
            .on_any_mouse_down(|_, window, _| window.prevent_default())
            .child(heading)
            .child(
                div()
                    .flex()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .gap(px(t.space.s2))
                    .child(grid)
                    .when(sidebar_open, |d| {
                        d.child(sidebar::render(&entries, sidebar_width, cx))
                    }),
            )
            .into_any_element()
    }
}

/// El prefijo queda visible aun cuando se recorta una etiqueta larga.
fn distinct_names(names: Vec<String>) -> Vec<String> {
    let mut counts = HashMap::new();
    for name in &names {
        *counts.entry(name).or_insert(0) += 1;
    }
    names
        .iter()
        .enumerate()
        .map(|(index, name)| {
            if counts[name] > 1 {
                format!("#{} · {name}", index + 1)
            } else {
                name.clone()
            }
        })
        .collect()
}

fn tile(entry: &Entry, body: AnyElement, cx: &mut Context<WorkspaceView>) -> impl IntoElement {
    let t = cx.theme();
    let c = th::color;
    let (key, agent) = (entry.key, entry.agent);
    let id = key.view.as_u64() as usize;
    let detail = entry.detail.clone();
    let label = div()
        .id(("monitor-label", id))
        .flex()
        .flex_1()
        .min_w_0()
        .gap(px(t.space.s2))
        .items_center()
        .cursor_pointer()
        .child(panel_view::agent_tag(t, agent))
        .child(div().min_w_0().truncate().child(entry.project.clone()))
        .child(
            th::text(div(), t.text.xs)
                .text_color(c(t.fg.secondary))
                .min_w_0()
                .truncate()
                .child(entry.name.clone()),
        )
        .tooltip(move |_, cx| cx.new(|_| DragGhost(detail.clone())).into())
        .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
            this.select_monitor_terminal(key, agent, w, cx);
        }));
    let header = th::text(div(), t.text.sm)
        .flex_none()
        .flex()
        .items_center()
        .bg(c(t.bg.raised))
        .text_color(c(t.fg.primary))
        .px(px(t.space.s2))
        .gap(px(t.space.s2))
        .child(label)
        .when(entry.active, |d| {
            d.child(glyph(Icon::Terminal).text_color(c(t.accent.base)))
        })
        .child(
            button(("monitor-hide", id), Icon::Eye, "Ocultar del monitor", t).on_click(
                cx.listener(move |this, _: &ClickEvent, w, cx| {
                    cx.stop_propagation();
                    this.toggle_monitor_visibility(key, agent, w, cx);
                }),
            ),
        );
    div()
        .id(("monitor-pane", id))
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(px(t.radii.md))
        .border(px(t.borders.hairline))
        .border_color(c(if entry.active {
            t.accent.base
        } else {
            t.border.subtle
        }))
        .when(!entry.active, |d| {
            d.hover(move |d| d.border_color(c(t.control.border)))
        })
        .child(header)
        .child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .child(body),
        )
}

#[cfg(test)]
mod tests {
    use super::{detect, row_lengths, survey, AgentId, EntityId, Monitor, PaneKind, Source, Task};
    use super::{distinct_names, key_action, KeyAction, Preferences};
    use agm_core::sessions::parse_fg;

    fn source(id: u64, generation: u64) -> Source {
        Source {
            view: EntityId::from(id),
            generation,
        }
    }

    #[test]
    fn monitor_layout_fills_landscape_portrait_and_uneven_rows() {
        assert_eq!(row_lengths(0, 800., 600.), Vec::<usize>::new());
        assert_eq!(row_lengths(1, 800., 600.), [1]);
        assert_eq!(row_lengths(2, 1920., 1080.), [2]);
        assert_eq!(row_lengths(2, 800., 1200.), [1, 1]);
        assert_eq!(row_lengths(4, 1920., 1080.), [2, 2]);
        assert_eq!(row_lengths(5, 1920., 1080.), [3, 2]);
        for n in 1..=96 {
            for (w, h) in [(0., 0.), (1440., 900.), (350., 780.), (3400., 800.)] {
                let lengths = row_lengths(n, w, h);
                assert_eq!(lengths.iter().sum::<usize>(), n);
                assert!(lengths.iter().all(|x| *x > 0));
                assert!(lengths[0] - lengths.last().unwrap() <= 1);
            }
        }
    }

    #[test]
    fn monitor_includes_known_foreground_agents_and_living_dedicated_panels() {
        for (cmd, agent) in [
            ("codex", AgentId::Codex),
            ("/bin/claude", AgentId::Claude),
            ("agy", AgentId::Antigravity),
            ("gemini-cli", AgentId::Gemini),
            ("opencode", AgentId::OpenCode),
        ] {
            assert_eq!(detect(PaneKind::Bash, Some(cmd)), Some(agent));
        }
        assert_eq!(detect(PaneKind::Bash, Some("node")), None);
        assert_eq!(detect(PaneKind::Codex, Some("node")), Some(AgentId::Codex));
        assert_eq!(detect(PaneKind::Codex, Some("-bash")), None);
        assert_eq!(detect(PaneKind::Claude, None), None);
    }

    #[test]
    fn monitor_matches_sessions_by_identity_and_ignores_dead_external_or_restarted() {
        let names = ["one", "two", "three", "four"].map(String::from);
        let procs = parse_fg(
            "two 0 codex\none 0 bash\nexternal 0 claude\nthree 1 codex\nfour 0 claude\n",
            &names,
        );
        let sources = names
            .into_iter()
            .enumerate()
            .map(|(i, s)| (source(i as u64 + 1, 1), s, PaneKind::Bash))
            .collect();
        let monitor = Monitor {
            roster: survey(sources, &procs),
            ..Default::default()
        };
        assert_eq!(monitor.roster.len(), 4);
        assert_eq!(monitor.agent(source(1, 1), PaneKind::Bash), None);
        assert_eq!(
            monitor.agent(source(2, 1), PaneKind::Bash),
            Some(AgentId::Codex)
        );
        assert_eq!(monitor.agent(source(3, 1), PaneKind::Codex), None);
        assert_eq!(
            monitor.agent(source(4, 1), PaneKind::Bash),
            Some(AgentId::Claude)
        );
        assert_eq!(monitor.agent(source(2, 2), PaneKind::Bash), None);
        assert_eq!(monitor.agent(source(5, 1), PaneKind::Bash), None);
    }

    #[test]
    fn monitor_pause_releases_the_poll_and_discards_old_detections() {
        let mut monitor = Monitor {
            poll: Some(Task::ready(())),
            unavailable: true,
            ..Default::default()
        };
        monitor.roster.insert(source(1, 1), Some(AgentId::Claude));
        monitor.pause();
        assert!(monitor.poll.is_none() && !monitor.unavailable && monitor.roster.is_empty());
    }

    #[test]
    fn monitor_focus_switches_only_to_the_selected_living_generation() {
        let mut m = Monitor::default();
        let prefs = Preferences::default();
        let first = source(1, 1);
        let other = source(2, 1);
        assert!(m.select(&prefs, first, AgentId::Codex));
        assert!(m.select(&prefs, other, AgentId::Codex));
        assert!(!m.is_selected(first, AgentId::Codex));
        assert!(m.is_selected(other, AgentId::Codex));
        assert!(!m.is_selected(other, AgentId::Claude));
        assert!(!m.is_selected(source(2, 2), AgentId::Codex));
        m.pause();
        assert!(m.selected.is_none());
    }

    #[test]
    fn monitor_hide_and_restore_never_redirect_input() {
        let mut m = Monitor::default();
        let mut prefs = Preferences::default();
        let first = source(1, 1);
        let other = source(2, 1);
        m.select(&prefs, first, AgentId::Codex);
        assert!(!m.toggle(&mut prefs, other));
        assert!(!m.select(&prefs, other, AgentId::Claude));
        assert!(m.is_selected(first, AgentId::Codex));
        assert!(m.toggle(&mut prefs, first));
        assert_eq!(prefs.hidden.len(), 2);
        assert!(m.selected.is_none());
        assert!(!m.toggle(&mut prefs, first));
        assert!(!prefs.hidden.contains(&first));
        assert!(m.selected.is_none());
        assert!(prefs.hidden.contains(&other));
    }

    #[test]
    fn monitor_hidden_is_per_window_and_generation_across_reopen() {
        let mut prefs = Preferences::default();
        let key = source(2, 7);
        Monitor::default().toggle(&mut prefs, key);
        let mut reopened = Monitor::default();
        assert!(!reopened.select(&prefs, key, AgentId::Codex));
        assert!(reopened.select(&prefs, source(2, 8), AgentId::Codex));
        assert!(reopened.select(&Preferences::default(), key, AgentId::Codex));
    }

    #[test]
    fn monitor_cli_receives_text_arrows_enter_and_escape_instead_of_panel_navigation() {
        for key in [
            "m", "escape", "enter", "up", "down", "left", "right", "tab", "space", "a",
        ] {
            assert_eq!(key_action(key, true), KeyAction::Terminal);
            let expected = if matches!(key, "m" | "escape") {
                KeyAction::Back
            } else {
                KeyAction::Ignore
            };
            assert_eq!(key_action(key, false), expected);
        }
    }

    #[test]
    fn monitor_identifies_same_named_projects_and_terminals() {
        let names = ["app", "editor", "app"].map(String::from);
        assert_eq!(
            distinct_names(names.to_vec()),
            ["#1 · app", "editor", "#3 · app"]
        );
        assert_eq!(
            distinct_names(vec!["backend".into(), "backend".into()]),
            ["#1 · backend", "#2 · backend"]
        );
    }
}
