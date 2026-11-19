//! Widget de terminal propio: estado compartido (alacritty_terminal) + render por canvas + entrada.
use crate::pty::{self, PtyIo, Route, Spec};
use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point as GPoint, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Processor};
use gpui::*;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub const FONT_FAMILY: &str = "Cascadia Mono";
pub const FONT_SIZE: f32 = 14.0;
const PAD: f32 = 4.0;

#[derive(Clone, Copy)]
pub struct TSize {
    pub cols: usize,
    pub rows: usize,
}
impl Dimensions for TSize {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

/// Puente PTY ⇄ Term: guarda respuestas que el Term genera antes de que exista la PTY.
#[derive(Default)]
pub struct PtyHandle {
    pty: Mutex<Option<Arc<dyn PtyIo>>>,
    pending: Mutex<Vec<u8>>,
}
impl PtyHandle {
    pub fn write(&self, d: &[u8]) {
        if let Ok(dir) = std::env::var("AGM_TRACE") {
            use std::io::Write as _;
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(format!("{dir}\\trace-in.bin")) {
                let _ = f.write_all(d);
            }
        }
        let g = self.pty.lock().unwrap();
        match &*g {
            Some(p) => p.write(d),
            None => self.pending.lock().unwrap().extend_from_slice(d),
        }
    }
    fn set(&self, p: Arc<dyn PtyIo>) {
        let mut g = self.pty.lock().unwrap();
        let pend = std::mem::take(&mut *self.pending.lock().unwrap());
        if !pend.is_empty() {
            p.write(&pend);
        }
        *g = Some(p);
    }
    pub fn get(&self) -> Option<Arc<dyn PtyIo>> {
        self.pty.lock().unwrap().clone()
    }
}

#[derive(Clone)]
pub struct Listener {
    h: Arc<PtyHandle>,
}
impl EventListener for Listener {
    fn send_event(&self, e: Event) {
        match e {
            Event::PtyWrite(s) => {
                // ConPTY espera un DA1 al estilo xterm/Windows Terminal; alacritty responde "?6c"
                if s == "\x1b[?6c" {
                    self.h.write(b"\x1b[?61;4;6;7;14;21;22;23;24;28;32;42c");
                } else {
                    self.h.write(s.as_bytes())
                }
            }
            Event::ColorRequest(i, f) => {
                // respuesta a OSC 10/11/4: usar la paleta por defecto
                let c = default_rgb(i);
                self.h.write(f(alacritty_terminal::vte::ansi::Rgb { r: c.0, g: c.1, b: c.2 }).as_bytes());
            }
            Event::TextAreaSizeRequest(f) => {
                let _ = f;
            }
            _ => {}
        }
    }
}

pub struct Inner {
    pub term: Term<Listener>,
    pub parser: Processor,
}

#[derive(Default)]
pub struct Probe {
    pub armed: bool,
    pub ch: u8,
    /// 0: la celda a la izquierda del cursor es `ch` (shell); 1: fila "❯ <ch>" (caja de entrada de claude)
    pub mode: u8,
    pub t0: Option<Instant>,
    pub t1: Option<Instant>,
    pub target_version: u64,
    /// instante en que el eco ya está parseado en la rejilla (t1 -> parseado)
    pub t_parsed: Option<Instant>,
    /// t2r: fin de la construcción de escena (CPU) del frame que contiene el eco
    pub t2: Option<Instant>,
    /// t2p: entrada del callback on_next_frame pedido en ese paint (inicio del frame siguiente)
    pub t2p: Option<Instant>,
}

/// Registro de throughput: marcador de fin detectado en la salida + tiempos de frame.
#[derive(Default)]
pub struct Tput {
    pub active: bool,
    pub marker: Vec<u8>,
    pub tail: Vec<u8>,
    pub bytes: u64,
    pub t_marker: Option<Instant>,
    pub target_version: u64,
    pub t_end: Option<Instant>,
    pub frames: Vec<Instant>,
}

pub struct Layout {
    pub origin: Point<Pixels>,
    pub cell_w: f32,
    pub cell_h: f32,
}

pub struct SpawnCfg {
    pub route: Route,
    pub cmd: String,
    pub no_tmux: bool,
    pub cwd: String,
    pub helper: Option<Arc<pty::Helper>>,
    pub conpty: Option<Arc<pty::ConptyApi>>,
    pub conpty_flags: u32,
}

pub struct TermShared {
    pub id: usize,
    pub inner: Mutex<Option<Inner>>,
    pub pty: Arc<PtyHandle>,
    pub version: AtomicU64,
    pub dirty: AtomicBool,
    pub wake: futures::channel::mpsc::UnboundedSender<usize>,
    pub layout: Mutex<Layout>,
    pub size: Mutex<(u16, u16)>,
    pub probe: Mutex<Probe>,
    pub tput: Mutex<Tput>,
    pub cfg: SpawnCfg,
    pub exited: AtomicBool,
    pub first_content: Mutex<Option<Instant>>,
    pub first_byte: Mutex<Option<Instant>>,
    pub first_paint: Mutex<Option<Instant>>,
    pub last_output: Mutex<Instant>,
    pub bytes_total: AtomicU64,
    pub focused: AtomicBool,
    /// texto de composición IME (marcado); se envía a la PTY solo al confirmar
    pub preedit: Mutex<String>,
    /// ctrl+espacio: el WM_CHAR ' ' posterior se descarta (ya se envió NUL por keydown)
    pub swallow_space: AtomicBool,
    pub dragging: AtomicBool,
    pub paints: AtomicU64,
    pub reads: AtomicU64,
}

impl TermShared {
    pub fn new(id: usize, wake: futures::channel::mpsc::UnboundedSender<usize>, cfg: SpawnCfg) -> Arc<Self> {
        Arc::new(TermShared {
            id,
            inner: Mutex::new(None),
            pty: Arc::new(PtyHandle::default()),
            version: AtomicU64::new(0),
            dirty: AtomicBool::new(false),
            wake,
            layout: Mutex::new(Layout { origin: point(px(0.), px(0.)), cell_w: 8., cell_h: 16. }),
            size: Mutex::new((0, 0)),
            probe: Mutex::new(Probe::default()),
            tput: Mutex::new(Tput::default()),
            cfg,
            exited: AtomicBool::new(false),
            first_content: Mutex::new(None),
            first_byte: Mutex::new(None),
            first_paint: Mutex::new(None),
            last_output: Mutex::new(Instant::now()),
            bytes_total: AtomicU64::new(0),
            focused: AtomicBool::new(false),
            preedit: Mutex::new(String::new()),
            swallow_space: AtomicBool::new(false),
            dragging: AtomicBool::new(false),
            paints: AtomicU64::new(0),
            reads: AtomicU64::new(0),
        })
    }

    /// Crea Term y PTY con el tamaño real (primer layout).
    fn start(self: &Arc<Self>, cols: usize, rows: usize) {
        let mut cfg = Config::default();
        cfg.scrolling_history = 10_000;
        let term = Term::new(cfg, &TSize { cols, rows }, Listener { h: self.pty.clone() });
        *self.inner.lock().unwrap() = Some(Inner { term, parser: Processor::new() });
        *self.size.lock().unwrap() = (cols as u16, rows as u16);

        let spec = Spec {
            cols: cols as u16,
            rows: rows as u16,
            cwd: self.cfg.cwd.clone(),
            argv: pty::linux_argv(self.id, &self.cfg.cmd, self.cfg.no_tmux),
        };
        let me = self.clone();
        let on_data: pty::OnData = Box::new(move |b| me.on_bytes(b));
        let me2 = self.clone();
        let on_exit: pty::OnExit = Box::new(move |code| {
            crate::logln!("[term {}] hijo terminó con código {code}", me2.id);
            me2.exited.store(true, Ordering::SeqCst);
            me2.poke();
        });
        let p = match self.cfg.route {
            Route::A => pty::conpty_open(self.cfg.conpty.as_ref().unwrap(), &spec, self.cfg.conpty_flags, on_data, on_exit),
            Route::B => self.cfg.helper.as_ref().unwrap().open(self.id as u32, &spec, on_data, on_exit),
        };
        self.pty.set(p);
    }

    fn poke(&self) {
        if !self.dirty.swap(true, Ordering::AcqRel) {
            let _ = self.wake.unbounded_send(self.id);
        }
    }

    /// Hilo lector de la PTY: parsea bajo el lock y marca sucio.
    fn on_bytes(&self, b: &[u8]) {
        // t1 candidato: el read() de la PTY acaba de devolver este trozo (antes de parsear)
        let t_read = Instant::now();
        self.reads.fetch_add(1, Ordering::Relaxed);
        if let Ok(d) = std::env::var("AGM_TRACE") {
            use std::io::Write as _;
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(format!("{d}\\trace-{}.bin", self.id)) {
                let _ = f.write_all(b);
            }
        }
        let mut g = self.inner.lock().unwrap();
        let Some(inn) = g.as_mut() else { return };
        let Inner { term, parser } = inn;
        parser.advance(term, b);
        let v = self.version.fetch_add(1, Ordering::AcqRel) + 1;
        // ¿ya es visible en la rejilla el eco de la tecla sondeada?
        let echo_visible = {
            let p = self.probe.lock().unwrap();
            if p.armed && p.t0.is_some() && p.t1.is_none() {
                let (ch, mode) = (p.ch as char, p.mode);
                drop(p);
                echo_in_grid(term, ch, mode)
            } else {
                false
            }
        };
        drop(g);
        let now = Instant::now();
        self.first_byte.lock().unwrap().get_or_insert(now);
        self.bytes_total.fetch_add(b.len() as u64, Ordering::Relaxed);
        *self.last_output.lock().unwrap() = now;
        {
            let mut p = self.probe.lock().unwrap();
            if echo_visible && p.armed && p.t0.is_some() && p.t1.is_none() {
                p.t1 = Some(t_read);
                p.t_parsed = Some(now);
                p.target_version = v;
            }
        }
        {
            let mut t = self.tput.lock().unwrap();
            if t.active {
                t.bytes += b.len() as u64;
                if t.t_marker.is_none() {
                    let mut hay = std::mem::take(&mut t.tail);
                    hay.extend_from_slice(b);
                    if find(&hay, &t.marker) {
                        t.t_marker = Some(now);
                        t.target_version = v;
                    }
                    let keep = hay.len().saturating_sub(t.marker.len() + 8);
                    t.tail = hay[keep..].to_vec();
                }
            }
        }
        self.poke();
    }

    pub fn mode(&self) -> TermMode {
        self.inner.lock().unwrap().as_ref().map(|i| *i.term.mode()).unwrap_or(TermMode::empty())
    }

    pub fn write(&self, d: &[u8]) {
        self.pty.write(d);
    }

    /// Texto visible de la rejilla (para esperas del bench).
    pub fn screen_text(&self) -> String {
        let g = self.inner.lock().unwrap();
        let Some(i) = g.as_ref() else { return String::new() };
        let t = &i.term;
        let mut s = String::new();
        for l in 0..t.screen_lines() as i32 {
            for c in 0..t.columns() {
                s.push(t.grid()[GPoint::new(Line(l), Column(c))].c);
            }
            s.push('\n');
        }
        s
    }

    // ------------------------------------------------------------ entrada
    /// Manejador de teclado ÚNICO: lo usan el on_key_down real y la inyección del bench.
    pub fn handle_keystroke(&self, ks: &Keystroke) {
        self.keystroke_inner(ks, false)
    }

    /// Tecla que produce texto y que Windows entrega además por WM_CHAR (-> InputHandler).
    /// Alt solo (WM_SYSCHAR) y Ctrl solo no llegan por WM_CHAR, así que siguen en keydown.
    /// Ctrl+Alt = AltGr: sí produce WM_CHAR.
    pub fn is_text_key(ks: &Keystroke) -> bool {
        let m = &ks.modifiers;
        let text_mods = (!m.control && !m.alt) || (m.control && m.alt);
        text_mods && !m.platform && ks.key_char.as_deref().is_some_and(|s| !s.is_empty())
    }

    /// Entrada real del SO (on_key_down): las teclas de texto se omiten porque llegan por
    /// `replace_text_in_range` (WM_CHAR / IME) y, si no, saldrían dos veces.
    pub fn handle_os_keystroke(&self, ks: &Keystroke) {
        if Self::is_text_key(ks) {
            return;
        }
        if ks.key == "space" && ks.modifiers.control {
            self.swallow_space.store(true, Ordering::SeqCst);
        }
        self.keystroke_inner(ks, true)
    }

    /// Texto confirmado por el sistema (tecla muerta compuesta, carácter normal, resultado de IME).
    pub fn input_text(&self, text: &str) {
        self.preedit.lock().unwrap().clear();
        if text.is_empty() {
            return;
        }
        if text == " " && self.swallow_space.swap(false, Ordering::SeqCst) {
            return;
        }
        self.swallow_space.store(false, Ordering::SeqCst);
        {
            let mut p = self.probe.lock().unwrap();
            if p.armed && p.t0.is_none() && text.as_bytes() == [p.ch] {
                p.t0 = Some(Instant::now());
            }
        }
        self.scroll_bottom();
        self.write(text.as_bytes());
    }

    /// Celda del cursor (fila, columna) en la vista actual.
    pub fn cursor_cell(&self) -> (usize, usize) {
        match self.inner.lock().unwrap().as_ref() {
            Some(i) => {
                let c = i.term.grid().cursor.point;
                (c.line.0.max(0) as usize, c.column.0)
            }
            None => (0, 0),
        }
    }

    fn keystroke_inner(&self, ks: &Keystroke, _os: bool) {
        let t0 = Instant::now();
        {
            let mut p = self.probe.lock().unwrap();
            if p.armed && p.t0.is_none() && ks.key_char.as_deref().map(|s| s.as_bytes()) == Some(&[p.ch][..]) {
                p.t0 = Some(t0);
            }
        }
        let mode = self.mode();
        if let Some(b) = encode_key(ks, mode) {
            // escribir deshace la vista desplazada
            self.scroll_bottom();
            self.write(&b);
        }
    }

    pub fn scroll_bottom(&self) {
        if let Some(i) = self.inner.lock().unwrap().as_mut() {
            if i.term.grid().display_offset() != 0 {
                i.term.scroll_display(Scroll::Bottom);
                self.version.fetch_add(1, Ordering::AcqRel);
                self.poke();
            }
        }
    }

    pub fn paste(&self, text: &str) {
        let mode = self.mode();
        let t = text.replace("\r\n", "\r").replace('\n', "\r");
        if mode.contains(TermMode::BRACKETED_PASTE) {
            let mut v = b"\x1b[200~".to_vec();
            v.extend_from_slice(t.replace('\x1b', "").as_bytes());
            v.extend_from_slice(b"\x1b[201~");
            self.write(&v);
        } else {
            self.write(t.as_bytes());
        }
    }

    pub fn send_focus(&self, focused: bool) {
        if self.focused.swap(focused, Ordering::SeqCst) == focused {
            return;
        }
        if self.mode().contains(TermMode::FOCUS_IN_OUT) {
            self.write(if focused { b"\x1b[I" } else { b"\x1b[O" });
        }
    }

    fn cell_at(&self, pos: Point<Pixels>) -> (usize, usize) {
        let l = self.layout.lock().unwrap();
        let (cols, rows) = *self.size.lock().unwrap();
        let x = ((f32::from(pos.x - l.origin.x) - PAD) / l.cell_w).floor().max(0.) as usize;
        let y = ((f32::from(pos.y - l.origin.y) - PAD) / l.cell_h).floor().max(0.) as usize;
        (x.min(cols.saturating_sub(1) as usize), y.min(rows.saturating_sub(1) as usize))
    }

    /// Informe de ratón. `kind`: 0 down, 1 up, 2 move, 3 wheel. Devuelve true si se consumió por modo ratón.
    pub fn mouse_report(&self, kind: u8, button: Option<MouseButton>, pos: Point<Pixels>, m: &Modifiers, wheel_up: bool) -> bool {
        let mode = self.mode();
        if !mode.intersects(TermMode::MOUSE_MODE) {
            return false;
        }
        if kind == 2 && !(mode.contains(TermMode::MOUSE_MOTION) || (mode.contains(TermMode::MOUSE_DRAG) && button.is_some())) {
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
                self.write(&[0x1b, b'[', b'M', (32 + b) as u8, (33 + x) as u8, (33 + y) as u8]);
            }
        }
        true
    }

    pub fn scroll_wheel(&self, lines: i32, pos: Point<Pixels>, m: &Modifiers) {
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
            } else if let Some(i) = self.inner.lock().unwrap().as_mut() {
                i.term.scroll_display(Scroll::Delta(if up { 1 } else { -1 }));
                self.version.fetch_add(1, Ordering::AcqRel);
            }
        }
        self.poke();
    }

    pub fn sel_start(&self, pos: Point<Pixels>) {
        let (x, y) = self.cell_at(pos);
        if let Some(i) = self.inner.lock().unwrap().as_mut() {
            let off = i.term.grid().display_offset() as i32;
            i.term.selection = Some(Selection::new(SelectionType::Simple, GPoint::new(Line(y as i32 - off), Column(x)), Side::Left));
        }
        self.dragging.store(true, Ordering::SeqCst);
        self.poke();
    }
    pub fn sel_update(&self, pos: Point<Pixels>) {
        if !self.dragging.load(Ordering::SeqCst) {
            return;
        }
        let (x, y) = self.cell_at(pos);
        if let Some(i) = self.inner.lock().unwrap().as_mut() {
            let off = i.term.grid().display_offset() as i32;
            if let Some(s) = i.term.selection.as_mut() {
                s.update(GPoint::new(Line(y as i32 - off), Column(x)), Side::Right);
            }
        }
        self.version.fetch_add(1, Ordering::AcqRel);
        self.poke();
    }
    pub fn sel_text(&self) -> Option<String> {
        self.inner.lock().unwrap().as_ref().and_then(|i| i.term.selection_to_string())
    }

    // ------------------------------------------------------------ render
    /// prepaint: calcula rejilla; crea Term+PTY en el primer layout; redimensiona.
    pub fn layout_pass(self: &Arc<Self>, bounds: Bounds<Pixels>, cell_w: f32, cell_h: f32) {
        {
            let mut l = self.layout.lock().unwrap();
            l.origin = bounds.origin;
            l.cell_w = cell_w;
            l.cell_h = cell_h;
        }
        let cols = (((f32::from(bounds.size.width) - 2. * PAD) / cell_w).floor() as i32).max(2) as usize;
        let rows = (((f32::from(bounds.size.height) - 2. * PAD) / cell_h).floor() as i32).max(1) as usize;
        let started = self.inner.lock().unwrap().is_some();
        if !started {
            self.start(cols, rows);
            return;
        }
        let cur = *self.size.lock().unwrap();
        if cur != (cols as u16, rows as u16) {
            *self.size.lock().unwrap() = (cols as u16, rows as u16);
            if let Some(i) = self.inner.lock().unwrap().as_mut() {
                i.term.resize(TSize { cols, rows });
            }
            if let Some(p) = self.pty.get() {
                p.resize(cols as u16, rows as u16);
            }
            self.version.fetch_add(1, Ordering::AcqRel);
        }
    }

    pub fn paint(self: &Arc<Self>, bounds: Bounds<Pixels>, font_base: &Font, cell_w: f32, cell_h: f32, window: &mut Window, cx: &mut App) {
        self.dirty.store(false, Ordering::Release);
        let origin = bounds.origin + point(px(PAD), px(PAD));
        let bg_default = rgb_h(DEF_BG);
        window.paint_quad(fill(bounds, bg_default));

        // sacar snapshot bajo el lock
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
        let mut rows_runs: Vec<Vec<Run>> = Vec::new();
        let mut bgs: Vec<(usize, usize, usize, Hsla)> = Vec::new(); // row, c0, c1, color
        let mut cursor: Option<(usize, usize, CursorShape)> = None;
        let version;
        let mut has_content = false;
        {
            let mut g = self.inner.lock().unwrap();
            let Some(inn) = g.as_mut() else { return };
            // sincronización DEC 2026 vencida
            if let Some(dl) = inn.parser.sync_timeout().sync_timeout() {
                if Instant::now() >= dl {
                    let Inner { term, parser } = inn;
                    parser.stop_sync(term);
                    self.version.fetch_add(1, Ordering::AcqRel);
                }
            }
            version = self.version.load(Ordering::Acquire);
            let term = &inn.term;
            let content = term.renderable_content();
            let off = content.display_offset as i32;
            let nrows = term.screen_lines();
            rows_runs.resize_with(nrows, Vec::new);
            let sel = content.selection;
            let cur = content.cursor;
            let show_cursor = content.mode.contains(TermMode::SHOW_CURSOR) && off == 0 && cur.shape != CursorShape::Hidden;
            let focused = self.focused.load(Ordering::Relaxed);
            let colors = content.colors;
            for ic in content.display_iter {
                let row = (ic.point.line.0 + off) as usize;
                if row >= nrows {
                    continue;
                }
                let col = ic.point.column.0;
                let cell = ic.cell;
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
                let is_cursor = show_cursor && cur.point.line == ic.point.line && cur.point.column == ic.point.column;
                let in_sel = sel.map(|s| s.contains(ic.point)).unwrap_or(false);
                if is_cursor {
                    cursor = Some((row, col, cur.shape));
                }
                if in_sel || (is_cursor && focused && cur.shape == CursorShape::Block) {
                    std::mem::swap(&mut fg, &mut bg);
                }
                let wide = fl.contains(Flags::WIDE_CHAR);
                if bg != DEF_BG {
                    let w = if wide { 2 } else { 1 };
                    match bgs.last_mut() {
                        Some(l) if l.0 == row && l.2 == col && l.3 == rgb_h(bg) => l.2 += w,
                        _ => bgs.push((row, col, col + w, rgb_h(bg))),
                    }
                }
                let ch = if fl.contains(Flags::HIDDEN) { ' ' } else { cell.c };
                if ch != ' ' && ch != '\0' {
                    has_content = true;
                }
                if ch == ' ' || ch == '\0' {
                    continue;
                }
                let fgh = rgb_h(fg);
                let bold = fl.contains(Flags::BOLD);
                let italic = fl.contains(Flags::ITALIC);
                let ul = fl.intersects(Flags::ALL_UNDERLINES);
                let strike = fl.contains(Flags::STRIKEOUT);
                let runs = &mut rows_runs[row];
                let mut text = String::new();
                text.push(ch);
                if let Some(z) = cell.zerowidth() {
                    text.extend(z.iter());
                }
                let can_join = !wide
                    && runs.last().map_or(false, |r| {
                        !r.wide && r.fg == fgh && r.bold == bold && r.italic == italic && r.ul == ul && r.strike == strike && r.col + r.text.chars().count() == col
                    });
                if can_join {
                    runs.last_mut().unwrap().text.push_str(&text);
                } else {
                    runs.push(Run { col, text, fg: fgh, bold, italic, ul, strike, wide });
                }
            }
        }

        // fondos
        for (row, c0, c1, color) in &bgs {
            let b = Bounds::new(
                point(origin.x + px(*c0 as f32 * cell_w), origin.y + px(*row as f32 * cell_h)),
                size(px((*c1 - *c0) as f32 * cell_w), px(cell_h)),
            );
            window.paint_quad(fill(b, *color));
        }
        // texto
        let fsize = px(FONT_SIZE);
        for (row, runs) in rows_runs.iter().enumerate() {
            for r in runs {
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
                let fw = if r.wide { px(cell_w * 2.) } else { px(cell_w) };
                let line = window.text_system().shape_line(r.text.clone().into(), fsize, &[run], Some(fw));
                let p = point(origin.x + px(r.col as f32 * cell_w), origin.y + px(row as f32 * cell_h));
                let _ = line.paint(p, px(cell_h), TextAlign::Left, None, window, cx);
            }
        }
        // cursor (formas no bloque o ventana sin foco)
        if let Some((row, col, shape)) = cursor {
            let focused = self.focused.load(Ordering::Relaxed);
            let b = Bounds::new(point(origin.x + px(col as f32 * cell_w), origin.y + px(row as f32 * cell_h)), size(px(cell_w), px(cell_h)));
            let cc = rgb_h(DEF_FG);
            if !focused {
                window.paint_quad(outline(b, cc, BorderStyle::Solid));
            } else {
                match shape {
                    CursorShape::Underline => window.paint_quad(fill(Bounds::new(point(b.origin.x, b.origin.y + px(cell_h - 2.)), size(px(cell_w), px(2.))), cc)),
                    CursorShape::Beam => window.paint_quad(fill(Bounds::new(b.origin, size(px(2.), px(cell_h))), cc)),
                    CursorShape::HollowBlock => window.paint_quad(outline(b, cc, BorderStyle::Solid)),
                    _ => {}
                }
            }
        }

        // composición IME: texto marcado subrayado en la celda del cursor
        {
            let pre = self.preedit.lock().unwrap().clone();
            if !pre.is_empty() {
                let (row, col) = self.cursor_cell();
                let fg = rgb_h(DEF_FG);
                let n = pre.chars().count();
                let p = point(origin.x + px(col as f32 * cell_w), origin.y + px(row as f32 * cell_h));
                window.paint_quad(fill(Bounds::new(p, size(px(n as f32 * cell_w), px(cell_h))), rgb_h(DEF_BG)));
                let run = TextRun {
                    len: pre.len(),
                    font: font_base.clone(),
                    color: fg,
                    background_color: None,
                    underline: Some(UnderlineStyle { thickness: px(1.), color: Some(fg), wavy: false }),
                    strikethrough: None,
                };
                let line = window.text_system().shape_line(pre.into(), fsize, &[run], None);
                let _ = line.paint(p, px(cell_h), TextAlign::Left, None, window, cx);
            }
        }

        // ---- marcas del bench (fin de construcción de escena de este frame)
        let now = Instant::now();
        self.paints.fetch_add(1, Ordering::Relaxed);
        self.first_paint.lock().unwrap().get_or_insert(now);
        if has_content {
            let mut fc = self.first_content.lock().unwrap();
            if fc.is_none() {
                *fc = Some(now);
            }
        }
        {
            let mut p = self.probe.lock().unwrap();
            if p.armed && p.t1.is_some() && p.t2.is_none() && version >= p.target_version {
                p.t2 = Some(now);
                drop(p);
                // t2p: inicio del frame siguiente (los callbacks de on_next_frame corren al principio del siguiente tick, antes de dibujar)
                let me = self.clone();
                window.on_next_frame(move |_, _| {
                    let mut p = me.probe.lock().unwrap();
                    if p.armed && p.t2p.is_none() {
                        p.t2p = Some(Instant::now());
                    }
                });
            }
        }
        {
            let mut t = self.tput.lock().unwrap();
            if t.active {
                t.frames.push(now);
                if t.t_marker.is_some() && t.t_end.is_none() && version >= t.target_version {
                    t.t_end = Some(now);
                }
            }
        }
    }
}

fn echo_in_grid(term: &Term<Listener>, ch: char, mode: u8) -> bool {
    let g = term.grid();
    if mode == 0 {
        let c = g.cursor.point;
        if c.column.0 == 0 {
            return false;
        }
        g[GPoint::new(c.line, Column(c.column.0 - 1))].c == ch
    } else {
        for l in 0..term.screen_lines() as i32 {
            let a = g[GPoint::new(Line(l), Column(0))].c;
            let b = g[GPoint::new(Line(l), Column(1))].c;
            let c = if term.columns() > 2 { g[GPoint::new(Line(l), Column(2))].c } else { ' ' };
            if a == '\u{276f}' && (b == ' ' || b == '\u{a0}') && c == ch {
                return true;
            }
        }
        false
    }
}

fn find(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

// ------------------------------------------------------------------ colores
type Rgb3 = (u8, u8, u8);
pub const DEF_FG: Rgb3 = (0xcc, 0xcc, 0xcc);
pub const DEF_BG: Rgb3 = (0x0c, 0x0c, 0x0c);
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
fn default_rgb(i: usize) -> Rgb3 {
    match i {
        256 => DEF_FG,
        257 => DEF_BG,
        0..=255 => indexed(i),
        _ => DEF_FG,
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
            if bold && i < 8 && fg {
                indexed(i + 8)
            } else {
                indexed(i)
            }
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
                    if bold && idx < 8 && fg {
                        ANSI[idx + 8]
                    } else {
                        ANSI[idx]
                    }
                }
                // Dim* (260..267) → ansi tenue
                _ if idx >= 259 && idx <= 266 => {
                    let b = ANSI[idx - 259];
                    (b.0 * 2 / 3, b.1 * 2 / 3, b.2 * 2 / 3)
                }
                _ => DEF_FG,
            }
        }
    }
}
fn rgb_h(c: Rgb3) -> Hsla {
    Rgba { r: c.0 as f32 / 255., g: c.1 as f32 / 255., b: c.2 as f32 / 255., a: 1.0 }.into()
}

// ------------------------------------------------------------------ teclado
pub fn encode_key(ks: &Keystroke, mode: TermMode) -> Option<Vec<u8>> {
    let m = &ks.modifiers;
    if m.platform {
        return None;
    }
    let key = ks.key.as_str();
    let md = 1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.control as u8;
    let csi = |c: char| -> Vec<u8> {
        if md > 1 {
            format!("\x1b[1;{md}{c}").into_bytes()
        } else if mode.contains(TermMode::APP_CURSOR) {
            format!("\x1bO{c}").into_bytes()
        } else {
            format!("\x1b[{c}").into_bytes()
        }
    };
    let tilde = |n: u8| -> Vec<u8> {
        if md > 1 {
            format!("\x1b[{n};{md}~").into_bytes()
        } else {
            format!("\x1b[{n}~").into_bytes()
        }
    };
    let v = match key {
        "enter" => {
            if m.shift || m.alt {
                b"\x1b\r".to_vec()
            } else {
                b"\r".to_vec()
            }
        }
        "backspace" => {
            if m.alt {
                b"\x1b\x7f".to_vec()
            } else if m.control {
                b"\x08".to_vec()
            } else {
                b"\x7f".to_vec()
            }
        }
        "tab" => {
            if m.shift {
                b"\x1b[Z".to_vec()
            } else {
                b"\t".to_vec()
            }
        }
        "escape" => b"\x1b".to_vec(),
        "up" => csi('A'),
        "down" => csi('B'),
        "right" => csi('C'),
        "left" => csi('D'),
        "home" => csi('H'),
        "end" => csi('F'),
        "pageup" => tilde(5),
        "pagedown" => tilde(6),
        "delete" => tilde(3),
        "insert" => tilde(2),
        "f1" | "f2" | "f3" | "f4" => {
            let c = (b'P' + key.as_bytes()[1] - b'1') as char;
            if md > 1 {
                format!("\x1b[1;{md}{c}").into_bytes()
            } else {
                format!("\x1bO{c}").into_bytes()
            }
        }
        "f5" => tilde(15),
        "f6" => tilde(17),
        "f7" => tilde(18),
        "f8" => tilde(19),
        "f9" => tilde(20),
        "f10" => tilde(21),
        "f11" => tilde(23),
        "f12" => tilde(24),
        _ => {
            let mut out = Vec::new();
            let single = key.chars().count() == 1;
            if m.control && single {
                let c = key.chars().next().unwrap().to_ascii_lowercase();
                let b = match c {
                    'a'..='z' => c as u8 - b'a' + 1,
                    '@' | ' ' | '2' => 0,
                    '[' | '3' => 0x1b,
                    '\\' | '4' => 0x1c,
                    ']' | '5' => 0x1d,
                    '^' | '6' => 0x1e,
                    '_' | '7' | '-' => 0x1f,
                    '8' => 0x7f,
                    _ => return None,
                };
                if m.alt {
                    out.push(0x1b);
                }
                out.push(b);
                return Some(out);
            }
            if key == "space" {
                if m.control {
                    return Some(vec![0]);
                }
                if m.alt {
                    out.push(0x1b);
                }
                out.push(b' ');
                return Some(out);
            }
            let text = match &ks.key_char {
                Some(s) if !s.is_empty() => s.clone(),
                _ if single => key.to_string(),
                _ => return None,
            };
            if m.alt {
                out.push(0x1b);
            }
            out.extend_from_slice(text.as_bytes());
            return Some(out);
        }
    };
    Some(v)
}

// ------------------------------------------------------------------ vista GPUI
pub struct TermView {
    pub shared: Arc<TermShared>,
    pub focus: FocusHandle,
    pub font: Font,
    pub metrics: Option<(f32, f32)>,
}

impl TermView {
    pub fn new(shared: Arc<TermShared>, cx: &mut Context<Self>) -> Self {
        TermView { shared, focus: cx.focus_handle(), font: font(FONT_FAMILY), metrics: None }
    }
}

fn measure(window: &mut Window, font: &Font) -> (f32, f32) {
    let ts = window.text_system();
    let fid = ts.resolve_font(font);
    let fsize = px(FONT_SIZE);
    let w = ts.advance(fid, fsize, 'M').map(|s| f32::from(s.width)).unwrap_or(8.4);
    let h = f32::from(ts.ascent(fid, fsize) + ts.descent(fid, fsize).abs());
    (w, (h * 1.0).ceil().max(8.))
}

impl Render for TermView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (cw, ch) = *self.metrics.get_or_insert_with(|| measure(window, &self.font));
        let sh = self.shared.clone();
        let sh2 = self.shared.clone();
        let font = self.font.clone();
        let focus = self.focus.clone();
        let sh_k = self.shared.clone();
        let sh_d = self.shared.clone();
        let sh_u = self.shared.clone();
        let sh_m = self.shared.clone();
        let sh_s = self.shared.clone();
        let fh = self.focus.clone();
        let ent = cx.entity();
        let focus_in = self.focus.clone();
        div()
            .id(("term", self.shared.id))
            .size_full()
            .track_focus(&focus)
            .on_key_down(move |ev: &KeyDownEvent, _w, _cx| {
                let ks = &ev.keystroke;
                if ks.modifiers.control && ks.modifiers.shift && ks.key == "v" {
                    if let Some(t) = _cx.read_from_clipboard().and_then(|c| c.text()) {
                        sh_k.paste(&t);
                    }
                    return;
                }
                if ks.modifiers.control && ks.modifiers.shift && ks.key == "c" {
                    if let Some(t) = sh_k.sel_text() {
                        _cx.write_to_clipboard(ClipboardItem::new_string(t));
                    }
                    return;
                }
                sh_k.handle_os_keystroke(ks);
            })
            .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, w, _cx| {
                fh.focus(w, _cx);
                if !ev.modifiers.shift && sh_d.mouse_report(0, Some(MouseButton::Left), ev.position, &ev.modifiers, false) {
                    return;
                }
                sh_d.sel_start(ev.position);
            })
            .on_mouse_down(MouseButton::Right, {
                let s = self.shared.clone();
                move |ev: &MouseDownEvent, _w, _cx| {
                    s.mouse_report(0, Some(MouseButton::Right), ev.position, &ev.modifiers, false);
                }
            })
            .on_mouse_up(MouseButton::Left, move |ev: &MouseUpEvent, _w, _cx| {
                sh_u.dragging.store(false, Ordering::SeqCst);
                if !ev.modifiers.shift {
                    sh_u.mouse_report(1, Some(MouseButton::Left), ev.position, &ev.modifiers, false);
                }
            })
            .on_mouse_move(move |ev: &MouseMoveEvent, _w, _cx| {
                if !ev.modifiers.shift && sh_m.mouse_report(2, ev.pressed_button, ev.position, &ev.modifiers, false) {
                    return;
                }
                if ev.pressed_button == Some(MouseButton::Left) {
                    sh_m.sel_update(ev.position);
                }
            })
            .on_scroll_wheel(move |ev: &ScrollWheelEvent, _w, _cx| {
                let d = ev.delta.pixel_delta(px(ch));
                let lines = (f32::from(d.y) / ch).round() as i32;
                let lines = if lines == 0 && f32::from(d.y).abs() > 0.5 { f32::from(d.y).signum() as i32 } else { lines };
                sh_s.scroll_wheel(lines, ev.position, &ev.modifiers);
            })
            .child(
                canvas(
                    move |b, _w, _c| {
                        sh.layout_pass(b, cw, ch);
                        b
                    },
                    move |b, _s, w, c| {
                        sh2.paint(b, &font, cw, ch, w, c);
                        w.handle_input(&focus_in, ElementInputHandler::new(b, ent.clone()), c);
                    },
                )
                .size_full(),
            )
    }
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
        let n = utf16_len(&self.shared.preedit.lock().unwrap());
        Some(UTF16Selection { range: n..n, reversed: false })
    }

    fn marked_text_range(&self, _w: &mut Window, _cx: &mut Context<Self>) -> Option<std::ops::Range<usize>> {
        let p = self.shared.preedit.lock().unwrap();
        if p.is_empty() { None } else { Some(0..utf16_len(&p)) }
    }

    fn unmark_text(&mut self, _w: &mut Window, cx: &mut Context<Self>) {
        self.shared.preedit.lock().unwrap().clear();
        cx.notify();
    }

    fn replace_text_in_range(&mut self, _r: Option<std::ops::Range<usize>>, text: &str, _w: &mut Window, cx: &mut Context<Self>) {
        self.shared.input_text(text);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(&mut self, _r: Option<std::ops::Range<usize>>, new_text: &str, _sel: Option<std::ops::Range<usize>>, _w: &mut Window, cx: &mut Context<Self>) {
        *self.shared.preedit.lock().unwrap() = new_text.to_string();
        cx.notify();
    }

    fn bounds_for_range(&mut self, _r: std::ops::Range<usize>, _eb: Bounds<Pixels>, _w: &mut Window, _cx: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let (row, col) = self.shared.cursor_cell();
        let l = self.shared.layout.lock().unwrap();
        Some(Bounds::new(
            point(l.origin.x + px(PAD + col as f32 * l.cell_w), l.origin.y + px(PAD + row as f32 * l.cell_h)),
            size(px(l.cell_w), px(l.cell_h)),
        ))
    }

    fn character_index_for_point(&mut self, _p: Point<Pixels>, _w: &mut Window, _cx: &mut Context<Self>) -> Option<usize> {
        None
    }
}
