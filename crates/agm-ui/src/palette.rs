//! Paleta de archivos (`Ctrl+Shift+P`, story 14/20): consulta, índice normalizado y resultados.
//!
//! - Texto: la consulta se edita SOLO con el texto que Windows entrega por WM_CHAR/IME (teclas muertas, AltGr,
//!   composición). El terminal sigue enfocado (así no se le envía ESC[O/ESC[I de foco) pero, con la paleta abierta, su
//!   `EntityInputHandler` desvía ese texto a [`PaletteView::commit`]/[`PaletteView::preedit`] vía `InputGate`: ni
//!   llega a la PTY ni se queda como `´a` literal (QA 19). Las teclas de texto del `KeyDown` NO se consumen aquí.
//! - Búsqueda: el índice (claves sin acentos ni mayúsculas) se construye en un hilo de fondo al abrir; cada pulsación
//!   lanza una búsqueda en segundo plano con un número de generación y una pulsación nueva cancela la anterior
//!   (comprobación cada 1024 rutas), sin bloquear el hilo de UI.
use agm_core::viewer::FuzzyIndex;
use gpui::prelude::FluentBuilder;
use crate::theme::{self as th, ActiveTheme};
use gpui::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

pub const PALETTE_ROWS: usize = 12;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaletteEvent {
    /// Esc / Ctrl+P / Ctrl+Shift+P: cerrar sin elegir.
    Close,
    /// Enter sobre un resultado: ruta relativa elegida.
    Pick(String),
}

pub struct PaletteView {
    query: String,
    /// Texto en composición (tecla muerta pendiente / IME): se pinta subrayado y aún no forma parte de la consulta.
    preedit: String,
    files: Arc<Vec<String>>,
    /// `None` mientras se construye en segundo plano.
    index: Option<Arc<FuzzyIndex>>,
    results: Vec<usize>,
    sel: usize,
    /// Generación de la última consulta: una búsqueda en vuelo con otra generación se descarta.
    gen: Arc<AtomicU64>,
    log: Arc<dyn Fn(String)>,
}

impl EventEmitter<PaletteEvent> for PaletteView {}

/// Sin caracteres de control (un `\r` pegado o un Tab no deben acabar en la consulta).
fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}

impl PaletteView {
    pub fn new(files: Vec<String>, log: Arc<dyn Fn(String)>, cx: &mut Context<Self>) -> Self {
        let files = Arc::new(files);
        let results: Vec<usize> = (0..files.len().min(PALETTE_ROWS)).collect();
        let (f2, t0) = (files.clone(), Instant::now());
        cx.spawn(async move |this, cx| {
            let idx = cx.background_executor().spawn(async move { Arc::new(FuzzyIndex::new(&f2)) }).await;
            let ms = t0.elapsed().as_secs_f64() * 1000.;
            let _ = this.update(cx, |p, cx| {
                (p.log)(format!("paleta: indice de {} rutas listo en {ms:.1} ms", idx.len()));
                p.index = Some(idx);
                p.search(cx);
            });
        })
        .detach();
        PaletteView { query: String::new(), preedit: String::new(), files, index: None, results, sel: 0, gen: Arc::new(AtomicU64::new(0)), log }
    }

    #[cfg(feature = "test-hooks")]
    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn selected_path(&self) -> Option<String> {
        self.results.get(self.sel).and_then(|i| self.files.get(*i)).cloned()
    }

    /// Fija la consulta entera (gancho de pruebas `palette:`) y busca.
    #[cfg(feature = "test-hooks")]
    pub fn set_query(&mut self, q: &str, cx: &mut Context<Self>) {
        self.query = clean(q);
        self.preedit.clear();
        self.search(cx);
    }

    /// Texto confirmado por WM_CHAR/IME (`´`+`a` llega ya como `á`).
    pub fn commit(&mut self, text: &str, cx: &mut Context<Self>) {
        self.preedit.clear();
        let t = clean(text);
        if !t.is_empty() {
            self.query.push_str(&t);
            self.search(cx);
        }
        cx.notify();
    }

    /// Texto en composición (tecla muerta pendiente); `""` lo limpia.
    pub fn preedit(&mut self, text: &str, cx: &mut Context<Self>) {
        self.preedit = clean(text);
        cx.notify();
    }

    /// Lanza la búsqueda en segundo plano; cancela la anterior cambiando de generación.
    fn search(&mut self, cx: &mut Context<Self>) {
        let my = self.gen.fetch_add(1, Ordering::SeqCst) + 1;
        let Some(idx) = self.index.clone() else { return }; // al estar listo el índice se vuelve a buscar
        if self.query.chars().all(char::is_whitespace) {
            self.results = (0..self.files.len().min(PALETTE_ROWS)).collect();
            self.sel = 0;
            cx.notify();
            return;
        }
        let (q, gen, t0) = (self.query.clone(), self.gen.clone(), Instant::now());
        cx.spawn(async move |this, cx| {
            let g2 = gen.clone();
            let r = cx
                .background_executor()
                .spawn(async move {
                    let t = Instant::now();
                    let r = idx.filter(&q, PALETTE_ROWS, &|| g2.load(Ordering::Relaxed) != my);
                    (q, r, t.elapsed().as_secs_f64() * 1000.)
                })
                .await;
            let (q, r, search_ms) = r;
            let Some(r) = r else { return }; // cancelada por una pulsación posterior
            let _ = this.update(cx, |p, cx| {
                if p.gen.load(Ordering::SeqCst) != my {
                    return;
                }
                p.results = r;
                p.sel = 0;
                (p.log)(format!("paleta: '{q}' -> {} resultados; busqueda {search_ms:.2} ms, pulsacion->resultado {:.2} ms", p.results.len(), t0.elapsed().as_secs_f64() * 1000.));
                cx.notify();
            });
        })
        .detach();
    }

    /// Tecla con la paleta abierta. Devuelve `true` si se consume (no debe seguir al terminal ni a los atajos).
    /// Las teclas que producen TEXTO no se consumen: su texto llega por el camino de WM_CHAR/IME.
    pub fn key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        match ks.key.as_str() {
            "escape" => cx.emit(PaletteEvent::Close),
            // Ctrl+P y Ctrl+Shift+P cierran (alternan) la paleta
            "p" if m.control && !m.alt => cx.emit(PaletteEvent::Close),
            "enter" => match self.selected_path() {
                Some(p) => cx.emit(PaletteEvent::Pick(p)),
                None => cx.emit(PaletteEvent::Close),
            },
            "down" => self.sel = (self.sel + 1).min(self.results.len().saturating_sub(1)),
            "up" => self.sel = self.sel.saturating_sub(1),
            "pagedown" => self.sel = (self.sel + 6).min(self.results.len().saturating_sub(1)),
            "pageup" => self.sel = self.sel.saturating_sub(6),
            "home" if !m.control => self.sel = 0,
            "end" if !m.control => self.sel = self.results.len().saturating_sub(1),
            "backspace" => {
                if self.preedit.is_empty() {
                    if m.control {
                        self.query.clear();
                    } else {
                        self.query.pop();
                    }
                    self.search(cx);
                }
            }
            "v" if m.control && !m.alt => {
                if let Some(t) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    let line = t.lines().next().unwrap_or("").to_string();
                    self.commit(&line, cx);
                }
            }
            _ if crate::keys::is_text_key(ks) => return false,
            _ => {}
        }
        cx.notify();
        true
    }
}

impl Render for PaletteView {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let c = th::color;
        let mut list = div().flex().flex_col();
        for (k, i) in self.results.iter().enumerate() {
            let path = self.files.get(*i).cloned().unwrap_or_default();
            let (dir, name) = path.rsplit_once('/').map_or(("", path.as_str()), |(d, n)| (d, n));
            let on = k == self.sel;
            // Fila activa: `selection` + barra de 2 px de acento a la izquierda (UX §5).
            list = list.child(
                th::text(div(), t.text.base)
                    .h(px(t.heights.palette_row))
                    .px(px(t.space.s3))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(t.space.s2))
                    .when(on, |d| d.bg(c(t.selection)).border_l(px(t.borders.marker)).border_color(c(t.accent.base)))
                    .child(div().flex_none().text_color(c(if on { t.fg.primary } else { t.fg.secondary })).child(name.to_string()))
                    .child(th::text(div(), t.text.xs).min_w_0().overflow_hidden().whitespace_nowrap().text_color(c(t.fg.muted)).child(dir.to_string())),
            );
        }
        if self.results.is_empty() {
            let msg = if self.index.is_none() { "indexando…" } else { "sin coincidencias" };
            list = list.child(th::text(div(), t.text.sm).h(px(t.heights.palette_row)).px(px(t.space.s3)).flex().items_center().text_color(c(t.fg.secondary)).child(msg));
        }
        let shown = if self.query.is_empty() && self.preedit.is_empty() {
            div().text_color(c(t.fg.muted)).child("buscar archivo por nombre…")
        } else {
            div()
                .flex()
                .flex_row()
                .child(self.query.clone())
                .when(!self.preedit.is_empty(), |d| d.child(div().underline().child(self.preedit.clone())))
                .child("▏")
        };
        // Overlay de nivel 2: `bg.overlay` + borde `default` + sombra; sin velo (UX §5).
        div().absolute().top(relative(t.widths.palette_top)).left_0().right_0().flex().justify_center().child(
            div()
                .w(px(t.widths.palette))
                .on_any_mouse_down(|_e, _w, cx| cx.stop_propagation())
                .flex()
                .flex_col()
                .bg(c(t.bg.overlay))
                .border(px(t.borders.hairline))
                .border_color(c(t.border.default))
                .rounded(px(t.radii.lg))
                .shadow(vec![th::shadow(t.elevation.level2)])
                .child(th::text(div(), t.text.md).h(px(t.heights.palette_field)).px(px(t.space.s4)).flex().items_center().border_b(px(t.borders.hairline)).border_color(c(t.border.default)).text_color(c(t.fg.primary)).child(shown))
                .child(list),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::clean;

    #[test]
    fn la_consulta_no_admite_caracteres_de_control() {
        assert_eq!(clean("á\r\n\tñ\u{1b}"), "áñ");
        assert_eq!(clean("^ê ¨ü"), "^ê ¨ü");
    }
}
