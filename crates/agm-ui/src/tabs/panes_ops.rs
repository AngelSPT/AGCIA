//! Divisiones y paneles: añadir/cerrar panel, divisores y foco direccional.

use super::*;

impl WorkspaceView {
    // ------------------------------------------------------------ paneles (story 09)
    /// Sesiones de las pestañas y paneles abiertos.
    pub(super) fn live_sessions(&self) -> Vec<String> {
        self.views
            .iter()
            .flat_map(|tp| tp.sessions())
            .chain(self.ws.tabs.iter().map(|t| t.session.clone()))
            .collect()
    }

    /// Todas las sesiones en uso (pestañas y paneles) más las que tienen el kill en vuelo: una pestaña o panel nuevo no
    /// puede reutilizar ninguna.
    pub(super) fn used_sessions(&self) -> Vec<String> {
        let mut v = self.live_sessions();
        v.extend(self.cfg.tracker.reserved());
        v
    }

    /// Para un panel o una plantilla nuevos tampoco se reutilizan nombres de pestañas desacopladas.
    pub(super) fn reserved_pane_sessions(&self) -> Vec<String> {
        let mut names = self.used_sessions();
        names.extend(self.ws.detached_sessions().map(str::to_owned));
        names
    }

    /// Divide el panel con foco: el nuevo es una sesión tmux propia `<proyecto>-<n>` en la misma carpeta, toma el foco.
    /// La consulta de sesiones vivas (`wsl.exe`, ~100-200 ms) corre en segundo plano; el hilo de UI no se bloquea.
    pub(super) fn split_pane(
        &mut self,
        axis: Axis,
        kind: PaneKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.add_pane(Some(axis), kind, window, cx)
    }

    /// «+» (story 41, S63): terminal nuevo (shell) repartiendo la hoja de mayor área (`Layout::add_balanced`).
    pub(crate) fn add_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ws.tabs.is_empty() {
            return;
        }
        self.add_pane(None, PaneKind::Bash, window, cx)
    }

    /// Área aproximada de los paneles (px lógicos) para repartir con `add_balanced`: ventana menos barras, árbol y lista.
    fn pane_area(&self, window: &Window, cx: &App) -> (f32, f32) {
        let t = cx.theme();
        let v = window.viewport_size();
        let (mut w, h) = (f32::from(v.width), f32::from(v.height));
        let a = self.ws.active;
        if self.tree_visible
            && self
                .ws
                .tabs
                .get(a)
                .is_some_and(|t| self.trees.contains_key(&t.session))
        {
            w -= self.tree_width(w, cx);
        }
        w -= t.widths.term_list;
        (
            w.max(1.),
            (h - t.heights.tab_bar - t.heights.status_bar - t.heights.pane_header).max(1.),
        )
    }

    /// Ancho del árbol (px lógicos) con `ws.tree_w` acotado a [160, 50 % de la ventana] (story 57, S93).
    pub(super) fn tree_width(&self, window_w: f32, cx: &App) -> f32 {
        let def = cx.theme().widths.tree;
        divider::clamp_tree(self.ws.tree_w.unwrap_or(def), def, window_w)
    }

    /// Ancho (px) del área principal (visor + terminales) a la derecha del árbol, y si hay árbol visible en esta pestaña.
    fn main_width(&self, window_w: f32, cx: &App) -> f32 {
        let a = self.ws.active;
        let tree = self.tree_visible
            && !self.special()
            && self
                .ws
                .tabs
                .get(a)
                .is_some_and(|t| self.trees.contains_key(&t.session));
        if tree {
            window_w - self.tree_width(window_w, cx) - agm_core::layout::SEP
        } else {
            window_w
        }
    }

    pub(super) fn set_divider(
        &mut self,
        id: DividerId,
        px_a: f32,
        window_w: f32,
        avail: f32,
        cx: &mut Context<Self>,
    ) {
        match id {
            DividerId::Tree => {
                self.ws.tree_w = Some(divider::clamp_tree(px_a, cx.theme().widths.tree, window_w))
            }
            DividerId::Viewer => {
                let r = divider::ratio_from_px(px_a, avail, divider::VIEWER_MIN, divider::TERM_MIN);
                if let Some(t) = self.ws.tabs.get_mut(self.ws.active) {
                    t.split = Some(r);
                }
            }
        }
        self.div_drag = Some(id);
        self.save_soon(cx);
        cx.notify();
    }

    /// Doble clic en el asa: vuelve al ancho (árbol) o proporción (visor) por defecto.
    pub(super) fn reset_divider(&mut self, id: DividerId, cx: &mut Context<Self>) {
        match id {
            DividerId::Tree => self.ws.tree_w = None,
            DividerId::Viewer => {
                if let Some(t) = self.ws.tabs.get_mut(self.ws.active) {
                    t.split = None;
                }
            }
        }
        self.save_soon(cx);
        cx.notify();
    }

    /// Teclado (S90): `Ctrl+Alt+←/→` mueve el divisor del panel con foco (árbol → su divisor; visor u otro foco fuera del
    /// terminal → visor↔terminal si hay visor, si no el del árbol). `false` si no aplica (p. ej. foco en el terminal).
    pub(super) fn divider_key(
        &mut self,
        dir: i32,
        big: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let a = self.ws.active;
        let Some(tab) = self.ws.tabs.get(a) else {
            return false;
        };
        if self.terminal_focused(window, cx) {
            return false;
        }
        let has_viewer = self.viewers.contains_key(&tab.session);
        let tree_here = self.tree_visible && self.trees.contains_key(&tab.session);
        let tree_focus = self
            .trees
            .get(&tab.session)
            .is_some_and(|v| v.read(cx).focus_handle().is_focused(window));
        let vw = f32::from(window.viewport_size().width);
        let def = cx.theme().widths.tree;
        if tree_here && (tree_focus || !has_viewer) {
            self.ws.tree_w = Some(divider::step_tree(
                self.ws.tree_w.unwrap_or(def),
                def,
                vw,
                dir,
                big,
            ));
        } else if has_viewer {
            let avail = self.main_width(vw, cx) - agm_core::layout::SEP;
            let cur = self.ws.tabs[a].split.unwrap_or(divider::DEFAULT_SPLIT);
            self.ws.tabs[a].split = Some(divider::step_key(
                cur,
                avail,
                dir,
                big,
                divider::VIEWER_MIN,
                divider::TERM_MIN,
            ));
        } else {
            return false;
        }
        self.save_soon(cx);
        cx.notify();
        true
    }

    /// Suelta cualquier arrastre de separador/divisor (deja de pintarse en acento).
    pub(super) fn end_drag(&mut self, cx: &mut Context<Self>) {
        let a = self.sep_drag.take().is_some();
        let b = self.div_drag.take().is_some();
        if a || b {
            cx.notify();
        }
    }

    pub(super) fn can_add(layout: &agm_core::layout::Layout, axis: Option<Axis>) -> bool {
        if axis.is_some() {
            layout.can_split()
        } else {
            layout.len() < agm_core::layout::MAX_PANES
        }
    }

    /// `axis`: `Some` divide el panel con foco; `None` reparte equilibrado (`add_balanced`).
    fn add_pane(
        &mut self,
        axis: Option<Axis>,
        kind: PaneKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.add_pane_full(axis, kind, None, None, window, cx)
    }

    /// Una tarea abre su propio shell. Historial abre el ID solicitado en un tmux nuevo.
    pub(super) fn add_pane_full(
        &mut self,
        axis: Option<Axis>,
        kind: PaneKind,
        conversation_id: Option<String>,
        pending_task: Option<tasks_glue::ProjectTaskRun>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let a = self.ws.active;
        let Some(tab) = self.ws.tabs.get(a).cloned() else {
            return;
        };
        let first_args = match &conversation_id {
            Some(id) => {
                let Some(args) = kind.resume_args(id) else {
                    self.notice = Some(
                        "No se puede reanudar este identificador. Elige otra sesión en Historial."
                            .into(),
                    );
                    cx.notify();
                    return;
                };
                args
            }
            None => Vec::new(),
        };
        let (aw, ah) = self.pane_area(window, cx);
        // «+» (`axis == None`) elige él mismo la hoja (`add_balanced`, QA 41 D2): solo cuenta el tope de paneles; con un eje
        // explícito se divide la hoja enfocada y también cuenta su profundidad.
        if !Self::can_add(&self.views[a].layout, axis) {
            self.notice = Some(format!(
                "límite de paneles: máximo {} por pestaña y {} niveles de división",
                agm_core::layout::MAX_PANES,
                agm_core::layout::MAX_DEPTH
            ));
            cx.notify();
            return;
        }
        let live_fn = self.cfg.live.clone();
        cx.spawn_in(window, async move |this, cx| {
            let live = cx.background_executor().spawn(async move { live_fn() }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                // La pestaña activa pudo cambiar o cerrarse mientras tanto.
                if let Some(run) = &pending_task {
                    if this.ws.active != a || !this.task_project_current(run) || !Self::can_add(&this.views[a].layout, axis) {
                        return this.task_blocked(cx);
                    }
                }
                if this.ws.tabs.get(a).map(|t| &t.session) != Some(&tab.session) {
                    return;
                }
                if !Self::can_add(&this.views[a].layout, axis) {
                    return;
                }
                let used = this.reserved_pane_sessions();
                let slug = model::session_slug(&tab.project);
                let (session, pane_cwd) = if let Some(run) = &pending_task {
                    run.new_shell_target(&slug, &used, &live)
                } else if conversation_id.is_some() {
                    // new -A ignoraría los argumentos del Historial al reenganchar otro proceso de la carpeta.
                    (panes::pick_fresh_session(&slug, &used, &live), tab.cwd.clone())
                } else {
                    let used: Vec<&str> = used.iter().map(String::as_str).collect();
                    (model::pick_free_session(&slug, &tab.cwd, &used, &live), tab.cwd.clone())
                };
                let pane_tab = Tab { session: session.clone(), cmd: panes::cmd_for(kind, &this.cfg.cmd), cwd: pane_cwd, first_args, ..tab.clone() };
                let view = Self::new_term((this.cfg.make_term)(&pane_tab), this.gate.clone(), window, cx);
                let tp = &mut this.views[a];
                let id = match axis {
                    Some(axis) => tp.layout.split(axis),
                    None => {
                        let (rects, _) = tp.layout.rects(aw, ah);
                        match tp.layout.add_balanced(&rects) {
                            Some(id) => id,
                            None => {
                                this.notice = Some("no cabe otro terminal: los paneles quedarían demasiado pequeños".into());
                                cx.notify();
                                return;
                            }
                        }
                    }
                };
                if let Some(run) = pending_task {
                    Self::task_on_shell_start(run, id, session.clone(), &view, cx);
                }
                tp.panes.insert(id, panes::Pane { view, started: false, session: session.clone(), kind, conversation_id, label: None, num: None });
                (this.cfg.log)(format!("panel {id} abierto: sesion={session} tipo={kind:?} paneles={}", tp.layout.len()));
                this.notice = None;
                // QA 56 O1: el terminal nuevo recibe el foco de teclado aunque la división se pidiera desde el visor o el árbol.
                this.restore = Restore::Terminal;
                this.focus_pending = true;
                this.changed(cx);
            });
        })
        .detach();
    }

    /// «Abrir Claude aquí» (story 40, FR-27, S60): panel NUEVO de tipo `claude` en la carpeta de la pestaña activa; nunca
    /// escribe nada en un shell existente. Reparte como «+» (`add_balanced`, story 41).
    pub(crate) fn open_claude_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ws.tabs.is_empty() {
            return;
        }
        self.add_pane(None, PaneKind::Claude, window, cx);
    }

    /// «Abrir Antigravity aquí»: panel NUEVO de tipo `Antigravity` (`agy`) en la carpeta de la pestaña activa.
    pub(crate) fn open_antigravity_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ws.tabs.is_empty() {
            return;
        }
        self.add_pane(None, PaneKind::Antigravity, window, cx);
    }

    /// «Abrir Codex aquí»: panel NUEVO de tipo `Codex` (`codex`) en la carpeta de la pestaña activa.
    pub(crate) fn open_codex_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ws.tabs.is_empty() {
            return;
        }
        self.add_pane(None, PaneKind::Codex, window, cx);
    }

    /// «Abrir OpenCode aquí»: panel NUEVO de tipo `OpenCode` (`opencode`) en la carpeta de la pestaña activa.
    pub(crate) fn open_opencode_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ws.tabs.is_empty() {
            return;
        }
        self.add_pane(None, PaneKind::OpenCode, window, cx);
    }

    /// Cierra un panel y mata su sesión tmux (un panel cerrado no deja procesos): el hermano ocupa su espacio y el
    /// foco pasa al vecino. El único panel de una pestaña no se cierra aquí (para eso está `Ctrl+Shift+W`).
    /// El `kill-session` (`wsl.exe`) corre en segundo plano.
    pub(super) fn close_pane(&mut self, id: agm_core::layout::PaneId, cx: &mut Context<Self>) {
        self.close_pane_at(self.ws.active, id, cx)
    }

    /// `×` de una fila de la lista (story 42, S42, S63): con el último terminal equivale a cerrar la pestaña; un panel
    /// muerto o con «No volver a preguntar» se cierra directo; si no, `fg(&[sesión])` en segundo plano (el hilo de UI no
    /// espera a `wsl.exe`) y, con un proceso distinto del shell en primer plano (o sin poder saberlo), diálogo S42.
    pub(crate) fn request_close_pane(
        &mut self,
        id: agm_core::layout::PaneId,
        cx: &mut Context<Self>,
    ) {
        let a = self.ws.active;
        let Some(tab) = self.ws.tabs.get(a) else {
            return;
        };
        let Some(tp) = self.views.get(a) else { return };
        if self.confirm.is_some() || self.checking {
            return;
        }
        if tp.layout.len() <= 1 {
            return self.request_close(a, cx);
        }
        let Some(p) = tp.panes.get(&id) else { return };
        let sync_q = self.affected_queues_for_pane_sync(a, id);
        let skip_fg = self.ws.skip_close_confirm || p.view.read(cx).dead_in_tmux();
        if skip_fg {
            if let Some((q_sids, q_items)) = sync_q {
                if q_items == 0 {
                    (self.cfg.log)(format!(
                        "cerrar terminal {id}: {}; sin confirmación",
                        if self.ws.skip_close_confirm {
                            "sin preguntar"
                        } else {
                            "panel muerto"
                        }
                    ));
                    return self.close_pane_at(a, id, cx);
                }
                let project = title(&self.ws.tabs[a]);
                let label =
                    agm_core::names::pane_label(p.kind, &p.session, p.label.as_deref(), p.num);
                self.confirm = Some(CloseConfirm {
                    discarded: Vec::new(),
                    session: tab.session.clone(),
                    project,
                    sessions: 1,
                    procs: Vec::new(),
                    agent_active: false,
                    unknown: false,
                    dont_ask: false,
                    pane: Some((id, label)),
                    focus: 0,
                    ask_dont_ask: false,
                    queue_sessions: q_sids,
                    queue_items: q_items,
                    keep_queue: false,
                    _guard: self.gate.block(),
                });
                cx.notify();
                return;
            }
        }
        let (key, session, kind) = (tab.session.clone(), p.session.clone(), p.kind);
        let fg = self.cfg.fg.clone();
        let list = vec![session.clone()];
        // Si hay ambigüedad de cola (varios paneles del mismo agente), preparamos los candidatos para resolver por pid.
        let ambig: Vec<(String, Option<u32>, usize)> = if sync_q.is_none() {
            let book = self.queues.snapshot();
            self.snapshot
                .as_ref()
                .and_then(|s| s.projects.iter().find(|pr| pr.id == key))
                .map(|pr| {
                    pr.sessions
                        .iter()
                        .filter(|s| super::queue_glue::pane_matches_agent(kind, s.agent))
                        .filter_map(|s| {
                            let n = book.queue_len(&s.session_id);
                            (n > 0).then(|| (s.session_id.clone(), s.pid, n))
                        })
                        .collect()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let panel_cfg = self
            .cfg
            .panel
            .as_ref()
            .map(|pc| (pc.pool.clone(), pc.distro.clone(), pc.socket.clone()));
        self.checking = true;
        cx.spawn(async move |this, cx| {
            let (res, q_res) = cx
                .background_executor()
                .spawn(async move {
                    let fg_res = if skip_fg { Ok(Vec::new()) } else { fg(&list) };
                    let q = match sync_q {
                        Some(q) => q,
                        None => match panel_cfg {
                            Some((pool, distro, socket)) => {
                                let mut sids = Vec::new();
                                let mut total = 0usize;
                                let agents_list = if ambig.iter().any(|(_, pid, _)| pid.is_none()) {
                                    match agm_core::monitor::fetch_agents(&pool, &distro) {
                                        Event::Agents(Ok(l)) => l,
                                        _ => Vec::new(),
                                    }
                                } else {
                                    Vec::new()
                                };
                                for (sid, known_pid, n) in ambig {
                                    let pid = known_pid.or_else(|| {
                                        agents_list
                                            .iter()
                                            .find(|a| a.session_id.as_deref() == Some(sid.as_str()))
                                            .and_then(|a| a.pid)
                                    });
                                    if let Some(p) = pid {
                                        if agm_core::sessions::locate_pane(&distro, &socket, p)
                                            .as_deref()
                                            == Some(list[0].as_str())
                                        {
                                            sids.push(sid);
                                            total += n;
                                        }
                                    }
                                }
                                (sids, total)
                            }
                            None => (Vec::new(), 0),
                        },
                    };
                    (fg_res, q)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.finish_close_pane_check(key, id, session, kind, skip_fg, res, q_res, cx)
            });
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_close_pane_check(
        &mut self,
        key: String,
        id: agm_core::layout::PaneId,
        session: String,
        kind: PaneKind,
        skip_fg: bool,
        res: Result<Vec<PaneProc>, String>,
        (q_sids, q_items): (Vec<String>, usize),
        cx: &mut Context<Self>,
    ) {
        self.checking = false;
        let Some(i) = self.ws.tabs.iter().position(|t| t.session == key) else {
            return;
        };
        // el panel pudo cerrarse (o reiniciarse con otra sesión) mientras se consultaba tmux
        if self
            .views
            .get(i)
            .and_then(|tp| tp.panes.get(&id))
            .map(|p| &p.session)
            != Some(&session)
        {
            return;
        }
        let (procs, unknown) = if skip_fg {
            (Vec::new(), false)
        } else {
            match &res {
                Ok(v) => (
                    v.iter()
                        .filter(|p| !sessions::is_shell(&p.command))
                        .map(|p| super::close_recover::pane_proc_name(kind, &p.command))
                        .collect::<Vec<_>>(),
                    false,
                ),
                Err(_) => (Vec::new(), true),
            }
        };
        if procs.is_empty() && !unknown && q_items == 0 {
            (self.cfg.log)(format!(
                "cerrar terminal {id} ({session}): en el shell; sin confirmación"
            ));
            if self.views[i].layout.len() > 1 {
                self.close_pane_at(i, id, cx)
            } else {
                self.request_close(i, cx)
            }
            return;
        }
        (self.cfg.log)(format!("cerrar terminal {id} ({session}): confirmación (en primer plano: {procs:?}, no comprobado: {unknown}, cola: {q_items})"));
        let project = title(&self.ws.tabs[i]);
        let label = self
            .views
            .get(i)
            .and_then(|tp| tp.panes.get(&id))
            .map(|p| agm_core::names::pane_label(kind, &session, p.label.as_deref(), p.num))
            .unwrap_or_else(|| crate::term_list::label(kind, &session));
        self.confirm = Some(CloseConfirm {
            discarded: Vec::new(),
            session: key,
            project,
            sessions: 1,
            procs: procs.clone(),
            agent_active: !procs.is_empty() && kind.is_agent(),
            unknown,
            dont_ask: false,
            pane: Some((id, label)),
            focus: 0,
            ask_dont_ask: !skip_fg && (!procs.is_empty() || unknown),
            queue_sessions: q_sids,
            queue_items: q_items,
            keep_queue: false,
            _guard: self.gate.block(),
        });
        cx.notify();
    }

    pub(super) fn close_pane_at(
        &mut self,
        a: usize,
        id: agm_core::layout::PaneId,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.ws.tabs.get(a).cloned() else {
            return;
        };
        let tp = &mut self.views[a];
        let Some(focus) = tp.layout.close(id) else {
            self.notice = Some("es el único panel: Ctrl+Shift+W cierra la pestaña".into());
            cx.notify();
            return;
        };
        let Some(p) = tp.panes.remove(&id) else {
            return;
        };
        let session = p.session.clone();
        drop(p); // suelta la vista: se cierra la ConPTY
                 // La sesión de la pestaña ya no existe si se cerró su panel: pasa a la del panel que recibe el foco,
                 // para que `state.json` no apunte a una sesión muerta.
        if session == tab.session {
            if let Some(np) = self.views[a].panes.get(&focus) {
                let new_session = np.session.clone();
                self.ws.tabs[a].session = new_session.clone();
                self.rekey_tab_session(&tab.session, new_session);
            }
        }
        (self.cfg.log)(format!(
            "panel {id} cerrado: sesion={session} foco={focus} paneles={}",
            self.views[a].layout.len()
        ));
        // El nombre queda reservado hasta que el `kill-session` termine: una división inmediata no lo reutiliza.
        let c = sessions::close_sessions(&self.cfg.tracker, vec![session], self.cfg.kill.clone());
        for r in c.rejected {
            (self.cfg.log)(format!(
                "kill-session: nombre no válido {r:?}; no se mata nada con él"
            ));
        }
        self.notice = None;
        self.changed(cx);
        // El vecino sigue oculto si el editor está maximizado. Buscar el visor por la clave ya promovida.
        let active = &self.ws.tabs[a].session;
        if a == self.ws.active
            && !self.special()
            && self.viewer_maximized.contains(active)
            && self.viewers.contains_key(active)
        {
            self.restore = Restore::Viewer;
            self.focus_now(Restore::Viewer, cx);
        }
    }

    pub(crate) fn focus_pane(&mut self, id: agm_core::layout::PaneId, cx: &mut Context<Self>) {
        if let Some(tp) = self.views.get_mut(self.ws.active) {
            if tp.layout.focus() != id && tp.layout.set_focus(id) {
                tp.sync_zoom(); // maximizado: el nuevo activo pasa a ser el maximizado (story 56)
                self.save_soon(cx);
                cx.notify();
            }
        }
        // Un clic en el terminal recupera siempre el foco (p. ej. tras haber clicado el árbol).
        self.focus_pending = true;
        cx.notify();
    }

    /// Maximiza el panel activo o restaura (story 56, FR-36; botón de la cabecera y `Ctrl+Shift+M`). Es solo estado de la
    /// UI: el `Layout` y las sesiones tmux no cambian; el cambio de tamaño de cada vista llega por su pintado (una sola
    /// resize de ConPTY por transición).
    pub(crate) fn toggle_maximize(&mut self, cx: &mut Context<Self>) {
        let Some(tp) = self.views.get_mut(self.ws.active) else {
            return;
        };
        if tp.toggle_zoom() {
            let m = tp.zoomed();
            (self.cfg.log)(format!(
                "terminal {}: {}",
                tp.layout.focus(),
                if m.is_some() {
                    "maximizado"
                } else {
                    "restaurado"
                }
            ));
            self.focus_pending = true;
            self.save_now();
            cx.notify();
        }
    }

    /// Siguiente/anterior terminal del proyecto en el orden de la lista, con vuelta (story 56; `Ctrl+Shift+AvPág/RePág`).
    /// Con uno maximizado el nuevo activo pasa a ser el maximizado. Con uno solo no hace nada.
    pub(crate) fn cycle_terminal(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(tp) = self.views.get_mut(self.ws.active) else {
            return;
        };
        if tp.layout.cycle_focus(forward).is_some() {
            tp.sync_zoom();
            self.save_soon(cx);
            self.focus_pending = true;
            cx.notify();
        }
    }

    pub(super) fn focus_dir(&mut self, dir: Dir, cx: &mut Context<Self>) -> bool {
        let Some(tp) = self.views.get_mut(self.ws.active) else {
            return false;
        };
        let ok = tp.layout.focus_dir(dir, 1000., 1000.);
        if ok {
            tp.sync_zoom();
            self.save_soon(cx);
            self.focus_pending = true;
            cx.notify();
        }
        ok
    }

    /// Arrastre de un separador: `pos` y `size` en píxeles dentro del contenedor de la división.
    pub(crate) fn drag_sep(&mut self, path: &[bool], pos: f32, size: f32, cx: &mut Context<Self>) {
        if self.sep_drag.as_deref() != Some(path) {
            self.sep_drag = Some(path.to_vec());
            cx.notify();
        }
        if let Some(tp) = self.views.get_mut(self.ws.active) {
            if tp.layout.drag_in(path, pos, size) {
                self.save_soon(cx);
                cx.notify();
            }
        }
    }
}
