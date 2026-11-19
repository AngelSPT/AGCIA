//! `TermView`: pinta una `TermSession` (rejilla de alacritty_terminal) y recibe teclado.
//!
//! - Entrada de texto por `EntityInputHandler` (registrado en cada paint): WM_CHAR/IME → `replace_text_in_range`.
//!   `on_key_down` solo atiende teclas especiales y atajos (ver `keys.rs`); si no, las teclas muertas y AltGr saldrían dobles.
//! - Arranque asíncrono: la vista se pinta sin sesión; `start()` (tras el primer frame) abre la ConPTY en un hilo y la
//!   entrega por canal. La salida de la PTY despierta a la UI por el camino de GPUI (tarea en primer plano + `cx.notify()`);
//!   no hay `RedrawWindow`/`InvalidateRect` propios (parche vsync S21).
//! - Pintado por filas sucias: `Term::damage()` indica qué filas cambiaron; solo esas se reconstruyen (runs de texto y fondos).
use crate::keys::{encode_key, is_text_key};
use agm_core::pty::{Command, Event};
use agm_core::session::TermSession;
use agm_core::term::Listener;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Term, TermDamage, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor};
use futures::StreamExt;
use gpui::*;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const FONT_FAMILY: &str = "Cascadia Mono";
pub const FONT_SIZE: f32 = 14.0;
const PAD: f32 = 4.0;

type Rgb3 = (u8, u8, u8);
pub const DEF_FG: Rgb3 = (0xcc, 0xcc, 0xcc);
pub const DEF_BG: Rgb3 = (0x0c, 0x0c, 0x0c);

/// Cómo abrir la sesión (lo aporta la app; el crate de UI no conoce wsl/tmux). Se ejecuta en un hilo de fondo.
pub type Opener = Box<dyn FnOnce(u16, u16, Arc<dyn Fn() + Send + Sync>) -> std::io::Result<TermSession> + Send>;

pub struct TermConfig {
    pub open: Opener,
    pub t_main: Instant,
    pub log: Arc<dyn Fn(String) + Send + Sync>,
    pub bench: Option<BenchSpec>,
}

/// Benchmark de latencia (NFR-2/3) con QPC interno (S22): inyecta `n` teclas y mide tecla → eco en pantalla.
pub struct BenchSpec {
    pub n: usize,
    /// Silencio de salida requerido antes de empezar (claude pinta durante unos segundos).
    pub quiet_ms: u64,
    pub done: Box<dyn FnOnce(BenchResult) + Send>,
}
#[derive(Default, Debug)]
pub struct BenchResult {
    /// tecla → eco presente en la rejilla, pintado y siguiente frame (t0 → t2p), ms. NFR-3 (extremo a extremo interno).
    pub total_ms: Vec<f64>,
    /// tecla → el `read()` de la PTY entrega el eco (tramo ConPTY+WSL+tmux+claude), ms.
    pub pty_ms: Vec<f64>,
    /// parte de la app: total - pty (entrada→write + eco leído→parseado→pintado→siguiente frame), ms. NFR-2.
    pub app_ms: Vec<f64>,
    pub timeouts: usize,
    pub note: String,
}

enum Msg {
    Wake,
    Opened(std::io::Result<TermSession>),
}

#[derive(Default)]
struct Layout {
    origin: Point<Pixels>,
    cell_w: f32,
    cell_h: f32,
    cols: u16,
    rows: u16,
}

struct Run {
    col: usize,
    text: String,
    fg: Hsla,
    bold: bool,
    italic: bool,
    ul: bool,
    strike: bool,
    wide: bool,
}
#[derive(Default)]
struct RowData {
    runs: Vec<Run>,
    /// (col inicial, col final exclusivo, color)
    bgs: Vec<(usize, usize, Hsla)>,
}
#[derive(Default)]
struct RowCache {
    rows: Vec<RowData>,
    offset: i32,
    force_full: bool,
    /// filas reconstruidas en el último paint (diagnóstico/tests)
    rebuilt_last: usize,
}

#[derive(Default)]
struct Probe {
    armed: bool,
    ch: char,
    t0: Option<Instant>,
    t1: Option<Instant>,
    t2: Option<Instant>,
    t2p: Option<Instant>,
}

pub struct TermView {
    slot: Arc<Mutex<Option<TermSession>>>,
    layout: Arc<Mutex<Layout>>,
    cache: Arc<Mutex<RowCache>>,
    probe: Arc<Mutex<Probe>>,
    status: Arc<Mutex<String>>,
    focus: FocusHandle,
    font: Font,
    metrics: Option<(f32, f32)>,
    /// texto en composición IME; se envía a la PTY solo al confirmarse
    preedit: String,
    /// Ctrl+Espacio: el WM_CHAR ' ' posterior se descarta (ya se envió NUL en keydown)
    swallow_space: bool,
    focused: bool,
    cfg: Option<TermConfig>,
    bench: Option<BenchSpec>,
    start_dims: (u16, u16),
    log: Option<Arc<dyn Fn(String) + Send + Sync>>,
    t_main: Instant,
}

impl TermView {
    pub fn new(cfg: TermConfig, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        cx.observe_window_activation(window, |this, window, cx| this.sync_focus(window, cx)).detach();
        cx.on_focus_in(&focus, window, |this, window, cx| this.sync_focus(window, cx)).detach();
        cx.on_focus_out(&focus, window, |this, _e, window, cx| this.sync_focus(window, cx)).detach();
        TermView {
            slot: Arc::new(Mutex::new(None)),
            layout: Arc::new(Mutex::new(Layout { cell_w: 8., cell_h: 16., ..Default::default() })),
            cache: Arc::new(Mutex::new(RowCache { force_full: true, ..Default::default() })),
            probe: Arc::new(Mutex::new(Probe::default())),
            status: Arc::new(Mutex::new(String::new())),
            focus,
            font: font(FONT_FAMILY),
            metrics: None,
            preedit: String::new(),
            swallow_space: false,
            focused: false,
            t_main: cfg.t_main,
            log: Some(cfg.log.clone()),
            cfg: Some(cfg),
            bench: None,
            start_dims: (0, 0),
        }
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    fn log(&self, s: String) {
        if let Some(l) = &self.log {
            l(s);
        }
    }
    fn ms(&self) -> f64 {
        self.t_main.elapsed().as_secs_f64() * 1000.
    }

    /// Abre la sesión en un hilo de fondo. Se llama tras el primer frame (la ConPTY nunca se crea antes).
    pub fn start(&mut self, cx: &mut Context<Self>) {
        let Some(cfg) = self.cfg.take() else { return };
        let (cols, rows) = {
            let l = self.layout.lock().unwrap();
            if l.cols == 0 { (120, 30) } else { (l.cols, l.rows) }
        };
        self.start_dims = (cols, rows);
        *self.status.lock().unwrap() = "Iniciando…".into();
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<Msg>();
        let tx2 = tx.clone();
        let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let _ = tx2.unbounded_send(Msg::Wake);
        });
        self.log(format!("pty: apertura asincrona lanzada a {:.1} ms de main ({cols}x{rows}), tras el primer frame", self.ms()));
        let TermConfig { open, bench, .. } = cfg;
        self.bench = bench;
        std::thread::spawn(move || {
            let r = open(cols, rows, notify);
            let _ = tx.unbounded_send(Msg::Opened(r));
        });
        cx.spawn(async move |this, cx| {
            while let Some(m) = rx.next().await {
                if this.update(cx, |v, cx| v.on_msg(m, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn on_msg(&mut self, m: Msg, cx: &mut Context<Self>) {
        match m {
            Msg::Wake => {
                self.drain();
                cx.notify();
            }
            Msg::Opened(Ok(s)) => {
                self.log(format!("pty: abierta a {:.1} ms de main", self.ms()));
                *self.slot.lock().unwrap() = Some(s);
                self.status.lock().unwrap().clear();
                // el tamaño pudo cambiar mientras se abría
                let (cols, rows) = {
                    let l = self.layout.lock().unwrap();
                    (l.cols, l.rows)
                };
                if (cols, rows) != self.start_dims && cols > 0 {
                    if let Some(s) = self.slot.lock().unwrap().as_ref() {
                        s.send(Command::Resize { cols, rows });
                    }
                }
                self.cache.lock().unwrap().force_full = true;
                self.drain();
                if let Some(b) = self.bench.take() {
                    self.start_bench(b, cx);
                }
                self.sync_focus_now();
                cx.notify();
            }
            Msg::Opened(Err(e)) => {
                self.log(format!("pty: error al abrir: {e}"));
                *self.status.lock().unwrap() = format!("No se pudo abrir el terminal: {e}");
                cx.notify();
            }
        }
    }

    /// Vacía los eventos del core y hace ack ANTES de que el paint lea la rejilla (QA 04 obs. 2): la salida que llegue
    /// después genera un nuevo `Wakeup`.
    fn drain(&mut self) {
        let g = self.slot.lock().unwrap();
        let Some(s) = g.as_ref() else { return };
        while let Ok(ev) = s.events.try_recv() {
            if let Event::Exit(code) = ev {
                *self.status.lock().unwrap() = format!("[proceso terminado con código {code}]");
            }
        }
        s.ack_wakeup();
    }

    fn with_session<R>(&self, f: impl FnOnce(&TermSession) -> R) -> Option<R> {
        self.slot.lock().unwrap().as_ref().map(f)
    }
    fn mode(&self) -> TermMode {
        self.with_session(|s| *s.term.lock().unwrap().term.mode()).unwrap_or(TermMode::empty())
    }
    fn write(&self, d: &[u8]) {
        self.with_session(|s| s.write(d));
    }

    fn sync_focus(&mut self, window: &mut Window, _cx: &mut Context<Self>) {
        let f = window.is_window_active() && self.focus.is_focused(window);
        self.set_focused(f);
    }
    fn sync_focus_now(&mut self) {
        // tras abrir la sesión: si ya teníamos foco, avisar con DEC 1004 si la app lo pidió
        let f = self.focused;
        self.focused = !f;
        self.set_focused(f);
    }
    /// Foco de ventana/panel; con DEC 1004 activo envía ESC[I / ESC[O.
    fn set_focused(&mut self, f: bool) {
        if self.focused == f {
            return;
        }
        self.focused = f;
        if self.mode().contains(TermMode::FOCUS_IN_OUT) {
            self.write(if f { b"\x1b[I" } else { b"\x1b[O" });
        }
    }

    fn scroll_bottom(&self) {
        self.with_session(|s| {
            let mut ts = s.term.lock().unwrap();
            if ts.term.grid().display_offset() != 0 {
                ts.term.scroll_display(Scroll::Bottom);
            }
        });
    }

    // ------------------------------------------------------------ entrada
    fn on_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        if ks.modifiers.control && ks.modifiers.shift && ks.key == "v" {
            if let Some(t) = cx.read_from_clipboard().and_then(|c| c.text()) {
                self.paste_text(&t);
            }
            return;
        }
        if is_text_key(ks) {
            return; // llega por replace_text_in_range (WM_CHAR / IME)
        }
        if ks.key == "space" && ks.modifiers.control {
            self.swallow_space = true;
        }
        if let Some(b) = encode_key(ks, self.mode()) {
            self.scroll_bottom();
            self.write(&b);
        }
    }

    /// Texto confirmado por el sistema (tecla muerta compuesta, AltGr, carácter normal, resultado de IME).
    fn input_text(&mut self, text: &str) {
        self.preedit.clear();
        if text.is_empty() {
            return;
        }
        if text == " " && std::mem::take(&mut self.swallow_space) {
            return;
        }
        self.swallow_space = false;
        self.scroll_bottom();
        self.write(text.as_bytes());
    }

    /// Pegado entre corchetes (DEC 2004) si la app lo pidió; si no, texto plano con CR.
    fn paste_text(&self, text: &str) {
        let t = text.replace("\r\n", "\r").replace('\n', "\r");
        if self.mode().contains(TermMode::BRACKETED_PASTE) {
            let mut v = b"\x1b[200~".to_vec();
            v.extend_from_slice(t.replace('\x1b', "").as_bytes());
            v.extend_from_slice(b"\x1b[201~");
            self.write(&v);
        } else {
            self.write(t.as_bytes());
        }
    }

    fn cell_at(&self, pos: Point<Pixels>) -> (usize, usize) {
        let l = self.layout.lock().unwrap();
        let x = ((f32::from(pos.x - l.origin.x) - PAD) / l.cell_w).floor().max(0.) as usize;
        let y = ((f32::from(pos.y - l.origin.y) - PAD) / l.cell_h).floor().max(0.) as usize;
        (x.min((l.cols as usize).saturating_sub(1)), y.min((l.rows as usize).saturating_sub(1)))
    }

    /// Informe de ratón SGR/X10. `kind`: 0 down, 1 up, 2 move, 3 wheel. true si lo consumió el modo ratón.
    fn mouse_report(&self, kind: u8, button: Option<MouseButton>, pos: Point<Pixels>, m: &Modifiers, wheel_up: bool) -> bool {
        let mode = self.mode();
        if !mode.intersects(TermMode::MOUSE_MODE) {
            return false;
        }
        if kind == 2 && !(mode.contains(TermMode::MOUSE_MOTION) || (mode.contains(TermMode::MOUSE_DRAG) && button.is_some())) {
            return true;
        }
        let (x, y) = self.cell_at(pos);
        let mut b: u32 = match (kind, button) {
            (3, _) => if wheel_up { 64 } else { 65 },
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
                self.write(&[0x1b, b'[', b'M', (32 + b) as u8, (33 + x) as u8, (33 + y) as u8]);
            }
        }
        true
    }

    fn scroll_wheel(&self, lines: i32, pos: Point<Pixels>, m: &Modifiers) {
        if lines == 0 {
            return;
        }
        let up = lines > 0;
        for _ in 0..lines.abs() {
            if self.mouse_report(3, None, pos, m, up) {
                continue;
            }
            let mode = self.mode();
            if mode.contains(TermMode::ALT_SCREEN) && mode.contains(TermMode::ALTERNATE_SCROLL) {
                self.write(if up { b"\x1b[A" } else { b"\x1b[B" });
            } else {
                self.with_session(|s| s.term.lock().unwrap().term.scroll_display(Scroll::Delta(if up { 1 } else { -1 })));
            }
        }
    }

    // ------------------------------------------------------------ bench de latencia
    fn start_bench(&mut self, b: BenchSpec, cx: &mut Context<Self>) {
        let BenchSpec { n, quiet_ms, done } = b;
        cx.spawn(async move |this, cx| {
            let exec = cx.background_executor().clone();
            let t_wait = Instant::now();
            let mut res = BenchResult::default();
            // 1. contenido + silencio
            loop {
                exec.timer(Duration::from_millis(100)).await;
                let ready = this.update(cx, |v, _| v.quiet_for(quiet_ms)).unwrap_or(false);
                if ready || t_wait.elapsed() > Duration::from_secs(120) {
                    if !ready {
                        res.note = "no se alcanzó silencio de salida en 120 s".into();
                    }
                    break;
                }
            }
            exec.timer(Duration::from_millis(500)).await;
            // 2. n teclas
            let letters = b"abcdefghijklmnopqrstuvwxyz";
            let mut seed = 12345u64;
            let mut consecutive_fail = 0;
            for i in 0..n {
                let ch = letters[i % 26] as char;
                let ok = this
                    .update(cx, |v, _| {
                        *v.probe.lock().unwrap() = Probe { armed: true, ch, t0: Some(Instant::now()), ..Default::default() };
                        v.input_text(&ch.to_string());
                    })
                    .is_ok();
                if !ok {
                    return;
                }
                let t_start = Instant::now();
                loop {
                    exec.timer(Duration::from_millis(1)).await;
                    let fin = this.update(cx, |v, _| v.probe.lock().unwrap().t2p.is_some()).unwrap_or(true);
                    if fin || t_start.elapsed() > Duration::from_secs(1) {
                        break;
                    }
                }
                let _ = this.update(cx, |v, _| {
                    let mut p = v.probe.lock().unwrap();
                    p.armed = false;
                    match (p.t0, p.t1, p.t2p) {
                        (Some(t0), Some(t1), Some(t2p)) => {
                            let ms = |a: Instant, b: Instant| b.saturating_duration_since(a).as_secs_f64() * 1000.;
                            let (tot, pty) = (ms(t0, t2p), ms(t0, t1));
                            res.total_ms.push(tot);
                            res.pty_ms.push(pty);
                            res.app_ms.push(tot - pty);
                            consecutive_fail = 0;
                        }
                        _ => {
                            res.timeouts += 1;
                            consecutive_fail += 1;
                        }
                    }
                    drop(p);
                    v.write(b"\x7f"); // borrar la tecla de prueba
                });
                if consecutive_fail >= 20 && res.total_ms.is_empty() {
                    res.note = "20 timeouts seguidos sin ninguna muestra".into();
                    break;
                }
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                exec.timer(Duration::from_millis(120 + (seed >> 58))).await; // jitter para no sincronizar con vsync
            }
            done(res);
            let _ = cx.update(|cx| cx.quit());
        })
        .detach();
    }

    fn quiet_for(&self, ms: u64) -> bool {
        self.with_session(|s| {
            s.last_output_at().is_some_and(|t| t.elapsed() >= Duration::from_millis(ms))
                && s.screen_text().chars().any(|c| !c.is_whitespace())
        })
        .unwrap_or(false)
    }
}

// ------------------------------------------------------------------ render
fn measure(window: &mut Window, font: &Font) -> (f32, f32) {
    let ts = window.text_system();
    let fid = ts.resolve_font(font);
    let fsize = px(FONT_SIZE);
    let w = ts.advance(fid, fsize, 'M').map(|s| f32::from(s.width)).unwrap_or(8.4);
    let h = f32::from(ts.ascent(fid, fsize) + ts.descent(fid, fsize).abs());
    (w, h.ceil().max(8.))
}

impl Render for TermView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (cw, ch) = *self.metrics.get_or_insert_with(|| measure(window, &self.font));
        {
            let mut l = self.layout.lock().unwrap();
            l.cell_w = cw;
            l.cell_h = ch;
        }
        let (slot, slot2) = (self.slot.clone(), self.slot.clone());
        let (layout, layout2) = (self.layout.clone(), self.layout.clone());
        let (cache, cache2) = (self.cache.clone(), self.cache.clone());
        let probe = self.probe.clone();
        let status = self.status.lock().unwrap().clone();
        let preedit = self.preedit.clone();
        let focused = self.focused;
        let font = self.font.clone();
        let focus_in = self.focus.clone();
        let ent = cx.entity();
        div()
            .id("term")
            .size_full()
            .bg(rgb_h(DEF_BG))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _w, cx| this.on_key(ev, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, w, cx| {
                    this.focus.focus(w, cx);
                    this.mouse_report(0, Some(MouseButton::Left), ev.position, &ev.modifiers, false);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &MouseDownEvent, _w, _cx| {
                    this.mouse_report(0, Some(MouseButton::Right), ev.position, &ev.modifiers, false);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseUpEvent, _w, _cx| {
                    this.mouse_report(1, Some(MouseButton::Left), ev.position, &ev.modifiers, false);
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _w, _cx| {
                this.mouse_report(2, ev.pressed_button, ev.position, &ev.modifiers, false);
            }))
            .on_scroll(cx.listener(move |this, ev: &ScrollEvent, _w, cx| {
                let d = ev.delta.pixel_delta(px(ch));
                let lines = (f32::from(d.y) / ch).round() as i32;
                let lines = if lines == 0 && f32::from(d.y).abs() > 0.5 { f32::from(d.y).signum() as i32 } else { lines };
                this.scroll_wheel(lines, ev.position, &ev.modifiers);
                cx.notify();
            }))
            .child(
                canvas(
                    move |b, _w, _c| {
                        let cols = (((f32::from(b.size.width) - 2. * PAD) / cw).floor() as i32).clamp(1, 32767) as u16;
                        let rows = (((f32::from(b.size.height) - 2. * PAD) / ch).floor() as i32).clamp(1, 32767) as u16;
                        let changed = {
                            let mut l = layout.lock().unwrap();
                            l.origin = b.origin;
                            let c = (l.cols, l.rows) != (cols, rows);
                            l.cols = cols;
                            l.rows = rows;
                            c
                        };
                        if changed {
                            if let Some(s) = slot.lock().unwrap().as_ref() {
                                s.send(Command::Resize { cols, rows });
                            }
                            cache.lock().unwrap().force_full = true;
                        }
                        b
                    },
                    move |b, _s, w, c| {
                        paint(&slot2, &layout2, &cache2, &probe, &status, &preedit, focused, b, &font, cw, ch, w, c);
                        w.handle_input(&focus_in, ElementInputHandler::new(b, ent.clone()), c);
                    },
                )
                .size_full(),
            )
    }
}

#[allow(clippy::too_many_arguments)]
fn paint(
    slot: &Mutex<Option<TermSession>>,
    layout: &Mutex<Layout>,
    cache: &Mutex<RowCache>,
    probe: &Arc<Mutex<Probe>>,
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
    let origin = bounds.origin + point(px(PAD), px(PAD));
    window.paint_quad(fill(bounds, rgb_h(DEF_BG)));
    let fsize = px(FONT_SIZE);
    let guard = slot.lock().unwrap();
    let Some(sess) = guard.as_ref() else {
        if !status.is_empty() {
            let run = TextRun { len: status.len(), font: font_base.clone(), color: rgb_h((0x88, 0x88, 0x88)), background_color: None, underline: None, strikethrough: None };
            let line = window.text_system().shape_line(status.to_string().into(), fsize, &[run], None);
            let _ = line.paint(origin, px(ch), TextAlign::Left, None, window, cx);
        }
        return;
    };

    // --- snapshot bajo el lock: solo las filas sucias se reconstruyen
    let mut cursor: Option<(usize, usize, CursorShape, char)> = None;
    let (cur_row, cur_col);
    let mut echo_seen = false;
    {
        let mut ts = sess.term.lock().unwrap();
        ts.poll_sync();
        let term = &mut ts.term;
        let nrows = term.screen_lines();
        let ncols = term.columns();
        let off = term.grid().display_offset() as i32;
        let mut c = cache.lock().unwrap();
        let full = c.force_full || c.offset != off || c.rows.len() != nrows;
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
        term.reset_damage();
        c.force_full = false;
        c.offset = off;
        c.rebuilt_last = dirty.len();
        for r in dirty {
            let row = build_row(term, r, off, ncols);
            c.rows[r] = row;
        }
        drop(c);
        let cp = term.grid().cursor.point;
        cur_row = (cp.line.0 + off).max(0) as usize;
        cur_col = cp.column.0;
        let show = term.mode().contains(TermMode::SHOW_CURSOR) && off == 0;
        let shape = term.cursor_style().shape;
        if show && shape != CursorShape::Hidden && cur_row < nrows && cur_col < ncols {
            let cell_c = term.grid()[Line(cp.line.0)][Column(cur_col)].c;
            cursor = Some((cur_row, cur_col, shape, cell_c));
        }
        let pr = probe.lock().unwrap();
        if pr.armed && pr.t2.is_none() {
            echo_seen = echo_in_grid(term, pr.ch, nrows, ncols);
        }
    }

    let c = cache.lock().unwrap();
    // fondos
    for (row, rd) in c.rows.iter().enumerate() {
        for (c0, c1, color) in &rd.bgs {
            let b = Bounds::new(
                point(origin.x + px(*c0 as f32 * cw), origin.y + px(row as f32 * ch)),
                size(px((*c1 - *c0) as f32 * cw), px(ch)),
            );
            window.paint_quad(fill(b, *color));
        }
    }
    // texto
    for (row, rd) in c.rows.iter().enumerate() {
        for r in &rd.runs {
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
                underline: r.ul.then(|| UnderlineStyle { thickness: px(1.), color: Some(r.fg), wavy: false }),
                strikethrough: r.strike.then(|| StrikethroughStyle { thickness: px(1.), color: Some(r.fg) }),
            };
            let fw = if r.wide { px(cw * 2.) } else { px(cw) };
            let line = window.text_system().shape_line(r.text.clone().into(), fsize, &[run], Some(fw));
            let p = point(origin.x + px(r.col as f32 * cw), origin.y + px(row as f32 * ch));
            let _ = line.paint(p, px(ch), TextAlign::Left, None, window, cx);
        }
    }
    drop(c);
    // cursor
    if let Some((row, col, shape, cell_c)) = cursor {
        let b = Bounds::new(point(origin.x + px(col as f32 * cw), origin.y + px(row as f32 * ch)), size(px(cw), px(ch)));
        let cc = rgb_h(DEF_FG);
        if !focused {
            window.paint_quad(outline(b, cc, BorderStyle::Solid));
        } else {
            match shape {
                CursorShape::Underline => window.paint_quad(fill(Bounds::new(point(b.origin.x, b.origin.y + px(ch - 2.)), size(px(cw), px(2.))), cc)),
                CursorShape::Beam => window.paint_quad(fill(Bounds::new(b.origin, size(px(2.), px(ch))), cc)),
                CursorShape::HollowBlock => window.paint_quad(outline(b, cc, BorderStyle::Solid)),
                _ => {
                    window.paint_quad(fill(b, cc));
                    if cell_c != ' ' && cell_c != '\0' {
                        let s = cell_c.to_string();
                        let run = TextRun { len: s.len(), font: font_base.clone(), color: rgb_h(DEF_BG), background_color: None, underline: None, strikethrough: None };
                        let line = window.text_system().shape_line(s.into(), fsize, &[run], Some(px(cw)));
                        let _ = line.paint(b.origin, px(ch), TextAlign::Left, None, window, cx);
                    }
                }
            }
        }
    }
    // composición IME: texto marcado subrayado en la celda del cursor
    if !preedit.is_empty() {
        let fg = rgb_h(DEF_FG);
        let n = preedit.chars().count();
        let p = point(origin.x + px(cur_col as f32 * cw), origin.y + px(cur_row as f32 * ch));
        window.paint_quad(fill(Bounds::new(p, size(px(n as f32 * cw), px(ch))), rgb_h(DEF_BG)));
        let run = TextRun {
            len: preedit.len(),
            font: font_base.clone(),
            color: fg,
            background_color: None,
            underline: Some(UnderlineStyle { thickness: px(1.), color: Some(fg), wavy: false }),
            strikethrough: None,
        };
        let line = window.text_system().shape_line(preedit.to_string().into(), fsize, &[run], None);
        let _ = line.paint(p, px(ch), TextAlign::Left, None, window, cx);
    }
    if !status.is_empty() {
        // p. ej. "[proceso terminado con código N]" en la última fila
        let rows = layout.lock().unwrap().rows as f32;
        let run = TextRun { len: status.len(), font: font_base.clone(), color: rgb_h((0xe7, 0x48, 0x56)), background_color: None, underline: None, strikethrough: None };
        let line = window.text_system().shape_line(status.to_string().into(), fsize, &[run], None);
        let _ = line.paint(point(origin.x, origin.y + px((rows - 1.).max(0.) * ch)), px(ch), TextAlign::Left, None, window, cx);
    }

    // --- sonda de latencia: el eco ya está en este frame
    if echo_seen {
        let mut pr = probe.lock().unwrap();
        if pr.armed && pr.t2.is_none() {
            pr.t1 = sess.last_output_at();
            pr.t2 = Some(Instant::now());
            drop(pr);
            let p2 = probe.clone();
            // los callbacks de on_next_frame corren al inicio del siguiente tick: aproximación a Present
            window.on_next_frame(move |_, _| {
                let mut p = p2.lock().unwrap();
                if p.armed && p.t2p.is_none() {
                    p.t2p = Some(Instant::now());
                }
            });
        }
    }
}

/// ¿Está el eco de la tecla `ch` en la rejilla? Caja de entrada de claude (`>`/`❯`, espacio, tecla) o,
/// en un shell, la celda a la izquierda del cursor.
fn echo_in_grid(term: &Term<Listener>, ch: char, nrows: usize, ncols: usize) -> bool {
    let g = term.grid();
    let cp = g.cursor.point;
    for l in 0..nrows as i32 {
        let row = &g[Line(l)];
        for c in 0..ncols.saturating_sub(2) {
            let a = row[Column(c)].c;
            let b = row[Column(c + 1)].c;
            if (a == '>' || a == '\u{276f}') && (b == ' ' || b == '\u{a0}') && row[Column(c + 2)].c == ch {
                return true;
            }
        }
    }
    cp.column.0 > 0 && g[cp.line][Column(cp.column.0 - 1)].c == ch
}

fn build_row(term: &Term<Listener>, r: usize, off: i32, ncols: usize) -> RowData {
    let line = &term.grid()[Line(r as i32 - off)];
    let colors = term.colors();
    let mut rd = RowData::default();
    for col in 0..ncols {
        let cell = &line[Column(col)];
        let fl = cell.flags;
        if fl.contains(Flags::WIDE_CHAR_SPACER) || fl.contains(Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        let mut fg = resolve(cell.fg, colors, true, fl.contains(Flags::BOLD) && !fl.contains(Flags::DIM));
        let mut bg = resolve(cell.bg, colors, false, false);
        if fl.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if fl.contains(Flags::DIM) {
            fg = (fg.0 * 2 / 3, fg.1 * 2 / 3, fg.2 * 2 / 3);
        }
        let wide = fl.contains(Flags::WIDE_CHAR);
        if bg != DEF_BG {
            let w = if wide { 2 } else { 1 };
            let bh = rgb_h(bg);
            match rd.bgs.last_mut() {
                Some(l) if l.1 == col && l.2 == bh => l.1 += w,
                _ => rd.bgs.push((col, col + w, bh)),
            }
        }
        let ch = if fl.contains(Flags::HIDDEN) { ' ' } else { cell.c };
        if ch == ' ' || ch == '\0' {
            continue;
        }
        let fgh = rgb_h(fg);
        let bold = fl.contains(Flags::BOLD);
        let italic = fl.contains(Flags::ITALIC);
        let ul = fl.intersects(Flags::ALL_UNDERLINES);
        let strike = fl.contains(Flags::STRIKEOUT);
        let mut text = String::new();
        text.push(ch);
        if let Some(z) = cell.zerowidth() {
            text.extend(z.iter());
        }
        let can_join = !wide
            && rd.runs.last().is_some_and(|r| {
                !r.wide && r.fg == fgh && r.bold == bold && r.italic == italic && r.ul == ul && r.strike == strike && r.col + r.text.chars().count() == col
            });
        if can_join {
            rd.runs.last_mut().unwrap().text.push_str(&text);
        } else {
            rd.runs.push(Run { col, text, fg: fgh, bold, italic, ul, strike, wide });
        }
    }
    rd
}

// ------------------------------------------------------------------ colores
const ANSI: [Rgb3; 16] = [
    (0x0c, 0x0c, 0x0c), (0xc5, 0x0f, 0x1f), (0x13, 0xa1, 0x0e), (0xc1, 0x9c, 0x00),
    (0x00, 0x37, 0xda), (0x88, 0x17, 0x98), (0x3a, 0x96, 0xdd), (0xcc, 0xcc, 0xcc),
    (0x76, 0x76, 0x76), (0xe7, 0x48, 0x56), (0x16, 0xc6, 0x0c), (0xf9, 0xf1, 0xa5),
    (0x3b, 0x78, 0xff), (0xb4, 0x00, 0x9e), (0x61, 0xd6, 0xd6), (0xf2, 0xf2, 0xf2),
];
fn indexed(i: usize) -> Rgb3 {
    if i < 16 {
        ANSI[i]
    } else if i < 232 {
        let n = i - 16;
        let f = |v: usize| if v == 0 { 0 } else { (55 + v * 40) as u8 };
        (f(n / 36), f((n / 6) % 6), f(n % 6))
    } else {
        let v = (8 + (i - 232) * 10) as u8;
        (v, v, v)
    }
}
fn resolve(c: Color, colors: &alacritty_terminal::term::color::Colors, fg: bool, bold: bool) -> Rgb3 {
    match c {
        Color::Spec(r) => (r.r, r.g, r.b),
        Color::Indexed(i) => {
            let i = i as usize;
            if let Some(r) = colors[i] {
                return (r.r, r.g, r.b);
            }
            if bold && i < 8 && fg { indexed(i + 8) } else { indexed(i) }
        }
        Color::Named(n) => {
            let idx = n as usize;
            if let Some(r) = colors[idx] {
                return (r.r, r.g, r.b);
            }
            match n {
                NamedColor::Foreground | NamedColor::BrightForeground => DEF_FG,
                NamedColor::Background => DEF_BG,
                NamedColor::DimForeground => (0x88, 0x88, 0x88),
                NamedColor::Cursor => DEF_FG,
                _ if idx < 16 => {
                    if bold && idx < 8 && fg { ANSI[idx + 8] } else { ANSI[idx] }
                }
                _ if (259..=266).contains(&idx) => {
                    let b = ANSI[idx - 259];
                    (b.0 * 2 / 3, b.1 * 2 / 3, b.2 * 2 / 3)
                }
                _ => DEF_FG,
            }
        }
    }
}
pub fn rgb_h(c: Rgb3) -> Hsla {
    Rgba { r: c.0 as f32 / 255., g: c.1 as f32 / 255., b: c.2 as f32 / 255., a: 1.0 }.into()
}

// ------------------------------------------------------------------ entrada de texto (WM_CHAR / IME)
fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

impl EntityInputHandler for TermView {
    fn text_for_range(&mut self, _r: std::ops::Range<usize>, adj: &mut Option<std::ops::Range<usize>>, _w: &mut Window, _cx: &mut Context<Self>) -> Option<String> {
        *adj = None;
        None
    }

    fn selected_text_range(&mut self, _ignore: bool, _w: &mut Window, _cx: &mut Context<Self>) -> Option<UTF16Selection> {
        let n = utf16_len(&self.preedit);
        Some(UTF16Selection { range: n..n, reversed: false })
    }

    fn marked_text_range(&self, _w: &mut Window, _cx: &mut Context<Self>) -> Option<std::ops::Range<usize>> {
        if self.preedit.is_empty() { None } else { Some(0..utf16_len(&self.preedit)) }
    }

    fn unmark_text(&mut self, _w: &mut Window, cx: &mut Context<Self>) {
        self.preedit.clear();
        cx.notify();
    }

    fn replace_text_in_range(&mut self, _r: Option<std::ops::Range<usize>>, text: &str, _w: &mut Window, cx: &mut Context<Self>) {
        let had_preedit = !self.preedit.is_empty();
        self.input_text(text);
        if had_preedit {
            cx.notify(); // solo hay que repintar si desaparece el texto en composición
        }
    }

    fn replace_and_mark_text_in_range(&mut self, _r: Option<std::ops::Range<usize>>, new_text: &str, _sel: Option<std::ops::Range<usize>>, _w: &mut Window, cx: &mut Context<Self>) {
        self.preedit = new_text.to_string();
        cx.notify();
    }

    fn bounds_for_range(&mut self, _r: std::ops::Range<usize>, _eb: Bounds<Pixels>, _w: &mut Window, _cx: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let (row, col) = self
            .with_session(|s| {
                let c = s.term.lock().unwrap().term.grid().cursor.point;
                (c.line.0.max(0) as usize, c.column.0)
            })
            .unwrap_or((0, 0));
        let l = self.layout.lock().unwrap();
        Some(Bounds::new(
            point(l.origin.x + px(PAD + col as f32 * l.cell_w), l.origin.y + px(PAD + row as f32 * l.cell_h)),
            size(px(l.cell_w), px(l.cell_h)),
        ))
    }

    fn character_index_for_point(&mut self, _p: Point<Pixels>, _w: &mut Window, _cx: &mut Context<Self>) -> Option<usize> {
        None
    }
}
