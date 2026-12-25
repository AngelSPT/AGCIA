//! Enlaces de terminal, abrir archivos y paleta de archivos.

use super::*;

impl WorkspaceView {
    /// Story 80 (FR-65/67/69, §13.5): abre lo que resolvió un enlace de la terminal. Archivo => `open_at`; carpeta => la
    /// despliega y selecciona en el árbol (sin `OpenFile` ni cambiar el visor); URL => navegador de Windows.
    pub fn open_target(&mut self, t: Target, cx: &mut Context<Self>) {
        match t {
            Target::File {
                root,
                full,
                line,
                col,
            } => self.open_at(root, full, line.map(|l| (l, col.unwrap_or(1))), cx),
            Target::Dir { root, full } => self.reveal_dir(&root, &full, cx),
            Target::Url(u) => {
                // Solo verificación: `AGM_TEST_URL_LOG=1` anota la llamada y NO abre el navegador.
                #[cfg(feature = "test-hooks")]
                if std::env::var("AGM_TEST_URL_LOG").is_ok_and(|v| v == "1") {
                    (self.cfg.log)(format!(
                        "enlace: open_url({u:?}) interceptada (AGM_TEST_URL_LOG), no se abre"
                    ));
                    return;
                }
                if let Err(e) = agm_core::shellopen::open_url(&u) {
                    (self.cfg.log)(format!("enlace: no se pudo abrir la URL: {e}"));
                    self.notice = Some(format!("No se puede abrir el enlace: {e}"));
                    cx.notify();
                }
            }
        }
    }

    /// Raíz de la pestaña activa.
    pub(super) fn active_root(&self) -> Option<Root> {
        let tc = self.cfg.tree.as_ref()?;
        (tc.root_for)(self.ws.tabs.get(self.ws.active)?)
    }

    /// Carpeta de un enlace: si cuelga de la raíz del proyecto, `TreeView::reveal` + árbol visible + foco (como
    /// `CodeEvent::Reveal`); fuera, aviso informativo (S187). No emite `OpenFile` ni toca el visor.
    fn reveal_dir(&mut self, root: &Root, full: &str, cx: &mut Context<Self>) {
        let tab = self.active_root();
        let session = self
            .ws
            .tabs
            .get(self.ws.active)
            .map(|t| t.session.clone())
            .unwrap_or_default();
        let tree = (tab.as_ref() == Some(root))
            .then(|| self.trees.get(&session).cloned())
            .flatten();
        let shown = tree.is_some_and(|tree| tree.update(cx, |t, cx| t.reveal(full, cx)));
        if shown {
            self.notice = None;
            if !self.tree_visible {
                self.toggle_tree(cx);
            }
            self.restore = Restore::Tree;
            self.focus_pending = true;
            self.focus_now(Restore::Tree, cx);
        } else {
            self.notice = Some(format!("La carpeta está fuera del proyecto: {full}"));
        }
        cx.notify();
    }

    /// Story 80 (FR-67, S200): abre `full` (en el sistema de `root`) y lleva el cursor a `goto` (línea, columna; 1-based;
    /// sin posición, la línea 1). Si el visor ya muestra ese archivo, solo mueve el cursor y da el foco (el búfer sin
    /// guardar se conserva, sin duplicar). Dentro del proyecto igual que abrir desde el árbol; fuera, se lee desde su
    /// propia raíz, sin tocar el árbol ni el archivo persistido de la pestaña.
    pub fn open_at(
        &mut self,
        root: Root,
        full: String,
        goto: Option<(u32, u32)>,
        cx: &mut Context<Self>,
    ) {
        self.open_at_marked(root, full, goto, 0, cx)
    }

    /// Como `open_at`, y con `mark > 0` deja seleccionados esos caracteres desde `goto` (resultado de búsqueda, FR-96).
    pub fn open_at_marked(
        &mut self,
        root: Root,
        full: String,
        goto: Option<(u32, u32)>,
        mark: u32,
        cx: &mut Context<Self>,
    ) {
        let a = self.ws.active;
        let Some(session) = self.ws.tabs.get(a).map(|t| t.session.clone()) else {
            return;
        };
        let inside = self.active_root().as_ref() == Some(&root);
        let (l, c) = goto.unwrap_or((1, 1));
        let had_viewer = self.viewers.contains_key(&session);
        if let Some(v) = self.viewers.get(&session).cloned() {
            v.update(cx, |v, _| v.mark_next_goto(mark));
            if v.read(cx).shows(&root, &full) {
                self.notice = None;
                v.update(cx, |v, cx| v.jump_to(l, c, cx));
                self.focus_viewer(cx);
                cx.notify();
                return;
            }
        }
        self.notice = None;
        if inside && !self.viewers.contains_key(&session) {
            self.ws.tabs[a].file = Some(full.clone());
        }
        self.make_viewer_in(
            full,
            true,
            Some((if inside { None } else { Some(root) }, Some((l, c)))),
            cx,
        );
        if !had_viewer {
            if let Some(v) = self.viewers.get(&session).cloned() {
                v.update(cx, |v, _| v.mark_next_goto(mark));
            }
        }
        self.focus_viewer(cx);
        if inside {
            self.sync_files(&session, cx);
        }
        cx.notify();
    }

    pub(super) fn close_file(&mut self, cx: &mut Context<Self>) {
        let a = self.ws.active;
        let Some(t) = self.ws.tabs.get_mut(a) else {
            return;
        };
        t.file = None;
        t.files = None;
        let s = t.session.clone();
        self.viewers.remove(&s);
        self.viewer_maximized.remove(&s);
        self.focus_pending = true;
        self.save_now();
        cx.notify();
    }

    /// Restaura el archivo abierto de la pestaña activa (al arrancar o al activarla).
    pub(super) fn ensure_viewer(&mut self, cx: &mut Context<Self>) {
        self.ensure_viewer_at(self.ws.active, cx);
    }

    pub(super) fn ensure_viewer_at(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(tab) = self.ws.tabs.get(index) else {
            return;
        };
        let Some(f) = tab.file.clone().filter(|f| !f.is_empty()) else {
            return;
        };
        if !self.viewers.contains_key(&tab.session) {
            // Story 136: se restauran también las ranuras guardadas (la activa es `f`; las demás se leen al activarse)
            let (session, files) = (tab.session.clone(), tab.files.clone());
            self.make_viewer_at(index, f, false, None, cx);
            if let (Some(fs), Some(v)) = (files, self.viewers.get(&session).cloned()) {
                v.update(cx, |v, _| v.restore_files(&fs));
            }
        }
    }

    /// Contexto de los comandos de la paleta (story 108, R88): decide cuáles están habilitados, al abrir y al ejecutar.
    pub(super) fn cmd_ctx(&self) -> file_menu::CmdCtx {
        let t = self.ws.tabs.get(self.ws.active);
        file_menu::CmdCtx {
            has_project: !self.special() && t.is_some(),
            has_tree: t.is_some_and(|t| self.trees.contains_key(&t.session))
                && self.cfg.tree.is_some(),
            has_viewer: t.is_some_and(|t| self.viewers.contains_key(&t.session)),
            tabs: self.ws.tabs.len(),
            panes: self
                .views
                .get(self.ws.active)
                .map_or(0, |tp| tp.layout.len()),
            pinned: t.is_some_and(|t| {
                self.cfg
                    .folders
                    .as_ref()
                    .is_some_and(|f| f.snapshot().is_favorite(t.origin_or_cwd()))
            }),
            has_helper: self.cfg.helper.is_some(),
            has_recents: self
                .cfg
                .folders
                .as_ref()
                .is_some_and(|f| !f.snapshot().recents.is_empty()),
            dnd: crate::settings_view::dnd(),
        }
    }

    /// Abre la paleta de la pestaña activa. El foco pasa al terminal (si estaba en el árbol/visor): es el que tiene el
    /// `EntityInputHandler` registrado y desvía a la paleta el texto WM_CHAR/IME mientras el gate esté cerrado.
    /// `commands = true`: «paleta de comandos» (`Ctrl+Shift+P`, sin `>`); `false`: archivos (`Ctrl+P`, `>` para comandos).
    pub(super) fn open_palette_mode(
        &mut self,
        commands: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.palette.is_some() {
            return;
        }
        let t = self.ws.tabs.get(self.ws.active);
        let tree = t.and_then(|t| self.trees.get(&t.session));
        // Sin árbol (sin proyecto o sin modelo de árbol) solo abre la paleta de comandos, con la lista de archivos vacía.
        if tree.is_none() && !commands {
            return;
        }
        self.prev_focus = self.focus_kind(window, cx);

        let files = tree.map(|t| t.read(cx).files()).unwrap_or_default();
        let session = t.map(|t| t.session.clone()).unwrap_or_default();
        let log = self.cfg.log.clone();
        (log)(format!("paleta: abierta ({} rutas)", files.len()));
        let view = cx.new(|cx| PaletteView::new(files, log, cx));
        // Story 44: fuente `Commands` (prefijo `>`) según el estado de la pestaña activa.
        let ctx = self.cmd_ctx();
        let has_viewer = ctx.has_viewer;
        let mut cmds = file_menu::commands(&ctx);
        // Story 156: «plantilla: …» (globales y del proyecto activo)
        cmds.extend(file_menu::prompt_commands(&self.prompt_names(), &ctx));
        // Story 162: «tarea: …» (tareas del proyecto activo) + refresco con comprobación de mtime
        cmds.extend(file_menu::task_commands(&self.active_tasks(), &ctx));
        // Story 163: «Aplicar plantilla de layout: …» (globales y del proyecto activo)
        cmds.extend(file_menu::layout_commands(&self.layout_names(), &ctx));
        view.update(cx, |v, _| {
            v.set_commands(cmds);
            v.set_command_base(commands);
            v.set_has_viewer(has_viewer);
        });
        self.refresh_tasks_for_active(false, true, cx);
        let weak = view.downgrade();
        let sink: ModalSink = std::rc::Rc::new(move |t: ModalText<'_>, cx: &mut App| {
            let _ = weak.update(cx, |p, cx| match t {
                ModalText::Commit(s) => p.commit(s, cx),
                ModalText::Preedit(s) => p.preedit(s, cx),
            });
        });
        let _guard = self.gate.block_with(sink);
        let _sub = cx.subscribe_in(&view, window, |this, _v, ev: &PaletteEvent, window, cx| {
            let session = this.palette.as_ref().map(|p| p.session.clone());
            (this.cfg.log)(match ev {
                PaletteEvent::Close => "paleta: cerrada".to_string(),
                PaletteEvent::Pick(r) => format!("paleta: elegida {r}"),
                PaletteEvent::Command(c) => format!("paleta: comando {c:?}"),
                PaletteEvent::Line(n) => format!("paleta: ir a la línea {n}"),
            });
            this.palette = None; // soltar la paleta suelta su ModalGuard: el terminal vuelve a recibir texto
            this.restore = this.prev_focus;
            this.focus_pending = true;
            // Estos comandos gestionan el foco al abrir el panel o comprobar el destino.
            if !matches!(ev, PaletteEvent::Command(Cmd::NextAttention | Cmd::Remote)) {
                this.focus_now(this.prev_focus, cx);
            }
            if let PaletteEvent::Command(c) = ev {
                this.run_command(*c, window, cx);
            }
            if let (PaletteEvent::Line(n), Some(s)) = (ev, session.as_ref()) {
                if let Some(v) = this.viewers.get(s).cloned() {
                    v.update(cx, |v, cx| v.jump_to(*n, 1, cx));
                    this.restore = Restore::Viewer;
                    this.focus_now(Restore::Viewer, cx);
                }
            }
            if let (PaletteEvent::Pick(rel), Some(s)) = (ev, session) {
                if let Some(tree) = this.trees.get(&s).cloned() {
                    tree.update(cx, |t, cx| t.open_path(rel, cx));
                    this.restore = Restore::Viewer;
                }
            }
            cx.notify();
        });
        self.palette = Some(PaletteSlot {
            view,
            session,
            _guard,
            _sub,
        });
        self.focus_pending = true;
        cx.notify();
    }

    /// Pide el foco de teclado para el árbol o el visor de la pestaña activa en cuanto acaben los efectos pendientes
    /// (con entrada real, el `focus()` hecho solo durante el render no dejaba el teclado en el visor). El terminal sigue
    /// el camino de `focus_pending`.
    pub(super) fn focus_now(&mut self, who: Restore, cx: &mut Context<Self>) {
        let Some(s) = self.ws.tabs.get(self.ws.active).map(|t| t.session.clone()) else {
            return;
        };
        let h = match who {
            Restore::Tree => self.trees.get(&s).map(|v| v.read(cx).focus_handle()),
            Restore::Viewer => self.viewers.get(&s).map(|v| v.read(cx).focus_handle()),
            Restore::Terminal if !self.special() => self
                .views
                .get(self.ws.active)
                .and_then(|tp| tp.focused())
                .map(|p| p.view.read(cx).focus_handle()),
            Restore::Terminal => None,
        };
        let (Some(h), Some(w)) = (h, cx.windows().into_iter().next()) else {
            return;
        };
        let log = self.cfg.log.clone();
        let generation = self.focus_gen;
        cx.spawn(async move |this, cx| {
            // varios intentos: algo desenfoca la ventana justo tras mostrarse/ocultarse el diálogo
            for ms in [10u64, 60, 200] {
                cx.background_executor().timer(std::time::Duration::from_millis(ms)).await;
                if !this.read_with(cx, |this, _| this.focus_gen == generation).unwrap_or(false) {
                    return;
                }
                let h = h.clone();
                let log = log.clone();
                // Story 36 (telemetría): solo se anota cuando el intento realmente tuvo que enfocar. Medido (focusreal, 5 casos):
                // el de 10 ms enfoca siempre (visor desenfocado con la ventana activa) y los de 60/200 ms ya no hacían nada; sin
                // `focus_now` el teclado real se pierde (gate34 focusreal: 2 de 2 FALLOS). El desenfoque ocurre tras el render de
                // restauración (`focus_pending`), con la ventana activa y otro elemento enfocado; causa no hallada en el lado app.
                let _ = cx.update(|cx| {
                    w.update(cx, |_, window, cx| {
                        if !h.is_focused(window) {
                            log(format!("foco-ahora: tras esperar {ms} ms el destino no tenía el foco (ventana_activa={}); se reenfoca", window.is_window_active()));
                        }
                        h.focus(window, cx)
                    })
                });
            }
        })
        .detach();
    }

    /// Cierra la paleta por un clic fuera de su caja (D1): el clic sigue su curso y el foco lo decide él.
    pub(super) fn dismiss_palette(&mut self, cx: &mut Context<Self>) {
        if self.palette.take().is_some() {
            (self.cfg.log)("paleta: cerrada".to_string());
            cx.notify();
        }
    }

    /// ¿Algún terminal de la pestaña activa tiene el foco? (Ctrl+P solo abre la paleta si NO lo tiene.)
    pub(super) fn terminal_focused(&self, window: &Window, cx: &App) -> bool {
        if self.monitor.is_some() {
            return self.monitor_terminal_focused(window, cx);
        }
        self.views.get(self.ws.active).is_some_and(|tp| {
            tp.panes
                .values()
                .any(|p| p.view.read(cx).focus_handle().is_focused(window))
        })
    }

    pub(super) fn changed(&mut self, cx: &mut Context<Self>) {
        self.check_remote_project(cx);
        self.check_git_project();
        self.check_android_project(cx);
        self.android.retain_jobs(&self.ws.tabs);
        // La paleta es de una pestaña: si esa pestaña ya no es la activa (cerrada, otra activada), la paleta se descarta
        // y con ella su ModalGuard (otro camino de cierre distinto de Esc/Enter).
        if self.palette.as_ref().is_some_and(|p| {
            self.ws.tabs.get(self.ws.active).map(|t| &t.session) != Some(&p.session)
        }) {
            self.palette = None;
        }
        if self.history.as_ref().is_some_and(|h| {
            self.ws.tabs.get(self.ws.active).map(|t| &t.session) != Some(&h.session)
        }) {
            self.history = None;
        }
        if self.task_run.as_ref().is_some_and(|tr| {
            self.ws.tabs.get(self.ws.active).map(|t| &t.session) != Some(&tr.session)
        }) {
            self.task_run = None;
        }
        if self.layout_save.as_ref().is_some_and(|ls| {
            self.ws.tabs.get(self.ws.active).map(|t| &t.session) != Some(&ls.session)
        }) {
            self.layout_save = None;
        }
        if self.layout_apply.as_ref().is_some_and(|la| {
            self.ws.tabs.get(self.ws.active).map(|t| &t.session) != Some(&la.session)
        }) {
            self.layout_apply = None;
        }
        // Story 56: el maximizado sigue al foco y desaparece con < 2 paneles (cerrar/crear con uno maximizado).
        for tp in &mut self.views {
            tp.sync_zoom();
        }
        self.save_now();
        self.ensure_started(cx);
        self.sync_projects();
        // El cierre de una vista no genera otra salida de terminal. También puede cambiar la clave de la pestaña.
        if !self.codex_approvals.is_empty() {
            self.sync_codex_approvals(cx);
        }
        if !self.codex_done.is_empty() {
            let before = self.codex_done.len();
            self.sync_codex_done(None, cx);
            if self.codex_done.len() < before {
                // Al retirar la vista hay que retirar también su fila de proceso.
                self.refresh_panel_fg(cx);
            }
        }
        self.focus_pending = true;
        cx.notify();
    }
}
