//! Modales de cola de prompts y envío múltiple (story 165, FR-107, S329/S330, R104).
//!
//! - [`SendToView`] («Enviar a…», `Ctrl+Shift+Q` o botón del Panel): casillas de sesiones, redacción del prompt y paso
//!   de confirmación con recuento (entrega inmediata vs. en cola vs. omitidas).
//! - [`QueueModalView`] (editor de cola por sesión): pausa/reanudar, reordenar (`↑`/`↓`), editar, borrar, vaciar y añadir
//!   prompts, además del aviso y botón «Instalar hooks» cuando faltan hooks (AC5).
//!
//! Ambos usan `LineEdit` + `EntityInputHandler` propio (`window.handle_input`), por lo que reciben texto (tildes,
//! teclas muertas, AltGr, IME) incluso abiertos desde la pestaña «Panel» donde no hay `TermView` pintado.
use crate::action_icon::{button, button_if, Icon};
use crate::theme::{self as th, ActiveTheme};
use crate::tree_view::name_input::LineEdit;
use agm_core::claude::AgentId;
use agm_core::panel::SessionState;
use agm_core::panel_driver::{HooksState, Link, PanelStatus};
use agm_core::promptq::{
    self, error_msg, QueueBook, SendPlan, SessionQueue, SessionStatus, MAX_ITEMS_PER_SESSION,
};
use agm_theme::Theme;
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

mod recovery;
use recovery::{review_prompt, reviewable, Recovery};

const PREVIEW_LINES: usize = 6;
const PREVIEW_COLS: usize = 80;

/// Motivo general cuando ninguna sesión puede recibir confirmaciones.
pub fn hooks_disabled_reason(st: &PanelStatus) -> Option<&'static str> {
    Some(match (&st.hooks, &st.link) {
        (HooksState::Installed, Link::Up { hooks: true, .. }) => return None,
        (HooksState::Missing, _) => {
            "Hooks sin instalar: la cola automática está deshabilitada hasta instalar los hooks."
        }
        (
            _,
            Link::Up {
                hooks: false,
                busy: true,
                ..
            },
        ) => "Otra ventana de AGCIA tiene el receptor de hooks: cola deshabilitada aquí.",
        (_, Link::Up { hooks: false, .. }) => {
            "El receptor de hooks no está activo: cola deshabilitada."
        }
        (_, Link::Down(_)) => "Sin conexión con el helper de WSL: cola deshabilitada.",
        (_, Link::Connecting) => "Conectando con el receptor de hooks: cola en espera.",
        (HooksState::Unknown, _) => {
            "No se pudo comprobar el estado de los hooks: cola deshabilitada."
        }
    })
}

/// Un proveedor configurado puede convivir con otros que requieren instalación o actualización.
pub(crate) fn queue_warning(
    status: &PanelStatus,
    agents: impl IntoIterator<Item = AgentId>,
) -> Option<String> {
    if let Some(reason) = hooks_disabled_reason(status) {
        return Some(reason.to_owned());
    }
    let mut affected = Vec::new();
    for agent in agents {
        if !status.hooks_available(agent) && !affected.contains(&agent.label()) {
            affected.push(agent.label());
        }
    }
    (!affected.is_empty()).then(|| {
        format!(
        "Cola deshabilitada para {}. Revisa los hooks y las funciones del helper en Diagnóstico.",
        affected.join(", ")
    )
    })
}

/// Identidad seleccionada. Una actualización del panel nunca sustituye la conversación marcada.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptDestination {
    pub session_id: String,
    pub project_id: String,
    pub agent: AgentId,
    pub cwd: String,
    pub pid: Option<u32>,
}

/// Vínculo presentado al usuario. Incluye la instancia de la vista por si se reutiliza el nombre tmux.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedTarget {
    pub dest: PromptDestination,
    pub pid: u32,
    pub pane_session: String,
    pub pane_id: agm_core::layout::PaneId,
    pub view_id: u64,
    pub launch_nonce: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendTarget {
    pub dest: PromptDestination,
    pub project_name: String,
    pub session_name: String,
    pub state: SessionState,
    pub has_pending: bool,
    pub queue_len: usize,
    pub in_flight: bool,
    pub checked: bool,
}

impl SendTarget {
    pub fn as_status(&self) -> SessionStatus<'_> {
        SessionStatus::new(
            &self.dest.session_id,
            self.dest.agent,
            self.state,
            self.has_pending,
        )
    }

    pub fn display_title(&self) -> String {
        format!("{} · {}", self.project_name, self.session_name)
    }
}

/// Resumen legible de un [`SendPlan`] para la pantalla de confirmación (AC1, AC2).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlanSummary {
    pub now_names: Vec<String>,
    pub queued_names: Vec<String>,
    pub skipped_reasons: Vec<(String, &'static str)>,
    pub deliverable_count: usize,
}

pub fn build_plan_summary(
    plan: &SendPlan,
    targets: &[SendTarget],
    verified: &[VerifiedTarget],
) -> PlanSummary {
    let label_of = |sid: &str| -> String {
        let title = targets
            .iter()
            .find(|t| t.dest.session_id == sid)
            .map(SendTarget::display_title)
            .unwrap_or_else(|| sid.to_string());
        match verified.iter().find(|v| v.dest.session_id == sid) {
            Some(v) => format!(
                "{title} · {} · {sid} · panel {} · PID {} · {}",
                v.dest.agent.label(),
                v.pane_session,
                v.pid,
                v.dest.cwd
            ),
            None => title,
        }
    };
    let now_names: Vec<String> = plan.now.iter().map(|s| label_of(s)).collect();
    let queued_names: Vec<String> = plan.queued.iter().map(|s| label_of(s)).collect();
    let skipped_reasons: Vec<(String, &'static str)> = plan
        .skipped
        .iter()
        .map(|sk| (label_of(&sk.session_id), sk.reason.label()))
        .collect();
    let deliverable_count = now_names.len() + queued_names.len();
    PlanSummary {
        now_names,
        queued_names,
        skipped_reasons,
        deliverable_count,
    }
}

/// Inserta texto en `LineEdit` permitiendo `\n` y `\t` (normaliza `\r\n`/`\r` → `\n` y filtra otros controles).
pub fn insert_prompt_text(ed: &mut LineEdit, s: &str) {
    let norm = s.replace("\r\n", "\n").replace('\r', "\n");
    let clean: String = norm
        .chars()
        .filter(|&c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect();
    let r = ed.sel();
    ed.text.replace_range(r.clone(), &clean);
    let pos = r.start + clean.len();
    ed.anchor = pos;
    ed.cursor = pos;
}

fn preview_lines(text: &str) -> Vec<String> {
    let norm = text.replace("\r\n", "\n").replace('\r', "\n");
    let total = norm.lines().count().max(1);
    let mut lines: Vec<String> = norm
        .lines()
        .take(PREVIEW_LINES)
        .map(|l| {
            let mut s: String = l.chars().take(PREVIEW_COLS).collect();
            if l.chars().count() > PREVIEW_COLS {
                s.push('…');
            }
            s
        })
        .collect();
    if total > PREVIEW_LINES {
        lines.push(format!("… (+{} líneas)", total - PREVIEW_LINES));
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

fn single_line_display(text: &str) -> String {
    text.replace("\r\n", " ↵ ")
        .replace(['\r', '\n'], " ↵ ")
        .replace('\t', "  ")
}

/// Aplica atajos comunes de edición sobre `LineEdit` (flechas, Inicio/Fin, Supr, Retroceso, Ctrl+A/C/X/V, Shift+Intro).
/// Devuelve `true` si consumió la tecla.
fn handle_line_edit_key(
    ed: &mut LineEdit,
    preedit: &mut String,
    ev: &KeyDownEvent,
    cx: &mut App,
) -> bool {
    let ks = &ev.keystroke;
    let m = &ks.modifiers;
    let key = ks.key.as_str();
    match key {
        "enter" if m.shift && !m.control && !m.alt && !m.platform => {
            preedit.clear();
            insert_prompt_text(ed, "\n");
            true
        }
        "left" if !m.control && !m.alt => {
            ed.left(m.shift);
            true
        }
        "right" if !m.control && !m.alt => {
            ed.right(m.shift);
            true
        }
        "home" if !m.control && !m.alt => {
            ed.home(m.shift);
            true
        }
        "end" if !m.control && !m.alt => {
            ed.end(m.shift);
            true
        }
        "backspace" if preedit.is_empty() && !m.alt => {
            if m.control {
                ed.select_all();
            }
            ed.backspace();
            true
        }
        "delete" if preedit.is_empty() && !m.alt => {
            ed.delete();
            true
        }
        "a" if m.control && !m.alt && !m.shift && !m.platform => {
            ed.select_all();
            true
        }
        "c" if m.control && !m.alt && !m.shift && !m.platform => {
            let s = ed.selected().to_string();
            if !s.is_empty() {
                cx.write_to_clipboard(ClipboardItem::new_string(s));
            }
            true
        }
        "x" if m.control && !m.alt && !m.shift && !m.platform => {
            let s = ed.selected().to_string();
            if !s.is_empty() {
                cx.write_to_clipboard(ClipboardItem::new_string(s));
                ed.insert("");
            }
            true
        }
        "v" if m.control && !m.alt && !m.platform => {
            preedit.clear();
            if let Some(txt) = cx.read_from_clipboard().and_then(|c| c.text()) {
                insert_prompt_text(ed, &txt);
            }
            true
        }
        _ => false,
    }
}

fn checkbox_box(t: &Theme, checked: bool) -> Div {
    let c = th::color;
    div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size(px(t.heights.checkbox))
        .rounded(px(t.radii.sm))
        .border(px(t.borders.hairline))
        .border_color(c(if checked {
            t.accent.base
        } else {
            t.border.strong
        }))
        .when(checked, |b| {
            b.bg(c(t.accent.base))
                .text_color(c(t.accent.on_accent))
                .child("✓")
        })
}

fn render_input_box<V: 'static + EntityInputHandler + Render>(
    t: &Theme,
    id: &'static str,
    ed: &LineEdit,
    preedit: &str,
    placeholder: &str,
    has_err: bool,
    focus: &FocusHandle,
    bounds: &Rc<Cell<Bounds<Pixels>>>,
    ent: Entity<V>,
) -> Stateful<Div> {
    let c = th::color;
    let s = ed.sel();
    let before = single_line_display(&ed.text[..s.start]);
    let mid = single_line_display(&ed.text[s.clone()]);
    let after = single_line_display(&ed.text[s.end..]);
    let caret_at_end = ed.cursor == s.end;
    let caret = || {
        div()
            .w(px(t.borders.marker))
            .h(px(t.text.base.size))
            .flex_none()
            .bg(c(t.accent.base))
    };
    let empty = ed.text.is_empty() && preedit.is_empty();
    let focus_c = focus.clone();
    let bb = bounds.clone();
    th::text(div(), t.text.base)
        .id(id)
        .relative()
        .w_full()
        .min_h(px(t.heights.palette_field))
        .px(px(t.space.s3))
        .py(px(t.space.s2))
        .flex()
        .flex_row()
        .items_center()
        .overflow_hidden()
        .whitespace_nowrap()
        .bg(c(t.bg.base))
        .border(px(t.borders.hairline))
        .border_color(c(if has_err {
            t.status.error.fg
        } else {
            t.accent.base
        }))
        .rounded(px(t.radii.md))
        .text_color(c(t.fg.primary))
        .on_any_mouse_down(|_e, _w, cx| cx.stop_propagation())
        .when(empty, |d| {
            d.child(caret()).child(
                div()
                    .ml(px(t.space.s1))
                    .text_color(c(t.fg.muted))
                    .child(placeholder.to_string()),
            )
        })
        .when(!empty, |d| {
            d.child(div().flex_none().child(before))
                .when(!caret_at_end, |d| d.child(caret()))
                .when(!mid.is_empty(), |d| {
                    d.child(div().flex_none().bg(c(t.selection)).child(mid))
                })
                .when(caret_at_end, |d| d.child(caret()))
                .when(!preedit.is_empty(), |d| {
                    d.child(div().flex_none().underline().child(preedit.to_string()))
                })
                .child(div().flex_none().child(after))
        })
        .child(
            canvas(
                move |b, _w, _cx| {
                    bb.set(b);
                    b
                },
                move |b, _s, w, cx| {
                    w.handle_input(&focus_c, ElementInputHandler::new(b, ent.clone()), cx)
                },
            )
            .absolute()
            .size_full(),
        )
}

fn render_hooks_banner(
    t: &Theme,
    id_prefix: &str,
    msg: &str,
    can_install: bool,
    on_install: impl Fn(&mut App) + 'static,
) -> Div {
    let c = th::color;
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
            th::text(div(), t.text.xs)
                .flex_1()
                .min_w_0()
                .text_color(c(t.status.warn.fg))
                .child(msg.to_string()),
        )
        .when(can_install, |d| {
            d.child(
                th::text(
                    th::control_button(SharedString::from(format!("{id_prefix}-hooks")), t),
                    t.text.xs,
                )
                .h(px(t.heights.button))
                .px(px(t.space.s2))
                .rounded(px(t.radii.md))
                .on_click(move |_e, _w, cx| {
                    cx.stop_propagation();
                    on_install(cx);
                })
                .child("Instalar hooks"),
            )
        })
}

fn agent_chip(t: &Theme, agent: AgentId) -> Div {
    crate::panel_view::agent_tag(t, agent)
}

fn state_badge(t: &Theme, st: SessionState) -> Div {
    let (fg, tint) = crate::panel_view::state_colors(t, st);
    th::text(div(), t.text.xs)
        .flex_none()
        .px(px(t.space.s2))
        .rounded(px(t.radii.sm))
        .bg(th::color(tint))
        .text_color(th::color(fg))
        .child(format!("{} {}", st.glyph(), st.label()))
}

// =================================================================================================
// Modal 1: «Enviar a…» (FR-107, AC1, AC2)
// =================================================================================================

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendToEvent {
    Close,
    InstallHooks,
    Review(Vec<PromptDestination>),
    Resolve(String, u64, bool),
    Reassign(String, Box<VerifiedTarget>),
    Send {
        text: String,
        selected: Vec<VerifiedTarget>,
        plan: SendPlan,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum SendStep {
    Compose,
    Recover(Recovery),
    Reviewing(SendPlan),
    Confirm(SendPlan, Vec<VerifiedTarget>),
}

pub struct SendToView {
    targets: Vec<SendTarget>,
    book: QueueBook,
    hooks_status: PanelStatus,
    hooks_msg: Option<String>,
    storage_notice: Option<&'static str>,
    can_install_hooks: bool,
    step: SendStep,
    recovery_index: usize,
    ed: LineEdit,
    preedit: String,
    focus: FocusHandle,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    want_focus: bool,
    error: Option<String>,
    scroll: ScrollHandle,
    appear: crate::motion::Motion,
}

impl EventEmitter<SendToEvent> for SendToView {}

impl SendToView {
    pub fn new(
        targets: Vec<SendTarget>,
        book: QueueBook,
        status: &PanelStatus,
        can_install_hooks: bool,
        draft: &str,
        storage_notice: Option<&'static str>,
        cx: &mut Context<Self>,
    ) -> Self {
        SendToView {
            hooks_msg: queue_warning(status, targets.iter().map(|t| t.dest.agent)),
            hooks_status: status.clone(),
            targets,
            book,
            storage_notice,
            can_install_hooks,
            step: SendStep::Compose,
            recovery_index: 0,
            ed: LineEdit::new(draft, draft.len()..draft.len()),
            preedit: String::new(),
            focus: cx.focus_handle(),
            bounds: Rc::new(Cell::new(Bounds::default())),
            want_focus: true,
            error: None,
            scroll: ScrollHandle::new(),
            appear: crate::motion::entrance_motion(cx.theme()),
        }
    }

    /// Actualiza estado de sesiones/hooks mientras el modal está abierto.
    pub fn sync_status(
        &mut self,
        targets: Vec<SendTarget>,
        book: QueueBook,
        status: &PanelStatus,
        cx: &mut Context<Self>,
    ) {
        let checked = self.checked_count();
        self.targets = targets
            .into_iter()
            .map(|mut t| {
                t.checked = self
                    .targets
                    .iter()
                    .any(|old| old.checked && old.dest == t.dest);
                t
            })
            .collect();
        self.book = book;
        let lost_hooks = self.targets.iter().any(|t| {
            t.checked
                && self.hooks_status.hooks_available(t.dest.agent)
                && !status.hooks_available(t.dest.agent)
        });
        self.hooks_status = status.clone();
        self.hooks_msg = queue_warning(status, self.targets.iter().map(|t| t.dest.agent));
        let changed = match &self.step {
            SendStep::Compose => false,
            SendStep::Recover(_) => {
                self.sync_recovery(cx);
                return;
            }
            SendStep::Reviewing(plan) | SendStep::Confirm(plan, _) => {
                lost_hooks || *plan != self.build_plan()
            }
        };
        if changed || self.checked_count() != checked {
            self.review_failed(
                "Cambió el destino o su estado. Revisa la selección antes de enviar.",
                cx,
            );
        }
        cx.notify();
    }

    fn review_failed(&mut self, why: &str, cx: &mut Context<Self>) {
        self.step = SendStep::Compose;
        self.error = Some(why.to_string());
        self.want_focus = true;
        cx.notify();
    }

    pub fn reviewed(
        &mut self,
        result: Result<Vec<VerifiedTarget>, String>,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.step, SendStep::Recover(_)) {
            self.reviewed_destination(result, cx);
            return;
        }
        let SendStep::Reviewing(plan) = &self.step else {
            return;
        };
        match result {
            Err(why) => self.review_failed(&why, cx),
            Ok(verified) => {
                if verified.len() != plan.now.len() + plan.queued.len()
                    || verified
                        .iter()
                        .any(|v| !self.targets.iter().any(|t| t.checked && t.dest == v.dest))
                {
                    self.review_failed("Cambió la selección. Vuelve a revisar el envío.", cx);
                    return;
                }
                self.step = SendStep::Confirm(plan.clone(), verified);
                cx.notify();
            }
        }
    }

    pub fn selected_ids(&self) -> Vec<String> {
        self.targets
            .iter()
            .filter(|t| t.checked)
            .map(|t| t.dest.session_id.clone())
            .collect()
    }

    fn checked_count(&self) -> usize {
        self.targets.iter().filter(|t| t.checked).count()
    }

    fn toggle_idx(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(t) = self.targets.get_mut(i) {
            t.checked = !t.checked;
            self.error = None;
            cx.notify();
        }
    }

    fn mark_only_ready(&mut self, cx: &mut Context<Self>) {
        for t in &mut self.targets {
            t.checked = promptq::is_eligible(t.state, t.has_pending);
        }
        self.error = None;
        cx.notify();
    }

    fn mark_all(&mut self, on: bool, cx: &mut Context<Self>) {
        for t in &mut self.targets {
            t.checked = on;
        }
        self.error = None;
        cx.notify();
    }

    fn build_plan(&self) -> SendPlan {
        let sel: Vec<String> = self.selected_ids();
        let sel_ref: Vec<&str> = sel.iter().map(String::as_str).collect();
        let statuses = self.targets.iter().map(SendTarget::as_status);
        self.book.plan_send(&sel_ref, statuses, &self.hooks_status)
    }

    fn proceed(&mut self, cx: &mut Context<Self>) {
        if self.storage_notice.is_some() {
            return;
        }
        if self.checked_count() == 0 {
            self.error = Some("Marca al menos una sesión.".into());
            cx.notify();
            return;
        }
        match promptq::validate_text(&self.ed.text) {
            Ok(_) => {
                self.error = None;
                let plan = self.build_plan();
                let selected = self
                    .targets
                    .iter()
                    .filter(|t| {
                        t.checked
                            && (plan.now.contains(&t.dest.session_id)
                                || plan.queued.contains(&t.dest.session_id))
                    })
                    .map(|t| t.dest.clone())
                    .collect::<Vec<_>>();
                if selected.is_empty() {
                    self.step = SendStep::Confirm(plan, vec![]);
                } else {
                    self.step = SendStep::Reviewing(plan);
                    cx.emit(SendToEvent::Review(selected));
                }
                cx.notify();
            }
            Err(e) => {
                self.error = Some(error_msg(&e).into());
                cx.notify();
            }
        }
    }

    fn confirm_send(&mut self, cx: &mut Context<Self>) {
        let plan = self.build_plan();
        if plan.now.is_empty() && plan.queued.is_empty() {
            self.error = Some("Ninguna sesión marcada puede recibir ni encolar el prompt.".into());
            cx.notify();
            return;
        }
        let Ok(text) = promptq::validate_text(&self.ed.text) else {
            self.step = SendStep::Compose;
            cx.notify();
            return;
        };
        let SendStep::Confirm(expected, selected) = &self.step else {
            return;
        };
        if *expected != plan {
            self.review_failed("Cambió el plan de envío. Vuelve a revisarlo.", cx);
            return;
        }
        cx.emit(SendToEvent::Send {
            text,
            selected: selected.clone(),
            plan,
        });
    }

    /// Teclas con el diálogo abierto. `false` si es tecla de texto que debe generar WM_CHAR.
    pub fn key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        match &self.step {
            SendStep::Recover(_) => {
                self.recovery_key(ks, cx);
                true
            }
            SendStep::Reviewing(_) => {
                if ks.key == "escape" {
                    self.step = SendStep::Compose;
                    self.want_focus = true;
                    cx.notify();
                }
                true
            }
            SendStep::Confirm(plan, _) => {
                let can_send = !plan.now.is_empty() || !plan.queued.is_empty();
                match ks.key.as_str() {
                    "escape" => {
                        self.step = SendStep::Compose;
                        self.want_focus = true;
                    }
                    "enter" if !m.shift && can_send => self.confirm_send(cx),
                    _ => {}
                }
                cx.notify();
                true
            }
            SendStep::Compose => match ks.key.as_str() {
                "escape" => {
                    cx.emit(SendToEvent::Close);
                    true
                }
                "o" if m.control && !m.alt && !m.platform => {
                    self.open_recovery(Recovery::List, cx);
                    true
                }
                "q" if m.control && m.shift && !m.alt && !m.platform => {
                    cx.emit(SendToEvent::Close);
                    true
                }
                "enter" if !m.shift && !m.control && !m.alt => {
                    self.proceed(cx);
                    true
                }
                _ if handle_line_edit_key(&mut self.ed, &mut self.preedit, ev, cx) => {
                    self.error = None;
                    cx.notify();
                    true
                }
                _ if crate::keys::is_text_key(ks) => false,
                _ => true,
            },
        }
    }
}

impl EntityInputHandler for SendToView {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        adj: &mut Option<Range<usize>>,
        _w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let (a, b) = (self.ed.byte_at_utf16(r.start), self.ed.byte_at_utf16(r.end));
        *adj = Some(self.ed.to_utf16(a)..self.ed.to_utf16(b));
        Some(self.ed.text[a..b].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore: bool,
        _w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let s = self.ed.sel();
        Some(UTF16Selection {
            range: self.ed.to_utf16(s.start)..self.ed.to_utf16(s.end),
            reversed: self.ed.anchor > self.ed.cursor,
        })
    }

    fn marked_text_range(&self, _w: &mut Window, _cx: &mut Context<Self>) -> Option<Range<usize>> {
        if self.preedit.is_empty() {
            return None;
        }
        let a = self.ed.to_utf16(self.ed.cursor);
        Some(a..a + self.preedit.encode_utf16().count())
    }

    fn unmark_text(&mut self, _w: &mut Window, cx: &mut Context<Self>) {
        self.preedit.clear();
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preedit.clear();
        if let Some(r) = r {
            self.ed.anchor = self.ed.byte_at_utf16(r.start);
            self.ed.cursor = self.ed.byte_at_utf16(r.end);
        }
        insert_prompt_text(&mut self.ed, text);
        self.error = None;
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        _sel: Option<Range<usize>>,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(r) = r {
            self.ed.anchor = self.ed.byte_at_utf16(r.start);
            self.ed.cursor = self.ed.byte_at_utf16(r.end);
            self.ed.insert("");
        }
        self.preedit = text.chars().filter(|c| !c.is_control()).collect();
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _r: Range<usize>,
        _bounds: Bounds<Pixels>,
        _w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(self.bounds.get())
    }

    fn character_index_for_point(
        &mut self,
        _p: Point<Pixels>,
        _w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

impl Render for SendToView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.want_focus) {
            window.focus(&self.focus, cx);
        }
        let v = crate::motion::step(&mut self.appear, window);
        let t = cx.theme();
        let c = th::color;
        let checked = self.checked_count();
        let total = self.targets.len();
        let can_review = checked > 0 && self.storage_notice.is_none();

        let mut card = div()
            .id("dialogo-enviar-a")
            .w(px(t.widths.palette))
            .flex()
            .flex_col()
            .gap(px(t.space.s3))
            .p(px(t.space.s5))
            .bg(c(t.bg.overlay))
            .border(px(t.borders.hairline))
            .border_color(c(t.border.default))
            .rounded(px(t.radii.lg))
            .shadow(vec![th::shadow(t.elevation.level2)])
            .when(v < 1.0, |d| {
                d.opacity(v)
                    .mt(px(crate::motion::slide_offset(v, t.space.s2)))
            })
            .on_any_mouse_down(|_e, _w, cx| cx.stop_propagation());

        match &self.step {
            SendStep::Recover(step) => {
                card = card.child(self.render_recovery(step, t, cx));
            }
            SendStep::Compose => {
                let ent = cx.entity();
                let n = self.orphans().count();
                let quick =
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(t.space.s2))
                        .child(
                            th::text(th::control_button("enviar-marcar-listas", t), t.text.xs)
                                .h(px(t.heights.hit_min))
                                .px(px(t.space.s2))
                                .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                                    this.mark_only_ready(cx)
                                }))
                                .child("Marcar listas (Done)"),
                        )
                        .child(
                            th::text(th::control_button("enviar-marcar-todas", t), t.text.xs)
                                .h(px(t.heights.hit_min))
                                .px(px(t.space.s2))
                                .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                                    this.mark_all(true, cx)
                                }))
                                .child("Todas"),
                        )
                        .child(
                            th::text(th::control_button("enviar-limpiar", t), t.text.xs)
                                .h(px(t.heights.hit_min))
                                .px(px(t.space.s2))
                                .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                                    this.mark_all(false, cx)
                                }))
                                .child("Ninguna"),
                        )
                        .when(n > 0, |d| {
                            d.child(
                                th::text(th::control_button("enviar-recuperar", t), t.text.xs)
                                    .ml_auto()
                                    .h(px(t.heights.hit_min))
                                    .px(px(t.space.s2))
                                    .text_color(c(t.accent.base))
                                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                        this.open_recovery(Recovery::List, cx)
                                    }))
                                    .child(format!("Colas sin sesión ({n}) · Ctrl+O")),
                            )
                        });

                let list_el = if self.targets.is_empty() {
                    th::text(div(), t.text.sm)
                        .p(px(t.space.s3))
                        .rounded(px(t.radii.md))
                        .bg(c(t.bg.surface))
                        .text_color(c(t.fg.muted))
                        .child("No hay sesiones de agente activas en los proyectos abiertos.")
                        .into_any_element()
                } else {
                    div()
                        .id("enviar-sesiones-lista")
                        .max_h(px(t.heights.menu_max))
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .flex()
                        .flex_col()
                        .gap(px(t.space.s1))
                        .p(px(t.space.s2))
                        .bg(c(t.bg.surface))
                        .border(px(t.borders.hairline))
                        .border_color(c(t.border.subtle))
                        .rounded(px(t.radii.md))
                        .children(self.targets.iter().enumerate().map(|(i, target)| {
                            div()
                                .id(("enviar-fila", i))
                                .min_h(px(t.heights.session_row))
                                .px(px(t.space.s2))
                                .py(px(t.space.s1))
                                .rounded(px(t.radii.sm))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(t.space.s2))
                                .cursor_pointer()
                                .hover(|d| d.bg(c(t.bg.raised)))
                                .on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| {
                                    this.toggle_idx(i, cx)
                                }))
                                .child(checkbox_box(t, target.checked))
                                .child(agent_chip(t, target.dest.agent))
                                .child(
                                    th::text(div(), t.text.sm)
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .text_color(c(t.fg.primary))
                                        .child(target.display_title()),
                                )
                                .when(target.queue_len > 0, |d| {
                                    d.child(
                                        th::text(div(), t.text.xs)
                                            .flex_none()
                                            .text_color(c(t.fg.muted))
                                            .child(format!("Cola {}", target.queue_len)),
                                    )
                                })
                                .child(state_badge(t, target.state))
                        }))
                        .into_any_element()
                };

                let input = render_input_box(
                    t,
                    "enviar-campo",
                    &self.ed,
                    &self.preedit,
                    "Escribe el prompt… (Intro: revisar · Shift+Intro: salto de línea)",
                    self.error.is_some(),
                    &self.focus,
                    &self.bounds,
                    ent,
                );

                // Re-armar la tarjeta de forma limpia (el banner de hooks va con su listener real)
                card = div()
                    .id("dialogo-enviar-a")
                    .w(px(t.widths.palette))
                    .flex()
                    .flex_col()
                    .gap(px(t.space.s3))
                    .p(px(t.space.s5))
                    .bg(c(t.bg.overlay))
                    .border(px(t.borders.hairline))
                    .border_color(c(t.border.default))
                    .rounded(px(t.radii.lg))
                    .shadow(vec![th::shadow(t.elevation.level2)])
                    .on_any_mouse_down(|_e, _w, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(t.space.s2))
                            .child(
                                th::text(div(), t.text.lg)
                                    .text_color(c(t.fg.primary))
                                    .child("Enviar prompt a sesiones"),
                            )
                            .child(
                                th::text(div(), t.text.xs)
                                    .text_color(c(t.fg.muted))
                                    .child(format!("{checked} de {total} marcadas")),
                            ),
                    )
                    .when_some(self.hooks_msg.as_ref(), |d, msg| {
                        let ent_h = cx.entity();
                        let can = self.can_install_hooks;
                        d.child(render_hooks_banner(t, "enviar", msg, can, move |cx| {
                            ent_h.update(cx, |_, cx| cx.emit(SendToEvent::InstallHooks));
                        }))
                    })
                    .when_some(self.storage_notice, |d, msg| {
                        d.child(
                            th::text(div(), t.text.sm)
                                .text_color(c(t.status.warn.fg))
                                .child(msg),
                        )
                    })
                    .child(quick)
                    .child(list_el)
                    .child(input)
                    .when_some(self.error.as_ref(), |d, err| {
                        d.child(
                            th::text(div(), t.text.xs)
                                .text_color(c(t.status.error.fg))
                                .child(err.clone()),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(t.space.s2))
                            .child(
                                th::text(div(), t.text.xs)
                                    .text_color(c(t.fg.muted))
                                    .child("Ctrl+V pegar · Esc cerrar"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap(px(t.space.s2))
                                    .child(
                                        th::text(
                                            th::control_button("enviar-cancelar", t),
                                            t.text.sm,
                                        )
                                        .h(px(t.heights.button))
                                        .px(px(t.space.s3))
                                        .rounded(px(t.radii.md))
                                        .on_click(cx.listener(|_this, _e: &ClickEvent, _w, cx| {
                                            cx.emit(SendToEvent::Close)
                                        }))
                                        .child("Cancelar"),
                                    )
                                    .child(
                                        th::text(
                                            th::control_button_if("enviar-revisar", t, can_review),
                                            t.text.sm,
                                        )
                                        .font_weight(th::weight(t.text.md.weight))
                                        .h(px(t.heights.button))
                                        .px(px(t.space.s3))
                                        .rounded(px(t.radii.md))
                                        .when(can_review, |b| b.border_color(c(t.accent.base)))
                                        .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                                            if this.checked_count() > 0 {
                                                this.proceed(cx);
                                            }
                                        }))
                                        .child(format!("Revisar envío ({checked})")),
                                    ),
                            ),
                    );
            }
            SendStep::Reviewing(_) => {
                card = card.child(
                    th::text(div(), t.text.sm)
                        .text_color(c(t.fg.primary))
                        .child("Comprobando agente, conversación y panel… · Esc para volver"),
                );
            }
            SendStep::Confirm(plan, verified) => {
                let sum = build_plan_summary(plan, &self.targets, verified);
                let can_send = sum.deliverable_count > 0;
                let prev = preview_lines(&self.ed.text);
                let section = |title: String, col: u32, lines: Vec<String>| {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(t.space.s1))
                        .p(px(t.space.s2))
                        .rounded(px(t.radii.md))
                        .bg(c(t.bg.surface))
                        .child(
                            th::text(div(), t.text.xs)
                                .font_weight(th::weight(t.text.md.weight))
                                .text_color(c(col))
                                .child(title),
                        )
                        .children(lines.into_iter().map(|l| {
                            th::text(div(), t.text.xs)
                                .text_color(c(t.fg.secondary))
                                .child(l)
                        }))
                };
                card = card
                    .child(
                        th::text(div(), t.text.lg)
                            .text_color(c(t.fg.primary))
                            .child(format!(
                                "Confirmar envío ({} de {})",
                                sum.deliverable_count, checked
                            )),
                    )
                    .when(!sum.now_names.is_empty(), |d| {
                        d.child(section(
                            format!("Entrega inmediata ({} listas):", sum.now_names.len()),
                            t.status.ok.fg,
                            sum.now_names.clone(),
                        ))
                    })
                    .when(!sum.queued_names.is_empty(), |d| {
                        d.child(section(
                            format!(
                                "Quedarán en cola ({} trabajando/esperando):",
                                sum.queued_names.len()
                            ),
                            t.status.info.fg,
                            sum.queued_names.clone(),
                        ))
                    })
                    .when(!sum.skipped_reasons.is_empty(), |d| {
                        let items = sum
                            .skipped_reasons
                            .iter()
                            .map(|(n, why)| format!("{n} · {why}"))
                            .collect();
                        d.child(section(
                            format!("Omitidas ({}):", sum.skipped_reasons.len()),
                            t.status.warn.fg,
                            items,
                        ))
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .p(px(t.space.s2))
                            .rounded(px(t.radii.md))
                            .bg(c(t.bg.base))
                            .border(px(t.borders.hairline))
                            .border_color(c(t.border.subtle))
                            .font_family(crate::fonts::terminal_family())
                            .children(prev.into_iter().map(|l| {
                                th::text(div(), t.text.xs)
                                    .text_color(c(t.fg.primary))
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .child(if l.is_empty() { " ".to_string() } else { l })
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_end()
                            .gap(px(t.space.s2))
                            .child(
                                th::text(th::control_button("enviar-volver", t), t.text.sm)
                                    .h(px(t.heights.button))
                                    .px(px(t.space.s3))
                                    .rounded(px(t.radii.md))
                                    .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                                        this.step = SendStep::Compose;
                                        this.want_focus = true;
                                        cx.notify();
                                    }))
                                    .child("Volver"),
                            )
                            .child(
                                th::text(
                                    th::control_button_if("enviar-confirmar", t, can_send),
                                    t.text.sm,
                                )
                                .font_weight(th::weight(t.text.md.weight))
                                .h(px(t.heights.button))
                                .px(px(t.space.s3))
                                .rounded(px(t.radii.md))
                                .when(can_send, |b| b.border_color(c(t.accent.base)))
                                .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                                    if this.build_plan().now.len() + this.build_plan().queued.len()
                                        > 0
                                    {
                                        this.confirm_send(cx);
                                    }
                                }))
                                .child(format!("Confirmar envío ({})", sum.deliverable_count)),
                            ),
                    );
            }
        }

        div()
            .id("velo-enviar-a")
            // El editor desaparece al revisar. El foco debe seguir activo en todos los pasos.
            .track_focus(&self.focus)
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(th::alpha(t.scrim))
            .on_any_mouse_down(cx.listener(|_this, _e: &MouseDownEvent, _w, cx| {
                cx.emit(SendToEvent::Close);
                cx.stop_propagation();
            }))
            .child(card)
    }
}

// =================================================================================================
// Modal 2: Editor de cola por sesión (FR-107, AC3, AC5)
// =================================================================================================

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QueueModalEvent {
    Close,
    InstallHooks,
    TogglePause(String, bool),
    Resolve(String, u64, bool),
    Move(String, usize, usize),
    Remove(String, u64),
    Clear(String),
    Add(String, String),
    Edit(String, u64, String),
}

pub struct QueueModalView {
    session_id: String,
    project_name: String,
    session_name: String,
    agent: AgentId,
    state: SessionState,
    has_pending: bool,
    queue: SessionQueue,
    hooks_ok: bool,
    hooks_msg: Option<String>,
    storage_notice: Option<&'static str>,
    can_install_hooks: bool,
    ed: LineEdit,
    preedit: String,
    editing_id: Option<u64>,
    focus: FocusHandle,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    want_focus: bool,
    error: Option<String>,
    scroll: ScrollHandle,
    appear: crate::motion::Motion,
}

impl EventEmitter<QueueModalEvent> for QueueModalView {}

/// La cola puede haberse llenado o quedar en solo lectura tras abrir el editor.
fn finish_submission(
    ed: &mut LineEdit,
    editing_id: &mut Option<u64>,
    result: Result<(), promptq::QueueError>,
) -> Option<String> {
    if let Err(e) = result {
        return Some(error_msg(&e).into());
    }
    *ed = LineEdit::default();
    *editing_id = None;
    None
}

impl QueueModalView {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        session_id: String,
        project_name: String,
        session_name: String,
        agent: AgentId,
        state: SessionState,
        has_pending: bool,
        queue: Option<SessionQueue>,
        status: &PanelStatus,
        can_install_hooks: bool,
        storage_notice: Option<&'static str>,
        cx: &mut Context<Self>,
    ) -> Self {
        QueueModalView {
            session_id,
            project_name,
            session_name,
            agent,
            state,
            has_pending,
            queue: queue.unwrap_or_default(),
            hooks_ok: status.hooks_available(agent),
            hooks_msg: queue_warning(status, [agent]),
            storage_notice,
            can_install_hooks,
            ed: LineEdit::default(),
            preedit: String::new(),
            editing_id: None,
            focus: cx.focus_handle(),
            bounds: Rc::new(Cell::new(Bounds::default())),
            want_focus: true,
            error: None,
            scroll: ScrollHandle::new(),
            appear: crate::motion::entrance_motion(cx.theme()),
        }
    }

    pub fn delivery_error(&mut self, why: &str, cx: &mut Context<Self>) {
        self.error = Some(why.to_string());
        cx.notify();
    }

    pub fn review_result(
        &mut self,
        result: Result<(), promptq::QueueError>,
        cx: &mut Context<Self>,
    ) {
        self.error = result.err().map(|e| error_msg(&e).into());
        cx.notify();
    }

    pub fn submission_result(
        &mut self,
        result: Result<(), promptq::QueueError>,
        cx: &mut Context<Self>,
    ) {
        self.error = finish_submission(&mut self.ed, &mut self.editing_id, result);
        if result.is_ok() {
            self.preedit.clear();
        }
        self.want_focus = true;
        cx.notify();
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn sync(
        &mut self,
        queue: Option<SessionQueue>,
        state: SessionState,
        has_pending: bool,
        status: &PanelStatus,
        cx: &mut Context<Self>,
    ) {
        self.queue = queue.unwrap_or_default();
        self.state = state;
        self.has_pending = has_pending;
        self.hooks_ok = status.hooks_available(self.agent);
        self.hooks_msg = queue_warning(status, [self.agent]);
        if let Some(eid) = self.editing_id {
            if !self.queue.items.iter().any(|i| i.id == eid) {
                self.editing_id = None;
            }
        }
        cx.notify();
    }

    fn submit_input(&mut self, cx: &mut Context<Self>) {
        if self.storage_notice.is_some() {
            return;
        }
        match promptq::validate_text(&self.ed.text) {
            Ok(text) => {
                self.error = None;
                let sid = self.session_id.clone();
                if let Some(item_id) = self.editing_id {
                    cx.emit(QueueModalEvent::Edit(sid, item_id, text));
                } else {
                    if self.queue.items.len() >= MAX_ITEMS_PER_SESSION {
                        self.error = Some(error_msg(&promptq::QueueError::Full).into());
                        cx.notify();
                        return;
                    }
                    cx.emit(QueueModalEvent::Add(sid, text));
                }
            }
            Err(e) => {
                self.error = Some(error_msg(&e).into());
                cx.notify();
            }
        }
    }

    fn start_edit(&mut self, item_id: u64, text: &str, cx: &mut Context<Self>) {
        self.editing_id = Some(item_id);
        self.ed = LineEdit::new(text, text.len()..text.len());
        self.preedit.clear();
        self.error = None;
        self.want_focus = true;
        cx.notify();
    }

    fn cancel_edit(&mut self, cx: &mut Context<Self>) {
        self.editing_id = None;
        self.ed = LineEdit::default();
        self.preedit.clear();
        self.error = None;
        self.want_focus = true;
        cx.notify();
    }

    pub fn key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        match ks.key.as_str() {
            "escape" => {
                if self.editing_id.is_some() {
                    self.cancel_edit(cx);
                } else {
                    cx.emit(QueueModalEvent::Close);
                }
                true
            }
            "enter" if !m.shift && !m.control && !m.alt => {
                self.submit_input(cx);
                true
            }
            _ if handle_line_edit_key(&mut self.ed, &mut self.preedit, ev, cx) => {
                self.error = None;
                cx.notify();
                true
            }
            _ if crate::keys::is_text_key(ks) => false,
            _ => true,
        }
    }
}

impl EntityInputHandler for QueueModalView {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        adj: &mut Option<Range<usize>>,
        _w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let (a, b) = (self.ed.byte_at_utf16(r.start), self.ed.byte_at_utf16(r.end));
        *adj = Some(self.ed.to_utf16(a)..self.ed.to_utf16(b));
        Some(self.ed.text[a..b].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore: bool,
        _w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let s = self.ed.sel();
        Some(UTF16Selection {
            range: self.ed.to_utf16(s.start)..self.ed.to_utf16(s.end),
            reversed: self.ed.anchor > self.ed.cursor,
        })
    }

    fn marked_text_range(&self, _w: &mut Window, _cx: &mut Context<Self>) -> Option<Range<usize>> {
        if self.preedit.is_empty() {
            return None;
        }
        let a = self.ed.to_utf16(self.ed.cursor);
        Some(a..a + self.preedit.encode_utf16().count())
    }

    fn unmark_text(&mut self, _w: &mut Window, cx: &mut Context<Self>) {
        self.preedit.clear();
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preedit.clear();
        if let Some(r) = r {
            self.ed.anchor = self.ed.byte_at_utf16(r.start);
            self.ed.cursor = self.ed.byte_at_utf16(r.end);
        }
        insert_prompt_text(&mut self.ed, text);
        self.error = None;
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        _sel: Option<Range<usize>>,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(r) = r {
            self.ed.anchor = self.ed.byte_at_utf16(r.start);
            self.ed.cursor = self.ed.byte_at_utf16(r.end);
            self.ed.insert("");
        }
        self.preedit = text.chars().filter(|c| !c.is_control()).collect();
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _r: Range<usize>,
        _bounds: Bounds<Pixels>,
        _w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(self.bounds.get())
    }

    fn character_index_for_point(
        &mut self,
        _p: Point<Pixels>,
        _w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

impl Render for QueueModalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.want_focus) {
            window.focus(&self.focus, cx);
        }
        let v = crate::motion::step(&mut self.appear, window);
        let t = cx.theme();
        let c = th::color;
        let len = self.queue.items.len();
        let paused = self.queue.paused;
        let locked = self.queue.in_flight || self.queue.unconfirmed();
        let can_clear = len > 0 && !locked;
        let can_resume = self.hooks_ok && self.queue.can_resume() && !reviewable(&self.queue);
        let toggle_enabled = !paused || can_resume;

        let status_label = if reviewable(&self.queue) {
            ("Sin confirmar · En pausa", t.status.warn.fg)
        } else if !self.hooks_ok {
            ("Deshabilitada (sin hooks)", t.status.warn.fg)
        } else if paused {
            ("En pausa", t.status.warn.fg)
        } else if self.queue.delivered() {
            ("Esperando el turno · Pausa para revisar", t.status.info.fg)
        } else if self.queue.in_flight {
            ("Enviando", t.status.info.fg)
        } else {
            ("Activa", t.status.ok.fg)
        };

        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(t.space.s2))
            .child(agent_chip(t, self.agent))
            .child(
                th::text(div(), t.text.lg)
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_color(c(t.fg.primary))
                    .child(format!(
                        "Cola · {} · {}",
                        self.project_name, self.session_name
                    )),
            )
            .child(state_badge(t, self.state));

        let controls = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(t.space.s2))
            .child(
                th::text(div(), t.text.xs)
                    .text_color(c(status_label.1))
                    .child(format!(
                        "{} · {len}/{MAX_ITEMS_PER_SESSION}",
                        status_label.0
                    )),
            )
            .child(
                div()
                    .ml_auto()
                    .flex()
                    .flex_row()
                    .gap(px(t.space.s2))
                    .child(
                        th::text(
                            th::control_button_if("cola-pausa", t, toggle_enabled),
                            t.text.xs,
                        )
                        .h(px(t.heights.button))
                        .px(px(t.space.s2))
                        .rounded(px(t.radii.md))
                        .when(toggle_enabled, |b| {
                            b.on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| {
                                cx.emit(QueueModalEvent::TogglePause(
                                    this.session_id.clone(),
                                    !paused,
                                ));
                            }))
                        })
                        .child(if paused { "Reanudar" } else { "Pausar" }),
                    )
                    .child(
                        th::text(
                            th::control_button_if("cola-vaciar", t, can_clear),
                            t.text.xs,
                        )
                        .h(px(t.heights.button))
                        .px(px(t.space.s2))
                        .rounded(px(t.radii.md))
                        .when(can_clear, |b| {
                            b.text_color(c(t.status.error.fg))
                                .border_color(c(t.status.error.fg))
                                .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                                    cx.emit(QueueModalEvent::Clear(this.session_id.clone()));
                                }))
                        })
                        .child("Vaciar"),
                    ),
            );

        let list_el = if self.queue.items.is_empty() {
            th::text(div(), t.text.sm)
                .p(px(t.space.s3))
                .rounded(px(t.radii.md))
                .bg(c(t.bg.surface))
                .text_color(c(t.fg.muted))
                .child("La cola está vacía. Añade un prompt debajo para ejecutarlo cuando la sesión quede libre.")
                .into_any_element()
        } else {
            div()
                .id("cola-lista")
                .max_h(px(if reviewable(&self.queue) {
                    t.heights.menu_max / 3.0
                } else {
                    t.heights.menu_max
                }))
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .flex()
                .flex_col()
                .gap(px(t.space.s1))
                .p(px(t.space.s2))
                .bg(c(t.bg.surface))
                .border(px(t.borders.hairline))
                .border_color(c(t.border.subtle))
                .rounded(px(t.radii.md))
                .children(self.queue.items.iter().enumerate().map(|(idx, item)| {
                    let item_id = item.id;
                    let item_text = item.text.clone();
                    let is_editing = self.editing_id == Some(item_id);
                    let editable = !locked || idx > 0;
                    let can_move_up = idx > usize::from(locked);
                    div()
                        .id(("cola-item", idx))
                        .px(px(t.space.s2))
                        .py(px(t.space.s1))
                        .rounded(px(t.radii.sm))
                        .when(is_editing, |d| d.bg(c(t.selection)))
                        .hover(|d| d.bg(c(t.bg.raised)))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(t.space.s2))
                        .child(
                            th::text(div(), t.text.xs)
                                .flex_none()
                                .text_color(c(t.fg.muted))
                                .child(format!("{}.", idx + 1)),
                        )
                        .child(
                            th::text(div(), t.text.sm)
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_color(c(t.fg.primary))
                                .child(single_line_display(&item.text)),
                        )
                        .when(!editable, |d| {
                            d.child(
                                th::text(div(), t.text.xs)
                                    .text_color(c(t.status.warn.fg))
                                    .child(if reviewable(&self.queue) {
                                        "Sin confirmar"
                                    } else if self.queue.delivered() {
                                        "Esperando turno"
                                    } else {
                                        "Enviando"
                                    }),
                            )
                        })
                        .when(editable, |d| {
                            d.child(
                                button_if(
                                    ("cola-subir", idx),
                                    Icon::Up,
                                    "Subir en la cola",
                                    t,
                                    can_move_up,
                                )
                                .when(can_move_up, |b| {
                                    b.on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| {
                                        cx.emit(QueueModalEvent::Move(
                                            this.session_id.clone(),
                                            idx,
                                            idx - 1,
                                        ));
                                    }))
                                }),
                            )
                            .child(
                                button_if(
                                    ("cola-bajar", idx),
                                    Icon::Down,
                                    "Bajar en la cola",
                                    t,
                                    idx + 1 < len,
                                )
                                .when(idx + 1 < len, |b| {
                                    b.on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| {
                                        cx.emit(QueueModalEvent::Move(
                                            this.session_id.clone(),
                                            idx,
                                            idx + 1,
                                        ));
                                    }))
                                }),
                            )
                            .child(
                                button(("cola-editar", idx), Icon::Edit, "Editar mensaje", t)
                                    .on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| {
                                        this.start_edit(item_id, &item_text, cx);
                                    })),
                            )
                            .child(
                                button(("cola-borrar", idx), Icon::Close, "Quitar de la cola", t)
                                    .on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| {
                                        cx.emit(QueueModalEvent::Remove(
                                            this.session_id.clone(),
                                            item_id,
                                        ));
                                    })),
                            )
                        })
                }))
                .into_any_element()
        };

        let ent = cx.entity();
        let placeholder = if self.editing_id.is_some() {
            "Edita el prompt seleccionado… (Intro: guardar · Esc: cancelar)"
        } else {
            "Añadir prompt a la cola… (Intro: añadir · Shift+Intro: nueva línea)"
        };
        let input = render_input_box(
            t,
            "cola-campo",
            &self.ed,
            &self.preedit,
            placeholder,
            self.error.is_some(),
            &self.focus,
            &self.bounds,
            ent,
        );

        let card = div()
            .id("dialogo-cola")
            .w(px(t.widths.palette))
            .flex()
            .flex_col()
            .gap(px(t.space.s3))
            .p(px(t.space.s5))
            .bg(c(t.bg.overlay))
            .border(px(t.borders.hairline))
            .border_color(c(t.border.default))
            .rounded(px(t.radii.lg))
            .shadow(vec![th::shadow(t.elevation.level2)])
            .when(v < 1.0, |d| {
                d.opacity(v)
                    .mt(px(crate::motion::slide_offset(v, t.space.s2)))
            })
            .on_any_mouse_down(|_e, _w, cx| cx.stop_propagation())
            .child(header)
            .when_some(self.hooks_msg.as_ref(), |d, msg| {
                let ent_h = cx.entity();
                let can = self.can_install_hooks;
                d.child(render_hooks_banner(t, "cola", msg, can, move |cx| {
                    ent_h.update(cx, |_, cx| cx.emit(QueueModalEvent::InstallHooks));
                }))
            })
            .when_some(self.storage_notice, |d, msg| {
                d.child(
                    th::text(div(), t.text.sm)
                        .text_color(c(t.status.warn.fg))
                        .child(msg),
                )
            })
            .child(controls)
            .when_some(
                review_prompt(&self.queue, t, cx, |this, id, received, cx| {
                    cx.emit(QueueModalEvent::Resolve(
                        this.session_id.clone(),
                        id,
                        received,
                    ));
                }),
                |d, prompt| d.child(prompt),
            )
            .child(list_el)
            .child(input)
            .when_some(self.error.as_ref(), |d, err| {
                d.child(
                    th::text(div(), t.text.xs)
                        .text_color(c(t.status.error.fg))
                        .child(err.clone()),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(t.space.s2))
                    .child(
                        th::text(div(), t.text.xs)
                            .text_color(c(t.fg.muted))
                            .child("Los prompts salen en orden al terminar cada turno."),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(t.space.s2))
                            .when(self.editing_id.is_some(), |d| {
                                d.child(
                                    th::text(th::control_button("cola-cancelar-ed", t), t.text.sm)
                                        .h(px(t.heights.button))
                                        .px(px(t.space.s3))
                                        .rounded(px(t.radii.md))
                                        .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                                            this.cancel_edit(cx);
                                        }))
                                        .child("Cancelar edición"),
                                )
                            })
                            .child(
                                th::text(th::control_button("cola-cerrar", t), t.text.sm)
                                    .h(px(t.heights.button))
                                    .px(px(t.space.s3))
                                    .rounded(px(t.radii.md))
                                    .on_click(cx.listener(|_this, _e: &ClickEvent, _w, cx| {
                                        cx.emit(QueueModalEvent::Close)
                                    }))
                                    .child("Cerrar"),
                            )
                            .child(
                                th::text(
                                    th::control_button_if(
                                        "cola-anadir",
                                        t,
                                        self.storage_notice.is_none(),
                                    ),
                                    t.text.sm,
                                )
                                .font_weight(th::weight(t.text.md.weight))
                                .h(px(t.heights.button))
                                .px(px(t.space.s3))
                                .rounded(px(t.radii.md))
                                .border_color(c(t.accent.base))
                                .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                                    this.submit_input(cx);
                                }))
                                .child(
                                    if self.editing_id.is_some() {
                                        "Guardar"
                                    } else {
                                        "Añadir"
                                    },
                                ),
                            ),
                    ),
            );

        div()
            .id("velo-cola")
            .track_focus(&self.focus)
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(th::alpha(t.scrim))
            .on_any_mouse_down(cx.listener(|_this, _e: &MouseDownEvent, _w, cx| {
                cx.emit(QueueModalEvent::Close);
                cx.stop_propagation();
            }))
            .child(card)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        build_plan_summary, hooks_disabled_reason, insert_prompt_text, queue_warning, SendTarget,
    };
    use crate::tree_view::name_input::LineEdit;
    use agm_core::claude::AgentId;
    use agm_core::panel::SessionState;
    use agm_core::panel_driver::{HooksState, Link, PanelStatus};
    use agm_core::promptq::QueueBook;

    fn target(id: &str, agent: AgentId, st: SessionState, pending: bool) -> SendTarget {
        SendTarget {
            dest: super::PromptDestination {
                session_id: id.into(),
                project_id: "p1".into(),
                agent,
                cwd: "/home/u/proj".into(),
                pid: Some(123),
            },
            project_name: "proj".into(),
            session_name: format!("ses-{id}"),
            state: st,
            has_pending: pending,
            queue_len: 0,
            in_flight: false,
            checked: true,
        }
    }

    #[test]
    fn estado_hooks_y_motivo_deshabilitado() {
        let mut agents = agm_core::panel_driver::AgentHooks::from_config([
            (AgentId::Claude, HooksState::Installed),
            (AgentId::Codex, HooksState::Missing),
        ]);
        agents.set_support(AgentId::Claude, true);
        agents.set_support(AgentId::Codex, true);
        let ok = PanelStatus {
            agents,
            link: Link::Up {
                hooks: true,
                busy: false,
            },
            hooks: HooksState::Installed,
        };
        assert!(ok.hooks_available(AgentId::Claude));
        assert!(!ok.hooks_available(AgentId::Codex));
        assert_eq!(queue_warning(&ok, [AgentId::Claude]), None);
        let warning = queue_warning(&ok, [AgentId::Claude, AgentId::Codex]).unwrap();
        assert!(warning.contains("Codex") && !warning.contains("Claude"));
        assert_eq!(hooks_disabled_reason(&ok), None);

        let missing = PanelStatus {
            agents: Default::default(),
            link: Link::Up {
                hooks: true,
                busy: false,
            },
            hooks: HooksState::Missing,
        };
        assert!(!missing.hooks_available(AgentId::Claude));
        assert!(hooks_disabled_reason(&missing).is_some());

        let busy = PanelStatus {
            agents,
            link: Link::Up {
                hooks: false,
                busy: true,
            },
            hooks: HooksState::Installed,
        };
        assert!(!busy.hooks_available(AgentId::Claude));
        assert!(hooks_disabled_reason(&busy).is_some());
    }

    #[test]
    fn resumen_de_plan_envio_refleja_inmediatas_en_cola_y_omitidas() {
        let targets = vec![
            target("s1", AgentId::Claude, SessionState::Done, false),
            target("s2", AgentId::Antigravity, SessionState::Working, false),
            target("s3", AgentId::Claude, SessionState::Done, true),
            target("s4", AgentId::Codex, SessionState::Done, false),
            target("s5", AgentId::OpenCode, SessionState::Working, false),
        ];
        let book = QueueBook::new();
        let statuses = targets.iter().map(SendTarget::as_status);
        let plan = book.plan_send(&["s1", "s2", "s3", "s4", "s5"], statuses, true);
        let sum = build_plan_summary(&plan, &targets, &[]);
        assert_eq!(sum.now_names, vec!["proj · ses-s1", "proj · ses-s4"]);
        assert_eq!(sum.queued_names, vec!["proj · ses-s2", "proj · ses-s5"]);
        assert_eq!(
            sum.skipped_reasons,
            vec![("proj · ses-s3".to_string(), "tiene un permiso pendiente")]
        );
        assert_eq!(sum.deliverable_count, 4);
    }

    #[test]
    fn insercion_de_prompt_conserva_saltos_y_filtra_controles() {
        let mut ed = LineEdit::default();
        insert_prompt_text(&mut ed, "hola\r\n\x07mundo\t!");
        assert_eq!(ed.text, "hola\nmundo\t!");
    }

    #[test]
    fn al_fallar_alta_o_edicion_el_texto_y_seleccion_siguen_en_la_cola() {
        use agm_core::promptq::QueueError;
        let draft = LineEdit::new("revisar\nmañana", 0..7);
        for (id, error) in [(None, QueueError::Full), (Some(5), QueueError::ReadOnly)] {
            let mut ed = draft.clone();
            let mut editing = id;
            assert!(super::finish_submission(&mut ed, &mut editing, Err(error)).is_some());
            assert_eq!((ed.clone(), editing), (draft.clone(), id));
            assert!(super::finish_submission(&mut ed, &mut editing, Ok(())).is_none());
            assert_eq!((ed, editing), (LineEdit::default(), None));
        }
    }
}
