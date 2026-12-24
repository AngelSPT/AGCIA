//! Menú «Archivo», menú «Ayuda» y comandos de la paleta.

use super::*;
use agm_core::file_menu::Action;

// ---------------------------------------------------------------------------------------------------------------
// Menú «Archivo» (story 44, FR-29/30, S70/S71/S81, architecture §9.3) y comandos de la paleta (FR-27)
// ---------------------------------------------------------------------------------------------------------------
impl WorkspaceView {
    /// Qué tiene el foco ahora (para devolvérselo al cerrar un modal con Esc/Enter).
    pub(super) fn focus_kind(&self, window: &Window, cx: &App) -> Restore {
        let Some(t) = self.ws.tabs.get(self.ws.active) else {
            return Restore::Terminal;
        };
        if self
            .trees
            .get(&t.session)
            .is_some_and(|v| v.read(cx).focus_handle().is_focused(window))
        {
            Restore::Tree
        } else if self
            .viewers
            .get(&t.session)
            .is_some_and(|v| v.read(cx).focus_handle().contains_focused(window, cx))
        {
            Restore::Viewer
        } else {
            Restore::Terminal
        }
    }

    fn menu_rows(&self) -> Vec<Row> {
        let claude = !self.ws.tabs.is_empty() && !self.special();
        match &self.cfg.folders {
            Some(f) => file_menu::rows(&f.snapshot(), claude, true),
            None => file_menu::rows(&Default::default(), claude, false), // sesión efímera: sin listas
        }
    }

    pub(crate) fn toggle_file_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_menu.is_some() {
            self.close_file_menu(true, cx);
        } else {
            self.open_file_menu(window, cx);
        }
    }

    fn open_file_menu(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.confirm.is_some() {
            return;
        }
        self.palette = None; // un solo modal a la vez
                             // Story 67: solo un menú a la vez; si «Ayuda» estaba abierto se cierra y se hereda su foco previo.
        let prev_focus = self
            .help_menu
            .take()
            .map(|m| m.prev_focus)
            .unwrap_or_else(|| self.focus_kind(window, cx));
        let rows = self.menu_rows();
        let paths = file_menu::paths(&rows);
        let sel = file_menu::first(&rows);
        (self.cfg.log)(format!(
            "menu archivo: abierto filas={} carpetas={}",
            rows.len(),
            paths.len()
        ));
        self.menu_motion = crate::motion::entrance_motion(cx.theme());
        self.file_menu = Some(FileMenu {
            rows,
            sel,
            missing: HashSet::new(),
            scroll: ScrollHandle::new(),
            prev_focus,
            _guard: self.gate.block(),
        });
        // Existencia (AC3): en segundo plano (Windows `fs::metadata`; WSL en UN lote, caché 30 s); hasta que llega no se atenúa nada.
        if !paths.is_empty() {
            let exists = self.cfg.exists.clone();
            cx.spawn(async move |this, cx| {
                let p2 = paths.clone();
                let ok = cx
                    .background_executor()
                    .spawn(async move { exists(&p2) })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if let Some(m) = &mut this.file_menu {
                        m.missing = paths
                            .into_iter()
                            .zip(ok)
                            .filter(|(_, e)| !e)
                            .map(|(p, _)| p)
                            .collect();
                        (this.cfg.log)(format!("menu archivo: inexistentes={}", m.missing.len()));
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// Cierra el desplegable. `restore`: devolver el foco a quien lo tenía (Esc, Enter, alternar); un clic fuera NO lo
    /// hace, porque el clic ya eligió el destino del foco.
    pub(super) fn close_file_menu(&mut self, restore: bool, cx: &mut Context<Self>) {
        if let Some(m) = self.file_menu.take() {
            (self.cfg.log)("menu archivo: cerrado".to_string());
            if restore {
                self.restore = m.prev_focus;
                self.focus_pending = true;
                self.focus_now(m.prev_focus, cx);
            }
            cx.notify();
        }
    }

    /// Reconstruye las filas tras fijar/quitar/borrar, conservando la fila seleccionada si sigue existiendo.
    fn refresh_file_menu(&mut self, cx: &mut Context<Self>) {
        let rows = self.menu_rows();
        let Some(m) = &mut self.file_menu else { return };
        let old = m.rows.get(m.sel).cloned();
        m.sel = rows
            .iter()
            .position(|r| old.as_ref().is_some_and(|o| file_menu::same_row(o, r)))
            .unwrap_or_else(|| {
                let s = m.sel.min(rows.len().saturating_sub(1));
                if rows.get(s).is_some_and(Row::selectable) {
                    s
                } else {
                    let up = file_menu::step(&rows, s, -1);
                    if up != s {
                        up
                    } else {
                        file_menu::step(&rows, s, 1)
                    }
                }
            });
        m.rows = rows;
        cx.notify();
    }

    fn file_menu_hover(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(m) = &mut self.file_menu {
            if m.sel != i && m.rows.get(i).is_some_and(Row::selectable) {
                m.sel = i;
                cx.notify();
            }
        }
    }

    /// ★/☆ (clic o Espacio): fija o quita la favorita.
    fn file_menu_toggle_pin(&mut self, path: &str, cx: &mut Context<Self>) {
        if let Some(f) = &self.cfg.folders {
            if f.snapshot().is_favorite(path) {
                f.unpin(path);
            } else {
                f.pin(path);
            }
        }
        self.refresh_file_menu(cx);
    }

    /// «×» (clic o Supr): quita una reciente; sobre una favorita, la desfija.
    fn file_menu_remove(&mut self, path: &str, favorite_row: bool, cx: &mut Context<Self>) {
        if let Some(f) = &self.cfg.folders {
            if favorite_row {
                f.unpin(path);
            } else {
                f.remove_recent(path);
            }
        }
        self.refresh_file_menu(cx);
    }

    fn file_menu_activate(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.file_menu.as_ref().and_then(|m| m.rows.get(i)).cloned() else {
            return;
        };
        match row {
            Row::Open => {
                self.close_file_menu(false, cx);
                self.pick_folder(true, window, cx);
            }
            Row::ClaudeHere => {
                self.close_file_menu(true, cx);
                self.open_claude_here(window, cx);
            }
            Row::AntigravityHere => {
                self.close_file_menu(true, cx);
                self.open_antigravity_here(window, cx);
            }
            Row::CodexHere => {
                self.close_file_menu(true, cx);
                self.open_codex_here(window, cx);
            }
            Row::OpenCodeHere => {
                self.close_file_menu(true, cx);
                self.open_opencode_here(window, cx);
            }
            Row::Recover => {
                self.close_file_menu(false, cx);
                self.recover_terminal(None, window, cx);
            }
            Row::Usage => {
                self.close_file_menu(false, cx);
                self.open_usage(window, cx);
            }
            Row::Settings => {
                // el foco previo se toma ANTES de cerrar el menú (que ya lo restaura): Esc lo devuelve ahí
                let prev = self
                    .file_menu
                    .as_ref()
                    .map_or(Restore::Terminal, |m| m.prev_focus);
                self.close_file_menu(false, cx);
                self.open_settings(prev, cx);
            }
            Row::Android => {
                self.close_file_menu(false, cx);
                self.open_android(cx);
            }
            Row::Remote => {
                let prev = self
                    .file_menu
                    .as_ref()
                    .map_or(Restore::Terminal, |m| m.prev_focus);
                self.close_file_menu(false, cx);
                self.open_remote(prev, window, cx);
            }
            Row::Favorite(p) | Row::Recent { path: p, .. } => {
                self.close_file_menu(false, cx);
                self.open_or_focus(&p, window, cx);
                self.focus_pending = true;
            }
            Row::ClearRecents => {
                if let Some(f) = &self.cfg.folders {
                    f.clear_recents();
                }
                self.refresh_file_menu(cx);
            }
            Row::Header(_) | Row::Empty(_) => {}
        }
    }

    pub(super) fn file_menu_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        let key = ks.key.as_str();
        // Los atajos de apertura también lo cierran (alternan).
        if (key == "o" && m.control && m.shift && !m.alt)
            || (key == "f" && m.alt && !m.control && !m.shift)
        {
            self.close_file_menu(true, cx);
            return;
        }
        // Story 67: Alt+H / F1 con «Archivo» abierto lo sustituyen por «Ayuda» (solo un menú abierto a la vez).
        if (key == "h" && m.alt && !m.control && !m.shift)
            || (key == "f1" && !m.control && !m.alt && !m.shift)
        {
            self.open_help_menu(window, cx);
            return;
        }
        let Some(menu) = &mut self.file_menu else {
            return;
        };
        let (n, sel) = (menu.rows.len(), menu.sel);
        let go = |menu: &mut FileMenu, to: usize| {
            menu.sel = to;
            menu.scroll.scroll_to_item(to);
        };
        match key {
            "escape" => self.close_file_menu(true, cx),
            "down" => go(menu, file_menu::step(&menu.rows, sel, 1)),
            "up" => go(menu, file_menu::step(&menu.rows, sel, -1)),
            "home" => go(menu, file_menu::first(&menu.rows)),
            "end" => {
                let last = n.saturating_sub(1);
                let to = if menu.rows.get(last).is_some_and(Row::selectable) {
                    last
                } else {
                    file_menu::step(&menu.rows, last, -1)
                };
                go(menu, to)
            }
            "enter" => self.file_menu_activate(sel, window, cx),
            "delete" | "space" => {
                let row = menu.rows.get(sel).cloned();
                match (key, row) {
                    ("delete", Some(Row::Favorite(p))) => self.file_menu_remove(&p, true, cx),
                    ("delete", Some(Row::Recent { path, .. })) => {
                        self.file_menu_remove(&path, false, cx)
                    }
                    ("space", Some(Row::Favorite(p) | Row::Recent { path: p, .. })) => {
                        self.file_menu_toggle_pin(&p, cx)
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        cx.notify();
    }

    // ------------------------------------------------------------ menú «Ayuda» (story 67, FR-49)
    pub(crate) fn toggle_help_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.help_menu.is_some() {
            self.close_help_menu(true, cx);
        } else {
            self.open_help_menu(window, cx);
        }
    }

    fn open_help_menu(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.confirm.is_some() {
            return;
        }
        self.palette = None; // un solo modal a la vez
                             // solo un menú a la vez: si «Archivo» estaba abierto se cierra y se hereda su foco previo
        let prev_focus = self
            .file_menu
            .take()
            .map(|m| m.prev_focus)
            .or(self.help_menu.take().map(|m| m.prev_focus))
            .unwrap_or_else(|| self.focus_kind(window, cx));
        (self.cfg.log)("menu ayuda: abierto".to_string());
        self.menu_motion = crate::motion::entrance_motion(cx.theme());
        self.help_menu = Some(HelpMenu {
            prev_focus,
            sel: 0,
            _guard: self.gate.block(),
        });
        cx.notify();
    }

    pub(super) fn close_help_menu(&mut self, restore: bool, cx: &mut Context<Self>) {
        if let Some(m) = self.help_menu.take() {
            (self.cfg.log)("menu ayuda: cerrado".to_string());
            if restore {
                self.restore = m.prev_focus;
                self.focus_pending = true;
                self.focus_now(m.prev_focus, cx);
            }
            cx.notify();
        }
    }

    /// «Manual de usuario»: cierra el menú (el foco previo pasa a la vista, que lo devuelve con Esc) y abre el manual.
    fn help_menu_manual(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.help_menu.take() else {
            return;
        };
        self.open_manual(m.prev_focus, cx);
    }

    /// Filas del menú «Ayuda»: manual, los dos comandos del helper (story 110, si la app lo lleva embebido) y «Diagnóstico» (story 111).
    fn help_rows(&self) -> Vec<(HelpRow, &'static str)> {
        Self::help_rows_for(self.cfg.helper.is_some())
    }

    fn help_rows_for(has_helper: bool) -> Vec<(HelpRow, &'static str)> {
        let mut v = vec![(HelpRow::Manual, file_menu::MANUAL)];
        if has_helper {
            v.push((HelpRow::UpdateHelper, file_menu::UPDATE_HELPER));
            v.push((HelpRow::InstallHooks, file_menu::INSTALL_HOOKS_CMD));
        }
        v.push((HelpRow::DiagOpenLog, file_menu::DIAG_OPEN_LOG));
        v.push((HelpRow::DiagOpenFolder, file_menu::DIAG_OPEN_FOLDER));
        v.push((HelpRow::DiagAgents, file_menu::DIAG_AGENTS));
        v.push((HelpRow::DiagCopyInfo, file_menu::DIAG_COPY_INFO));
        v
    }

    /// Ejecuta la fila `i` del menú «Ayuda» (cierra el menú antes).
    fn help_menu_run(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some((row, _)) = self.help_rows().get(i).copied() else {
            return;
        };
        if row == HelpRow::Manual {
            self.help_menu_manual(cx);
            return;
        }
        let Some(m) = self.help_menu.take() else {
            return;
        };
        self.restore = m.prev_focus;
        self.focus_pending = true;
        self.focus_now(m.prev_focus, cx);
        match row {
            HelpRow::Manual => {}
            HelpRow::UpdateHelper => self.run_helper_install(cx),
            HelpRow::InstallHooks => self.run_install_hooks(cx),
            HelpRow::DiagOpenLog => self.diag_open_log(cx),
            HelpRow::DiagOpenFolder => self.diag_open_folder(cx),
            HelpRow::DiagAgents => self.diag_agents(cx),
            HelpRow::DiagCopyInfo => self.diag_copy_info(cx),
        }
    }

    pub(super) fn help_menu_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        match ks.key.as_str() {
            "escape" => self.close_help_menu(true, cx),
            "enter" | "space" => {
                let i = self.help_menu.as_ref().map_or(0, |m| m.sel);
                self.help_menu_run(i, cx)
            }
            "down" | "up" | "home" | "end" => {
                let n = self.help_rows().len();
                if let Some(m) = self.help_menu.as_mut() {
                    m.sel = match ks.key.as_str() {
                        "down" => (m.sel + 1) % n,
                        "up" => (m.sel + n - 1) % n,
                        "home" => 0,
                        _ => n - 1,
                    };
                }
            }
            // los atajos de apertura también lo cierran (alternan); los de «Archivo» lo sustituyen
            "f1" if !m.control && !m.alt => self.close_help_menu(true, cx),
            "h" if m.alt && !m.control && !m.shift => self.close_help_menu(true, cx),
            "f" if m.alt && !m.control && !m.shift => self.open_file_menu(window, cx),
            "o" if m.control && m.shift && !m.alt => self.open_file_menu(window, cx),
            _ => {}
        }
        cx.notify();
    }

    /// Desplegable «Ayuda»: mismo estilo que «Archivo» (`bg.overlay`, borde `default`, sombra `level1`), una fila.
    pub(super) fn render_help_menu(&self, menu_v: f32, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let c = th::color;
        let sel = self.help_menu.as_ref().map_or(0, |m| m.sel);
        let rows: Vec<AnyElement> = self
            .help_rows()
            .into_iter()
            .enumerate()
            .map(|(i, (_, label))| {
                let on = i == sel;
                let mut row = th::text(div(), t.text.base)
                    .id(("ayuda-fila", i))
                    .h(px(t.heights.palette_row))
                    .flex_none()
                    .pl(px(t.space.s3 - t.borders.marker))
                    .pr(px(t.space.s3))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(t.space.s3))
                    .cursor_pointer()
                    .border_l(px(t.borders.marker))
                    .border_color(c(t.bg.overlay))
                    .text_color(c(t.fg.secondary))
                    .on_click(
                        cx.listener(move |this, _e: &ClickEvent, _w, cx| this.help_menu_run(i, cx)),
                    );
                if on {
                    row = row
                        .bg(c(t.selection))
                        .border_color(c(t.accent.base))
                        .text_color(c(t.fg.primary));
                }
                row.child(div().flex_1().child(label)).into_any_element()
            })
            .collect();
        div()
            .id("ayuda-menu")
            .absolute()
            .top_full()
            .left_0()
            .w(px(t.widths.menu))
            .occlude()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(c(t.bg.overlay))
            .border(px(t.borders.hairline))
            .border_color(c(t.border.default))
            .rounded(px(t.radii.lg))
            .shadow(vec![th::shadow(t.elevation.level1)])
            .when(menu_v < 1.0, |d| {
                d.opacity(crate::motion::reveal_opacity(menu_v, 0.55))
            })
            .on_any_mouse_down(|_e, _w, cx| cx.stop_propagation())
            .children(rows)
            .child(
                th::text(div(), t.text.xs)
                    .h(px(t.heights.palette_row))
                    .flex_none()
                    .px(px(t.space.s3))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(t.space.s3))
                    .border_t(px(t.borders.hairline))
                    .border_color(c(t.border.default))
                    .text_color(c(t.fg.muted))
                    .child("Enter abrir")
                    .child("Esc cerrar"),
            )
            .into_any_element()
    }

    /// Acción de la paleta de comandos (FR-27/29/30/85). R88: se vuelve a comprobar `enabled` con el contexto de AHORA; un
    /// comando sin su contexto no hace nada.
    pub(super) fn run_command(&mut self, c: Cmd, window: &mut Window, cx: &mut Context<Self>) {
        if !c.enabled(&self.cmd_ctx()) {
            (self.cfg.log)(format!("paleta: comando {c:?} no disponible; ignorado"));
            return;
        }
        match c {
            Cmd::Action(a) => self.run_action(a, window, cx),
            Cmd::NewTerminal => self.add_terminal(window, cx),
            Cmd::AntigravityHere => self.open_antigravity_here(window, cx),
            Cmd::CodexHere => self.open_codex_here(window, cx),
            Cmd::OpenCodeHere => self.open_opencode_here(window, cx),
            Cmd::ToggleFavorite => {
                if let (Some(f), Some(t)) = (&self.cfg.folders, self.ws.tabs.get(self.ws.active)) {
                    let p = t.origin_or_cwd().to_string();
                    if f.snapshot().is_favorite(&p) {
                        f.unpin(&p);
                    } else {
                        f.pin(&p);
                    }
                }
            }
            Cmd::ClearRecents => {
                if let Some(f) = &self.cfg.folders {
                    f.clear_recents();
                }
            }
            Cmd::RenameTerminal => self.start_rename_focused_pane(window, cx),
            Cmd::Prompt(i) => self.insert_prompt(usize::from(i), cx),
            Cmd::Task(i) => self.trigger_task(usize::from(i), window, cx),
            Cmd::SaveLayout => self.open_save_layout(window, cx),
            Cmd::ApplyLayout(i) => self.open_apply_layout_idx(usize::from(i), window, cx),
            Cmd::Settings => {
                let prev = self.focus_kind(window, cx);
                self.open_settings(prev, cx);
            }
            Cmd::ToggleDnd => self.toggle_dnd(cx),
            Cmd::GitReview => self.open_git_review(None, cx),
            Cmd::Android => self.open_android(cx),
            Cmd::Remote => self.open_remote(self.prev_focus, window, cx),
            Cmd::NextAttention => self.next_attention(cx),
            Cmd::ViewChanges => {
                let act = self.ws.active;
                if let Some(v) = self
                    .ws
                    .tabs
                    .get(act)
                    .and_then(|t| self.viewers.get(&t.session))
                    .cloned()
                {
                    v.update(cx, |v, cx| v.view_changes(cx));
                }
            }
            Cmd::MdPreview => {
                let act = self.ws.active;
                if let Some(v) = self
                    .ws
                    .tabs
                    .get(act)
                    .and_then(|t| self.viewers.get(&t.session))
                    .cloned()
                {
                    v.update(cx, |v, cx| v.toggle_md_preview(cx));
                }
            }
            // Igual que elegirlo en Ajustes: aplica en caliente (`set_theme`) y guarda en `config.toml`.
            Cmd::UpdateHelper => self.run_helper_install(cx),
            Cmd::InstallHooks => self.run_install_hooks(cx),
            Cmd::DiagOpenLog => self.diag_open_log(cx),
            Cmd::DiagOpenFolder => self.diag_open_folder(cx),
            Cmd::DiagAgents => self.diag_agents(cx),
            Cmd::DiagCopyInfo => self.diag_copy_info(cx),
            Cmd::Theme(id) => {
                let v = agm_core::settings::SettingValue::Str(
                    agm_core::settings::theme_name(id).to_string(),
                );
                self.apply_setting(crate::settings_view::model::Field::Theme, &v, cx);
            }
        }
    }

    /// Ejecuta una entrada del registro de atajos (story 108). El `match` es exhaustivo: añadir una `Action` sin
    /// despacharla no compila (AC1).
    fn run_action(&mut self, a: Action, window: &mut Window, cx: &mut Context<Self>) {
        let (n, act) = (self.ws.tabs.len(), self.ws.active);
        match a {
            Action::FileMenu => self.toggle_file_menu(window, cx),
            Action::OpenFolder => self.pick_folder(false, window, cx),
            Action::SearchFile => self.open_palette_mode(false, window, cx),
            Action::SearchProject => {
                let prev = self.focus_kind(window, cx);
                self.open_search(prev, cx);
            }
            Action::ToggleTree => self.toggle_tree(cx),
            Action::CloseTab => self.close_active(cx),
            Action::DetachTab => self.request_detach(act, cx),
            Action::NextTab if n >= 1 => self.cycle_tab(false, cx),
            Action::PrevTab if n >= 1 => self.cycle_tab(true, cx),
            Action::NextTab | Action::PrevTab => {}
            Action::Usage => self.toggle_usage(window, cx),
            Action::HelpMenu => self.toggle_help_menu(window, cx),
            Action::ClaudeHere => self.open_claude_here(window, cx),
            Action::SplitCols => self.split_pane(Axis::Horizontal, PaneKind::Bash, window, cx),
            Action::SplitRows => self.split_pane(Axis::Vertical, PaneKind::Bash, window, cx),
            Action::ClosePane => {
                if let Some(tp) = self.views.get(act) {
                    let id = tp.layout.focus();
                    // varios terminales: con la confirmación S42 (como «×»); el único se queda con su aviso
                    if tp.layout.len() > 1 {
                        self.request_close_pane(id, cx)
                    } else {
                        self.close_pane(id, cx)
                    }
                }
            }
            Action::Maximize => {
                let restored_to_viewer = !self.special()
                    && self.restore == Restore::Viewer
                    && self
                        .ws
                        .tabs
                        .get(act)
                        .is_some_and(|t| self.viewers.contains_key(&t.session));
                if self.should_maximize_editor(window, cx) || restored_to_viewer {
                    self.toggle_editor_maximize(cx);
                } else {
                    self.toggle_maximize(cx);
                }
            }
            Action::NextPane => self.cycle_terminal(true, cx),
            Action::PrevPane => self.cycle_terminal(false, cx),
            Action::Recover => self.recover_terminal(None, window, cx),
            Action::ToggleWrap => {
                if let Some(v) = self
                    .ws
                    .tabs
                    .get(act)
                    .and_then(|t| self.viewers.get(&t.session))
                    .cloned()
                {
                    v.update(cx, |v, cx| v.toggle_wrap(cx));
                }
            }
            Action::FindInFile | Action::ReplaceInFile | Action::GotoLine => {
                if let Some(v) = self
                    .ws
                    .tabs
                    .get(act)
                    .and_then(|t| self.viewers.get(&t.session))
                    .cloned()
                {
                    v.update(cx, |v, cx| match a {
                        Action::FindInFile => v.open_find(false, cx),
                        Action::ReplaceInFile => v.open_find(true, cx),
                        _ => v.open_goto(cx),
                    });
                    self.focus_viewer(cx);
                }
            }
            Action::ToggleComment
            | Action::SelectNext
            | Action::NextChange
            | Action::PrevChange => {
                if let Some(v) = self
                    .ws
                    .tabs
                    .get(act)
                    .and_then(|t| self.viewers.get(&t.session))
                    .cloned()
                {
                    v.update(cx, |v, cx| match a {
                        Action::SelectNext => v.select_next(cx),
                        Action::NextChange => v.diff_jump(true, cx),
                        Action::PrevChange => v.diff_jump(false, cx),
                        _ => v.toggle_comment(cx),
                    });
                    self.focus_viewer(cx);
                }
            }
            Action::FontZoomIn | Action::FontZoomOut | Action::FontZoomReset => {
                let z = match a {
                    Action::FontZoomIn => crate::zoom::ZoomKey::In,
                    Action::FontZoomOut => crate::zoom::ZoomKey::Out,
                    _ => crate::zoom::ZoomKey::Reset,
                };
                if crate::zoom::apply(z) {
                    cx.notify();
                    cx.refresh_windows();
                }
            }
            Action::RenameTab => self.start_rename_tab(act, window, cx),
            Action::SessionHistory => self.open_history(window, cx),
            Action::SendToSessions => self.open_send_to(window, cx),
            Action::ReloadTree => {
                if let Some(tree) = self
                    .ws
                    .tabs
                    .get(act)
                    .and_then(|t| self.trees.get(&t.session))
                    .cloned()
                {
                    tree.update(cx, |t, cx| t.reload(cx));
                }
            }
        }
    }

    /// Una fila de acción simple («Abrir carpeta…», «Abrir Claude aquí», «Borrar recientes») con su atajo a la derecha.
    fn menu_action_row(
        &self,
        i: usize,
        label: &'static str,
        hint: Option<String>,
        on: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.theme();
        let c = th::color;
        th::text(div(), t.text.base)
            .id(("archivo-fila", i))
            .h(px(t.heights.palette_row))
            .flex_none()
            .pl(px(if on {
                t.space.s3 - t.borders.marker
            } else {
                t.space.s3
            }))
            .pr(px(t.space.s3))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(t.space.s3))
            .cursor_pointer()
            .when(on, |d| {
                d.bg(c(t.selection))
                    .border_l(px(t.borders.marker))
                    .border_color(c(t.accent.base))
            })
            .text_color(c(if on { t.fg.primary } else { t.fg.secondary }))
            .on_hover(cx.listener(move |this, h: &bool, _w, cx| {
                if *h {
                    this.file_menu_hover(i, cx)
                }
            }))
            .on_click(
                cx.listener(move |this, _e: &ClickEvent, w, cx| this.file_menu_activate(i, w, cx)),
            )
            .when_some(crate::action_icon::command_icon(label), |d, icon| {
                d.child(crate::action_icon::glyph(icon))
            })
            .child(div().flex_1().child(label))
            .when_some(hint, |d, h| {
                d.child(
                    th::text(div(), t.text.xs)
                        .flex_none()
                        .text_color(c(t.fg.muted))
                        .child(h),
                )
            })
            .into_any_element()
    }

    /// Fila de carpeta (favorita o reciente): nombre, ruta atenuada, aviso si no existe, ★/☆ y (recientes) «×».
    fn menu_folder_row(
        &self,
        i: usize,
        path: &str,
        st: FolderRowState,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let FolderRowState {
            favorite_row,
            fav,
            missing,
            on,
        } = st;
        let t = cx.theme();
        let c = th::color;
        let name = file_menu::display_name(path);
        let (p_star, p_x) = (path.to_string(), path.to_string());
        let glyph = |id: &'static str, g: &'static str, color: u32, label: &'static str| {
            th::text(div(), t.text.md)
                .id((id, i))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .size(px(t.heights.icon_button))
                .rounded(px(t.radii.sm))
                .cursor_pointer()
                .text_color(c(color))
                .hover(move |s| s.bg(c(t.bg.raised)).text_color(c(t.fg.primary)))
                .role(Role::Button)
                .aria_label(label)
                .child(g)
        };
        th::text(div(), t.text.base)
            .id(("archivo-fila", i))
            .h(px(t.heights.palette_row))
            .flex_none()
            .pl(px(if on {
                t.space.s3 - t.borders.marker
            } else {
                t.space.s3
            }))
            .pr(px(t.space.s2))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(t.space.s3))
            .cursor_pointer()
            .when(on, |d| {
                d.bg(c(t.selection))
                    .border_l(px(t.borders.marker))
                    .border_color(c(t.accent.base))
            })
            .on_hover(cx.listener(move |this, h: &bool, _w, cx| {
                if *h {
                    this.file_menu_hover(i, cx)
                }
            }))
            .on_click(
                cx.listener(move |this, _e: &ClickEvent, w, cx| this.file_menu_activate(i, w, cx)),
            )
            // Inexistente: nombre en `fg.muted` y tachado (los pares de contraste ya cubren `fg.muted` sobre overlay/selection).
            .child(
                div()
                    .flex_none()
                    .max_w(relative(t.widths.menu_name))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_color(c(if missing {
                        t.fg.muted
                    } else if on {
                        t.fg.primary
                    } else {
                        t.fg.secondary
                    }))
                    .when(missing, |d| d.line_through())
                    .child(name),
            )
            .child(
                th::text(div(), t.text.xs)
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .font_family(crate::fonts::terminal_family())
                    .text_color(c(t.fg.muted))
                    .child(path.to_string()),
            )
            // Aviso de carpeta inexistente: etiqueta propia (no se corta con la ruta larga).
            .when(missing, |d| {
                d.child(
                    th::text(div(), t.text.xs)
                        .flex_none()
                        .text_color(c(t.fg.muted))
                        .child(file_menu::MISSING),
                )
            })
            .child(
                glyph(
                    if favorite_row {
                        "archivo-quitar-fav"
                    } else {
                        "archivo-fav"
                    },
                    if fav { "★" } else { "☆" },
                    if fav { t.accent.text } else { t.fg.muted },
                    if fav {
                        "Quitar de favoritas"
                    } else {
                        "Fijar como favorita"
                    },
                )
                .on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| {
                    cx.stop_propagation();
                    this.file_menu_toggle_pin(&p_star, cx)
                })),
            )
            .when(!favorite_row, |d| {
                d.child(
                    glyph("archivo-x", "×", t.fg.muted, "Quitar de recientes").on_click(
                        cx.listener(move |this, _e: &ClickEvent, _w, cx| {
                            cx.stop_propagation();
                            this.file_menu_remove(&p_x, false, cx)
                        }),
                    ),
                )
            })
            .into_any_element()
    }

    /// Desplegable «Archivo»: overlay propio de nivel 1 (`bg.overlay`, borde `default`, sombra `level1`), sin velo.
    pub(super) fn render_file_menu(
        &self,
        m: &FileMenu,
        menu_v: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.theme();
        let c = th::color;
        let rows: Vec<AnyElement> = m
            .rows
            .iter()
            .enumerate()
            .map(|(i, row)| {
                let on = i == m.sel;
                match row {
                    Row::Open => self.menu_action_row(i, file_menu::OPEN_FOLDER, None, on, cx),
                    Row::ClaudeHere => self.menu_action_row(
                        i,
                        agm_core::empty::CLAUDE_HERE,
                        Some(agm_core::shortcuts::effective(
                            agm_core::shortcuts::CLAUDE_HERE,
                        )),
                        on,
                        cx,
                    ),
                    Row::AntigravityHere => {
                        self.menu_action_row(i, agm_core::empty::ANTIGRAVITY_HERE, None, on, cx)
                    }
                    Row::CodexHere => {
                        self.menu_action_row(i, agm_core::empty::CODEX_HERE, None, on, cx)
                    }
                    Row::OpenCodeHere => {
                        self.menu_action_row(i, agm_core::empty::OPENCODE_HERE, None, on, cx)
                    }
                    Row::Recover => self.menu_action_row(
                        i,
                        file_menu::RECOVER_TERMINAL,
                        Some(agm_core::shortcuts::effective(agm_core::shortcuts::RECOVER)),
                        on,
                        cx,
                    ),
                    Row::Usage => self.menu_action_row(
                        i,
                        file_menu::USAGE,
                        Some(agm_core::shortcuts::effective(agm_core::shortcuts::USAGE)),
                        on,
                        cx,
                    ),
                    Row::Settings => self.menu_action_row(i, file_menu::SETTINGS, None, on, cx),
                    Row::Android => self.menu_action_row(i, file_menu::ANDROID, None, on, cx),
                    Row::Remote => self.menu_action_row(i, file_menu::AGCIA_REMOTE, None, on, cx),
                    Row::ClearRecents => {
                        self.menu_action_row(i, file_menu::CLEAR_RECENTS, None, on, cx)
                    }
                    Row::Header(h) => th::text(div(), t.text.xs)
                        .flex_none()
                        .h(px(t.heights.palette_row))
                        .px(px(t.space.s3))
                        .flex()
                        .items_center()
                        .border_t(px(t.borders.hairline))
                        .border_color(c(t.border.subtle))
                        .text_color(c(t.fg.muted))
                        .child(*h)
                        .into_any_element(),
                    Row::Empty(e) => th::text(div(), t.text.sm)
                        .flex_none()
                        .h(px(t.heights.palette_row))
                        .px(px(t.space.s3))
                        .flex()
                        .items_center()
                        .text_color(c(t.fg.muted))
                        .child(*e)
                        .into_any_element(),
                    Row::Favorite(p) => self.menu_folder_row(
                        i,
                        p,
                        FolderRowState {
                            favorite_row: true,
                            fav: true,
                            missing: m.missing.contains(p),
                            on,
                        },
                        cx,
                    ),
                    Row::Recent { path, fav } => self.menu_folder_row(
                        i,
                        path,
                        FolderRowState {
                            favorite_row: false,
                            fav: *fav,
                            missing: m.missing.contains(path),
                            on,
                        },
                        cx,
                    ),
                }
            })
            .collect();
        div()
            .id("archivo-menu")
            .absolute()
            .top_full()
            .left_0()
            .w(px(t.widths.menu))
            .occlude()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(c(t.bg.overlay))
            .border(px(t.borders.hairline))
            .border_color(c(t.border.default))
            .rounded(px(t.radii.lg))
            .shadow(vec![th::shadow(t.elevation.level1)])
            .when(menu_v < 1.0, |d| {
                d.opacity(crate::motion::reveal_opacity(menu_v, 0.55))
            })
            .on_any_mouse_down(|_e, _w, cx| cx.stop_propagation())
            .child(
                th::text(div(), t.text.base)
                    .id("archivo-lista")
                    .max_h(px(t.heights.menu_max))
                    .overflow_y_scroll()
                    .track_scroll(&m.scroll)
                    .flex()
                    .flex_col()
                    .children(rows),
            )
            .child(
                th::text(div(), t.text.xs)
                    .h(px(t.heights.palette_row))
                    .flex_none()
                    .px(px(t.space.s3))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(t.space.s3))
                    .border_t(px(t.borders.hairline))
                    .border_color(c(t.border.default))
                    .text_color(c(t.fg.muted))
                    .child("↑↓ moverse")
                    .child("Enter abrir")
                    .child("Espacio ★")
                    .child("Supr quitar")
                    .child("Esc cerrar"),
            )
            .into_any_element()
    }
}

/// Identificador de una fila del menú «Ayuda» (se despacha por id, no por rótulo).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum HelpRow {
    Manual,
    UpdateHelper,
    InstallHooks,
    DiagOpenLog,
    DiagOpenFolder,
    DiagAgents,
    DiagCopyInfo,
}

#[cfg(test)]
mod tests {
    use super::{file_menu, Cmd, HelpRow, WorkspaceView};

    #[test]
    fn diagnostico_sincronizado_entre_ayuda_y_paleta_con_o_sin_helper() {
        for has_helper in [false, true] {
            let help = WorkspaceView::help_rows_for(has_helper);
            let palette = file_menu::commands(&file_menu::CmdCtx {
                has_helper,
                ..Default::default()
            });
            for (id, cmd) in [
                (HelpRow::DiagOpenLog, Cmd::DiagOpenLog),
                (HelpRow::DiagOpenFolder, Cmd::DiagOpenFolder),
                (HelpRow::DiagAgents, Cmd::DiagAgents),
                (HelpRow::DiagCopyInfo, Cmd::DiagCopyInfo),
            ] {
                let (_, label) = help.iter().find(|r| r.0 == id).unwrap();
                let item = palette.iter().find(|item| item.cmd == cmd).unwrap();
                assert!(item.enabled);
                assert_eq!(item.label, *label);
            }
        }
    }
}
