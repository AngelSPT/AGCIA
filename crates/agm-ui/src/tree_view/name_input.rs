//! Entrada de nombre del árbol (story 47, FR-35): renombrar (F2) y nuevo archivo/carpeta, en la propia fila.
//! El texto llega SOLO por `EntityInputHandler` (WM_CHAR/IME): teclas muertas (`´`+`a` → `á`), AltGr (`@`, `€`) y
//! composición, sin duplicados ni fugas al terminal (que no tiene el foco). Las teclas de edición (flechas, Inicio/Fin,
//! Supr, Retroceso, Ctrl+A/C/X/V) se atienden en `key`. Enter confirma (si el nombre es válido), Esc o perder el foco cancelan.
use crate::theme::{self as th, ActiveTheme};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

/// Validador del nombre: `Err(mensaje)` si no es válido.
pub type Validator = Box<dyn Fn(&str) -> Result<(), String>>;

/// Lo que decide el usuario con la entrada.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NameEvent {
    Submit(String),
    /// Esc.
    Cancel,
    /// El campo perdió el foco (clic en otra parte): se descarta sin devolver el foco al árbol.
    Dismiss,
}

/// Línea de texto editable con selección (índices en bytes, siempre en límites de carácter). Sin gpui: se prueba aparte.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineEdit {
    pub text: String,
    pub anchor: usize,
    pub cursor: usize,
}

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

impl LineEdit {
    pub fn new(text: &str, sel: Range<usize>) -> Self {
        let n = text.len();
        LineEdit {
            text: text.to_string(),
            anchor: sel.start.min(n),
            cursor: sel.end.min(n),
        }
    }
    pub fn sel(&self) -> Range<usize> {
        self.anchor.min(self.cursor)..self.anchor.max(self.cursor)
    }
    fn prev(&self, i: usize) -> usize {
        self.text[..i]
            .char_indices()
            .next_back()
            .map_or(0, |(b, _)| b)
    }
    fn next(&self, i: usize) -> usize {
        self.text[i..]
            .chars()
            .next()
            .map_or(i, |c| i + c.len_utf8())
    }
    fn set(&mut self, i: usize, extend: bool) {
        self.cursor = i;
        if !extend {
            self.anchor = i;
        }
    }
    pub fn left(&mut self, extend: bool) {
        let s = self.sel();
        let to = if !extend && s.start != s.end {
            s.start
        } else {
            self.prev(self.cursor)
        };
        self.set(to, extend);
    }
    pub fn right(&mut self, extend: bool) {
        let s = self.sel();
        let to = if !extend && s.start != s.end {
            s.end
        } else {
            self.next(self.cursor)
        };
        self.set(to, extend);
    }
    pub fn home(&mut self, extend: bool) {
        self.set(0, extend);
    }
    pub fn end(&mut self, extend: bool) {
        self.set(self.text.len(), extend);
    }
    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.cursor = self.text.len();
    }
    /// Reemplaza la selección por `s` (sin saltos de línea ni controles).
    pub fn insert(&mut self, s: &str) {
        let s: String = s.chars().filter(|c| !c.is_control()).collect();
        let r = self.sel();
        self.text.replace_range(r.clone(), &s);
        self.set(r.start + s.len(), false);
    }
    pub fn backspace(&mut self) {
        if self.sel().is_empty() {
            self.anchor = self.prev(self.cursor);
        }
        self.insert("");
    }
    pub fn delete(&mut self) {
        if self.sel().is_empty() {
            self.cursor = self.next(self.cursor);
        }
        self.insert("");
    }
    pub fn selected(&self) -> &str {
        &self.text[self.sel()]
    }
    // --- conversión UTF-16 (el sistema de entrada de Windows habla en unidades UTF-16)
    pub fn to_utf16(&self, byte: usize) -> usize {
        utf16_len(&self.text[..byte.min(self.text.len())])
    }
    pub fn byte_at_utf16(&self, u: usize) -> usize {
        let mut n = 0;
        for (b, c) in self.text.char_indices() {
            if n >= u {
                return b;
            }
            n += c.len_utf16();
        }
        self.text.len()
    }
    /// Reemplaza el rango UTF-16 (o la selección si es `None`) por `s`.
    pub fn replace_utf16(&mut self, r: Option<Range<usize>>, s: &str) {
        if let Some(r) = r {
            self.anchor = self.byte_at_utf16(r.start);
            self.cursor = self.byte_at_utf16(r.end);
        }
        self.insert(s);
    }
}

pub struct NameInput {
    ed: LineEdit,
    /// Texto en composición (tecla muerta pendiente / IME): se pinta subrayado y aún no forma parte del nombre.
    preedit: String,
    focus: FocusHandle,
    error: Option<String>,
    validate: Validator,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    done: bool,
    _blur: Subscription,
}

impl EventEmitter<NameEvent> for NameInput {}

impl NameInput {
    /// `initial` con `sel` seleccionado (renombrar: el nombre sin extensión); toma el foco al crearse.
    pub fn new(
        initial: &str,
        sel: Range<usize>,
        validate: Validator,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        // Perder el foco (clic fuera, otra ventana) cancela: nunca se ejecuta nada por accidente.
        let blur = cx.on_blur(&focus, window, |this, _w, cx| this.dismiss(cx));
        window.focus(&focus, cx);
        let mut s = NameInput {
            ed: LineEdit::new(initial, sel),
            preedit: String::new(),
            focus,
            error: None,
            validate,
            bounds: Rc::new(Cell::new(Bounds::default())),
            done: false,
            _blur: blur,
        };
        s.revalidate();
        s
    }

    /// Manejador de foco de la caja (story 115: el espacio de trabajo lo reclama tras activar una pestaña).
    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    fn revalidate(&mut self) {
        // El campo vacío no muestra error mientras se escribe (se rechaza al confirmar).
        self.error = if self.ed.text.is_empty() {
            None
        } else {
            (self.validate)(&self.ed.text).err()
        };
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if !self.done {
            self.done = true;
            cx.emit(NameEvent::Cancel);
        }
    }

    fn dismiss(&mut self, cx: &mut Context<Self>) {
        if !self.done {
            self.done = true;
            cx.emit(NameEvent::Dismiss);
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        match (self.ed.text.is_empty(), (self.validate)(&self.ed.text)) {
            (false, Ok(())) if !self.done => {
                self.done = true;
                cx.emit(NameEvent::Submit(self.ed.text.clone()));
            }
            (_, Err(e)) => self.error = Some(e),
            _ => self.error = Some("El nombre no puede estar vacío".into()),
        }
        cx.notify();
    }

    /// Teclas de edición. Las teclas de TEXTO no se consumen (llegan por WM_CHAR/IME).
    pub fn key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        let (ctrl, shift) = (
            ks.modifiers.control && !ks.modifiers.alt,
            ks.modifiers.shift,
        );
        match (ks.key.as_str(), ctrl) {
            ("enter", _) => return self.submit(cx),
            ("escape", _) => return self.cancel(cx),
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
            _ => return,
        }
        self.revalidate();
        cx.notify();
    }

    #[cfg(feature = "test-hooks")]
    #[allow(dead_code)] // gancho de pruebas sin uso actual (QA 102)
    pub fn set_text(&mut self, t: &str, cx: &mut Context<Self>) {
        self.ed = LineEdit::new(t, t.len()..t.len());
        self.revalidate();
        cx.notify();
    }
}

impl Render for NameInput {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let c = th::color;
        let s = self.ed.sel();
        let (before, mid, after) = (
            self.ed.text[..s.start].to_string(),
            self.ed.text[s.clone()].to_string(),
            self.ed.text[s.end..].to_string(),
        );
        let caret_at_end = self.ed.cursor == s.end;
        let caret = || {
            div()
                .w(px(t.borders.marker))
                .h(px(t.text.base.size))
                .flex_none()
                .bg(c(t.accent.base))
        };
        let (ent, focus, bb) = (cx.entity(), self.focus.clone(), self.bounds.clone());
        let err = self.error.clone();
        let text_row = div()
            .id("nombre-campo")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _w, cx| {
                this.key(ev, cx);
                if !crate::keys::is_text_key(&ev.keystroke) {
                    cx.stop_propagation(); // las teclas de edición no siguen al árbol (Ctrl+C/V no copian archivos)
                }
            }))
            .on_any_mouse_down(|_e, _w, cx| cx.stop_propagation())
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .px(px(t.space.s1))
            .flex()
            .flex_row()
            .items_center()
            .overflow_hidden()
            .whitespace_nowrap()
            .bg(c(t.bg.base))
            .border(px(t.borders.hairline))
            .border_color(c(if err.is_some() {
                t.status.error.fg
            } else {
                t.accent.base
            }))
            .rounded(px(t.radii.sm))
            .text_color(c(t.fg.primary))
            .child(div().flex_none().child(before))
            .when(!caret_at_end, |d| d.child(caret()))
            .when(!mid.is_empty(), |d| {
                d.child(div().flex_none().bg(c(t.selection)).child(mid))
            })
            .when(caret_at_end, |d| d.child(caret()))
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
            );
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .child(text_row)
            // Mensaje de validación bajo la fila (no desplaza las demás filas: es un recuadro flotante).
            .when_some(err, |d, e| {
                d.child(
                    deferred(
                        anchored()
                            .position(point(
                                self.bounds.get().origin.x,
                                self.bounds.get().origin.y + self.bounds.get().size.height,
                            ))
                            .snap_to_window()
                            .child(
                                th::text(div(), t.text.xs)
                                    .max_w(px(t.widths.tree))
                                    .px(px(t.space.s2))
                                    .py(px(t.space.s1))
                                    .bg(c(t.bg.overlay))
                                    .border(px(t.borders.hairline))
                                    .border_color(c(t.status.error.fg))
                                    .rounded(px(t.radii.sm))
                                    .text_color(c(t.status.error.fg))
                                    .child(e),
                            ),
                    )
                    .with_priority(2),
                )
            })
    }
}

impl EntityInputHandler for NameInput {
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
        Some(a..a + utf16_len(&self.preedit))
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
        self.revalidate();
        cx.notify();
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
        // Caja del campo: la ventana de composición se ancla debajo (la posición exacta del cursor no se mide).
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

#[cfg(test)]
mod tests {
    use super::LineEdit;

    #[test]
    fn editar_con_ñ_y_emoji_respeta_limites_de_caracter() {
        let mut e = LineEdit::new("niño", 5..5);
        e.backspace();
        assert_eq!(e.text, "niñ");
        e.backspace();
        assert_eq!(e.text, "ni", "la ñ (2 bytes) se borra entera");
        e.insert("ñ");
        e.left(false);
        assert_eq!(e.cursor, 2);
        e.delete();
        assert_eq!(e.text, "ni");
        let mut e = LineEdit::new("a😀b", 0..0);
        e.right(false);
        e.right(false);
        assert_eq!(e.cursor, 5, "salta el emoji entero");
        e.backspace();
        assert_eq!(e.text, "ab");
    }

    #[test]
    fn seleccion_y_reemplazo() {
        let mut e = LineEdit::new("archivo.txt", 0..7);
        assert_eq!(e.selected(), "archivo");
        e.insert("nuevo");
        assert_eq!(e.text, "nuevo.txt");
        e.select_all();
        e.left(false);
        assert_eq!(
            (e.anchor, e.cursor),
            (0, 0),
            "flecha con selección colapsa al borde"
        );
        e.end(true);
        assert_eq!(e.selected(), "nuevo.txt");
        e.insert("a\nb\tc");
        assert_eq!(e.text, "abc", "sin controles");
    }

    #[test]
    fn teclas_muertas_y_altgr_llegan_como_texto_compuesto() {
        // `´` + `a` llega como `á`; AltGr+Q como `@`; `€` y composición de varios caracteres.
        let mut e = LineEdit::default();
        for s in ["á", "@", "€", "日本"] {
            e.replace_utf16(None, s);
        }
        assert_eq!(e.text, "á@€日本");
        // rango UTF-16 (un emoji ocupa 2 unidades)
        let mut e = LineEdit::new("a😀b", 5..5);
        assert_eq!(e.to_utf16(5), 3);
        assert_eq!(e.byte_at_utf16(3), 5);
        e.replace_utf16(Some(1..3), "x");
        assert_eq!(e.text, "axb");
        assert_eq!(e.cursor, 2);
    }
}
