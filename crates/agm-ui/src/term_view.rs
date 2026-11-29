//! `TermView`: pinta una `TermSession` (rejilla de alacritty_terminal) y recibe teclado.
//!
//! - Entrada de texto por `EntityInputHandler` (registrado en cada paint): WM_CHAR/IME → `replace_text_in_range`.
//!   `on_key_down` solo atiende teclas especiales y atajos (ver `keys.rs`); si no, las teclas muertas y AltGr saldrían dobles.
//! - Arranque asíncrono: la vista se pinta sin sesión; `start()` (tras el primer frame) abre la ConPTY en un hilo y la
//!   entrega por canal. La salida de la PTY despierta a la UI por el camino de GPUI (tarea en primer plano + `cx.notify()`);
//!   no hay `RedrawWindow`/`InvalidateRect` propios (parche vsync S21).
//! - Pintado por filas sucias: `Term::damage()` indica qué filas cambiaron; solo esas se reconstruyen (runs de texto y fondos).
use crate::input_gate::{InputGate, ModalText};
use crate::keys::{encode_key, is_text_key};
use crate::scrollbar::{scrollbar, ScrollSource, ScrollbarState};
use crate::term_links::{self, link_gate, LCell, LinkEv, Span};
use crate::theme::{self as th, ActiveTheme};
use agm_core::linkcheck::{LinkResolver, Verdict};
use agm_core::pty::{Command, Event};
use agm_core::session::TermSession;
use agm_core::term::{ansi, indexed, Listener};
pub use agm_core::term::{def_bg, def_fg, rgb3, Rgb3};
use agm_core::termlink::{self, Cand, Target};
use agm_core::tmuxscroll::{BarCtl, TmuxOp, TmuxScroll};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point as GridPoint, Side};
use alacritty_terminal::selection::{Selection, SelectionRange, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Term, TermDamage, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor};
use futures::StreamExt;
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Tamaño de fuente del terminal en px: el token `text.terminal.size` (13; la celda mide `text.terminal.line` = 18).
fn font_size() -> f32 {
    agm_theme::dark().text.terminal.size
}

/// Relleno interior del terminal: `space.s1`.
fn pad() -> f32 {
    agm_theme::dark().space.s1
}

/// Grosor de subrayado/tachado y del anillo del cursor hueco: el borde fino del tema.
fn hairline() -> Pixels {
    px(agm_theme::dark().borders.hairline)
}

/// Grosor del cursor subrayado o en barra: el marcador del tema.
fn marker() -> f32 {
    agm_theme::dark().borders.marker
}

/// Cómo abrir la sesión (lo aporta la app; el crate de UI no conoce wsl/tmux). Se ejecuta en un hilo de fondo.
pub type Opener =
    Box<dyn FnOnce(u16, u16, Arc<dyn Fn() + Send + Sync>) -> std::io::Result<TermSession> + Send>;

pub struct TermConfig {
    pub open: Opener,
    pub t_main: Instant,
    pub log: Arc<dyn Fn(String) + Send + Sync>,
    pub bench: Option<BenchSpec>,
    /// Benchmark de salida masiva (NFR-5). Excluyente con `bench`.
    pub throughput: Option<ThroughputSpec>,
    /// Fichero de comandos para verificación visual/automática (`--remote-file`, ver `start_remote`).
    #[cfg(feature = "test-hooks")]
    pub remote: Option<std::path::PathBuf>,
    /// Story 19 (FR-25 a): se llama (en un hilo de fondo) cuando un arrastre iniciado en este terminal acaba FUERA de él:
    /// el core cancela el modo copia de tmux de su sesión (`send-keys -X cancel` por `wsl.rs`) si `#{pane_in_mode}`=1.
    pub cancel_copy: Option<Arc<dyn Fn() + Send + Sync>>,
    /// S47: consulta puntual a tmux `#{pane_dead}` de la sesión del panel (`None` = no se pudo saber; sin tmux, `None` en la
    /// config y nunca se muestra la banda por texto). Corre en un hilo de fondo; solo se llama cuando la rejilla muestra la línea
    /// de «proceso terminado», nunca de forma periódica.
    pub is_dead: Option<DeadProbe>,
    /// Marca única de este lanzamiento en la línea de «proceso terminado» de tmux (QA 24 D8).
    pub nonce: String,
    /// Story 52 (FR-37): operaciones puntuales de tmux para el indicador de modo copia y «Recuperar terminal» (`None` sin tmux).
    pub tmux: Option<TmuxOps>,
    /// Story 61 (FR-47, S124): carpeta de la pestaña en WSL (`/mnt/c/x`, `/home/u/p`; vacía = sin carpeta). Las rutas soltadas dentro
    /// de ella se insertan relativas a ESTA ruta (no al cwd vivo del shell).
    pub drop_dir: String,
    /// Story 82 (FR-65/66): resolución de enlaces de ruta (`None` = solo URLs y OSC 8 `http(s)`).
    pub link: Option<LinkCfg>,
}

/// Story 82 (§13.3/§13.5): lo que el panel necesita para resolver y abrir enlaces de ruta.
#[derive(Clone)]
pub struct LinkCfg {
    /// Origen de la existencia y del cwd del panel (helper de la distro o FS local; story 81).
    pub backend: Arc<dyn agm_core::linkcheck::Backend>,
    /// Raíz del proyecto en POSIX (ancla de las rutas relativas tras el cwd); vacía = sin raíz.
    pub root: String,
    /// Raíz de la pestaña (para que lo de dentro del proyecto se abra con su convención y `reveal` lo trate como interno).
    pub tab_root: Option<agm_core::tree::Root>,
    pub distro: String,
}

/// Evento de la terminal hacia quien la aloja (`tabs.rs`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TermEvent {
    /// Ctrl+clic sobre un enlace validado (story 82, FR-66/67).
    OpenLink(Target),
}

/// Reabre el cliente tmux de ESTE panel (`new -A` a la misma sesión): nunca crea otra sesión ni toca el proceso del panel.
pub type Reopen = Arc<
    dyn Fn(u16, u16, Arc<dyn Fn() + Send + Sync>) -> std::io::Result<TermSession> + Send + Sync,
>;

/// Operaciones de tmux del panel (story 52). Todas corren en hilos de fondo y SOLO a petición (nunca periódicas).
#[derive(Clone)]
pub struct TmuxOps {
    /// `#{pane_in_mode}` del panel: `Some(true)` = modo copia; `None` = no se pudo saber.
    pub probe_copy: Arc<dyn Fn() -> Option<bool> + Send + Sync>,
    /// Cancela el modo copia y comprueba el cliente (`agm_core::sessions::recover_session`).
    pub recover: Arc<dyn Fn() -> agm_core::sessions::RecoverReport + Send + Sync>,
    pub reopen: Reopen,
    /// Story 71 (FR-54, §11.3): consulta/mueve el scrollback de tmux del panel y devuelve el estado posterior (`None` = no se
    /// pudo saber). Por el helper de la distro (feature `tmux`) o, sin él, por `wsl.exe` (degradado). Bloqueante: hilo de fondo.
    pub scroll: agm_core::tmuxscroll::ScrollFn,
    /// Story 72: ¿el canal va por `wsl.exe` (helper sin la feature `tmux`)? Sin E/S. Con él, sin consultas por salida y el
    /// arrastre se aplica una vez al soltar (S155).
    pub degraded: Arc<dyn Fn() -> bool + Send + Sync>,
    /// Story 82 (S193): `(pane_current_path, $HOME)` del panel por tmux (`ScrollRoute::cwd_for_session`); `None` = no se pudo.
    pub cwd: agm_core::tmuxscroll::CwdFn,
}

/// Aviso único (por app) del modo degradado de la barra de las terminales (S155).
static BAR_DEGRADED_SHOWN: AtomicBool = AtomicBool::new(false);
/// Tope de lo retenido mientras viaja un `cancel` de la barra (ver `BarCtl::holding`): más allá se entrega ya.
const HELD_MAX: usize = 64 * 1024;

/// Story 72 (FR-54, §11.3): fuente de la barra de una terminal. Con tmux, la política pura `BarCtl` (las órdenes las envía
/// la vista por su canal de mensajes, nunca desde el evento); sin tmux, la rejilla local de alacritty, sin consultas.
enum TermSource {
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
    fn kick(tx: &futures::channel::mpsc::UnboundedSender<Msg>) {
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
                let m = slot.lock().unwrap().as_ref().and_then(|s| {
                    let ts = s.term.lock().unwrap();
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
                if let Some(s) = slot.lock().unwrap().as_ref() {
                    let mut ts = s.term.lock().unwrap();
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

/// Espera sin eventos de ratón/teclas antes de consultar `#{pane_in_mode}` (S95: una consulta única diferida, 150 ms).
pub(crate) const MODE_PROBE_WAIT: Duration = Duration::from_millis(150);

/// Cuánto falta para consultar el modo copia: `None` = ya pasó la espera (consultar ahora); `Some(d)` = siguen llegando eventos.
pub(crate) fn mode_probe_remaining(since_last_event: Duration) -> Option<Duration> {
    MODE_PROBE_WAIT
        .checked_sub(since_last_event)
        .filter(|d| !d.is_zero())
}

/// Consulta puntual a tmux: `Some((muerto, código))`, `None` si no se pudo saber.
pub type DeadProbe = Arc<dyn Fn() -> Option<(bool, Option<i32>)> + Send + Sync>;

/// Benchmark de throughput (NFR-5): ejecuta cada comando `reps` veces y mide tiempo total, fps y p99 de frame.
pub struct ThroughputSpec {
    pub reps: usize,
    /// (nombre, comando de shell). El comando debe terminar imprimiendo `__DONE__` (escrito como `__DO""NE__`).
    pub cases: Vec<(String, String)>,
    pub quiet_ms: u64,
    pub done: Box<dyn FnOnce(Vec<ThroughputCase>) + Send>,
}
#[derive(Default, Debug, Clone)]
pub struct ThroughputCase {
    pub name: String,
    /// desde escribir el comando hasta presentar el frame con el marcador final, ms
    pub total_ms: Vec<f64>,
    pub frames: Vec<f64>,
    pub fps: Vec<f64>,
    /// p99 del intervalo entre paints dentro de cada repetición, ms
    pub p99_frame_ms: Vec<f64>,
    pub max_frame_ms: Vec<f64>,
    pub mb_per_s: Vec<f64>,
    pub bytes: Vec<f64>,
    /// Story 36: paradas > 100 ms entre paints: filas `[rep, desplazamiento desde el inicio ms, intervalo ms, paint previo ms, paint siguiente ms]`.
    pub stalls: Vec<[f64; 5]>,
    pub failed: usize,
}
pub fn pct(v: &[f64], p: f64) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let r = p / 100. * (s.len() - 1) as f64;
    let (lo, hi) = (r.floor() as usize, r.ceil() as usize);
    s[lo] + (s[hi] - s[lo]) * (r - lo as f64)
}
impl ThroughputCase {
    /// JSON en el formato de `bench/results` (`candidate, route, scenario, unit, samples, p50, p95, notes` + extras).
    #[allow(clippy::format_in_format_args)]
    pub fn json(&self, variant: &str, notes: &str) -> String {
        let arr = |v: &[f64]| {
            format!(
                "[{}]",
                v.iter()
                    .map(|x| format!("{x:.3}"))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        };
        format!(
            "{{\"candidate\":\"agm\",\"route\":\"none\",\"scenario\":\"throughput\",\"variant\":\"{variant}\",\"unit\":\"ms\",\"n\":{},\"failed\":{},\"samples\":{},\"p50\":{:.3},\"p95\":{:.3},\"frames\":{},\"fps\":{},\"fps_p50\":{:.2},\"p99_frame_ms\":{},\"p99_frame_ms_p50\":{:.3},\"p99_frame_ms_p95\":{:.3},\"max_frame_ms\":{},\"mb_per_s\":{},\"mb_per_s_p50\":{:.2},\"bytes\":{},\"stalls\":{},\"notes\":\"{}\"}}",
            self.total_ms.len(), self.failed, arr(&self.total_ms), pct(&self.total_ms, 50.), pct(&self.total_ms, 95.), arr(&self.frames), arr(&self.fps), pct(&self.fps, 50.),
            arr(&self.p99_frame_ms), pct(&self.p99_frame_ms, 50.), pct(&self.p99_frame_ms, 95.), arr(&self.max_frame_ms), arr(&self.mb_per_s), pct(&self.mb_per_s, 50.), arr(&self.bytes),
            format!("[{}]", self.stalls.iter().map(|r| format!("[{:.0},{:.1},{:.1},{:.2},{:.2}]", r[0], r[1], r[2], r[3], r[4])).collect::<Vec<_>>().join(",")),
            notes.replace('"', "'"),
        )
    }
}

/// Registro de paints para el benchmark de throughput.
#[derive(Default)]
struct Tput {
    active: bool,
    frames: Vec<Instant>,
    /// Story 36 (NFR-5): duración de cada paint (alineada con `frames`), para atribuir las paradas.
    durs: Vec<f64>,
}

/// Story 36: anota la duración del paint al salir (con cualquier `return`).
struct TputGuard<'a> {
    tput: &'a Mutex<Tput>,
    t0: Option<Instant>,
}
impl Drop for TputGuard<'_> {
    fn drop(&mut self) {
        if let Some(t0) = self.t0 {
            self.tput
                .lock()
                .unwrap()
                .durs
                .push(t0.elapsed().as_secs_f64() * 1000.);
        }
    }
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
    /// Se envió una orden (Enter) al panel: arma la comprobación diferida de «¿murió?» aunque no llegue salida (D9).
    Input,
    Opened(std::io::Result<TermSession>),
    /// Story 72: la barra pidió órdenes a tmux (se envían desde la vista, una en vuelo).
    Bar,
    /// Story 82: el resolvedor de enlaces dejó un resultado vigente en su caché.
    LinkReady,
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
    /// selección con la que se construyeron las filas (si cambia, se reconstruye todo)
    sel: Option<SelectionRange>,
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
    /// Puerta de entrada de la ventana (story 19): cerrada con un modal abierto, el texto/IME no llega a la PTY.
    gate: InputGate,
    /// Cancelación del modo copia de tmux por el core (story 19); ver `TermConfig::cancel_copy`.
    cancel_copy: Option<Arc<dyn Fn() + Send + Sync>>,
    is_dead: Option<DeadProbe>,
    nonce: String,
    /// Detección del panel muerto (máquina pura de `agm-core`: consultas puntuales, sin sondeo).
    watch: agm_core::empty::DeadWatch,
    /// Se envió una orden (Enter) y aún no se programó la comprobación diferida; ver `arm_probe`.
    input_tx: Option<futures::channel::mpsc::UnboundedSender<Msg>>,
    probe_active: bool,
    last_wake: Instant,
    slot: Arc<Mutex<Option<TermSession>>>,
    layout: Arc<Mutex<Layout>>,
    cache: Arc<Mutex<RowCache>>,
    probe: Arc<Mutex<Probe>>,
    status: Arc<Mutex<String>>,
    focus: FocusHandle,
    font: Font,
    /// Familia con la que se creó `font` (la Nerd Font se registra tras el primer frame, ver `fonts`).
    font_family: &'static str,
    metrics: Option<(f32, f32)>,
    /// texto en composición IME; se envía a la PTY solo al confirmarse
    preedit: String,
    /// Ctrl+Espacio: el WM_CHAR ' ' posterior se descarta (ya se envió NUL en keydown)
    swallow_space: bool,
    /// QA 60 D2: la tecla que cierra el menú contextual no debe escribirse en el shell (su WM_CHAR llega ya con el menú cerrado).
    swallow_menu_char: bool,
    focused: bool,
    cfg: Option<TermConfig>,
    bench: Option<BenchSpec>,
    start_dims: (u16, u16),
    log: Option<Arc<dyn Fn(String) + Send + Sync>>,
    t_main: Instant,
    tput: Arc<Mutex<Tput>>,
    /// arrastre de selección en curso (botón izquierdo sin modo ratón de la aplicación, o con Shift)
    selecting: bool,
    /// El botón izquierdo se pulsó dentro de este terminal (ver `sep_gate`, story 09).
    down_here: bool,
    /// Story 52: operaciones de tmux (indicador + recuperar) y el aviso de salida de la PTY para reabrir el cliente.
    tmux: Option<TmuxOps>,
    /// «Recuperar terminal» del espacio de trabajo (banda de modo copia); la pone quien aloja el panel.
    recover_action: Option<crate::empty_state::Action>,
    notify_fn: Option<Arc<dyn Fn() + Send + Sync>>,
    /// tmux tiene el panel en modo copia (última consulta): las teclas no llegan al shell hasta salir. Pinta la banda.
    copy_mode: bool,
    /// Hay una consulta de `#{pane_in_mode}` armada (coalesce la rueda/ratón en UNA).
    mode_armed: bool,
    mode_last: Option<Instant>,
    /// «Recuperar terminal» en curso (paso 2, en hilo de fondo).
    recovering: bool,
    /// Story 72 (FR-54): política de la barra con tmux, estado de su `Element` y consulta por salida armada.
    bar: Rc<RefCell<BarCtl>>,
    bar_state: ScrollbarState,
    bar_out_armed: bool,
    /// La barra se pintó en el último fotograma (soltar sobre su franja cierra la pulsación del terminal).
    bar_on: Rc<Cell<bool>>,
    /// Bytes retenidos mientras viaja el `cancel` de la barra (ver `BarCtl::holding`).
    held: RefCell<Vec<u8>>,
    /// Story 60 (FR-41 b/c): menú contextual propio (Copiar/Pegar), aviso discreto de pegado y captura en curso.
    ctx_menu: Option<CtxMenu>,
    paste_note: Option<String>,
    paste_note_seq: u64,
    pasting_image: bool,
    /// Story 61: carpeta del proyecto (WSL) para relativizar las rutas soltadas.
    drop_dir: String,
    /// Story 82: enlaces de ruta (resolvedor por panel, creado en `start`), hover, pulsación consumida y apertura pendiente.
    link_cfg: Option<LinkCfg>,
    resolver: Option<LinkResolver>,
    link_hover: Option<Hover>,
    /// `Some(candidato | vacío)` mientras dura una pulsación Ctrl consumida (ver `link_gate`).
    link_down: Option<Option<Cand>>,
    last_pos: Option<Point<Pixels>>,
    /// Ctrl (sin Mayús/Alt) pulsado según el último evento visto.
    link_mod: bool,
    /// Celda del último cálculo de hover (evita recalcular sin cambio de celda).
    hover_cell: Option<(usize, usize)>,
    pending_open: Option<PendingOpen>,
    /// Tramos subrayados que lee `paint` (y que `paint` vacía si el bucle de filas sucias los toca).
    link_paint: Arc<Mutex<LinkPaint>>,
    /// El cliente (ConPTY) terminó: `Event::Exit` visto. Distinto de «el proceso del panel murió» (eso lo conserva tmux).
    client_exited: bool,
    /// Ya se registró el primer contenido visible (cronómetro de restauración, NFR-7).
    content_logged: bool,
    /// vencimiento DEC 2026 para el que ya hay un temporizador de repintado
    sync_timer: Option<Instant>,
    throughput: Option<ThroughputSpec>,
    /// Story 24: el panel no tiene sesión (el proceso terminó o la apertura falló); motivo para el estado vacío.
    ended: Option<String>,
    /// Acción «Iniciar sesión» del estado vacío (la pone quien aloja el panel).
    actions: Vec<crate::empty_state::BandAction>,
    /// S47: tmux conserva el panel muerto (`remain-on-exit`) y dibuja su línea de «proceso terminado»; `dead` = ya se vio.
    #[cfg(feature = "test-hooks")]
    remote: Option<std::path::PathBuf>,
}

/// Acciones del menú contextual del terminal (story 60).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuAct {
    Copy,
    Paste,
}

/// Menú contextual del terminal (story 60). Mientras existe, el `ModalGuard` cierra el `InputGate` (nada de texto a la PTY).
struct CtxMenu {
    pos: Point<Pixels>,
    /// `(etiqueta, atajo, acción, habilitada)`
    items: Vec<(&'static str, &'static str, MenuAct, bool)>,
    sel: usize,
    _guard: crate::input_gate::ModalGuard,
}

/// Evento de ratón que llega al terminal (`pressed`: botón izquierdo pulsado).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum MouseEv {
    Down,
    Move { pressed: bool },
    Up,
}

/// Decide si un evento de ratón debe ignorarse porque pertenece al arrastre de un separador de paneles (o a un clic
/// que empezó fuera de este terminal): no llega a la PTY ni inicia selección (con `mouse on`, tmux entraría en modo
/// copia). `drag_active`: GPUI tiene un arrastre en curso; `down_here`: el botón izquierdo se pulsó DENTRO de este
/// terminal (GPUI solo activa el arrastre tras mover unos píxeles, así que `drag_active` solo no basta).
/// Devuelve `(suprimir, nuevo_down_here)`; el `Up` y un movimiento sin botón siempre limpian la marca.
pub(crate) fn sep_gate(drag_active: bool, down_here: bool, ev: MouseEv) -> (bool, bool) {
    match ev {
        MouseEv::Down => (drag_active, !drag_active),
        MouseEv::Move { pressed } => {
            if drag_active || (pressed && !down_here) {
                (true, false)
            } else {
                (false, pressed)
            }
        }
        MouseEv::Up => (drag_active || !down_here, false),
    }
}

/// Ctrl SIN Mayús ni Alt ni Windows: el gesto de enlace (Ctrl+Mayús+clic sigue como hoy).
fn link_mod(m: &Modifiers) -> bool {
    m.control && !m.shift && !m.alt && !m.platform
}

/// Espera máxima de un clic con veredicto pendiente (FR-65 AC6).
const LINK_PENDING_MAX: Duration = Duration::from_secs(1);

/// Enlace bajo el puntero y su destino (`target: None` = veredicto pendiente: no se subraya ni se abre aún).
struct Hit {
    cand: Cand,
    spans: Vec<Span>,
    target: Option<Target>,
}

/// Enlace subrayado.
struct Hover {
    cand: Cand,
    spans: Vec<Span>,
}

/// Clic con veredicto pendiente: abre si llega con el puntero aún en `cell` y antes de `LINK_PENDING_MAX`.
struct PendingOpen {
    cand: Cand,
    cell: (usize, usize),
    at: Instant,
}

/// Lo que `paint` lee: tramos a subrayar; `stale` = `paint` los descartó porque la rejilla cambió bajo ellos.
#[derive(Default)]
struct LinkPaint {
    spans: Vec<Span>,
    stale: bool,
}

/// Mismo enlace aunque el índice dentro de la línea lógica difiera (unida vs. solo la fila).
fn same_link(a: &Cand, b: &Cand) -> bool {
    (a.kind, &a.raw, a.line, a.col) == (b.kind, &b.raw, b.line, b.col)
}

impl EventEmitter<TermEvent> for TermView {}

impl TermView {
    pub fn new(
        cfg: TermConfig,
        gate: InputGate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        cx.observe_window_activation(window, |this, window, cx| this.sync_focus(window, cx))
            .detach();
        cx.on_focus_in(&focus, window, |this, window, cx| {
            this.sync_focus(window, cx)
        })
        .detach();
        cx.on_focus_out(&focus, window, |this, _e, window, cx| {
            this.sync_focus(window, cx)
        })
        .detach();
        let drop_dir = cfg.drop_dir.clone();
        let link_cfg = cfg.link.clone();
        let tmux = cfg.tmux.clone();
        TermView {
            gate,
            cancel_copy: cfg.cancel_copy.clone(),
            is_dead: cfg.is_dead.clone(),
            nonce: cfg.nonce.clone(),
            watch: Default::default(),
            input_tx: None,
            probe_active: false,
            last_wake: Instant::now(),
            slot: Arc::new(Mutex::new(None)),
            layout: Arc::new(Mutex::new(Layout {
                cell_w: 8.,
                cell_h: 16.,
                ..Default::default()
            })),
            cache: Arc::new(Mutex::new(RowCache {
                force_full: true,
                ..Default::default()
            })),
            probe: Arc::new(Mutex::new(Probe::default())),
            status: Arc::new(Mutex::new(String::new())),
            focus,
            font: font(crate::fonts::terminal_family()),
            font_family: crate::fonts::terminal_family(),
            metrics: None,
            preedit: String::new(),
            swallow_space: false,
            swallow_menu_char: false,
            focused: false,
            t_main: cfg.t_main,
            log: Some(cfg.log.clone()),
            cfg: Some(cfg),
            bench: None,
            start_dims: (0, 0),
            tput: Arc::new(Mutex::new(Tput::default())),
            selecting: false,
            down_here: false,
            tmux,
            recover_action: None,
            ctx_menu: None,
            paste_note: None,
            paste_note_seq: 0,
            drop_dir,
            link_cfg,
            resolver: None,
            link_hover: None,
            link_down: None,
            last_pos: None,
            link_mod: false,
            hover_cell: None,
            pending_open: None,
            link_paint: Arc::new(Mutex::new(LinkPaint::default())),
            pasting_image: false,
            notify_fn: None,
            copy_mode: false,
            mode_armed: false,
            mode_last: None,
            recovering: false,
            bar: Rc::new(RefCell::new(BarCtl::default())),
            bar_state: ScrollbarState::new(cx),
            bar_out_armed: false,
            bar_on: Rc::new(Cell::new(false)),
            held: RefCell::new(Vec::new()),
            client_exited: false,
            content_logged: false,
            sync_timer: None,
            throughput: None,
            ended: None,
            actions: Vec::new(),
            #[cfg(feature = "test-hooks")]
            remote: None,
        }
    }

    /// Acción «Recuperar» de la banda de modo copia (la pone `WorkspaceView`).
    pub(crate) fn set_recover_action(&mut self, a: crate::empty_state::Action) {
        self.recover_action = Some(a);
    }

    /// Acción del estado vacío «Sin sesión»: recrear el panel (la pone `WorkspaceView`).
    pub(crate) fn set_actions(&mut self, actions: Vec<crate::empty_state::BandAction>) {
        self.actions = actions;
    }

    /// El proceso del panel murió y tmux lo conserva (S47): se puede relanzar con `respawn-pane` sin recrear la vista.
    pub(crate) fn dead_in_tmux(&self) -> bool {
        self.watch.dead
    }

    /// Se pidió `respawn-pane`: se oculta la banda y se espera a que tmux borre su línea.
    pub(crate) fn begin_respawn(&mut self, nonce: String, cx: &mut Context<Self>) {
        self.nonce = nonce;
        self.watch.begin_respawn();
        self.ended = None;
        cx.notify();
    }

    /// Mira la línea con la marca única de este lanzamiento que tmux dibuja al pie de un panel muerto (solo 2 filas; sin
    /// sondeo: se llama al llegar salida y al volver una consulta).
    fn check_dead(&mut self, cx: &mut Context<Self>) {
        let found = self
            .with_session(|s| {
                agm_core::empty::parse_dead(&s.term.lock().unwrap().bottom_text(2), &self.nonce)
            })
            .flatten();
        let step = self.watch.grid(found, Instant::now());
        self.run_step(step, found, cx);
    }

    fn run_step(
        &mut self,
        step: agm_core::empty::Step,
        found: Option<Option<i32>>,
        cx: &mut Context<Self>,
    ) {
        use agm_core::empty::Step;
        let Some(f) = self.is_dead.clone() else {
            return;
        };
        match step {
            Step::Idle => {}
            Step::RecheckAfter(wait) => {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(wait).await;
                    let _ = this.update(cx, |v, cx| {
                        v.watch.recheck_fired();
                        v.check_dead(cx);
                    });
                })
                .detach();
            }
            Step::Query => {
                cx.spawn(async move |this, cx| {
                    let r = cx.background_executor().spawn(async move { f() }).await;
                    let _ = this.update(cx, |v, cx| v.dead_result(r, found, cx));
                })
                .detach();
            }
        }
    }

    /// tmux a veces marca el panel muerto SIN estado de salida y sin dibujar la línea ni lanzar hooks (condición de carrera de
    /// tmux 3.4 observada también sin la app: ~3 % de los `exit`); ninguna salida avisa. Por eso, tras enviar una orden se
    /// programa UNA comprobación puntual (`#{pane_dead}`) para cuando el panel lleve ~1,5 s sin salida. Disparada por la entrada
    /// del usuario, no periódica: en reposo no hay temporizadores (NFR-6).
    fn arm_probe(&mut self, wait: Duration, cx: &mut Context<Self>) {
        self.probe_active = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |v, cx| {
                v.probe_active = false;
                let quiet = Duration::from_millis(1500);
                let since = v.last_wake.elapsed();
                if since < quiet {
                    v.arm_probe(quiet - since, cx); // sigue saliendo texto: se espera a que calle
                } else if !v.watch.dead {
                    let step = v.watch.query(Instant::now());
                    v.run_step(step, None, cx);
                }
            });
        })
        .detach();
    }

    /// Consulta inicial al enganchar el panel: si la sesión ya tenía el panel muerto (la app se cerró antes), basta con
    /// `#{pane_dead}`, aunque la marca del lanzamiento anterior ya no coincida.
    fn probe_on_attach(&mut self, cx: &mut Context<Self>) {
        let step = self.watch.query(Instant::now());
        self.run_step(step, None, cx);
    }

    fn dead_result(
        &mut self,
        r: Option<(bool, Option<i32>)>,
        found: Option<Option<i32>>,
        cx: &mut Context<Self>,
    ) {
        use agm_core::empty::Outcome;
        let res = self.watch.result(r, found);
        match res.outcome {
            Outcome::Died(code) => {
                self.ended = Some(agm_core::empty::dead_message(code));
                self.log(format!(
                    "pty: proceso del panel terminado (código {code:?}); tmux conserva la salida"
                ));
            }
            Outcome::Revived => {
                self.ended = None;
                self.log("pty: el panel vuelve a estar vivo; se oculta la banda".into());
            }
            Outcome::None => {}
        }
        if let Some(wait) = res.retry_after {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |v, cx| {
                    v.watch.retry_fired();
                    let step = v.watch.query(Instant::now());
                    v.run_step(step, found, cx);
                });
            })
            .detach();
        }
        // Algo llegó con la consulta en vuelo: un panel muerto no vuelve a emitir salida, así que se re-evalúa YA.
        if res.regrid {
            self.check_dead(cx);
        }
        cx.notify();
    }

    // ------------------------------------------------------------ story 52 (FR-37): modo copia y «Recuperar terminal»
    /// Tras rueda / soltar el ratón / arrastre (o una tecla con la banda visible) se arma UNA consulta diferida de
    /// `#{pane_in_mode}` (S95, patrón de `arm_probe`): los eventos seguidos se coalescen y se consulta cuando llevan 150 ms
    /// callados. Ningún temporizador periódico: sin eventos no hay nada armado (NFR-6).
    fn arm_mode_probe(&mut self, cx: &mut Context<Self>) {
        if self.tmux.is_none() || self.ended.is_some() {
            return;
        }
        self.mode_last = Some(Instant::now());
        if self.mode_armed {
            return;
        }
        self.mode_armed = true;
        cx.spawn(async move |this, cx| {
            let mut wait = MODE_PROBE_WAIT;
            loop {
                cx.background_executor().timer(wait).await;
                let Ok(rem) = this.update(cx, |v, _| {
                    mode_probe_remaining(v.mode_last.map_or(MODE_PROBE_WAIT, |t| t.elapsed()))
                }) else {
                    return;
                };
                match rem {
                    Some(d) => wait = d,
                    None => break,
                }
            }
            let t0 = Instant::now();
            // Story 72: la consulta ampliada trae también el estado de la barra; si no responde, la de la story 52.
            let Ok(Some((probe, scroll, gen))) = this.update(cx, |v, _| {
                v.tmux.as_ref().map(|o| {
                    (
                        o.probe_copy.clone(),
                        o.scroll.clone(),
                        v.bar.borrow().sent_ops,
                    )
                })
            }) else {
                return;
            };
            let (res, st) = cx
                .background_executor()
                .spawn(async move {
                    match scroll(TmuxOp::Query) {
                        Some(s) => (Some(s.in_mode), Some(s)),
                        None => (probe(), None),
                    }
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.mode_armed = false;
                // Con la barra en movimiento (o si envió algo mientras tanto) mandan sus propias respuestas.
                let quiet = !v.bar.borrow().busy() && v.bar.borrow().sent_ops == gen;
                if let (Some(s), true) = (st, quiet) {
                    v.bar.borrow_mut().adopt(s);
                    cx.notify();
                }
                if let (Some(m), true) = (res, quiet) {
                    if v.copy_mode != m {
                        v.log(format!("modo copia de tmux: {m}"));
                        v.copy_mode = m;
                        cx.notify();
                    }
                }
                // llegaron eventos durante la consulta: una más (acotada por el propio coalescido)
                if v.mode_last.is_some_and(|t| t > t0) {
                    v.arm_mode_probe(cx);
                }
            });
        })
        .detach();
    }

    #[cfg(feature = "test-hooks")]
    pub(crate) fn test_arm_mode_probe(&mut self, cx: &mut Context<Self>) {
        self.arm_mode_probe(cx);
    }

    /// «Recuperar terminal», paso 1 (hilo de UI, µs): limpia el estado local que pudo quedar colgado (selección/arrastre,
    /// Ctrl+Espacio, preedit IME), reenfoca el terminal y marca el foco; y lanza el paso 2 en un hilo de fondo: sacar a tmux del
    /// modo copia (sin teclas al panel) y, si el cliente murió, reenganchar a la MISMA sesión (mismo PID del proceso).
    pub(crate) fn recover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Story 72: la barra olvida cualquier arrastre y entrega lo retenido.
        self.bar.borrow_mut().reset();
        self.flush_held();
        self.selecting = false;
        self.down_here = false;
        self.swallow_space = false;
        self.preedit.clear();
        self.clear_selection();
        self.ctx_menu = None;
        self.scroll_bottom();
        self.focus.focus(window, cx);
        self.set_focused(true);
        self.log("recuperar terminal: estado local limpio y foco devuelto".into());
        cx.notify();
        let Some(ops) = self.tmux.clone() else { return };
        if self.recovering {
            return;
        }
        self.recovering = true;
        cx.spawn(async move |this, cx| {
            let rec = ops.recover.clone();
            let rep = cx.background_executor().spawn(async move { rec() }).await;
            let _ = this.update(cx, |v, cx| {
                v.recovering = false;
                if rep.copy_mode_clear {
                    if v.copy_mode {
                        v.log("modo copia de tmux: false (recuperado)".into());
                    }
                    v.copy_mode = false;
                    v.bar.borrow_mut().reset();
                }
                if agm_core::sessions::needs_reattach(v.client_exited, rep.client) {
                    v.reattach(cx);
                } else if matches!(rep.client, agm_core::sessions::ClientState::SessionGone) {
                    v.log("recuperar terminal: la sesión ya no existe en tmux; no se crea otra (usa «Iniciar sesión»)".into());
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Reabre el cliente tmux de este panel (`new -A` a la misma sesión) y sustituye la sesión de ConPTY al llegar.
    fn reattach(&mut self, cx: &mut Context<Self>) {
        let (Some(ops), Some(notify), Some(tx)) = (
            self.tmux.clone(),
            self.notify_fn.clone(),
            self.input_tx.clone(),
        ) else {
            return;
        };
        let (cols, rows) = {
            let l = self.layout.lock().unwrap();
            if l.cols == 0 {
                self.start_dims
            } else {
                (l.cols, l.rows)
            }
        };
        self.start_dims = (cols, rows);
        self.log(format!(
            "recuperar terminal: se reengancha el cliente a la misma sesión ({cols}x{rows})"
        ));
        std::thread::spawn(move || {
            let r = (ops.reopen)(cols, rows, notify);
            let _ = tx.unbounded_send(Msg::Opened(r));
        });
        cx.notify();
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// Celdas (columnas, filas) de la última medición del panel (0,0 si aún no se pintó). Diagnóstico y pruebas.
    #[cfg(feature = "test-hooks")]
    pub fn grid_size(&self) -> (u16, u16) {
        let l = self.layout.lock().unwrap();
        (l.cols, l.rows)
    }

    /// Escribe texto en la PTY como si se tecleara (gancho de pruebas `AGM_TEST_SCRIPT`, sin teclado sintético).
    #[cfg(feature = "test-hooks")]
    pub fn send_text(&self, text: &str) {
        self.write(text.as_bytes());
    }

    /// Entrega `text` por el mismo camino que WM_CHAR/IME (`input_text`, con el `InputGate`): gancho de pruebas del gate.
    #[cfg(feature = "test-hooks")]
    pub fn ime_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.route_text(text, cx);
    }

    /// Texto de WM_CHAR/IME: con un modal abierto (paleta) se desvía a su receptor y NO llega a la PTY (story 20);
    /// sin modal, a la PTY.
    fn route_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.gate.blocked() {
            self.preedit.clear();
            self.gate.deliver(ModalText::Commit(text), cx);
            return;
        }
        self.input_text(text);
        if self.copy_mode {
            self.arm_mode_probe(cx); // `q` sale del modo copia: la banda se retira tras la consulta
        }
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
            if l.cols == 0 {
                (120, 30)
            } else {
                (l.cols, l.rows)
            }
        };
        self.start_dims = (cols, rows);
        *self.status.lock().unwrap() = "Iniciando…".into();
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<Msg>();
        let tx2 = tx.clone();
        self.input_tx = Some(tx.clone());
        let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let _ = tx2.unbounded_send(Msg::Wake);
        });
        self.notify_fn = Some(notify.clone());
        self.log(format!("pty: apertura asincrona lanzada a {:.1} ms de main ({cols}x{rows}), tras el primer frame", self.ms()));
        if let Some(l) = &self.link_cfg {
            let tx_link = tx.clone();
            let root = if l.root.starts_with('/') {
                l.root.as_str()
            } else {
                "/"
            };
            self.resolver = Some(LinkResolver::new(l.backend.clone(), root, move |_seq| {
                let _ = tx_link.unbounded_send(Msg::LinkReady);
            }));
        }
        let TermConfig {
            open,
            bench,
            throughput,
            ..
        } = cfg;
        #[cfg(feature = "test-hooks")]
        let remote = cfg.remote;
        self.bench = bench;
        self.throughput = throughput;
        #[cfg(feature = "test-hooks")]
        {
            self.remote = remote;
        }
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
                if self.tmux.is_some() {
                    self.bar.borrow_mut().on_output(Instant::now());
                }
                if !self.content_logged && self.has_content() {
                    self.content_logged = true;
                    self.log(format!(
                        "pty: contenido visible a {:.1} ms de main",
                        self.ms()
                    ));
                }
                self.after_output(cx);
                self.last_wake = Instant::now();
                self.check_dead(cx);
                cx.notify();
            }
            // Una sola comprobación por ráfaga de Enter (`probe_active`); un panel muerto sin línea de tmux no emite salida,
            // así que no se espera a ninguna: el temporizador sale de la propia orden.
            Msg::Input => {
                if self.is_dead.is_some() && !self.watch.dead && !self.probe_active {
                    self.arm_probe(Duration::from_millis(1500), cx);
                }
            }
            Msg::Opened(Ok(s)) => {
                self.log(format!("pty: abierta a {:.1} ms de main", self.ms()));
                *self.slot.lock().unwrap() = Some(s);
                self.status.lock().unwrap().clear();
                // Story 52: reenganche tras morir el cliente: la banda de «Sesión terminada» ya no vale.
                if std::mem::take(&mut self.client_exited) {
                    self.ended = None;
                    self.copy_mode = false;
                    self.bar.borrow_mut().reset();
                }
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
                if let Some((w, h)) = self.metrics {
                    self.with_session(|s| {
                        s.term
                            .lock()
                            .unwrap()
                            .set_cell_px(w.round() as u16, h.round() as u16)
                    });
                }
                if let Some(b) = self.bench.take() {
                    self.start_bench(b, cx);
                }
                if let Some(t) = self.throughput.take() {
                    self.start_throughput(t, cx);
                }
                #[cfg(feature = "test-hooks")]
                if let Some(r) = self.remote.take() {
                    self.start_remote(r, cx);
                }
                self.sync_focus_now();
                self.probe_on_attach(cx);
                cx.notify();
            }
            Msg::Bar => self.bar_pump(cx),
            Msg::LinkReady => self.on_link_ready(cx),
            Msg::Opened(Err(e)) => {
                self.log(format!("pty: error al abrir: {e}"));
                *self.status.lock().unwrap() = format!("No se pudo abrir el terminal: {e}");
                self.ended = Some(format!("No se pudo abrir la sesión: {e}"));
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
                // El código de `Event::Exit` es el del cliente `tmux attach` (siempre 0): no es fiable y no se muestra (QA 24 D3).
                let _ = code;
                self.ended = Some("Sesión terminada".to_string());
                self.client_exited = true;
                self.status.lock().unwrap().clear();
            }
        }
        s.ack_wakeup();
    }

    /// Tras procesar salida: copia al portapapeles lo que la aplicación pidió por OSC 52 y, si hay una actualización
    /// sincronizada (DEC 2026) abierta, programa el repintado para cuando venza su timeout aunque no llegue más salida
    /// (sin esto, un `ESC[?2026h` sin su `l` dejaría la pantalla congelada hasta la siguiente tecla/salida).
    fn after_output(&mut self, cx: &mut Context<Self>) {
        let (clips, dl) = self
            .with_session(|s| {
                let mut ts = s.term.lock().unwrap();
                (ts.take_clipboard(), ts.sync_deadline())
            })
            .unwrap_or_default();
        for t in clips {
            cx.write_to_clipboard(ClipboardItem::new_string(t));
        }
        if let Some(dl) = dl {
            if self.sync_timer != Some(dl) {
                self.sync_timer = Some(dl);
                cx.spawn(async move |this, cx| {
                    let wait =
                        dl.saturating_duration_since(Instant::now()) + Duration::from_millis(2);
                    cx.background_executor().timer(wait).await;
                    let _ = this.update(cx, |v, cx| {
                        v.sync_timer = None;
                        v.with_session(|s| s.term.lock().unwrap().poll_sync());
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }

    fn with_session<R>(&self, f: impl FnOnce(&TermSession) -> R) -> Option<R> {
        self.slot.lock().unwrap().as_ref().map(f)
    }
    fn mode(&self) -> TermMode {
        self.with_session(|s| *s.term.lock().unwrap().term.mode())
            .unwrap_or(TermMode::empty())
    }
    fn write(&self, d: &[u8]) {
        // Una orden enviada (Enter) arma una única comprobación diferida de «¿murió el panel?» (ver `arm_probe`).
        if d.iter().any(|b| matches!(b, b'\r' | b'\n')) {
            if let Some(tx) = &self.input_tx {
                let _ = tx.unbounded_send(Msg::Input);
            }
        }
        // Story 72: mientras viaja el `cancel` de la barra (soltar en el fondo) lo tecleado espera a que tmux salga del modo
        // copia, para que no caiga en él; como mucho `HOLD_MAX` y `HELD_MAX` bytes.
        if self.tmux.is_some() && self.bar.borrow().holding(Instant::now()) {
            let mut h = self.held.borrow_mut();
            if h.len() + d.len() <= HELD_MAX {
                h.extend_from_slice(d);
                return;
            }
        }
        self.flush_held();
        self.with_session(|s| s.write(d));
    }

    /// Entrega lo retenido durante el `cancel` de la barra (en orden, antes de cualquier escritura nueva).
    fn flush_held(&self) {
        let held = std::mem::take(&mut *self.held.borrow_mut());
        if !held.is_empty() {
            self.with_session(|s| s.write(&held));
        }
    }

    // ------------------------------------------------------------ story 72 (FR-54): barra de la terminal
    /// Envía la siguiente orden de la barra (una en vuelo; la respuesta trae el estado completo).
    fn bar_pump(&mut self, cx: &mut Context<Self>) {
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
            let res = cx.background_executor().spawn(async move { f(op) }).await;
            let _ = this.update(cx, |v, cx| v.bar_done(res, cx));
        })
        .detach();
    }

    fn bar_done(&mut self, res: Option<TmuxScroll>, cx: &mut Context<Self>) {
        let in_mode = res.as_ref().map(|s| s.in_mode);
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
    fn bar_query(&mut self, cx: &mut Context<Self>) {
        if self.tmux.is_none() || self.ended.is_some() || !self.bar.borrow().stale() {
            return;
        }
        self.bar.borrow_mut().request_query();
        self.bar_pump(cx);
    }

    /// Consulta por salida (S154 (a)): se arma al PINTAR el panel (uno oculto o no maximizado queda `stale`), espera
    /// `OUTPUT_QUIET` de silencio y como mucho una cada `OUTPUT_EVERY`. Disparo único coalescido; en reposo nada armado.
    fn arm_bar_output(&mut self, cx: &mut Context<Self>) {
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
    fn bar_release_safety(&mut self, cx: &mut Context<Self>) {
        if !self.bar.borrow().dragging() {
            return;
        }
        let degraded = self.tmux.as_ref().is_some_and(|o| (o.degraded)());
        self.bar.borrow_mut().release(degraded);
        self.bar_pump(cx);
    }

    /// Fuente de la barra para este fotograma (`None` = sin sesión o panel sin sesión).
    fn bar_source(&self) -> Option<TermSource> {
        if self.ended.is_some() || self.slot.lock().unwrap().is_none() {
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

    fn sync_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let f = window.is_window_active() && self.focus.is_focused(window);
        if !f && self.ctx_menu.take().is_some() {
            cx.notify(); // el menú contextual se cierra al perder el foco la terminal o la ventana
        }
        if !f {
            // Story 82 (R55): sin foco ya no llegan los cambios de modificadores; el subrayado no puede quedarse obsoleto.
            self.link_mod = false;
            self.clear_hover(cx);
        }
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
        // Story 60 (FR-41 b): Ctrl+Shift+V / Shift+Insert pegan siempre (archivos, texto o imagen) y avisan si no hay nada.
        if (m.control && m.shift && ks.key == "v")
            || (m.shift && !m.control && !m.alt && ks.key == "insert")
        {
            self.paste_clipboard(true, cx);
            cx.notify();
            return;
        }
        // Ctrl+V pega lo mismo; solo con el portapapeles sin archivos, texto ni imagen envía 0x16 (readline/vim) como siempre.
        if m.control
            && !m.shift
            && !m.alt
            && !m.platform
            && ks.key == "v"
            && self.paste_clipboard(false, cx)
        {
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
            self.with_session(|s| s.term.lock().unwrap().term.scroll_display(sc));
            cx.notify();
            return;
        }
        if self.copy_mode {
            self.arm_mode_probe(cx); // Esc/q sacan a tmux del modo copia: la banda se retira tras la consulta
        }
        if is_text_key(ks) {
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
    fn grid_point(&self, pos: Point<Pixels>) -> (GridPoint, Side) {
        let (x, y) = self.cell_at(pos);
        let off = self
            .with_session(|s| s.term.lock().unwrap().term.grid().display_offset() as i32)
            .unwrap_or(0);
        let l = self.layout.lock().unwrap();
        let fx = (f32::from(pos.x - l.origin.x) - pad()) / l.cell_w - x as f32;
        (
            GridPoint::new(Line(y as i32 - off), Column(x)),
            if fx < 0.5 { Side::Left } else { Side::Right },
        )
    }

    fn start_selection(&mut self, pos: Point<Pixels>, clicks: usize, cx: &mut Context<Self>) {
        let (pt, side) = self.grid_point(pos);
        let ty = match clicks {
            0 | 1 => SelectionType::Simple,
            2 => SelectionType::Semantic,
            _ => SelectionType::Lines,
        };
        self.with_session(|s| {
            s.term.lock().unwrap().term.selection = Some(Selection::new(ty, pt, side))
        });
        self.selecting = true;
        self.cache.lock().unwrap().force_full = true;
        cx.notify();
    }

    fn update_selection(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        // arrastre fuera de la ventana: desplaza el historial
        let (top, bottom) = {
            let l = self.layout.lock().unwrap();
            (
                l.origin.y,
                l.origin.y + px(l.rows as f32 * l.cell_h + 2. * pad()),
            )
        };
        if pos.y < top {
            self.with_session(|s| s.term.lock().unwrap().term.scroll_display(Scroll::Delta(1)));
        } else if pos.y > bottom {
            self.with_session(|s| {
                s.term
                    .lock()
                    .unwrap()
                    .term
                    .scroll_display(Scroll::Delta(-1))
            });
        }
        let (pt, side) = self.grid_point(pos);
        self.with_session(|s| {
            if let Some(sel) = s.term.lock().unwrap().term.selection.as_mut() {
                sel.update(pt, side);
            }
        });
        cx.notify();
    }

    /// Termina el arrastre: copia lo seleccionado (copiar al seleccionar); un clic simple sin arrastre solo limpia.
    fn finish_selection(&mut self, cx: &mut Context<Self>) {
        self.selecting = false;
        let empty = self
            .with_session(|s| {
                s.term
                    .lock()
                    .unwrap()
                    .term
                    .selection
                    .as_ref()
                    .is_none_or(|x| x.is_empty())
            })
            .unwrap_or(true);
        if empty {
            self.clear_selection();
        } else {
            self.copy_selection(cx);
        }
        cx.notify();
    }

    fn selected_text(&self) -> Option<String> {
        self.with_session(|s| s.term.lock().unwrap().term.selection_to_string())
            .flatten()
            .filter(|t| !t.is_empty())
    }

    fn copy_selection(&mut self, cx: &mut Context<Self>) {
        if let Some(t) = self.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(t));
        }
    }

    /// Quita la selección; true si había una.
    fn clear_selection(&mut self) -> bool {
        self.selecting = false;
        let had = self
            .with_session(|s| s.term.lock().unwrap().term.selection.take().is_some())
            .unwrap_or(false);
        if had {
            self.cache.lock().unwrap().force_full = true;
        }
        had
    }

    /// Texto confirmado por el sistema (tecla muerta compuesta, AltGr, carácter normal, resultado de IME).
    fn input_text(&mut self, text: &str) {
        self.preedit.clear();
        if self.gate.blocked() {
            return;
        }
        if text.is_empty() {
            return;
        }
        if std::mem::take(&mut self.swallow_menu_char) {
            return;
        }
        if text == " " && std::mem::take(&mut self.swallow_space) {
            return;
        }
        self.swallow_space = false;
        self.clear_selection();
        self.scroll_bottom();
        self.write(text.as_bytes());
    }

    /// Pegado entre corchetes (DEC 2004) si la app lo pidió; si no, texto plano con CR (`agm_core::termpaste::text_bytes`).
    fn paste_text(&self, text: &str) {
        let v =
            agm_core::termpaste::text_bytes(text, self.mode().contains(TermMode::BRACKETED_PASTE));
        self.write(&v);
    }

    // ------------------------------------------------------------ pegar (story 60, FR-41 b/c)
    /// Aviso discreto (se retira solo a los 4 s; un único temporizador de una sola vez por aviso).
    fn paste_notice(&mut self, msg: impl Into<String>, cx: &mut Context<Self>) {
        self.note("pegar", msg, cx);
    }

    /// Aviso discreto al pie (pegado, story 60; modo degradado de la barra, story 72).
    fn note(&mut self, tag: &str, msg: impl Into<String>, cx: &mut Context<Self>) {
        let msg = msg.into();
        self.log(format!("{tag}: {msg}"));
        self.paste_note = Some(msg);
        self.paste_note_seq += 1;
        let seq = self.paste_note_seq;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(4)).await;
            let _ = this.update(cx, |v, cx| {
                if v.paste_note_seq == seq && v.paste_note.take().is_some() {
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Inserta rutas POSIX entrecomilladas (sin Intro; por bracketed paste si está activo). Avisa de las omitidas.
    /// `trailing`: un espacio final (soltar, story 61), para que otra ruta soltada a continuación no quede pegada a la anterior.
    fn insert_paths(
        &mut self,
        paths: &[String],
        skipped: usize,
        trailing: bool,
        cx: &mut Context<Self>,
    ) {
        let (mut txt, bad) = agm_core::termpaste::paths_text(paths);
        if !txt.is_empty() {
            if trailing {
                txt.push(' ');
            }
            self.clear_selection();
            self.scroll_bottom();
            self.paste_text(&txt);
        }
        let omitted = skipped + bad;
        if omitted > 0 {
            self.paste_notice(format!("{omitted} ruta(s) omitida(s): nombre con caracteres no admitidos o ruta no accesible desde WSL"), cx);
        }
    }

    // ------------------------------------------------------------ soltar archivos (story 61, FR-47)
    /// Hay una sesión viva donde escribir (ni terminada, ni panel muerto en tmux, ni cliente salido).
    fn session_alive(&self) -> bool {
        self.ended.is_none()
            && !self.dead_in_tmux()
            && !self.client_exited
            && self.with_session(|_| ()).is_some()
    }

    /// Inserta las rutas soltadas (POSIX absolutas): relativas al proyecto si están dentro, absolutas si están fuera o con Mayús;
    /// entrecomilladas, sin Intro, por bracketed paste si la app lo activó (`insert_paths`). Sin sesión viva: aviso y nada se escribe.
    fn drop_insert(
        &mut self,
        mut paths: Vec<String>,
        skipped: usize,
        shift: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let total = paths.len();
        let over = agm_core::termpaste::cap_drop(&mut paths);
        self.log(format!(
            "soltar: {total} ruta(s), {skipped} descartada(s), mayus={shift}"
        ));
        if !self.session_alive() {
            self.paste_notice("No hay sesión viva en este panel: no se insertó nada", cx);
            return;
        }
        self.focus.focus(w, cx);
        let rel = agm_core::termpaste::drop_paths(&self.drop_dir, &paths, shift);
        self.insert_paths(&rel, skipped, true, cx);
        if over > 0 {
            // S180: tope de 256 rutas por inserción; el aviso sustituye al de omitidas (que ya habría salido).
            self.paste_notice(
                format!(
                    "{} de {total} rutas insertadas (tope por soltar)",
                    agm_core::termpaste::MAX_DROP_PATHS
                ),
                cx,
            );
        }
    }

    /// ¿Mayús pulsada al soltar? Durante un arrastre OLE del Explorador la ventana no recibe las teclas (el bucle modal del origen
    /// las retiene) y el `MouseUp` sintético de GPUI no lleva modificadores: `Window::modifiers` no ve Mayús. Se consulta el estado
    /// físico del teclado (QA 61, D2).
    fn shift_down(w: &Window) -> bool {
        #[cfg(windows)]
        // SAFETY: llamada sin punteros; solo lee el estado del teclado.
        let key =
            unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(0x10) } < 0;
        #[cfg(not(windows))]
        let key = false;
        w.modifiers().shift || key
    }

    /// Fila(s) arrastrada(s) desde el árbol de archivos (`DragRow`).
    fn drop_rows(&mut self, d: &crate::tree_view::DragRow, w: &mut Window, cx: &mut Context<Self>) {
        // Story 78 (FR-63): todo el lote arrastrado (raíces mínimas, orden visual), una ruta por elemento, en una sola línea.
        let items = d.items(cx);
        let (paths, bad) = agm_core::termpaste::posix_paths(&items);
        self.drop_insert(paths, bad, Self::shift_down(w), w, cx);
    }

    /// Archivos soltados desde el Explorador de Windows (`ExternalPaths`): `C:\x` -> `/mnt/c/x`; UNC de otra distro o de red, rechazadas.
    fn drop_external(&mut self, d: &ExternalPaths, w: &mut Window, cx: &mut Context<Self>) {
        let raw: Vec<String> = d
            .paths()
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        let clip = agm_core::treeops::clip_from_paths(&raw, false, 0);
        let (paths, bad) = agm_core::termpaste::posix_paths(&clip.items);
        self.drop_insert(paths, bad + clip.rejected.len(), Self::shift_down(w), w, cx);
    }

    /// Pega el portapapeles: archivos (`CF_HDROP`) > texto > imagen (S88). `true` = había algo que pegar (y se atendió, aunque la
    /// imagen termine en segundo plano). `false` = nada pegable: con `notify` avisa; sin él (Ctrl+V) el llamante envía `0x16`.
    fn paste_clipboard(&mut self, notify: bool, cx: &mut Context<Self>) -> bool {
        use agm_core::termpaste::{pick, Source};
        if self.gate.blocked() {
            return true;
        }
        let clip = agm_core::treeops::clipboard();
        let (files, text, image) = (clip.has_items(), clip.has_text(), clip.has_image());
        match pick(files, text, image) {
            Source::Files => {
                match clip.get() {
                    Some(fc) if !fc.items.is_empty() => {
                        let (paths, bad) = agm_core::termpaste::posix_paths(&fc.items);
                        self.insert_paths(&paths, bad + fc.rejected.len(), false, cx);
                    }
                    Some(fc) => {
                        let why = fc
                            .rejected
                            .first()
                            .cloned()
                            .unwrap_or_else(|| "No hay archivos en el portapapeles".into());
                        self.paste_notice(why, cx);
                    }
                    None => self
                        .paste_notice("No se pudo leer la lista de archivos del portapapeles", cx),
                }
                true
            }
            Source::Text | Source::Image => {
                if text {
                    if let Some(t) = cx
                        .read_from_clipboard()
                        .and_then(|c| c.text())
                        .filter(|t| !t.is_empty())
                    {
                        self.clear_selection();
                        self.scroll_bottom();
                        self.paste_text(&t);
                        return true;
                    }
                }
                if image {
                    self.paste_image(cx);
                    return true;
                }
                if notify {
                    self.paste_notice(
                        "El portapapeles está vacío o tiene un formato que no se puede pegar",
                        cx,
                    );
                }
                false
            }
            Source::Nothing => {
                if notify {
                    self.paste_notice(
                        "El portapapeles está vacío o tiene un formato que no se puede pegar",
                        cx,
                    );
                }
                false
            }
        }
    }

    /// Imagen del portapapeles: el hilo de UI solo copia el bloque; PNG + `%TEMP%\agm-paste` en segundo plano y luego se inserta la
    /// ruta (traducida a `/mnt/c/…`) entrecomillada.
    fn paste_image(&mut self, cx: &mut Context<Self>) {
        if self.pasting_image {
            return;
        }
        let raw = match agm_core::treeops::clipboard().image() {
            Ok(Some(r)) => r,
            Ok(None) => {
                return self
                    .paste_notice("El portapapeles no tiene una imagen que se pueda pegar", cx)
            }
            Err(m) => return self.paste_notice(m, cx),
        };
        self.log(format!(
            "pegar imagen ({:?}, {} B)",
            raw.kind,
            raw.bytes.len()
        ));
        self.pasting_image = true;
        self.paste_notice("Guardando imagen…", cx);
        let task = cx.background_executor().spawn(async move {
            let png = agm_core::clipimg::to_png(&raw)?;
            drop(raw);
            let p = agm_core::pastedir::save_png(&png)?;
            let canon = agm_core::pastedir::canonical(&p);
            agm_core::model::to_wsl(&canon.to_string_lossy()).ok_or_else(|| {
                format!(
                    "La ruta temporal «{}» no es accesible desde WSL",
                    canon.display()
                )
            })
        });
        cx.spawn(async move |this, cx| {
            let r: Result<String, String> = task.await;
            let _ = this.update(cx, |v, cx| {
                v.pasting_image = false;
                match r {
                    Ok(path) => {
                        v.paste_note = None;
                        v.insert_paths(&[path], 0, false, cx);
                    }
                    Err(m) => v.paste_notice(m, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ menú contextual (story 60)
    fn open_menu(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        if self.gate.blocked() || self.ctx_menu.is_some() {
            return;
        }
        let clip = agm_core::treeops::clipboard();
        let can_paste = clip.has_items() || clip.has_text() || clip.has_image();
        let items = vec![
            (
                "Copiar",
                agm_core::shortcuts::keys("terminal.copy"),
                MenuAct::Copy,
                self.selected_text().is_some(),
            ),
            (
                "Pegar",
                agm_core::shortcuts::keys("terminal.paste"),
                MenuAct::Paste,
                can_paste,
            ),
        ];
        let sel = items.iter().position(|i| i.3).unwrap_or(0);
        self.ctx_menu = Some(CtxMenu {
            pos,
            items,
            sel,
            _guard: self.gate.block(),
        });
        cx.notify();
    }

    fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.ctx_menu.take().is_some() {
            cx.notify();
        }
    }

    fn run_menu(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(item) = self.ctx_menu.as_ref().and_then(|m| m.items.get(i).copied()) else {
            return;
        };
        if !item.3 {
            return;
        }
        self.ctx_menu = None; // suelta el guard antes de actuar
        match item.2 {
            MenuAct::Copy => self.copy_selection(cx),
            MenuAct::Paste => {
                self.paste_clipboard(true, cx);
            }
        }
        cx.notify();
    }

    fn menu_key(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(m) = &mut self.ctx_menu else { return };
        match key {
            "up" | "down" => {
                let dir: isize = if key == "down" { 1 } else { -1 };
                let mut i = m.sel as isize + dir;
                while i >= 0 && (i as usize) < m.items.len() {
                    if m.items[i as usize].3 {
                        m.sel = i as usize;
                        break;
                    }
                    i += dir;
                }
                cx.notify();
            }
            "enter" | "space" => {
                let i = m.sel;
                self.run_menu(i, cx);
            }
            _ => self.close_menu(cx), // Esc o cualquier otra tecla: cierra
        }
    }

    fn render_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = self.ctx_menu.as_ref()?;
        let t = cx.theme();
        let c = th::color;
        let rows: Vec<AnyElement> = m
            .items
            .iter()
            .enumerate()
            .map(|(i, it)| {
                let (label, hint, _, enabled) = *it;
                let on = i == m.sel && enabled;
                th::text(div().id(("term-ctx-fila", i)), t.text.base)
                    .h(px(t.heights.palette_row))
                    .flex_none()
                    .pl(px(if on {
                        t.space.s3 - t.borders.marker
                    } else {
                        t.space.s3
                    }))
                    .pr(px(t.space.s3))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(t.space.s3))
                    .when(enabled, |d| d.cursor_pointer())
                    .when(on, |d| {
                        d.bg(c(t.selection))
                            .border_l(px(t.borders.marker))
                            .border_color(c(t.accent.base))
                    })
                    .text_color(c(if !enabled {
                        t.fg.muted
                    } else if on {
                        t.fg.primary
                    } else {
                        t.fg.secondary
                    }))
                    .on_hover(cx.listener(move |this, h: &bool, _w, cx| {
                        if *h {
                            if let Some(m) = &mut this.ctx_menu {
                                if m.items.get(i).is_some_and(|x| x.3) {
                                    m.sel = i;
                                    cx.notify();
                                }
                            }
                        }
                    }))
                    .on_click(
                        cx.listener(move |this, _e: &ClickEvent, _w, cx| this.run_menu(i, cx)),
                    )
                    .child(div().flex_1().child(label))
                    .child(
                        th::text(div(), t.text.xs)
                            .flex_none()
                            .text_color(c(t.fg.muted))
                            .child(hint),
                    )
                    .into_any_element()
            })
            .collect();
        let card = div()
            .id("term-ctx-menu")
            .w(px(t.widths.ctx_menu))
            .occlude()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(c(t.bg.overlay))
            .border(px(t.borders.hairline))
            .border_color(c(t.border.default))
            .rounded(px(t.radii.lg))
            .shadow(vec![th::shadow(t.elevation.level2)])
            .on_any_mouse_down(|_e, _w, cx| cx.stop_propagation())
            // Clic fuera: cierra (el clic sigue a lo que haya debajo y decide el foco).
            .on_mouse_down_out(cx.listener(|this, _e: &MouseDownEvent, _w, cx| this.close_menu(cx)))
            .children(rows);
        Some(
            deferred(anchored().position(m.pos).snap_to_window().child(card))
                .with_priority(3)
                .into_any_element(),
        )
    }

    /// Aviso discreto de pegado: franja al pie (misma familia visual que la banda de modo copia), sin capturar el ratón.
    fn render_paste_note(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let msg = self.paste_note.clone()?;
        let t = cx.theme();
        let c = th::color;
        Some(
            th::text(div(), t.text.xs)
                .id("aviso-pegar")
                .absolute()
                .bottom_0()
                .right_0()
                .max_w_full()
                .px(px(t.space.s3))
                .py(px(t.space.s1))
                .bg(c(t.bg.raised))
                .border_t(px(t.borders.hairline))
                .border_l(px(t.borders.hairline))
                .border_color(c(t.border.default))
                .text_color(c(t.fg.primary))
                .child(msg)
                .into_any_element(),
        )
    }

    fn cell_at(&self, pos: Point<Pixels>) -> (usize, usize) {
        let l = self.layout.lock().unwrap();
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
    fn release_outside(
        &mut self,
        pos: Point<Pixels>,
        m: &Modifiers,
        on_bar: bool,
        cx: &mut Context<Self>,
    ) {
        // Story 82: una pulsación Ctrl consumida que acaba fuera no tiene «up» que la cierre aquí; no hay nada que enviar a tmux.
        self.link_down = None;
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
    fn has_content(&self) -> bool {
        self.with_session(|s| {
            let ts = s.term.lock().unwrap();
            let g = ts.term.grid();
            (0..g.screen_lines())
                .any(|y| (0..g.columns()).any(|x| g[Line(y as i32)][Column(x)].c > ' '))
        })
        .unwrap_or(false)
    }

    fn gate(&mut self, ev: MouseEv, cx: &App) -> bool {
        let (suppress, flag) = sep_gate(cx.has_active_drag(), self.down_here, ev);
        self.down_here = flag;
        suppress
    }

    /// Informe de ratón SGR/X10. `kind`: 0 down, 1 up, 2 move, 3 wheel. true si lo consumió el modo ratón.
    fn mouse_report(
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

    fn scroll_wheel(&self, lines: i32, pos: Point<Pixels>, m: &Modifiers) {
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
                        .lock()
                        .unwrap()
                        .term
                        .scroll_display(Scroll::Delta(if up { 1 } else { -1 }))
                });
            }
        }
        // Story 72: con tmux la rueda la mueve tmux (modo copia); el pulgar se adelanta ±5 líneas y la consulta corrige.
        if reported && self.tmux.is_some() {
            self.bar.borrow_mut().wheel(lines);
        }
    }

    // ------------------------------------------------------------ enlaces de ruta (story 82)
    /// ¿`pos` cae dentro de la rejilla (no en el relleno ni bajo la última fila)?
    fn in_grid(&self, pos: Point<Pixels>) -> bool {
        let l = self.layout.lock().unwrap();
        let (x, y) = (
            f32::from(pos.x - l.origin.x) - pad(),
            f32::from(pos.y - l.origin.y) - pad(),
        );
        x >= 0. && y >= 0. && x < l.cell_w * l.cols as f32 && y < l.cell_h * l.rows as f32
    }

    /// Candidatos bajo `pos`, por prioridad: OSC 8 y luego la gramática sobre la línea lógica (unida, solo la fila). Lee la
    /// rejilla VISIBLE (`Line(y - display_offset)`: scrollback y modo copia).
    fn cands_at(&self, pos: Point<Pixels>) -> Vec<(Cand, Vec<Span>)> {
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
    fn detect_hit(&self, pos: Point<Pixels>, submit: bool) -> Option<Hit> {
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
    fn refresh_hover(&mut self, submit: bool, cx: &mut Context<Self>) {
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

    fn clear_hover(&mut self, cx: &mut Context<Self>) {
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
    fn on_link_down(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        self.down_here = false; // el clic no empezó «aquí» para tmux: su up y sus movimientos se suprimen (`sep_gate`)
        self.last_pos = Some(pos);
        self.hover_cell = None;
        self.close_menu(cx);
        let cand = self.detect_hit(pos, true).map(|h| h.cand);
        self.link_down = Some(cand);
    }

    /// «Up» de una pulsación Ctrl consumida: si el candidato recalculado en el mismo sitio coincide y está validado, abre.
    fn on_link_up(&mut self, down: Option<Cand>, pos: Point<Pixels>, cx: &mut Context<Self>) {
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
    fn on_link_ready(&mut self, cx: &mut Context<Self>) {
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
                let ready = this
                    .update(cx, |v, _| v.quiet_for(quiet_ms))
                    .unwrap_or(false);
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
                        *v.probe.lock().unwrap() = Probe {
                            armed: true,
                            ch,
                            t0: Some(Instant::now()),
                            ..Default::default()
                        };
                        v.input_text(&ch.to_string());
                    })
                    .is_ok();
                if !ok {
                    return;
                }
                let t_start = Instant::now();
                loop {
                    exec.timer(Duration::from_millis(1)).await;
                    let fin = this
                        .update(cx, |v, _| v.probe.lock().unwrap().t2p.is_some())
                        .unwrap_or(true);
                    if fin || t_start.elapsed() > Duration::from_secs(1) {
                        break;
                    }
                }
                let _ = this.update(cx, |v, _| {
                    let mut p = v.probe.lock().unwrap();
                    p.armed = false;
                    match (p.t0, p.t1, p.t2p) {
                        (Some(t0), Some(t1), Some(t2p)) => {
                            let ms = |a: Instant, b: Instant| {
                                b.saturating_duration_since(a).as_secs_f64() * 1000.
                            };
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
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                exec.timer(Duration::from_millis(120 + (seed >> 58))).await; // jitter para no sincronizar con vsync
            }
            done(res);
            cx.update(|cx| cx.quit());
        })
        .detach();
    }

    // ------------------------------------------------------------ bench de throughput (NFR-5)
    fn start_throughput(&mut self, t: ThroughputSpec, cx: &mut Context<Self>) {
        let ThroughputSpec {
            reps,
            cases,
            quiet_ms,
            done,
        } = t;
        let tput = self.tput.clone();
        cx.spawn(async move |this, cx| {
            let exec = cx.background_executor().clone();
            let _ = wait_quiet(&this, cx, quiet_ms, Duration::from_secs(120)).await;
            let mut out: Vec<ThroughputCase> = Vec::new();
            for (name, cmd) in &cases {
                let mut case = ThroughputCase {
                    name: name.clone(),
                    ..Default::default()
                };
                for _rep in 0..reps {
                    exec.timer(Duration::from_millis(300)).await;
                    let b0 = this
                        .update(cx, |v, _| v.with_session(|s| s.bytes_total()).unwrap_or(0))
                        .unwrap_or(0);
                    let t0 = Instant::now();
                    {
                        let mut t = tput.lock().unwrap();
                        t.frames.clear();
                        t.durs.clear();
                        t.active = true;
                    }
                    let _ = this.update(cx, |v, _| v.write(cmd.as_bytes()));
                    // espera al marcador en la rejilla (fin de la salida); sondeo cada 5 ms
                    let mut t_mark: Option<Instant> = None;
                    while t0.elapsed() < Duration::from_secs(300) {
                        exec.timer(Duration::from_millis(5)).await;
                        let seen = this
                            .update(cx, |v, _| {
                                v.with_session(|s| s.screen_text().contains("__DONE__"))
                                    .unwrap_or(false)
                            })
                            .unwrap_or(true);
                        if seen {
                            t_mark = Some(Instant::now());
                            break;
                        }
                    }
                    // el frame que contiene el marcador: primer paint posterior a la detección
                    let mut t_end = None;
                    if let Some(tm) = t_mark {
                        for _ in 0..100 {
                            exec.timer(Duration::from_millis(2)).await;
                            if let Some(f) = tput.lock().unwrap().frames.iter().find(|f| **f >= tm)
                            {
                                t_end = Some(*f);
                                break;
                            }
                        }
                    }
                    let (frames, durs): (Vec<Instant>, Vec<f64>) = {
                        let mut t = tput.lock().unwrap();
                        t.active = false;
                        (std::mem::take(&mut t.frames), std::mem::take(&mut t.durs))
                    };
                    let b1 = this
                        .update(cx, |v, _| v.with_session(|s| s.bytes_total()).unwrap_or(0))
                        .unwrap_or(0);
                    match t_end.or(t_mark) {
                        Some(end) => {
                            let total = end.duration_since(t0).as_secs_f64();
                            // paradas > 100 ms (story 36): cuándo ocurren y cuánto duró el paint de cada lado
                            for (i, w) in frames.windows(2).enumerate() {
                                let dt = w[1].duration_since(w[0]).as_secs_f64() * 1000.;
                                if w[0] >= t0 && w[1] <= end && dt > 100. {
                                    let d = |k: usize| durs.get(k).copied().unwrap_or(f64::NAN);
                                    case.stalls.push([
                                        _rep as f64,
                                        w[0].duration_since(t0).as_secs_f64() * 1000.,
                                        dt,
                                        d(i),
                                        d(i + 1),
                                    ]);
                                }
                            }
                            let fr: Vec<Instant> = frames
                                .into_iter()
                                .filter(|f| *f >= t0 && *f <= end)
                                .collect();
                            let mut dts: Vec<f64> = fr
                                .windows(2)
                                .map(|w| w[1].duration_since(w[0]).as_secs_f64() * 1000.)
                                .collect();
                            if dts.is_empty() {
                                dts.push(0.);
                            }
                            case.total_ms.push(total * 1000.);
                            case.frames.push(fr.len() as f64);
                            case.fps.push(fr.len() as f64 / total);
                            case.p99_frame_ms.push(pct(&dts, 99.));
                            case.max_frame_ms
                                .push(dts.iter().cloned().fold(0., f64::max));
                            case.bytes.push((b1 - b0) as f64);
                            case.mb_per_s.push((b1 - b0) as f64 / 1e6 / total);
                        }
                        None => case.failed += 1,
                    }
                    let _ = wait_quiet(&this, cx, quiet_ms, Duration::from_secs(60)).await;
                    let _ = this.update(cx, |v, _| v.write(b"clear\r"));
                    exec.timer(Duration::from_millis(400)).await;
                }
                out.push(case);
            }
            done(out);
            cx.update(|cx| cx.quit());
        })
        .detach();
    }

    // ------------------------------------------------------------ modo remoto (verificación visual/automática)
    /// Lee líneas nuevas del fichero y las ejecuta:
    /// `w <texto>` escribe bytes crudos en la PTY (escapes `\r \n \e \t \\ \xHH`), `type <texto>` entra por el camino de
    /// texto (como WM_CHAR), `dump <ruta>` vuelca estado + pantalla, `sel c0 r0 c1 r1` selecciona (coordenadas de pantalla),
    /// `copy` copia la selección, `paste` pega el portapapeles, `clip <ruta>` vuelca el portapapeles, `scrollup <n>`/`scrolldown <n>`, `quit`.
    #[cfg(feature = "test-hooks")]
    fn start_remote(&mut self, file: std::path::PathBuf, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut done = 0usize;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                let txt = std::fs::read_to_string(&file).unwrap_or_default();
                let lines: Vec<String> = txt.lines().map(String::from).collect();
                while done < lines.len() {
                    let l = lines[done].clone();
                    done += 1;
                    if l == "quit" {
                        let _ = cx.update(|cx| cx.quit());
                        return;
                    }
                    if this.update(cx, |v, cx| v.remote_cmd(&l, cx)).is_err() {
                        return;
                    }
                }
            }
        })
        .detach();
    }

    #[cfg(feature = "test-hooks")]
    fn remote_cmd(&mut self, l: &str, cx: &mut Context<Self>) {
        let l = l.trim_start_matches('\u{feff}');
        if let Some(x) = l.strip_prefix("w ") {
            self.write(&unescape(x));
        } else if let Some(x) = l.strip_prefix("type ") {
            let t = String::from_utf8_lossy(&unescape(x)).into_owned();
            self.input_text(&t);
        } else if let Some(p) = l.strip_prefix("dump ") {
            let d = self
                .with_session(|s| {
                    let ts = s.term.lock().unwrap();
                    let g = ts.term.grid();
                    let l = self.layout.lock().unwrap();
                    format!(
                        "ALT_SCREEN={}\nSIZE={}x{} GEOM={},{},{},{},{}\nOFFSET={}\nCURSOR={},{}\nMODE={:?}\nSELECTED={:?}\n---\n{}",
                        ts.is_alt_screen(),
                        g.columns(),
                        g.screen_lines(),
                        f32::from(l.origin.x),
                        f32::from(l.origin.y),
                        l.cell_w,
                        l.cell_h,
                        pad(),
                        g.display_offset(),
                        g.cursor.point.line.0,
                        g.cursor.point.column.0,
                        ts.term.mode(),
                        ts.term.selection_to_string(),
                        ts.screen_text()
                    )
                })
                .unwrap_or_default();
            let _ = std::fs::write(p, d);
        } else if let Some(a) = l.strip_prefix("sel ") {
            let n: Vec<i32> = a
                .split_whitespace()
                .filter_map(|v| v.parse().ok())
                .collect();
            if n.len() == 4 {
                self.with_session(|s| {
                    let mut ts = s.term.lock().unwrap();
                    let off = ts.term.grid().display_offset() as i32;
                    let mut sel = Selection::new(
                        SelectionType::Simple,
                        GridPoint::new(Line(n[1] - off), Column(n[0] as usize)),
                        Side::Left,
                    );
                    sel.update(
                        GridPoint::new(Line(n[3] - off), Column(n[2] as usize)),
                        Side::Right,
                    );
                    ts.term.selection = Some(sel);
                });
                self.cache.lock().unwrap().force_full = true;
                cx.notify();
            }
        } else if l == "paste" {
            self.paste_clipboard(true, cx);
        } else if l == "ctrlv" {
            if !self.paste_clipboard(false, cx) {
                self.write(&[0x16]);
            }
        } else if let Some(p) = l.strip_prefix("menu ") {
            // `menu <x> <y>` abre el menú contextual en esa posición de ventana; `menu-run <n>` ejecuta la fila n.
            let n: Vec<f32> = p
                .split_whitespace()
                .filter_map(|v| v.parse().ok())
                .collect();
            if n.len() == 2 {
                self.open_menu(point(px(n[0]), px(n[1])), cx);
            }
        } else if let Some(p) = l.strip_prefix("menu-run ") {
            self.run_menu(p.trim().parse().unwrap_or(0), cx);
        } else if l == "copy" {
            self.copy_selection(cx);
        } else if let Some(p) = l.strip_prefix("clip ") {
            let t = cx
                .read_from_clipboard()
                .and_then(|c| c.text())
                .unwrap_or_default();
            let _ = std::fs::write(p, t);
        } else if let Some(n) = l.strip_prefix("scrollup ") {
            let n: i32 = n.trim().parse().unwrap_or(1);
            self.with_session(|s| s.term.lock().unwrap().term.scroll_display(Scroll::Delta(n)));
            cx.notify();
        } else if let Some(n) = l.strip_prefix("scrolldown ") {
            let n: i32 = n.trim().parse().unwrap_or(1);
            self.with_session(|s| {
                s.term
                    .lock()
                    .unwrap()
                    .term
                    .scroll_display(Scroll::Delta(-n))
            });
            cx.notify();
        }
    }

    fn quiet_for(&self, ms: u64) -> bool {
        self.with_session(|s| {
            s.last_output_at()
                .is_some_and(|t| t.elapsed() >= Duration::from_millis(ms))
                && s.screen_text().chars().any(|c| !c.is_whitespace())
        })
        .unwrap_or(false)
    }
}

/// Espera a que la salida lleve `quiet_ms` en silencio (y haya contenido), hasta `max`.
async fn wait_quiet(
    this: &WeakEntity<TermView>,
    cx: &mut AsyncApp,
    quiet_ms: u64,
    max: Duration,
) -> bool {
    let exec = cx.background_executor().clone();
    let t = Instant::now();
    loop {
        exec.timer(Duration::from_millis(100)).await;
        let q = this
            .update(cx, |v, _| v.quiet_for(quiet_ms))
            .unwrap_or(true);
        if q || t.elapsed() > max {
            return q;
        }
    }
}

/// Escapes del modo remoto: `\r \n \e \t \\ \xHH`.
#[cfg(feature = "test-hooks")]
fn unescape(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut o = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 1 < b.len() {
            i += 1;
            match b[i] {
                b'r' => o.push(b'\r'),
                b'n' => o.push(b'\n'),
                b't' => o.push(b'\t'),
                b'e' => o.push(0x1b),
                b'\\' => o.push(b'\\'),
                b'x' if i + 2 < b.len() => {
                    if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                        o.push(v);
                        i += 2;
                    }
                }
                c => o.push(c),
            }
        } else {
            o.push(b[i]);
        }
        i += 1;
    }
    o
}

// ------------------------------------------------------------------ render
fn measure(window: &mut Window, font: &Font) -> (f32, f32) {
    let ts = window.text_system();
    let fid = ts.resolve_font(font);
    let fsize = px(font_size());
    let w = ts
        .advance(fid, fsize, 'M')
        .map(|s| f32::from(s.width))
        .unwrap_or(8.4);
    // Alto de celda = `text.terminal.line` (S45: 18 px aprobado en `ux-direccion-visual.md`), no el natural de la
    // fuente (la Nerd Font mide 19 px a 14 px de cuerpo).
    let line = agm_theme::dark().text.terminal.line;
    (w, line.max(8.))
}

impl Render for TermView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fam = crate::fonts::terminal_family();
        if fam != self.font_family {
            // La fuente del terminal cambió (Nerd Font registrada tras el primer frame): se remide y se repinta todo.
            self.font_family = fam;
            self.font = font(fam);
            self.metrics = None;
            self.cache.lock().unwrap().force_full = true;
        }
        let (cw, ch) = *self
            .metrics
            .get_or_insert_with(|| measure(window, &self.font));
        {
            let mut l = self.layout.lock().unwrap();
            l.cell_w = cw;
            l.cell_h = ch;
        }
        let (slot, slot2) = (self.slot.clone(), self.slot.clone());
        let (layout, layout2) = (self.layout.clone(), self.layout.clone());
        let (cache, cache2) = (self.cache.clone(), self.cache.clone());
        let link_paint = self.link_paint.clone();
        let hovering = self.link_hover.is_some();
        let probe = self.probe.clone();
        let tput = self.tput.clone();
        let status = self.status.lock().unwrap().clone();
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
                            &probe,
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
            let (menu, note) = (self.render_menu(cx), self.render_paste_note(cx));
            if !self.copy_mode {
                if menu.is_none() && note.is_none() {
                    return term.into_any_element();
                }
                return div()
                    .relative()
                    .size_full()
                    .child(term)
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
                    agm_core::shortcuts::keys(agm_core::shortcuts::RECOVER)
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
                .child(band)
                .children(note)
                .children(menu)
                .into_any_element();
        };
        let id = format!("sin-sesion-{}", cx.entity_id().as_u64());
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
                    .children(note),
            )
            .child(band)
            .into_any_element()
    }
}

#[allow(clippy::too_many_arguments)]
fn paint(
    slot: &Mutex<Option<TermSession>>,
    layout: &Mutex<Layout>,
    cache: &Mutex<RowCache>,
    links: &Mutex<LinkPaint>,
    probe: &Arc<Mutex<Probe>>,
    tput: &Mutex<Tput>,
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
    let mut _tput_guard = TputGuard { tput, t0: None };
    {
        let mut t = tput.lock().unwrap();
        if t.active {
            t.frames.push(Instant::now());
            _tput_guard.t0 = Some(Instant::now());
        }
    }
    let origin = bounds.origin + point(px(pad()), px(pad()));
    window.paint_quad(fill(bounds, rgb_h(def_bg())));
    let fsize = px(font_size());
    let guard = slot.lock().unwrap();
    let Some(sess) = guard.as_ref() else {
        if !status.is_empty() {
            let run = TextRun {
                len: status.len(),
                font: font_base.clone(),
                color: rgb_h(rgb3(agm_theme::dark().fg.muted)),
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
        let sel = term.selection.as_ref().and_then(|s| s.to_range(term));
        let full = c.force_full || c.offset != off || c.rows.len() != nrows || c.sel != sel;
        c.sel = sel;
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
        // Story 82 (S190): si el bucle de filas sucias toca una fila subrayada, el subrayado se descarta (la rejilla cambió);
        // el siguiente evento de ratón vuelve a detectar.
        {
            let mut lp = links.lock().unwrap();
            if !lp.spans.is_empty() && dirty.iter().any(|r| lp.spans.iter().any(|sp| sp.0 == *r)) {
                lp.spans.clear();
                lp.stale = true;
            }
        }
        term.reset_damage();
        c.force_full = false;
        c.offset = off;
        c.rebuilt_last = dirty.len();
        for r in dirty {
            let row = build_row(term, r, off, ncols, sel);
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
                point(
                    origin.x + px(*c0 as f32 * cw),
                    origin.y + px(row as f32 * ch),
                ),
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
            let line =
                window
                    .text_system()
                    .shape_line(r.text.clone().into(), fsize, &[run], Some(fw));
            let p = point(
                origin.x + px(r.col as f32 * cw),
                origin.y + px(row as f32 * ch),
            );
            let _ = line.paint(p, px(ch), TextAlign::Left, None, window, cx);
        }
    }
    drop(c);
    // Story 82 (S197): subrayado hairline del enlace bajo el puntero, con el acento del tema.
    {
        let lp = links.lock().unwrap();
        if !lp.spans.is_empty() {
            let accent = th::color(agm_theme::dark().accent.base);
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
    if let Some((row, col, shape, cell_c)) = cursor {
        let b = Bounds::new(
            point(
                origin.x + px(col as f32 * cw),
                origin.y + px(row as f32 * ch),
            ),
            size(px(cw), px(ch)),
        );
        let cc = rgb_h(rgb3(agm_theme::dark().terminal.cursor));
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
                            color: rgb_h(def_bg()),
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
        let fg = rgb_h(def_fg());
        let n = preedit.chars().count();
        let p = point(
            origin.x + px(cur_col as f32 * cw),
            origin.y + px(cur_row as f32 * ch),
        );
        window.paint_quad(fill(
            Bounds::new(p, size(px(n as f32 * cw), px(ch))),
            rgb_h(def_bg()),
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
        let rows = layout.lock().unwrap().rows as f32;
        let run = TextRun {
            len: status.len(),
            font: font_base.clone(),
            color: rgb_h(rgb3(agm_theme::dark().status.error.fg)),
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
            if (a == '>' || a == '\u{276f}')
                && (b == ' ' || b == '\u{a0}')
                && row[Column(c + 2)].c == ch
            {
                return true;
            }
        }
    }
    cp.column.0 > 0 && g[cp.line][Column(cp.column.0 - 1)].c == ch
}

fn build_row(
    term: &Term<Listener>,
    r: usize,
    off: i32,
    ncols: usize,
    sel: Option<SelectionRange>,
) -> RowData {
    let line = &term.grid()[Line(r as i32 - off)];
    let colors = term.colors();
    let mut rd = RowData::default();
    for col in 0..ncols {
        let cell = &line[Column(col)];
        let fl = cell.flags;
        if fl.contains(Flags::WIDE_CHAR_SPACER) || fl.contains(Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        let mut fg = resolve(
            cell.fg,
            colors,
            true,
            fl.contains(Flags::BOLD) && !fl.contains(Flags::DIM),
        );
        let mut bg = resolve(cell.bg, colors, false, false);
        if fl.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        // Texto seleccionado: fondo `terminal.selection` (acento al 22 % oscurecido, NFR-8 sobre todo el texto) y el texto
        // conserva su color (decisión de la story 23 con capturas: docs/qa/capturas-23); antes se invertía el vídeo.
        if sel.is_some_and(|s| s.contains(GridPoint::new(Line(r as i32 - off), Column(col)))) {
            fg = selected_fg(fg, fl.contains(Flags::INVERSE) || bg != def_bg());
            bg = rgb3(agm_theme::dark().terminal.selection);
        }
        if fl.contains(Flags::DIM) {
            fg = dim(fg);
        }
        let wide = fl.contains(Flags::WIDE_CHAR);
        if bg != def_bg() {
            let w = if wide { 2 } else { 1 };
            let bh = rgb_h(bg);
            match rd.bgs.last_mut() {
                Some(l) if l.1 == col && l.2 == bh => l.1 += w,
                _ => rd.bgs.push((col, col + w, bh)),
            }
        }
        let ch = if fl.contains(Flags::HIDDEN) {
            ' '
        } else {
            cell.c
        };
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
                !r.wide
                    && r.fg == fgh
                    && r.bold == bold
                    && r.italic == italic
                    && r.ul == ul
                    && r.strike == strike
                    && r.col + r.text.chars().count() == col
            });
        if can_join {
            rd.runs.last_mut().unwrap().text.push_str(&text);
        } else {
            rd.runs.push(Run {
                col,
                text,
                fg: fgh,
                bold,
                italic,
                ul,
                strike,
                wide,
            });
        }
    }
    rd
}

// ------------------------------------------------------------------ colores
/// Color del texto de una celda seleccionada (QA 23 D1): con vídeo inverso o fondo propio el `fg` suele ser oscuro
/// (1,3:1 sobre `terminal.selection`), así que pasa a `terminal.fg`; igual si su contraste con la selección no llega a
/// 4,5:1 (NFR-8). La selección normal conserva el color del texto.
fn selected_fg(fg: Rgb3, own_bg: bool) -> Rgb3 {
    let th = &agm_theme::dark().terminal;
    let fg_u32 = (fg.0 as u32) << 16 | (fg.1 as u32) << 8 | fg.2 as u32;
    if own_bg || agm_theme::contrast(fg_u32, th.selection) < agm_theme::Min::Text.ratio() {
        rgb3(th.fg)
    } else {
        fg
    }
}

fn resolve(
    c: Color,
    colors: &alacritty_terminal::term::color::Colors,
    fg: bool,
    bold: bool,
) -> Rgb3 {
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
                NamedColor::Foreground | NamedColor::BrightForeground => def_fg(),
                NamedColor::Background => def_bg(),
                NamedColor::DimForeground => rgb3(agm_theme::dark().fg.muted),
                NamedColor::Cursor => rgb3(agm_theme::dark().terminal.cursor),
                _ if idx < 16 => {
                    if bold && idx < 8 && fg {
                        ansi(idx + 8)
                    } else {
                        ansi(idx)
                    }
                }
                _ if (259..=266).contains(&idx) => {
                    let b = ansi(idx - 259);
                    dim(b)
                }
                _ => def_fg(),
            }
        }
    }
}
/// Atenúa un color (SGR 2) a 2/3; se calcula en u16 (en u8, `255 * 2` desbordaba).
fn dim(c: Rgb3) -> Rgb3 {
    let f = |v: u8| (v as u16 * 2 / 3) as u8;
    (f(c.0), f(c.1), f(c.2))
}
pub fn rgb_h(c: Rgb3) -> Hsla {
    rgb((c.0 as u32) << 16 | (c.1 as u32) << 8 | c.2 as u32).into()
}

// ------------------------------------------------------------------ entrada de texto (WM_CHAR / IME)
fn utf16_len(s: &str) -> usize {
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
        let n = utf16_len(&self.preedit);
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
        if self.preedit.is_empty() {
            None
        } else {
            Some(0..utf16_len(&self.preedit))
        }
    }

    fn unmark_text(&mut self, _w: &mut Window, cx: &mut Context<Self>) {
        self.preedit.clear();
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
        let had_preedit = !self.preedit.is_empty();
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
            self.gate.deliver(ModalText::Preedit(new_text), cx);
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
                let c = s.term.lock().unwrap().term.grid().cursor.point;
                (c.line.0.max(0) as usize, c.column.0)
            })
            .unwrap_or((0, 0));
        let l = self.layout.lock().unwrap();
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

#[cfg(test)]
mod tests {
    use super::{dim, mode_probe_remaining, selected_fg, sep_gate, MouseEv::*, MODE_PROBE_WAIT};
    use std::time::Duration;

    /// Story 52 (S95): la consulta de modo copia espera a que cese la actividad de ratón/teclas y es UNA sola (sin sondeo).
    #[test]
    fn la_consulta_de_modo_copia_se_difiere_hasta_que_cese_la_actividad() {
        assert_eq!(MODE_PROBE_WAIT, Duration::from_millis(150));
        assert_eq!(
            mode_probe_remaining(Duration::ZERO),
            Some(MODE_PROBE_WAIT),
            "evento justo ahora: espera la ventana entera"
        );
        assert_eq!(
            mode_probe_remaining(Duration::from_millis(100)),
            Some(Duration::from_millis(50))
        );
        assert_eq!(
            mode_probe_remaining(MODE_PROBE_WAIT),
            None,
            "150 ms callado: consultar"
        );
        assert_eq!(mode_probe_remaining(Duration::from_secs(5)), None);
    }

    use agm_core::term::{ansi, def_fg, rgb3};

    /// QA 23 D1: texto seleccionado sobre vídeo inverso / fondo propio -> `terminal.fg`; normal conserva su color.
    #[test]
    fn el_texto_seleccionado_siempre_se_lee() {
        let th = agm_theme::dark().terminal;
        let lum = |c: (u8, u8, u8)| {
            agm_theme::contrast(
                ((c.0 as u32) << 16) | ((c.1 as u32) << 8) | c.2 as u32,
                th.selection,
            )
        };
        // inverso: el fg es el fondo original (#111111)
        assert_eq!(selected_fg(rgb3(th.bg), true), def_fg());
        // ANSI 0 sobre fondo propio y sin fondo propio (contraste < 4,5)
        assert_eq!(selected_fg(ansi(0), true), def_fg());
        assert_eq!(selected_fg(ansi(0), false), def_fg());
        // color normal con contraste suficiente: se conserva
        assert_eq!(selected_fg(ansi(1), false), ansi(1));
        for c in [rgb3(th.bg), ansi(0), ansi(1), ansi(4)] {
            assert!(lum(selected_fg(c, c == rgb3(th.bg))) >= 4.5);
        }
    }

    #[test]
    fn arrastre_de_separador_no_llega_a_la_pty() {
        // clic normal dentro del terminal: down, arrastre y up se reportan
        let (s, h) = sep_gate(false, false, Down);
        assert_eq!((s, h), (false, true));
        assert_eq!(sep_gate(false, h, Move { pressed: true }), (false, true));
        assert_eq!(sep_gate(false, h, Up), (false, false));
        // movimiento sin botón: se reporta (modo de movimiento) y no deja marca
        assert_eq!(
            sep_gate(false, false, Move { pressed: false }),
            (false, false)
        );
        // arrastre de separador con GPUI ya activo: nada llega a la PTY ni se inicia selección
        assert_eq!(sep_gate(true, false, Down), (true, false));
        assert_eq!(sep_gate(true, false, Move { pressed: true }), (true, false));
        assert_eq!(sep_gate(true, false, Up), (true, false));
        // el puntero entra al terminal con el botón pulsado ANTES de que GPUI active el arrastre (umbral de píxeles),
        // o tras cerrarlo: el botón no se pulsó aquí, así que ni movimiento ni soltar se reportan
        assert_eq!(
            sep_gate(false, false, Move { pressed: true }),
            (true, false)
        );
        assert_eq!(sep_gate(false, false, Up), (true, false));
        // y después todo vuelve a la normalidad (nada pegado)
        assert_eq!(sep_gate(false, false, Down), (false, true));
    }

    #[test]
    fn dim_no_desborda() {
        assert_eq!(dim((255, 255, 255)), (170, 170, 170));
        assert_eq!(dim((0, 128, 200)), (0, 85, 133));
    }

    /// Story 72: el adaptador de terminal traduce el `Element` de la barra a la política pura y avisa a la vista (que es
    /// quien envía las órdenes); pulsar-arrastrar-soltar en el fondo acaba en `cancel` y nunca queda un arrastre colgado.
    #[test]
    fn adaptador_de_terminal_arrastre_y_soltar() {
        use super::{Msg, TermSource};
        use crate::scrollbar::ScrollSource;
        use agm_core::tmuxscroll::{BarCtl, TmuxOp, TmuxScroll};
        use gpui::Axis;
        use std::cell::{Cell, RefCell};
        use std::rc::Rc;
        use std::sync::Arc;
        use std::time::Instant;
        let ctl = Rc::new(RefCell::new(BarCtl::default()));
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<Msg>();
        let on = Rc::new(Cell::new(false));
        let src = TermSource::Tmux {
            ctl: ctl.clone(),
            tx,
            degraded: Arc::new(|| false),
            on: on.clone(),
        };
        assert!(
            src.metrics(Axis::Vertical).is_none() && !on.get(),
            "sin estado: sin barra"
        );
        ctl.borrow_mut().adopt(TmuxScroll {
            in_mode: false,
            pane_id: "%1".into(),
            history: 100,
            pos: 0,
            alt: false,
            height: 20,
        });
        let m = src.metrics(Axis::Vertical).unwrap();
        assert_eq!((m.content, m.viewport, m.offset), (120.0, 20.0, 100.0));
        assert!(on.get());
        assert!(
            src.metrics(Axis::Horizontal).is_none(),
            "sin barra horizontal (S142)"
        );
        src.drag_start(Axis::Vertical);
        src.scroll_to(Axis::Vertical, 39.6);
        assert_eq!(
            src.metrics(Axis::Vertical).unwrap().offset,
            40.0,
            "el pulgar sigue al ratón al instante"
        );
        assert!(matches!(rx.try_recv(), Ok(Msg::Bar)));
        let now = Instant::now();
        assert_eq!(ctl.borrow_mut().next(now), Some(TmuxOp::Goto { n: 60 }));
        ctl.borrow_mut().done(None);
        src.scroll_to(Axis::Vertical, 1000.0);
        src.drag_end(Axis::Vertical);
        assert!(!ctl.borrow().dragging(), "soltar termina el arrastre");
        let mut ops = vec![];
        loop {
            let Some(op) = ctl.borrow_mut().next(now) else {
                break;
            };
            ops.push(op);
            ctl.borrow_mut().done(Some(TmuxScroll {
                in_mode: false,
                pane_id: "%1".into(),
                history: 100,
                pos: 0,
                alt: false,
                height: 20,
            }));
        }
        assert_eq!(ops, vec![TmuxOp::Cancel], "soltar en el fondo = vista viva");
        assert!(!ctl.borrow().busy() && !ctl.borrow().holding(now));
        // valores no finitos o negativos no rompen nada
        src.scroll_to(Axis::Vertical, f32::NAN);
        src.scroll_to(Axis::Vertical, -5.0);
        assert_eq!(ctl.borrow_mut().next(now), Some(TmuxOp::Goto { n: 100 }));
    }
}
