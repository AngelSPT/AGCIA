//! Panel global (story 29, FR-12/24; maqueta aprobada `brand/canvas/Panel.dc.html`, S43/S46): pestaña fija «Panel» con una
//! tarjeta por proyecto abierto y, debajo, las sesiones «externas» (fuera de los proyectos abiertos).
//!
//! - Cada estado es **glifo + texto + color** `status.*` (el color nunca va solo); «trabajando» es un glifo ESTÁTICO con la hora
//!   de inicio absoluta (S35): ni contadores, ni pulsos, ni temporizadores.
//! - «Esperando permiso» va en beige (`status.waiting`): barra izquierda de 2 px en la tarjeta y, dentro, la **bandeja** (story 30,
//!   FR-13): herramienta y comando como TEXTO PLANO (nunca se interpola en nada), hora absoluta del pedido y los botones
//!   Denegar y Permitir. Una decisión solo sale de un clic del ratón en uno de ellos: no hay botón por defecto, ni Intro/Espacio,
//!   ni atajo, ni tiempo agotado que decida. Pasados 55 s (o si el envío falla) la petición muestra «Responde en el terminal» y
//!   el botón «Ir al terminal ›» (el diálogo de `claude` sigue vivo desde el primer instante).
//! - Clic en una tarjeta o fila = `Command::Focus` (pestaña del proyecto y su panel `claude`); Arriba/Abajo/Intro lo hacen
//!   con teclado.
//! - Sin sesiones o sin hooks: estados vacíos (`empty_state`) con la acción `install-hooks`.
//!
//! La lógica de orden y recuentos es pura ([`order_cards`], [`targets`], [`summary_counts`]) y se prueba sin ventana.
use crate::action_icon::{button, glyph, Icon};
use crate::empty_state::{self, Action, Empty};
use crate::tabs::WorkspaceView;
use crate::theme::{self as th, ActiveTheme};
use agm_core::clock::{hhmm, hhmmss};
use agm_core::panel::{Pending, ProjectView, SessionState, SessionView, Snapshot};
use agm_core::panel_driver::Decision;
use agm_core::panel_driver::{HooksState, Link, PanelStatus};
use agm_theme::Theme;
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Insignia de `agf` de la tarjeta: `Unknown` = aún no se ha leído (el árbol de esa pestaña no se ha creado).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Badge {
    Unknown,
    /// El proyecto no tiene `PROJECT-STATE.md` reconocible.
    None,
    Label(String),
}

/// Tope de la etiqueta de la insignia en origen (FR-31): el resto lo recorta la elipsis y lo muestra el tooltip.
pub const BADGE_MAX_CHARS: usize = 200;

impl Badge {
    /// Insignia con etiqueta, cortada a [`BADGE_MAX_CHARS`] caracteres.
    pub fn label(l: impl Into<String>) -> Badge {
        Badge::Label(l.into().chars().take(BADGE_MAX_CHARS).collect())
    }
}

/// Lo que pinta una tarjeta de proyecto.
#[derive(Clone, Debug)]
pub struct CardData {
    /// `ProjectRoot::id` (la sesión tmux de la pestaña).
    pub project: String,
    pub name: String,
    /// Ruta tal como la eligió el usuario.
    pub path: String,
    pub branch: Option<String>,
    pub badge: Badge,
    pub view: Option<ProjectView>,
}

impl CardData {
    fn live(&self) -> Vec<&SessionView> {
        self.view.iter().flat_map(|v| v.live()).collect()
    }
    fn rank(&self) -> u8 {
        self.view
            .as_ref()
            .and_then(|v| v.state)
            .map_or(0, |s| s.rank() + 1)
    }
}

/// Resumen de la cola de una sesión para pintar su botón en el Panel (story 165).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QueueBadge {
    pub len: usize,
    pub paused: bool,
    pub in_flight: bool,
    pub unconfirmed: bool,
}

/// Todo lo que necesita el panel para pintarse.
pub struct PanelData {
    pub cards: Vec<CardData>,
    pub external: Vec<SessionView>,
    pub status: PanelStatus,
    /// Índice (en [`targets`]) de la fila seleccionada con el teclado.
    pub selected: Option<usize>,
    /// Story 70 (S141/S153): desplazamiento del cuerpo y su barra (los guarda el espacio de trabajo entre fotogramas).
    pub scroll: PanelScroll,
    /// Story 165 (FR-107): sesiones marcadas con casilla para «Enviar a…».
    pub checked: HashSet<String>,
    /// Story 165 (FR-107): estado de cola por `session_id`.
    pub queues: HashMap<String, QueueBadge>,
    /// ¿Hay helper embebido para ofrecer «Instalar hooks»?
    pub can_install_hooks: bool,
}

/// Acciones de cola y envío múltiple desde el Panel (story 165).
pub struct QueueActions {
    pub toggle_check: ExtAct,
    pub open_send: Action,
    pub open_queue: ExtAct,
    pub install_hooks: Action,
}

/// Rótulo del chip/botón de cola de una fila del Panel.
pub fn queue_badge_label(q: Option<QueueBadge>, hooks_ok: bool) -> String {
    match q {
        Some(b) if b.unconfirmed => format!("Cola ({} · Sin confirmar)", b.len),
        Some(b) if b.len > 0 && !hooks_ok => format!("Cola ({} · deshab.)", b.len),
        Some(b) if b.len > 0 && b.paused => format!("Cola ({} · pausa)", b.len),
        Some(b) if b.len > 0 && b.in_flight => format!("Cola ({} · envío)", b.len),
        Some(b) if b.len > 0 => format!("Cola ({})", b.len),
        _ => "Cola".to_string(),
    }
}

/// Cuántas sesiones marcadas siguen vivas en las tarjetas del Panel.
pub fn checked_live_count(cards: &[CardData], checked: &HashSet<String>) -> usize {
    cards
        .iter()
        .flat_map(|c| c.live())
        .filter(|s| checked.contains(&s.session_id))
        .count()
}

/// Desplazamiento del Panel y estado de su barra; clonar es barato (comparten estado).
#[derive(Clone)]
pub struct PanelScroll {
    handle: ScrollHandle,
    bar: crate::scrollbar::ScrollbarState,
}

impl PanelScroll {
    pub fn new(cx: &App) -> Self {
        PanelScroll {
            handle: ScrollHandle::new(),
            bar: crate::scrollbar::ScrollbarState::new(cx),
        }
    }
}

/// Ir a un proyecto y, si se conoce, a una de sus sesiones (`Command::Focus{project, session}`).
pub type Go = Rc<dyn Fn(&str, Option<&str>, &mut Window, &mut App)>;

/// Decidir una petición pendiente `(sesión de Claude, seq, decisión)`. Solo se invoca desde el clic en Permitir/Denegar.
pub type Decide = Rc<dyn Fn(&str, u64, Decision, &mut Window, &mut App)>;

/// Acciones de las filas externas (story 45, FR-34): `Abrir(cwd)` = `open_or_focus` de esa carpeta (pestaña con shell; al existir,
/// el modelo reasigna la sesión a su tarjeta) y `Descartar(session_id)` = ocultar la fila (local, S77).
pub type ExtAct = Rc<dyn Fn(&str, &mut Window, &mut App)>;

/// Orden de las tarjetas: estado más urgente primero (permiso, error, espera, trabajando, terminado), luego por nombre; los
/// proyectos sin sesiones al final.
pub fn order_cards(cards: &mut [CardData]) {
    cards.sort_by(|a, b| {
        b.rank()
            .cmp(&a.rank())
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.project.cmp(&b.project))
    });
}

/// Destinos de navegación por teclado en el orden de pantalla: una entrada por sesión viva y una por proyecto sin sesiones.
pub fn targets(cards: &[CardData]) -> Vec<(String, Option<String>)> {
    let mut out = vec![];
    for c in cards {
        let live = c.live();
        if live.is_empty() {
            out.push((c.project.clone(), None));
        }
        out.extend(
            live.into_iter()
                .map(|s| (c.project.clone(), Some(s.session_id.clone()))),
        );
    }
    out
}

/// Recuentos para la cabecera del panel y la barra de estado, en el orden de la maqueta (permiso, espera, trabajando,
/// terminada, error). Solo los estados con alguna sesión viva.
pub fn summary_counts(snap: &Snapshot) -> Vec<(SessionState, usize)> {
    [
        SessionState::WaitingPermission,
        SessionState::WaitingInput,
        SessionState::Working,
        SessionState::Done,
        SessionState::Error,
    ]
    .into_iter()
    .map(|st| (st, snap.count(st)))
    .filter(|(_, n)| *n > 0)
    .collect()
}

/// Sesiones que piden algo al usuario (permiso, espera, error): el número del chip de la pestaña «Panel».
pub fn attention(snap: &Snapshot) -> usize {
    snap.attention().count()
}

/// Colores `(fg, tint)` de un estado. `Ended`/`Unknown` van en `muted` sobre `raised`.
pub fn state_colors(t: &Theme, st: SessionState) -> (u32, u32) {
    let c = |s: agm_theme::StatusColor| (s.fg, s.tint);
    match st {
        SessionState::Working => c(t.status.working),
        SessionState::WaitingPermission => c(t.status.waiting),
        SessionState::WaitingInput => c(t.status.info),
        SessionState::Done => c(t.status.ok),
        SessionState::Error => c(t.status.error),
        SessionState::Ended | SessionState::Unknown => (t.fg.muted, t.bg.raised),
    }
}

/// Contexto de la fila (story 152, FR-104): texto y color. Desde el 80 % lleva el glifo «⚠» y `status.warn` (el color nunca va solo,
/// UX §5); el resto va en `fg.secondary` (4.5:1 sobre la tarjeta) y «n/d» en `fg.muted`. Solo tokens de tema (NFR-9).
pub fn ctx_display(t: &Theme, s: &SessionView) -> (String, u32) {
    let label = format!("Contexto {}", s.ctx_label());
    if s.ctx_warn() {
        (format!("⚠ {label}"), t.status.warn.fg)
    } else if s.ctx_tokens.is_none() {
        (label, t.fg.muted)
    } else {
        (label, t.fg.secondary)
    }
}

/// «desde 18:42» mientras la sesión trabaja o espera permiso; la hora a secas en los demás (maqueta `Panel`).
pub fn since_label(st: SessionState, since_ms: u64) -> String {
    match st {
        SessionState::Working | SessionState::WaitingPermission | SessionState::WaitingInput => {
            format!("desde {}", hhmm(since_ms))
        }
        _ => hhmm(since_ms),
    }
}

/// Nombre de una sesión: el que le da Claude o, si no, los 8 primeros caracteres de su id.
pub fn session_name(s: &SessionView) -> String {
    s.name
        .clone()
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| s.session_id.chars().take(8).collect())
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Etiqueta glifo + texto de una sesión (`◐ Trabajando`).
pub fn state_text(st: SessionState) -> String {
    format!("{} {}", st.glyph(), st.label())
}

/// ¿Proviene la sesión de la detección degradada por proceso en primer plano (`fg:`) sin hooks? (story 168, AC1-AC2).
pub fn is_fg_session(s: &SessionView) -> bool {
    s.session_id
        .starts_with(agm_core::agents::FG_SESSION_PREFIX)
}

/// Texto del estado de una sesión: las sesiones `fg:` en marcha muestran «en ejecución» (sin hooks, AC1).
pub fn session_state_text(s: &SessionView) -> String {
    if is_codex_approval(s) {
        format!("{} Esperando permiso", s.state.glyph())
    } else if is_fg_session(s) && s.state == SessionState::Working {
        format!("{} en ejecución", s.state.glyph())
    } else {
        state_text(s.state)
    }
}

/// Pista secundaria junto al nombre de la sesión: caducidad (`sin confirmar`) o detección sin hooks (`sin hooks`).
pub fn session_hint(s: &SessionView) -> Option<&str> {
    if is_codex_approval(s) {
        return Some("Responde en el terminal ›");
    }
    external_hint(s).or_else(|| is_fg_session(s).then_some("sin hooks"))
}

pub(crate) fn is_codex_approval(s: &SessionView) -> bool {
    s.agent == agm_core::claude::AgentId::Codex
        && is_fg_session(s)
        && s.state == SessionState::WaitingPermission
}

/// ¿Soporta reanudación por identificador este proveedor? (AC5, S338: Claude, Antigravity, Codex y OpenCode sí; Gemini usa índice).
pub fn supports_resume(agent: agm_core::claude::AgentId) -> bool {
    !matches!(agent, agm_core::claude::AgentId::Gemini)
}

/// El Panel muestra el mismo comando por ID que Historial. Una sesión sintética no tiene ID reanudable.
pub fn resume_hint(agent: agm_core::claude::AgentId, session_id: &str) -> Option<String> {
    let args = agm_core::history::resume_args_for(agent, session_id)?;
    Some(format!("{} {}", agent.cmd(), args.join(" ")))
}

/// Color del punto indicador del proveedor (NFR-9: siempre desde los tokens de `usage.*`).
pub fn agent_dot_color(t: &Theme, agent: agm_core::claude::AgentId) -> u32 {
    crate::usage_view::charts::agent_color(t, agent.id())
}

fn session_pill(t: &Theme, s: &SessionView) -> Div {
    let (fg, tint) = state_colors(t, s.state);
    th::text(div(), t.text.sm)
        .flex_none()
        .px(px(t.space.s2))
        .rounded(px(t.radii.sm))
        .bg(th::color(tint))
        .text_color(th::color(fg))
        .child(session_state_text(s))
}

pub(crate) fn agent_tag(t: &Theme, agent: agm_core::claude::AgentId) -> Div {
    let dot_color = agent_dot_color(t, agent);
    th::text(div(), t.text.xs)
        .flex_none()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(t.space.s1))
        .px(px(t.space.s1))
        .rounded(px(t.radii.sm))
        .bg(th::color(t.bg.raised))
        .border(px(t.borders.hairline))
        .border_color(th::color(t.border.subtle))
        .text_color(th::color(t.fg.secondary))
        .child(
            glyph(Icon::Agent(agent))
                .size(px(t.heights.checkbox))
                .text_color(th::color(dot_color)),
        )
        .child(agent.short())
}

fn monitor_button(t: &Theme, cx: &mut Context<WorkspaceView>) -> impl IntoElement {
    th::text(th::control_button("monitor-agentes", t), t.text.sm)
        .h(px(t.heights.button))
        .px(px(t.space.s3))
        .rounded(px(t.radii.md))
        .gap(px(t.space.s2))
        .child(glyph(Icon::Eye))
        .child("Monitor de agentes")
        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_monitor(cx)))
}

/// Cuerpo del panel global: tarjetas, externas o el estado vacío que toque.
#[allow(clippy::too_many_arguments)]
pub fn render(
    d: &PanelData,
    go: Go,
    decide: Decide,
    open: ExtAct,
    dismiss: ExtAct,
    hist: ExtAct,
    recheck: Action,
    queue: QueueActions,
    window: &mut Window,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let live: usize = d.cards.iter().map(|c| c.live().len()).sum::<usize>()
        + d.external.iter().filter(|s| s.is_live()).count();
    if live == 0 {
        let e = match (&d.status.link, d.status.hooks) {
            (Link::Down(why), _) if agm_core::empty::helper_missing(why) => Empty::HelperMissing,
            (Link::Down(why), _) => Empty::PanelUnavailable(why.clone()),
            (_, HooksState::Missing) => Empty::HooksMissing,
            _ => Empty::NoSessions,
        };
        let t = cx.theme();
        return div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .justify_end()
                    .p(px(t.space.s3))
                    .child(monitor_button(t, cx)),
            )
            .child(div().flex_1().min_h_0().w_full().child(empty_state::render(
                &e,
                "panel-vacio",
                Some(recheck),
                window,
                cx,
            )))
            .into_any_element();
    }
    let refresh = recheck.clone();
    let send_act = queue.open_send.clone();
    let hooks_act = queue.install_hooks.clone();
    let checked_n = checked_live_count(&d.cards, &d.checked);
    let t = cx.theme();
    let c = th::color;
    let projects = d.cards.len();
    let counts = {
        let mut v: Vec<(SessionState, usize)> = vec![];
        for st in [
            SessionState::WaitingPermission,
            SessionState::WaitingInput,
            SessionState::Working,
            SessionState::Done,
            SessionState::Error,
        ] {
            let n = d
                .cards
                .iter()
                .flat_map(|c| c.live())
                .chain(d.external.iter().filter(|s| s.is_live()))
                .filter(|s| s.state == st)
                .count();
            if n > 0 {
                v.push((st, n));
            }
        }
        v
    };
    let chips = counts.iter().map(|(st, n)| {
        let (fg, tint) = state_colors(t, *st);
        th::text(div(), t.text.sm)
            .px(px(t.space.s3))
            .rounded(px(t.radii.md))
            .bg(c(tint))
            .text_color(c(fg))
            .child(format!("{} {}", st.glyph(), st.count_label(*n)))
    });
    let header = div()
        .flex()
        .flex_row()
        .items_end()
        .gap(px(t.space.s5))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(t.space.s1))
                .child(
                    th::text(div(), t.text.xl)
                        .text_color(c(t.fg.primary))
                        .child("Panel"),
                )
                .child(
                    th::text(div(), t.text.base)
                        .text_color(c(t.fg.secondary))
                        .child(format!(
                            "{} · {}",
                            plural(projects, "proyecto", "proyectos"),
                            plural(live, "sesión", "sesiones")
                        )),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_end()
                .gap(px(t.space.s2))
                .ml_auto()
                .children(chips)
                .child(monitor_button(t, cx))
                .child(
                    button(
                        "siguiente-pendiente",
                        Icon::Next,
                        "Siguiente sesión pendiente",
                        t,
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.next_attention(cx);
                    })),
                )
                .child(
                    th::text(th::control_button("enviar-a", t), t.text.sm)
                        .h(px(t.heights.button))
                        .px(px(t.space.s3))
                        .rounded(px(t.radii.md))
                        .gap(px(t.space.s1))
                        .child(glyph(Icon::Send))
                        .when(checked_n > 0, |b| b.border_color(c(t.accent.base)))
                        .on_click(move |_e, w, app| send_act(w, app))
                        .child(if checked_n > 0 {
                            format!("Enviar a… ({checked_n})")
                        } else {
                            "Enviar a…".to_string()
                        }),
                )
                .child(
                    button("actualizar", Icon::Refresh, "Actualizar", t)
                        .on_click(move |_e, w, app| refresh(w, app)),
                ),
        );
    let banner = crate::queue_modals::queue_warning(
        &d.status,
        d.cards.iter().flat_map(|card| card.live()).map(|s| s.agent),
    ).map(|reason| {
        let msg = if d.status.hooks == HooksState::Missing {
            format!(
                "Hooks sin instalar (Claude, Antigravity, Codex, Gemini y OpenCode): la cola queda deshabilitada y el panel solo se actualiza al abrirlo o con «Actualizar» (y cada 30 s con sesiones trabajando). Instálalos con {}.",
                agm_core::empty::INSTALL_HOOKS
            )
        } else {
            reason
        };
        let show_install = d.status.hooks == HooksState::Missing && d.can_install_hooks;
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(t.space.s3))
            .p(px(t.space.s2))
            .rounded(px(t.radii.md))
            .bg(c(t.status.warn.tint))
            .border(px(t.borders.hairline))
            .border_color(c(t.status.warn.fg))
            .child(
                th::text(div(), t.text.sm)
                    .flex_1()
                    .min_w_0()
                    .text_color(c(t.status.warn.fg))
                    .child(msg),
            )
            .when(show_install, |b| {
                let act = hooks_act.clone();
                b.child(
                    th::text(th::control_button("panel-instalar-hooks", t), t.text.sm)
                        .h(px(t.heights.button))
                        .px(px(t.space.s3))
                        .rounded(px(t.radii.md))
                        .on_click(move |_e, w, app| act(w, app))
                        .child("Instalar hooks"),
                )
            })
    });
    let mut flat = 0usize;
    let mut cards = vec![];
    for (i, card) in d.cards.iter().enumerate() {
        let first = flat;
        flat += card.live().len().max(1);
        cards.push(render_card(
            t,
            card,
            i,
            first,
            d.selected,
            &d.checked,
            &d.queues,
            &d.status,
            &go,
            &decide,
            &dismiss,
            &hist,
            &queue.toggle_check,
            &queue.open_queue,
            cx,
        ));
    }
    let ext: Vec<&SessionView> = d.external.iter().filter(|s| s.is_live()).collect();
    let external = (!ext.is_empty()).then(|| {
        div()
            .flex()
            .flex_col()
            .gap(px(t.space.s2))
            .child(
                th::text(div(), t.text.sm)
                    .text_color(c(t.fg.muted))
                    .child("FUERA DE LOS PROYECTOS ABIERTOS"),
            )
            .children(
                ext.into_iter()
                    .enumerate()
                    .map(|(i, s)| external_row(t, s, i, &open, &dismiss, &decide)),
            )
    });
    let list = div()
        .id("panel-global")
        .size_full()
        .overflow_y_scroll()
        .track_scroll(&d.scroll.handle)
        .px(px(t.space.s6 + t.space.s2))
        .py(px(t.space.s6))
        .flex()
        .flex_col()
        .gap(px(t.space.s5))
        .child(header)
        .when_some(banner, |d, b| d.child(b))
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_start()
                .gap(px(t.space.s4))
                .children(cards),
        )
        .when_some(external, |d, e| d.child(e));
    // Story 70 (S141): barra superpuesta como último hijo (sin reservar ancho).
    div()
        .relative()
        .size_full()
        .child(list)
        .child(crate::scrollbar::scrollbar(
            &d.scroll.bar,
            d.scroll.handle.clone(),
            Axis::Vertical,
        ))
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_card(
    t: &Theme,
    card: &CardData,
    i: usize,
    first: usize,
    selected: Option<usize>,
    checked: &HashSet<String>,
    queues: &HashMap<String, QueueBadge>,
    status: &PanelStatus,
    go: &Go,
    decide: &Decide,
    dismiss: &ExtAct,
    hist: &ExtAct,
    toggle_check: &ExtAct,
    open_queue: &ExtAct,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let (hist, hist_project) = (hist.clone(), card.project.clone());
    let git_project = card.project.clone();
    let c = th::color;
    let live = card.live();
    let top = card.view.as_ref().and_then(|v| v.state);
    let waiting = top == Some(SessionState::WaitingPermission);
    let project = card.project.clone();
    let go_card = go.clone();
    let p2 = project.clone();
    let mut el = div()
        .id(SharedString::from(format!("tarjeta-{i}")))
        .relative()
        .flex_1()
        .flex_basis(px(t.widths.card_min))
        .min_w(px(t.widths.card_min))
        .max_w(px(t.widths.card_max))
        .flex()
        .flex_col()
        .gap(px(t.space.s3))
        .p(px(t.space.s4))
        .bg(c(t.bg.surface))
        .border(px(t.borders.hairline))
        .border_color(c(t.border.default))
        .rounded(px(t.radii.lg))
        .overflow_hidden()
        .cursor_pointer()
        .on_click(move |_e, w, app| go_card(&p2, None, w, app));
    if waiting {
        el = el.child(
            div()
                .absolute()
                .left(Pixels::ZERO)
                .top(px(t.radii.lg))
                .bottom(px(t.radii.lg))
                .w(px(t.borders.marker))
                .bg(c(t.status.waiting.fg)),
        );
    }
    let badge = match &card.badge {
        // FR-31 (S66): la insignia cede ante el nombre (flex_shrink con piso `badge_min`, tope `badge_max`), con elipsis y tooltip
        // con el texto completo (GPUI lo arma solo con el ratón encima: sin temporizadores en reposo).
        Badge::Label(l) => {
            let tip = l.clone();
            Some(
                th::text(
                    div().id(SharedString::from(format!("insignia-{i}"))),
                    t.text.xs,
                )
                .flex_shrink(1.)
                .min_w(px(t.widths.badge_min))
                .max_w(px(t.widths.badge_max))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .px(px(t.space.s2))
                .border(px(t.borders.hairline))
                .border_color(c(t.border.default))
                .rounded(px(t.radii.sm))
                .text_color(c(t.fg.secondary))
                .child(l.clone())
                .tooltip(move |_w, cx| cx.new(|_| crate::tabs::DragGhost(tip.clone())).into())
                .into_any_element(),
            )
        }
        Badge::None => Some(
            th::text(div(), t.text.xs)
                .flex_none()
                .text_color(c(t.fg.muted))
                .child("sin PROJECT-STATE")
                .into_any_element(),
        ),
        Badge::Unknown => None,
    };
    let path = match &card.branch {
        Some(b) => format!("{} · {b}", card.path),
        None => card.path.clone(),
    };
    el = el
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(t.space.s2))
                .child(
                    th::text(div(), t.text.md)
                        .min_w_0()
                        .flex_shrink(1.)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_color(c(t.fg.primary))
                        .child(card.name.clone()),
                )
                .when_some(badge, |d, b| {
                    d.child(div().flex().flex_shrink(1.).min_w_0().ml_auto().child(b))
                })
                // Story 154 (FR-105): historial de sesiones del proyecto (no propaga el clic a la tarjeta).
                .child(
                    button(
                        SharedString::from(format!("tarjeta-historial-{i}")),
                        Icon::History,
                        "Historial",
                        t,
                    )
                    .on_click(move |_e, w, app| {
                        app.stop_propagation();
                        hist(&hist_project, w, app)
                    }),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(t.space.s2))
                .child(
                    th::text(div(), t.text.xs)
                        .flex_1()
                        .min_w_0()
                        .font_family(crate::fonts::terminal_family())
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_color(c(t.fg.muted))
                        .child(path),
                )
                .child(
                    button(("tarjeta-git", i), Icon::Git, "Cambios Git", t).on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            this.open_git_review(Some(&git_project), cx);
                        },
                    )),
                ),
        )
        .child(div().h(px(t.borders.hairline)).bg(c(t.border.subtle)));
    if live.is_empty() {
        let sel = selected == Some(first);
        el = el.child(
            th::text(div(), t.text.sm)
                .px(px(t.space.s2))
                .rounded(px(t.radii.sm))
                .when(sel, |d| d.bg(c(t.bg.overlay)))
                .text_color(c(t.fg.muted))
                .child("Sin sesiones activas"),
        );
    }
    for (j, s) in live.iter().enumerate() {
        el = el.child(render_session(
            t,
            s,
            &card.project,
            i,
            j,
            selected == Some(first + j),
            checked.contains(&s.session_id),
            queues.get(&s.session_id).copied(),
            status.hooks_available(s.agent),
            go,
            decide,
            dismiss,
            toggle_check,
            open_queue,
        ));
    }
    el.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_session(
    t: &Theme,
    s: &SessionView,
    project: &str,
    ci: usize,
    j: usize,
    selected: bool,
    is_checked: bool,
    queue_badge: Option<QueueBadge>,
    hooks_ok: bool,
    go: &Go,
    decide: &Decide,
    dismiss: &ExtAct,
    toggle_check: &ExtAct,
    open_queue: &ExtAct,
) -> AnyElement {
    let c = th::color;
    let (project, sid) = (project.to_string(), s.session_id.clone());
    let project_for_tray = project.clone();
    let go_row = go.clone();
    let card_key = ci;
    let sid2 = sid.clone();
    let (sid_chk, chk_cb) = (sid.clone(), toggle_check.clone());
    let (sid_q, q_cb) = (sid.clone(), open_queue.clone());
    let q_label = queue_badge_label(queue_badge, hooks_ok);
    let q_active = queue_badge.is_some_and(|b| b.len > 0);
    let check_el = div()
        .id(SharedString::from(format!("sesion-casilla-{ci}-{j}")))
        .flex_none()
        .min_w(px(t.heights.hit_min))
        .min_h(px(t.heights.hit_min))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .on_click(move |_e, w, app| {
            app.stop_propagation();
            chk_cb(&sid_chk, w, app)
        })
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(t.heights.checkbox))
                .rounded(px(t.radii.sm))
                .border(px(t.borders.hairline))
                .border_color(c(if is_checked {
                    t.accent.base
                } else {
                    t.border.strong
                }))
                .when(is_checked, |b| {
                    b.bg(c(t.accent.base))
                        .text_color(c(t.accent.on_accent))
                        .child("✓")
                }),
        );
    let q_btn = th::text(
        th::control_button(SharedString::from(format!("sesion-cola-{ci}-{j}")), t),
        t.text.xs,
    )
    .h(px(t.heights.hit_min))
    .px(px(t.space.s2))
    .rounded(px(t.radii.md))
    .when(q_active, |b| b.border_color(c(t.accent.base)))
    .on_click(move |_e, w, app| {
        app.stop_propagation();
        q_cb(&sid_q, w, app)
    })
    .child(q_label);
    let row1 = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(t.space.s2))
        .child(check_el)
        .child(session_pill(t, s))
        .child(agent_tag(t, s.agent))
        .child(
            th::text(div(), t.text.base)
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_color(c(t.fg.primary))
                .child(session_name(s)),
        )
        .child(
            th::text(div(), t.text.xs)
                .flex_none()
                .ml_auto()
                .text_color(c(t.fg.muted))
                .child(since_label(s.state, s.since_ms)),
        );
    let actions = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(t.space.s2))
        .ml_auto()
        .flex_none()
        .child(q_btn)
        .when(external_hint(s).is_some(), |d| {
            d.child(dismiss_button(
                t,
                format!("sesion-descartar-{ci}-{j}"),
                s.session_id.clone(),
                dismiss.clone(),
            ))
        });
    let row2 = div()
        .w_full()
        .min_w_0()
        .pl(px(t.heights.hit_min + t.space.s2))
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(t.space.s2))
        .child({
            let (txt, col) = ctx_display(t, s);
            th::text(div(), t.text.xs)
                .flex_none()
                .text_color(c(col))
                .child(txt)
        })
        // D3 (QA 45): una sesión degradada por caducidad conserva en su tarjeta el «sin confirmar» y el «Descartar» de la fila externa;
        // una sesión `fg:` sin hooks muestra «sin hooks».
        .when_some(session_hint(s).map(str::to_string), |d, h| {
            d.child(
                th::text(div(), t.text.xs)
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_color(c(t.fg.muted))
                    .child(format!("· {h}")),
            )
        })
        .child(actions);
    let mut col = div()
        .id(SharedString::from(format!("sesion-{card_key}-{j}")))
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .flex()
        .flex_col()
        .gap(px(t.space.s1))
        .p(px(t.space.s1))
        .rounded(px(t.radii.sm))
        // D3 (QA 29): la fila seleccionada con el teclado lleva anillo `border.strong` (3:1 sobre la tarjeta, NFR-8) además del relleno
        .when(selected, |d| {
            d.bg(c(t.bg.overlay))
                .shadow(vec![th::ring(c(t.border.strong), t.borders.marker)])
        })
        .hover(|d| d.bg(c(t.bg.overlay)))
        .child(row1)
        .child(row2);
    // clic en la fila: ir a ESA sesión (no a la tarjeta entera)
    col = col.on_click(move |_e, w, app| {
        app.stop_propagation();
        go_row(&project, Some(&sid2), w, app)
    });
    if let (SessionState::WaitingPermission, Some(p)) = (s.state, &s.pending) {
        let (go_ir, sid_ir, proj_ir) = (go.clone(), s.session_id.clone(), project_for_tray.clone());
        let ir: IrAction = Rc::new(move |w, app| go_ir(&proj_ir, Some(&sid_ir), w, app));
        col = col.child(tray(
            t,
            s,
            p,
            format!("{ci}-{j}"),
            "Ir al terminal ›",
            ir,
            decide,
        ));
    }
    if s.state == SessionState::Error {
        let why = s
            .detail
            .clone()
            .filter(|d| !d.trim().is_empty())
            .unwrap_or_else(|| "La sesión terminó con un fallo.".into());
        col = col.child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .pl(px(t.space.s1))
                .text_color(c(t.fg.secondary))
                .child(
                    th::text(div(), t.text.sm)
                        .min_w_0()
                        .max_h(px(t.text.sm.line * 2.0))
                        .overflow_hidden()
                        .child(why),
                )
                .when_some(resume_hint(s.agent, &s.session_id), |d, cmd| {
                    d.child(
                        th::text(div(), t.text.sm)
                            .flex()
                            .flex_row()
                            .gap(px(t.space.s1))
                            .child("Reanudar con")
                            .child(
                                div()
                                    .font_family(crate::fonts::terminal_family())
                                    .child(cmd),
                            ),
                    )
                }),
        );
    }
    col.into_any_element()
}

/// Texto de apoyo de una fila externa degradada por caducidad (S77): sin él «Desconocido» no explica nada.
pub fn external_hint(s: &SessionView) -> Option<&str> {
    (s.state == SessionState::Unknown)
        .then_some(s.detail.as_deref())
        .flatten()
        .filter(|d| !d.trim().is_empty())
}

/// Botón «Descartar» (local, S77): oculta la sesión hasta que llegue un hook nuevo; no propaga el clic a la fila.
fn dismiss_button(t: &Theme, id: String, sid: String, dis: ExtAct) -> Stateful<Div> {
    th::text(th::control_button(SharedString::from(id), t), t.text.xs)
        .h(px(t.heights.button))
        .px(px(t.space.s2))
        .rounded(px(t.radii.md))
        .on_click(move |_e, w, app| {
            app.stop_propagation();
            dis(&sid, w, app)
        })
        .child("Descartar")
}

/// Fila de una sesión externa (story 45, FR-34): clic = abrir su carpeta como pestaña; con permiso vivo, la bandeja (allow/deny por
/// `session_id`+`seq`); «Descartar» la oculta hasta que llegue un hook nuevo.
fn external_row(
    t: &Theme,
    s: &SessionView,
    i: usize,
    open: &ExtAct,
    dismiss: &ExtAct,
    decide: &Decide,
) -> AnyElement {
    let c = th::color;
    let (cwd, sid) = (s.cwd.clone(), s.session_id.clone());
    let (open_row, open_btn, dis) = (open.clone(), open.clone(), dismiss.clone());
    let (cwd_row, cwd_btn) = (cwd.clone(), cwd.clone());
    let hint = session_hint(s).map(str::to_string);
    let row = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(t.space.s2))
        .child(session_pill(t, s))
        .child(agent_tag(t, s.agent))
        .child(
            th::text(div(), t.text.sm)
                .font_family(crate::fonts::terminal_family())
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(cwd.clone()),
        )
        .when_some(hint, |d, h| {
            d.child(
                th::text(div(), t.text.xs)
                    .flex_none()
                    .text_color(c(t.fg.muted))
                    .child(format!("· {h}")),
            )
        })
        .child(
            th::text(div(), t.text.xs)
                .flex_none()
                .ml_auto()
                .text_color(c(t.fg.muted))
                .child(format!(
                    "sesión externa · {}",
                    since_label(s.state, s.since_ms)
                )),
        )
        .child(dismiss_button(
            t,
            format!("externa-descartar-{i}"),
            sid,
            dis,
        ));
    let mut col = div()
        .id(SharedString::from(format!("externa-{i}")))
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .flex()
        .flex_col()
        .gap(px(t.space.s2))
        .px(px(t.space.s4))
        .py(px(t.space.s2))
        .border(px(t.borders.hairline))
        .border_color(c(t.border.subtle))
        .rounded(px(t.radii.md))
        .text_color(c(t.fg.secondary))
        .cursor_pointer()
        .hover(|d| d.bg(c(t.bg.overlay)))
        .on_click(move |_e, w, app| open_row(&cwd_row, w, app))
        .child(row);
    if let (SessionState::WaitingPermission, Some(p)) = (s.state, &s.pending) {
        let ir: IrAction = Rc::new(move |w, app| open_btn(&cwd_btn, w, app));
        col = col.child(tray(
            t,
            s,
            p,
            format!("x{i}"),
            "Abrir carpeta ›",
            ir,
            decide,
        ));
    }
    col.into_any_element()
}

/// ¿Puede la bandeja decidir esta petición? Solo si es una petición real (`seq` ≠ 0) y no caducó (55 s, helper cambiado, envío fallido).
pub fn decidable(p: &Pending) -> bool {
    !p.expired && p.seq != 0
}

/// Botón de la bandeja (stateless, solo ratón): `Denegar` secundario con borde `strong` (3:1, NFR-8) y `Permitir` con borde y texto de
/// acento SIN relleno (maqueta/UX §«Esperando permiso»: no es la acción por defecto, para no aprobar por inercia).
fn tray_button(t: &Theme, id: String, label: &'static str, accent: bool) -> Stateful<Div> {
    let c = th::color;
    // FR-44: superficie `control.*` para ambos; `Permitir` se distingue por el borde de acento (el texto sigue en `control.fg`
    // para cumplir 4,5:1 en hover/pressed).
    let border = if accent {
        c(t.accent.base)
    } else {
        c(t.control.border)
    };
    th::text(th::control_button(SharedString::from(id), t), t.text.sm)
        .font_weight(th::weight(t.text.md.weight))
        .h(px(t.heights.button))
        .px(px(t.space.s3))
        .rounded(px(t.radii.md))
        .border_color(border)
        .child(label)
}

/// Bandeja de una petición de permiso (story 30). Todo el texto de la petición es plano: GPUI lo pinta tal cual.
type IrAction = Rc<dyn Fn(&mut Window, &mut App)>;

/// Bandeja de permiso. `key` distingue los ids de los botones; `ir_label`/`ir` es la acción secundaria («Ir al terminal ›» en las
/// tarjetas, «Abrir carpeta ›» en las filas externas, que no tienen terminal de AGCIA al que ir).
fn tray(
    t: &Theme,
    s: &SessionView,
    p: &Pending,
    key: String,
    ir_label: &'static str,
    ir_act: IrAction,
    decide: &Decide,
) -> AnyElement {
    let c = th::color;
    let ir = th::text(
        th::control_button(SharedString::from(format!("ir-terminal-{key}")), t),
        t.text.sm,
    )
    .h(px(t.heights.button))
    .px(px(t.space.s2))
    .rounded(px(t.radii.md))
    .on_click(move |_e, w, app| {
        app.stop_propagation();
        ir_act(w, app)
    })
    .child(ir_label);
    let actions = if !decidable(p) {
        // Plazo vencido (55 s), helper cambiado o envío fallido: la bandeja ya no puede decidir.
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(t.space.s2))
            .child(
                th::text(div(), t.text.sm)
                    .flex_1()
                    .min_w_0()
                    .text_color(c(t.fg.secondary))
                    .child("Responde en el terminal"),
            )
            .child(ir)
    } else {
        let (sid_a, sid_d, seq) = (s.session_id.clone(), s.session_id.clone(), p.seq);
        let (dec_a, dec_d) = (decide.clone(), decide.clone());
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(t.space.s2))
            .child(
                tray_button(t, format!("denegar-{key}"), "Denegar", false).on_click(
                    move |_e, w, app| {
                        app.stop_propagation();
                        dec_d(&sid_d, seq, Decision::Deny, w, app)
                    },
                ),
            )
            .child(
                tray_button(t, format!("permitir-{key}"), "Permitir", true).on_click(
                    move |_e, w, app| {
                        app.stop_propagation();
                        dec_a(&sid_a, seq, Decision::Allow, w, app)
                    },
                ),
            )
            .child(div().ml_auto().child(ir))
    };
    div()
        .flex()
        .flex_col()
        .gap(px(t.space.s2))
        .p(px(t.space.s3))
        .bg(c(t.bg.raised))
        .border(px(t.borders.hairline))
        .border_color(c(t.border.default))
        .rounded(px(t.radii.md))
        .child(
            th::text(div(), t.text.sm)
                .flex()
                .flex_row()
                .gap(px(t.space.s1))
                .min_w_0()
                .text_color(c(t.fg.secondary))
                .child(format!("{} quiere ejecutar", s.agent.label()))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_color(c(t.fg.primary))
                        .font_weight(th::weight(t.text.md.weight))
                        .child(p.tool.clone()),
                ),
        )
        .when(!p.summary.is_empty(), |d| {
            d.child(
                th::text(div(), t.text.sm)
                    .font_family(crate::fonts::terminal_family())
                    .px(px(t.space.s2))
                    .py(px(t.space.s1))
                    .rounded(px(t.radii.sm))
                    .bg(c(t.bg.base))
                    .text_color(c(t.fg.primary))
                    .max_h(px(t.text.sm.line * 2.0 + t.space.s2))
                    .overflow_hidden()
                    .child(p.summary.clone()),
            )
        })
        .child(
            th::text(div(), t.text.xs)
                .text_color(c(t.fg.muted))
                .child(format!("Pedido a las {}", hhmmss(p.requested_ms))),
        )
        .child(actions)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    // Sin `use super::*`: traería `gpui::test` y chocaría con `#[test]` (límite de recursión de macros).
    use super::{
        attention, checked_live_count, order_cards, queue_badge_label, session_name, since_label,
        state_colors, state_text, summary_counts, targets, Badge, CardData, QueueBadge,
    };
    use agm_core::clock::hhmm;
    use agm_core::panel::{Pending, ProjectView, SessionState, SessionView, Snapshot, Source};

    #[test]
    fn insignia_se_corta_a_200_caracteres_en_origen() {
        let largo = "é".repeat(500);
        match Badge::label(largo) {
            Badge::Label(l) => assert_eq!(l.chars().count(), super::BADGE_MAX_CHARS),
            o => panic!("{o:?}"),
        }
        assert_eq!(
            Badge::label("qa (instalada)"),
            Badge::Label("qa (instalada)".into())
        );
    }

    fn sv(id: &str, st: SessionState) -> SessionView {
        SessionView {
            session_id: id.into(),
            agent: agm_core::claude::AgentId::Claude,
            cwd: "/x".into(),
            name: None,
            state: st,
            turn: Default::default(),
            since_ms: 0,
            pending: None,
            external: false,
            source: Source::Hooks,
            permission_mode: None,
            detail: None,
            pid: None,
            ctx_tokens: None,
            ctx_window: None,
            ctx_stale: false,
        }
    }
    fn card(name: &str, sess: Vec<SessionView>) -> CardData {
        let top = sess.iter().map(|s| s.state).max_by_key(|s| s.rank());
        CardData {
            project: format!("{name}-0"),
            name: name.into(),
            path: "/x".into(),
            branch: None,
            badge: Badge::Unknown,
            view: Some(ProjectView {
                id: format!("{name}-0"),
                state: top,
                since_ms: Some(0),
                sessions: sess,
            }),
        }
    }

    #[test]
    fn orden_por_urgencia_luego_nombre_y_sin_sesiones_al_final() {
        let mut cs = vec![
            card("zeta", vec![sv("a", SessionState::Done)]),
            card("beta", vec![]),
            card("alfa", vec![sv("b", SessionState::Working)]),
            card(
                "odoo",
                vec![
                    sv("c", SessionState::WaitingPermission),
                    sv("d", SessionState::Working),
                ],
            ),
            card("api", vec![sv("e", SessionState::Error)]),
        ];
        order_cards(&mut cs);
        assert_eq!(
            cs.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
            ["odoo", "api", "alfa", "zeta", "beta"]
        );
    }

    #[test]
    fn destinos_de_teclado_uno_por_sesion_viva_y_uno_por_proyecto_vacio() {
        let cs = vec![
            card(
                "a",
                vec![sv("1", SessionState::Working), sv("2", SessionState::Ended)],
            ),
            card("b", vec![]),
            card(
                "c",
                vec![sv("3", SessionState::Done), sv("4", SessionState::Error)],
            ),
        ];
        let t = targets(&cs);
        assert_eq!(
            t,
            vec![
                ("a-0".to_string(), Some("1".to_string())),
                ("b-0".to_string(), None),
                ("c-0".to_string(), Some("3".to_string())),
                ("c-0".to_string(), Some("4".to_string()))
            ]
        );
    }

    #[test]
    fn cada_estado_lleva_glifo_texto_y_color_propios() {
        let t = agm_theme::active();
        let all = [
            SessionState::Working,
            SessionState::WaitingPermission,
            SessionState::WaitingInput,
            SessionState::Done,
            SessionState::Error,
            SessionState::Ended,
            SessionState::Unknown,
        ];
        let mut glyphs = std::collections::HashSet::new();
        let mut labels = std::collections::HashSet::new();
        for st in all {
            assert!(
                glyphs.insert(st.glyph()) && labels.insert(st.label()),
                "{st:?}: glifo o texto repetido (el significado no depende del color)"
            );
            assert!(state_text(st).contains(st.glyph()) && state_text(st).contains(st.label()));
        }
        // los estados con color propio no comparten color
        let cols: std::collections::HashSet<u32> =
            all[..5].iter().map(|s| state_colors(t, *s).0).collect();
        assert_eq!(cols.len(), 5);
        // «esperando permiso» en beige de marca (S43)
        assert_eq!(
            state_colors(t, SessionState::WaitingPermission).0,
            t.accent.base
        );
    }

    #[test]
    fn working_es_hora_absoluta_sin_contador() {
        let ms = 1_795_391_467_000;
        assert!(since_label(SessionState::Working, ms).starts_with("desde "));
        assert!(since_label(SessionState::WaitingPermission, ms).starts_with("desde "));
        assert_eq!(since_label(SessionState::Done, ms), hhmm(ms));
        assert!(
            !since_label(SessionState::Working, ms).contains("s ")
                && since_label(SessionState::Working, ms).len() == "desde 00:00".len()
        );
    }

    #[test]
    fn recuentos_y_atencion_excluyen_ended() {
        let snap = Snapshot {
            rev: 1,
            projects: vec![ProjectView {
                id: "p".into(),
                state: Some(SessionState::WaitingPermission),
                since_ms: None,
                sessions: vec![
                    sv("1", SessionState::WaitingPermission),
                    sv("2", SessionState::Working),
                    sv("3", SessionState::Ended),
                    sv("4", SessionState::Error),
                ],
            }],
            external: vec![sv("5", SessionState::Working), sv("6", SessionState::Done)],
        };
        assert_eq!(
            summary_counts(&snap),
            vec![
                (SessionState::WaitingPermission, 1),
                (SessionState::Working, 2),
                (SessionState::Done, 1),
                (SessionState::Error, 1)
            ]
        );
        assert_eq!(attention(&snap), 2);
        assert_eq!(snap.live_count(), 5);
        assert_eq!(
            SessionState::WaitingPermission.count_label(1),
            "1 esperando permiso"
        );
        assert_eq!(SessionState::Done.count_label(2), "2 terminadas");
        let _ = Pending {
            tool: String::new(),
            summary: String::new(),
            requested_ms: 0,
            seq: 0,
            gen: 0,
            expired: false,
        };
    }

    #[test]
    fn la_fila_muestra_porcentaje_aviso_desde_80_y_n_d() {
        let t = agm_theme::active();
        let mut s = sv("a", SessionState::Done);
        assert_eq!(
            super::ctx_display(t, &s),
            ("Contexto n/d".to_string(), t.fg.muted)
        );
        s.ctx_tokens = Some(150_000);
        s.ctx_window = Some(200_000);
        assert_eq!(
            super::ctx_display(t, &s),
            ("Contexto 75 %".to_string(), t.fg.secondary)
        );
        s.ctx_tokens = Some(170_000);
        assert_eq!(
            super::ctx_display(t, &s),
            ("⚠ Contexto 85 %".to_string(), t.status.warn.fg)
        );
        s.ctx_window = None; // sin ventana: solo tokens, sin aviso
        assert_eq!(
            super::ctx_display(t, &s),
            ("Contexto 170 mil tokens".to_string(), t.fg.secondary)
        );
        s.ctx_window = Some(200_000);
        s.ctx_stale = true;
        assert!(super::ctx_display(t, &s).0.ends_with("85 % (antiguo)"));
    }

    #[test]
    fn el_contexto_cumple_contraste_en_los_3_temas_nfr8() {
        for t in agm_theme::BUILTIN {
            for bg in [t.bg.surface, t.bg.overlay] {
                for (name, fg) in [("aviso", t.status.warn.fg), ("normal", t.fg.secondary)] {
                    let r = agm_theme::contrast(fg, bg);
                    assert!(r >= 4.5, "{name} sobre {bg:06X} = {r:.2}");
                }
                let r = agm_theme::contrast(t.fg.muted, bg);
                assert!(r >= 3.0, "n/d sobre {bg:06X} = {r:.2}");
            }
        }
    }

    #[test]
    fn el_anillo_de_seleccion_cumple_nfr8_sobre_la_tarjeta_d3() {
        let t = agm_theme::active();
        for bg in [t.bg.surface, t.bg.base, t.bg.raised] {
            let r = agm_theme::contrast(t.border.strong, bg);
            assert!(r >= 3.0, "border.strong sobre {bg:06X} = {r:.2}");
        }
    }

    #[test]
    fn la_bandeja_solo_decide_peticiones_reales_y_vigentes() {
        let mut p = Pending {
            tool: "Bash".into(),
            summary: "ls".into(),
            requested_ms: 1,
            seq: 7,
            gen: 1,
            expired: false,
        };
        assert!(super::decidable(&p));
        p.expired = true;
        assert!(!super::decidable(&p), "caducada: «Responde en el terminal»");
        p.expired = false;
        p.seq = 0;
        assert!(
            !super::decidable(&p),
            "sin seq (reconciliada sin hook): no hay a quién responder"
        );
    }

    #[test]
    fn los_botones_de_la_bandeja_cumplen_nfr8() {
        // Denegar: borde `strong` sobre `surface` (fondo del botón) y sobre `raised` (bloque); Permitir: borde y texto de acento.
        let t = agm_theme::active();
        for bg in [t.bg.surface, t.bg.raised] {
            assert!(
                agm_theme::contrast(t.border.strong, bg) >= 3.0,
                "borde Denegar sobre {bg:06X}"
            );
            assert!(
                agm_theme::contrast(t.accent.base, bg) >= 3.0,
                "borde Permitir sobre {bg:06X}"
            );
            assert!(
                agm_theme::contrast(t.accent.text, t.bg.surface) >= 4.5,
                "texto Permitir"
            );
            assert!(
                agm_theme::contrast(t.fg.primary, t.bg.surface) >= 4.5,
                "texto Denegar"
            );
            assert!(
                agm_theme::contrast(t.fg.secondary, bg) >= 4.5,
                "«Ir al terminal» / «Responde en el terminal» sobre {bg:06X}"
            );
            assert!(
                agm_theme::contrast(t.fg.muted, bg) >= 3.0,
                "hora del pedido sobre {bg:06X}"
            );
        }
        assert!(
            agm_theme::contrast(t.fg.primary, t.bg.base) >= 4.5,
            "comando sobre el bloque de código"
        );
    }

    #[test]
    fn la_fila_externa_explica_el_estado_degradado_solo_en_desconocido() {
        let mut s = sv("x", SessionState::Unknown);
        assert_eq!(super::external_hint(&s), None, "sin detalle no hay texto");
        s.detail = Some(agm_core::panel::STALE_DETAIL.into());
        assert_eq!(super::external_hint(&s), Some("sin confirmar"));
        s.state = SessionState::Working;
        assert_eq!(
            super::external_hint(&s),
            None,
            "solo aplica al estado degradado"
        );
    }

    #[test]
    fn nombre_de_sesion_o_id_corto() {
        let mut s = sv("0123456789abcdef", SessionState::Done);
        assert_eq!(session_name(&s), "01234567");
        s.name = Some("sesion-b".into());
        assert_eq!(session_name(&s), "sesion-b");
    }

    #[test]
    fn etiqueta_de_cola_y_recuento_de_casillas_vivas() {
        assert_eq!(queue_badge_label(None, true), "Cola");
        assert_eq!(
            queue_badge_label(
                Some(QueueBadge {
                    len: 1,
                    paused: true,
                    unconfirmed: true,
                    ..Default::default()
                }),
                false,
            ),
            "Cola (1 · Sin confirmar)"
        );
        assert_eq!(
            queue_badge_label(
                Some(QueueBadge {
                    len: 3,
                    paused: false,
                    in_flight: false,
                    unconfirmed: false,
                }),
                true
            ),
            "Cola (3)"
        );
        assert_eq!(
            queue_badge_label(
                Some(QueueBadge {
                    len: 2,
                    paused: true,
                    in_flight: false,
                    unconfirmed: false,
                }),
                true
            ),
            "Cola (2 · pausa)"
        );
        assert_eq!(
            queue_badge_label(
                Some(QueueBadge {
                    len: 2,
                    paused: false,
                    in_flight: true,
                    unconfirmed: false,
                }),
                true
            ),
            "Cola (2 · envío)"
        );
        assert_eq!(
            queue_badge_label(
                Some(QueueBadge {
                    len: 3,
                    paused: false,
                    in_flight: false,
                    unconfirmed: false,
                }),
                false
            ),
            "Cola (3 · deshab.)"
        );
        let cs = vec![card(
            "a",
            vec![
                sv("1", SessionState::Done),
                sv("2", SessionState::Ended),
                sv("3", SessionState::Working),
            ],
        )];
        let checked: std::collections::HashSet<String> = ["1", "2", "fantasma"]
            .into_iter()
            .map(String::from)
            .collect();
        assert_eq!(checked_live_count(&cs, &checked), 1);
    }

    #[test]
    fn etiquetas_y_colores_de_proveedor_cumplen_nfr8() {
        use agm_core::claude::AgentId;
        let all = [
            AgentId::Claude,
            AgentId::Antigravity,
            AgentId::Codex,
            AgentId::Gemini,
            AgentId::OpenCode,
        ];
        assert_eq!(AgentId::Claude.short(), "Claude");
        assert_eq!(AgentId::Antigravity.short(), "AGY");
        assert_eq!(AgentId::Codex.short(), "Codex");
        assert_eq!(AgentId::Gemini.short(), "Gemini");
        assert_eq!(AgentId::OpenCode.short(), "OpenCode");
        for t in agm_theme::BUILTIN {
            assert_eq!(
                super::agent_dot_color(t, AgentId::Claude),
                t.usage.anthropic
            );
            assert_eq!(super::agent_dot_color(t, AgentId::Codex), t.usage.openai);
            assert_eq!(super::agent_dot_color(t, AgentId::Gemini), t.usage.google);
            assert_eq!(
                super::agent_dot_color(t, AgentId::Antigravity),
                t.usage.google
            );
            assert_eq!(super::agent_dot_color(t, AgentId::OpenCode), t.usage.other);
            assert!(
                agm_theme::contrast(t.fg.secondary, t.bg.raised) >= 4.5,
                "texto de etiqueta de agente sobre bg.raised en {}",
                t.fonts.ui
            );
            for a in all {
                let dot = super::agent_dot_color(t, a);
                assert!(
                    agm_theme::contrast(dot, t.bg.raised) >= 3.0,
                    "punto de {a:?} sobre bg.raised < 3.0"
                );
            }
        }
    }

    #[test]
    fn estado_degradado_para_sesiones_fg() {
        use agm_core::claude::AgentId;
        let mut fg_codex = sv("fg:codex:proj-0", SessionState::Working);
        fg_codex.agent = AgentId::Codex;
        fg_codex.source = Source::Reconciled;
        assert!(super::is_fg_session(&fg_codex));
        assert_eq!(super::session_state_text(&fg_codex), "◐ en ejecución");
        assert_eq!(super::session_hint(&fg_codex), Some("sin hooks"));
        fg_codex.state = SessionState::Done;
        assert_eq!(super::session_state_text(&fg_codex), "✓ Terminado");
        assert_eq!(super::session_hint(&fg_codex), Some("sin hooks"));
        fg_codex.state = SessionState::WaitingPermission;
        assert_eq!(super::session_state_text(&fg_codex), "◆ Esperando permiso");
        assert_eq!(
            super::session_hint(&fg_codex),
            Some("Responde en el terminal ›")
        );

        let mut fg_gemini = sv("fg:gemini:proj-1", SessionState::Working);
        fg_gemini.agent = AgentId::Gemini;
        fg_gemini.source = Source::Reconciled;
        assert!(super::is_fg_session(&fg_gemini));
        assert_eq!(super::session_state_text(&fg_gemini), "◐ en ejecución");
        assert_eq!(super::session_hint(&fg_gemini), Some("sin hooks"));

        let mut fg_opencode = sv("fg:opencode:proj-2", SessionState::Working);
        fg_opencode.agent = AgentId::OpenCode;
        fg_opencode.source = Source::Reconciled;
        assert!(super::is_fg_session(&fg_opencode));
        assert_eq!(super::session_state_text(&fg_opencode), "◐ en ejecución");
        assert_eq!(super::session_hint(&fg_opencode), Some("sin hooks"));

        let mut hooked_codex = sv(
            "01941234-5678-7abc-8def-0123456789ab",
            SessionState::Working,
        );
        hooked_codex.agent = AgentId::Codex;
        assert!(!super::is_fg_session(&hooked_codex));
        assert_eq!(super::session_state_text(&hooked_codex), "◐ Trabajando");
        assert_eq!(super::session_hint(&hooked_codex), None);
    }

    #[test]
    fn sugerencia_de_reanudacion_por_agente_y_gemini_sin_reanudar() {
        use agm_core::claude::AgentId;
        assert!(super::supports_resume(AgentId::Claude));
        assert!(super::supports_resume(AgentId::Antigravity));
        assert!(super::supports_resume(AgentId::Codex));
        assert!(super::supports_resume(AgentId::OpenCode));
        assert!(!super::supports_resume(AgentId::Gemini));

        assert_eq!(
            super::resume_hint(AgentId::Claude, "s1").as_deref(),
            Some("claude --resume s1")
        );
        assert_eq!(
            super::resume_hint(AgentId::Antigravity, "s2").as_deref(),
            Some("agy --resume s2")
        );
        assert_eq!(
            super::resume_hint(AgentId::Codex, "01941234-5678-7abc-8def-0123456789ab").as_deref(),
            Some("codex resume 01941234-5678-7abc-8def-0123456789ab")
        );
        assert_eq!(
            super::resume_hint(AgentId::Codex, "fg:codex:proj-0").as_deref(),
            None
        );
        assert_eq!(
            super::resume_hint(AgentId::Codex, "malo; rm -rf ~").as_deref(),
            None
        );
        assert_eq!(
            super::resume_hint(AgentId::OpenCode, "ses_abc-123").as_deref(),
            Some("opencode --session ses_abc-123")
        );
        assert_eq!(
            super::resume_hint(AgentId::OpenCode, "fg:opencode:proj-2").as_deref(),
            None
        );
        assert_eq!(
            super::resume_hint(AgentId::OpenCode, "malo; rm -rf ~").as_deref(),
            None
        );
        assert_eq!(super::resume_hint(AgentId::Gemini, "g1"), None);
        assert_eq!(
            super::resume_hint(AgentId::Gemini, "fg:gemini:proj-0"),
            None
        );
    }
}
