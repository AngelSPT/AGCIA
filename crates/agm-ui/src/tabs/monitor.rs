//! Vista global de las PTY existentes. No monta los TermView interactivos.
use super::*;
use crate::action_icon::{glyph, Icon};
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

#[derive(Default)]
pub(super) struct Monitor {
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

impl Monitor {
    pub(super) fn pause(&mut self) {
        self.poll = None;
        self.previews.clear();
        self.roster.clear();
        self.unavailable = false;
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

    fn visit_monitor(&mut self, key: Source, agent: AgentId, cx: &mut Context<Self>) {
        let Some(monitor) = &self.monitor else { return };
        if self.gate.blocked() {
            return;
        }
        for (index, group) in self.views.iter().enumerate() {
            for (&id, pane) in &group.panes {
                if pane.view.entity_id() == key.view
                    && Source::live(pane, cx) == Some(key)
                    && monitor.agent(key, pane.kind) == Some(agent)
                {
                    self.focus_terminal(index, id, cx);
                    return;
                }
            }
        }
        cx.notify();
    }

    pub(super) fn render_monitor(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let c = th::color;
        if !window.is_visible() {
            return div().into_any_element();
        }
        if self.monitor.as_ref().is_some_and(|m| m.poll.is_none()) {
            let poll = self.monitor_poll(cx);
            self.monitor.as_mut().unwrap().poll = Some(poll);
        }
        let monitor = self.monitor.as_mut().unwrap();
        let appearance = (agm_theme::generation(), crate::zoom::size());
        if monitor.appearance != appearance {
            monitor.previews.clear();
            monitor.appearance = appearance;
        }
        let mut live = HashSet::new();
        let mut tiles = Vec::new();
        for (tab, group) in self.ws.tabs.iter().zip(&self.views) {
            for id in group.layout.order() {
                let Some(pane) = group.panes.get(&id) else {
                    continue;
                };
                let Some(key) = Source::live(pane, cx) else {
                    continue;
                };
                let Some(agent) = monitor.agent(key, pane.kind) else {
                    continue;
                };
                if !live.insert(key) {
                    continue;
                }
                let preview = monitor
                    .previews
                    .entry(key)
                    .or_insert_with(|| cx.new(|cx| Preview::new(&pane.view, cx)))
                    .clone();
                let name = agm_core::names::pane_label(
                    pane.kind,
                    &pane.session,
                    pane.label.as_deref(),
                    pane.num,
                );
                let header = th::text(div(), t.text.sm)
                    .flex_none()
                    .flex()
                    .items_center()
                    .bg(c(t.bg.raised))
                    .text_color(c(t.fg.primary))
                    .px(px(t.space.s2))
                    .py(px(t.space.s1))
                    .gap(px(t.space.s2))
                    .child(panel_view::agent_tag(t, agent))
                    .child(div().min_w_0().truncate().child(format!(
                        "{}  ·  {}",
                        title(tab),
                        name
                    )));
                let tile = div()
                    .id(("monitor-pane", key.view.as_u64() as usize))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(px(t.radii.md))
                    .border(px(t.borders.hairline))
                    .border_color(c(t.border.subtle))
                    .cursor_pointer()
                    .hover(move |d| d.border_color(c(t.accent.base)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.visit_monitor(key, agent, cx)
                    }))
                    .child(header)
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_hidden()
                            .child(preview.cached(StyleRefinement::default().size_full())),
                    );
                tiles.push(tile);
            }
        }
        monitor.previews.retain(|key, _| live.contains(key));
        let size = window.viewport_size();
        let width = f32::from(size.width);
        let n = tiles.len();
        let back = th::text(th::control_button("monitor-back", t), t.text.sm)
            .h(px(t.heights.button))
            .px(px(t.space.s2))
            .gap(px(t.space.s1))
            .rounded(px(t.radii.md))
            .child(glyph(Icon::Left))
            .child("Panel · Esc")
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_monitor(cx)));
        let heading = th::text(div(), t.text.base)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(t.space.s3))
            .text_color(c(t.fg.primary))
            .child(back)
            .child(format!("Monitor de agentes · {n}"))
            .when(monitor.unavailable || width >= 720., |d| {
                d.child(
                    th::text(div(), t.text.sm)
                        .ml_auto()
                        .truncate()
                        .text_color(c(t.fg.secondary))
                        .child(if monitor.unavailable {
                            "No se pudieron consultar las consolas"
                        } else {
                            "Solo lectura  ·  Haz clic para ir a la terminal"
                        }),
                )
            });
        let mut grid = div()
            .size_full()
            .flex()
            .flex_col()
            .p(px(t.space.s2))
            .gap(px(t.space.s2))
            .child(heading);
        if n == 0 {
            grid = grid.child(div().flex_1().flex().flex_col().items_center().justify_center()
                .gap(px(t.space.s2)).text_color(c(t.fg.primary)).child("Sin agentes activos")
                .child(th::text(div(),t.text.sm).text_color(c(t.fg.secondary))
                    .child("Al iniciar un agente en un proyecto abierto, su terminal aparecerá aquí.")));
        }
        let mut tiles = tiles.into_iter();
        for count in row_lengths(n, width, f32::from(size.height) - t.heights.button) {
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
        grid.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{detect, row_lengths, survey, AgentId, EntityId, Monitor, PaneKind, Source, Task};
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
}
