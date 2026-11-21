//! Visor de código de solo lectura (story 14, FR-6). La lectura, el troceado y el resaltado viven en
//! `agm_core::viewer`; aquí solo se pinta (lista uniforme: solo se materializan las líneas visibles).
//!
//! Apertura: un hilo lee el fichero (helper de WSL o disco), lo trocea y resalta las primeras líneas, y publica
//! `Loaded` (el visor ya se puede pintar); el resto se resalta en segundo plano por tandas y se va incorporando
//! (mientras tanto esas líneas se ven sin color). Ratón: rueda para desplazar; `Esc` devuelve el foco al terminal.
use agm_core::tree::{HelperPool, Root};
use agm_core::viewer::{self, Span};
use futures::StreamExt;
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Instant;

const BG: u32 = 0x14161a;
const FG: u32 = 0xc0c5ce;
const FG_DIM: u32 = 0x6b7280;
const WARN: u32 = 0xe0a050;
const LINE_H: f32 = 18.;
const GUTTER_W: f32 = 52.;
/// Líneas resaltadas antes de publicar el primer pintado (una pantalla larga) y tamaño de las tandas siguientes.
const FIRST_CHUNK: usize = 120;
const CHUNK: usize = 1500;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodeEvent {
    /// El usuario cerró el visor (×).
    Close,
    /// Esc: devolver el foco al terminal.
    ReturnFocus,
}

enum CodeMsg {
    Loaded { lines: Arc<Vec<String>>, spans: Vec<Vec<Span>>, language: String, truncated: bool, total: u64, binary: bool, read_ms: f64, first_ms: f64 },
    Chunk(Vec<Vec<Span>>),
    Done { ms: f64 },
    Error(String),
}

enum Status {
    Loading,
    Error(String),
    Ready,
}

pub struct CodeView {
    path: String,
    status: Status,
    lines: Arc<Vec<String>>,
    /// Spans por línea; solo las `spans.len()` primeras líneas están resaltadas.
    spans: Vec<Vec<Span>>,
    language: String,
    truncated: bool,
    total: u64,
    binary: bool,
    scroll: UniformListScrollHandle,
    /// Línea de referencia del teclado (flechas/AvPág/Inicio/Fin) y desplazamiento horizontal en píxeles.
    cursor: usize,
    hscroll: f32,
    /// Columna más larga (en caracteres): acota el desplazamiento horizontal.
    max_cols: usize,
    focus: FocusHandle,
    cancel: Arc<AtomicBool>,
    opened: Instant,
    log: Arc<dyn Fn(String)>,
}

impl EventEmitter<CodeEvent> for CodeView {}

impl CodeView {
    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub fn new(path: String, root: Root, pool: Arc<HelperPool>, log: Arc<dyn Fn(String)>, cx: &mut Context<Self>) -> Self {
        let (ntx, mut nrx) = futures::channel::mpsc::unbounded::<()>();
        let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let _ = ntx.unbounded_send(());
        });
        let (tx, rx) = channel::<CodeMsg>();
        let cancel = Arc::new(AtomicBool::new(false));
        let (p2, c2) = (path.clone(), cancel.clone());
        std::thread::spawn(move || worker(&root, &p2, &pool, &tx, &notify, &c2));
        let rx = Arc::new(std::sync::Mutex::new(rx));
        cx.spawn(async move |this, cx| {
            while nrx.next().await.is_some() {
                let rx = rx.clone();
                if this.update(cx, |v, cx| v.drain(&rx.lock().unwrap(), cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        (log)(format!("visor: abriendo {path}"));
        CodeView {
            path,
            status: Status::Loading,
            lines: Arc::new(Vec::new()),
            spans: Vec::new(),
            language: String::new(),
            truncated: false,
            total: 0,
            binary: false,
            scroll: UniformListScrollHandle::new(),
            cursor: 0,
            hscroll: 0.,
            max_cols: 0,
            focus: cx.focus_handle(),
            cancel,
            opened: Instant::now(),
            log,
        }
    }

    fn drain(&mut self, rx: &Receiver<CodeMsg>, cx: &mut Context<Self>) {
        for m in rx.try_iter() {
            match m {
                CodeMsg::Loaded { lines, spans, language, truncated, total, binary, read_ms, first_ms } => {
                    (self.log)(format!(
                        "visor: {} {} ({} lineas, {} KB{}{}); lectura {read_ms:.1} ms, primer resaltado {first_ms:.1} ms; listo para pintar a los {:.1} ms de abrir",
                        self.path,
                        language,
                        lines.len(),
                        total / 1024,
                        if truncated { ", truncado" } else { "" },
                        if binary { ", binario" } else { "" },
                        self.opened.elapsed().as_secs_f64() * 1000.
                    ));
                    self.max_cols = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
                    self.lines = lines;
                    self.spans = spans;
                    self.language = language;
                    self.truncated = truncated;
                    self.total = total;
                    self.binary = binary;
                    self.status = Status::Ready;
                }
                CodeMsg::Chunk(c) => self.spans.extend(c),
                CodeMsg::Done { ms } => (self.log)(format!("visor: resaltado completo en {ms:.0} ms ({} lineas)", self.lines.len())),
                CodeMsg::Error(e) => {
                    // Rutas enormes: se recorta el mensaje (cabecera y log).
                    let e = if e.chars().count() > 300 { format!("{}…", e.chars().take(300).collect::<String>()) } else { e };
                    (self.log)(format!("visor: error: {e}"));
                    self.status = Status::Error(e);
                }
            }
        }
        cx.notify();
    }
}

/// Ancho aproximado de una columna del texto del visor (JetBrains Mono 13 px) y salto de las flechas/AvPág.
const COL_W: f32 = 7.9;
const PAGE_LINES: usize = 30;
const H_STEP: f32 = 40.;

impl CodeView {
    fn max_hscroll(&self) -> f32 {
        (self.max_cols as f32 * COL_W - 200.).max(0.)
    }

    /// Teclado básico del visor: flechas, AvPág/RePág, Inicio/Fin (Ctrl+Inicio/Fin = principio/final del archivo).
    /// Devuelve `true` si la tecla se atendió.
    fn nav_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let m = &ev.keystroke.modifiers;
        if m.alt || m.platform || (m.control && !matches!(ev.keystroke.key.as_str(), "home" | "end")) {
            return false;
        }
        let n = self.lines.len();
        if n == 0 {
            return false;
        }
        let last = n - 1;
        let cur = self.cursor.min(last);
        match ev.keystroke.key.as_str() {
            "down" => self.cursor = (cur + 1).min(last),
            "up" => self.cursor = cur.saturating_sub(1),
            "pagedown" => self.cursor = (cur + PAGE_LINES).min(last),
            "pageup" => self.cursor = cur.saturating_sub(PAGE_LINES),
            "home" if m.control => {
                self.cursor = 0;
                self.hscroll = 0.;
            }
            "end" if m.control => self.cursor = last,
            "home" => self.hscroll = 0.,
            "end" => self.hscroll = self.max_hscroll(),
            "left" => self.hscroll = (self.hscroll - H_STEP).max(0.),
            "right" => self.hscroll = (self.hscroll + H_STEP).min(self.max_hscroll()),
            _ => return false,
        }
        self.scroll.scroll_to_item(self.cursor, ScrollStrategy::Nearest);
        cx.notify();
        true
    }
}

impl Drop for CodeView {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

/// Hilo de apertura: lee, trocea, resalta las primeras líneas, publica `Loaded` y sigue con el resto por tandas.
fn worker(root: &Root, path: &str, pool: &HelperPool, tx: &std::sync::mpsc::Sender<CodeMsg>, notify: &Arc<dyn Fn() + Send + Sync>, cancel: &AtomicBool) {
    let send = |m: CodeMsg| {
        let ok = tx.send(m).is_ok();
        if ok {
            notify();
        }
        ok
    };
    let t0 = Instant::now();
    let loaded = match viewer::load(root, path, pool) {
        Ok(l) => l,
        Err(e) => {
            send(CodeMsg::Error(e));
            return;
        }
    };
    let read_ms = t0.elapsed().as_secs_f64() * 1000.;
    if loaded.binary {
        send(CodeMsg::Loaded { lines: Arc::new(Vec::new()), spans: Vec::new(), language: String::new(), truncated: loaded.truncated, total: loaded.total, binary: true, read_ms, first_ms: 0. });
        return;
    }
    let lines = Arc::new(viewer::split_lines(&loaded.text));
    drop(loaded.text);
    let t1 = Instant::now();
    let mut hl = viewer::Highlighter::new(path, lines.first().map_or("", |s| s.as_str()));
    let first: Vec<Vec<Span>> = lines.iter().take(FIRST_CHUNK).map(|l| hl.line(l)).collect();
    let first_ms = t1.elapsed().as_secs_f64() * 1000.;
    let mut done = first.len();
    if !send(CodeMsg::Loaded { lines: lines.clone(), spans: first, language: hl.language.clone(), truncated: loaded.truncated, total: loaded.total, binary: false, read_ms, first_ms }) {
        return;
    }
    while done < lines.len() {
        if cancel.load(Ordering::SeqCst) {
            return;
        }
        let end = (done + CHUNK).min(lines.len());
        let c: Vec<Vec<Span>> = lines[done..end].iter().map(|l| hl.line(l)).collect();
        done = end;
        if !send(CodeMsg::Chunk(c)) {
            return;
        }
    }
    send(CodeMsg::Done { ms: t1.elapsed().as_secs_f64() * 1000. });
}

impl Render for CodeView {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = self.path.rsplit(['/', '\\']).next().unwrap_or(&self.path).to_string();
        let mut info = String::new();
        if matches!(self.status, Status::Ready) && !self.binary {
            info = format!("{} · {} líneas", self.language, self.lines.len());
        }
        let n = if matches!(self.status, Status::Ready) && !self.binary { self.lines.len() } else { 0 };
        let width_digits = self.lines.len().max(1).to_string().len().max(3);
        let gutter = GUTTER_W.max(width_digits as f32 * 8. + 16.);
        let hscroll = self.hscroll;
        let list = uniform_list(
            "codigo-lineas",
            n,
            cx.processor(move |this: &mut CodeView, range: std::ops::Range<usize>, _w: &mut Window, _cx: &mut Context<CodeView>| {
                range
                    .map(|i| {
                        let text: SharedString = this.lines[i].clone().into();
                        let hl: Vec<(std::ops::Range<usize>, HighlightStyle)> =
                            this.spans.get(i).map(|v| v.iter().map(|(r, c)| (r.clone(), HighlightStyle { color: Some(rgb(*c).into()), ..Default::default() })).collect()).unwrap_or_default();
                        div()
                            .h(px(LINE_H))
                            .w_full()
                            .flex()
                            .flex_row()
                            .items_center()
                            .child(div().w(px(gutter)).flex_none().pr_2().flex().justify_end().text_color(rgb(FG_DIM)).child((i + 1).to_string()))
                            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().child(div().relative().left(px(-hscroll)).child(StyledText::new(text).with_highlights(hl))))
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.scroll)
        .flex_1()
        .min_h_0();
        let body = match &self.status {
            Status::Loading => div().p_3().text_color(rgb(FG_DIM)).child("abriendo…").into_any_element(),
            Status::Error(e) => div().p_3().text_color(rgb(WARN)).child(e.clone()).into_any_element(),
            Status::Ready if self.binary => div().p_3().text_color(rgb(WARN)).child(format!("archivo binario ({} KB): no se muestra", self.total / 1024)).into_any_element(),
            Status::Ready => list.into_any_element(),
        };
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(BG))
            .border_r_1()
            .border_color(rgb(0x262626))
            .font_family(crate::fonts::terminal_family())
            .text_size(px(13.))
            .text_color(rgb(FG))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _w, cx| {
                if ev.keystroke.key == "escape" {
                    cx.emit(CodeEvent::ReturnFocus);
                    cx.stop_propagation();
                } else if this.nav_key(ev, cx) {
                    cx.stop_propagation();
                }
            }))
            // rueda horizontal / Shift+rueda: desplazamiento lateral (la vertical la atiende la lista)
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _w, cx| {
                let d = ev.delta.pixel_delta(px(LINE_H));
                let dx = if f32::from(d.x) != 0. { f32::from(d.x) } else if ev.modifiers.shift { f32::from(d.y) } else { 0. };
                if dx != 0. {
                    this.hscroll = (this.hscroll - dx).clamp(0., this.max_hscroll());
                    cx.notify();
                }
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _e: &MouseDownEvent, w, cx| this.focus.focus(w, cx)))
            .child(
                div()
                    .h(px(24.))
                    .flex_none()
                    .px_2()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .text_size(px(12.))
                    .text_color(rgb(FG_DIM))
                    .child(div().flex().flex_row().items_center().min_w_0().overflow_hidden().whitespace_nowrap().child(div().flex_none().text_color(rgb(FG)).child(name)).child(div().ml_2().flex_none().child(info)))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .flex_none()
                            .when(self.truncated, |d| {
                                d.child(div().mr_3().text_color(rgb(WARN)).child(format!("truncado: se muestran {} de {} KB", viewer::MAX_BYTES / 1024, self.total / 1024)))
                            })
                            .child(
                                div()
                                    .id("cerrar-visor")
                                    .px_1()
                                    .cursor_pointer()
                                    .hover(|s| s.text_color(rgb(FG)))
                                    .on_click(cx.listener(|_this, _e: &ClickEvent, _w, cx| cx.emit(CodeEvent::Close)))
                                    .child("×"),
                            ),
                    ),
            )
            .child(body)
    }
}
