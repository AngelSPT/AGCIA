//! Abrir/cerrar carpetas y pestañas, confirmaciones de cierre y «Recuperar terminal».

use super::*;

impl WorkspaceView {
    /// Abre una pestaña por carpeta (ruta Windows o Linux) SIN tocar `wsl.exe` ni el disco en el hilo de UI (story 94,
    /// FR-71): aparece al instante una pestaña «abriendo…»; el sondeo (carpeta + sesiones vivas, una sola llamada a WSL) corre
    /// en segundo plano y [`Self::finish_open`] la resuelve al llegar. Misma carpeta ya abriéndose: se enfoca esa pestaña.
    pub fn open_folder(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let path = path.trim();
        self.set_panel_active(false, cx);
        self.notice = None;
        match self.openings.begin(path) {
            Begin::Existing(gen) => {
                (self.cfg.log)(format!("apertura de {path}: ya en curso (gen {gen})"));
                self.opening_view = Some(gen);
            }
            Begin::Started(gen) => {
                (self.cfg.log)(format!(
                    "apertura de {path}: sondeo en segundo plano (gen {gen})"
                ));
                self.opening_view = Some(gen);
                self.spawn_probe(gen, path, window, cx);
            }
        }
        self.focus_pending = true;
        self.check_remote_project(cx);
        self.check_android_project(cx);
        cx.notify();
    }

    /// Lanza el sondeo de `gen` en el ejecutor de fondo; el resultado se aplica en el hilo de UI. Un segundo temporizador
    /// (`OPEN_MAX`) cubre un sondeo colgado (p. ej. una unidad de red muerta): la pestaña pasa a error, nunca queda «abriendo…».
    fn spawn_probe(&mut self, gen: u64, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let probe = self.cfg.probe.clone();
        let p = path.to_string();
        cx.spawn_in(window, async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { probe(&p) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| this.finish_open(gen, r, window, cx));
        })
        .detach();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(OPEN_MAX).await;
            let _ = this.update(cx, |this, cx| {
                if this
                    .openings
                    .fail(gen, "la apertura tardó demasiado".into())
                {
                    this.opening_files.remove(&gen);
                    (this.cfg.log)(format!("apertura gen {gen}: sin respuesta tras el tope"));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Llegó el resultado del sondeo de `gen`. Un `gen` que ya no está en curso (pestaña cerrada, reintento) se descarta.
    pub(super) fn finish_open(
        &mut self,
        gen: u64,
        res: Result<agm_core::wslprobe::OpenProbe, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(o) = self
            .openings
            .get(gen)
            .filter(|o| o.state == OpenState::Probing)
            .cloned()
        else {
            (self.cfg.log)(format!(
                "apertura gen {gen}: resultado descartado (cerrada o reintentada)"
            ));
            return;
        };
        let files = self.opening_files.remove(&gen).unwrap_or_default();
        let probe = match res {
            Ok(p) if p.dir_ok => p,
            Ok(_) => {
                let e = format!("la carpeta no existe: {}", o.path);
                (self.cfg.log)(format!("apertura de {}: {e}", o.path));
                self.openings.fail(gen, e);
                cx.notify();
                return;
            }
            Err(e) => {
                (self.cfg.log)(format!("apertura de {}: {e}", o.path));
                self.openings.fail(gen, e);
                cx.notify();
                return;
            }
        };
        self.openings.complete(gen);
        // Si el usuario sigue mirando la pestaña «abriendo…», la nueva pestaña toma su sitio; si cambió de pestaña durante la
        // espera, su vista no se le quita (la pestaña nueva queda al final).
        let viewing = self.opening_shown() == Some(gen);
        let keep = (!viewing).then_some(self.ws.active);
        if self.opening_view == Some(gen) {
            self.opening_view = None;
        }
        if files.is_empty() {
            self.finish_open_tab(&o.path, &probe.live, keep, window, cx);
            return;
        }
        if self.gate.blocked() {
            self.cli_open_notice(format!("Cierra el diálogo antes de abrir {}", o.path), cx);
            return;
        }
        let focus_pending = self.focus_pending;
        if files
            .iter()
            .any(|path| self.cli_file_target(path).is_none())
        {
            self.finish_open_tab(&o.path, &probe.live, keep, window, cx);
        }
        for path in files {
            self.open_cli_file(&path, viewing, cx);
        }
        if !viewing {
            self.focus_pending = focus_pending;
        }
    }

    /// Reintentar una apertura fallida.
    pub(super) fn retry_open(&mut self, gen: u64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(o) = self.openings.get(gen).cloned() {
            self.open_folder(&o.path, window, cx);
        }
    }

    /// Cierra una pestaña «abriendo…» o fallida: el resultado que llegue después se descarta.
    pub(super) fn close_opening(&mut self, gen: u64, cx: &mut Context<Self>) {
        self.opening_files.remove(&gen);
        if let Some(o) = self.openings.cancel(gen) {
            (self.cfg.log)(format!("apertura de {} cancelada (gen {gen})", o.path));
        }
        if self.opening_view == Some(gen) {
            self.opening_view = None;
        }
        self.focus_pending = true;
        cx.notify();
    }

    /// Muestra una pestaña «abriendo…» en el área principal.
    pub(super) fn show_opening(&mut self, gen: u64, cx: &mut Context<Self>) {
        if self.openings.get(gen).is_some() {
            self.set_panel_active(false, cx);
            self.opening_view = Some(gen);
            self.focus_pending = true;
            cx.notify();
        }
    }

    /// Crea la pestaña real de `path` con las sesiones vivas ya sondeadas. `keep_active`: índice de la pestaña que debe seguir
    /// activa (la apertura se resolvió mientras el usuario miraba otra).
    fn finish_open_tab(
        &mut self,
        path: &str,
        live: &[LiveSession],
        keep_active: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // sin reutilizar sesiones de paneles de otras pestañas ni nombres con el kill en vuelo (story 19)
        let extra = self.used_sessions();
        let distro = self
            .cfg
            .panel
            .as_ref()
            .map(|p| p.distro.clone())
            .unwrap_or_default();
        // Story 93 (AC3): con la distro real, un UNC de otra distro se rechaza (no abre una ruta equivocada).
        match self
            .ws
            .open_folder_in(&distro, path, panes::SHELL_CMD, live, &extra)
        {
            Ok(i) => {
                if let Some(a) = keep_active {
                    self.ws.active = a;
                }
                (self.cfg.log)(format!(
                    "pestaña abierta: {} cwd={} sesion={} reservadas={:?}",
                    path,
                    self.ws.tabs[i].cwd,
                    self.ws.tabs[i].session,
                    self.cfg.tracker.reserved()
                ));
                if let Some(f) = &self.cfg.folders {
                    f.touch(path); // story 43: solo apertura explícita con éxito (no al restaurar)
                }
                if let Some(tab) = self.reattach_detached(i, &extra) {
                    // S43: pestaña cerrada con Ctrl+Shift+K: vuelve con todos sus paneles y divisiones, reenganchados.
                    let sess = tab.session.clone();
                    let gate = self.gate.clone();
                    let make = &self.cfg.make_term;
                    let tp = TabPanes::restore(&tab, &self.cfg.cmd, |pt| {
                        Self::new_term(make(pt), gate.clone(), window, cx)
                    });
                    self.views.push(tp);
                    self.ws.tabs[i].layout = None;
                    self.refresh_tasks_for_session(&sess, false, false, cx);
                    self.notice = None;
                    self.changed(cx);
                    return;
                }
                let tc = (self.cfg.make_term)(&self.ws.tabs[i]);
                let t = &self.ws.tabs[i];
                let sess = t.session.clone();
                self.views.push(TabPanes::new(
                    Self::new_term(tc, self.gate.clone(), window, cx),
                    &t.session,
                    &t.cmd,
                ));
                self.refresh_tasks_for_session(&sess, false, false, cx);
                self.notice = None;
                self.changed(cx);
            }
            Err(e) => {
                self.notice = Some(e);
                cx.notify();
            }
        }
    }

    /// Favoritas/recientes (story 43): activa la pestaña de esa carpeta si ya está abierta (y la sube a recientes) o la abre.
    pub fn open_or_focus(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(i) = self.ws.find_open(path) {
            if let Some(f) = &self.cfg.folders {
                f.touch(path);
            }
            self.activate(i, cx);
            self.focus_pending = true;
            return;
        }
        // Story 94: si esa carpeta ya se está abriendo, `open_folder` enfoca su pestaña «abriendo…» (sin segundo sondeo).
        self.open_folder(path, window, cx);
    }

    /// Si la pestaña recién abierta (`i`) es de una carpeta cerrada antes con `Ctrl+Shift+K`, la sustituye por la guardada
    /// (sesión y layout) y marca todas sus sesiones como restauradas. Si alguna sesión choca con otra pestaña, no se usa.
    fn reattach_detached(&mut self, i: usize, used: &[String]) -> Option<Tab> {
        let cwd = self.ws.tabs[i].cwd.clone();
        let d = self.ws.take_detached(&cwd)?;
        let mut sess: Vec<String> = d
            .layout
            .iter()
            .flat_map(|l| l.panes.iter().map(|p| p.session.clone()))
            .collect();
        if !sess.contains(&d.session) {
            sess.push(d.session.clone());
        }
        if sess
            .iter()
            .any(|s| !model::valid_session(s) || used.contains(s))
        {
            (self.cfg.log)(format!(
                "pestaña desacoplada de {cwd}: sesiones en conflicto {sess:?}; se abre limpia"
            ));
            return None;
        }
        (self.cfg.log)(format!(
            "pestaña desacoplada de {cwd}: se restaura con sesiones {sess:?}"
        ));
        (self.cfg.mark_restored)(&sess);
        self.ws.tabs[i] = d.clone();
        Some(d)
    }

    /// Selector nativo de carpeta (admite varias a la vez); cada una abre una pestaña. `focus_existing` (menú «Archivo»,
    /// FR-29) enfoca la pestaña de esa carpeta si ya está abierta en vez de duplicarla; `Ctrl+Shift+T` y «+» siguen
    /// abriendo pestaña nueva (homónimas, story 08). Story 44 (S71): `IFileOpenDialog` ya no bloquea el hilo de GPUI;
    /// el `gate` queda cerrado mientras espera y se pide el foco al volver (GPUI desenfoca tras el diálogo, deuda 34).
    pub(super) fn pick_folder(
        &mut self,
        focus_existing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        (self.cfg.log)(format!(
            "selector de carpeta: abierto focus_existing={focus_existing}"
        ));
        let prev = self.focus_kind(window, cx);
        self.pick_gen += 1;
        let gen = self.pick_gen;
        self.pick_guard = Some(self.gate.block());
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some("Abrir carpeta de proyecto".into()),
        });
        // Tope (story 52): si el selector queda oculto o no resuelve, el gate se abre a los 60 s (una sola espera, solo con el selector abierto).
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PICK_GUARD_MAX).await;
            let _ = this.update(cx, |this, cx| {
                if this.pick_gen == gen && this.pick_guard.take().is_some() {
                    (this.cfg.log)("selector de carpeta: sin respuesta tras el tope; se libera la entrada del terminal".into());
                    cx.notify();
                }
            });
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            let res = rx.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.pick_gen == gen {
                    this.pick_guard = None;
                }
                let mut opened = false;
                if let Ok(Ok(Some(paths))) = res {
                    opened = !paths.is_empty();
                    for p in paths {
                        let p = p.to_string_lossy();
                        if focus_existing {
                            this.open_or_focus(&p, window, cx);
                        } else {
                            this.open_folder(&p, window, cx);
                        }
                    }
                }
                (this.cfg.log)("selector de carpeta: cerrado".to_string());
                // GPUI desenfoca tras el diálogo (deuda 34): el foco vuelve a quien lo tenía (o al terminal nuevo) con reintentos.
                let back = if opened { Restore::Terminal } else { prev };
                this.restore = back;
                this.focus_pending = true;
                this.focus_now(back, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Story 52 (FR-37), paso 1 de «Recuperar terminal»: cancela por sus DUEÑOS todo lo que cierra el `InputGate` (ver
    /// `input_gate::RESET_OWNERS`): confirmaciones, menú «Archivo», paleta, selector de carpeta (guard con tope), diálogos y menús del
    /// árbol y diálogos del visor de TODAS las pestañas. Devuelve cuántos guards quedaron sin dueño (fuga) tras cancelar.
    fn recover_overlays(&mut self, cx: &mut Context<Self>) -> u32 {
        self.confirm = None;
        self.diag_close(cx);
        self.file_menu = None;
        self.help_menu = None;
        self.tab_menu = None;
        self.rename = None;
        self.palette = None;
        self.history = None;
        self.git_review = None;
        self.android.cancel();
        self.ask = None;
        self.task_run = None;
        self.send_to = None;
        self.queue_ed = None;
        self.task_run = None;
        self.layout_save = None;
        self.layout_apply = None;
        self.pick_guard = None;
        for t in self.trees.values().cloned().collect::<Vec<_>>() {
            t.update(cx, |t, cx| t.dismiss_modals(cx));
        }
        for v in self.viewers.values().cloned().collect::<Vec<_>>() {
            v.update(cx, |v, cx| {
                v.dismiss_dialog(cx);
            });
        }
        let holders = self.gate.holders();
        let leaked = self.gate.reset();
        debug_assert_eq!(holders, leaked);
        if leaked > 0 {
            (self.cfg.log)(format!("recuperar terminal: FUGA de gate: {leaked} guard(s) sin dueño vivo (epoch {}); entrada liberada por la fuerza", self.gate.epoch()));
        }
        leaked
    }

    /// «Recuperar terminal» (menú «Archivo», paleta `>`, `Ctrl+Shift+R`, banda de modo copia): paso 1 en el hilo de UI (overlays,
    /// gate, estado local del terminal, foco) y paso 2 en un hilo de fondo (modo copia de tmux y reenganche del cliente a la
    /// MISMA sesión; ver `TermView::recover`). `target`: el panel de la banda; `None` = el panel con el foco de la pestaña activa.
    pub(crate) fn recover_terminal(
        &mut self,
        target: Option<agm_core::layout::PaneId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let leaked = self.recover_overlays(cx);
        (self.cfg.log)(format!(
            "recuperar terminal: overlays cancelados (fugas: {leaked})"
        ));
        self.restore = Restore::Terminal;
        let view = self.views.get(self.ws.active).and_then(|tp| match target {
            Some(id) => tp.panes.get(&id),
            None => tp.focused(),
        });
        if let Some(p) = view.map(|p| p.view.clone()) {
            p.update(cx, |v, cx| v.recover(window, cx));
        } else {
            self.focus_pending = true;
        }
        cx.notify();
    }

    /// `Ctrl+Shift+W`: igual que el `×` de la pestaña activa.
    pub(super) fn close_active(&mut self, cx: &mut Context<Self>) {
        if let Some(g) = self.opening_shown() {
            self.close_opening(g, cx);
            return;
        }
        self.request_close(self.ws.active, cx);
    }

    /// Pide cerrar la pestaña `i` (`×`, `Ctrl+Shift+W`; S42): si algún panel tiene en primer plano un proceso distinto
    /// del shell (p. ej. `claude`) abre el diálogo de confirmación; si todos están en el shell, cierra sin preguntar. La
    /// consulta a tmux (`wsl.exe`) corre en un hilo de fondo. Con «No volver a preguntar» activado cierra directamente.
    pub(super) fn request_close(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(session) = self.ws.tabs.get(i).map(|t| t.session.clone()) else {
            return;
        };
        if self.confirm.is_some() || self.checking {
            return;
        }
        if !self.guard_viewer(CloseTarget::Tab(session), cx) {
            self.check_close(i, Vec::new(), cx);
        }
    }

    /// Los descartes se conservan en memoria hasta terminar la confirmación de procesos y colas.
    pub(super) fn check_close(
        &mut self,
        i: usize,
        discarded: Vec<PendingFile>,
        cx: &mut Context<Self>,
    ) {
        if self.confirm.is_some() || self.checking {
            return;
        }
        let session = self.ws.tabs[i].session.clone();
        if self.ws.skip_close_confirm {
            let (q_sids, q_items) = self.affected_queues_for_tab(i);
            if q_items == 0 {
                self.close_at(i, cx);
                return;
            }
            let project = title(&self.ws.tabs[i]);
            let sessions = self.views.get(i).map_or(1, |tp| tp.sessions().len().max(1));
            self.confirm = Some(CloseConfirm {
                discarded,
                session,
                project,
                sessions,
                procs: Vec::new(),
                agent_active: false,
                unknown: false,
                dont_ask: false,
                pane: None,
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
        let key = session.clone();
        let mut sessions = self
            .views
            .get(i)
            .map(|tp| tp.sessions())
            .unwrap_or_default();
        if !sessions.contains(&key) {
            sessions.push(key.clone());
        }
        let agents: Vec<(String, PaneKind)> = self
            .views
            .get(i)
            .map(|tp| {
                tp.panes
                    .values()
                    .filter(|p| p.kind.is_agent())
                    .map(|p| (p.session.clone(), p.kind))
                    .collect()
            })
            .unwrap_or_default();
        let fg = self.cfg.fg.clone();
        let list = sessions.clone();
        self.checking = true;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { fg(&list) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.finish_close_check(key, sessions.len(), agents, res, discarded, cx)
            });
        })
        .detach();
    }

    /// Resultado de la consulta de procesos: cierra, o abre el diálogo si hay algo en primer plano (o no se pudo saber).
    fn finish_close_check(
        &mut self,
        key: String,
        n: usize,
        agents: Vec<(String, PaneKind)>,
        res: Result<Vec<PaneProc>, String>,
        discarded: Vec<PendingFile>,
        cx: &mut Context<Self>,
    ) {
        self.checking = false;
        let Some(i) = self.ws.tabs.iter().position(|t| t.session == key) else {
            return;
        };
        if !self.editors_unchanged(&CloseTarget::Tab(key.clone()), &discarded, cx) {
            return;
        }
        let kind_of = |sess: &str| agents.iter().find(|(s, _)| s == sess).map(|(_, k)| *k);
        let (procs, unknown, agent_active) = match &res {
            Ok(v) => {
                let busy: Vec<&PaneProc> = v
                    .iter()
                    .filter(|p| !sessions::is_shell(&p.command))
                    .collect();
                let names = busy
                    .iter()
                    .map(|p| match kind_of(&p.session) {
                        Some(k) => pane_proc_name(k, &p.command),
                        None => p.command.clone(),
                    })
                    .collect::<Vec<_>>();
                let agent_active = busy
                    .iter()
                    .any(|p| kind_of(&p.session).is_some_and(PaneKind::is_agent));
                (names, false, agent_active)
            }
            Err(_) => (Vec::new(), true, false),
        };
        let (q_sids, q_items) = self.affected_queues_for_tab(i);
        if procs.is_empty() && !unknown && q_items == 0 {
            (self.cfg.log)(format!(
                "cerrar pestaña {key}: todos los paneles en el shell; sin confirmación"
            ));
            self.close_at(i, cx);
            return;
        }
        (self.cfg.log)(format!("cerrar pestaña {key}: confirmación (en primer plano: {procs:?}, no comprobado: {unknown}, cola: {q_items})"));
        let ask_dont_ask = !procs.is_empty() || unknown;
        let project = title(&self.ws.tabs[i]);
        self.confirm = Some(CloseConfirm {
            discarded,
            session: key,
            project,
            sessions: n,
            procs,
            agent_active,
            unknown,
            dont_ask: false,
            pane: None,
            focus: 0,
            ask_dont_ask,
            queue_sessions: q_sids,
            queue_items: q_items,
            keep_queue: false,
            _guard: self.gate.block(),
        });
        cx.notify();
    }

    /// «Cerrar y terminar»: guarda «No volver a preguntar» si está marcada, aplica la decisión de cola (AC4) y cierra.
    pub(super) fn confirm_close(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.confirm.take() else { return };
        let Some(i) = self.ws.tabs.iter().position(|t| t.session == c.session) else {
            return;
        };
        let pane = c
            .pane
            .filter(|_| self.views.get(i).is_some_and(|tp| tp.layout.len() > 1));
        if pane.is_none()
            && !self.editors_unchanged(&CloseTarget::Tab(c.session.clone()), &c.discarded, cx)
        {
            return;
        }
        if let Err(why) = self.apply_close_queues(&c.queue_sessions, c.keep_queue) {
            self.notice = Some(format!("Cierre cancelado · {why}"));
            self.focus_pending = true;
            cx.notify();
            return;
        }
        if c.dont_ask {
            self.ws.skip_close_confirm = true;
            self.save_now();
        }
        match pane {
            Some((id, _)) => self.close_pane_at(i, id, cx),
            None => self.close_at(i, cx),
        }
        self.focus_pending = true;
        cx.notify();
    }

    pub(super) fn cancel_close(&mut self, cx: &mut Context<Self>) {
        if self.confirm.take().is_some() {
            (self.cfg.log)("cerrar: cancelado".to_string());
            self.focus_pending = true;
            cx.notify();
        }
    }

    /// Teclas con el diálogo abierto: Esc cancela; Tab/flechas mueven el foco; Enter/Espacio activan el control enfocado.
    pub(super) fn confirm_key(&mut self, key: &str, shift: bool, cx: &mut Context<Self>) {
        let Some(c) = self.confirm.as_mut() else {
            return;
        };
        let mut stops = vec![0usize];
        if c.ask_dont_ask {
            stops.push(1);
        }
        if !c.queue_sessions.is_empty() {
            stops.push(2);
        }
        stops.push(3);
        match key {
            "escape" => self.cancel_close(cx),
            "tab" | "left" | "right" => {
                let back = (key == "tab" && shift) || key == "left";
                let pos = stops.iter().position(|&x| x == c.focus).unwrap_or(0);
                let next = if back {
                    (pos + stops.len() - 1) % stops.len()
                } else {
                    (pos + 1) % stops.len()
                };
                c.focus = stops[next];
                cx.notify();
            }
            "enter" | "space" => match c.focus {
                0 if key == "enter" => self.cancel_close(cx),
                1 if c.ask_dont_ask => {
                    c.dont_ask = !c.dont_ask;
                    cx.notify();
                }
                2 if !c.queue_sessions.is_empty() => {
                    c.keep_queue = !c.keep_queue;
                    cx.notify();
                }
                3 if key == "enter" => self.confirm_close(cx),
                _ => {}
            },
            _ => {}
        }
    }

    /// `Ctrl+Shift+K` (S43): cierra la pestaña SIN terminar sus sesiones y sin confirmación. Al soltar las vistas se cierran
    /// las ConPTY (clientes de tmux); las sesiones siguen vivas y se reenganchan al reabrir la carpeta (como al cerrar la ventana).
    pub(super) fn detach_at(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(mut t) = self.ws.close(i) else {
            return;
        };
        let tp = self.views.remove(i);
        let sessions = tp.sessions();
        t.layout = Some(tp.export());
        self.ws.remember_detached(&t); // layout completo: se restaura al reabrir la carpeta
        drop(tp);
        (self.cfg.log)(format!(
            "pestaña cerrada sin terminar sesiones: sesion={} paneles={} siguen vivas={sessions:?}",
            t.session,
            sessions.len()
        ));
        self.changed(cx);
    }

    /// Cierra la pestaña `i` y mata las sesiones tmux de TODOS sus paneles (FR-25 b). Los nombres quedan reservados
    /// (conjunto "en vuelo") hasta que cada `kill-session` confirme; los `wsl.exe` corren en hilos de fondo. Cerrar la
    /// VENTANA no pasa por aquí: no mata nada.
    pub(super) fn close_at(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(t) = self.ws.close(i) else { return };
        let tp = self.views.remove(i); // al soltar las vistas se cierran las ConPTY
        let mut sessions = tp.sessions();
        drop(tp);
        if !sessions.contains(&t.session) {
            sessions.push(t.session.clone());
        }
        (self.cfg.log)(format!(
            "pestaña cerrada: sesion={} paneles={} kill={sessions:?}",
            t.session,
            sessions.len()
        ));
        let c = sessions::close_sessions(&self.cfg.tracker, sessions, self.cfg.kill.clone());
        for r in c.rejected {
            (self.cfg.log)(format!(
                "kill-session: nombre no válido {r:?}; no se mata nada con él"
            ));
        }
        self.changed(cx);
    }

    pub(super) fn move_tab(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if from >= self.views.len() || to >= self.views.len() || from == to {
            return;
        }
        self.ws.move_tab(from, to);
        let e = self.views.remove(from);
        self.views.insert(to, e);
        self.changed(cx);
    }

    pub(super) fn activate(&mut self, i: usize, cx: &mut Context<Self>) {
        if i < self.views.len() {
            self.set_panel_active(false, cx);
            self.ws.activate(i);
            self.changed(cx);
        }
    }

    /// Muestra la pestaña fija «Panel» (S43).
    pub(super) fn show_panel(&mut self, cx: &mut Context<Self>) {
        self.set_panel_active(true, cx);
        self.panel_sel = None;
        self.focus_pending = true;
        cx.notify();
    }

    /// Ctrl+PgUp/PgDn y Ctrl+(Shift+)Tab: la pestaña «Panel» es la primera de la rueda.
    pub(super) fn cycle_tab(&mut self, back: bool, cx: &mut Context<Self>) {
        let n = self.ws.tabs.len();
        let pos = if self.panel_active {
            0
        } else {
            self.ws.active + 1
        }; // 0 = Panel
        let next = if back {
            (pos + n) % (n + 1)
        } else {
            (pos + 1) % (n + 1)
        };
        if next == 0 {
            self.show_panel(cx);
        } else {
            self.activate(next - 1, cx);
        }
    }

    /// Teclado del panel: Arriba/Abajo mueven la selección, Intro va a la sesión seleccionada.
    pub(super) fn panel_key(&mut self, key: &str, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.monitor.is_some() {
            use monitor::KeyAction;
            match monitor::key_action(key, self.monitor_terminal_focused(window, cx)) {
                KeyAction::Terminal => return false,
                KeyAction::Back => self.close_monitor(cx),
                KeyAction::Ignore => {}
            }
            return true;
        }
        if key == "m" {
            self.open_monitor(cx);
            return true;
        }
        let d = self.panel_data(cx);
        let t = panel_view::targets(&d.cards);
        if t.is_empty() {
            return false;
        }
        match key {
            "down" => self.panel_sel = Some(self.panel_sel.map_or(0, |i| (i + 1).min(t.len() - 1))),
            "up" => {
                self.panel_sel = Some(self.panel_sel.map_or(t.len() - 1, |i| i.saturating_sub(1)))
            }
            "enter" => match self.panel_sel.and_then(|i| t.get(i)) {
                Some((p, s)) => {
                    let (p, s) = (p.clone(), s.clone());
                    self.focus_session(&p, s.as_deref(), cx);
                    return true;
                }
                None => return false,
            },
            "space" => return self.panel_toggle_selected_check(cx),
            _ => return false,
        }
        cx.notify();
        true
    }
}

pub(super) fn pane_proc_name(kind: PaneKind, fallback: &str) -> String {
    match kind {
        PaneKind::Claude => "claude".to_string(),
        PaneKind::Antigravity => "agy".to_string(),
        PaneKind::Codex => "codex".to_string(),
        PaneKind::OpenCode => "opencode".to_string(),
        PaneKind::Bash => fallback.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::pane_proc_name;
    use agm_core::layout::PaneKind;

    #[test]
    fn nombre_por_tipo_de_panel() {
        assert_eq!(pane_proc_name(PaneKind::Claude, "x"), "claude");
        assert_eq!(pane_proc_name(PaneKind::Antigravity, "x"), "agy");
        assert_eq!(pane_proc_name(PaneKind::Codex, "x"), "codex");
        assert_eq!(pane_proc_name(PaneKind::OpenCode, "x"), "opencode");
        assert_eq!(pane_proc_name(PaneKind::Bash, "vim"), "vim");
    }
}
