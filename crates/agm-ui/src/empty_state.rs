//! Estados vacíos (story 24, FR-22; UX §5 y maqueta `Componentes`): columna centrada, sin tarjeta, con título, una frase
//! y una acción clara. Casos: sin proyectos, proyecto sin sesión, helper no instalado (con `scripts/install-helper.sh`) y
//! árbol vacío o ilegible (una línea `muted`).
//!
//! La acción es un [`ActionButton`]: hover y foco de teclado se animan con un `Motion` propio (≤ 150 ms, 0 con «reducir
//! animaciones»); mientras no hay animación en curso no pide ningún frame.
use crate::motion::{self, Motion};
use crate::theme::{self as th, ActiveTheme};
use agm_core::empty::{TreeState, INSTALL_HELPER, INSTALL_HOOKS};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::rc::Rc;
use std::time::Instant;

/// Acción de la banda de «sesión terminada» (la primera es la primaria y lleva el foco).
#[derive(Clone)]
pub struct BandAction {
    label: &'static str,
    run: Action,
}

impl BandAction {
    pub fn new(label: &'static str, run: Action) -> Self {
        BandAction { label, run }
    }
}

/// Qué estado vacío pintar.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::enum_variant_names)]
pub enum Empty {
    /// Sin pestañas: «Abre tu primer proyecto».
    NoProjects,
    /// Falta el helper en WSL.
    HelperMissing,
    /// El árbol no tiene entradas.
    TreeEmpty,
    /// El árbol no se puede leer.
    TreeUnreadable(String),
    /// Panel global sin ninguna sesión de Claude (story 29).
    NoSessions,
    /// Panel global: los hooks de AGCIA no están en `~/.claude/settings.json` (acción `install-hooks`, story 29).
    HooksMissing,
    /// Panel global: sin enlace con el helper (mensaje del origen).
    PanelUnavailable(String),
}

impl From<TreeState> for Empty {
    fn from(s: TreeState) -> Self {
        match s {
            TreeState::Empty => Empty::TreeEmpty,
            TreeState::HelperMissing => Empty::HelperMissing,
            TreeState::Unreadable(e) => Empty::TreeUnreadable(e),
        }
    }
}

/// Acción principal del estado vacío (se llama al pulsar el botón o Enter/Espacio con foco).
pub type Action = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Acción principal: borde y texto de acento.
    Primary,
    /// Acción secundaria: borde `strong`.
    Secondary,
}

/// Botón con hover y foco animados.
pub struct ActionButton {
    label: SharedString,
    kind: Kind,
    /// Si es `Some`, al pulsar copia este texto al portapapeles y el botón dice «Copiado».
    copy: Option<SharedString>,
    copied: bool,
    on_click: Option<Action>,
    hover: Motion,
    ring: Motion,
    focus: FocusHandle,
    /// El foco llegó con un clic del ratón: no se dibuja el anillo (solo para el foco de teclado o programático).
    mouse_focus: bool,
    /// Los botones de la misma banda, en orden: Tab/Shift+Tab ciclan entre ellos.
    peers: Vec<FocusHandle>,
}

impl ActionButton {
    fn new(
        label: &str,
        kind: Kind,
        copy: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let curve = cx.theme().motion.ease_out;
        let focus = cx.focus_handle();
        // El anillo se decide al pintar con el foco REAL (QA 24 D7: los callbacks de foco llegan un paso tarde y la modalidad
        // de entrada aún es la anterior); aquí solo se pide repintar al ganar o perder el foco.
        cx.on_focus_in(&focus, window, |_this, _w, cx| cx.notify())
            .detach();
        cx.on_focus_out(&focus, window, |this, _e, _w, cx| {
            this.mouse_focus = false;
            cx.notify();
        })
        .detach();
        // QA 24 D1: la acción principal toma el foco al aparecer (el terminal que lo tenía ya no se pinta); así Tab/Shift+Tab,
        // Enter y Espacio funcionan sin tocar el ratón.
        if kind == Kind::Primary {
            window.focus(&focus, cx);
        }
        ActionButton {
            label: label.to_string().into(),
            kind,
            copy: copy.map(|c| c.to_string().into()),
            copied: false,
            on_click: None,
            hover: Motion::new(0.0, curve),
            ring: Motion::new(0.0, curve),
            focus,
            mouse_focus: false,
            peers: Vec::new(),
        }
    }

    fn fire(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = &self.copy {
            cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
            self.copied = true;
            cx.notify();
        }
        if let Some(f) = self.on_click.clone() {
            f(window, cx);
        }
    }

    /// ¿Hay una animación en curso (hover o anillo de foco)? Es lo único que justifica pedir otro frame.
    pub fn animating(&self, now: Instant) -> bool {
        self.hover.active(now) || self.ring.active(now)
    }
}

impl Render for ActionButton {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let t = cx.theme();
        let c = th::color;
        // Anillo: el botón enfocado, salvo que el foco viniera de un clic. Animado (≤ `fast_ms`) y sin retraso: se evalúa aquí.
        let want = if self.focus.is_focused(window) && !self.mouse_focus {
            1.0
        } else {
            0.0
        };
        self.ring.retarget(want, now, t.motion.fast_ms);
        self.hover
            .retarget(self.hover.target(), now, t.motion.fast_ms);
        let (h, r) = (self.hover.value(now), self.ring.value(now));
        if self.animating(now) {
            motion::next_frame(window);
        }
        let (rest, over, border, text) = match self.kind {
            Kind::Primary => (
                c(t.bg.base),
                c(t.bg.raised),
                c(t.accent.base),
                c(t.accent.text),
            ),
            Kind::Secondary => (
                c(t.bg.raised),
                c(t.bg.overlay),
                c(t.border.strong),
                c(t.fg.primary),
            ),
        };
        let label = if self.copied {
            SharedString::from("Copiado")
        } else {
            self.label.clone()
        };
        th::text(
            div().id(SharedString::from(format!("accion-{}", self.label))),
            t.text.sm,
        )
        .font_weight(th::weight(t.text.md.weight))
        .flex()
        .flex_none()
        .items_center()
        .h(px(t.heights.button))
        .px(px(t.space.s3))
        .rounded(px(t.radii.md))
        .border(px(t.borders.hairline))
        .border_color(border)
        .bg(motion::mix(rest, over, h))
        .text_color(text)
        .cursor_pointer()
        .track_focus(&self.focus)
        .tab_index(0)
        .when(r > 0.0, |d| {
            d.shadow(vec![th::ring(c(t.focus).opacity(r), t.borders.marker)])
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _e: &MouseDownEvent, _w, _cx| this.mouse_focus = true),
        )
        .on_hover(cx.listener(|this, hovered: &bool, _w, cx| {
            this.hover.retarget(
                if *hovered { 1.0 } else { 0.0 },
                Instant::now(),
                cx.theme().motion.fast_ms,
            );
            cx.notify();
        }))
        .on_click(cx.listener(|this, _e: &ClickEvent, w, cx| this.fire(w, cx)))
        .on_key_down(cx.listener(|this, ev: &KeyDownEvent, w, cx| {
            match ev.keystroke.key.as_str() {
                "enter" | "space" => {
                    this.fire(w, cx);
                    cx.stop_propagation();
                }
                // GPUI no mueve el foco con Tab por sí solo: entre las acciones de la banda, a mano (Shift+Tab hacia atrás).
                "tab" => {
                    let n = this.peers.len();
                    if let Some(i) = this
                        .peers
                        .iter()
                        .position(|h| *h == this.focus)
                        .filter(|_| n > 1)
                    {
                        let next = if ev.keystroke.modifiers.shift {
                            (i + n - 1) % n
                        } else {
                            (i + 1) % n
                        };
                        w.focus(&this.peers[next], cx);
                    }
                    cx.stop_propagation();
                }
                _ => {}
            }
        }))
        .child(label)
    }
}

/// Botón con estado propio (vive mientras se pinte en frames consecutivos).
fn button<T: 'static>(
    id: &str,
    label: &str,
    kind: Kind,
    copy: Option<&str>,
    on_click: Option<Action>,
    window: &mut Window,
    cx: &mut Context<T>,
) -> Entity<ActionButton> {
    let b = window.use_keyed_state(SharedString::from(format!("{id}-boton")), cx, |w, cx| {
        ActionButton::new(label, kind, copy, w, cx)
    });
    b.update(cx, |b, _| b.on_click = on_click);
    b
}

/// Pinta el estado vacío `e`. `id` distingue el sitio (cada uno tiene sus botones y sus animaciones). `action` es la
/// acción principal (abrir carpeta, iniciar sesión); los estados sin acción la ignoran.
pub fn render<T: 'static>(
    e: &Empty,
    id: &str,
    action: Option<Action>,
    window: &mut Window,
    cx: &mut Context<T>,
) -> AnyElement {
    let t = cx.theme();
    let c = th::color;
    match e {
        Empty::TreeEmpty => line(t, "Carpeta vacía").into_any_element(),
        Empty::TreeUnreadable(why) => {
            line(t, &format!("No se puede leer la carpeta: {why}")).into_any_element()
        }
        _ => {
            let column = div()
                .flex()
                .flex_col()
                .items_center()
                .text_center()
                .gap(px(t.space.s3))
                .w_full()
                .max_w(px(t.empty.column))
                .px(px(t.space.s3));
            let title = |s: &str| {
                th::text(div(), t.text.lg)
                    .text_color(c(t.fg.primary))
                    .child(s.to_string())
            };
            let sentence = |s: &str| {
                th::text(div(), t.text.sm)
                    .text_color(c(t.fg.secondary))
                    .child(s.to_string())
            };
            let body = match e {
                Empty::NoProjects => {
                    let go = button(
                        id,
                        "Abrir carpeta…",
                        Kind::Primary,
                        None,
                        action,
                        window,
                        cx,
                    );
                    column
                        .child(mark(t))
                        .child(title("Abre tu primer proyecto"))
                        .child(sentence("Una carpeta de Windows o de WSL. Sus terminales sobreviven al cerrar la ventana."))
                        .child(
                            div().flex().flex_row().items_center().gap(px(t.space.s2)).child(go).child(
                                th::text(div(), t.text.xs).font_family(crate::fonts::terminal_family()).text_color(c(t.fg.muted)).child(agm_core::shortcuts::effective(agm_core::shortcuts::OPEN_FOLDER)),
                            ),
                        )
                }
                Empty::HelperMissing => {
                    let copy = button(
                        id,
                        "Copiar",
                        Kind::Secondary,
                        Some(INSTALL_HELPER),
                        None,
                        window,
                        cx,
                    );
                    column
                        .child(title("Falta el helper en WSL"))
                        .child(sentence("El árbol y el visor de WSL lo necesitan. Instálalo desde la carpeta del repositorio:"))
                        .child(
                            th::text(div(), t.text.sm)
                                .font_family(crate::fonts::terminal_family())
                                .text_color(c(t.fg.primary))
                                .px(px(t.space.s3))
                                .py(px(t.space.s2))
                                .rounded(px(t.radii.md))
                                .border(px(t.borders.hairline))
                                .border_color(c(t.border.default))
                                .bg(c(t.bg.raised))
                                .child(INSTALL_HELPER),
                        )
                        .child(copy)
                }
                Empty::NoSessions => {
                    let again = button(id, "Actualizar", Kind::Secondary, None, action, window, cx);
                    column
                        .child(title("Sin sesiones activas"))
                        .child(sentence("Cuando una sesión de agente (Claude, Antigravity, Codex, OpenCode o Gemini) empiece en uno de los proyectos abiertos, aparecerá aquí con su estado."))
                        .child(again)
                }
                Empty::HooksMissing => {
                    let copy = button(
                        id,
                        "Copiar",
                        Kind::Secondary,
                        Some(INSTALL_HOOKS),
                        None,
                        window,
                        cx,
                    );
                    let again = button(
                        &format!("{id}-de-nuevo"),
                        "Volver a comprobar",
                        Kind::Primary,
                        None,
                        action,
                        window,
                        cx,
                    );
                    column
                        .child(title("Faltan los hooks de AGCIA"))
                        .child(sentence("Sin ellos el panel no sabe qué hace cada sesión (Claude, Antigravity, Codex, OpenCode o Gemini). Instálalos con este comando y vuelve a comprobar:"))
                        .child(
                            th::text(div(), t.text.sm)
                                .font_family(crate::fonts::terminal_family())
                                .text_color(c(t.fg.primary))
                                .px(px(t.space.s3))
                                .py(px(t.space.s2))
                                .rounded(px(t.radii.md))
                                .border(px(t.borders.hairline))
                                .border_color(c(t.border.default))
                                .bg(c(t.bg.raised))
                                .child(INSTALL_HOOKS),
                        )
                        .child(div().flex().flex_row().items_center().gap(px(t.space.s2)).child(again).child(copy))
                }
                Empty::PanelUnavailable(why) => column
                    .child(title("El panel no puede ver las sesiones"))
                    .child(sentence(why)),
                Empty::TreeEmpty | Empty::TreeUnreadable(_) => column,
            };
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(body)
                .into_any_element()
        }
    }
}

/// Story 94 (FR-71): estado de una apertura de proyecto en curso (`error = None`: «Abriendo…», solo «Cerrar») o fallida
/// («Reintentar» primaria y «Cerrar»). Sin animaciones propias: no pide frames mientras espera.
pub fn render_opening<T: 'static>(
    path: &str,
    error: Option<&str>,
    id: &str,
    retry: Action,
    close: Action,
    window: &mut Window,
    cx: &mut Context<T>,
) -> AnyElement {
    let t = cx.theme();
    let c = th::color;
    let closer = button(
        &format!("{id}-cerrar"),
        if error.is_some() {
            "Cerrar"
        } else {
            "Cancelar"
        },
        Kind::Secondary,
        None,
        Some(close),
        window,
        cx,
    );
    let mut row = div().flex().flex_row().items_center().gap(px(t.space.s2));
    if error.is_some() {
        row = row.child(button(
            &format!("{id}-reintentar"),
            "Reintentar",
            Kind::Primary,
            None,
            Some(retry),
            window,
            cx,
        ));
    }
    row = row.child(closer);
    let column = div()
        .flex()
        .flex_col()
        .items_center()
        .text_center()
        .gap(px(t.space.s3))
        .w_full()
        .max_w(px(t.empty.column))
        .px(px(t.space.s3))
        .child(
            th::text(div(), t.text.lg)
                .text_color(c(if error.is_some() {
                    t.status.warn.fg
                } else {
                    t.fg.primary
                }))
                .child(if error.is_some() {
                    "No se pudo abrir la carpeta"
                } else {
                    "Abriendo…"
                }),
        )
        .child(
            th::text(div(), t.text.sm)
                .font_family(crate::fonts::terminal_family())
                .text_color(c(t.fg.secondary))
                .child(path.to_string()),
        )
        .children(error.map(|e| {
            th::text(div(), t.text.sm)
                .text_color(c(t.fg.secondary))
                .child(e.to_string())
        }))
        .child(row);
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(column)
        .into_any_element()
}

/// Una línea `muted` (árbol vacío o ilegible).
fn line(t: &agm_theme::Theme, s: &str) -> Div {
    th::text(div(), t.text.sm)
        .px(px(t.space.s2))
        .py(px(t.space.s2))
        .text_color(th::color(t.fg.muted))
        .child(s.to_string())
}

/// Marca «<A>» de 48 px: los corchetes en `muted`, la A en acento (maqueta `Componentes`, sin ilustraciones).
fn mark(t: &agm_theme::Theme) -> Div {
    let c = th::color;
    div()
        .flex()
        .flex_row()
        .items_center()
        .font_family(crate::fonts::terminal_family())
        .font_weight(th::weight(t.text.xl.weight))
        .text_size(px(t.empty.mark))
        .line_height(px(t.empty.mark + t.space.s2))
        .child(div().text_color(c(t.fg.muted)).child("<"))
        .child(div().text_color(c(t.accent.base)).child("A"))
        .child(div().text_color(c(t.fg.muted)).child(">"))
}

/// Banda inferior de un panel sin sesión (QA 24 D3/D5): el terminal con su última salida queda arriba; aquí van el
/// mensaje y las acciones. Sin acciones solo muestra el mensaje.
pub fn ended_band<T: 'static>(
    why: &str,
    id: &str,
    actions: Vec<BandAction>,
    window: &mut Window,
    cx: &mut Context<T>,
) -> AnyElement {
    let t = cx.theme();
    let c = th::color;
    let buttons: Vec<Entity<ActionButton>> = actions
        .into_iter()
        .enumerate()
        .map(|(i, a)| {
            button(
                &format!("{id}-{}", a.label),
                a.label,
                if i == 0 {
                    Kind::Primary
                } else {
                    Kind::Secondary
                },
                None,
                Some(a.run),
                window,
                cx,
            )
        })
        .collect();
    let handles: Vec<FocusHandle> = buttons.iter().map(|b| b.read(cx).focus.clone()).collect();
    for b in &buttons {
        b.update(cx, |b, _| b.peers = handles.clone());
    }
    th::text(div(), t.text.sm)
        .flex_none()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(t.space.s3))
        .px(px(t.space.s3))
        .py(px(t.space.s2))
        .bg(c(t.bg.surface))
        .border_t(px(t.borders.hairline))
        .border_color(c(t.border.subtle))
        .text_color(c(t.fg.secondary))
        .child(div().min_w_0().overflow_hidden().child(why.to_string()))
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .max_w_full()
                .justify_end()
                .flex_none()
                .gap(px(t.space.s2))
                .children(buttons),
        )
        .into_any_element()
}
