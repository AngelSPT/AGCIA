//! `ensure_started`, árbol de archivos, visores/editor y terminal nuevo.

use super::*;

impl WorkspaceView {
    /// Story 95 (FR-74 b): los paneles de la pestaña activa arrancan ya; los de las demás pasan por `StartQueue` (pool de
    /// otras pestañas «arrancando»). Se llama al restaurar, al cambiar de pestaña, al crear/reiniciar paneles, cuando un
    /// panel emite su primer contenido y cuando vence el plazo de 3 s del pool (único temporizador, solo con cola).
    pub(super) fn ensure_started(&mut self, cx: &mut Context<Self>) {
        use start_queue::PaneKey;
        if !self.live {
            return;
        }
        let tab_key = |this: &Self, i: usize| -> String {
            this.ws
                .tabs
                .get(i)
                .map(|t| t.session.clone())
                .unwrap_or_default()
        };
        let active = tab_key(self, self.ws.active);
        // Orden de preferencia: activa y luego las demás en el orden de las pestañas.
        let order: Vec<usize> = std::iter::once(self.ws.active)
            .chain((0..self.views.len()).filter(|i| *i != self.ws.active))
            .collect();
        let mut pending: Vec<PaneKey> = Vec::new();
        let mut alive: HashSet<(String, u32)> = HashSet::new();
        for &i in &order {
            let Some(tp) = self.views.get(i) else {
                continue;
            };
            let tab = tab_key(self, i);
            let mut ids = tp.layout.panes();
            ids.sort_unstable();
            for id in ids {
                alive.insert((tab.clone(), id));
                if tp.panes.get(&id).is_some_and(|p| !p.started) {
                    pending.push(PaneKey::new(&tab, id));
                }
            }
        }
        let now = std::time::Instant::now();
        let go = self.start_q.pump(
            &active,
            &pending,
            |k| alive.contains(&(k.tab.clone(), k.pane)),
            now,
        );
        for k in go {
            let Some(i) = (0..self.views.len()).find(|i| tab_key(self, *i) == k.tab) else {
                continue;
            };
            if let Some(p) = self.views[i].panes.get_mut(&k.pane).filter(|p| !p.started) {
                (self.cfg.log)(format!(
                    "arranque escalonado: panel {}#{} arranca (activa={}, en cola={})",
                    k.tab,
                    k.pane,
                    k.tab == active,
                    pending.len()
                ));
                p.started = true;
                p.view.update(cx, |t, cx| t.start(cx));
            }
        }
        self.arm_start_timer(!pending.is_empty(), now, cx);
    }

    /// Un panel emitió su primer contenido o falló su apertura: libera su plaza y avanza la cola (por evento).
    pub(super) fn pane_start_done(&mut self, view: gpui::EntityId, cx: &mut Context<Self>) {
        for (i, tp) in self.views.iter().enumerate() {
            let Some(id) = tp
                .panes
                .iter()
                .find(|(_, p)| p.view.entity_id() == view)
                .map(|(id, _)| *id)
            else {
                continue;
            };
            let tab = self
                .ws
                .tabs
                .get(i)
                .map(|t| t.session.clone())
                .unwrap_or_default();
            (self.cfg.log)(format!(
                "arranque escalonado: panel {tab}#{id} listo (primer contenido o fallo)"
            ));
            self.start_q.done(&start_queue::PaneKey::new(&tab, id));
            break;
        }
        if let Some(task) = self.pending_tasks.remove(&view) {
            let pane_view = self.views.iter().find_map(|tp| {
                tp.panes
                    .values()
                    .find(|p| p.view.entity_id() == view)
                    .map(|p| p.view.clone())
            });
            if let Some(pv) = pane_view {
                let ok = pv.update(cx, |v, cx| v.run_task(&task, cx));
                if !ok {
                    self.notice =
                        Some("No hay sesión viva en el panel nuevo: no se ejecutó la tarea".into());
                }
            }
        }
        self.ensure_started(cx);
        // El Panel puede conocer la conversación antes de que se abra la PTY.
        self.capture_conversations(cx);
    }

    /// Arma UN temporizador hasta el plazo más próximo del pool, solo si quedan paneles en cola (en reposo no hay ninguno).
    fn arm_start_timer(&mut self, queued: bool, now: std::time::Instant, cx: &mut Context<Self>) {
        let Some(dl) = self.start_q.next_deadline().filter(|_| queued) else {
            self.start_timer = None;
            return;
        };
        if self.start_timer.is_some_and(|t| t <= dl && t > now) {
            return; // ya hay uno que vence antes
        }
        self.start_timer = Some(dl);
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(dl.saturating_duration_since(std::time::Instant::now()))
                .await;
            let _ = this.update(cx, |v, cx| {
                v.start_timer = None;
                v.ensure_started(cx);
            });
        })
        .detach();
    }

    /// Crea (una vez) el árbol de la pestaña activa y poda los de pestañas cerradas.
    pub(super) fn ensure_tree(&mut self, cx: &mut Context<Self>) {
        // Nada antes del primer frame (architecture §5): el árbol se crea desde `go_live`.
        if self.cfg.tree.is_none() || !self.live {
            return;
        }
        let sessions: Vec<&str> = self.ws.tabs.iter().map(|t| t.session.as_str()).collect();
        self.trees.retain(|k, _| sessions.contains(&k.as_str()));
        self.viewers.retain(|k, _| sessions.contains(&k.as_str()));
        self.viewer_maximized
            .retain(|k| sessions.contains(&k.as_str()));
        self.ensure_viewer(cx);
        // QA 32 D1: la entidad del árbol (y con ella el vigilante único y los monitores de git y `agf`) existe también con
        // el árbol oculto; solo se deja de pintar. Así la barra de estado no depende de un ajuste de interfaz.
        let Some(tab) = self.ws.tabs.get(self.ws.active) else {
            return;
        };
        if self.trees.contains_key(&tab.session) {
            return;
        }
        let Some(tc) = &self.cfg.tree else { return };
        let Some(root) = (tc.root_for)(tab) else {
            return;
        };
        let (pool, log, session) = (tc.pool.clone(), self.cfg.log.clone(), tab.session.clone());
        let gate = self.gate.clone();
        let tree = cx.new(|cx| {
            let mut t = TreeView::new(root, pool, log, cx);
            t.set_gate(gate); // story 47: menú contextual y diálogos del árbol cierran el gate de la ventana
            t
        });
        let log = self.cfg.log.clone();
        cx.subscribe(&tree, move |this, t, ev: &TreeEvent, cx| match ev {
            // Story 68 (FR-50): el vigilante del árbol tocó el archivo abierto de esta pestaña (o su carpeta).
            TreeEvent::FileChanged(paths) => {
                if let Some(v) = this
                    .session_of_tree(&t)
                    .and_then(|s| this.viewers.get(&s).cloned())
                {
                    v.update(cx, |v, cx| v.file_event(paths, cx));
                }
            }
            TreeEvent::PreviewFile(p) => {
                // QA 59 (S-QA59): vista previa: abre en el visor pero el foco se queda en el árbol (Ctrl+V pega en el árbol).
                log(format!("arbol: PreviewFile {p}"));
                this.open_file(p.clone(), cx);
                if this.restore == Restore::Viewer {
                    this.restore = Restore::Tree;
                }
                this.focus_pending = true;
                this.focus_now(Restore::Tree, cx);
            }
            TreeEvent::OpenFile(p) => {
                log(format!("arbol: OpenFile {p}"));
                this.open_file(p.clone(), cx);
                // FR-38/S87 (QA 55 D1): apertura a propósito (clic/Intro en el árbol) → el foco va al editor, se puede teclear de inmediato.
                if this.viewers.contains_key(
                    &this
                        .ws
                        .tabs
                        .get(this.ws.active)
                        .map(|t| t.session.clone())
                        .unwrap_or_default(),
                ) && !this.viewers.values().any(|v| v.read(cx).has_dialog())
                {
                    this.restore = Restore::Viewer;
                    this.focus_pending = true;
                    this.focus_now(Restore::Viewer, cx);
                }
            }
            TreeEvent::ReturnFocus => {
                this.focus_pending = true;
                cx.notify();
            }
            TreeEvent::Info => cx.notify(),
            // Story 114: el ojo de la cabecera conmuta «Ocultar ignorados»; se guarda como cualquier otro ajuste.
            TreeEvent::HideIgnoredChanged(hide) => {
                this.apply_setting(
                    crate::settings_view::model::Field::HideIgnored,
                    &agm_core::settings::SettingValue::Bool(*hide),
                    cx,
                );
            }
            // Story 124: «Patrones ocultos de este proyecto…» del menú del vacío: Ajustes con el campo en edición.
            TreeEvent::EditProjectPatterns(_) => this.edit_project_patterns(Restore::Tree, cx),
            // Story 47 (AC6): renombrar/mover/eliminar actualiza el visor y el editor abiertos sin perder texto.
            TreeEvent::Moved { from, to } => this.file_moved(from, to, cx),
            TreeEvent::Deleted(p) => this.file_deleted(p, cx),
            // Al cerrarse un diálogo del árbol el foco vuelve al árbol, nunca al terminal (lo tecleado iría a la shell).
            TreeEvent::DialogChanged => {
                this.restore = Restore::Tree;
                this.focus_pending = true;
                this.focus_now(Restore::Tree, cx);
                cx.notify();
            }
        })
        .detach();
        self.trees.insert(session, tree);
    }

    /// Story 47: `from` pasó a ser `to` (renombrar o mover desde el árbol): los visores/editores abiertos de CUALQUIER
    /// pestaña y las rutas persistidas (`Tab::file`) siguen al archivo; el texto sin guardar no se toca.
    fn file_moved(&mut self, from: &str, to: &str, cx: &mut Context<Self>) {
        for v in self.viewers.values().cloned().collect::<Vec<_>>() {
            v.update(cx, |v, cx| v.retarget(from, to, cx));
        }
        let mut changed = false;
        for t in self.ws.tabs.iter_mut() {
            if let Some(n) = t
                .file
                .as_deref()
                .and_then(|f| agm_core::treeops::retarget(f, from, to))
            {
                t.file = Some(n);
                changed = true;
            }
        }
        if tasks_glue::is_tasks_file_path(from, None)
            || tasks_glue::is_tasks_file_path(to, None)
            || from.replace('\\', "/").ends_with("/.agcia")
            || to.replace('\\', "/").ends_with("/.agcia")
        {
            self.refresh_tasks_for_active(true, false, cx);
        }
        if changed {
            self.save_now();
        }
        cx.notify();
    }

    /// Story 47: `path` (archivo o carpeta) se eliminó. Un visor limpio se cierra; con cambios sin guardar se queda
    /// abierto marcado «sin archivo» (el texto es lo único que queda).
    fn file_deleted(&mut self, path: &str, cx: &mut Context<Self>) {
        let mut close: Vec<String> = Vec::new();
        for (s, v) in self.viewers.iter() {
            let (s, v) = (s.clone(), v.clone());
            if v.update(cx, |v, cx| v.file_deleted(path, cx)) == Gone::Close {
                close.push(s);
            }
        }
        let mut changed = false;
        for t in self.ws.tabs.iter_mut() {
            let Some(f) = t.file.clone() else { continue };
            // Sin visor creado (pestaña aún no mostrada) no hay texto que perder: la ruta persistida se limpia.
            let gone = agm_core::treeops::under(&f, path).is_some();
            if gone && (close.contains(&t.session) || !self.viewers.contains_key(&t.session)) {
                t.file = None;
                t.files = None;
                changed = true;
            }
        }
        // Story 136: pestañas sin visor creado: se quitan de la lista guardada los archivos borrados
        for t in self.ws.tabs.iter_mut() {
            if self.viewers.contains_key(&t.session) {
                continue;
            }
            if let Some(fs) = t.files.as_mut() {
                let n = fs.tabs.len();
                fs.tabs
                    .retain(|f| agm_core::treeops::under(&f.path, path).is_none());
                if fs.tabs.len() != n {
                    fs.active = fs.active.min(fs.tabs.len().saturating_sub(1));
                    changed = true;
                }
            }
        }
        for s in &close {
            self.viewers.remove(s);
            self.viewer_maximized.remove(s);
        }
        if !close.is_empty() {
            self.focus_pending = true;
        }
        if changed {
            self.save_now();
        }
        if tasks_glue::is_tasks_file_path(path, None)
            || path.replace('\\', "/").ends_with("/.agcia")
        {
            self.refresh_tasks_for_active(true, false, cx);
        }
        cx.notify();
    }

    /// Crea el visor de `full` para la pestaña activa (sin tocar `Tab::file`).
    pub(super) fn make_viewer(
        &mut self,
        full: String,
        focus_on_open: bool,
        cx: &mut Context<Self>,
    ) {
        self.make_viewer_in(full, focus_on_open, None, cx);
    }

    /// Como `make_viewer`, con la lectura desde otra raíz (`outside`: archivo fuera del proyecto, story 80) y, si viene de
    /// un enlace de la terminal, `link = Some(posición)`: el visor la aplica al cargar y avisa si no puede leer el archivo.
    pub(super) fn make_viewer_in(
        &mut self,
        full: String,
        focus_on_open: bool,
        link: Option<(Option<Root>, Option<(u32, u32)>)>,
        cx: &mut Context<Self>,
    ) {
        self.make_viewer_at(self.ws.active, full, focus_on_open, link, cx);
    }

    pub(super) fn make_viewer_at(
        &mut self,
        index: usize,
        full: String,
        focus_on_open: bool,
        link: Option<(Option<Root>, Option<(u32, u32)>)>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(tc) = &self.cfg.tree else {
            return false;
        };
        let Some(tab) = self.ws.tabs.get(index) else {
            return false;
        };
        let Some(tab_root) = (tc.root_for)(tab) else {
            return false;
        };
        let (outside, goto) = link.clone().unwrap_or((None, None));
        let root = outside.clone().unwrap_or(tab_root);
        let (pool, log, session) = (tc.pool.clone(), self.cfg.log.clone(), tab.session.clone());
        let gate = self.gate.clone();
        let hub = if outside.is_some() {
            None
        } else {
            self.trees.get(&session).map(|t| t.read(cx).file_hub())
        };
        let read_only = self.is_diag_log(&full);
        // Story 136 (S313): con un visor ya creado en la pestaña, el archivo ocupa (o activa) una ranura suya
        if let Some(v) = self.viewers.get(&session).cloned() {
            // QA 136: el visor restaurado al arrancar no tenía hub (el árbol aún no existía): se le entrega ahora
            if let (Some(r), Some(h)) = (
                (tc.root_for)(tab),
                self.trees.get(&session).map(|t| t.read(cx).file_hub()),
            ) {
                v.update(cx, |v, _| v.set_home(r, Some(h)));
            }
            let announce = link.is_some();
            let ok = v.update(cx, |v, cx| {
                v.open_slot(full.clone(), root, read_only, goto, announce, cx)
            });
            if !ok {
                (self.cfg.log)(format!(
                    "visor: no se pudo abrir {full} (diálogo o guardado en curso)"
                ));
            }
            return ok;
        }
        let home_root = (tc.root_for)(tab);
        let home_hub = self.trees.get(&session).map(|t| t.read(cx).file_hub());
        let v = cx.new(|cx| CodeView::new(full, root, pool, log, gate, focus_on_open, hub, cx));
        if let Some(r) = home_root {
            v.update(cx, |v, _| v.set_home(r, home_hub));
        }
        if read_only {
            v.update(cx, |v, _| v.set_read_only());
        }
        if link.is_some() {
            v.update(cx, |v, _| v.open_from_link(goto));
        }
        cx.subscribe(&v, move |this, v, ev: &CodeEvent, cx| match ev {
            CodeEvent::Close => this.close_file(cx),
            CodeEvent::ToggleMaximize => this.toggle_editor_maximize(cx),
            CodeEvent::FilesChanged => {
                if let Some(s) = this.session_of_viewer(&v) {
                    this.sync_files(&s, cx);
                }
            }
            CodeEvent::Saved(full) => {
                if let Some(s) = this.session_of_viewer(&v) {
                    let root = this.cfg.tree.as_ref().and_then(|tc| {
                        this.ws
                            .tabs
                            .iter()
                            .find(|t| t.session == s)
                            .and_then(|t| (tc.root_for)(t))
                    });
                    if tasks_glue::is_tasks_file_path(full, root.as_ref()) {
                        this.refresh_tasks_for_session(&s, true, false, cx);
                    }
                }
            }
            CodeEvent::ReturnFocus => {
                this.focus_pending = true;
                cx.notify();
            }
            CodeEvent::Proceed(next) => this.proceed_editor(next.clone(), cx),
            CodeEvent::Reveal(full) => {
                // Story 74: «Mostrar en el árbol» de una imagen que no se muestra (árbol visible, archivo seleccionado y foco)
                let s = this
                    .ws
                    .tabs
                    .get(this.ws.active)
                    .map(|t| t.session.clone())
                    .unwrap_or_default();
                if let Some(tree) = this.trees.get(&s).cloned() {
                    if tree.update(cx, |t, cx| t.reveal(full, cx)) {
                        if !this.tree_visible {
                            this.toggle_tree(cx);
                        }
                        this.restore = Restore::Tree;
                        this.focus_pending = true;
                        this.focus_now(Restore::Tree, cx);
                    }
                }
                cx.notify();
            }
            CodeEvent::LoadFailed(p) => {
                // Story 80 (FR-67 AC6): archivo borrado entre el hover y el clic (o ilegible): aviso, sin pánico
                this.notice = Some(format!("No se puede abrir {p}"));
                cx.notify();
            }
            CodeEvent::DialogChanged => {
                // D1 (QA 34): al cerrar el diálogo el foco vuelve al editor/visor, nunca al terminal (lo tecleado iría a la shell)
                this.restore = Restore::Viewer;
                this.focus_pending = true;
                this.focus_now(Restore::Viewer, cx); // D5 (QA 34): además del foco pendiente del render, se pide ya (teclado real)
                cx.notify();
            }
        })
        .detach();
        self.viewers.insert(session, v);
        true
    }

    /// FR-116. Orden de las pestañas, luego orden de las ranuras en cada proyecto.
    fn pending_editors(&self, target: &CloseTarget, cx: &App) -> Option<Vec<PendingFile>> {
        let mut files = Vec::new();
        for tab in self
            .ws
            .tabs
            .iter()
            .filter(|tab| target.includes(&tab.session))
        {
            if let Some(view) = self.viewers.get(&tab.session) {
                view.read(cx).pending_files(&tab.session, &mut files)?;
            }
        }
        Some(files)
    }

    /// Se comprueba tras cada escritura y tras las consultas asíncronas de tmux.
    /// Un archivo nuevo, movido o editado invalida la autorización de cierre.
    pub(super) fn editors_unchanged(
        &mut self,
        target: &CloseTarget,
        expected: &[PendingFile],
        cx: &mut Context<Self>,
    ) -> bool {
        if self.pending_editors(target, cx).as_deref() == Some(expected) {
            return true;
        }
        self.notice = Some("Cierre cancelado. Revisa los cambios pendientes en el editor.".into());
        cx.notify();
        false
    }

    /// Devuelve true si la petición debe esperar una decisión o un guardado.
    pub(super) fn guard_viewer(&mut self, target: CloseTarget, cx: &mut Context<Self>) -> bool {
        let Some(files) = self.pending_editors(&target, cx) else {
            return true;
        };
        if files.is_empty() {
            return false;
        }
        self.show_editor_step(ClosePlan::new(target, files), cx);
        true
    }

    pub(super) fn guard_window(&mut self, cx: &mut Context<Self>) -> bool {
        self.guard_viewer(CloseTarget::Window, cx)
    }

    pub(super) fn request_detach(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(session) = self.ws.tabs.get(i).map(|tab| tab.session.clone()) else {
            return;
        };
        if !self.guard_viewer(CloseTarget::Detach(session), cx) {
            self.detach_at(i, cx);
        }
    }

    fn show_editor_step(&mut self, plan: ClosePlan, cx: &mut Context<Self>) {
        let Some(file) = plan.current() else { return };
        let Some(i) = self
            .ws
            .tabs
            .iter()
            .position(|tab| tab.session == file.session)
        else {
            return;
        };
        let Some(view) = self.viewers.get(&file.session).cloned() else {
            return;
        };
        if self.ws.active != i || self.special() {
            self.activate(i, cx);
        }
        view.update(cx, |view, cx| view.close_step(plan, cx));
    }

    fn proceed_editor(&mut self, plan: ClosePlan, cx: &mut Context<Self>) {
        if !self.editors_unchanged(&plan.target, &plan.files, cx) {
            return;
        }
        if plan.current().is_some() {
            return self.show_editor_step(plan, cx);
        }
        match plan.target {
            CloseTarget::Tab(s) => {
                if let Some(i) = self.ws.tabs.iter().position(|t| t.session == s) {
                    self.check_close(i, plan.files, cx);
                }
            }
            CloseTarget::Detach(s) => {
                if let Some(i) = self.ws.tabs.iter().position(|t| t.session == s) {
                    self.detach_at(i, cx);
                }
            }
            CloseTarget::Window => {
                let (window, this) = (self.window, cx.weak_entity());
                cx.defer(move |cx| {
                    let _ = window.update(cx, |_, w, cx| {
                        let ready = this.update(cx, |this, cx| {
                            this.editors_unchanged(&CloseTarget::Window, &plan.files, cx)
                        });
                        if ready.unwrap_or(false) {
                            w.remove_window();
                        }
                    });
                });
            }
        }
    }

    /// Abre `full` en el visor de la pestaña activa (una ranura de archivo, story 136) y lo persiste (FR-9). Un archivo
    /// con cambios sin guardar ya no bloquea la apertura: queda aparcado en su ranura con todo su estado.
    pub(super) fn open_file(&mut self, full: String, cx: &mut Context<Self>) {
        let a = self.ws.active;
        let Some(session) = self.ws.tabs.get(a).map(|t| t.session.clone()) else {
            return;
        };
        if !self.viewers.contains_key(&session) {
            self.ws.tabs[a].file = Some(full.clone());
        }
        self.make_viewer(full, true, cx);
        self.sync_files(&session, cx);
        cx.notify();
    }

    /// Story 136: vuelca la lista de archivos abiertos del visor de `session` en `Tab.files`/`Tab.file` y guarda.
    pub(super) fn sync_files(&mut self, session: &str, cx: &mut Context<Self>) {
        let Some(v) = self.viewers.get(session).cloned() else {
            return;
        };
        let (fs, cur) = {
            let v = v.read(cx);
            (v.files_state(), v.path().to_string())
        };
        let Some(t) = self.ws.tabs.iter_mut().find(|t| t.session == session) else {
            return;
        };
        // `Tab.file` solo sigue al archivo activo si es de la raíz de la pestaña (los de enlaces fuera no se persisten)
        if fs.tabs.iter().any(|f| f.path == cur) {
            t.file = Some(cur);
        }
        t.files = (!fs.tabs.is_empty()).then_some(fs);
        self.save_now();
    }

    /// El foco va al visor/editor (apertura a propósito), salvo que haya un diálogo abierto.
    pub(super) fn focus_viewer(&mut self, cx: &mut Context<Self>) {
        let session = self
            .ws
            .tabs
            .get(self.ws.active)
            .map(|t| t.session.clone())
            .unwrap_or_default();
        if self.viewers.contains_key(&session)
            && !self.viewers.values().any(|v| v.read(cx).has_dialog())
        {
            self.restore = Restore::Viewer;
            self.focus_pending = true;
            self.focus_now(Restore::Viewer, cx);
        }
    }

    fn session_of_tree(&self, tree: &Entity<TreeView>) -> Option<String> {
        self.trees
            .iter()
            .find(|(_, e)| *e == tree)
            .map(|(k, _)| k.clone())
    }

    fn session_of_viewer(&self, viewer: &Entity<CodeView>) -> Option<String> {
        self.viewers
            .iter()
            .find(|(_, e)| *e == viewer)
            .map(|(k, _)| k.clone())
    }

    /// Reasigna árbol, editor e info de proyecto cuando cambia `Tab::session` (story 163).
    pub(super) fn rekey_tab_session(&mut self, old: &str, new: String) {
        rekey_views(
            &mut self.trees,
            &mut self.viewers,
            &mut self.viewer_maximized,
            &mut self.proj_info,
            old,
            new,
        );
    }

    /// Alterna el maximizado del editor en la pestaña activa (solo si tiene visor abierto).
    pub(crate) fn toggle_editor_maximize(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.ws.tabs.get(self.ws.active).map(|t| t.session.clone()) else {
            return;
        };
        let Some(v) = self.viewers.get(&session).cloned() else {
            return;
        };
        let on = toggle_viewer_maximized_key(&mut self.viewer_maximized, &session);
        v.update(cx, |v, _| v.set_maximized(on));
        (self.cfg.log)(format!(
            "editor: {}",
            if on { "maximizado" } else { "restaurado" }
        ));
        self.restore = Restore::Viewer;
        self.focus_pending = true;
        cx.notify();
    }

    /// `true` si `Ctrl+Shift+M` / `Action::Maximize` debe maximizar/restaurar el editor en lugar de los terminales.
    pub(super) fn should_maximize_editor(&self, window: &Window, cx: &App) -> bool {
        if self.special() {
            return false;
        }
        let Some(t) = self.ws.tabs.get(self.ws.active) else {
            return false;
        };
        let Some(v) = self.viewers.get(&t.session) else {
            return false;
        };
        let focused = v.read(cx).focus_handle().contains_focused(window, cx);
        let maximized = self.viewer_maximized.contains(&t.session);
        should_maximize_viewer(true, focused, maximized)
    }

    /// Story 82: crea un terminal y atiende su `TermEvent::OpenLink` (Ctrl+clic en un enlace) con `open_target`.
    pub(super) fn new_term(
        cfg: TermConfig,
        gate: InputGate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TermView> {
        let view = cx.new(|cx| TermView::new(cfg, gate, window, cx));
        cx.subscribe(&view, |this, v, ev: &TermEvent, cx| match ev {
            TermEvent::OpenLink(t) => this.open_target(t.clone(), cx),
            TermEvent::StartDone => this.pane_start_done(v.entity_id(), cx),
            TermEvent::CodexApprovalChanged => this.sync_codex_approvals(cx),
            TermEvent::CodexTurnChanged => {
                this.sync_codex_done(None, cx);
                this.refresh_panel_fg(cx);
            }
        })
        .detach();
        view
    }
}

fn rekey_views<Tree, Viewer, Info>(
    trees: &mut std::collections::HashMap<String, Tree>,
    viewers: &mut std::collections::HashMap<String, Viewer>,
    maximized: &mut std::collections::HashSet<String>,
    info: &mut std::collections::HashMap<String, Info>,
    old: &str,
    new: String,
) {
    if old == new {
        return;
    }
    if let Some(value) = trees.remove(old) {
        trees.insert(new.clone(), value);
    }
    if let Some(value) = viewers.remove(old) {
        viewers.insert(new.clone(), value);
    }
    if maximized.remove(old) {
        maximized.insert(new.clone());
    }
    if let Some(value) = info.remove(old) {
        info.insert(new, value);
    }
}

pub(super) fn toggle_viewer_maximized_key(
    set: &mut std::collections::HashSet<String>,
    session: &str,
) -> bool {
    if set.remove(session) {
        false
    } else {
        set.insert(session.to_string());
        true
    }
}

pub(super) fn should_maximize_viewer(
    has_viewer: bool,
    viewer_focused: bool,
    viewer_maximized: bool,
) -> bool {
    has_viewer && (viewer_focused || viewer_maximized)
}

#[cfg(test)]
mod tests {
    use super::{rekey_views, should_maximize_viewer, toggle_viewer_maximized_key};
    use std::{
        collections::{HashMap, HashSet},
        rc::Rc,
    };

    #[test]
    fn alterna_estado_de_visor_maximizado_por_sesion() {
        let mut set = HashSet::new();
        assert!(toggle_viewer_maximized_key(&mut set, "proj-a"));
        assert!(set.contains("proj-a"));
        assert!(toggle_viewer_maximized_key(&mut set, "proj-b"));
        assert!(!toggle_viewer_maximized_key(&mut set, "proj-a"));
        assert!(!set.contains("proj-a"));
        assert!(set.contains("proj-b"));
    }

    #[test]
    fn decide_si_maximize_actua_sobre_editor() {
        assert!(!should_maximize_viewer(false, false, false));
        assert!(!should_maximize_viewer(false, true, true));
        assert!(!should_maximize_viewer(true, false, false));
        assert!(should_maximize_viewer(true, true, false));
        assert!(should_maximize_viewer(true, false, true));
        assert!(should_maximize_viewer(true, true, true));
    }

    #[test]
    fn rekey_al_promover_principal_conserva_vistas_y_aisla_otras_claves() {
        let mut trees = HashMap::from([
            (
                "principal".to_string(),
                Rc::new(String::from("editor vivo")),
            ),
            ("ajeno".to_string(), Rc::new(String::from("otro proyecto"))),
        ]);
        let tree = Rc::clone(&trees["principal"]);
        let mut viewers = HashMap::from([("principal".into(), Rc::new(String::from("visor")))]);
        let viewer = Rc::clone(&viewers["principal"]);
        let mut maximized = HashSet::from(["principal".into(), "ajeno".into()]);
        let mut info = HashMap::from([("principal".into(), String::from("datos"))]);
        rekey_views(
            &mut trees,
            &mut viewers,
            &mut maximized,
            &mut info,
            "principal",
            "secundario".into(),
        );
        assert!(Rc::ptr_eq(&tree, &trees["secundario"]));
        assert!(Rc::ptr_eq(&viewer, &viewers["secundario"]));
        assert!(trees.contains_key("ajeno"));
        assert_eq!(info["secundario"], "datos");
        assert!(maximized.contains("secundario") && maximized.contains("ajeno"));
        rekey_views(
            &mut trees,
            &mut viewers,
            &mut maximized,
            &mut info,
            "secundario",
            "secundario".into(),
        );
        assert!(trees.contains_key("secundario") && viewers.contains_key("secundario"));
    }
}
