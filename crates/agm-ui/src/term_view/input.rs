use super::drag_sel::{autoscroll_steps, CapturedRow, DragScrollBuf};
use super::{pad, sep_gate, MouseEv, TermView};
use crate::input_gate::ModalText;
use crate::keys::{encode_key, is_text_key};
use agm_core::diag::LockOk;
use agm_core::term::Listener;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point as GridPoint, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::{Term, TermMode};
use gpui::*;
use std::sync::Mutex;
use std::time::Duration;

const AUTOSCROLL_INTERVAL: Duration = Duration::from_millis(60);

/// Sincroniza `DragScrollBuf` con el estado actual de la rejilla y refleja el tramo visible en `term.selection`.
pub(super) fn sync_drag_buf_with_term(drag_buf: &Mutex<DragScrollBuf>, term: &mut Term<Listener>) {
    let mut buf = drag_buf.lock_ok();
    if !buf.should_sync() {
        return;
    }
    let off = term.grid().display_offset() as i32;
    let nrows = term.screen_lines();
    let ncols = term.columns();
    let curr: Vec<CapturedRow> = (0..nrows)
        .map(|r| CapturedRow::from_term_row(term, r, off, ncols))
        .collect();
    buf.sync_grid(&curr);
    term.selection = buf.visible_alacritty_selection(off);
}

impl TermView {
    // ------------------------------------------------------------ entrada
    pub(super) fn on_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        self.swallow_menu_char = false;
        // Story 82 (§13.3): el cwd del panel puede cambiar con la orden que acaba de lanzarse.
        if ks.key == "enter" {
            if let Some(r) = &self.resolver {
                r.invalidate_cwd();
            }
        }
        if self.ctx_menu.is_some() {
            self.menu_key(ks.key.as_str(), cx);
            self.swallow_menu_char = self.ctx_menu.is_none() && is_text_key(ks);
            return;
        }
        // Story 158: confirmación de pegado abierta: Intro pega, Esc cancela, el resto se ignora.
        if self.pending_paste.is_some() {
            let done = match ks.key.as_str() {
                "enter" => Some(true),
                "escape" => Some(false),
                _ => None,
            };
            if let Some(ok) = done {
                self.confirm_paste(ok, cx);
                // El WM_CHAR de Intro llega justo después de esta tecla: sin esto, su `\r` ejecutaría lo pegado.
                self.swallow_menu_char = is_text_key(ks);
            }
            return;
        }
        // Story 160 (FR-109): Ctrl+Shift+F abre/reenfoca la banda de búsqueda en el scrollback del terminal.
        if !self.gate.blocked() && super::search::is_find_chord(ks) {
            self.open_search(cx);
            cx.stop_propagation();
            return;
        }
        if !self.gate.blocked() && self.search_focused() {
            self.search_key(ev, cx);
            cx.stop_propagation();
            return;
        }
        if !self.gate.blocked()
            && self.search_open()
            && ks.key == "escape"
            && !m.control
            && !m.alt
            && !m.platform
        {
            self.close_search(true, cx);
            self.swallow_menu_char = is_text_key(ks);
            cx.stop_propagation();
            return;
        }
        // Story 60 (FR-41 b): Ctrl+Shift+V / Shift+Insert pegan siempre (archivos, texto o imagen) y avisan si no hay nada.
        if (m.control && m.shift && ks.key == "v")
            || (m.shift && !m.control && !m.alt && ks.key == "insert")
        {
            self.paste_clipboard(true, cx);
            cx.notify();
            return;
        }
        // Ctrl+V (story 158, S336): en una aplicación de pantalla alterna (vim, less…) envía ^V; si no, pega lo mismo que antes y
        // solo con el portapapeles vacío envía 0x16 (readline/vim) como siempre.
        if m.control && !m.shift && !m.alt && !m.platform && ks.key == "v" {
            self.ctrl_v(cx);
            cx.notify();
            return;
        }
        // Ctrl+C con texto seleccionado COPIA y conserva la selección (como Windows Terminal); sin selección es el
        // Ctrl+C de siempre (0x03 a la aplicación). Ctrl+Mayús+C / Ctrl+Ins copian siempre.
        if m.control
            && !m.shift
            && !m.alt
            && !m.platform
            && ks.key == "c"
            && self.selected_text().is_some()
        {
            self.copy_selection(cx);
            cx.notify();
            return;
        }
        if (m.control && m.shift && ks.key == "c")
            || (m.control && !m.shift && !m.alt && ks.key == "insert")
        {
            self.copy_selection(cx);
            return;
        }
        // Historial local (fuera de pantalla alterna): Shift+RePág/AvPág/Inicio/Fin
        if m.shift
            && !m.control
            && !m.alt
            && matches!(ks.key.as_str(), "pageup" | "pagedown" | "home" | "end")
            && !self.mode().contains(TermMode::ALT_SCREEN)
        {
            let sc = match ks.key.as_str() {
                "pageup" => Scroll::PageUp,
                "pagedown" => Scroll::PageDown,
                "home" => Scroll::Top,
                _ => Scroll::Bottom,
            };
            self.with_session(|s| s.term.lock_ok().term.scroll_display(sc));
            cx.notify();
            return;
        }
        let text_key = is_text_key(ks);
        if super::leaves_copy_mode(self.copy_mode, ks.key.as_str(), text_key) {
            // Story 91 (R4): texto/Intro en modo copia: primero se sale (cancel en segundo plano); la tecla espera en `held`.
            self.leave_copy_mode(cx);
        } else if self.copy_mode {
            self.arm_mode_probe(cx); // Esc sale de tmux del modo copia: la banda se retira tras la consulta
        }
        if text_key {
            return; // llega por replace_text_in_range (WM_CHAR / IME)
        }
        if ks.key == "space" && ks.modifiers.control {
            self.swallow_space = true;
        }
        if let Some(b) = encode_key(ks, self.mode()) {
            if self.clear_selection() {
                cx.notify();
            }
            self.scroll_bottom();
            self.write(&b);
        }
    }

    // ------------------------------------------------------------ selección y copiado
    /// (punto de la rejilla, lado de la celda) bajo una posición de ventana, teniendo en cuenta el desplazamiento del historial.
    pub(super) fn grid_point(&self, pos: Point<Pixels>) -> (GridPoint, Side) {
        let (x, y) = self.cell_at(pos);
        let off = self
            .with_session(|s| s.term.lock_ok().term.grid().display_offset() as i32)
            .unwrap_or(0);
        let l = self.layout.lock_ok();
        let fx = (f32::from(pos.x - l.origin.x) - pad()) / l.cell_w - x as f32;
        (
            GridPoint::new(Line(y as i32 - off), Column(x)),
            if fx < 0.5 { Side::Left } else { Side::Right },
        )
    }

    pub(super) fn start_selection(
        &mut self,
        pos: Point<Pixels>,
        clicks: usize,
        cx: &mut Context<Self>,
    ) {
        self.stop_autoscroll();
        self.drag_pos = Some(pos);
        let (pt, side) = self.grid_point(pos);
        let ty = match clicks {
            0 | 1 => SelectionType::Simple,
            2 => SelectionType::Semantic,
            _ => SelectionType::Lines,
        };
        let has_tmux = self.tmux.is_some();
        self.with_session(|s| {
            let mut ts = s.term.lock_ok();
            ts.term.selection = Some(Selection::new(ty, pt, side));
            if has_tmux {
                self.drag_buf
                    .lock_ok()
                    .start_from_term(&ts.term, ty, pt, side);
            } else {
                self.drag_buf.lock_ok().clear();
            }
        });
        self.selecting = true;
        self.cache.lock_ok().force_full = true;
        cx.notify();
    }

    fn drag_bounds(&self) -> (f32, f32, f32) {
        let l = self.layout.lock_ok();
        let top = f32::from(l.origin.y);
        let bottom = top + l.rows as f32 * l.cell_h + 2. * pad();
        (top, bottom, l.cell_h)
    }

    pub(super) fn stop_autoscroll(&mut self) {
        if self.autoscroll_active {
            self.autoscroll_active = false;
            self.autoscroll_gen = self.autoscroll_gen.wrapping_add(1);
        }
    }

    fn start_autoscroll(&mut self, cx: &mut Context<Self>) {
        if self.autoscroll_active {
            return;
        }
        self.autoscroll_active = true;
        self.autoscroll_gen = self.autoscroll_gen.wrapping_add(1);
        let gen = self.autoscroll_gen;
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(AUTOSCROLL_INTERVAL).await;
            let keep = this
                .update(cx, |v, cx| v.on_autoscroll_tick(gen, cx))
                .unwrap_or(false);
            if !keep {
                break;
            }
        })
        .detach();
    }

    fn on_autoscroll_tick(&mut self, gen: u64, cx: &mut Context<Self>) -> bool {
        if !self.autoscroll_active || self.autoscroll_gen != gen || !self.selecting {
            self.autoscroll_active = false;
            return false;
        }
        let Some(pos) = self.drag_pos else {
            self.autoscroll_active = false;
            return false;
        };
        let (top, bottom, cell_h) = self.drag_bounds();
        let steps = autoscroll_steps(f32::from(pos.y), top, bottom, cell_h);
        if steps == 0 {
            self.stop_autoscroll();
            return false;
        }
        self.apply_drag_scroll(steps, pos, cx);
        true
    }

    fn apply_drag_scroll(&mut self, steps: i32, pos: Point<Pixels>, cx: &mut Context<Self>) {
        if steps == 0 {
            return;
        }
        let up = steps > 0;
        if self.tmux.is_some() {
            let mut reported = false;
            for _ in 0..steps.abs() {
                if self.mouse_report(3, None, pos, &Modifiers::default(), up) {
                    reported = true;
                }
            }
            if reported {
                self.bar.borrow_mut().wheel(steps);
                let (pt, side) = self.grid_point(pos);
                {
                    let mut buf = self.drag_buf.lock_ok();
                    buf.on_scroll_hint(steps);
                    buf.update_cursor(pt.line.0.max(0) as usize, pt.column.0, side);
                }
                self.arm_mode_probe(cx);
                cx.notify();
            }
        } else {
            self.with_session(|s| s.term.lock_ok().term.scroll_display(Scroll::Delta(steps)));
            let (pt, side) = self.grid_point(pos);
            self.with_session(|s| {
                if let Some(sel) = s.term.lock_ok().term.selection.as_mut() {
                    sel.update(pt, side);
                }
            });
            cx.notify();
        }
    }

    pub(super) fn update_selection(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        self.drag_pos = Some(pos);
        // arrastre fuera de la ventana: desplaza el historial y activa auto-scroll periódico (~60 ms)
        let (top, bottom, cell_h) = self.drag_bounds();
        let steps = autoscroll_steps(f32::from(pos.y), top, bottom, cell_h);
        if steps != 0 {
            if !self.autoscroll_active {
                self.apply_drag_scroll(steps, pos, cx);
                self.start_autoscroll(cx);
            }
        } else {
            self.stop_autoscroll();
        }
        let (pt, side) = self.grid_point(pos);
        let has_tmux = self.tmux.is_some();
        self.with_session(|s| {
            let mut ts = s.term.lock_ok();
            if has_tmux {
                let off = ts.term.grid().display_offset() as i32;
                let nrows = ts.term.screen_lines();
                let ncols = ts.term.columns();
                let active = {
                    let mut buf = self.drag_buf.lock_ok();
                    if buf.should_sync() {
                        let curr: Vec<CapturedRow> = (0..nrows)
                            .map(|r| CapturedRow::from_term_row(&ts.term, r, off, ncols))
                            .collect();
                        buf.sync_grid(&curr);
                    }
                    buf.update_cursor((pt.line.0 + off).max(0) as usize, pt.column.0, side);
                    buf.active
                };
                if active {
                    ts.term.selection = self.drag_buf.lock_ok().visible_alacritty_selection(off);
                } else if let Some(sel) = ts.term.selection.as_mut() {
                    sel.update(pt, side);
                }
            } else if let Some(sel) = ts.term.selection.as_mut() {
                sel.update(pt, side);
            }
        });
        cx.notify();
    }

    /// Termina el arrastre: copia lo seleccionado (copiar al seleccionar); un clic simple sin arrastre solo limpia.
    pub(super) fn finish_selection(&mut self, cx: &mut Context<Self>) {
        self.stop_autoscroll();
        self.selecting = false;
        self.drag_pos = None;
        let has_tmux = self.tmux.is_some();
        let empty = self
            .with_session(|s| {
                let mut ts = s.term.lock_ok();
                if has_tmux {
                    let off = ts.term.grid().display_offset() as i32;
                    let nrows = ts.term.screen_lines();
                    let ncols = ts.term.columns();
                    let (active, is_empty) = {
                        let mut buf = self.drag_buf.lock_ok();
                        if buf.should_sync() {
                            let curr: Vec<CapturedRow> = (0..nrows)
                                .map(|r| CapturedRow::from_term_row(&ts.term, r, off, ncols))
                                .collect();
                            buf.sync_grid(&curr);
                        }
                        buf.finish();
                        (buf.active, buf.is_empty())
                    };
                    if active {
                        ts.term.selection =
                            self.drag_buf.lock_ok().visible_alacritty_selection(off);
                        return is_empty;
                    }
                }
                ts.term.selection.as_ref().is_none_or(|x| x.is_empty())
            })
            .unwrap_or(true);
        if empty {
            self.clear_selection();
        } else {
            self.copy_selection(cx);
        }
        cx.notify();
    }

    pub(super) fn selected_text(&self) -> Option<String> {
        {
            let buf = self.drag_buf.lock_ok();
            if buf.active {
                return buf.selected_text();
            }
        }
        self.with_session(|s| s.term.lock_ok().term.selection_to_string())
            .flatten()
            .filter(|t| !t.is_empty())
    }

    pub(super) fn copy_selection(&mut self, cx: &mut Context<Self>) {
        if let Some(t) = self.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(t));
        }
    }

    /// Quita la selección; true si había una.
    pub(super) fn clear_selection(&mut self) -> bool {
        self.selecting = false;
        self.stop_autoscroll();
        self.drag_pos = None;
        let had_buf = self.drag_buf.lock_ok().clear();
        let had = self
            .with_session(|s| s.term.lock_ok().term.selection.take().is_some())
            .unwrap_or(false);
        if had || had_buf {
            self.cache.lock_ok().force_full = true;
        }
        had || had_buf
    }

    pub(super) fn cell_at(&self, pos: Point<Pixels>) -> (usize, usize) {
        let l = self.layout.lock_ok();
        let x = ((f32::from(pos.x - l.origin.x) - pad()) / l.cell_w)
            .floor()
            .max(0.) as usize;
        let y = ((f32::from(pos.y - l.origin.y) - pad()) / l.cell_h)
            .floor()
            .max(0.) as usize;
        (
            x.min((l.cols as usize).saturating_sub(1)),
            y.min((l.rows as usize).saturating_sub(1)),
        )
    }

    /// true si el evento debe ignorarse porque pertenece al arrastre de un separador (ver `sep_gate`).
    /// El botón izquierdo se pulsó en este terminal y se soltó FUERA de él (otro panel, un separador, la barra, el
    /// árbol o fuera de la ventana), o se soltó y el puntero ha vuelto con el botón ya libre: el `mouse_up` nunca
    /// llegaría a este terminal y tmux se quedaría en modo copia hasta pulsar `q` (QA 09 obs. 1). Se cierra el
    /// arrastre aquí: informe de soltar a la PTY, o fin de la selección local.
    /// Story 72: `on_bar` = se soltó DENTRO del terminal pero sobre la franja de la barra (que tapa al terminal y se comería
    /// el «up»): se cierra igual que un soltar normal (informe a la PTY o fin de la selección), sin la cancelación del core.
    pub(super) fn release_outside(
        &mut self,
        pos: Point<Pixels>,
        m: &Modifiers,
        on_bar: bool,
        cx: &mut Context<Self>,
    ) {
        // Story 82: una pulsación Ctrl consumida que acaba fuera no tiene «up» que la cierre aquí; no hay nada que enviar a tmux.
        self.link_down = None;
        self.stop_autoscroll();
        if !self.down_here {
            return;
        }
        self.down_here = false;
        if self.selecting {
            self.finish_selection(cx);
        } else {
            self.mouse_report(1, Some(MouseButton::Left), pos, m, false);
        }
        // Red de seguridad (story 19, architecture §8.4): si tmux sigue en modo copia, el core lo cancela por `wsl.rs`
        // (nunca con teclas al panel). Va en un hilo: `wsl.exe` tarda ~100-200 ms.
        if let (Some(c), false) = (self.cancel_copy.clone(), on_bar) {
            std::thread::spawn(move || c());
        }
        self.arm_mode_probe(cx);
    }

    /// true si hay contenido visible (alguna celda no vacía): marca de la restauración (NFR-7).
    pub(super) fn has_content(&self) -> bool {
        self.with_session(|s| {
            let ts = s.term.lock_ok();
            let g = ts.term.grid();
            (0..g.screen_lines())
                .any(|y| (0..g.columns()).any(|x| g[Line(y as i32)][Column(x)].c > ' '))
        })
        .unwrap_or(false)
    }

    pub(super) fn gate(&mut self, ev: MouseEv, cx: &App) -> bool {
        let (suppress, flag) = sep_gate(cx.has_active_drag(), self.down_here, ev);
        self.down_here = flag;
        suppress
    }

    /// Informe de ratón SGR/X10. `kind`: 0 down, 1 up, 2 move, 3 wheel. true si lo consumió el modo ratón.
    pub(super) fn mouse_report(
        &self,
        kind: u8,
        button: Option<MouseButton>,
        pos: Point<Pixels>,
        m: &Modifiers,
        wheel_up: bool,
    ) -> bool {
        let mode = self.mode();
        // Shift fuerza la selección local aunque la aplicación pida ratón (convención xterm)
        if !mode.intersects(TermMode::MOUSE_MODE) || m.shift {
            return false;
        }
        // El botón izquierdo (clic/arrastre/soltar) es SIEMPRE selección local de AGCIA: con `mouse on` en tmux (siempre activo
        // aquí) el arrastre entraba en el modo copia de tmux, que al soltar copia y se CANCELA (la selección desaparecía y
        // Ctrl+C acababa interrumpiendo el programa). La rueda y el resto de botones siguen yendo a tmux.
        if button == Some(MouseButton::Left) && kind != 3 {
            return false;
        }
        if kind == 2
            && !(mode.contains(TermMode::MOUSE_MOTION)
                || (mode.contains(TermMode::MOUSE_DRAG) && button.is_some()))
        {
            return true;
        }
        let (x, y) = self.cell_at(pos);
        let mut b: u32 = match (kind, button) {
            (3, _) => {
                if wheel_up {
                    64
                } else {
                    65
                }
            }
            (_, Some(MouseButton::Left)) => 0,
            (_, Some(MouseButton::Middle)) => 1,
            (_, Some(MouseButton::Right)) => 2,
            _ => 3,
        };
        if kind == 2 {
            b += 32;
        }
        if m.shift {
            b += 4;
        }
        if m.alt {
            b += 8;
        }
        if m.control {
            b += 16;
        }
        if mode.contains(TermMode::SGR_MOUSE) {
            let end = if kind == 1 { 'm' } else { 'M' };
            self.write(format!("\x1b[<{};{};{}{}", b, x + 1, y + 1, end).as_bytes());
        } else {
            let b = if kind == 1 { 3 } else { b };
            if x < 223 && y < 223 {
                self.write(&[
                    0x1b,
                    b'[',
                    b'M',
                    (32 + b) as u8,
                    (33 + x) as u8,
                    (33 + y) as u8,
                ]);
            }
        }
        true
    }

    pub(super) fn scroll_wheel(&mut self, lines: i32, pos: Point<Pixels>, m: &Modifiers) {
        if lines == 0 {
            return;
        }
        let up = lines > 0;
        let mut reported = false;
        for _ in 0..lines.abs() {
            if self.mouse_report(3, None, pos, m, up) {
                reported = true;
                continue;
            }
            let mode = self.mode();
            if mode.contains(TermMode::ALT_SCREEN) && mode.contains(TermMode::ALTERNATE_SCROLL) {
                self.write(if up { b"\x1b[A" } else { b"\x1b[B" });
            } else {
                self.with_session(|s| {
                    s.term
                        .lock_ok()
                        .term
                        .scroll_display(Scroll::Delta(if up { 1 } else { -1 }))
                });
            }
        }
        // Story 72: con tmux la rueda la mueve tmux (modo copia); el pulgar se adelanta ±5 líneas y la consulta corrige.
        if reported && self.tmux.is_some() {
            self.bar.borrow_mut().wheel(lines);
            if self.selecting {
                self.drag_pos = Some(pos);
                let (pt, side) = self.grid_point(pos);
                {
                    let mut buf = self.drag_buf.lock_ok();
                    buf.on_scroll_hint(lines);
                    buf.update_cursor(pt.line.0.max(0) as usize, pt.column.0, side);
                }
                self.with_session(|s| {
                    let mut ts = s.term.lock_ok();
                    let off = ts.term.grid().display_offset() as i32;
                    let buf = self.drag_buf.lock_ok();
                    if buf.active {
                        ts.term.selection = buf.visible_alacritty_selection(off);
                    }
                });
            }
        }
    }

    // ------------------------------------------------------------ enlaces de ruta (story 82)
    /// ¿`pos` cae dentro de la rejilla (no en el relleno ni bajo la última fila)?
    pub(super) fn in_grid(&self, pos: Point<Pixels>) -> bool {
        let l = self.layout.lock_ok();
        let (x, y) = (
            f32::from(pos.x - l.origin.x) - pad(),
            f32::from(pos.y - l.origin.y) - pad(),
        );
        x >= 0. && y >= 0. && x < l.cell_w * l.cols as f32 && y < l.cell_h * l.rows as f32
    }
}

// ------------------------------------------------------------------ entrada de texto (WM_CHAR / IME)
pub(super) fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

impl EntityInputHandler for TermView {
    fn text_for_range(
        &mut self,
        _r: std::ops::Range<usize>,
        adj: &mut Option<std::ops::Range<usize>>,
        _w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        *adj = None;
        None
    }

    fn selected_text_range(
        &mut self,
        _ignore: bool,
        _w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let pre = if !self.gate.blocked() && self.search_focused() {
            &self.search.preedit
        } else {
            &self.preedit
        };
        let n = utf16_len(pre);
        Some(UTF16Selection {
            range: n..n,
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<std::ops::Range<usize>> {
        let pre = if !self.gate.blocked() && self.search_focused() {
            &self.search.preedit
        } else {
            &self.preedit
        };
        if pre.is_empty() {
            None
        } else {
            Some(0..utf16_len(pre))
        }
    }

    fn unmark_text(&mut self, _w: &mut Window, cx: &mut Context<Self>) {
        self.preedit.clear();
        self.search.preedit.clear();
        if self.gate.blocked() {
            self.gate.deliver(ModalText::Preedit(""), cx);
        }
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        _r: Option<std::ops::Range<usize>>,
        text: &str,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let had_preedit = !self.preedit.is_empty() || !self.search.preedit.is_empty();
        self.route_text(text, cx);
        if had_preedit {
            cx.notify(); // solo hay que repintar si desaparece el texto en composición
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _r: Option<std::ops::Range<usize>>,
        new_text: &str,
        _sel: Option<std::ops::Range<usize>>,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.gate.blocked() {
            self.preedit.clear();
            self.search.preedit.clear();
            self.gate.deliver(ModalText::Preedit(new_text), cx);
        } else if self.search_focused() {
            self.search.preedit = new_text.to_string();
        } else {
            self.preedit = new_text.to_string();
        }
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _r: std::ops::Range<usize>,
        _eb: Bounds<Pixels>,
        _w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let (row, col) = self
            .with_session(|s| {
                let c = s.term.lock_ok().term.grid().cursor.point;
                (c.line.0.max(0) as usize, c.column.0)
            })
            .unwrap_or((0, 0));
        let l = self.layout.lock_ok();
        Some(Bounds::new(
            point(
                l.origin.x + px(pad() + col as f32 * l.cell_w),
                l.origin.y + px(pad() + row as f32 * l.cell_h),
            ),
            size(px(l.cell_w), px(l.cell_h)),
        ))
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
