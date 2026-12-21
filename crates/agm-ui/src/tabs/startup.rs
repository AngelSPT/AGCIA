//! Arranque, persistencia, driver del panel, toasts y estado de sesiones/paneles de `WorkspaceView`.

use super::*;

impl WorkspaceView {
    /// Foto del estado a guardar: pestañas con su layout vivo, árbol visible y ventana.
    pub(super) fn snapshot(&self) -> Workspace {
        let mut ws = self.ws.clone();
        for (t, tp) in ws.tabs.iter_mut().zip(&self.views) {
            t.layout = Some(tp.export());
        }
        ws.tree_hidden = !self.tree_visible;
        ws.window = self.win;
        ws
    }

    /// Guarda ya (cambio estructural o cierre de la ventana). Invalida cualquier guardado con retardo pendiente.
    pub(super) fn save_now(&mut self) {
        self.save_gen += 1;
        (self.cfg.persist)(&self.snapshot());
    }

    /// Guarda dentro de unos instantes (debounce): arrastres de separador, foco, mover/redimensionar la ventana.
    pub(super) fn save_soon(&mut self, cx: &mut Context<Self>) {
        self.save_gen += 1;
        let gen = self.save_gen;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(400))
                .await;
            let _ = this.update(cx, |this, _| {
                if this.save_gen == gen {
                    this.save_now();
                }
            });
        })
        .detach();
    }

    /// Tras el primer frame: arranca los paneles, primero los de la pestaña activa (story 10: restauración).
    pub fn go_live(&mut self, cx: &mut Context<Self>) {
        self.live = true;
        // Carga de syntaxes/temas fuera del primer frame y del hilo de UI (NFR-1).
        std::thread::spawn(agm_core::viewer::preload);
        // Story 19: kills fallidos de una ejecución anterior (solo lo anotado por la app; nunca las sesiones de las
        // pestañas y paneles restaurados).
        let protected = self.live_sessions();
        let n = sessions::retry_pending(&self.cfg.tracker, &protected, self.cfg.kill.clone()).len();
        if n > 0 {
            (self.cfg.log)(format!(
                "kill-session: reintentando {n} sesión(es) huérfana(s) de una ejecución anterior"
            ));
        }
        self.ensure_started(cx);
        self.ensure_tree(cx);
        self.refresh_all_tasks(false, cx);
        self.start_panel(cx);
        self.start_helper_check(cx);
        cx.notify();
    }

    /// Arranca el driver del panel global (tras el primer frame: NFR-1). El hilo del driver avisa por un canal futuro y la
    /// vista solo se repinta cuando cambia el estado de las sesiones (sin temporizadores, NFR-6).
    fn start_panel(&mut self, cx: &mut Context<Self>) {
        let Some(pc) = &self.cfg.panel else { return };
        if self.panel_driver.is_some() {
            return;
        }
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
        let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let _ = tx.unbounded_send(());
        });
        let (ev_tx, ev_rx) = std::sync::mpsc::channel::<Event>();
        self.panel_notify = Some(notify.clone());
        agm_core::diag::set_panic_notify(notify.clone());
        let driver = PanelDriver::spawn(
            DriverConfig::real(pc.pool.clone(), &pc.distro),
            ev_tx,
            notify,
        );
        self.panel_driver = Some(driver);
        self.panel_rx = Some(ev_rx);
        // Story 31: clic en un toast (hilo COM) -> canal futuro -> `Command::Focus` + ventana al frente en el hilo de UI.
        let (atx, mut arx) = futures::channel::mpsc::unbounded::<(Option<String>, String)>();
        self.toasts = Some(ToastHost::new(
            Arc::new(move |p, s| {
                let _ = atx.unbounded_send((p, s));
            }),
            self.cfg.log.clone(),
        ));
        // Story 103 (S285): aviso único de `config.toml` con campos inválidos (la línea ya está en agm.log).
        if let Some(msg) = agm_core::settings::take_startup_notice() {
            self.toast_config(msg);
        }
        cx.spawn(async move |this, cx| {
            while let Some((project, session)) = arx.next().await {
                if this
                    .update(cx, |v, cx| v.activate_from_toast(project, session, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        self.sync_projects();
        self.sync_codex_approvals(cx);
        if self
            .views
            .iter()
            .flat_map(|tab| tab.panes.values())
            .any(|pane| pane.view.read(cx).codex_turn_done())
        {
            self.refresh_panel_fg(cx);
        }
        self.refresh_project_info();
        if self.panel_active && !self.overlay_view() {
            self.sync_panel_visible(cx);
        }
        cx.spawn(async move |this, cx| {
            while rx.next().await.is_some() {
                if this.update(cx, |v, cx| v.drain_panel(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Solo metadatos de las vistas que siguen abiertas, incluso en pestañas ocultas.
    pub(super) fn sync_codex_approvals(&mut self, cx: &App) {
        let Some(driver) = &self.panel_driver else {
            return;
        };
        let mut panes = Vec::new();
        for (tab, group) in self.ws.tabs.iter().zip(&self.views) {
            for pane in group.panes.values() {
                if pane.view.read(cx).codex_approval() {
                    panes.push((tab.session.clone(), pane.session.clone()));
                }
            }
        }
        if panes != self.codex_approvals {
            driver.set_codex_approvals(panes.clone());
            self.codex_approvals = panes;
        }
    }

    /// Publica la intersección entre el proceso validado y la evidencia de su terminal actual.
    /// Al cerrarse una terminal o cambiar su pantalla, puede retirar una observación de inmediato.
    pub(super) fn sync_codex_done(&mut self, foreground: Option<&HashSet<String>>, cx: &App) {
        let Some(driver) = &self.panel_driver else {
            return;
        };
        let mut panes: Vec<_> = self
            .views
            .iter()
            .flat_map(|tab| tab.panes.values())
            .filter(|pane| {
                foreground.map_or_else(
                    || self.codex_done.contains(&pane.session),
                    |fg| fg.contains(&pane.session),
                ) && pane.view.read(cx).codex_turn_done()
            })
            .map(|pane| pane.session.clone())
            .collect();
        panes.sort_unstable();
        panes.dedup();
        if panes != self.codex_done {
            driver.set_codex_done(panes.clone());
            self.codex_done = panes;
        }
    }

    /// Recoge lo que emitió el driver (`Event::Sessions` y `Event::Panel`).
    fn drain_panel(&mut self, cx: &mut Context<Self>) {
        let mut any = false;
        if let Some(msg) = agm_core::diag::take_panic_notice() {
            self.toast_panic(msg);
        }
        for (generation, project, pane) in self.focus_rx.try_iter().collect::<Vec<_>>() {
            if self.focus_gen == generation {
                self.apply_pane_focus(&project, pane.as_deref(), cx);
            }
        }
        for (k, branch, agf) in self.info_rx.try_iter().collect::<Vec<_>>() {
            self.proj_info.insert(k, (branch, agf));
            any = true;
        }
        let Some(rx) = &self.panel_rx else {
            if any {
                cx.notify();
            }
            return;
        };
        let mut sessions_changed = false;
        for ev in rx.try_iter().collect::<Vec<_>>() {
            match ev {
                Event::Sessions(s) => {
                    (self.cfg.log)(format!(
                        "panel: rev {} · {} sesiones vivas · {} esperando permiso",
                        s.rev,
                        s.live_count(),
                        s.count(SessionState::WaitingPermission)
                    ));
                    self.toast_new(&s);
                    self.snapshot = Some(s);
                    sessions_changed = true;
                    self.dispatch_queues(cx);
                    self.sync_queue_modals(cx);
                    any = true;
                }
                Event::Panel(st) => {
                    // La hora del último evento se refresca aunque no cambie la disponibilidad.
                    // El despacho lo decide la instantánea de sesiones, nunca la hora por sí sola.
                    let changed = self.panel_status.link != st.link
                        || self.panel_status.hooks != st.hooks
                        || agm_core::panel_driver::AGENTS
                            .into_iter()
                            .any(|a| self.panel_status.hooks_available(a) != st.hooks_available(a));
                    self.panel_status = st;
                    if changed {
                        (self.cfg.log)(format!(
                            "panel: enlace {:?} · hooks {:?}",
                            self.panel_status.link, self.panel_status.hooks
                        ));
                        self.dispatch_queues(cx);
                        self.sync_queue_modals(cx);
                    }
                    any = true;
                }
                _ => {}
            }
        }
        if sessions_changed {
            self.capture_conversations(cx);
        }
        if any {
            cx.notify();
        }
    }

    /// Aviso de un pánico (story 87): toast de Windows con el mensaje; el detalle y la traza están en agm.log.
    fn toast_config(&self, msg: String) {
        let Some(host) = &self.toasts else { return };
        host.show(agm_core::notify::ToastRequest {
            project: None,
            session_id: "agcia-config".into(),
            state: SessionState::Error,
            title: "AGCIA: config.toml con avisos".into(),
            body: format!("{msg} (ver agm.log)"),
        });
    }

    fn toast_panic(&self, msg: String) {
        let Some(host) = &self.toasts else { return };
        host.show(agm_core::notify::ToastRequest {
            project: None,
            session_id: "agcia-panic".into(),
            state: SessionState::Error,
            title: "AGCIA: error interno".into(),
            body: format!("{msg} (ver agm.log)"),
        });
    }

    /// Avisos de Windows de lo que cambió en esta instantánea (story 31): solo entradas a Permiso/Espera/Error, sin repetir y
    /// sin avisar si la ventana tiene el foco en la pestaña de ese proyecto.
    fn toast_new(&mut self, snap: &Snapshot) {
        let Some(host) = &self.toasts else { return };
        let visible = (!self.special())
            .then(|| self.ws.tabs.get(self.ws.active).map(|t| t.session.as_str()))
            .flatten();
        let names: HashMap<&str, &str> = self
            .ws
            .tabs
            .iter()
            .map(|t| (t.session.as_str(), t.project.as_str()))
            .collect();
        let name_of = |id: &str| {
            names
                .get(id)
                .map(|s| s.to_string())
                .unwrap_or_else(|| id.to_string())
        };
        let ctx = WindowCtx {
            active: self.window_active,
            visible_project: visible,
            name_of: &name_of,
        };
        if let Some(old) = &self.snapshot {
            for s in old.live().filter(|s| panel_view::is_codex_approval(s)) {
                if !snap
                    .live()
                    .any(|v| v.session_id == s.session_id && panel_view::is_codex_approval(v))
                {
                    host.remove(&s.session_id);
                }
            }
        }
        // Una terminal puede estar oculta por el editor o por otra división maximizada.
        let zoom = self
            .views
            .get(self.ws.active)
            .and_then(|tp| tp.zoomed().and_then(|id| tp.panes.get(&id)));
        let editor = visible.is_some_and(|id| self.viewer_maximized.contains(id));
        for r in self.notifier.observe_with_hidden(snap, &ctx, |s| {
            panel_view::is_codex_approval(s)
                && (editor
                    || zoom.is_some_and(|p| fg_session_pane(&s.session_id) != Some(&p.session)))
        }) {
            (self.cfg.log)(format!(
                "toast: {} · {:?} · {}",
                r.session_id, r.state, r.title
            ));
            host.show(r);
        }
    }

    /// Clic en un toast: trae la ventana al frente y va a la pestaña/panel de la sesión (`Command::Focus`); una sesión externa
    /// (sin pestaña) lleva al Panel global.
    pub(super) fn activate_from_toast(
        &mut self,
        project: Option<String>,
        session: String,
        cx: &mut Context<Self>,
    ) {
        (self.cfg.log)(format!(
            "toast: activado · proyecto {project:?} · sesión {session}"
        ));
        if let Some(pane) = session.strip_prefix("fg:codex:") {
            if !self
                .codex_approvals
                .iter()
                .any(|(p, t)| Some(p) == project.as_ref() && t == pane)
            {
                return;
            }
        }
        crate::window::raise_main_window();
        match project {
            Some(p) if self.ws.tabs.iter().any(|t| t.session == p) => {
                self.focus_session(&p, Some(&session), cx)
            }
            _ => self.show_panel(cx),
        }
    }

    /// Lectura PUNTUAL de rama y fase `agf` de los proyectos sin árbol (D4, QA 29): un hilo por proyecto, una sola vez (al arrancar y
    /// al mostrar el Panel). Sin vigilantes, sin watches y sin temporizadores.
    pub(super) fn refresh_project_info(&self) {
        let (Some(tc), Some(notify)) = (&self.cfg.tree, &self.panel_notify) else {
            return;
        };
        for t in self
            .ws
            .tabs
            .iter()
            .filter(|t| !self.trees.contains_key(&t.session))
        {
            let Some(root) = (tc.root_for)(t) else {
                continue;
            };
            let (pool, tx, notify, key) = (
                tc.pool.clone(),
                self.info_tx.clone(),
                notify.clone(),
                t.session.clone(),
            );
            std::thread::spawn(move || {
                let git = match &root {
                    Root::Wsl { distro, path } => {
                        agm_core::monitor::git_state(pool.git_status(distro, path))
                    }
                    Root::Local { path } => agm_core::monitor::local_git_state(path),
                };
                let branch = match git {
                    GitState::Repo(i) => Some(i.branch),
                    _ => None,
                };
                let agf = agm_core::agf::read(&root, &pool);
                if tx.send((key, branch, agf)).is_ok() {
                    notify();
                }
            });
        }
    }

    /// `Command::Focus{project, session}` (clic en una tarjeta o fila del panel, «Ir al terminal ›»): activa la pestaña del proyecto
    /// y enfoca el panel `claude` de ESA sesión. Con un solo panel `claude` es inmediato. Con varios (QA 29 D5) la sesión se casa con su
    /// panel por el `pid` del listado de agentes frente a los procesos de los paneles de tmux, en un hilo de fondo; si no se puede casar
    /// (sin `pid`, `claude` fuera de la app) se enfoca el primer panel `claude`, como antes.
    pub(crate) fn focus_session(
        &mut self,
        project: &str,
        session: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let Some(i) = self.ws.tabs.iter().position(|t| t.session == project) else {
            return;
        };
        // Un aviso antiguo nunca debe acabar en otro agente al cerrar o recrear la terminal.
        if let Some(pane) = session.and_then(|id| id.strip_prefix("fg:codex:")) {
            let Some(tp) = self.views.get(i) else { return };
            let Some(term) = tp.panes.values().find(|p| p.session == pane) else {
                return;
            };
            if !term.view.read(cx).session_alive() {
                return;
            }
            self.restore = Restore::Terminal;
        }
        if self.viewer_maximized.remove(project) {
            if let Some(v) = self.viewers.get(project).cloned() {
                v.update(cx, |v, _| v.set_maximized(false));
            }
        }
        self.set_panel_active(false, cx);
        self.ws.activate(i);
        let is_fg = session.is_some_and(|s| s.starts_with(agm_core::agents::FG_SESSION_PREFIX));
        if is_fg {
            let pane = session.and_then(fg_session_pane).map(str::to_string);
            self.apply_pane_focus(project, pane.as_deref(), cx);
        } else {
            let agents = self.views.get(i).map_or(0, |tp| {
                tp.panes.values().filter(|p| p.kind.is_agent()).count()
            });
            match session.filter(|_| agents > 1) {
                Some(sid) => self.locate_session_pane(project, sid),
                None => self.apply_pane_focus(project, None, cx),
            }
        }
        self.changed(cx);
    }

    /// Consulta puntual (en hilo de fondo, sin temporizadores) los procesos en primer plano de los paneles abiertos
    /// y los entrega a `PanelDriver::apply_fg` para descubrir sesiones Codex/Gemini sin hooks (story 168, AC1-AC2).
    pub(super) fn refresh_panel_fg(&mut self, cx: &mut Context<Self>) {
        let Some(driver) = &self.panel_driver else {
            return;
        };
        let mut sessions = Vec::new();
        let mut seen = HashSet::new();
        for s in self.live_sessions() {
            if seen.insert(s.clone()) {
                sessions.push(s);
            }
        }
        self.fg_gen = self.fg_gen.wrapping_add(1);
        let gen = self.fg_gen;
        if sessions.is_empty() {
            driver.apply_fg(Vec::new());
            self.sync_codex_done(None, cx);
            return;
        }
        let fg = self.cfg.fg.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { fg(&sessions) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.fg_gen != gen {
                    return;
                }
                let mut codex = HashSet::new();
                if let (Ok(procs), Some(d)) = (res, &this.panel_driver) {
                    codex.extend(
                        procs
                            .iter()
                            .filter(|p| {
                                agm_core::agents::fg_agent(&p.command)
                                    == Some(agm_core::claude::AgentId::Codex)
                            })
                            .map(|p| p.session.clone()),
                    );
                    d.apply_fg(procs);
                    for pane in this.views.iter().flat_map(|tab| tab.panes.values()) {
                        if !codex.contains(&pane.session) && pane.view.read(cx).codex_turn_done() {
                            pane.view.update(cx, |v, _| v.reject_codex_turn());
                        }
                    }
                }
                this.sync_codex_done(Some(&codex), cx);
            });
        })
        .detach();
    }

    /// Da el foco al panel `claude` cuya sesión tmux es `pane` (o, sin ella, al primero) de la pestaña `project`, si el usuario sigue
    /// en esa pestaña (el casado va en segundo plano y puede llegar tarde).
    fn apply_pane_focus(&mut self, project: &str, pane: Option<&str>, cx: &mut Context<Self>) {
        let Some(i) = self.ws.tabs.iter().position(|t| t.session == project) else {
            return;
        };
        if self.special() || self.ws.active != i {
            return;
        }
        if self.viewer_maximized.remove(project) {
            if let Some(v) = self.viewers.get(project).cloned() {
                v.update(cx, |v, _| v.set_maximized(false));
            }
        }
        let Some(tp) = self.views.get_mut(i) else {
            return;
        };
        let mut ids = tp.layout.panes();
        ids.sort_unstable();
        let is_agent =
            |id: &agm_core::layout::PaneId| tp.panes.get(id).is_some_and(|p| p.kind.is_agent());
        let target = pane
            .and_then(|s| {
                ids.iter()
                    .copied()
                    .find(|id| is_agent(id) && tp.panes.get(id).is_some_and(|p| p.session == s))
            })
            .or_else(|| {
                pane.and_then(|s| {
                    ids.iter()
                        .copied()
                        .find(|id| tp.panes.get(id).is_some_and(|p| p.session == s))
                })
            })
            .or_else(|| ids.iter().copied().find(|id| is_agent(id)));
        if let Some(id) = target {
            tp.layout.set_focus(id);
        }
        self.changed(cx);
    }

    /// Casa la sesión de Claude `sid` con su panel (hilo de fondo): `pid` del modelo o, si falta, del listado de agentes; luego los
    /// procesos de los paneles de tmux. El resultado vuelve por `focus_rx`.
    fn locate_session_pane(&self, project: &str, sid: &str) {
        let (Some(pc), Some(notify)) = (&self.cfg.panel, &self.panel_notify) else {
            return;
        };
        let known = self
            .snapshot
            .as_ref()
            .and_then(|s| {
                s.projects
                    .iter()
                    .flat_map(|p| p.sessions.iter())
                    .chain(s.external.iter())
                    .find(|x| x.session_id == sid)
            })
            .and_then(|x| x.pid);
        let (pool, distro, socket, tx, notify) = (
            pc.pool.clone(),
            pc.distro.clone(),
            pc.socket.clone(),
            self.focus_tx.clone(),
            notify.clone(),
        );
        let (project, sid) = (project.to_string(), sid.to_string());
        let generation = self.focus_gen;
        std::thread::spawn(move || {
            let pid = known.or_else(|| match agm_core::monitor::fetch_agents(&pool, &distro) {
                Event::Agents(Ok(list)) => list
                    .into_iter()
                    .find(|a| a.session_id.as_deref() == Some(sid.as_str()))
                    .and_then(|a| a.pid),
                _ => None,
            });
            let pane = pid.and_then(|p| agm_core::sessions::locate_pane(&distro, &socket, p));
            if tx.send((generation, project, pane)).is_ok() {
                notify();
            }
        });
    }

    /// Permitir/Denegar desde la bandeja: el ÚNICO camino por el que sale una decisión de permiso (clic explícito en el botón). El
    /// driver la descarta si la petición ya no es la vigente, caducó o cambió el helper.
    pub(crate) fn decide_pending(
        &mut self,
        session: &str,
        seq: u64,
        decision: agm_core::panel_driver::Decision,
    ) {
        (self.cfg.log)(format!("bandeja: {decision:?} sesión {session} seq {seq}"));
        if let Some(d) = &self.panel_driver {
            d.decide(session, seq, decision);
        }
    }

    /// Fila externa del Panel (story 45, FR-34): «Abrir» = `open_or_focus` de su carpeta (`to_windows(cwd)`): una pestaña con shell
    /// (AGCIA no puede adjuntar un `claude` que corre en otro terminal, FR-27) o, si ya hay una de esa carpeta, la activa; al haber
    /// pestaña, `project_of(cwd)` reasigna la sesión a su tarjeta. Carpeta inexistente: pestaña de error accionable (sondeo de la story 94).
    pub(crate) fn open_external(&mut self, cwd: &str, window: &mut Window, cx: &mut Context<Self>) {
        let distro = self
            .cfg
            .panel
            .as_ref()
            .map(|p| p.distro.clone())
            .unwrap_or_default();
        let path = agm_core::model::to_windows(cwd, &distro);
        (self.cfg.log)(format!("panel: abrir sesión externa cwd={cwd} -> {path}"));
        self.open_or_focus(&path, window, cx);
    }

    /// «Descartar» una fila externa (story 45, S77): acción local; el driver oculta la fila hasta un hook posterior de esa sesión.
    pub(crate) fn dismiss_external(&mut self, session: &str) {
        (self.cfg.log)(format!("panel: descartar sesión externa {session}"));
        if let Some(d) = &self.panel_driver {
            d.dismiss(session);
        }
    }

    /// Estado de sesión que lleva la cabecera de los paneles `claude` de la pestaña `i`: solo si la pestaña tiene UN panel
    /// `claude` (con varios no se puede saber qué sesión es de cuál: el listado no trae el panel). Es el estado más urgente de
    /// las sesiones vivas del proyecto.
    pub(super) fn pane_state(&self, i: usize) -> Option<(SessionState, u64)> {
        let (tab, tp) = (self.ws.tabs.get(i)?, self.views.get(i)?);
        if tp.panes.values().filter(|p| p.kind.is_agent()).count() != 1 {
            return None;
        }
        let p = self
            .snapshot
            .as_ref()?
            .projects
            .iter()
            .find(|p| p.id == tab.session)?;
        p.state.zip(p.since_ms)
    }

    /// Estado agregado de la pestaña `i` (el más urgente de las sesiones vivas del proyecto) para el glifo de las filas `claude` de
    /// la lista de terminales (story 41): no se casa cada fila con su sesión por `pid` en reposo (R-S63).
    pub(super) fn tab_state(&self, i: usize) -> Option<SessionState> {
        let tab = self.ws.tabs.get(i)?;
        self.snapshot
            .as_ref()?
            .projects
            .iter()
            .find(|p| p.id == tab.session)?
            .state
    }

    /// Datos del panel: una tarjeta por pestaña (con rama y fase de `agf` si su árbol ya existe) y las sesiones externas.
    pub(super) fn panel_data(&self, cx: &App) -> PanelData {
        let mut cards: Vec<CardData> = self
            .ws
            .tabs
            .iter()
            .map(|t| {
                let tree = self.trees.get(&t.session).map(|v| v.read(cx));
                let known = self.proj_info.get(&t.session);
                let branch = match tree {
                    Some(v) => match v.git() {
                        Some(GitState::Repo(i)) => Some(i.branch.clone()),
                        _ => None,
                    },
                    None => known.and_then(|k| k.0.clone()),
                };
                let badge = match (tree, known) {
                    (Some(v), _) => v.agf().map_or(Badge::None, |a| Badge::label(a.label())),
                    (None, Some(k)) => {
                        k.1.as_ref()
                            .map_or(Badge::None, |a| Badge::label(a.label()))
                    }
                    (None, None) => Badge::Unknown,
                };
                CardData {
                    project: t.session.clone(),
                    name: title(t),
                    path: t.origin_or_cwd().to_string(),
                    branch,
                    badge,
                    view: self
                        .snapshot
                        .as_ref()
                        .and_then(|s| s.projects.iter().find(|p| p.id == t.session).cloned()),
                }
            })
            .collect();
        panel_view::order_cards(&mut cards);
        PanelData {
            cards,
            external: self
                .snapshot
                .as_ref()
                .map(|s| s.external.clone())
                .unwrap_or_default(),
            status: self.panel_status.clone(),
            selected: self.panel_sel,
            scroll: self.panel_scroll.clone(),
            checked: self.panel_checked.clone(),
            queues: self.queue_badges(),
            can_install_hooks: self.cfg.helper.is_some(),
        }
    }
}

/// Extrae el nombre de la sesión tmux de un `session_id` sintético `fg:<agente>:<tmux_session>`.
fn fg_session_pane(session_id: &str) -> Option<&str> {
    let rest = session_id.strip_prefix(agm_core::agents::FG_SESSION_PREFIX)?;
    let (_, pane) = rest.split_once(':')?;
    (!pane.is_empty()).then_some(pane)
}

#[cfg(test)]
mod tests {
    use super::fg_session_pane;

    #[test]
    fn extrae_sesion_tmux_de_id_fg() {
        assert_eq!(fg_session_pane("fg:codex:proj-0"), Some("proj-0"));
        assert_eq!(fg_session_pane("fg:opencode:proj-2"), Some("proj-2"));
        assert_eq!(fg_session_pane("fg:gemini:a:b"), Some("a:b"));
        assert_eq!(fg_session_pane("fg:codex:"), None);
        assert_eq!(fg_session_pane("fg:codex"), None);
        assert_eq!(fg_session_pane("abc-123"), None);
    }
}
