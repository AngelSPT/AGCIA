//! Story 160 (v1.9, FR-109, S334): banda de búsqueda en el historial del terminal (`Ctrl+Shift+F`),
//! conexión con `agm_core::termsearch` / `HelperPool::capture` y cálculo de resaltado visible por celdas.
//!
//! - La lógica pura (atajo, edición del campo, acotado de filas visibles y conversión de caracteres Unicode a
//!   celdas con `cells_for`) no usa GPUI ni E/S y se prueba aparte.
//! - La banda flota sobre la esquina superior derecha del terminal: abrirla o cerrarla NO cambia el tamaño de
//!   la rejilla ConPTY ni provoca reflow en tmux (R108).
//! - Sin temporizadores periódicos: solo UN despertar puntual con `SearchModel::next_wake` (`None` en reposo).
use super::rows::SearchHl;
use super::TermView;
use crate::action_icon::{button, button_if, Icon};
use crate::keys::is_text_key;
use crate::theme::{self as th, ActiveTheme};
use agm_core::diag::LockOk;
use agm_core::term::Listener;
use agm_core::termsearch::{cells_for, Applied, Dir, Fail, Request, SearchModel, Step, View};
use agm_core::tmuxscroll::{TmuxOp, TmuxScroll, HOLD_MAX};
use agm_proto::{CaptureData, CaptureMatch, CAPTURE_QUERY_MAX};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::Term;
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::sync::Arc;
use std::time::Instant;

/// Instantánea inmutable de la búsqueda para que `paint` resalte las coincidencias visibles sin tocar `TermView`.
#[derive(Clone, Default)]
pub(super) struct SearchPaintSnap {
    pub(super) matches: Arc<Vec<CaptureMatch>>,
    pub(super) cur: Option<usize>,
    pub(super) history: u32,
    pub(super) pos: u32,
}

/// Estado de la búsqueda en el scrollback de un `TermView`.
pub(super) struct TermSearch {
    pub(super) open: bool,
    /// El campo de búsqueda tiene el foco de teclado dentro del terminal (false si el usuario hizo clic en la rejilla).
    pub(super) on: bool,
    pub(super) preedit: String,
    pub(super) model: SearchModel,
    matches_arc: Arc<Vec<CaptureMatch>>,
    pub(super) failed: bool,
    pub(super) view: Option<TmuxScroll>,
    pub(super) dirty_output: bool,
    wake_gen: u64,
    step_gen: u64,
    nav_gen: u64,
    entered_copy: bool,
    pub(super) appear: crate::motion::Motion,
}

impl Default for TermSearch {
    fn default() -> Self {
        Self {
            open: false,
            on: false,
            preedit: String::new(),
            model: SearchModel::new(),
            matches_arc: Arc::new(Vec::new()),
            failed: false,
            view: None,
            dirty_output: false,
            wake_gen: 0,
            step_gen: 0,
            nav_gen: 0,
            entered_copy: false,
            appear: crate::motion::Motion::new(1.0, agm_theme::active().motion.ease_out),
        }
    }
}

impl TermSearch {
    fn refresh_matches_arc(&mut self) {
        self.matches_arc = Arc::new(self.model.matches().to_vec());
    }

    pub(super) fn sync_tmux_scroll(&mut self, s: &TmuxScroll) {
        self.view = Some(s.clone());
    }

    pub(super) fn reset_local(&mut self) {
        self.open = false;
        self.on = false;
        self.preedit.clear();
        self.model.clear();
        self.matches_arc = Arc::new(Vec::new());
        self.failed = false;
        self.view = None;
        self.dirty_output = false;
        self.wake_gen = self.wake_gen.wrapping_add(1);
        self.step_gen = self.step_gen.wrapping_add(1);
        self.nav_gen = self.nav_gen.wrapping_add(1);
        self.entered_copy = false;
    }

    pub(super) fn snap(
        &self,
        bar_known: Option<&TmuxScroll>,
        copy_mode: bool,
    ) -> Option<SearchPaintSnap> {
        if !self.open || self.matches_arc.is_empty() {
            return None;
        }
        let (history, pos) = effective_view_pos(
            self.view.as_ref().or(bar_known),
            copy_mode,
            self.model.captured_history(),
        );
        Some(SearchPaintSnap {
            matches: self.matches_arc.clone(),
            cur: self.model.current(),
            history,
            pos,
        })
    }
}

/// `Ctrl+Shift+F` (sin Alt/AltGr ni tecla Windows) abre o reenfoca la búsqueda en el scrollback.
pub(super) fn is_find_chord(ks: &Keystroke) -> bool {
    let m = &ks.modifiers;
    m.control && m.shift && !m.alt && !m.platform && ks.key == "f"
}

/// Posición `(history, pos)` efectiva de la vista tmux para alinear las líneas capturadas con las filas visibles.
pub(super) fn effective_view_pos(
    v: Option<&TmuxScroll>,
    copy_mode: bool,
    captured_history: u32,
) -> (u32, u32) {
    match v {
        Some(s) => (s.history, if copy_mode { s.pos } else { 0 }),
        None => (captured_history, 0),
    }
}

/// ¿Hace falta enviar `TmuxOp::Goto` para situar la vista en `target`?
pub(super) fn should_goto(goto_line: u32, copy_mode: bool, cur_pos: u32) -> bool {
    goto_line != cur_pos || (goto_line > 0 && !copy_mode)
}

/// Borra el último carácter o palabra (Ctrl+Backspace) de la consulta.
pub(super) fn pop_query(cur: &str, word: bool) -> String {
    let mut s = cur.to_string();
    if word {
        while s.ends_with(char::is_whitespace) {
            s.pop();
        }
        let is_w = |c: char| c.is_alphanumeric() || c == '_';
        let w = s.chars().next_back().is_some_and(is_w);
        while s
            .chars()
            .next_back()
            .is_some_and(|c| !c.is_whitespace() && is_w(c) == w)
        {
            s.pop();
        }
    } else {
        s.pop();
    }
    s
}

/// Extrae el texto plano de una fila visible de `Term` (sin espaciadores de doble ancho y sin espacios finales).
pub(super) fn row_text(term: &Term<Listener>, r: usize, off: i32, ncols: usize) -> String {
    let line = &term.grid()[Line(r as i32 - off)];
    let mut s = String::with_capacity(ncols);
    for col in 0..ncols {
        let cell = &line[Column(col)];
        let fl = cell.flags;
        if fl.contains(Flags::WIDE_CHAR_SPACER) || fl.contains(Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        let ch = if cell.c == '\0' { ' ' } else { cell.c };
        s.push(ch);
        if let Some(z) = cell.zerowidth() {
            s.extend(z.iter());
        }
    }
    while s.ends_with(' ') {
        s.pop();
    }
    s
}

/// Convierte las coincidencias que caen dentro de las filas visibles `[offset, offset + nrows)` a tramos de CELDAS,
/// usando `cells_for` (CJK/combinantes) y acotando al ancho `ncols` (QA 150 + QA 159 H3).
pub(super) fn compute_visible_highlights(
    matches: &[CaptureMatch],
    cur: Option<usize>,
    history: u32,
    pos: u32,
    nrows: usize,
    ncols: usize,
    mut text_at: impl FnMut(usize) -> String,
) -> Vec<SearchHl> {
    if matches.is_empty() || nrows == 0 || ncols == 0 {
        return Vec::new();
    }
    let offset = history.saturating_sub(pos.min(history));
    let end_line = offset.saturating_add(nrows as u32);
    let a = matches.partition_point(|m| m.line < offset);
    let b = matches.partition_point(|m| m.line < end_line);
    if a >= b {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(b - a);
    let mut cached: Option<(usize, String)> = None;
    for (idx, m) in matches[a..b].iter().enumerate() {
        let row = (m.line - offset) as usize;
        if row >= nrows {
            continue;
        }
        let text = match &cached {
            Some((cr, s)) if *cr == row => s.as_str(),
            _ => {
                let s = text_at(row);
                cached = Some((row, s));
                cached.as_ref().map(|x| x.1.as_str()).unwrap_or("")
            }
        };
        let (start, width) = cells_for(text, m);
        let c0 = (start as usize).min(ncols);
        let c1 = (start.saturating_add(width) as usize).min(ncols);
        if c1 > c0 {
            out.push(SearchHl {
                row,
                c0,
                c1,
                current: cur == Some(a + idx),
            });
        }
    }
    out
}

impl TermView {
    pub(super) fn search_open(&self) -> bool {
        self.search.open
    }

    pub(super) fn search_focused(&self) -> bool {
        self.search.open && self.search.on
    }

    /// Abre la banda de búsqueda (o la reenfoca si ya estaba abierta). Si había una selección de una línea
    /// suficientemente corta en el terminal, la toma como consulta inicial.
    pub(super) fn open_search(&mut self, cx: &mut Context<Self>) {
        let was_open = self.search.open;
        if !was_open {
            self.search.appear = crate::motion::entrance_motion(cx.theme());
        }
        self.search.open = true;
        self.search.on = true;
        self.search.preedit.clear();
        self.preedit.clear();
        if !was_open {
            if let Some(sel) = self.selected_text() {
                if !sel.contains(['\n', '\r']) && sel.len() <= CAPTURE_QUERY_MAX {
                    self.search.model.set_query(&sel, Instant::now());
                    self.search.failed = false;
                    self.search.refresh_matches_arc();
                }
            }
        }
        if self.tmux.is_none() {
            self.search.failed = true;
            cx.notify();
            return;
        }
        if !was_open && self.search.view.is_none() {
            self.refresh_search_view(cx);
        }
        self.sync_search(Instant::now(), cx);
        cx.notify();
    }

    /// Cierra la banda de búsqueda, limpia resaltados y, si corresponde, sale del modo copia de tmux para volver al fondo.
    pub(super) fn close_search(&mut self, cancel_copy: bool, cx: &mut Context<Self>) {
        if !self.search.open {
            return;
        }
        let entered = self.search.entered_copy;
        self.search.reset_local();
        self.cache.lock_ok().force_full = true;
        if cancel_copy && (self.copy_mode || entered) {
            self.cancel_search_copy_mode(cx);
        }
        cx.notify();
    }

    /// Sale del modo copia usando el canal rápido (`TmuxOp::Cancel`, ~5 ms vía helper) reteniendo las teclas
    /// que lleguen mientras viaja la orden (como `leave_copy_mode`), para que tras `Esc` se pueda teclear al instante.
    fn cancel_search_copy_mode(&mut self, cx: &mut Context<Self>) {
        let Some(ops) = self.tmux.clone() else {
            self.leave_copy_mode(cx);
            return;
        };
        if self.leaving_copy.get() {
            return;
        }
        self.log("buscar scrollback: Esc sale del modo copia".into());
        self.copy_mode = false;
        self.leaving_copy.set(true);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HOLD_MAX).await;
            let _ = this.update(cx, |v, _| {
                if v.leaving_copy.replace(false) {
                    v.flush_held();
                }
            });
        })
        .detach();
        let scroll = ops.scroll.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    agm_core::diag::catch_task(|| scroll(TmuxOp::Cancel)).unwrap_or(None)
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.leaving_copy.set(false);
                v.flush_held();
                match res {
                    Some(s) => {
                        v.copy_mode = s.in_mode;
                        v.bar.borrow_mut().adopt(s);
                    }
                    None => {
                        v.bar.borrow_mut().reset();
                        v.arm_mode_probe(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Consulta puntual del estado tmux del panel (`TmuxOp::Query`) para conocer `history_size`/`scroll_position`.
    fn refresh_search_view(&mut self, cx: &mut Context<Self>) {
        let Some(ops) = self.tmux.clone() else {
            return;
        };
        let scroll = ops.scroll.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    agm_core::diag::catch_task(|| scroll(TmuxOp::Query)).unwrap_or(None)
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if let Some(s) = res {
                    v.search.dirty_output = false;
                    v.search.sync_tmux_scroll(&s);
                    v.bar.borrow_mut().adopt(s);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Atiende el teclado cuando el campo de la banda tiene el foco (`open && on`).
    pub(super) fn search_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        let key = ks.key.as_str();
        if key == "escape" && !m.control && !m.alt && !m.platform {
            self.close_search(true, cx);
            self.swallow_menu_char = is_text_key(ks);
            return;
        }
        // Alt+C: alternar mayúsculas/minúsculas (AltGr llega como Ctrl+Alt y es texto).
        if m.alt && !m.control && !m.platform && key == "c" {
            self.toggle_search_case(cx);
            return;
        }
        if m.alt || m.platform {
            return;
        }
        match (key, m.control) {
            ("enter", false) => {
                if self.search.failed {
                    self.retry_search(cx);
                } else {
                    self.step_search(if m.shift { Dir::Prev } else { Dir::Next }, cx);
                }
            }
            ("up", false) => self.step_search(Dir::Prev, cx),
            ("down", false) => self.step_search(Dir::Next, cx),
            ("backspace", _) => {
                let next = pop_query(self.search.model.query(), m.control);
                self.set_search_query(&next, cx);
            }
            ("v", true) if !m.shift => {
                if let Some(t) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    if !t.chars().all(|c| matches!(c, '\n' | '\r')) {
                        let next = format!("{}{}", self.search.model.query(), t);
                        self.set_search_query(&next, cx);
                    }
                }
            }
            _ => {
                // Las teclas de texto llegan por `EntityInputHandler` -> `route_text` -> `search_type_text`;
                // el resto (flechas, Inicio/Fin, Supr…) se consumen para no filtrarse a la PTY.
            }
        }
    }

    /// Texto confirmado por WM_CHAR / IME mientras la banda tiene el teclado.
    pub(super) fn search_type_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.search.preedit.clear();
        if text.is_empty() || text.chars().all(|c| matches!(c, '\n' | '\r')) {
            return;
        }
        let next = format!("{}{}", self.search.model.query(), text);
        self.set_search_query(&next, cx);
    }

    fn set_search_query(&mut self, q: &str, cx: &mut Context<Self>) {
        let now = Instant::now();
        let prev = self.search.model.query().to_string();
        let prev_trimmed = self.search.model.query_trimmed();
        self.search.model.set_query(q, now);
        if self.search.model.query() != prev {
            self.search.failed = false;
            self.search.refresh_matches_arc();
            self.cache.lock_ok().force_full = true;
            if self.tmux.is_none() && !self.search.model.query().is_empty() {
                self.search.failed = true;
            } else {
                self.sync_search(now, cx);
            }
            cx.notify();
        } else if self.search.model.query_trimmed() != prev_trimmed {
            cx.notify();
        }
    }

    fn toggle_search_case(&mut self, cx: &mut Context<Self>) {
        let on = !self.search.model.case_sensitive();
        let now = Instant::now();
        self.search.model.set_case_sensitive(on, now);
        self.search.failed = false;
        self.search.refresh_matches_arc();
        self.cache.lock_ok().force_full = true;
        if self.tmux.is_none() && !self.search.model.query().is_empty() {
            self.search.failed = true;
        } else {
            self.sync_search(now, cx);
        }
        cx.notify();
    }

    fn retry_search(&mut self, cx: &mut Context<Self>) {
        if self.search.model.query().is_empty() {
            return;
        }
        if self.tmux.is_none() {
            return;
        }
        let now = Instant::now();
        self.search.failed = false;
        self.search.model.retry(now);
        self.search.refresh_matches_arc();
        self.sync_search(now, cx);
        cx.notify();
    }

    /// Pide `poll(now)` al modelo y programa como mucho UN despertar puntual si `next_wake` devuelve espera.
    fn sync_search(&mut self, now: Instant, cx: &mut Context<Self>) {
        if !self.search.open || self.tmux.is_none() {
            return;
        }
        if let Some(req) = self.search.model.poll(now) {
            self.launch_capture(req, cx);
        }
        if let Some(wait) = self.search.model.next_wake(now) {
            self.search.wake_gen = self.search.wake_gen.wrapping_add(1);
            let gen = self.search.wake_gen;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |v, cx| {
                    if v.search.open && v.search.wake_gen == gen {
                        v.sync_search(Instant::now(), cx);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    fn launch_capture(&mut self, req: Request, cx: &mut Context<Self>) {
        let Some(ops) = self.tmux.clone() else {
            self.on_capture_done(req.seq, Err(Fail::NoTmux), cx);
            return;
        };
        let cap = ops.capture.clone();
        let seq = req.seq;
        let query = req.query;
        let case = req.case_sensitive;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    agm_core::diag::catch_task(|| cap(&query, case))
                        .unwrap_or_else(|e| Err(Fail::Failed(e)))
                })
                .await;
            let _ = this.update(cx, |v, cx| v.on_capture_done(seq, res, cx));
        })
        .detach();
    }

    fn on_capture_done(
        &mut self,
        seq: u64,
        res: Result<CaptureData, Fail>,
        cx: &mut Context<Self>,
    ) {
        if !self.search.open {
            return;
        }
        let now = Instant::now();
        let applied = self.search.model.apply(seq, res, now);
        match applied {
            Applied::Stale => return,
            Applied::Ok { total } => {
                self.search.failed = false;
                self.search.dirty_output = false;
                self.search.refresh_matches_arc();
                self.sync_view_with_capture();
                if total > 0 {
                    let v = self.current_search_view();
                    if let Some((_, target)) = self.search.model.jump_current(&v) {
                        if should_goto(target.goto_line, self.copy_mode, v.pos) {
                            self.goto_search(target.goto_line, cx);
                        }
                    }
                }
            }
            Applied::Moved { target, .. } => {
                self.search.failed = false;
                self.search.dirty_output = false;
                self.search.refresh_matches_arc();
                self.sync_view_with_capture();
                let v = self.current_search_view();
                if should_goto(target.goto_line, self.copy_mode, v.pos) {
                    self.goto_search(target.goto_line, cx);
                }
            }
            Applied::Retry(_) => {
                self.search.failed = false;
                self.sync_search(now, cx);
            }
            Applied::Failed(f) => {
                self.search.failed = true;
                self.search.refresh_matches_arc();
                self.log(format!("buscar scrollback: fallo ({})", f.message()));
            }
        }
        self.cache.lock_ok().force_full = true;
        cx.notify();
    }

    fn sync_view_with_capture(&mut self) {
        let hist = self.search.model.captured_history();
        let rows = self.layout.lock_ok().rows.max(1) as u32;
        match &mut self.search.view {
            Some(s) => {
                s.history = hist;
                s.height = s.height.max(rows);
            }
            None => {
                let known = self.bar.borrow().known().cloned();
                self.search.view = Some(TmuxScroll {
                    in_mode: self.copy_mode,
                    pane_id: known
                        .as_ref()
                        .map_or_else(String::new, |k| k.pane_id.clone()),
                    history: hist,
                    pos: if self.copy_mode {
                        known.map_or(0, |k| k.pos)
                    } else {
                        0
                    },
                    alt: false,
                    height: rows,
                });
            }
        }
    }

    fn current_search_view(&self) -> View {
        let rows = self.layout.lock_ok().rows.max(1) as u32;
        let bar_known = self.bar.borrow().known().cloned();
        let s = self.search.view.as_ref().or(bar_known.as_ref());
        let (history, pos) =
            effective_view_pos(s, self.copy_mode, self.search.model.captured_history());
        let height = s.map_or(rows, |v| v.height.max(rows));
        View {
            history,
            pos,
            height,
        }
    }

    /// Navega a la coincidencia siguiente o anterior; si hubo salida desde la última captura, consulta
    /// `history_size` primero por si hace falta recapturar (S334).
    fn step_search(&mut self, dir: Dir, cx: &mut Context<Self>) {
        if self.search.model.query().is_empty() || self.search.model.busy() {
            return;
        }
        if self.search.failed {
            self.retry_search(cx);
            return;
        }
        if self.search.dirty_output {
            if let Some(ops) = self.tmux.clone() {
                self.search.step_gen = self.search.step_gen.wrapping_add(1);
                let gen = self.search.step_gen;
                let scroll = ops.scroll.clone();
                cx.spawn(async move |this, cx| {
                    let res = cx
                        .background_executor()
                        .spawn(async move {
                            agm_core::diag::catch_task(|| scroll(TmuxOp::Query)).unwrap_or(None)
                        })
                        .await;
                    let _ = this.update(cx, |v, cx| {
                        if !v.search.open || v.search.step_gen != gen {
                            return;
                        }
                        v.search.dirty_output = false;
                        if let Some(s) = res {
                            v.copy_mode = s.in_mode;
                            v.search.sync_tmux_scroll(&s);
                            v.bar.borrow_mut().adopt(s);
                        }
                        v.apply_search_step(dir, cx);
                    });
                })
                .detach();
                return;
            }
        }
        self.apply_search_step(dir, cx);
    }

    fn apply_search_step(&mut self, dir: Dir, cx: &mut Context<Self>) {
        let v = self.current_search_view();
        match self.search.model.step(dir, &v) {
            Step::Idle | Step::Pending | Step::NoMatches => cx.notify(),
            Step::Recapture(req) => {
                self.launch_capture(req, cx);
                cx.notify();
            }
            Step::Jump { target, .. } => {
                if should_goto(target.goto_line, self.copy_mode, v.pos) {
                    self.goto_search(target.goto_line, cx);
                }
                self.cache.lock_ok().force_full = true;
                cx.notify();
            }
        }
    }

    fn goto_search(&mut self, n: u32, cx: &mut Context<Self>) {
        let Some(ops) = self.tmux.clone() else {
            return;
        };
        self.search.nav_gen = self.search.nav_gen.wrapping_add(1);
        let gen = self.search.nav_gen;
        if n > 0 {
            self.search.entered_copy = true;
        }
        let scroll = ops.scroll.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    agm_core::diag::catch_task(|| scroll(TmuxOp::Goto { n })).unwrap_or(None)
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if !v.search.open || v.search.nav_gen != gen {
                    return;
                }
                if let Some(s) = res {
                    v.copy_mode = s.in_mode;
                    if s.in_mode {
                        v.search.entered_copy = true;
                    }
                    v.search.sync_tmux_scroll(&s);
                    v.bar.borrow_mut().adopt(s);
                } else if n > 0 {
                    v.arm_mode_probe(cx);
                }
                v.cache.lock_ok().force_full = true;
                cx.notify();
            });
        })
        .detach();
    }

    /// Banda flotante de búsqueda sobre la esquina superior derecha del terminal (sin cambiar filas ConPTY).
    pub(super) fn render_search_band(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.search.open {
            return None;
        }
        let v = crate::motion::step(&mut self.search.appear, window);
        let t = cx.theme();
        let c = th::color;
        let query = self.search.model.query();
        let preedit = &self.search.preedit;
        let empty = query.is_empty() && preedit.is_empty();
        let focused = self.search.on;
        let case_on = self.search.model.case_sensitive();
        let no_tmux = self.tmux.is_none();
        let failed = self.search.failed || no_tmux;
        let has_matches = !self.search.model.matches().is_empty();
        let status = if no_tmux {
            Fail::NoTmux.message()
        } else {
            self.search.model.status_text()
        };
        let no_results = !failed
            && !self.search.model.busy()
            && !query.is_empty()
            && self.search.model.matches().is_empty();
        let trimmed = self.search.model.query_trimmed();

        let field = th::text(div(), t.text.sm)
            .id("term-find-campo")
            .flex_1()
            .min_w(px(t.widths.tab_min))
            .h(px(t.heights.hit_min))
            .px(px(t.space.s2))
            .flex()
            .items_center()
            .overflow_hidden()
            .whitespace_nowrap()
            .rounded(px(t.radii.sm))
            .border(px(t.borders.hairline))
            .border_color(c(if focused {
                if failed {
                    t.status.error.fg
                } else {
                    t.accent.base
                }
            } else {
                t.border.subtle
            }))
            .bg(c(t.bg.raised))
            .font_family(crate::fonts::terminal_family())
            .text_color(c(if empty { t.fg.muted } else { t.fg.primary }))
            .cursor_text()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _e: &MouseDownEvent, w, cx| {
                    this.search.on = true;
                    this.focus.focus(w, cx);
                    cx.notify();
                    cx.stop_propagation();
                }),
            )
            .child(if empty {
                "Buscar en el historial".to_string()
            } else {
                query.to_string()
            })
            .when(!preedit.is_empty(), |d| {
                d.child(
                    div()
                        .text_color(c(t.fg.secondary))
                        .border_b(px(t.borders.hairline))
                        .border_color(c(t.fg.secondary))
                        .child(preedit.clone()),
                )
            })
            .when(focused, |d| {
                d.child(
                    div()
                        .flex_none()
                        .w(px(t.borders.marker))
                        .h(px(t.text.sm.line))
                        .bg(c(t.terminal.cursor)),
                )
            });

        let (case_bg, case_fg) = if case_on {
            (t.accent.base, t.accent.on_accent)
        } else {
            (t.control.bg, t.control.fg)
        };
        let case_btn = th::text(div(), t.text.xs)
            .id("term-find-case")
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .min_w(px(t.heights.hit_min))
            .h(px(t.heights.hit_min))
            .px(px(t.space.s1))
            .rounded(px(t.radii.sm))
            .border(px(t.borders.hairline))
            .border_color(c(t.control.border))
            .bg(c(case_bg))
            .text_color(c(case_fg))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _e: &MouseDownEvent, w, cx| {
                    this.focus.focus(w, cx);
                    this.toggle_search_case(cx);
                    cx.stop_propagation();
                }),
            )
            .child("Aa");

        let nav_btn = |id: &'static str, label: &'static str, enabled: bool, dir: Dir| {
            button_if(
                id,
                if matches!(dir, Dir::Prev) {
                    Icon::Up
                } else {
                    Icon::Down
                },
                label,
                t,
                enabled,
            )
            .when(enabled, |d| {
                d.on_click(cx.listener(move |this, _e: &ClickEvent, w, cx| {
                    this.focus.focus(w, cx);
                    this.step_search(dir, cx);
                }))
            })
        };

        let close_btn = button("term-find-cerrar", Icon::Close, "Cerrar búsqueda (Esc)", t)
            .on_click(cx.listener(|this, _e: &ClickEvent, w, cx| {
                this.close_search(true, cx);
                this.focus.focus(w, cx);
            }));

        let inline_status = if failed {
            "error".to_string()
        } else {
            status.clone()
        };
        let status_color = if failed {
            t.status.error.fg
        } else if no_results {
            t.status.warn.fg
        } else {
            t.fg.muted
        };

        let top_row = th::text(div(), t.text.xs)
            .flex()
            .flex_row()
            .items_center()
            .gap(px(t.space.s1))
            .child(field)
            .child(case_btn)
            .when(!inline_status.is_empty(), |d| {
                d.child(
                    div()
                        .flex_none()
                        .min_w(px(t.widths.badge_min))
                        .whitespace_nowrap()
                        .text_color(c(status_color))
                        .child(inline_status),
                )
            })
            .child(nav_btn(
                "term-find-prev",
                "Coincidencia anterior",
                has_matches,
                Dir::Prev,
            ))
            .child(nav_btn(
                "term-find-next",
                "Coincidencia siguiente",
                has_matches,
                Dir::Next,
            ))
            .child(close_btn);

        let card = div()
            .id("term-find-band")
            .w(px(t.widths.dialog))
            .max_w_full()
            .flex()
            .flex_col()
            .gap(px(t.space.s1))
            .p(px(t.space.s2))
            .bg(c(t.bg.overlay))
            .border(px(t.borders.hairline))
            .border_color(c(t.border.default))
            .rounded(px(t.radii.md))
            .shadow(vec![th::shadow(t.elevation.level1)])
            .when(v < 1.0, |d| {
                d.opacity(v)
                    .mt(px(crate::motion::slide_offset(v, t.space.s1)))
            })
            .occlude()
            .on_any_mouse_down(|_e, _w, cx| cx.stop_propagation())
            .on_mouse_up(MouseButton::Left, |_e, _w, cx| cx.stop_propagation())
            .on_scroll(|_e, _w, cx| cx.stop_propagation())
            .child(top_row)
            .when(failed, |d| {
                let msg = if no_tmux {
                    status.clone()
                } else {
                    format!("{status} · Intro para reintentar")
                };
                d.child(
                    th::text(div(), t.text.xs)
                        .text_color(c(t.status.error.fg))
                        .child(msg),
                )
            })
            .when(trimmed, |d| {
                d.child(
                    th::text(div(), t.text.xs)
                        .text_color(c(t.status.warn.fg))
                        .child("Consulta recortada (sin controles / máx. 256 B)"),
                )
            });

        Some(
            div()
                .absolute()
                .top(px(t.space.s1))
                .right(px(t.space.s3))
                .max_w_full()
                .pl(px(t.space.s2))
                .child(card)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{
        compute_visible_highlights, effective_view_pos, is_find_chord, pop_query, row_text,
        should_goto, SearchHl, TermSearch,
    };
    use agm_core::term::{Listener, TermState};
    use agm_core::tmuxscroll::TmuxScroll;
    use agm_proto::CaptureMatch;
    use gpui::{Keystroke, Modifiers};

    fn ks(key: &str, control: bool, shift: bool, alt: bool, platform: bool) -> Keystroke {
        Keystroke {
            modifiers: Modifiers {
                control,
                alt,
                shift,
                platform,
                ..Default::default()
            },
            key: key.into(),
            key_char: None,
        }
    }

    #[test]
    fn atajo_ctrl_shift_f_y_exclusiones() {
        assert!(is_find_chord(&ks("f", true, true, false, false)));
        assert!(!is_find_chord(&ks("f", true, false, false, false)));
        assert!(!is_find_chord(&ks("f", true, true, true, false))); // AltGr no
        assert!(!is_find_chord(&ks("f", true, true, false, true)));
        assert!(!is_find_chord(&ks("g", true, true, false, false)));
    }

    #[test]
    fn borrar_caracter_y_palabra_en_consulta() {
        assert_eq!(pop_query("hola", false), "hol");
        assert_eq!(pop_query("", false), "");
        assert_eq!(pop_query("uno dos  ", true), "uno ");
        assert_eq!(pop_query("uno dos", true), "uno ");
        assert_eq!(pop_query("uno ", true), "");
        assert_eq!(pop_query("a::b", true), "a::");
    }

    #[test]
    fn resaltado_visible_convierte_caracteres_cjk_y_combinantes_a_celdas() {
        let mut ts = TermState::new(12, 4, Listener::default());
        ts.advance(b"\r\n");
        ts.advance("日本xy e\u{301}z123".as_bytes());
        // línea 1 en la rejilla (history 100, pos 0 => offset 100 => línea capturada 101; 12 celdas)
        let matches = vec![
            CaptureMatch {
                line: 99,
                col: 0,
                len: 2,
            }, // fuera arriba
            CaptureMatch {
                line: 101,
                col: 2,
                len: 2,
            }, // "xy": col 2 en chars = celda 4, ancho 2
            CaptureMatch {
                line: 101,
                col: 5,
                len: 3,
            }, // "e\u{301}z": 3 chars = 2 celdas (e + combinante + z)
            CaptureMatch {
                line: 101,
                col: 0,
                len: 99,
            }, // 13 celdas se acotan al ancho 12
            CaptureMatch {
                line: 104,
                col: 0,
                len: 1,
            }, // fuera abajo
        ];
        let hls = compute_visible_highlights(&matches, Some(2), 100, 0, 4, 12, |r| {
            row_text(&ts.term, r, 0, 12)
        });
        assert_eq!(
            hls,
            vec![
                SearchHl {
                    row: 1,
                    c0: 4,
                    c1: 6,
                    current: false,
                },
                SearchHl {
                    row: 1,
                    c0: 7,
                    c1: 9,
                    current: true,
                },
                SearchHl {
                    row: 1,
                    c0: 0,
                    c1: 12,
                    current: false,
                },
            ]
        );
    }

    #[test]
    fn snap_y_salto_respetan_modo_copia_y_posicion() {
        let mut s = TermSearch::default();
        assert!(s.snap(None, false).is_none());
        s.open = true;
        assert!(s.snap(None, false).is_none()); // sin coincidencias
        assert_eq!(effective_view_pos(None, false, 42), (42, 0));
        let ts = TmuxScroll {
            in_mode: true,
            pane_id: "%1".into(),
            history: 1000,
            pos: 250,
            alt: false,
            height: 24,
        };
        assert_eq!(effective_view_pos(Some(&ts), true, 900), (1000, 250));
        assert_eq!(effective_view_pos(Some(&ts), false, 900), (1000, 0));
        assert!(!should_goto(0, false, 0));
        assert!(should_goto(0, true, 12));
        assert!(should_goto(10, false, 0));
        assert!(!should_goto(10, true, 10));
        assert_eq!(effective_view_pos(Some(&ts), true, 900), (1000, 250));
    }

    #[test]
    fn resaltado_acota_pos_mayor_que_history_y_snap_con_coincidencias() {
        let mut s = TermSearch {
            open: true,
            matches_arc: super::Arc::new(vec![CaptureMatch {
                line: 1,
                col: 0,
                len: 4,
            }]),
            ..Default::default()
        };
        let ts = TmuxScroll {
            in_mode: true,
            pane_id: "%1".into(),
            history: 10,
            pos: 50,
            alt: false,
            height: 4,
        };
        let sp = s.snap(Some(&ts), true).unwrap();
        let hls =
            compute_visible_highlights(&sp.matches, sp.cur, sp.history, sp.pos, 4, 20, |_| {
                "hola mundo".into()
            });
        assert_eq!(
            hls,
            vec![SearchHl {
                row: 1,
                c0: 0,
                c1: 4,
                current: false,
            }]
        );
        s.reset_local();
        assert!(!s.open);
        assert!(s.snap(Some(&ts), true).is_none());
    }
}
