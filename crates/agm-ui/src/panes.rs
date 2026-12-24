//! Paneles y divisiones de una pestaña (story 09, FR-7). La geometría y las reglas viven en `agm_core::layout`;
//! aquí solo se pintan (flexbox anidado: las proporciones y los separadores los resuelve el motor de layout) y se
//! cablean ratón y foco. Cada panel es una sesión tmux propia `<proyecto>-<n>` con su `TermView`.
use crate::action_icon::{button, glyph, Icon};
use crate::tabs::{BodyFocus, WorkspaceView};
use crate::term_view::TermView;
use crate::theme::{self as th, ActiveTheme};
use agm_core::layout::{Axis, Layout, Node, PaneId, PaneKind, SEP};
use agm_core::model::{self, LiveSession, Tab};
use agm_core::panel::SessionState;
use agm_core::state::{LayoutState, PaneState};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::collections::{BTreeMap, HashMap};

pub struct Pane {
    pub view: Entity<TermView>,
    pub started: bool,
    pub session: String,
    pub kind: PaneKind,
    /// Referencia de este panel, independiente del foco y de la sesión principal de la pestaña.
    pub conversation_id: Option<String>,
    /// Story 115 (FR-91, S222): nombre y número que el usuario dio a la fila de la lista (solo etiqueta; la sesión no cambia).
    pub label: Option<String>,
    pub num: Option<u32>,
}

/// Los paneles de una pestaña. El panel 0 es el de la pestaña (su sesión es `Tab::session`).
pub struct TabPanes {
    pub layout: Layout,
    pub panes: HashMap<PaneId, Pane>,
    /// Ancla remota estable de esta pestaña durante su vida, incluso si se cierra el panel inicial.
    pub remote_anchor: EntityId,
    /// Story 56 (FR-36): panel maximizado (zoom propio de la UI; el `Layout` no cambia). Invariante: si es `Some`, es el
    /// panel con foco y hay ≥ 2 paneles (`sync_zoom`).
    pub maximized: Option<PaneId>,
}

impl TabPanes {
    pub fn new(view: Entity<TermView>, session: &str, cmd: &str) -> TabPanes {
        let remote_anchor = view.entity_id();
        let mut panes = HashMap::new();
        panes.insert(
            0,
            Pane {
                view,
                started: false,
                session: session.to_string(),
                kind: kind_of(cmd),
                conversation_id: None,
                label: None,
                num: None,
            },
        );
        TabPanes {
            layout: Layout::new(),
            panes,
            remote_anchor,
            maximized: None,
        }
    }

    /// Reconstruye los paneles de una pestaña desde su layout guardado (ya validado por `Workspace::from_state_checked`);
    /// sin layout, o si `Layout::import` lo rechaza, un único panel con la sesión de la pestaña.
    pub fn restore(
        tab: &Tab,
        claude_cmd: &str,
        mut make: impl FnMut(&Tab) -> Entity<TermView>,
    ) -> TabPanes {
        if let Some((l, layout)) = tab
            .layout
            .as_ref()
            .and_then(|l| Layout::import(l).map(|x| (l, x)))
        {
            let mut panes = HashMap::new();
            let mut remote_anchor = None;
            for p in &l.panes {
                let (kind, pane_tab) = restore_pane(tab, p, claude_cmd);
                let view = make(&pane_tab);
                remote_anchor.get_or_insert_with(|| view.entity_id());
                panes.insert(
                    p.id,
                    Pane {
                        view,
                        started: false,
                        session: p.session.clone(),
                        kind,
                        conversation_id: p
                            .conversation_id
                            .clone()
                            .filter(|_| !pane_tab.first_args.is_empty()),
                        label: p.label.clone(),
                        num: p.num,
                    },
                );
            }
            // Zoom persistido (aditivo): un id que no existe se ignora; uno válido pasa a ser también el foco.
            let mut layout = layout;
            let maximized = l
                .maximized
                .filter(|m| layout.panes().contains(m) && layout.len() > 1);
            if let Some(m) = maximized {
                layout.set_focus(m);
            }
            return TabPanes {
                layout,
                panes,
                remote_anchor: remote_anchor.expect("validated layout has at least one pane"),
                maximized,
            };
        }
        TabPanes::new(make(tab), &tab.session, &tab.cmd)
    }

    /// Story 163 (FR-111, S333): construye `TabPanes` desde una plantilla de layout (`LayoutState`), asignando sesiones
    /// tmux FRESCAS a cada panel (nunca reutiliza las de la plantilla ni sesiones vivas/reservadas) y devolviendo los
    /// comandos iniciales de los paneles `bash` (`(EntityId, command)` para ejecutar tras `TermEvent::StartDone`).
    pub fn from_state(
        state: &LayoutState,
        cmds: &BTreeMap<u32, String>,
        tab: &Tab,
        claude_cmd: &str,
        used: &mut Vec<String>,
        live: &[LiveSession],
        mut make: impl FnMut(&Tab) -> Entity<TermView>,
    ) -> Option<(TabPanes, Vec<(EntityId, String)>)> {
        let (layout, maximized, planned) =
            plan_from_state(state, cmds, tab, claude_cmd, used, live)?;
        let mut panes = HashMap::new();
        let mut remote_anchor = None;
        let mut init_cmds = Vec::new();
        for pp in planned {
            let view = make(&pp.tab);
            remote_anchor.get_or_insert_with(|| view.entity_id());
            if let Some(cmd) = pp.init_cmd {
                init_cmds.push((view.entity_id(), cmd));
            }
            panes.insert(
                pp.id,
                Pane {
                    view,
                    started: false,
                    session: pp.session,
                    kind: pp.kind,
                    conversation_id: None,
                    label: pp.label,
                    num: pp.num,
                },
            );
        }
        Some((
            TabPanes {
                layout,
                panes,
                remote_anchor: remote_anchor?,
                maximized,
            },
            init_cmds,
        ))
    }

    /// Sesión representativa de la pestaña (panel 0, si no el enfocado, si no el primero en orden).
    pub fn primary_session(&self) -> Option<String> {
        self.panes
            .get(&0)
            .or_else(|| self.focused())
            .or_else(|| {
                self.layout
                    .order()
                    .into_iter()
                    .next()
                    .and_then(|id| self.panes.get(&id))
            })
            .map(|p| p.session.clone())
    }

    /// Layout para `state.json`: árbol, tamaños, foco y, por panel, sesión y tipo.
    pub fn export(&self) -> LayoutState {
        let panes = self
            .layout
            .panes()
            .into_iter()
            .filter_map(|id| {
                self.panes.get(&id).map(|p| PaneState {
                    id,
                    session: p.session.clone(),
                    kind: p.kind.agent().map_or("bash", |agent| agent.id()).into(),
                    conversation_id: p.conversation_id.clone(),
                    label: p.label.clone(),
                    num: p.num,
                })
            })
            .collect();
        LayoutState {
            maximized: self.zoomed(),
            ..self.layout.export(panes)
        }
    }

    /// Panel maximizado vigente (coherente con el layout: ≥ 2 paneles y es el que tiene el foco).
    pub fn zoomed(&self) -> Option<PaneId> {
        self.layout.normalize_zoom(self.maximized)
    }

    /// Tras cualquier cambio de foco o de paneles (abrir, cerrar, navegar): el maximizado sigue al foco; sin ≥ 2 paneles
    /// desaparece. Así nunca hay un panel oculto e inalcanzable ni un maximizado que ya no existe (story 56).
    pub fn sync_zoom(&mut self) {
        self.maximized = self.layout.normalize_zoom(self.maximized);
    }

    /// Maximiza el panel con foco, o restaura si ya hay uno. `false` con un solo panel (nada que maximizar).
    pub fn toggle_zoom(&mut self) -> bool {
        if self.layout.len() < 2 {
            self.maximized = None;
            return false;
        }
        self.maximized = if self.maximized.is_some() {
            None
        } else {
            Some(self.layout.focus())
        };
        true
    }

    pub fn sessions(&self) -> Vec<String> {
        let mut ids = self.layout.panes();
        ids.sort();
        ids.iter()
            .filter_map(|i| self.panes.get(i))
            .map(|p| p.session.clone())
            .collect()
    }

    pub fn focused(&self) -> Option<&Pane> {
        self.panes.get(&self.layout.focus())
    }
}

/// Tipo de panel desde su representación en `PaneState.kind`.
pub fn pane_kind_from_str(s: &str) -> PaneKind {
    PaneKind::from_name(s).unwrap_or(PaneKind::Claude)
}

/// Restauración de una pestaña guardada o desacoplada. Los argumentos proceden
/// exclusivamente del ID de esta hoja, incluso si la pestaña cambió de sesión principal.
fn restore_pane(tab: &Tab, pane: &PaneState, claude_cmd: &str) -> (PaneKind, Tab) {
    let kind = PaneKind::from_name(&pane.kind);
    let first_args = kind
        .and_then(|k| k.resume_args(pane.conversation_id.as_deref()?))
        .unwrap_or_default();
    let kind = kind.unwrap_or(PaneKind::Claude);
    let launch = Tab {
        session: pane.session.clone(),
        cmd: cmd_for(kind, claude_cmd),
        layout: None,
        file: None,
        first_args,
        ..tab.clone()
    };
    (kind, launch)
}

/// Primera sesión `<slug>-<n>` que NO está en `used` ni existe en `live` (S333: al aplicar una plantilla de layout
/// siempre se crean sesiones tmux nuevas, nunca se reutilizan sesiones existentes).
pub fn pick_fresh_session(slug: &str, used: &[String], live: &[LiveSession]) -> String {
    (0u32..)
        .map(|n| model::session_name(slug, n))
        .find(|s| !used.iter().any(|u| u == s) && !live.iter().any(|l| &l.name == s))
        .unwrap()
}

/// Panel planificado al importar una plantilla de layout (puro, sin GPUI).
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedPane {
    pub id: PaneId,
    pub kind: PaneKind,
    pub session: String,
    pub tab: Tab,
    pub init_cmd: Option<String>,
    pub label: Option<String>,
    pub num: Option<u32>,
}

/// Plan puro para [`TabPanes::from_state`] (S333): valida estructura (`Layout::import`), asigna sesiones frescas a cada
/// panel y conserva los comandos iniciales únicamente para paneles `Bash` (los paneles de agente arrancan limpios).
pub fn plan_from_state(
    state: &LayoutState,
    cmds: &BTreeMap<u32, String>,
    tab: &Tab,
    claude_cmd: &str,
    used: &mut Vec<String>,
    live: &[LiveSession],
) -> Option<(Layout, Option<PaneId>, Vec<PlannedPane>)> {
    let mut layout = Layout::import(state)?;
    let slug = model::session_slug(&tab.project);
    let mut planned = Vec::with_capacity(state.panes.len());
    for p in &state.panes {
        let kind = pane_kind_from_str(&p.kind);
        let session = pick_fresh_session(&slug, used, live);
        used.push(session.clone());
        let pane_tab = Tab {
            session: session.clone(),
            cmd: cmd_for(kind, claude_cmd),
            layout: None,
            file: None,
            first_args: Vec::new(), // S328: nunca se hereda; agentes arrancan limpios
            ..tab.clone()
        };
        let init_cmd = (kind == PaneKind::Bash)
            .then(|| cmds.get(&p.id))
            .flatten()
            .map(|s| s.trim())
            .filter(|s| {
                !s.is_empty()
                    && s.chars().count() <= agm_core::library::MAX_CMD
                    && agm_core::tasks::valid_command(s)
            })
            .map(str::to_string);
        planned.push(PlannedPane {
            id: p.id,
            kind,
            session,
            tab: pane_tab,
            init_cmd,
            label: p.label.clone(),
            num: p.num,
        });
    }
    let maximized = state
        .maximized
        .filter(|m| layout.panes().contains(m) && layout.len() > 1);
    if let Some(m) = maximized {
        layout.set_focus(m);
    }
    Some((layout, maximized, planned))
}

/// Comando de la pestaña nueva (story 40, FR-27): un shell; `claude` solo con «Abrir Claude aquí».
pub const SHELL_CMD: &str = "bash";

/// `bash` -> panel de bash; `agy` -> Antigravity; `codex` -> Codex; `opencode` -> OpenCode; cualquier otra cosa (`claude`…) -> Claude.
pub fn kind_of(cmd: &str) -> PaneKind {
    match cmd.split_whitespace().next().unwrap_or("") {
        "bash" | "sh" | "zsh" => PaneKind::Bash,
        "agy" => PaneKind::Antigravity,
        "codex" | "codex-cli" => PaneKind::Codex,
        "opencode" | "opencode-cli" => PaneKind::OpenCode,
        _ => PaneKind::Claude,
    }
}

/// Comando de un panel: `bash`, `agy`, `codex`, `opencode`, o el comando de Claude de `WorkspaceConfig.cmd` (`claude` por defecto; story 40, S62).
pub fn cmd_for(kind: PaneKind, claude_cmd: &str) -> String {
    match kind {
        PaneKind::Bash => "bash".into(),
        PaneKind::Antigravity => "agy".into(),
        PaneKind::Codex => "codex".into(),
        PaneKind::OpenCode => "opencode".into(),
        PaneKind::Claude => {
            if agm_core::recover::is_claude_cmd(claude_cmd) {
                claude_cmd.to_string()
            } else {
                "claude".into()
            }
        }
    }
}

/// Texto del indicador de la cabecera de un panel maximizado: «n / m» (story 56, FR-36).
pub fn zoom_label(n: usize, m: usize) -> String {
    format!("{n} / {m}")
}

/// Controles de la cabecera de un panel con ≥ 2 terminales: con uno maximizado, indicador + anterior/siguiente +
/// «Restaurar»; si no, «Maximizar». Solo el panel con foco muestra los de navegación.
fn zoom_controls(tp: &TabPanes, id: PaneId, cx: &mut Context<WorkspaceView>) -> Div {
    let t = cx.theme();
    let zoomed = tp.zoomed() == Some(id);
    let pos = tp.layout.position_of(id);
    // QA 56 D1: la fila puede encogerse (`min_w_0`) y solo el indicador se recorta con elipsis; los botones son `flex_none`
    // y quedan siempre enteros, también con el terminal en su ancho mínimo (visor abierto).
    let row = div()
        .flex()
        .flex_row()
        .flex_shrink(1.)
        .min_w_0()
        .overflow_hidden()
        .items_center()
        .gap(px(t.space.s1));
    if zoomed {
        row.when_some(pos, |d, (n, m)| {
            d.child(
                th::text(div(), t.text.xs)
                    .text_color(th::color(t.fg.muted))
                    .flex_shrink(1.)
                    .min_w_0()
                    .truncate()
                    .child(zoom_label(n, m)),
            )
        })
        .child(
            button(
                ("term-ant", id as usize),
                Icon::Left,
                "Terminal anterior",
                t,
            )
            .flex_none()
            .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| this.cycle_terminal(false, cx))),
        )
        .child(
            button(
                ("term-sig", id as usize),
                Icon::Right,
                "Terminal siguiente",
                t,
            )
            .flex_none()
            .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| this.cycle_terminal(true, cx))),
        )
        .child(
            button(
                ("term-restaurar", id as usize),
                Icon::Collapse,
                "Restaurar paneles",
                t,
            )
            .flex_none()
            .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| this.toggle_maximize(cx))),
        )
    } else {
        row.child(
            button(
                ("term-maximizar", id as usize),
                Icon::Expand,
                "Maximizar terminal",
                t,
            )
            .on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| {
                this.focus_pane(id, cx);
                this.toggle_maximize(cx)
            })),
        )
    }
}

/// Carga que viaja con el arrastre de un separador (su ruta en el árbol).
#[derive(Clone)]
pub struct SepDrag(pub Vec<bool>);
struct SepGhost;
impl Render for SepGhost {
    fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_0()
    }
}

fn path_id(prefix: &str, path: &[bool]) -> SharedString {
    format!(
        "{prefix}{}",
        path.iter()
            .map(|b| if *b { '1' } else { '0' })
            .collect::<String>()
    )
    .into()
}

/// Pinta el árbol de la pestaña activa.
/// `pstate`: estado de la sesión de Claude del proyecto (cabecera de los paneles `claude`, story 29).
/// `agg`: estado agregado de la pestaña para el glifo de las filas `claude` de la lista (story 41).
pub fn render_panes(
    tp: &TabPanes,
    dragging: Option<&[bool]>,
    pstate: Option<(SessionState, u64)>,
    agg: Option<SessionState>,
    editing: Option<(PaneId, Entity<crate::tree_view::name_input::NameInput>)>,
    focus: &crate::motion::Selection<BodyFocus>,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let multi = tp.layout.len() > 1;
    // Maximizado (story 56): solo se pinta esa hoja, a toda el área; el árbol del layout no se toca y los demás paneles
    // (sus sesiones) siguen vivos fuera de pantalla.
    let tree = match tp.zoomed() {
        Some(id) => node(
            tp,
            &Node::Leaf(id),
            &mut vec![],
            multi,
            dragging,
            pstate,
            focus,
            cx,
        ),
        None => node(
            tp,
            tp.layout.root(),
            &mut vec![],
            multi,
            dragging,
            pstate,
            focus,
            cx,
        ),
    };
    if !multi {
        return tree;
    }
    // Con ≥ 2 terminales: columna de lista fija a la derecha (story 41, S63).
    div()
        .size_full()
        .flex()
        .flex_row()
        .child(div().flex_1().min_w_0().h_full().child(tree))
        .child(crate::term_list::column(tp, agg, editing, cx))
        .into_any_element()
}

/// Hoja (panel de terminal). Aparte de `node` y sin inline: `node` es recursiva (una vez por nivel de división) y, si
/// llevara el cuerpo de la hoja en su marco, cada nivel costaría decenas de KB de pila en `dev`; con 6 paneles la pila de 1 MB
/// del hilo principal se desbordaba dentro del WndProc (story 122, `0xc000041d`).
#[inline(never)]
fn leaf(
    tp: &TabPanes,
    id: u32,
    multi: bool,
    pstate: Option<(SessionState, u64)>,
    focus: &crate::motion::Selection<BodyFocus>,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    let focus_level = focus.level(|focus| *focus == BodyFocus::Pane(id));
    let view = tp.panes.get(&id).map(|p| p.view.clone());
    // Story 24: «Iniciar sesión» del estado vacío de un panel sin sesión recrea este panel.
    if let Some(v) = &view {
        use agm_core::empty;
        let pane = &tp.panes[&id];
        let acts =
            empty::session_actions(pane.kind == PaneKind::Bash, pane.conversation_id.is_some())
                .iter()
                .map(|&label| {
                    let run = cx.listener(move |this, _: &(), w, cx| match label {
                        empty::CONTINUE => this.restart_pane(id, true, w, cx),
                        empty::HISTORY => this.open_history(w, cx),
                        empty::NEW_CHAT | empty::START => this.restart_pane(id, false, w, cx),
                        empty::CLAUDE_HERE => this.open_claude_here(w, cx),
                        empty::ANTIGRAVITY_HERE => this.open_antigravity_here(w, cx),
                        empty::CODEX_HERE => this.open_codex_here(w, cx),
                        empty::OPENCODE_HERE => this.open_opencode_here(w, cx),
                        _ => unreachable!("acción de panel desconocida"),
                    });
                    crate::empty_state::BandAction::new(
                        label,
                        std::rc::Rc::new(move |w, app| run(&(), w, app)),
                    )
                })
                .collect();
        // Story 52: «Recuperar» de la banda de modo copia de este panel.
        let recover =
            cx.listener(move |this, _: &(), w, cx| this.recover_terminal(Some(id), w, cx));
        v.update(cx, |v, _| {
            v.set_actions(acts);
            v.set_recover_action(std::rc::Rc::new(move |w, app| recover(&(), w, app)));
        });
    }
    let kind = tp.panes.get(&id).map(|p| p.kind);
    let t = cx.theme();
    let name = match kind {
        Some(PaneKind::Bash) => "bash",
        Some(PaneKind::Antigravity) => "agy",
        Some(PaneKind::Codex) => "codex",
        Some(PaneKind::OpenCode) => "opencode",
        _ => "claude",
    };
    // Cabecera por panel (maqueta `Workspace`): `bg.surface`, borde inferior `subtle`; glifo de estado + nombre y, a la
    // derecha del nombre, «Trabajando · desde 18:42» (story 29; solo paneles de agente). Panel con foco: borde de 1 px
    // `border.strong` (gris, no acento).
    let state = pstate.filter(|_| kind.is_some_and(PaneKind::is_agent));
    let header = th::text(div(), t.text.sm)
        .flex_none()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(t.space.s2))
        .h(px(t.heights.pane_header))
        .px(px(t.space.s3))
        .bg(crate::motion::mix(
            th::color(t.bg.surface),
            th::color(t.bg.raised),
            focus_level,
        ))
        .border_b(px(t.borders.hairline))
        .border_color(th::color(t.border.subtle))
        .text_color(crate::motion::mix(
            th::color(t.fg.secondary),
            th::color(t.fg.primary),
            focus_level,
        ))
        .child(glyph(kind.unwrap_or(PaneKind::Bash).into()))
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_weight(th::weight(t.text.md.weight))
                .child(name),
        )
        .when_some(state, |d, (st, since)| {
            d.child(
                div()
                    .flex_none()
                    .text_color(th::color(crate::panel_view::state_colors(t, st).0))
                    .child(st.glyph()),
            )
            .child(
                th::text(div(), t.text.xs)
                    .flex_shrink(1.)
                    .min_w_0()
                    .truncate()
                    .text_color(th::color(t.fg.muted))
                    .child(format!(
                        "{} · {}",
                        st.label(),
                        crate::panel_view::since_label(st, since)
                    )),
            )
        })
        // Con un solo terminal no hay lista: «+» y botones rápidos de agentes en la cabecera.
        .when(!multi, |d| {
            d.child(div().flex_1())
                .child(crate::term_list::actions(id as usize, false, cx))
        })
        // Con ≥ 2 terminales (story 56): indicador «n / m» y botones ‹ › / Maximizar|Restaurar.
        .when(multi, |d| {
            d.child(div().flex_1()).child(zoom_controls(tp, id, cx))
        });
    div()
        .id(("pane", id as usize))
        .size_full()
        .flex()
        .flex_col()
        .border(px(t.borders.hairline))
        .border_color(crate::motion::mix(
            th::color(t.bg.base),
            th::color(t.border.strong),
            if multi { focus_level } else { 0.0 },
        ))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _e: &MouseDownEvent, _w, cx| this.focus_pane(id, cx)),
        )
        .child(header)
        .child(div().flex_1().min_h_0().when_some(view, |d, v| d.child(v)))
        .into_any_element()
}

fn node(
    tp: &TabPanes,
    n: &Node,
    path: &mut Vec<bool>,
    multi: bool,
    dragging: Option<&[bool]>,
    pstate: Option<(SessionState, u64)>,
    focus: &crate::motion::Selection<BodyFocus>,
    cx: &mut Context<WorkspaceView>,
) -> AnyElement {
    match n {
        Node::Leaf(id) => leaf(tp, *id, multi, pstate, focus, cx),
        Node::Split { axis, ratio, a, b } => {
            let here = path.clone();
            let horiz = *axis == Axis::Horizontal;
            let side = |grow: f32| {
                div()
                    .flex_grow(grow)
                    .flex_basis(Pixels::ZERO)
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
            };
            path.push(false);
            let ea = node(tp, a, path, multi, dragging, pstate, focus, cx);
            path.pop();
            path.push(true);
            let eb = node(tp, b, path, multi, dragging, pstate, focus, cx);
            path.pop();
            let p_drag = here.clone();
            // Separador: zona de captura de `SEP` px con una línea de 1 px centrada: `border.default`; `border.strong` al
            // pasar el ratón y `accent` mientras se arrastra (UX §5).
            let t = cx.theme();
            let group: SharedString = path_id("sepg", &here);
            let line = div()
                .id(path_id("sepl", &here))
                .bg(th::color(if dragging == Some(here.as_slice()) {
                    t.accent.base
                } else {
                    t.border.default
                }))
                .group_hover(group.clone(), |s| s.bg(th::color(t.border.strong)))
                .when(horiz, |d| d.w(px(t.borders.hairline)).h_full())
                .when(!horiz, |d| d.h(px(t.borders.hairline)).w_full());
            let sep = div()
                .id(path_id("sep", &here))
                .group(group)
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .bg(th::color(t.bg.base))
                .when(horiz, |d| d.w(px(SEP)).h_full().cursor_col_resize())
                .when(!horiz, |d| d.h(px(SEP)).w_full().cursor_row_resize())
                .child(line)
                .on_drag(SepDrag(here.clone()), |_d, _pos, _w, cx| {
                    cx.new(|_| SepGhost)
                });
            div()
                .id(path_id("split", &here))
                .size_full()
                .flex()
                .when(horiz, |d| d.flex_row())
                .when(!horiz, |d| d.flex_col())
                .on_drag_move::<SepDrag>(cx.listener(
                    move |this, ev: &DragMoveEvent<SepDrag>, _w, cx| {
                        if ev.drag(cx).0 != p_drag {
                            return;
                        }
                        let (pos, size) = if horiz {
                            (
                                f32::from(ev.event.position.x - ev.bounds.origin.x),
                                f32::from(ev.bounds.size.width),
                            )
                        } else {
                            (
                                f32::from(ev.event.position.y - ev.bounds.origin.y),
                                f32::from(ev.bounds.size.height),
                            )
                        };
                        this.drag_sep(&p_drag, pos, size, cx);
                    },
                ))
                .child(side((ratio * 1000.).max(1.)).child(div().size_full().child(ea)))
                .child(sep)
                .child(side(((1. - ratio) * 1000.).max(1.)).child(div().size_full().child(eb)))
                .into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{cmd_for, kind_of, restore_pane, PaneKind, SHELL_CMD};

    #[test]
    fn restaurar_no_hereda_argumentos_ni_cruza_proveedores() {
        let tab = super::Tab {
            session: "p-2".into(),
            cwd: "/p".into(),
            first_args: vec!["--resume".into(), "otro".into()],
            ..Default::default()
        };
        for (kind, cmd, arg) in [
            ("claude", "claude", "--resume"),
            ("antigravity", "agy", "--resume"),
            ("codex", "codex", "resume"),
            ("opencode", "opencode", "--session"),
        ] {
            let mut pane = super::PaneState {
                kind: kind.into(),
                session: "p-1".into(),
                conversation_id: Some("ses-A".into()),
                ..Default::default()
            };
            for config in ["agy", "codex", "otro-comando"] {
                let (_, launch) = restore_pane(&tab, &pane, config);
                assert_eq!(launch.cwd, tab.cwd);
                assert_eq!(launch.session, "p-1");
                assert_eq!(launch.cmd, cmd);
                assert_eq!(launch.first_args, [arg, "ses-A"]);
            }
            pane.conversation_id = None;
            assert!(restore_pane(&tab, &pane, "agy").1.first_args.is_empty());
        }
        for kind in ["bash", "desconocido"] {
            let pane = super::PaneState {
                kind: kind.into(),
                conversation_id: Some("ses-A".into()),
                ..Default::default()
            };
            assert!(restore_pane(&tab, &pane, "agy").1.first_args.is_empty());
        }
    }

    #[test]
    fn comando_por_tipo_de_panel() {
        // story 40: el de Claude sale de WorkspaceConfig.cmd, nunca de Tab.cmd (que en pestañas nuevas es `bash`)
        assert_eq!(cmd_for(PaneKind::Bash, "claude"), "bash");
        assert_eq!(cmd_for(PaneKind::Antigravity, "claude"), "agy");
        assert_eq!(cmd_for(PaneKind::Codex, "claude"), "codex");
        assert_eq!(cmd_for(PaneKind::OpenCode, "claude"), "opencode");
        assert_eq!(cmd_for(PaneKind::Claude, "claude"), "claude");
        assert_eq!(
            cmd_for(PaneKind::Claude, "claude --model x"),
            "claude --model x"
        );
        assert_eq!(
            cmd_for(PaneKind::Claude, "bash"),
            "claude",
            "config absurda: no un shell como claude"
        );
        assert_eq!(kind_of(SHELL_CMD), PaneKind::Bash);
        assert_eq!(kind_of("claude"), PaneKind::Claude);
        assert_eq!(kind_of("agy"), PaneKind::Antigravity);
        assert_eq!(kind_of("codex"), PaneKind::Codex);
        assert_eq!(kind_of("codex-cli"), PaneKind::Codex);
        assert_eq!(kind_of("opencode"), PaneKind::OpenCode);
        assert_eq!(kind_of("opencode-cli"), PaneKind::OpenCode);
    }

    #[test]
    fn un_shell_nunca_se_recupera_con_continue() {
        let sh = cmd_for(PaneKind::Bash, "claude");
        assert!(
            !agm_core::recover::needs_recovery(true, &sh, "p-1", &[]),
            "{sh}"
        );
        for kind in [
            PaneKind::Claude,
            PaneKind::Antigravity,
            PaneKind::Codex,
            PaneKind::OpenCode,
        ] {
            assert!(agm_core::recover::needs_recovery(
                true,
                &cmd_for(kind, "claude"),
                "p-1",
                &[]
            ));
        }
    }

    #[test]
    fn from_state_reproduce_estructura_sesiones_frescas_y_comandos_solo_bash() {
        use agm_core::layout::{Axis, Layout};
        use agm_core::model::{LiveSession, Tab};
        use agm_core::state::{NodeState, PaneState};
        use std::collections::BTreeMap;

        let mut l = Layout::new();
        l.split(Axis::Horizontal);
        l.split(Axis::Vertical);
        let mut st = l.export(vec![
            PaneState {
                id: 0,
                session: "orig-0".into(),
                kind: "bash".into(),
                conversation_id: None,
                label: Some("dev".into()),
                num: None,
            },
            PaneState {
                id: 1,
                session: "orig-1".into(),
                kind: "claude".into(),
                conversation_id: Some("ses-A".into()),
                label: None,
                num: None,
            },
            PaneState {
                id: 2,
                session: "orig-2".into(),
                kind: "bash".into(),
                conversation_id: None,
                label: None,
                num: Some(3),
            },
        ]);
        if let NodeState::Split { ratio, .. } = &mut st.root {
            *ratio = 300_000;
        }
        let mut cmds = BTreeMap::new();
        cmds.insert(0, "pnpm dev".to_string());
        // Aunque hubiese un comando asociado a un panel claude, nunca se ejecuta
        cmds.insert(1, "rm -rf /".to_string());

        let base_tab = Tab {
            project: "mi-app".into(),
            cwd: "/home/u/mi-app".into(),
            origin: r"C:\mi-app".into(),
            session: "mi-app-0".into(),
            cmd: "bash".into(),
            first_args: vec!["--resume".into(), "abc".into()],
            ..Default::default()
        };
        let live = vec![LiveSession {
            name: "mi-app-1".into(),
            cwd: "/home/u/mi-app".into(),
        }];
        let mut used = vec!["mi-app-0".into()];

        let (imported, max, planned) =
            super::plan_from_state(&st, &cmds, &base_tab, "claude", &mut used, &live).unwrap();
        assert!(max.is_none());
        assert_eq!(imported.panes(), vec![0, 1, 2]);
        let exported = imported.export(vec![]);
        assert_eq!(exported.root, st.root);

        // Sesiones frescas: evita mi-app-0 (used) y mi-app-1 (live aunque sea misma cwd)
        let sessions: Vec<&str> = planned.iter().map(|p| p.session.as_str()).collect();
        assert_eq!(sessions, vec!["mi-app-2", "mi-app-3", "mi-app-4"]);

        // Panel 0 (bash): comando inicial, cmd="bash"
        assert_eq!(planned[0].kind, PaneKind::Bash);
        assert_eq!(planned[0].tab.cmd, "bash");
        assert_eq!(planned[0].init_cmd.as_deref(), Some("pnpm dev"));
        assert_eq!(planned[0].label.as_deref(), Some("dev"));
        assert!(planned[0].tab.first_args.is_empty());

        // Panel 1 (claude): arranca limpio sin comando inicial ni first_args
        assert_eq!(planned[1].kind, PaneKind::Claude);
        assert_eq!(planned[1].tab.cmd, "claude");
        assert_eq!(planned[1].init_cmd, None);
        assert!(planned[1].tab.first_args.is_empty());

        // Panel 2 (bash sin comando): cmd="bash", sin init_cmd
        assert_eq!(planned[2].kind, PaneKind::Bash);
        assert_eq!(planned[2].tab.cmd, "bash");
        assert_eq!(planned[2].init_cmd, None);
        assert_eq!(planned[2].num, Some(3));
    }

    #[test]
    fn from_state_rechaza_layout_invalido() {
        use agm_core::model::Tab;
        use agm_core::state::{LayoutState, NodeState};
        use std::collections::BTreeMap;

        let bad = LayoutState {
            root: NodeState::Leaf { id: 0 },
            focus: 0,
            next: 1,
            panes: vec![], // inconsistente: falta el panel 0
            maximized: None,
        };
        let mut used = vec![];
        assert!(super::plan_from_state(
            &bad,
            &BTreeMap::new(),
            &Tab::default(),
            "claude",
            &mut used,
            &[]
        )
        .is_none());
    }

    #[test]
    fn from_state_rechaza_comandos_hostiles_y_deja_limpio_antigravity() {
        use agm_core::layout::{Axis, Layout};
        use agm_core::model::Tab;
        use agm_core::state::PaneState;
        use std::collections::BTreeMap;

        let mut l = Layout::new();
        l.split(Axis::Horizontal);
        l.split(Axis::Vertical);
        l.split(Axis::Vertical);
        let st = l.export(vec![
            PaneState {
                id: 0,
                session: "orig-0".into(),
                kind: "bash".into(),
                ..Default::default()
            },
            PaneState {
                id: 1,
                session: "orig-1".into(),
                kind: "bash".into(),
                ..Default::default()
            },
            PaneState {
                id: 2,
                session: "orig-2".into(),
                kind: "bash".into(),
                ..Default::default()
            },
            PaneState {
                id: 3,
                session: "orig-3".into(),
                kind: "antigravity".into(),
                ..Default::default()
            },
        ]);
        let mut cmds = BTreeMap::new();
        cmds.insert(0, "echo ok\nrm -rf /".to_string());
        cmds.insert(1, "echo \x1b[31mhi\rwhoami".to_string());
        cmds.insert(2, "x".repeat(agm_core::library::MAX_CMD + 1));
        cmds.insert(3, "echo no-agy".to_string());

        let base_tab = Tab {
            project: "mi-app".into(),
            cwd: "/home/u/mi-app".into(),
            first_args: vec!["--resume".into(), "abc".into()],
            ..Default::default()
        };
        let mut used = Vec::new();
        let (_, _, planned) =
            super::plan_from_state(&st, &cmds, &base_tab, "claude", &mut used, &[]).unwrap();

        assert_eq!(planned[0].init_cmd, None);
        assert_eq!(planned[1].init_cmd, None);
        assert_eq!(planned[2].init_cmd, None);
        assert_eq!(planned[3].kind, PaneKind::Antigravity);
        assert_eq!(planned[3].tab.cmd, "agy");
        assert_eq!(planned[3].init_cmd, None);
        assert!(planned[3].tab.first_args.is_empty());
    }

    #[test]
    fn from_state_deja_limpios_codex_y_opencode() {
        use agm_core::layout::{Axis, Layout};
        use agm_core::model::Tab;
        use agm_core::state::PaneState;
        use std::collections::BTreeMap;

        let mut l = Layout::new();
        l.split(Axis::Horizontal);
        l.split(Axis::Vertical);
        let st = l.export(vec![
            PaneState {
                id: 0,
                session: "orig-0".into(),
                kind: "bash".into(),
                ..Default::default()
            },
            PaneState {
                id: 1,
                session: "orig-1".into(),
                kind: "codex".into(),
                ..Default::default()
            },
            PaneState {
                id: 2,
                session: "orig-2".into(),
                kind: "opencode".into(),
                ..Default::default()
            },
        ]);
        let mut cmds = BTreeMap::new();
        cmds.insert(0, "echo ok".to_string());
        cmds.insert(1, "echo no-codex".to_string());
        cmds.insert(2, "echo no-opencode".to_string());

        let base_tab = Tab {
            project: "mi-app".into(),
            cwd: "/home/u/mi-app".into(),
            first_args: vec!["--session".into(), "abc".into()],
            ..Default::default()
        };
        let mut used = Vec::new();
        let (_, _, planned) =
            super::plan_from_state(&st, &cmds, &base_tab, "claude", &mut used, &[]).unwrap();

        assert_eq!(planned[0].kind, PaneKind::Bash);
        assert_eq!(planned[0].init_cmd.as_deref(), Some("echo ok"));

        assert_eq!(planned[1].kind, PaneKind::Codex);
        assert_eq!(planned[1].tab.cmd, "codex");
        assert_eq!(planned[1].init_cmd, None);
        assert!(planned[1].tab.first_args.is_empty());

        assert_eq!(planned[2].kind, PaneKind::OpenCode);
        assert_eq!(planned[2].tab.cmd, "opencode");
        assert_eq!(planned[2].init_cmd, None);
        assert!(planned[2].tab.first_args.is_empty());
    }
}
