use super::{Msg, TermView};
use crate::scrollbar::ScrollSource;
use agm_core::diag::LockOk;
use agm_core::session::TermSession;
use agm_core::tmuxscroll::{BarCtl, TmuxOp, TmuxScroll};
use alacritty_terminal::grid::{Dimensions, Scroll};
use gpui::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Aviso único (por app) del modo degradado de la barra de las terminales (S155).
pub(super) static BAR_DEGRADED_SHOWN: AtomicBool = AtomicBool::new(false);

/// Tope de lo retenido mientras viaja un `cancel` de la barra (ver `BarCtl::holding`): más allá se entrega ya.
pub(super) const HELD_MAX: usize = 64 * 1024;

/// Story 72 (FR-54, §11.3): fuente de la barra de una terminal. Con tmux, la política pura `BarCtl` (las órdenes las envía
/// la vista por su canal de mensajes, nunca desde el evento); sin tmux, la rejilla local de alacritty, sin consultas.
pub(super) enum TermSource {
    Tmux {
        ctl: Rc<RefCell<BarCtl>>,
        tx: futures::channel::mpsc::UnboundedSender<Msg>,
        degraded: Arc<dyn Fn() -> bool + Send + Sync>,
        on: Rc<Cell<bool>>,
    },
    Local {
        slot: Arc<Mutex<Option<TermSession>>>,
        on: Rc<Cell<bool>>,
    },
}

impl TermSource {
    pub(super) fn kick(tx: &futures::channel::mpsc::UnboundedSender<Msg>) {
        let _ = tx.unbounded_send(Msg::Bar);
    }
}

impl ScrollSource for TermSource {
    fn metrics(&self, axis: Axis) -> Option<agm_core::scrollbar::Metrics> {
        if axis != Axis::Vertical {
            return None;
        }
        let (m, on) = match self {
            TermSource::Tmux { ctl, on, .. } => {
                let m = ctl
                    .borrow()
                    .metrics()
                    .map(|m| agm_core::scrollbar::Metrics {
                        content: m.content as f32,
                        viewport: m.viewport as f32,
                        offset: m.offset as f32,
                    });
                (m, on)
            }
            TermSource::Local { slot, on } => {
                let m = slot.lock_ok().as_ref().and_then(|s| {
                    let ts = s.term.lock_ok();
                    let g = ts.term.grid();
                    let (h, v, d) = (g.history_size(), g.screen_lines(), g.display_offset());
                    (h > 0).then(|| agm_core::scrollbar::Metrics {
                        content: (h + v) as f32,
                        viewport: v as f32,
                        offset: h.saturating_sub(d) as f32,
                    })
                });
                (m, on)
            }
        };
        on.set(m.is_some_and(|m| m.overflows()));
        m
    }
    fn scroll_to(&self, axis: Axis, offset: f32) {
        if axis != Axis::Vertical {
            return;
        }
        let o = if offset.is_finite() {
            offset.round().max(0.0) as u32
        } else {
            0
        };
        match self {
            TermSource::Tmux {
                ctl, tx, degraded, ..
            } => {
                {
                    let mut c = ctl.borrow_mut();
                    if c.dragging() {
                        c.drag_to(o, degraded());
                    } else {
                        c.jump(o);
                    }
                }
                Self::kick(tx);
            }
            TermSource::Local { slot, .. } => {
                if let Some(s) = slot.lock_ok().as_ref() {
                    let mut ts = s.term.lock_ok();
                    let g = ts.term.grid();
                    let (h, d) = (g.history_size(), g.display_offset());
                    let to = h.saturating_sub(o as usize);
                    if to != d {
                        ts.term.scroll_display(Scroll::Delta(to as i32 - d as i32));
                    }
                }
            }
        }
    }
    fn follows_tail(&self) -> bool {
        true
    }
    fn drag_start(&self, _axis: Axis) {
        if let TermSource::Tmux { ctl, .. } = self {
            ctl.borrow_mut().press();
        }
    }
    fn drag_end(&self, _axis: Axis) {
        if let TermSource::Tmux {
            ctl, tx, degraded, ..
        } = self
        {
            ctl.borrow_mut().release(degraded());
            Self::kick(tx);
        }
    }
}

impl TermView {
    // ------------------------------------------------------------ story 72 (FR-54): barra de la terminal
    /// Envía la siguiente orden de la barra (una en vuelo; la respuesta trae el estado completo).
    pub(super) fn bar_pump(&mut self, cx: &mut Context<Self>) {
        let Some(ops) = self.tmux.clone() else { return };
        let Some(op) = self.bar.borrow_mut().next(Instant::now()) else {
            return;
        };
        if self.bar.borrow().optimistic_copy() && !self.copy_mode {
            // pulsar y mover el pulgar entra en modo copia: la banda de la story 52 aparece ya (optimista)
            self.copy_mode = true;
            cx.notify();
        }
        if !matches!(op, TmuxOp::Goto { .. }) {
            self.log(format!("barra: {op:?}"));
        }
        if op == TmuxOp::Cancel {
            // QA 72: el tope de la retención se cumple aunque no se teclee más y la respuesta tarde (helper colgado 3 s +
            // `wsl.exe` 4 s): un disparo único al vencer `HOLD_MAX` entrega lo retenido.
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(agm_core::tmuxscroll::HOLD_MAX)
                    .await;
                let _ = this.update(cx, |v, _| {
                    if !v.bar.borrow().holding(Instant::now()) {
                        v.flush_held();
                    }
                });
            })
            .detach();
        }
        let f = ops.scroll.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { agm_core::diag::catch_task(|| f(op)).unwrap_or(None) })
                .await;
            let _ = this.update(cx, |v, cx| v.bar_done(res, cx));
        })
        .detach();
    }

    pub(super) fn bar_done(&mut self, res: Option<TmuxScroll>, cx: &mut Context<Self>) {
        let in_mode = res.as_ref().map(|s| s.in_mode);
        if let Some(s) = res.as_ref() {
            self.search.sync_tmux_scroll(s);
        }
        let op = self.bar.borrow_mut().done(res);
        self.flush_held();
        let drag = self.bar.borrow().dragging();
        match in_mode {
            Some(m) if (!drag || m) && self.copy_mode != m => {
                self.log(format!("modo copia de tmux: {m} (barra)"));
                self.copy_mode = m;
            }
            // una orden sin confirmar: la consulta diferida de la story 52 dice cómo quedó (banda incluida)
            None if op.is_some_and(|o| o != TmuxOp::Query) => self.arm_mode_probe(cx),
            _ => {}
        }
        if self.tmux.as_ref().is_some_and(|o| (o.degraded)())
            && !BAR_DEGRADED_SHOWN.swap(true, Ordering::SeqCst)
        {
            self.note(
                "barra",
                format!(
                    "Barra de la terminal en modo lento: {}",
                    agm_core::tmuxscroll::DEGRADED_NOTICE
                ),
                cx,
            );
        }
        self.bar_pump(cx);
        cx.notify();
    }

    /// Consulta si hubo salida desde la última (S154 (a) y (c)); no pisa un arrastre ni otra orden.
    pub(super) fn bar_query(&mut self, cx: &mut Context<Self>) {
        if self.tmux.is_none() || self.ended.is_some() || !self.bar.borrow().stale() {
            return;
        }
        self.bar.borrow_mut().request_query();
        self.bar_pump(cx);
    }

    /// Consulta por salida (S154 (a)): se arma al PINTAR el panel (uno oculto o no maximizado queda `stale`), espera
    /// `OUTPUT_QUIET` de silencio y como mucho una cada `OUTPUT_EVERY`. Disparo único coalescido; en reposo nada armado.
    pub(super) fn arm_bar_output(&mut self, cx: &mut Context<Self>) {
        if self.bar_out_armed || self.ended.is_some() {
            return;
        }
        let Some(ops) = self.tmux.as_ref() else {
            return;
        };
        {
            let b = self.bar.borrow();
            if !b.stale() || b.busy() {
                return;
            }
        }
        if (ops.degraded)() {
            return; // degradado: solo (b) y (c), cada `wsl.exe` cuesta 0,1–0,5 s
        }
        self.bar_out_armed = true;
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(w) = this.update(cx, |v, _| v.bar.borrow().output_wait(Instant::now()))
                else {
                    return;
                };
                match w {
                    Some(d) if !d.is_zero() => cx.background_executor().timer(d).await,
                    _ => break,
                }
            }
            let _ = this.update(cx, |v, cx| {
                v.bar_out_armed = false;
                v.bar_query(cx);
            });
        })
        .detach();
    }

    /// Red de seguridad: un soltar del botón izquierdo siempre termina el arrastre de la barra (aunque la barra hubiera
    /// desaparecido a mitad y su `Element` no lo viera).
    pub(super) fn bar_release_safety(&mut self, cx: &mut Context<Self>) {
        if !self.bar.borrow().dragging() {
            return;
        }
        let degraded = self.tmux.as_ref().is_some_and(|o| (o.degraded)());
        self.bar.borrow_mut().release(degraded);
        self.bar_pump(cx);
    }

    /// Fuente de la barra para este fotograma (`None` = sin sesión o panel sin sesión).
    pub(super) fn bar_source(&self) -> Option<TermSource> {
        if self.ended.is_some() || self.slot.lock_ok().is_none() {
            return None;
        }
        let on = self.bar_on.clone();
        match &self.tmux {
            Some(ops) => Some(TermSource::Tmux {
                ctl: self.bar.clone(),
                tx: self.input_tx.clone()?,
                degraded: ops.degraded.clone(),
                on,
            }),
            None => Some(TermSource::Local {
                slot: self.slot.clone(),
                on,
            }),
        }
    }
}
