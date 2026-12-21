//! Manual de usuario embebido (story 67, FR-49; story 109, FR-92/FR-93). El texto vive en `docs/manual-usuario.md` y se
//! incrusta en el binario (sin red ni archivos externos). Desde la story 109 se muestra RENDERIZADO con `MdView` (la
//! vista de Markdown de la 102) en lugar de texto plano, con:
//!
//! - **Índice lateral** (`##` y `###` de `Doc::headings()`): clic salta al encabezado (los enlaces internos `#ancla` del
//!   manual saltan con los mismos slugs, con acentos, estilo GitHub) y la sección en curso se resalta mientras se
//!   desplaza; el índice sigue a la sección actual. Con la ventana estrecha el índice se oculta.
//! - **Búsqueda** (`Ctrl+F`, o clic en el campo): sin distinguir mayúsculas ni acentos, marca TODAS las coincidencias
//!   visibles y la actual con el acento; `Enter`/`F3` siguiente, `Mayús+Enter`/`Mayús+F3` anterior, `Esc` limpia. Se
//!   busca sobre el `Doc` (no instancia bloques), así que el coste no depende del tamaño del manual.
//! - **Teclado**: sin el campo enfocado, flechas/RePág/AvPág/Inicio/Fin/Espacio desplazan (los atiende `MdView`) y `Esc`
//!   cierra el manual.
//!
//! **Zoom (story 123, FR-84)**: el manual sigue `zoom::size()` (8–32): `MdView` y esta vista leen un tema escalado
//! (`md_view::scale`, cacheado por generación de tema y zoom; sin fugas), de modo que texto, código, tablas, índice y barra de
//! búsqueda crecen a la vez y la sección visible se conserva al cambiar el zoom.
//!
//! Aquí también están los tests de sincronía con el registro único de atajos (`agm_core::shortcuts`) y de los
//! encabezados esperados.
use crate::action_icon::{button, button_if, Icon};
use crate::md_view::{MdContext, MdView};
use crate::scrollbar::{self, ScrollbarState};
use crate::theme::{self as th};
use crate::tree_view::name_input::LineEdit;
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

/// Título de la vista (cabecera y pestaña).
pub const TITLE: &str = "Manual de usuario";
/// Texto del manual, incrustado en tiempo de compilación.
pub const TEXT: &str = include_str!("../../../docs/manual-usuario.md");

/// Lo que la vista pide al área principal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManualEvent {
    /// `Esc` (sin el campo de búsqueda enfocado): cerrar el manual.
    Close,
}

/// Entrada del índice: encabezado `##`/`###` y el elemento de la lista de `MdView` que lo contiene.
struct TocEntry {
    level: u8,
    id: String,
    text: String,
    item: Option<usize>,
}

/// Sección en curso: el último encabezado del índice cuyo elemento ya está en lo alto de la vista o por encima.
fn active_entry(
    items: impl DoubleEndedIterator<Item = Option<usize>> + ExactSizeIterator,
    top: usize,
) -> Option<usize> {
    items
        .enumerate()
        .rev()
        .find_map(|(i, it)| it.filter(|&it| it <= top).map(|_| i))
}

pub struct ManualView {
    md: Entity<MdView>,
    toc: Vec<TocEntry>,
    search_focus: FocusHandle,
    ed: LineEdit,
    /// Texto en composición (tecla muerta pendiente / IME): se pinta subrayado y aún no forma parte de la consulta.
    preedit: String,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    toc_scroll: ScrollHandle,
    toc_bar: ScrollbarState,
    last_active: Option<usize>,
    /// Zoom del último pintado: al cambiar, el índice vuelve a centrar la sección activa (su desplazamiento era en px).
    last_zoom: u32,
    /// Foco del índice (parada de Tab entre búsqueda, índice y contenido) y entrada marcada por el teclado.
    toc_focus: FocusHandle,
    toc_sel: usize,
    /// ¿Se pintó el índice en el último fotograma? (en ventana estrecha no es parada de Tab).
    toc_shown: Cell<bool>,
}

impl EventEmitter<ManualEvent> for ManualView {}

impl ManualView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        // Sin `base_dir`: los enlaces a archivos no se resuelven (el manual solo enlaza a sus propias secciones).
        let md = cx.new(|cx| MdView::new(Arc::from(TEXT), MdContext::new(|_, _| {}), cx));
        let toc = {
            let v = md.read(cx);
            v.headings()
                .into_iter()
                .filter(|h| (2..=3).contains(&h.level))
                .map(|h| TocEntry {
                    level: h.level,
                    id: h.id.to_string(),
                    text: h.text,
                    item: v.anchor_item(h.id),
                })
                .collect()
        };
        ManualView {
            md,
            toc,
            search_focus: cx.focus_handle(),
            ed: LineEdit::default(),
            preedit: String::new(),
            bounds: Rc::new(Cell::new(Bounds::default())),
            toc_scroll: ScrollHandle::new(),
            toc_bar: ScrollbarState::new(cx),
            last_active: None,
            last_zoom: crate::zoom::size(),
            toc_focus: cx.focus_handle(),
            toc_sel: 0,
            toc_shown: Cell::new(true),
        }
    }

    /// Foco del documento (donde se enfoca al abrir; lo usan el repintado y el guion de pruebas).
    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.md.read(cx).focus_handle()
    }

    /// Mantiene el foco dentro de la vista (documento o campo de búsqueda); si estaba fuera, lo lleva al documento.
    pub fn ensure_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        let doc = self.focus_handle(cx);
        if !doc.is_focused(window)
            && !self.search_focus.is_focused(window)
            && !self.toc_focus.is_focused(window)
        {
            window.focus(&doc, cx);
        }
    }

    fn focus_doc(&self, window: &mut Window, cx: &mut Context<Self>) {
        let doc = self.focus_handle(cx);
        window.focus(&doc, cx);
    }

    fn query_changed(&mut self, cx: &mut Context<Self>) {
        let q = self.ed.text.clone();
        self.md.update(cx, |m, cx| {
            m.set_search(&q, cx);
        });
        cx.notify();
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.md.update(cx, |m, cx| {
            m.search_step(forward, cx);
        });
        cx.notify();
    }

    fn clear_query(&mut self, cx: &mut Context<Self>) {
        self.ed = LineEdit::default();
        self.preedit.clear();
        self.md.update(cx, |m, cx| {
            m.clear_search(cx);
        });
        cx.notify();
    }

    fn jump(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.md.update(cx, |m, cx| {
            m.scroll_to_heading(id, cx);
        });
        self.focus_doc(window, cx);
        cx.notify();
    }

    /// Teclado de la vista. Las teclas de TEXTO del campo no se consumen (llegan por WM_CHAR/IME a `EntityInputHandler`).
    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        let (ctrl, shift) = (
            ks.modifiers.control && !ks.modifiers.alt,
            ks.modifiers.shift,
        );
        let in_field = self.search_focus.is_focused(window);
        if ks.key == "tab" && !ctrl && !ks.modifiers.alt {
            self.cycle_focus(shift, window, cx);
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if self.toc_focus.is_focused(window) && self.toc_key(ks.key.as_str(), window, cx) {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        match (ks.key.as_str(), ctrl) {
            ("f", true) => {
                self.ed.select_all();
                let f = self.search_focus.clone();
                window.focus(&f, cx);
            }
            ("f3", false) => self.step(!shift, cx),
            ("escape", false) if !in_field => cx.emit(ManualEvent::Close),
            _ if in_field => {
                if !self.field_key(ks.key.as_str(), ctrl, shift, window, cx) {
                    return;
                }
            }
            _ => return,
        }
        if in_field && crate::keys::is_text_key(ks) {
            return;
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Tab / Mayús+Tab: búsqueda → índice (si se ve) → contenido, en círculo.
    fn cycle_focus(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mut stops = vec![self.search_focus.clone()];
        if self.toc_shown.get() && !self.toc.is_empty() {
            stops.push(self.toc_focus.clone());
        }
        stops.push(self.focus_handle(cx));
        let n = stops.len();
        let cur = stops
            .iter()
            .position(|f| f.is_focused(window))
            .unwrap_or(n - 1);
        let next = if back {
            (cur + n - 1) % n
        } else {
            (cur + 1) % n
        };
        if stops[next] == self.toc_focus {
            self.toc_sel = self.last_active.unwrap_or(self.toc_sel);
        }
        window.focus(&stops[next], cx);
    }

    /// Teclas del índice con foco: flechas/Inicio/Fin mueven la marca, Intro salta a la sección. `false` = no es suya.
    fn toc_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let last = self.toc.len().saturating_sub(1);
        match key {
            "down" => self.toc_sel = (self.toc_sel + 1).min(last),
            "up" => self.toc_sel = self.toc_sel.saturating_sub(1),
            "home" => self.toc_sel = 0,
            "end" => self.toc_sel = last,
            "enter" | "space" => {
                if let Some(id) = self.toc.get(self.toc_sel).map(|e| e.id.clone()) {
                    self.jump(&id, window, cx);
                }
                return true;
            }
            _ => return false,
        }
        self.toc_scroll.scroll_to_item(self.toc_sel + 1);
        true
    }

    /// Teclas de edición del campo. `false` = no es una tecla suya.
    fn field_key(
        &mut self,
        key: &str,
        ctrl: bool,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match (key, ctrl) {
            ("enter", _) => {
                self.step(!shift, cx);
                return true;
            }
            ("escape", _) => {
                self.clear_query(cx);
                self.focus_doc(window, cx);
                return true;
            }
            ("left", _) => self.ed.left(shift),
            ("right", _) => self.ed.right(shift),
            ("home", _) => self.ed.home(shift),
            ("end", _) => self.ed.end(shift),
            ("backspace", _) if self.preedit.is_empty() => self.ed.backspace(),
            ("delete", _) if self.preedit.is_empty() => self.ed.delete(),
            ("a", true) => self.ed.select_all(),
            ("c", true) => {
                if !self.ed.selected().is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        self.ed.selected().to_string(),
                    ));
                }
                return true;
            }
            ("x", true) => {
                if !self.ed.selected().is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        self.ed.selected().to_string(),
                    ));
                    self.ed.insert("");
                }
            }
            ("v", true) => {
                if let Some(t) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    self.ed.insert(t.lines().next().unwrap_or(""));
                }
            }
            _ => return false,
        }
        self.query_changed(cx);
        true
    }

    /// Ganchos de pruebas (arnés de QA): buscar, siguiente, ir a la entrada `n` del índice y volcar el estado.
    #[cfg(feature = "test-hooks")]
    pub fn test_search(&mut self, q: &str, cx: &mut Context<Self>) {
        self.ed = LineEdit::new(q, q.len()..q.len());
        self.query_changed(cx);
    }

    #[cfg(feature = "test-hooks")]
    pub fn test_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.step(forward, cx);
    }

    #[cfg(feature = "test-hooks")]
    pub fn test_toc(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.toc.get(n).map(|e| e.id.clone()) {
            self.jump(&id, window, cx);
        }
    }

    #[cfg(feature = "test-hooks")]
    pub fn test_state(&self, window: &Window, cx: &App) -> String {
        let foco = if self.search_focus.is_focused(window) {
            "busqueda"
        } else if self.toc_focus.is_focused(window) {
            "indice"
        } else if self.focus_handle(cx).is_focused(window) {
            "contenido"
        } else {
            "otro"
        };
        let v = self.md.read(cx);
        let a = active_entry(self.toc.iter().map(|e| e.item), v.top_item());
        format!(
            "indice={} activa={:?} busqueda={:?} tope={} foco={foco} marca={} zoom={}",
            self.toc.len(),
            a.map(|i| self.toc[i].id.as_str()),
            v.search_status(),
            v.top_item(),
            self.toc_sel,
            crate::zoom::size()
        )
    }

    fn toc_panel(
        &mut self,
        window: &Window,
        active: Option<usize>,
        t: &agm_theme::Theme,
        toc_w: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let c = th::color;
        let toc_focused = self.toc_focus.is_focused(window);
        let toc_sel = self.toc_sel;
        let mut list = div()
            .id("manual-indice")
            .track_focus(&self.toc_focus)
            .size_full()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.toc_scroll)
            .py(px(t.space.s3))
            .child(
                th::text(div(), t.text.xs)
                    .px(px(t.space.s4))
                    .pb(px(t.space.s2))
                    .text_color(c(t.fg.muted))
                    .child("CONTENIDO"),
            );
        for (i, e) in self.toc.iter().enumerate() {
            let on = active == Some(i);
            let id = e.id.clone();
            let (hover_bg, hover_fg) = (c(t.bg.raised), c(t.fg.primary));
            let sub = e.level >= 3;
            let row = th::text(
                div()
                    .id(ElementId::NamedInteger("manual-toc".into(), i as u64))
                    .flex_none()
                    // Margen para que el anillo de foco (sombra) no lo recorte el contenedor con desplazamiento.
                    .mx(px(t.borders.marker * 2.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .min_h(px(t.heights.hit_min))
                    .pl(px(if sub { t.space.s6 } else { t.space.s4 }))
                    .pr(px(t.space.s3))
                    .border_l(px(t.borders.marker))
                    .border_color(if on {
                        c(t.accent.base)
                    } else {
                        c(t.bg.surface)
                    })
                    .cursor_pointer(),
                if sub { t.text.sm } else { t.text.base },
            )
            .when(on, |d| d.bg(c(t.bg.raised)))
            .when(toc_focused && toc_sel == i, |d| {
                // Fondo opaco: la sombra del anillo se pinta bajo el elemento y, sin él, rellenaría todo el interior.
                d.bg(c(t.bg.raised))
                    .shadow(vec![th::ring(c(t.focus), t.borders.marker)])
            })
            .text_color(if on {
                c(t.accent.text)
            } else if sub {
                c(t.fg.secondary)
            } else {
                c(t.fg.primary)
            })
            .when(!on, |d| {
                d.hover(move |s| s.bg(hover_bg).text_color(hover_fg))
            })
            .on_click(
                cx.listener(move |this, _e: &ClickEvent, window, cx| this.jump(&id, window, cx)),
            )
            .child(div().truncate().child(e.text.clone()));
            list = list.child(row);
        }
        div()
            .relative()
            .flex_none()
            .w(px(toc_w))
            .h_full()
            .bg(c(t.bg.surface))
            .border_r(px(t.borders.hairline))
            .border_color(c(t.border.default))
            .child(list)
            .child(scrollbar::scrollbar(
                &self.toc_bar,
                self.toc_scroll.clone(),
                Axis::Vertical,
            ))
    }

    /// Campo de búsqueda con texto propio (WM_CHAR/IME), cursor y selección.
    fn search_field(
        &mut self,
        focused: bool,
        t: &agm_theme::Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let c = th::color;
        let s = self.ed.sel();
        let (before, mid, after) = (
            self.ed.text[..s.start].to_string(),
            self.ed.text[s.clone()].to_string(),
            self.ed.text[s.end..].to_string(),
        );
        let caret_at_end = self.ed.cursor == s.end;
        let caret = move || {
            div()
                .w(px(t.borders.marker))
                .h(px(t.text.base.size))
                .flex_none()
                .bg(c(t.accent.base))
        };
        let empty = self.ed.text.is_empty() && self.preedit.is_empty();
        let (ent, focus, bb) = (cx.entity(), self.search_focus.clone(), self.bounds.clone());
        let focus_click = self.search_focus.clone();
        th::text(div(), t.text.base)
            .id("manual-buscar")
            .track_focus(&self.search_focus)
            .cursor_text()
            .on_mouse_down(MouseButton::Left, move |_e, window, cx| {
                window.focus(&focus_click, cx);
                cx.stop_propagation();
            })
            .relative()
            .flex_1()
            .min_w_0()
            .max_w(px(t.widths.palette))
            .h(px(t.heights.button))
            .px(px(t.space.s3))
            .flex()
            .flex_row()
            .items_center()
            .overflow_hidden()
            .whitespace_nowrap()
            .bg(c(t.bg.base))
            .border(px(t.borders.hairline))
            .border_color(c(if focused {
                t.accent.base
            } else {
                t.border.strong
            }))
            .rounded(px(t.radii.sm))
            .text_color(c(t.fg.primary))
            .when(empty, |d| {
                d.child(
                    div()
                        .text_color(c(t.fg.muted))
                        .child("Buscar en el manual (Ctrl+F)"),
                )
            })
            .child(div().flex_none().child(before))
            .when(focused && !caret_at_end, |d| d.child(caret()))
            .when(!mid.is_empty(), |d| {
                d.child(div().flex_none().bg(c(t.selection)).child(mid))
            })
            .when(focused && caret_at_end, |d| d.child(caret()))
            .when(!self.preedit.is_empty(), |d| {
                d.child(div().flex_none().underline().child(self.preedit.clone()))
            })
            .child(div().flex_none().child(after))
            .child(
                canvas(
                    {
                        let bb = bb.clone();
                        move |b, _w, _cx| {
                            bb.set(b);
                            b
                        }
                    },
                    move |b, _s, w, cx| {
                        w.handle_input(&focus, ElementInputHandler::new(b, ent.clone()), cx)
                    },
                )
                .absolute()
                .size_full(),
            )
    }
}

impl Render for ManualView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Tema escalado por el zoom (el mismo que usa el contenido): índice, búsqueda y barra escalan con él.
        let zt = self.md.update(cx, |m, _| m.zoomed());
        let t = &*zt;
        let c = th::color;
        if self.last_zoom != crate::zoom::size() {
            self.last_zoom = crate::zoom::size();
            self.last_active = None;
        }
        let (cur, total) = self.md.read(cx).search_status();
        let top = self.md.read(cx).top_item();
        let active = active_entry(self.toc.iter().map(|e| e.item), top);
        if active != self.last_active {
            self.last_active = active;
            if let Some(a) = active {
                self.toc_scroll.scroll_to_item(a + 1); // el hijo 0 es el rótulo «CONTENIDO»
            }
        }
        let has_q = !self.ed.text.is_empty();
        let focused = self.search_focus.is_focused(window);
        // El índice se muestra según el ancho BASE (con zoom alto no desaparece) y nunca ocupa más del 40 % de la ventana.
        let vw = f32::from(window.viewport_size().width);
        let show_toc = vw >= agm_theme::active().widths.tree * 3.0;
        let toc_w = t.widths.tree.min(vw * 0.4);
        self.toc_shown.set(show_toc);

        let field = self.search_field(focused, t, cx);
        let counter = has_q.then(|| {
            let (msg, col) = if total == 0 {
                ("Sin resultados".to_string(), t.status.error.fg)
            } else {
                (format!("{cur} de {total}"), t.fg.secondary)
            };
            th::text(div(), t.text.sm)
                .flex_none()
                .min_w(px(t.widths.badge_min))
                .text_color(c(col))
                .child(msg)
        });
        let nav = |id: &'static str, label: &'static str, fwd: bool, cx: &mut Context<Self>| {
            let b = button_if(
                id,
                if fwd { Icon::Down } else { Icon::Up },
                label,
                t,
                total > 0,
            );
            if total == 0 {
                b
            } else {
                b.on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| this.step(fwd, cx)))
            }
        };
        let prev = nav("manual-anterior", "Coincidencia anterior", false, cx);
        let next = nav("manual-siguiente", "Coincidencia siguiente", true, cx);
        let clear = has_q.then(|| {
            button("manual-limpiar", Icon::Close, "Limpiar búsqueda", t).on_click(cx.listener(
                |this, _e: &ClickEvent, window, cx| {
                    this.clear_query(cx);
                    this.focus_doc(window, cx);
                },
            ))
        });
        let toolbar = div()
            .flex_none()
            .w_full()
            .h(px(t.heights.viewer_header))
            .px(px(t.space.s4))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(t.space.s2))
            .bg(c(t.bg.surface))
            .border_b(px(t.borders.hairline))
            .border_color(c(t.border.default))
            .child(field)
            .children(counter)
            .child(prev)
            .child(next)
            .children(clear);
        let toc = show_toc.then(|| self.toc_panel(window, active, t, toc_w, cx));
        div()
            .id("manual-view")
            .key_context("ManualView")
            .size_full()
            .flex()
            .flex_col()
            .bg(c(t.bg.base))
            .on_key_down(
                cx.listener(|this, ev: &KeyDownEvent, window, cx| this.key(ev, window, cx)),
            )
            .child(toolbar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_row()
                    .children(toc)
                    .child(div().flex_1().min_w_0().h_full().child(self.md.clone())),
            )
    }
}

impl EntityInputHandler for ManualView {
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
        self.ed.replace_utf16(r, text);
        self.query_changed(cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _r: Option<Range<usize>>,
        new_text: &str,
        _sel: Option<Range<usize>>,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preedit = new_text.chars().filter(|c| !c.is_control()).collect();
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _r: Range<usize>,
        _eb: Bounds<Pixels>,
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

/// Encabezado de la sección con la guía de atajos y del apartado informativo (no testeado contra el registro).
#[cfg(test)]
const GUIDE: &str = "## Guía de atajos";
#[cfg(test)]
const INFO: &str = "### Atajos de readline y del shell (informativos)";

/// Filas `(tecla, ámbito, descripción)` de las tablas de la guía de atajos (hasta el apartado informativo).
#[cfg(test)]
fn guide_rows(text: &str) -> Vec<(String, String, String)> {
    let start = text.find(GUIDE).expect("falta la sección «Guía de atajos»");
    let body = &text[start + GUIDE.len()..];
    let body = body.split(INFO).next().unwrap_or(body);
    body.lines()
        .filter(|l| l.starts_with("| `"))
        .map(|l| {
            let cells: Vec<&str> = l
                .trim()
                .trim_matches('|')
                .split('|')
                .map(str::trim)
                .collect();
            assert!(
                cells.len() >= 4,
                "fila de la guía con menos de 4 columnas: {l}"
            );
            let keys = cells[0].trim_matches('`').to_string();
            (keys, cells[1].to_string(), cells[2].to_string())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use agm_core::shortcuts::SHORTCUTS;
    // `gpui::*` trae un atributo `test` propio que taparía al de la librería estándar.
    use std::prelude::v1::test;

    /// Encabezados `##` que debe tener el manual (alcance de la story 67 y del orquestador).
    const EXPECTED: &[&str] = &[
        "## Qué es AGCIA",
        "## Proyectos y pestañas",
        "## Terminales y paneles",
        "## Shell o Claude",
        "## Recuperar un terminal",
        "## Barras de desplazamiento",
        "## Árbol de archivos",
        "## Portapapeles y arrastrar archivos a la terminal",
        "## Visor y editor",
        "## Panel de sesiones y permisos",
        "## Uso de IA y trabajo",
        "## Decoración de git",
        "## Configuración",
        "## Persistencia y reenganche",
        "## Solución de problemas",
        "## Guía de atajos",
    ];

    #[test]
    fn el_manual_tiene_todas_las_secciones_en_orden() {
        let mut from = 0;
        for h in EXPECTED {
            let at = TEXT[from..]
                .find(&format!("\n{h}\n"))
                .or_else(|| TEXT[from..].starts_with(&format!("{h}\n")).then_some(0));
            let Some(at) = at else {
                panic!("falta el encabezado «{h}» (o está fuera de orden)")
            };
            from += at + h.len();
        }
        assert!(
            TEXT.contains(INFO),
            "falta el apartado informativo de readline/shell"
        );
    }

    #[test]
    fn el_manual_documenta_ajuste_nvidia_recarga_y_ayuda() {
        // QA 58 S3: ambos atajos del ajuste, la nota del overlay de NVIDIA y el comando de la paleta
        for needle in ["Alt+Z", "Alt+Shift+Z", "NVIDIA", "Ajuste de línea"] {
            assert!(TEXT.contains(needle), "el manual no menciona «{needle}»");
        }
        // FR-50: recarga de archivos cambiados en disco
        for needle in [
            "El archivo cambió en disco",
            "Recargar",
            "Mantener los míos",
            "Borrado en disco · Guardar lo recrea",
        ] {
            assert!(TEXT.contains(needle), "el manual no menciona «{needle}»");
        }
        // menú Ayuda y solución de problemas citada por el orquestador
        for needle in [
            "Ayuda",
            "Manual de usuario",
            "install-helper.sh",
            ".inputrc",
        ] {
            assert!(TEXT.contains(needle), "el manual no menciona «{needle}»");
        }
        // v1.3 (story 75, FR-57): barras (terminal con historial y modo lento) e imágenes (formatos, límites y zoom)
        for needle in [
            "### Barra en las terminales",
            "modo copia",
            "Modo lento",
            agm_core::tmuxscroll::DEGRADED_NOTICE,
            "### Imágenes",
            "100 megapíxeles",
            "50 MB",
            "Ajustar",
        ] {
            assert!(TEXT.contains(needle), "el manual no menciona «{needle}»");
        }
    }

    #[test]
    fn el_manual_documenta_la_multiseleccion_y_los_lotes_de_v1_4() {
        // v1.4 (story 79, FR-64): selección, operaciones en bloque, arrastre, menú y sus límites
        for needle in [
            "**Selección múltiple**",
            "### Operaciones en bloque: límites y avisos",
            "Eliminar N elementos",
            "N elementos",
            "**256**",
            "Explorador de Windows",
            "Cancelar",
            "K de N completados",
            "Papelera",
        ] {
            assert!(TEXT.contains(needle), "el manual no menciona «{needle}»");
        }
    }

    #[test]
    fn el_manual_documenta_los_enlaces_de_ruta_de_v1_5() {
        // v1.5 (story 83, FR-65…70): gesto, formatos, destinos, URLs/OSC 8, wrap y límites
        for needle in [
            "versión 1.5",
            "### Enlaces de ruta en la terminal",
            "Solo se enlaza lo que existe",
            "OSC 8",
            "tmux 3.4",
            "entre comillas",
            "el cursor sigue siendo la mano",
            "modo copia",
            "install-helper.sh",
            "`~/...` tampoco se expande",
            "no se envía a tmux",
        ] {
            assert!(TEXT.contains(needle), "el manual no menciona «{needle}»");
        }
    }

    // Story 107: el manual documenta los atajos POR DEFECTO. Estos tests leen `SHORTCUTS` (el registro estático) y nunca la tabla
    // efectiva (`shortcuts::effective`/`KeyMap`), así que las reasignaciones del usuario no los rompen ni se cuelan en la guía;
    // el manual recuerda que se pueden cambiar en Ajustes (story 116).
    #[test]
    fn cada_atajo_del_registro_esta_en_la_guia_con_su_tecla_ambito_y_descripcion() {
        let rows = guide_rows(TEXT);
        for s in SHORTCUTS {
            let want = (
                s.keys.to_string(),
                s.scope.label().to_string(),
                s.desc.to_string(),
            );
            assert!(rows.contains(&want), "el atajo `{}` ({}) «{}» del registro no está en la guía del manual (o su ámbito/descripción difieren)", s.keys, s.scope.label(), s.desc);
        }
    }

    #[test]
    fn la_guia_no_lista_atajos_que_no_existan_en_el_registro() {
        let rows = guide_rows(TEXT);
        assert!(rows.len() >= SHORTCUTS.len());
        for (keys, scope, desc) in &rows {
            assert!(
                SHORTCUTS
                    .iter()
                    .any(|s| s.keys == keys && s.scope.label() == scope && s.desc == desc),
                "la guía lista `{keys}` ({scope}) «{desc}», que no está en agm_core::shortcuts"
            );
        }
        // sin filas duplicadas
        let mut seen = std::collections::HashSet::new();
        for (k, sc, _) in &rows {
            assert!(
                seen.insert((k.clone(), sc.clone())),
                "fila repetida en la guía: `{k}` ({sc})"
            );
        }
    }

    #[test]
    fn toda_tecla_de_la_guia_tiene_una_explicacion() {
        let start = TEXT.find(GUIDE).unwrap();
        for l in TEXT[start..]
            .split(INFO)
            .next()
            .unwrap()
            .lines()
            .filter(|l| l.starts_with("| `"))
        {
            let cells: Vec<&str> = l
                .trim()
                .trim_matches('|')
                .split('|')
                .map(str::trim)
                .collect();
            assert!(
                cells[3].chars().count() >= 20,
                "explicación demasiado corta (o vacía) en: {l}"
            );
        }
    }

    #[test]
    fn el_manual_es_un_markdown_razonable() {
        assert!(TEXT.starts_with("# Manual de usuario de AGCIA"));
        assert!(
            TEXT.len() > 8_000 && TEXT.len() < 400_000,
            "tamaño inesperado: {}",
            TEXT.len()
        );
        // sin enlaces web (S128: texto plano, sin red)
        assert!(!TEXT.contains("http://") && !TEXT.contains("https://"));
    }

    #[test]
    fn el_indice_se_construye_con_los_encabezados_del_manual() {
        let doc = agm_md::parse(TEXT);
        let hs = doc.headings();
        let ids: Vec<&str> = hs.iter().map(|h| h.id).collect();
        // slugs únicos (los saltos del índice y de los enlaces dependen de ello)
        let mut seen = std::collections::HashSet::new();
        for id in &ids {
            assert!(seen.insert(*id), "slug repetido: {id}");
        }
        // el índice (## y ###) incluye las secciones esperadas con su slug real (con acentos)
        for want in ["qué-es-agcia", "árbol-de-archivos", "guía-de-atajos"] {
            assert!(ids.contains(&want), "falta el slug «{want}»: {ids:?}");
        }
        assert!(hs.iter().filter(|h| h.level == 2).count() >= 15);
    }

    #[test]
    fn los_enlaces_internos_del_manual_apuntan_a_anclas_que_existen() {
        let doc = agm_md::parse(TEXT);
        let ids: Vec<String> = doc.headings().iter().map(|h| h.id.to_string()).collect();
        for part in TEXT.split("](#").skip(1) {
            let anchor = part.split(')').next().unwrap_or("");
            assert!(
                ids.iter().any(|i| i == anchor),
                "enlace interno a «#{anchor}» sin encabezado con ese slug"
            );
        }
    }

    #[test]
    fn las_tablas_del_manual_estan_bien_formadas() {
        // cada bloque de líneas «| … |» tiene fila de separación y el mismo número de columnas en todas sus filas
        let lines: Vec<&str> = TEXT.lines().collect();
        let cols = |l: &str| l.trim().trim_matches('|').split('|').count();
        let mut i = 0;
        while i < lines.len() {
            if !lines[i].starts_with('|') {
                i += 1;
                continue;
            }
            let mut j = i;
            while j < lines.len() && lines[j].starts_with('|') {
                j += 1;
            }
            let blk = &lines[i..j];
            assert!(blk.len() >= 2, "tabla sin separador en la línea {}", i + 1);
            assert!(
                blk[1].chars().all(|c| matches!(c, '|' | '-' | ':' | ' ')),
                "falta la fila de separación bajo la línea {}",
                i + 1
            );
            for l in blk {
                assert_eq!(cols(l), cols(blk[0]), "columnas distintas en «{l}»");
            }
            i = j;
        }
    }

    #[test]
    fn el_manual_documenta_la_configuracion_de_v1_7() {
        // story 116 (FR-91): sin `layout.json`, versión 1.7 y la sección «Configuración» con una subsección por función
        assert!(!TEXT.contains("layout.json"));
        assert!(TEXT.contains("`state.json`"));
        assert!(TEXT.contains("versión 1.7 de AGCIA") && !TEXT.contains("versión 1.6"));
        for h in [
            "### Ajustes",
            "### Temas",
            "### Editar `config.toml` a mano",
            "### Zoom de la fuente",
            "### Atajos reasignables",
            "### Pestañas y terminales con nombre y color",
            "### Árbol: ignorados y patrones ocultos",
            "### No molestar",
            "### Ayuda: manual, helper y diagnóstico",
        ] {
            assert!(
                TEXT.contains(&format!("\n{h}\n")),
                "falta la subsección «{h}»"
            );
        }
        // temas, claves de config.toml y funciones citadas
        for needle in [
            "Oscuro",
            "Claro",
            "VS Code",
            "`vs-code`",
            "`oscuro`",
            "`[keys]`",
            "[projects.\"<ruta>\"]",
            "`hidden_patterns`",
            "`font_px`",
            "`dnd`",
            "`Ctrl+0`",
            "Actualizar helper de WSL",
            "Diagnóstico",
            "agm.log",
            "No molestar",
            "Patrones de este proyecto",
            "Renombrar",
        ] {
            assert!(TEXT.contains(needle), "el manual no menciona «{needle}»");
        }
        // las secciones nuevas quedan entre «Decoración de git» y «Persistencia» y dentro del índice
        let doc = agm_md::parse(TEXT);
        let ids: Vec<&str> = doc.headings().iter().map(|h| h.id).collect();
        for want in [
            "configuración",
            "zoom-de-la-fuente",
            "ayuda-manual-helper-y-diagnóstico",
        ] {
            assert!(ids.contains(&want), "falta el slug «{want}»: {ids:?}");
        }
    }

    #[test]
    fn los_nombres_de_tema_del_manual_los_acepta_la_configuracion() {
        use agm_core::settings::theme_from_name;
        for n in [
            "dark", "oscuro", "light", "claro", "vscode", "vs code", "vs-code", "clay", "arcilla",
            "earth", "tierra", "beige",
        ] {
            assert!(
                theme_from_name(n).is_some(),
                "«{n}» no es un nombre de tema válido"
            );
            assert!(
                TEXT.contains(n),
                "el manual no cita el nombre de tema «{n}»"
            );
        }
    }

    #[test]
    fn las_tablas_del_manual_se_parsean_sin_panico() {
        let doc = agm_md::parse(TEXT);
        let tablas = TEXT.lines().filter(|l| l.starts_with("|---")).count();
        assert!(tablas >= 5, "se esperaban varias tablas, hay {tablas}");
        assert!(!doc.headings().is_empty());
    }

    #[test]
    fn la_seccion_activa_es_el_ultimo_encabezado_ya_alcanzado() {
        let items = [Some(0), Some(10), None, Some(30)];
        assert_eq!(active_entry(items.iter().copied(), 0), Some(0));
        assert_eq!(active_entry(items.iter().copied(), 9), Some(0));
        assert_eq!(active_entry(items.iter().copied(), 10), Some(1));
        assert_eq!(active_entry(items.iter().copied(), 29), Some(1));
        assert_eq!(active_entry(items.iter().copied(), 500), Some(3));
        assert_eq!(active_entry([Some(5)].into_iter(), 2), None);
        assert_eq!(active_entry(std::iter::empty(), 2), None);
    }
}
