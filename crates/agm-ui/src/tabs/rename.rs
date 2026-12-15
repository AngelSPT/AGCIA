//! Story 115 (FR-91, S222): renombrar y colorear pestañas de proyecto y renombrar/renumerar terminales.
//!
//! Todo es ETIQUETA persistida en `state.json` (`TabState.name/color`, `PaneState.label/num`): ni la sesión tmux ni el
//! proyecto cambian jamás (AC3). La edición es EN LÍNEA con la entrada de nombre del árbol (`NameInput`: texto por
//! `EntityInputHandler`, Enter confirma, Esc cancela, perder el foco descarta): sin temporizadores. El menú de la
//! pestaña (clic derecho) ofrece renombrar, restablecer el nombre y los 8 colores del tema (`Theme::tab_colors`).
use super::*;
use crate::tree_view::name_input::{NameEvent, NameInput};
use agm_core::layout::PaneId;
use agm_core::state::{sanitize_label, MAX_LABEL_CHARS, TAB_COLORS};

/// Qué se está renombrando (la pestaña se identifica por su sesión: los índices cambian al mover o cerrar pestañas).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum RenameTarget {
    Tab(String),
    Pane(String, PaneId),
}

/// Edición en curso. Soltarla (Enter, Esc, perder el foco) suelta la suscripción; la entrada se destruye con ella.
pub(super) struct Rename {
    pub target: RenameTarget,
    pub input: Entity<NameInput>,
    prev_focus: Restore,
    _sub: Subscription,
}

/// Filas del menú de la pestaña.
const ROW_RENAME: usize = 0;
const ROW_RESET: usize = 1;
const ROW_COLOR: usize = 2;
const ROWS: usize = 3;

/// Menú contextual de la pestaña (clic derecho). Soltarlo suelta su `ModalGuard`: el terminal vuelve a recibir texto.
pub(super) struct TabMenu {
    session: String,
    at: Point<Pixels>,
    row: usize,
    /// Color resaltado en la fila de colores: `0..TAB_COLORS` o `TAB_COLORS` = «sin color».
    color: usize,
    prev_focus: Restore,
    _guard: ModalGuard,
}

/// Nombres de los colores (para el tooltip y el log; el color real sale del tema).
pub(super) const COLOR_NAMES: [&str; TAB_COLORS] = [
    "Rojo", "Naranja", "Amarillo", "Verde", "Turquesa", "Azul", "Violeta", "Rosa",
];

impl WorkspaceView {
    fn tab_index(&self, session: &str) -> Option<usize> {
        self.ws.tabs.iter().position(|t| t.session == session)
    }

    /// Validador de la entrada de nombre: texto con contenido y de hasta `MAX_LABEL_CHARS` caracteres.
    fn name_validator() -> crate::tree_view::name_input::Validator {
        Box::new(|n| {
            if n.chars().count() > MAX_LABEL_CHARS {
                Err(format!("Máximo {MAX_LABEL_CHARS} caracteres"))
            } else if sanitize_label(n).is_none() {
                Err("El nombre no puede estar vacío".into())
            } else {
                Ok(())
            }
        })
    }

    fn begin_rename(
        &mut self,
        target: RenameTarget,
        initial: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.confirm.is_some() {
            return;
        }
        self.palette = None;
        self.file_menu = None;
        self.help_menu = None;
        let prev_focus = self
            .tab_menu
            .take()
            .map(|m| m.prev_focus)
            .or(self.rename.take().map(|r| r.prev_focus))
            .unwrap_or_else(|| self.focus_kind(window, cx));
        // D1 (QA 115): el doble clic llega tras `activate`, que deja `focus_pending` para devolver el foco al terminal en el
        // siguiente render y pisaba el de la caja. La edicion lo consume y reclama el foco ella misma.
        self.focus_pending = false;
        self.rename_focus = true;
        let end = initial.len();
        let input =
            cx.new(|cx| NameInput::new(initial, 0..end, Self::name_validator(), window, cx));
        let sub = cx.subscribe_in(&input, window, |this, _i, ev: &NameEvent, w, cx| {
            this.rename_done(ev, w, cx)
        });
        self.rename = Some(Rename {
            target,
            input,
            prev_focus,
            _sub: sub,
        });
        cx.notify();
    }

    /// Renombrar la pestaña `i` (doble clic, `F2`, menú de la pestaña, paleta).
    pub(super) fn start_rename_tab(
        &mut self,
        i: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.ws.tabs.get(i) else {
            return;
        };
        let (session, initial) = (tab.session.clone(), title(tab));
        (self.cfg.log)(format!("pestaña {i}: renombrar (en línea)"));
        self.begin_rename(RenameTarget::Tab(session), &initial, window, cx);
    }

    /// Renombrar/renumerar el terminal `id` de la pestaña activa (doble clic en su fila, paleta).
    pub(crate) fn start_rename_pane(
        &mut self,
        id: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let a = self.ws.active;
        let (Some(tab), Some(tp)) = (self.ws.tabs.get(a), self.views.get(a)) else {
            return;
        };
        let Some(p) = tp.panes.get(&id) else { return };
        let initial = agm_core::names::pane_label(p.kind, &p.session, p.label.as_deref(), p.num);
        let target = RenameTarget::Pane(tab.session.clone(), id);
        (self.cfg.log)(format!("terminal {id}: renombrar (en línea)"));
        self.begin_rename(target, &initial, window, cx);
    }

    /// Renombrar el terminal con el foco (comando de la paleta).
    pub(super) fn start_rename_focused_pane(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self.views.get(self.ws.active).map(|tp| tp.layout.focus()) {
            self.start_rename_pane(id, window, cx);
        }
    }

    /// Entrada del árbol de archivos u otra edición de nombre abierta: `F2` no debe abrir otra.
    pub(super) fn renaming(&self) -> bool {
        self.rename.is_some()
    }

    /// Cancela la edicion sin tocar nada (Esc o clic fuera aunque la caja haya perdido el foco: nunca queda colgada).
    pub(super) fn cancel_rename(&mut self, restore: bool, cx: &mut Context<Self>) {
        if let Some(r) = self.rename.take() {
            self.rename_focus = false;
            if restore {
                self.restore = r.prev_focus;
                self.focus_pending = true;
                self.focus_now(r.prev_focus, cx);
            }
            cx.notify();
        }
    }

    /// Entrega el foco a la caja si lo pidio el inicio de la edicion (lo llama el render).
    pub(super) fn focus_rename_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.rename_focus {
            return;
        }
        self.rename_focus = false;
        if let Some(r) = &self.rename {
            let h = r.input.read(cx).focus_handle();
            h.focus(window, cx);
        }
    }

    /// Enter / Esc / perder el foco. Enter guarda (y vuelve el foco a donde estaba); Esc cancela sin tocar nada.
    fn rename_done(&mut self, ev: &NameEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.rename.take() else {
            return;
        };
        self.rename_focus = false;
        if let NameEvent::Submit(text) = ev {
            match &r.target {
                RenameTarget::Tab(session) => self.apply_tab_name(session, text),
                RenameTarget::Pane(session, id) => self.apply_pane_name(session, *id, text),
            }
            self.save_now();
        }
        // Enter y Esc devuelven el foco; perderlo por un clic en otra parte (`Dismiss`) no lo roba.
        if !matches!(ev, NameEvent::Dismiss) {
            self.restore = r.prev_focus;
            self.focus_pending = true;
            self.focus_now(r.prev_focus, cx);
        }
        let _ = window;
        cx.notify();
    }

    pub(super) fn apply_tab_name(&mut self, session: &str, text: &str) {
        let Some(i) = self.tab_index(session) else {
            return;
        };
        let tab = &mut self.ws.tabs[i];
        // el nombre del proyecto equivale a «sin nombre propio»
        tab.name = sanitize_label(text).filter(|n| *n != tab.project);
        (self.cfg.log)(format!("pestaña {i}: nombre = {:?}", tab.name));
    }

    pub(super) fn apply_pane_name(&mut self, session: &str, id: PaneId, text: &str) {
        let Some(i) = self.tab_index(session) else {
            return;
        };
        let Some(p) = self.views.get_mut(i).and_then(|tp| tp.panes.get_mut(&id)) else {
            return;
        };
        let (label, num) = agm_core::names::parse_pane_edit(p.kind, &p.session, text);
        p.label = label;
        p.num = num;
        (self.cfg.log)(format!(
            "terminal {id}: etiqueta = {:?} num = {:?} (sesión tmux {} sin cambios)",
            p.label, p.num, p.session
        ));
    }

    /// Color de la pestaña `i` (`None` = sin color). Un índice fuera de los 8 tokens del tema se ignora.
    pub(super) fn set_tab_color(&mut self, i: usize, color: Option<u8>, cx: &mut Context<Self>) {
        if color.is_some_and(|c| usize::from(c) >= TAB_COLORS) {
            return;
        }
        if let Some(t) = self.ws.tabs.get_mut(i) {
            t.color = color;
            (self.cfg.log)(format!("pestaña {i}: color = {color:?}"));
            self.save_now();
            cx.notify();
        }
    }

    /// Restablece el nombre de la pestaña `i` al del proyecto.
    fn reset_tab_name(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(t) = self.ws.tabs.get_mut(i) {
            t.name = None;
            self.save_now();
            cx.notify();
        }
    }

    // ------------------------------------------------------------------ menú de la pestaña

    pub(super) fn open_tab_menu(
        &mut self,
        i: usize,
        at: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.ws.tabs.get(i) else {
            return;
        };
        if self.confirm.is_some() {
            return;
        }
        self.palette = None;
        self.file_menu = None;
        self.help_menu = None;
        self.rename = None;
        let prev_focus = self
            .tab_menu
            .take()
            .map(|m| m.prev_focus)
            .unwrap_or_else(|| self.focus_kind(window, cx));
        let color = tab.color.map_or(TAB_COLORS, usize::from);
        (self.cfg.log)(format!("pestaña {i}: menú contextual abierto"));
        self.menu_motion = crate::motion::entrance_motion(cx.theme());
        self.tab_menu = Some(TabMenu {
            session: tab.session.clone(),
            at,
            row: ROW_RENAME,
            color,
            prev_focus,
            _guard: self.gate.block(),
        });
        cx.notify();
    }

    pub(super) fn close_tab_menu(&mut self, restore: bool, cx: &mut Context<Self>) {
        if let Some(m) = self.tab_menu.take() {
            if restore {
                self.restore = m.prev_focus;
                self.focus_pending = true;
                self.focus_now(m.prev_focus, cx);
            }
            cx.notify();
        }
    }

    fn tab_menu_enabled(&self, row: usize) -> bool {
        match (row, &self.tab_menu) {
            (ROW_RESET, Some(m)) => self
                .tab_index(&m.session)
                .and_then(|i| self.ws.tabs.get(i))
                .is_some_and(|t| t.name.is_some()),
            _ => true,
        }
    }

    fn tab_menu_step(&mut self, dir: isize) {
        let Some(row) = self.tab_menu.as_ref().map(|m| m.row) else {
            return;
        };
        let mut r = row as isize;
        for _ in 0..ROWS {
            r = (r + dir).rem_euclid(ROWS as isize);
            if self.tab_menu_enabled(r as usize) {
                break;
            }
        }
        if let Some(m) = self.tab_menu.as_mut() {
            m.row = r as usize;
        }
    }

    /// Ejecuta una fila (Enter o clic). `color` = el color pedido en la fila de colores.
    fn tab_menu_run(
        &mut self,
        row: usize,
        color: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.tab_menu.as_ref().map(|m| m.session.clone()) else {
            return;
        };
        let Some(i) = self.tab_index(&session) else {
            return self.close_tab_menu(true, cx);
        };
        match row {
            ROW_RENAME => self.start_rename_tab(i, window, cx),
            ROW_RESET if self.tab_menu_enabled(ROW_RESET) => {
                self.close_tab_menu(true, cx);
                self.reset_tab_name(i, cx);
            }
            ROW_COLOR => {
                let c = color
                    .or(self.tab_menu.as_ref().map(|m| m.color))
                    .unwrap_or(TAB_COLORS);
                self.close_tab_menu(true, cx);
                self.set_tab_color(i, (c < TAB_COLORS).then_some(c as u8), cx);
            }
            _ => {}
        }
    }

    pub(super) fn tab_menu_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        if m.control || m.alt || m.platform {
            return;
        }
        match ks.key.as_str() {
            "escape" => self.close_tab_menu(true, cx),
            "up" => self.tab_menu_step(-1),
            "down" | "tab" => self.tab_menu_step(1),
            "left" | "right" => {
                let d = if ks.key == "left" { -1isize } else { 1 };
                if let Some(menu) = self.tab_menu.as_mut().filter(|m| m.row == ROW_COLOR) {
                    menu.color =
                        (menu.color as isize + d).rem_euclid(TAB_COLORS as isize + 1) as usize;
                }
            }
            "enter" | "space" => {
                let row = self.tab_menu.as_ref().map_or(ROW_RENAME, |m| m.row);
                self.tab_menu_run(row, None, window, cx)
            }
            "f2" => {
                let row = ROW_RENAME;
                self.tab_menu_run(row, None, window, cx)
            }
            _ => {}
        }
        cx.notify();
    }

    /// Menú contextual de la pestaña: mismo estilo que los desplegables (`bg.overlay`, borde `default`, sombra `level1`).
    pub(super) fn render_tab_menu(
        &self,
        menu_v: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let menu = self.tab_menu.as_ref()?;
        let t = cx.theme();
        let c = th::color;
        let row_base = |id: &'static str, row: usize, on: bool, enabled: bool| {
            th::text(div(), t.text.base)
                .id(id)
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
                .when(enabled, |d| d.cursor_pointer())
                .when(on, |d| {
                    d.bg(c(t.selection))
                        .border_l(px(t.borders.marker))
                        .border_color(c(t.accent.base))
                })
                .text_color(c(if !enabled {
                    t.fg.muted
                } else if on {
                    t.fg.primary
                } else {
                    t.fg.secondary
                }))
                .when(enabled, |d| {
                    d.on_hover(cx.listener(move |this, h: &bool, _w, cx| {
                        if *h {
                            if let Some(m) = this.tab_menu.as_mut() {
                                if m.row != row {
                                    m.row = row;
                                    cx.notify();
                                }
                            }
                        }
                    }))
                })
        };
        let text_row = |id: &'static str, row: usize, label: &'static str, hint: Option<String>| {
            let enabled = self.tab_menu_enabled(row);
            row_base(id, row, menu.row == row, enabled)
                .when(enabled, |d| {
                    d.on_click(cx.listener(move |this, _e: &ClickEvent, w, cx| {
                        this.tab_menu_run(row, None, w, cx)
                    }))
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
        };
        let on_colors = menu.row == ROW_COLOR;
        let swatches = (0..=TAB_COLORS).map(|k| {
            let none = k == TAB_COLORS;
            let sel = menu.color == k;
            let side = t.widths.icon;
            th::text(div(), t.text.xs)
                .id(("pestana-color", k))
                .flex_none()
                .size(px(side))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .border(px(t.borders.marker))
                .border_color(c(if sel && on_colors {
                    t.fg.primary
                } else if none {
                    t.border.strong
                } else {
                    t.bg.overlay
                }))
                .when(!none, |d| d.bg(c(t.tab_colors[k])))
                .when(none, |d| d.text_color(c(t.fg.muted)).child("×"))
                .tooltip(move |_w, cx| {
                    let name = if none { "Sin color" } else { COLOR_NAMES[k] };
                    cx.new(|_| DragGhost(name.to_string())).into()
                })
                .on_click(cx.listener(move |this, _e: &ClickEvent, w, cx| {
                    this.tab_menu_run(ROW_COLOR, Some(k), w, cx)
                }))
        });
        let colors_row = row_base("pestana-menu-colores", ROW_COLOR, on_colors, true)
            .child(div().flex_none().child("Color"))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_end()
                    .gap(px(t.space.s2))
                    .children(swatches),
            );
        let el = div()
            .id("pestana-menu")
            .w(px(t.widths.ctx_menu))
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
                d.opacity(menu_v)
                    .mt(px(crate::motion::slide_offset(menu_v, t.space.s1)))
            })
            .on_any_mouse_down(|_e, _w, cx| cx.stop_propagation())
            .child(text_row(
                "pestana-menu-renombrar",
                ROW_RENAME,
                "Renombrar",
                Some(agm_core::shortcuts::effective(
                    agm_core::shortcuts::RENAME_TAB,
                )),
            ))
            .child(text_row(
                "pestana-menu-restablecer",
                ROW_RESET,
                "Restablecer nombre",
                None,
            ))
            .child(colors_row);
        Some(
            deferred(
                anchored()
                    .position(menu.at)
                    .snap_to_window_with_margin(px(t.space.s2))
                    .child(el),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }
}
