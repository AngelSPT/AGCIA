#[cfg(feature = "test-hooks")]
use super::bench::{echo_in_grid, Probe, Tput, TputGuard};
use super::drag_sel::DragScrollBuf;
use super::links::{link_mod, LinkPaint};
use super::rows::{
    build_row, key_invalidates, plan_shape, rgb_h, shape_rows, RowCache, RowData, ShapeKey,
};
use super::search::{compute_visible_highlights, row_text, SearchPaintSnap};
use super::{font_size, hairline, marker, pad, Layout, MouseEv, TermView};
use crate::scrollbar::scrollbar;
use crate::term_links::{link_gate, LinkEv};
use crate::theme::{self as th, ActiveTheme};
use agm_core::diag::LockOk;
use agm_core::pty::Command;
use agm_core::session::TermSession;
use agm_core::term::appearance::{Highlight, PaintColors};
use agm_core::term::{def_bg, rgb3};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::{TermDamage, TermMode};
use alacritty_terminal::vte::ansi::CursorShape;
use gpui::prelude::FluentBuilder;
use gpui::*;
#[cfg(feature = "test-hooks")]
use std::sync::Arc;
use std::sync::Mutex;
#[cfg(feature = "test-hooks")]
use std::time::Instant;

// ------------------------------------------------------------------ render
pub(super) fn measure(window: &mut Window, font: &Font) -> (f32, f32) {
    let ts = window.text_system();
    let fid = ts.resolve_font(font);
    let fsize = px(font_size());
    let w = ts
        .advance(fid, fsize, 'M')
        .map(|s| f32::from(s.width))
        .unwrap_or(8.4);
    // Alto de celda = `text.terminal.line` (S45: 18 px aprobado en `ux-direccion-visual.md`), no el natural de la
    // fuente (la Nerd Font mide 19 px a 14 px de cuerpo).
    // Story 105: con el zoom la celda crece/encoge en la misma proporción (mínimo 1 px: sin filas de altura cero).
    let line = crate::zoom::line(agm_theme::active().text.terminal.line);
    (w, line)
}

impl Render for TermView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fam = crate::fonts::terminal_family();
        if fam != self.font_family {
            // La fuente del terminal cambió (Nerd Font registrada tras el primer frame): se remide y se repinta todo.
            self.font_family = fam;
            self.font = font(fam);
            self.metrics = None;
            self.cache.lock_ok().force_full = true;
        }
        let zoomed = self.zoom_px != crate::zoom::size();
        if zoomed {
            // Story 105: el zoom cambió; se remide la celda y se repinta todo. El `Resize` hacia la PTY/tmux sale del
            // prepaint del lienzo (cols/filas recalculadas con la celda nueva), así `stty size` coincide con la rejilla.
            self.zoom_px = crate::zoom::size();
            self.metrics = None;
            self.cache.lock_ok().force_full = true;
        }
        let (cw, ch) = *self
            .metrics
            .get_or_insert_with(|| measure(window, &self.font));
        {
            let mut l = self.layout.lock_ok();
            l.cell_w = cw;
            l.cell_h = ch;
        }
        if zoomed {
            self.with_session(|s| {
                s.term
                    .lock_ok()
                    .set_cell_px(cw.round() as u16, ch.round() as u16)
            });
        }
        let (slot, slot2) = (self.slot.clone(), self.slot.clone());
        let (layout, layout2) = (self.layout.clone(), self.layout.clone());
        let (cache, cache2) = (self.cache.clone(), self.cache.clone());
        let link_paint = self.link_paint.clone();
        let drag_buf = self.drag_buf.clone();
        let search_snap = self.search.snap(self.bar.borrow().known(), self.copy_mode);
        let hovering = self.link_hover.is_some();
        #[cfg(feature = "test-hooks")]
        let probe = self.probe.clone();
        #[cfg(feature = "test-hooks")]
        let tput = self.tput.clone();
        let status = self.status.lock_ok().clone();
        let preedit = self.preedit.clone();
        let focused = self.focused;
        let font = self.font.clone();
        let focus_in = self.focus.clone();
        let ent = cx.entity();
        // Story 72: panel pintado con salida sin consultar ⇒ una consulta diferida (los ocultos quedan `stale`).
        self.arm_bar_output(cx);
        let bar_src = self.bar_source();
        if bar_src.is_none() {
            self.bar_on.set(false);
        }
        let (bar_on, bar_w) = (self.bar_on.clone(), cx.theme().widths.scrollbar_hover);
        let term = div()
            .id("term")
            .relative()
            .size_full()
            .bg(rgb_h(def_bg()))
            .track_focus(&self.focus)
            // Story 82 (S197): mano mientras hay un enlace validado bajo el puntero con Ctrl.
            .when(hovering, |d| d.cursor_pointer())
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _w, cx| this.on_key(ev, cx)))
            // Story 61 (FR-47): soltar filas del árbol o archivos del Explorador inserta sus rutas (sin Intro).
            .on_drop(cx.listener(|this, d: &crate::tree_view::DragRow, w, cx| {
                this.drop_rows(d, w, cx);
                cx.stop_propagation();
            }))
            .on_drop(cx.listener(|this, d: &ExternalPaths, w, cx| {
                this.drop_external(d, w, cx);
                cx.stop_propagation();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, w, cx| {
                    this.focus.focus(w, cx);
                    if this.search.on {
                        this.search.on = false;
                        cx.notify();
                    }
                    if this.gate(MouseEv::Down, cx) {
                        return;
                    }
                    // Story 82 (S195, R48): Ctrl+clic nunca llega a la aplicación (ni down, ni up, ni movimiento).
                    let (consume, _) = link_gate(
                        this.link_down.is_some(),
                        LinkEv::Down {
                            ctrl: link_mod(&ev.modifiers),
                        },
                    );
                    if consume {
                        this.on_link_down(ev.position, cx);
                        return;
                    }
                    if !this.mouse_report(
                        0,
                        Some(MouseButton::Left),
                        ev.position,
                        &ev.modifiers,
                        false,
                    ) {
                        this.start_selection(ev.position, ev.click_count, cx);
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &MouseDownEvent, w, cx| {
                    // Story 60 (FR-41 b): el clic derecho abre el menú propio (Copiar/Pegar). Con Mayús se entrega a la aplicación
                    // (convención de xterm). tmux ya no muestra su menú (agm.conf, story 52).
                    if ev.modifiers.shift
                        && this.mouse_report(
                            0,
                            Some(MouseButton::Right),
                            ev.position,
                            &ev.modifiers,
                            false,
                        )
                    {
                        return;
                    }
                    this.focus.focus(w, cx);
                    this.open_menu(ev.position, cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseUpEvent, _w, cx| {
                    // Story 82: la decisión sale de la pulsación consumida, no del Ctrl actual (nunca queda un «up» huérfano).
                    let (consume, _) = link_gate(this.link_down.is_some(), LinkEv::Up);
                    if consume {
                        let down = this.link_down.take().flatten();
                        this.gate(MouseEv::Up, cx);
                        this.on_link_up(down, ev.position, cx);
                        return;
                    }
                    if this.gate(MouseEv::Up, cx) {
                        if this.selecting {
                            this.clear_selection();
                            cx.notify();
                        }
                        return;
                    }
                    if this.selecting {
                        this.finish_selection(cx);
                    } else {
                        this.mouse_report(
                            1,
                            Some(MouseButton::Left),
                            ev.position,
                            &ev.modifiers,
                            false,
                        );
                    }
                    this.arm_mode_probe(cx);
                }),
            )
            // Story 52: el clic derecho enviaba el «down» sin su «up»; con el menú de tmux desvinculado (agm.conf) el par queda completo.
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|this, ev: &MouseUpEvent, _w, _cx| {
                    if ev.modifiers.shift {
                        this.mouse_report(
                            1,
                            Some(MouseButton::Right),
                            ev.position,
                            &ev.modifiers,
                            false,
                        );
                    }
                }),
            )
            // Story 72 (S154 (c)): al entrar el ratón en un panel con datos viejos, una consulta.
            .on_hover(cx.listener(|this, h: &bool, _w, cx| {
                if *h {
                    this.bar_query(cx);
                } else {
                    // Story 82: el puntero salió del terminal; el subrayado se retira.
                    this.last_pos = None;
                    this.clear_hover(cx);
                }
            }))
            // Story 82 (S190): `on_modifiers_changed` solo llega con foco (R55); sin él el subrayado aparece al primer movimiento.
            .on_modifiers_changed(cx.listener(|this, ev: &ModifiersChangedEvent, _w, cx| {
                this.link_mod = link_mod(&ev.modifiers);
                this.hover_cell = None;
                if this.link_mod {
                    this.refresh_hover(true, cx);
                } else {
                    this.clear_hover(cx);
                }
            }))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _w, cx| {
                this.last_pos = Some(ev.position);
                let ctrl = link_mod(&ev.modifiers);
                this.link_mod = ctrl;
                if this.gate(
                    MouseEv::Move {
                        pressed: ev.pressed_button == Some(MouseButton::Left),
                    },
                    cx,
                ) {
                    return;
                }
                if this.selecting {
                    if ev.pressed_button == Some(MouseButton::Left) {
                        this.update_selection(ev.position, cx);
                    } else {
                        this.finish_selection(cx); // se soltó fuera de la ventana
                    }
                } else {
                    let pressed = ev.pressed_button == Some(MouseButton::Left);
                    let (consume, _) =
                        link_gate(this.link_down.is_some(), LinkEv::Move { ctrl, pressed });
                    if consume {
                        // Ctrl sin botón: solo hover, sin informe de movimiento (S195).
                        if ctrl && !pressed {
                            this.refresh_hover(true, cx);
                        }
                        return;
                    }
                    if this.link_hover.is_some() {
                        this.clear_hover(cx);
                    }
                    this.mouse_report(2, ev.pressed_button, ev.position, &ev.modifiers, false);
                }
            }))
            .on_scroll(cx.listener(move |this, ev: &ScrollEvent, _w, cx| {
                let d = ev.delta.pixel_delta(px(ch));
                let lines = (f32::from(d.y) / ch).round() as i32;
                let lines = if lines == 0 && f32::from(d.y).abs() > 0.5 {
                    f32::from(d.y).signum() as i32
                } else {
                    lines
                };
                this.scroll_wheel(lines, ev.position, &ev.modifiers);
                if lines != 0 {
                    if this.selecting && this.tmux.is_none() {
                        this.update_selection(ev.position, cx);
                    }
                    this.arm_mode_probe(cx);
                }
                cx.notify();
            }))
            .child(
                canvas(
                    move |b, _w, _c| {
                        let cols = (((f32::from(b.size.width) - 2. * pad()) / cw).floor() as i32)
                            .clamp(1, 32767) as u16;
                        let rows = (((f32::from(b.size.height) - 2. * pad()) / ch).floor() as i32)
                            .clamp(1, 32767) as u16;
                        let changed = {
                            let mut l = layout.lock_ok();
                            l.origin = b.origin;
                            let c = (l.cols, l.rows) != (cols, rows);
                            l.cols = cols;
                            l.rows = rows;
                            c
                        };
                        if changed {
                            if let Some(s) = slot.lock_ok().as_ref() {
                                s.send(Command::Resize { cols, rows });
                            }
                            cache.lock_ok().force_full = true;
                        }
                        b
                    },
                    move |b, _s, w, c| {
                        // Soltar el botón fuera de este terminal (o con el puntero de vuelta y el botón libre).
                        let (e1, e2) = (ent.clone(), ent.clone());
                        w.on_mouse_event(move |ev: &MouseUpEvent, phase, _w, cx| {
                            if phase != DispatchPhase::Capture || ev.button != MouseButton::Left {
                                return;
                            }
                            // Story 72: la franja de la barra tapa al terminal; soltar ahí también cierra la pulsación.
                            let on_bar = bar_on.get()
                                && b.contains(&ev.position)
                                && ev.position.x >= b.right() - px(bar_w);
                            e1.update(cx, |t, cx| {
                                if !b.contains(&ev.position) || on_bar {
                                    t.release_outside(ev.position, &ev.modifiers, on_bar, cx);
                                }
                                t.bar_release_safety(cx);
                            });
                        });
                        w.on_mouse_event(move |ev: &MouseMoveEvent, phase, _w, cx| {
                            if phase == DispatchPhase::Capture
                                && ev.pressed_button != Some(MouseButton::Left)
                            {
                                e2.update(cx, |t, cx| {
                                    t.release_outside(ev.position, &ev.modifiers, false, cx)
                                });
                            }
                        });
                        paint(
                            &slot2,
                            &layout2,
                            &cache2,
                            &link_paint,
                            &drag_buf,
                            search_snap.as_ref(),
                            #[cfg(feature = "test-hooks")]
                            &probe,
                            #[cfg(feature = "test-hooks")]
                            &tput,
                            &status,
                            &preedit,
                            focused,
                            b,
                            &font,
                            cw,
                            ch,
                            w,
                            c,
                        );
                        w.handle_input(&focus_in, ElementInputHandler::new(b, ent.clone()), c);
                    },
                )
                .size_full(),
            )
            // Story 61: resalte mientras se arrastra algo soltable sobre el panel (no recibe ratón: el arrastre lo decide el cursor).
            .child({
                let t = cx.theme();
                let hl = move |s: StyleRefinement, accent: Hsla, fill: Hsla| {
                    s.bg(fill).border(px(t.borders.marker)).border_color(accent)
                };
                let (accent, fill) = (
                    th::color(t.accent.base),
                    th::color(t.selection).opacity(0.35),
                );
                div()
                    .id("term-drop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .drag_over::<crate::tree_view::DragRow>(move |s, _d, _w, _cx| {
                        hl(s, accent, fill)
                    })
                    .drag_over::<ExternalPaths>(move |s, _d, _w, _cx| hl(s, accent, fill))
            })
            // Story 72 (FR-54): barra del scrollback (tmux o rejilla local), último hijo y superpuesta al borde derecho.
            .when_some(bar_src, |d, src| {
                d.child(scrollbar(&self.bar_state, src, Axis::Vertical))
            });
        // Story 24 (QA D3/D5): sin sesión, la última salida se conserva (atenuada y con scroll) y debajo va la banda de acción.
        let Some(why) = self.ended.clone() else {
            let search = self.render_search_band(window, cx);
            let (menu, note) = (self.render_menu(cx), self.render_paste_note(cx));
            if !self.copy_mode {
                if menu.is_none() && note.is_none() && search.is_none() {
                    return term.into_any_element();
                }
                return div()
                    .relative()
                    .size_full()
                    .child(term)
                    .children(search)
                    .children(note)
                    .children(menu)
                    .into_any_element();
            }
            // Story 52 (S95): tmux tiene el panel en modo copia: las letras no llegan al shell. Banda al pie con la salida.
            let t = cx.theme();
            let c = th::color;
            let run = self.recover_action.clone();
            let band = th::text(div(), t.text.xs)
                .id("modo-copia")
                .absolute()
                .bottom_0()
                .left_0()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(t.space.s3))
                .px(px(t.space.s3))
                .py(px(t.space.s1))
                .bg(c(t.bg.raised))
                .border_t(px(t.borders.hairline))
                .border_color(c(t.border.default))
                .text_color(c(t.fg.primary))
                .child(format!(
                    "Modo copia · Esc para salir · {}",
                    agm_core::shortcuts::effective(agm_core::shortcuts::RECOVER)
                ))
                .when_some(run, |d, run| {
                    d.child(
                        th::text(th::control_button("modo-copia-recuperar", t), t.text.xs)
                            .px(px(t.space.s2))
                            .child("Recuperar")
                            .on_mouse_down(MouseButton::Left, move |_e, w, app| {
                                run(w, app);
                                app.stop_propagation();
                            }),
                    )
                });
            return div()
                .relative()
                .size_full()
                .child(term)
                .children(search)
                .child(band)
                .children(note)
                .children(menu)
                .into_any_element();
        };
        let id = format!("sin-sesion-{}", cx.entity_id().as_u64());
        let search = self.render_search_band(window, cx);
        let note = self.render_paste_note(cx);
        let t = cx.theme();
        let band = crate::empty_state::ended_band(&why, &id, self.actions.clone(), window, cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(term)
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .bg(th::alpha(t.empty.dim)),
                    )
                    .children(search)
                    .children(note),
            )
            .child(band)
            .into_any_element()
    }
}

/// Da forma a un tramo (una vez por fila sucia; las limpias lo reutilizan desde `RowCache`).
pub(super) fn shape_run(
    ts: &std::rc::Rc<WindowTextSystem>,
    font_base: &Font,
    fsize: Pixels,
    cw: f32,
    r: &super::rows::Run,
) -> ShapedLine {
    let mut f = font_base.clone();
    if r.bold {
        f.weight = FontWeight::BOLD;
    }
    if r.italic {
        f.style = FontStyle::Italic;
    }
    let run = TextRun {
        len: r.text.len(),
        font: f,
        color: r.fg,
        background_color: None,
        underline: r.ul.then(|| UnderlineStyle {
            thickness: hairline(),
            color: Some(r.fg),
            wavy: false,
        }),
        strikethrough: r.strike.then(|| StrikethroughStyle {
            thickness: hairline(),
            color: Some(r.fg),
        }),
    };
    let fw = if r.wide { px(cw * 2.) } else { px(cw) };
    ts.shape_line(r.text.clone().into(), fsize, &[run], Some(fw))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint(
    slot: &Mutex<Option<TermSession>>,
    layout: &Mutex<Layout>,
    cache: &Mutex<RowCache>,
    links: &Mutex<LinkPaint>,
    drag_buf: &Mutex<DragScrollBuf>,
    search_snap: Option<&SearchPaintSnap>,
    #[cfg(feature = "test-hooks")] probe: &Arc<Mutex<Probe>>,
    #[cfg(feature = "test-hooks")] tput: &Mutex<Tput>,
    status: &str,
    preedit: &str,
    focused: bool,
    bounds: Bounds<Pixels>,
    font_base: &Font,
    cw: f32,
    ch: f32,
    window: &mut Window,
    cx: &mut App,
) {
    #[cfg(feature = "test-hooks")]
    let mut _tput_guard = TputGuard { tput, t0: None };
    #[cfg(feature = "test-hooks")]
    {
        let mut t = tput.lock_ok();
        if t.active {
            t.frames.push(Instant::now());
            _tput_guard.t0 = Some(Instant::now());
        }
    }
    let origin = bounds.origin + point(px(pad()), px(pad()));
    let fsize = px(font_size());
    let guard = slot.lock_ok();
    let Some(sess) = guard.as_ref() else {
        window.paint_quad(fill(bounds, rgb_h(def_bg())));
        if !status.is_empty() {
            let run = TextRun {
                len: status.len(),
                font: font_base.clone(),
                color: rgb_h(rgb3(agm_theme::active().fg.muted)),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line =
                window
                    .text_system()
                    .shape_line(status.to_string().into(), fsize, &[run], None);
            let _ = line.paint(origin, px(ch), TextAlign::Left, None, window, cx);
        }
        return;
    };

    // --- snapshot bajo el lock: solo las filas sucias se reconstruyen
    let mut cursor = None;
    let (cur_row, cur_col);
    let (canvas_bg, canvas_fg);
    #[cfg(feature = "test-hooks")]
    let mut echo_seen = false;
    {
        let mut ts = sess.term.lock_ok();
        ts.poll_sync();
        let term = &mut ts.term;
        super::input::sync_drag_buf_with_term(drag_buf, term);
        let nrows = term.screen_lines();
        let ncols = term.columns();
        let off = term.grid().display_offset() as i32;
        let mut c = cache.lock_ok();
        let sel = term.selection.as_ref().and_then(|s| s.to_range(term));
        // QA 89 D1: un cambio de la clave de forma (tema, familia, fuente, DPI) reconstruye también los tramos: llevan los
        // colores ya resueltos, no basta con descartar las líneas formadas.
        let key = ShapeKey::new(
            f32::from(fsize),
            cw,
            window.scale_factor(),
            crate::fonts::terminal_family(),
        );
        let focused_selection = sel.is_some() && focused;
        let full = c.force_full
            || c.offset != off
            || c.rows.len() != nrows
            || c.sel != sel
            || c.focused_selection != focused_selection
            || key_invalidates(&c, key);
        c.sel = sel;
        c.focused_selection = focused_selection;
        let mut dirty: Vec<usize> = Vec::new();
        match term.damage() {
            TermDamage::Full => dirty.extend(0..nrows),
            TermDamage::Partial(it) => {
                if !full {
                    dirty.extend(it.map(|d| d.line).filter(|l| *l < nrows));
                }
            }
        }
        if full {
            c.rows.clear();
            c.rows.resize_with(nrows, RowData::default);
            dirty = (0..nrows).collect();
        }
        let new_hl = match search_snap {
            Some(sp) => compute_visible_highlights(
                &sp.matches,
                sp.cur,
                sp.history,
                sp.pos,
                nrows,
                ncols,
                |r| row_text(term, r, off, ncols),
            ),
            None => Vec::new(),
        };
        if c.search_hl != new_hl {
            if !full {
                dirty.extend(
                    c.search_hl
                        .iter()
                        .chain(new_hl.iter())
                        .map(|h| h.row)
                        .filter(|r| *r < nrows),
                );
            }
            c.search_hl = new_hl;
        }
        if !full {
            dirty.sort_unstable();
            dirty.dedup();
        }
        // Story 82 (S190): si el bucle de filas sucias toca una fila subrayada, el subrayado se descarta (la rejilla cambió);
        // el siguiente evento de ratón vuelve a detectar.
        {
            let mut lp = links.lock_ok();
            if !lp.spans.is_empty() && dirty.iter().any(|r| lp.spans.iter().any(|sp| sp.0 == *r)) {
                lp.spans.clear();
                lp.stale = true;
            }
        }
        term.reset_damage();
        c.force_full = false;
        c.offset = off;
        c.rebuilt_last = dirty.len();
        let mut colors = PaintColors::new(agm_theme::active(), term.colors(), focused);
        canvas_bg = colors.background();
        canvas_fg = colors.default_ink();
        let cache_ref = &mut *c;
        for r in dirty {
            let row = build_row(term, r, off, ncols, sel, &cache_ref.search_hl, &mut colors);
            cache_ref.rows[r] = row;
        }
        drop(c);
        let cp = term.grid().cursor.point;
        cur_row = (cp.line.0 + off).max(0) as usize;
        cur_col = cp.column.0;
        let show = term.mode().contains(TermMode::SHOW_CURSOR) && off == 0;
        let shape = term.cursor_style().shape;
        if show && shape != CursorShape::Hidden && cur_row < nrows && cur_col < ncols {
            let cell = &term.grid()[Line(cp.line.0)][Column(cur_col)];
            let highlight = if sel.is_some_and(|selection| selection.contains(cp)) {
                Highlight::Selection
            } else {
                Highlight::None
            };
            let (_, background) = colors.cell(cell, highlight);
            let (color, ink) = colors.cursor_colors(background);
            cursor = Some((cur_row, cur_col, shape, cell.c, color, ink));
        }
        #[cfg(feature = "test-hooks")]
        let pr = probe.lock_ok();
        #[cfg(feature = "test-hooks")]
        if pr.armed && pr.t2.is_none() {
            echo_seen = echo_in_grid(term, pr.ch, nrows, ncols);
        }
    }

    let mut c = cache.lock_ok();
    // fondos
    window.paint_quad(fill(bounds, rgb_h(canvas_bg)));
    for (row, rd) in c.rows.iter().enumerate() {
        for (c0, c1, color) in &rd.bgs {
            let b = Bounds::new(
                point(
                    origin.x + px(*c0 as f32 * cw),
                    origin.y + px(row as f32 * ch),
                ),
                size(px((*c1 - *c0) as f32 * cw), px(ch)),
            );
            window.paint_quad(fill(b, *color));
        }
    }
    // texto: solo se forman las filas sin línea (FR-73 P3); las limpias reutilizan la de la caché
    let key = ShapeKey::new(
        f32::from(fsize),
        cw,
        window.scale_factor(),
        crate::fonts::terminal_family(),
    );
    let plan = plan_shape(&mut c, key);
    if !plan.is_empty() {
        let ts = window.text_system().clone();
        shape_rows(&mut c, &plan, |r| shape_run(&ts, font_base, fsize, cw, r));
    }
    for (row, rd) in c.rows.iter().enumerate() {
        for sr in rd.lines.iter().flatten() {
            let p = point(
                origin.x + px(sr.col as f32 * cw),
                origin.y + px(row as f32 * ch),
            );
            let _ = sr.line.paint(p, px(ch), TextAlign::Left, None, window, cx);
        }
    }
    drop(c);
    // Story 82 (S197): subrayado hairline del enlace bajo el puntero, con el acento del tema.
    {
        let lp = links.lock_ok();
        if !lp.spans.is_empty() {
            let accent = th::color(agm_theme::active().accent.base);
            for (row, c0, c1) in &lp.spans {
                let y = origin.y + px((*row as f32 + 1.) * ch) - hairline();
                window.paint_quad(fill(
                    Bounds::new(
                        point(origin.x + px(*c0 as f32 * cw), y),
                        size(px((*c1 - *c0) as f32 * cw), hairline()),
                    ),
                    accent,
                ));
            }
        }
    }
    // cursor
    if let Some((row, col, shape, cell_c, cursor_color, cursor_ink)) = cursor {
        let b = Bounds::new(
            point(
                origin.x + px(col as f32 * cw),
                origin.y + px(row as f32 * ch),
            ),
            size(px(cw), px(ch)),
        );
        let cc = rgb_h(cursor_color);
        if !focused {
            window.paint_quad(outline(b, cc, BorderStyle::Solid));
        } else {
            match shape {
                CursorShape::Underline => window.paint_quad(fill(
                    Bounds::new(
                        point(b.origin.x, b.origin.y + px(ch - marker())),
                        size(px(cw), px(marker())),
                    ),
                    cc,
                )),
                CursorShape::Beam => {
                    window.paint_quad(fill(Bounds::new(b.origin, size(px(marker()), px(ch))), cc))
                }
                CursorShape::HollowBlock => window.paint_quad(outline(b, cc, BorderStyle::Solid)),
                _ => {
                    window.paint_quad(fill(b, cc));
                    if cell_c != ' ' && cell_c != '\0' {
                        let s = cell_c.to_string();
                        let run = TextRun {
                            len: s.len(),
                            font: font_base.clone(),
                            color: rgb_h(cursor_ink),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let line =
                            window
                                .text_system()
                                .shape_line(s.into(), fsize, &[run], Some(px(cw)));
                        let _ = line.paint(b.origin, px(ch), TextAlign::Left, None, window, cx);
                    }
                }
            }
        }
    }
    // composición IME: texto marcado subrayado en la celda del cursor
    if !preedit.is_empty() {
        let fg = rgb_h(canvas_fg);
        let n = preedit.chars().count();
        let p = point(
            origin.x + px(cur_col as f32 * cw),
            origin.y + px(cur_row as f32 * ch),
        );
        window.paint_quad(fill(
            Bounds::new(p, size(px(n as f32 * cw), px(ch))),
            rgb_h(canvas_bg),
        ));
        let run = TextRun {
            len: preedit.len(),
            font: font_base.clone(),
            color: fg,
            background_color: None,
            underline: Some(UnderlineStyle {
                thickness: hairline(),
                color: Some(fg),
                wavy: false,
            }),
            strikethrough: None,
        };
        let line = window
            .text_system()
            .shape_line(preedit.to_string().into(), fsize, &[run], None);
        let _ = line.paint(p, px(ch), TextAlign::Left, None, window, cx);
    }
    if !status.is_empty() {
        // p. ej. "[proceso terminado con código N]" en la última fila
        let rows = layout.lock_ok().rows as f32;
        let run = TextRun {
            len: status.len(),
            font: font_base.clone(),
            color: rgb_h(rgb3(agm_theme::active().status.error.fg)),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window
            .text_system()
            .shape_line(status.to_string().into(), fsize, &[run], None);
        let _ = line.paint(
            point(origin.x, origin.y + px((rows - 1.).max(0.) * ch)),
            px(ch),
            TextAlign::Left,
            None,
            window,
            cx,
        );
    }

    // --- sonda de latencia: el eco ya está en este frame
    #[cfg(feature = "test-hooks")]
    if echo_seen {
        let mut pr = probe.lock_ok();
        if pr.armed && pr.t2.is_none() {
            pr.t1 = sess.last_output_at();
            pr.t2 = Some(Instant::now());
            drop(pr);
            let p2 = probe.clone();
            // los callbacks de on_next_frame corren al inicio del siguiente tick: aproximación a Present
            window.on_next_frame(move |_, _| {
                let mut p = p2.lock_ok();
                if p.armed && p.t2p.is_none() {
                    p.t2p = Some(Instant::now());
                }
            });
        }
    }
}
