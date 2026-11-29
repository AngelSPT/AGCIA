use super::{TermEvent, TermView};
use crate::term_links::{self, LCell, Span};
use agm_core::linkcheck::Verdict;
use agm_core::termlink::{self, Cand, Target};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Flags;
use gpui::*;
use std::time::{Duration, Instant};

/// Ctrl SIN Mayús ni Alt ni Windows: el gesto de enlace (Ctrl+Mayús+clic sigue como hoy).
pub(super) fn link_mod(m: &Modifiers) -> bool {
    m.control && !m.shift && !m.alt && !m.platform
}

/// Espera máxima de un clic con veredicto pendiente (FR-65 AC6).
pub(super) const LINK_PENDING_MAX: Duration = Duration::from_secs(1);

/// Enlace bajo el puntero y su destino (`target: None` = veredicto pendiente: no se subraya ni se abre aún).
pub(super) struct Hit {
    pub(super) cand: Cand,
    pub(super) spans: Vec<Span>,
    pub(super) target: Option<Target>,
}

/// Enlace subrayado.
pub(super) struct Hover {
    pub(super) cand: Cand,
    pub(super) spans: Vec<Span>,
}

/// Clic con veredicto pendiente: abre si llega con el puntero aún en `cell` y antes de `LINK_PENDING_MAX`.
pub(super) struct PendingOpen {
    pub(super) cand: Cand,
    pub(super) cell: (usize, usize),
    pub(super) at: Instant,
}

/// Lo que `paint` lee: tramos a subrayar; `stale` = `paint` los descartó porque la rejilla cambió bajo ellos.
#[derive(Default)]
pub(super) struct LinkPaint {
    pub(super) spans: Vec<Span>,
    pub(super) stale: bool,
}

/// Mismo enlace aunque el índice dentro de la línea lógica difiera (unida vs. solo la fila).
pub(super) fn same_link(a: &Cand, b: &Cand) -> bool {
    (a.kind, &a.raw, a.line, a.col) == (b.kind, &b.raw, b.line, b.col)
}

impl TermView {
    /// Candidatos bajo `pos`, por prioridad: OSC 8 y luego la gramática sobre la línea lógica (unida, solo la fila). Lee la
    /// rejilla VISIBLE (`Line(y - display_offset)`: scrollback y modo copia).
    pub(super) fn cands_at(&self, pos: Point<Pixels>) -> Vec<(Cand, Vec<Span>)> {
        if !self.in_grid(pos) {
            return Vec::new();
        }
        let (col, row) = self.cell_at(pos);
        self.with_session(|s| {
            let ts = s.term.lock().unwrap();
            let g = ts.term.grid();
            let off = g.display_offset() as i32;
            let (rows, cols) = (g.screen_lines(), g.columns());
            let at = |r: usize, c: usize| &g[Line(r as i32 - off)][Column(c)];
            let cell = |r: usize, c: usize| {
                let x = at(r, c);
                let f = x.flags;
                LCell {
                    ch: x.c,
                    wrap: f.contains(Flags::WRAPLINE),
                    spacer: f.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER),
                    wide: f.contains(Flags::WIDE_CHAR),
                }
            };
            let mut out: Vec<(Cand, Vec<Span>)> = Vec::new();
            if let Some((uri, spans)) =
                term_links::osc8_span(rows, cols, &|r, c| at(r, c).hyperlink(), row, col)
            {
                if let Some(c) = termlink::osc8_target(&uri) {
                    out.push((c, spans));
                }
            }
            for j in term_links::logical_line(rows, cols, &cell, row, col) {
                if let Some(c) = termlink::detect(&j.chars, j.at) {
                    let spans = term_links::spans_of(&j, c.start, c.end);
                    out.push((c, spans));
                }
            }
            out
        })
        .unwrap_or_default()
    }

    /// Enlace bajo `pos`: el primero con destino existente (R49: unida y luego la fila). URLs: siempre (sin existencia). Una
    /// ruta sin veredicto en caché no se subraya ni se abre (S183); con `submit` se pide el trabajo de fondo y el resultado
    /// llega por `Msg::LinkReady`. `target: None` = veredicto pendiente.
    pub(super) fn detect_hit(&self, pos: Point<Pixels>, submit: bool) -> Option<Hit> {
        let cands = self.cands_at(pos);
        let mut pending: Option<(Cand, Vec<Span>)> = None;
        let mut batch: Vec<agm_core::linkcheck::Variant> = Vec::new();
        for (cand, spans) in cands {
            if cand.kind == termlink::Kind::Url {
                let url = cand.raw.clone();
                return Some(Hit {
                    cand,
                    spans,
                    target: Some(Target::Url(url)),
                });
            }
            let (Some(cfg), Some(res)) = (&self.link_cfg, &self.resolver) else {
                continue;
            };
            let vars = termlink::link_variants(
                &cand,
                &cfg.distro,
                cfg.tab_root.is_some() && cfg.root.starts_with('/'),
            );
            if vars.is_empty() {
                continue;
            }
            match res.lookup(&vars) {
                Verdict::Known(kind, idx) => {
                    let is_dir = match kind {
                        agm_core::linkcheck::Kind::File => false,
                        agm_core::linkcheck::Kind::Dir => true,
                        agm_core::linkcheck::Kind::Other => continue,
                    };
                    let Some(path) = res.path_of(&vars[idx]) else {
                        continue;
                    };
                    let r = termlink::Resolved {
                        path,
                        line: cand.line,
                        col: cand.col,
                    };
                    let target =
                        termlink::target_for(&r, is_dir, cfg.tab_root.as_ref(), &cfg.distro);
                    return Some(Hit {
                        cand,
                        spans,
                        target: Some(target),
                    });
                }
                Verdict::Pending => {
                    batch.extend(vars);
                    pending.get_or_insert((cand, spans));
                }
                Verdict::Unknown => {}
            }
        }
        let (cand, spans) = pending?;
        if submit {
            if let Some(res) = &self.resolver {
                res.submit(&batch);
            }
        }
        Some(Hit {
            cand,
            spans,
            target: None,
        })
    }

    /// Recalcula el subrayado en `last_pos` (solo con Ctrl y sin modal ni menú); `notify` solo si el enlace cambia.
    pub(super) fn refresh_hover(&mut self, submit: bool, cx: &mut Context<Self>) {
        let Some(pos) = self
            .last_pos
            .filter(|_| self.link_mod && !self.gate.blocked() && self.ctx_menu.is_none())
        else {
            self.clear_hover(cx);
            return;
        };
        let stale = std::mem::take(&mut self.link_paint.lock().unwrap().stale);
        if stale {
            self.link_hover = None;
            self.hover_cell = None;
        }
        let cell = self.in_grid(pos).then(|| self.cell_at(pos));
        if cell.is_some() && cell == self.hover_cell {
            return;
        }
        self.hover_cell = cell;
        let new = self.detect_hit(pos, submit).and_then(|h| {
            h.target.map(|_| Hover {
                cand: h.cand,
                spans: h.spans,
            })
        });
        if new.as_ref().map(|h| (&h.cand, &h.spans))
            == self.link_hover.as_ref().map(|h| (&h.cand, &h.spans))
        {
            return;
        }
        self.link_paint.lock().unwrap().spans =
            new.as_ref().map(|h| h.spans.clone()).unwrap_or_default();
        self.link_hover = new;
        cx.notify();
    }

    pub(super) fn clear_hover(&mut self, cx: &mut Context<Self>) {
        self.hover_cell = None;
        let had = self.link_hover.take().is_some();
        let mut lp = self.link_paint.lock().unwrap();
        let had_spans = !lp.spans.is_empty();
        lp.spans.clear();
        lp.stale = false;
        drop(lp);
        if had || had_spans {
            cx.notify();
        }
    }

    /// Ctrl+clic izquierdo consumido (ver `link_gate`): ni informe a tmux ni selección. Cierra el menú contextual si lo hay.
    pub(super) fn on_link_down(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        self.down_here = false; // el clic no empezó «aquí» para tmux: su up y sus movimientos se suprimen (`sep_gate`)
        self.last_pos = Some(pos);
        self.hover_cell = None;
        self.close_menu(cx);
        let cand = self.detect_hit(pos, true).map(|h| h.cand);
        self.link_down = Some(cand);
    }

    /// «Up» de una pulsación Ctrl consumida: si el candidato recalculado en el mismo sitio coincide y está validado, abre.
    pub(super) fn on_link_up(
        &mut self,
        down: Option<Cand>,
        pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.last_pos = Some(pos);
        let Some(down) = down else { return };
        let Some(hit) = self.detect_hit(pos, true) else {
            return;
        };
        if !same_link(&hit.cand, &down) {
            return;
        }
        match hit.target {
            Some(t) => {
                self.clear_hover(cx);
                cx.emit(TermEvent::OpenLink(t));
            }
            // Veredicto pendiente: si llega con el puntero en la celda y en ≤ 1 s, se abre (sin temporizador, FR-65 AC6).
            None => {
                self.pending_open = Some(PendingOpen {
                    cand: hit.cand,
                    cell: self.cell_at(pos),
                    at: Instant::now(),
                })
            }
        }
    }

    /// El resolvedor dejó un resultado vigente: abre el clic pendiente (si sigue vigente) y repinta el hover.
    pub(super) fn on_link_ready(&mut self, cx: &mut Context<Self>) {
        self.hover_cell = None;
        if let Some(p) = self.pending_open.take() {
            if p.at.elapsed() <= LINK_PENDING_MAX {
                if let Some(pos) = self
                    .last_pos
                    .filter(|pos| self.in_grid(*pos) && self.cell_at(*pos) == p.cell)
                {
                    if let Some(Hit {
                        cand,
                        target: Some(t),
                        ..
                    }) = self.detect_hit(pos, false)
                    {
                        if same_link(&cand, &p.cand) {
                            self.clear_hover(cx);
                            cx.emit(TermEvent::OpenLink(t));
                        }
                    }
                }
            }
        }
        if self.link_mod {
            self.refresh_hover(false, cx);
        }
    }
}
