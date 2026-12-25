//! Atajos de teclado (`on_key`).

use super::*;

impl WorkspaceView {
    pub(super) fn toggle_tree(&mut self, cx: &mut Context<Self>) {
        self.tree_visible = !self.tree_visible;
        if self.tree_visible {
            self.tree_motion = crate::motion::entrance_motion(cx.theme());
        }
        self.save_now();
        cx.notify();
    }

    /// Atajo del árbol (Ctrl+B / Ctrl+Shift+B). QA 106: si el árbol tiene el foco y se oculta, el foco se perdía y el teclado
    /// quedaba muerto (ni Ctrl+B para volver a mostrarlo ni F1) hasta un clic; ahora el foco vuelve al panel activo.
    fn toggle_tree_key(&mut self, window: &Window, cx: &mut Context<Self>) {
        let had_focus = self
            .ws
            .tabs
            .get(self.ws.active)
            .and_then(|t| self.trees.get(&t.session))
            .is_some_and(|v| v.read(cx).focus_handle().is_focused(window));
        self.toggle_tree(cx);
        if had_focus && !self.tree_visible {
            self.focus_pending = true;
        }
    }

    pub(super) fn on_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Story 38: Alt+Espacio abre el menú del sistema (el terminal lo enviaba a tmux como ESC+espacio, nunca llegaba a Windows).
        if crate::window_frame::is_system_menu_chord(&ev.keystroke) {
            crate::window_frame::open_system_menu();
            cx.stop_propagation();
            return;
        }
        if self.confirm.is_some() {
            // Diálogo abierto: nada llega al terminal ni a los atajos (el texto WM_CHAR/IME lo descarta el `InputGate`).
            self.confirm_key(ev.keystroke.key.as_str(), ev.keystroke.modifiers.shift, cx);
            cx.stop_propagation();
            return;
        }
        if self.diag_ui.guard.is_some() {
            self.diag_key(&ev.keystroke, cx);
            cx.stop_propagation();
            return;
        }
        if self.git_review.is_some() {
            self.git_key(&ev.keystroke.key, ev.keystroke.modifiers.shift, cx);
            cx.stop_propagation();
            return;
        }
        // Story 115: edición en línea del nombre de una pestaña/terminal: su entrada (`NameInput`, con el foco) atiende todas
        // las teclas; ningún atajo debe actuar mientras tanto. Menú contextual de la pestaña: recibe todas las teclas.
        if self.renaming() {
            // Esc cancela SIEMPRE (tambien si la caja perdio el foco); el resto de teclas son de la caja.
            if ev.keystroke.key == "escape" {
                self.cancel_rename(true, cx);
                cx.stop_propagation();
            }
            return;
        }
        if self.tab_menu.is_some() {
            self.tab_menu_key(ev, window, cx);
            cx.stop_propagation();
            return;
        }
        // Story 67: con el desplegable «Ayuda» abierto recibe todas las teclas.
        if self.help_menu.is_some() {
            self.help_menu_key(ev, window, cx);
            cx.stop_propagation();
            return;
        }
        // Story 44: con el desplegable «Archivo» abierto recibe todas las teclas (nada llega al terminal ni a los atajos).
        if self.file_menu.is_some() {
            self.file_menu_key(ev, window, cx);
            cx.stop_propagation();
            return;
        }
        // Story 47: diálogo del árbol abierto (eliminar, reemplazar...): recibe todas las teclas.
        if let Some(t) = self
            .ws
            .tabs
            .get(self.ws.active)
            .and_then(|t| self.trees.get(&t.session))
            .cloned()
        {
            if t.read(cx).has_dialog() {
                t.update(cx, |t, cx| {
                    t.dialog_key(ev.keystroke.key.as_str(), ev.keystroke.modifiers.shift, cx)
                });
                cx.stop_propagation();
                return;
            }
        }
        // Story 34: diálogo del editor abierto (conflicto, salir sin guardar...): recibe todas las teclas.
        if let Some(v) = self
            .ws
            .tabs
            .get(self.ws.active)
            .and_then(|t| self.viewers.get(&t.session))
            .cloned()
        {
            if v.read(cx).has_dialog() {
                v.update(cx, |v, cx| {
                    v.dialog_key(ev.keystroke.key.as_str(), ev.keystroke.modifiers.shift, cx)
                });
                cx.stop_propagation();
                return;
            }
        }
        // Story 154: con el historial abierto recibe todas las teclas (salvo el texto, que llega por WM_CHAR/IME).
        if self.history.is_some() {
            if self.history_key(ev, cx) {
                cx.stop_propagation();
            }
            return;
        }
        // Story 156: diálogo de valor/confirmación de una plantilla de prompt: recibe todas las teclas.
        if self.ask.is_some() {
            if self.ask_key(ev, cx) {
                cx.stop_propagation();
            }
            return;
        }
        // Story 165 (FR-107): modales de envío múltiple y editor de cola.
        if self.send_to.is_some() {
            if self.send_to_key(ev, cx) {
                cx.stop_propagation();
            }
            return;
        }
        if self.queue_ed.is_some() {
            if self.queue_ed_key(ev, cx) {
                cx.stop_propagation();
            }
            return;
        }
        // Story 162: diálogo de confirmación/selección de panel de una tarea: recibe todas las teclas.
        if self.task_run.is_some() {
            if self.task_run_key(ev, cx) {
                cx.stop_propagation();
            }
            return;
        }
        // Story 163 (FR-111): modales de guardar y aplicar plantillas de layout.
        if self.layout_save.is_some() {
            if self.layout_save_key(ev, cx) {
                cx.stop_propagation();
            }
            return;
        }
        if self.layout_apply.is_some() {
            if self.layout_apply_key(ev, cx) {
                cx.stop_propagation();
            }
            return;
        }
        if let Some(p) = &self.palette {
            // Con la paleta abierta nada llega al terminal ni a los atajos: la paleta consume todo salvo las teclas de
            // TEXTO, cuyo texto llega por WM_CHAR/IME (y el terminal lo desvía a la paleta, ver `input_gate`).
            let v = p.view.clone();
            if v.update(cx, |v, cx| v.key(ev, cx)) {
                cx.stop_propagation();
            }
            return;
        }
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        if self.remote_key(ks, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.android_key(ks, cx) || self.avd_key(ks, cx) || self.mirror_key(ks, cx) {
            cx.stop_propagation();
            return;
        }
        // Android no toma el foco. Solo Esc sin modificadores cierra el panel,
        // una vez que los menús y diálogos han tenido prioridad.
        if ks.key == "escape" && !m.modified() && self.close_android(cx) {
            cx.stop_propagation();
            return;
        }
        // Story 105 (FR-84, AC4): zoom de fuente con Ctrl++ / Ctrl+= / Ctrl+- / Ctrl+0, desde cualquier foco. Se consume ANTES de
        // que la tecla llegue al terminal (`encode_key` mandaría Ctrl+0/Ctrl+- como bytes de control al programa) y antes de los
        // filtros de vista (Uso, manual, Panel): el zoom no actúa sobre un proyecto concreto. Ctrl+Alt es AltGr (texto): no cuenta.
        if m.control && !m.alt && !m.platform {
            if let Some(z) = crate::zoom::classify(ks.key.as_str(), ks.key_char.as_deref(), m.shift)
            {
                if crate::zoom::apply(z) {
                    cx.notify();
                    cx.refresh_windows();
                }
                cx.stop_propagation();
                return;
            }
        }
        // Story 44 (S81): Alt+F abre «Archivo» SOLO con el foco fuera del terminal; en el terminal sigue a readline
        // (`forward-word`) y no se consume.
        if ks.key == "f"
            && m.alt
            && !m.control
            && !m.shift
            && !m.platform
            && !self.terminal_focused(window, cx)
        {
            self.toggle_file_menu(window, cx);
            cx.stop_propagation();
            return;
        }
        // Story 67 (S127): Alt+H abre «Ayuda» SOLO con el foco fuera del terminal (en el terminal sigue a readline). Story 106
        // (S221): F1 también solo fuera del terminal; dentro llega al TUI (ESC O P: ayuda de vim, htop, mc…).
        if !(m.control || m.shift || m.platform)
            && ((ks.key == "h" && m.alt) || (ks.key == "f1" && !m.alt))
            && !self.terminal_focused(window, cx)
        {
            self.toggle_help_menu(window, cx);
            cx.stop_propagation();
            return;
        }
        // Story 115 (FR-91, S222): F2 renombra la pestaña SOLO con el foco fuera del terminal (allí llega al programa: mc, vim…)
        // y fuera del árbol (allí `F2` renombra el archivo; `tree.rename` en el registro). Con una vista especial abierta no hay
        // proyecto que renombrar.
        if ks.key == "f2"
            && !(m.control || m.alt || m.shift || m.platform)
            && !self.special()
            && !self.ws.tabs.is_empty()
            && !self.terminal_focused(window, cx)
            && !self
                .ws
                .tabs
                .get(self.ws.active)
                .and_then(|t| self.trees.get(&t.session))
                .is_some_and(|v| {
                    let v = v.read(cx);
                    v.focus_handle().is_focused(window) || v.is_editing()
                })
        {
            self.start_rename_tab(self.ws.active, window, cx);
            cx.stop_propagation();
            return;
        }
        // Story 64 (S122) / story 106: Ctrl+Shift+U abre/cierra «Uso de IA y trabajo» desde cualquier foco
        if ks.key == "u" && m.control && m.shift && !m.alt && !m.platform {
            self.toggle_usage(window, cx);
            cx.stop_propagation();
            return;
        }
        // Story 165 (FR-107, S324): Ctrl+Shift+Q abre «Enviar a…» desde cualquier foco (`global.send_to_sessions`).
        if ks.key == "q" && m.control && m.shift && !m.alt && !m.platform {
            self.open_send_to(window, cx);
            cx.stop_propagation();
            return;
        }
        if self.usage_active {
            if !m.control && !m.alt && !m.platform {
                match ks.key.as_str() {
                    "escape" => {
                        let cleared = self
                            .usage
                            .clone()
                            .is_some_and(|u| u.update(cx, |u, cx| u.escape(cx)));
                        if !cleared {
                            self.close_usage(cx);
                        }
                        cx.stop_propagation();
                        return;
                    }
                    k @ ("left" | "right") if !m.shift => {
                        if let Some(u) = self.usage.clone() {
                            u.update(cx, |u, cx| u.step_tab(if k == "left" { -1 } else { 1 }, cx));
                        }
                        cx.stop_propagation();
                        return;
                    }
                    _ => {}
                }
            }
            let nav = matches!(
                (ks.key.as_str(), m.shift),
                ("t", true)
                    | ("o", true)
                    | ("pageup", false)
                    | ("pagedown", false)
                    | ("tab", _)
                    | ("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9", false)
            );
            if !(m.control && !m.alt && !m.platform && nav) {
                return;
            }
        }
        // Story 67: con el manual abierto las teclas llegan a su visor (flechas, RePág/AvPág, Alt+Z, Esc); solo se admiten abrir
        // carpeta, el menú «Archivo» y cambiar de pestaña, como en la vista de uso.
        if self.manual_active {
            let nav = matches!(
                (ks.key.as_str(), m.shift),
                ("t", true)
                    | ("o", true)
                    | ("pageup", false)
                    | ("pagedown", false)
                    | ("tab", _)
                    | ("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9", false)
            );
            if !(m.control && !m.alt && !m.platform && nav) {
                return;
            }
        }
        // Story 140: con «Buscar» abierto las teclas llegan a su vista (campos, lista, Intro, Esc); solo se admiten abrir
        // carpeta, el menú «Archivo», cambiar de pestaña y volver a pulsar Ctrl+Shift+F (reenfoca el campo de texto).
        if self.search_active {
            let nav = matches!(
                (ks.key.as_str(), m.shift),
                ("t", true)
                    | ("o", true)
                    | ("f", true)
                    | ("pageup", false)
                    | ("pagedown", false)
                    | ("tab", _)
                    | ("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9", false)
            );
            if !(m.control && !m.alt && !m.platform && nav) {
                return;
            }
        }
        // El Panel admite la paleta de comandos globales y navegación, sin activar
        // los atajos de panel/árbol/cierre del proyecto oculto.
        if self.panel_active {
            if !m.control && !m.alt && !m.platform && self.panel_key(ks.key.as_str(), window, cx) {
                cx.stop_propagation();
                return;
            }
            let nav = matches!(
                (ks.key.as_str(), m.shift),
                ("t", true)
                    | ("o", true)
                    | ("p", true)
                    | ("pageup", false)
                    | ("pagedown", false)
                    | ("tab", _)
                    | ("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9", false)
            );
            if !(m.control && !m.alt && !m.platform && nav) {
                return;
            }
        }
        // Story 94 (QA D1): con una pestaña «abriendo…»/con error en el área principal, los atajos de proyecto (dividir,
        // cerrar panel, Ctrl+Shift+K, árbol, Claude…) actuarían sobre la pestaña activa que NO se está viendo. Solo se
        // admiten abrir carpeta, cambiar de pestaña y Ctrl+Shift+W (cierra la apertura).
        if self.opening_shown().is_some() {
            let nav = matches!(
                (ks.key.as_str(), m.shift),
                ("t", true)
                    | ("o", true)
                    | ("w", true)
                    | ("pageup", false)
                    | ("pagedown", false)
                    | ("tab", _)
                    | ("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9", false)
            );
            if !(m.control && !m.alt && !m.platform && nav) {
                return;
            }
        }
        // Alt+Shift+flechas: foco entre paneles (sin Ctrl: AltGr llega como Ctrl+Alt y no debe interceptarse).
        if m.alt && m.shift && !m.control && !m.platform {
            let d = match ks.key.as_str() {
                "left" => Some(Dir::Left),
                "right" => Some(Dir::Right),
                "up" => Some(Dir::Up),
                "down" => Some(Dir::Down),
                _ => None,
            };
            // con un solo panel no hay a dónde mover el foco: la combinación sigue a la PTY
            let multi = self
                .views
                .get(self.ws.active)
                .is_some_and(|tp| tp.layout.len() > 1);
            if let (Some(d), true) = (d, multi) {
                self.focus_dir(d, cx);
                cx.stop_propagation();
            }
            if d.is_some() {
                return;
            }
        }
        // Story 57 (S90): Ctrl+Alt+←/→ mueve el divisor con el foco FUERA del terminal (en el terminal sigue a la PTY).
        // AltGr llega como Ctrl+Alt: si la pulsación produjo un carácter es texto y nunca es un atajo (story 106, AC4).
        if m.control
            && m.alt
            && !m.platform
            && !self.special()
            && !agm_core::shortcuts::is_altgr_text(true, true, ks.key_char.as_deref())
        {
            let dir = match ks.key.as_str() {
                "left" => -1,
                "right" => 1,
                _ => 0,
            };
            if dir != 0 && self.divider_key(dir, m.shift, window, cx) {
                cx.stop_propagation();
                return;
            }
        }
        if !m.control || m.alt || m.platform {
            if let Some(idx) = self.match_task_shortcut(ks) {
                self.trigger_task(idx, window, cx);
                cx.stop_propagation();
            }
            return;
        }
        if let Some(idx) = self.match_task_shortcut(ks) {
            self.trigger_task(idx, window, cx);
            cx.stop_propagation();
            return;
        }
        let n = self.ws.tabs.len();
        let a = self.ws.active;
        let handled = match (ks.key.as_str(), m.shift) {
            ("t", true) => {
                self.pick_folder(false, window, cx);
                true
            }
            // Story 140 / 160 (FR-96 / FR-109): «Buscar en el proyecto» fuera del terminal; con el foco en el terminal
            // (y sin «Buscar» abierto) Ctrl+Shift+F pasa a `TermView` para buscar en el historial del terminal (AC4).
            ("f", true)
                if (n > 0 && self.cmd_ctx().has_project && !self.terminal_focused(window, cx))
                    || self.search_active =>
            {
                let prev = self.focus_kind(window, cx);
                self.open_search(prev, cx);
                true
            }
            // Story 44 (S81): menú «Archivo» desde cualquier foco (el terminal no usa Ctrl+Shift+O).
            ("o", true) => {
                self.toggle_file_menu(window, cx);
                true
            }
            // Story 106 (S221, R85): árbol con Ctrl+Shift+B desde cualquier foco (dentro del terminal también) y con Ctrl+B solo
            // fuera del terminal (dentro es readline `backward-char`). Ctrl+Shift+F abre la búsqueda global (story 140, más abajo):
            // no se consume.
            ("b", true) => {
                self.toggle_tree_key(window, cx);
                true
            }
            ("b", false) if !self.terminal_focused(window, cx) => {
                self.toggle_tree_key(window, cx);
                true
            }
            // Story 106 (S226): Ctrl+1…9 = proyecto N (global; Ctrl+Alt+dígito es AltGr y ya salió arriba). QA 106 (R85): con el
            // foco en el terminal solo se consume si el proyecto N existe; si no, la tecla sigue a la PTY (Ctrl+2/6/7 = NUL,
            // Ctrl+^ de vim, undo de readline; Ctrl+3/4/5/8 = ESC/FS/GS/DEL). Fuera del terminal no hay nadie más que la reciba.
            (d @ ("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9"), false) => {
                let i = d.parse::<usize>().map_or(usize::MAX, |d| d - 1);
                if i < n {
                    self.activate(i, cx);
                    true
                } else {
                    !self.terminal_focused(window, cx)
                }
            }
            // Ctrl+Shift+P (S38): buscar archivo por nombre, desde cualquier foco. Ctrl+P a secas solo abre la paleta si el
            // foco está FUERA del terminal (árbol/visor); con el foco en el terminal sigue a readline/claude (historial).
            // Sin modelo de árbol (arranque con `tree_hidden` y aún no mostrado) no hay índice de archivos: la tecla
            // NO se consume y sigue al terminal; tras mostrar el árbol una vez, la paleta funciona.
            // Story 108 (QA): la paleta de COMANDOS (Ctrl+Shift+P) no necesita árbol ni proyecto (Panel, Ajustes, sin modelo de
            // árbol): abre siempre con los comandos que no dependen del contexto.
            ("p", shift)
                if shift
                    || (n > 0
                        && self.cfg.tree.is_some()
                        && self
                            .ws
                            .tabs
                            .get(a)
                            .is_some_and(|t| self.trees.contains_key(&t.session))
                        && !self.terminal_focused(window, cx)) =>
            {
                // Story 108: Ctrl+Shift+P = comandos; Ctrl+P = archivos.
                self.open_palette_mode(shift, window, cx);
                true
            }
            // Story 156 (FR-106): selector de plantillas de prompt (`global.prompt_templates`, desde cualquier foco).
            ("i", true) => {
                self.open_prompt_picker(window, cx);
                true
            }
            ("w", true) => {
                self.close_active(cx);
                true
            }
            // Story 106: «H»/«J» sustituyen a «B»/«N» como alternativas (B pasa al árbol; N queda libre).
            ("d", true) | ("e", true) | ("h", true) | ("j", true) if n > 0 => {
                let axis = if matches!(ks.key.as_str(), "d" | "h") {
                    Axis::Horizontal
                } else {
                    Axis::Vertical
                };
                // S82: toda terminal nueva es un shell (también d/e); `claude` solo con «Abrir Claude aquí» (Ctrl+Shift+L).
                self.split_pane(axis, PaneKind::Bash, window, cx);
                true
            }
            ("l", true) if n > 0 => {
                self.open_claude_here(window, cx);
                true
            }
            // Story 154 (FR-105): historial de sesiones del proyecto activo, desde cualquier foco (libre en el terminal).
            ("a", true) if n > 0 && self.cmd_ctx().has_project => {
                self.open_history(window, cx);
                true
            }
            // Story 56 (FR-36): maximizar/restaurar el editor (si está abierto y enfocado o ya maximizado, incluso con 1
            // terminal) o el panel activo (con ≥ 2 terminales). Con un solo panel y sin visor en foco no se consume.
            ("m", true) if n > 0 && self.should_maximize_editor(window, cx) => {
                self.toggle_editor_maximize(cx);
                true
            }
            ("m", true) if n > 0 && self.views.get(a).is_some_and(|tp| tp.layout.len() > 1) => {
                self.toggle_maximize(cx);
                true
            }
            ("pageup", true) | ("pagedown", true)
                if n > 0 && self.views.get(a).is_some_and(|tp| tp.layout.len() > 1) =>
            {
                self.cycle_terminal(ks.key == "pagedown", cx);
                true
            }
            // Story 52 (FR-37): «Recuperar terminal» desde cualquier foco (libre: el terminal no usa Ctrl+Shift+R).
            ("r", true) => {
                self.recover_terminal(None, window, cx);
                true
            }
            ("x", true) if n > 0 => {
                if let Some(tp) = self.views.get(a) {
                    let id = tp.layout.focus();
                    // varios terminales: con la confirmación S42 (como «×»); el único se queda con su aviso
                    if tp.layout.len() > 1 {
                        self.request_close_pane(id, cx)
                    } else {
                        self.close_pane(id, cx)
                    }
                }
                true
            }
            ("k", true) if n > 0 => {
                self.request_detach(a, cx);
                true
            }
            ("left", true) if n > 1 => {
                self.move_tab(a, if a == 0 { n - 1 } else { a - 1 }, cx);
                true
            }
            ("right", true) if n > 1 => {
                self.move_tab(a, (a + 1) % n, cx);
                true
            }
            ("pageup", false) | ("tab", true) if n >= 1 => {
                self.cycle_tab(true, cx);
                true
            }
            ("pagedown", false) | ("tab", false) if n >= 1 => {
                self.cycle_tab(false, cx);
                true
            }
            _ => false,
        };
        if handled {
            cx.stop_propagation();
        }
    }
}
