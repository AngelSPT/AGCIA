//! `TermView`: pinta una `TermSession` (rejilla de alacritty_terminal) y recibe teclado.
//!
//! - Entrada de texto por `EntityInputHandler` (registrado en cada paint): WM_CHAR/IME → `replace_text_in_range`.
//!   `on_key_down` solo atiende teclas especiales y atajos (ver `keys.rs`); si no, las teclas muertas y AltGr saldrían dobles.
//! - Arranque asíncrono: la vista se pinta sin sesión; `start()` (tras el primer frame) abre la ConPTY en un hilo y la
//!   entrega por canal. La salida de la PTY despierta a la UI por el camino de GPUI (tarea en primer plano + `cx.notify()`);
//!   no hay `RedrawWindow`/`InvalidateRect` propios (parche vsync S21).
//! - Pintado por filas sucias: `Term::damage()` indica qué filas cambiaron; solo esas se reconstruyen (runs de texto y fondos).
mod workspace;
use self::bar::HELD_MAX;
#[cfg(feature = "test-hooks")]
use self::bench::{Probe, Tput};
use self::drag_sel::DragScrollBuf;
use self::links::{Hover, LinkPaint, PendingOpen};
use self::rows::RowCache;
use crate::input_gate::{InputGate, ModalText};
use crate::scrollbar::ScrollbarState;
use agm_core::claude::AgentId;
use agm_core::diag::LockOk;
use agm_core::linkcheck::LinkResolver;
use agm_core::pty::{Command, Event};
use agm_core::session::TermSession;
use agm_core::termlink::{Cand, Target};
use agm_core::tmuxscroll::{BarCtl, TmuxOp};
use alacritty_terminal::grid::Scroll;
use alacritty_terminal::term::TermMode;
use futures::StreamExt;
use gpui::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod bar;
#[cfg(feature = "test-hooks")]
mod bench;
mod codex_approval;
mod codex_turn;
mod drag_sel;
mod input;
mod links;
mod monitor;
mod paint;
mod paste;
mod rows;
mod search;

#[cfg(feature = "test-hooks")]
pub use bench::{pct, BenchResult, BenchSpec, ThroughputCase, ThroughputSpec};

/// Tamaño de fuente del terminal en px: el zoom (story 105; 13 por defecto = token `text.terminal.size`, 8–32). La celda
/// mide `text.terminal.line` (18 a 13 px) escalada con el mismo factor.
fn font_size() -> f32 {
    crate::zoom::size() as f32
}

/// Relleno interior del terminal: `space.s1`.
fn pad() -> f32 {
    agm_theme::active().space.s1
}

/// Grosor de subrayado/tachado y del anillo del cursor hueco: el borde fino del tema.
fn hairline() -> Pixels {
    px(agm_theme::active().borders.hairline)
}

/// Grosor del cursor subrayado o en barra: el marcador del tema.
fn marker() -> f32 {
    agm_theme::active().borders.marker
}

/// Cómo abrir la sesión (lo aporta la app; el crate de UI no conoce wsl/tmux). Se ejecuta en un hilo de fondo.
pub type Opener =
    Box<dyn FnOnce(u16, u16, Arc<dyn Fn() + Send + Sync>) -> std::io::Result<TermSession> + Send>;

pub struct TermConfig {
    pub open: Opener,
    /// Agente del comando de lanzamiento, usado cuando no hay un comando en primer plano concluyente.
    pub launch_agent: Option<AgentId>,
    /// `Some` al reanudar un agente. El valor distingue si hay un ID válido.
    pub resume_attempt: Option<bool>,
    pub t_main: Instant,
    pub log: Arc<dyn Fn(String) + Send + Sync>,
    #[cfg(feature = "test-hooks")]
    pub bench: Option<BenchSpec>,
    /// Benchmark de salida masiva (NFR-5). Excluyente con `bench`.
    #[cfg(feature = "test-hooks")]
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
    /// Story 95: el panel produjo su primer contenido o falló su apertura (libera su plaza en `StartQueue`).
    StartDone,
    /// Apareció o desapareció el diálogo de comando de Codex.
    CodexApprovalChanged,
    /// Cambió la evidencia visible de fin de turno en Codex.
    CodexTurnChanged,
}

/// Reabre el cliente tmux de ESTE panel (`new -A` a la misma sesión): nunca crea otra sesión ni toca el proceso del panel.
pub type Reopen = Arc<
    dyn Fn(u16, u16, Arc<dyn Fn() + Send + Sync>) -> std::io::Result<TermSession> + Send + Sync,
>;

/// Story 160 (FR-109, S334): captura y búsqueda del scrollback de ESTE panel por el helper (`HelperPool::capture`).
/// Bloqueante: llamar desde un hilo de fondo.
pub type CaptureFn = Arc<
    dyn Fn(&str, bool) -> Result<agm_proto::CaptureData, agm_core::termsearch::Fail> + Send + Sync,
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
    /// Contexto de Ctrl+V del panel de esta sesión. Bloqueante y sin caché.
    pub paste_context: agm_core::tmuxscroll::PasteFn,
    /// Story 72: ¿el canal va por `wsl.exe` (helper sin la feature `tmux`)? Sin E/S. Con él, sin consultas por salida y el
    /// arrastre se aplica una vez al soltar (S155).
    pub degraded: Arc<dyn Fn() -> bool + Send + Sync>,
    /// Story 82 (S193): `(pane_current_path, $HOME)` del panel por tmux (`ScrollRoute::cwd_for_session`); `None` = no se pudo.
    pub cwd: agm_core::tmuxscroll::CwdFn,
    /// Story 160 (FR-109): búsqueda en el scrollback vía helper (`HelperPool::capture`).
    pub capture: CaptureFn,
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

pub struct TermView {
    workspace_generation: u64,
    /// Puerta de entrada de la ventana (story 19): cerrada con un modal abierto, el texto/IME no llega a la PTY.
    gate: InputGate,
    /// Cancelación del modo copia de tmux por el core (story 19); ver `TermConfig::cancel_copy`.
    cancel_copy: Option<Arc<dyn Fn() + Send + Sync>>,
    is_dead: Option<DeadProbe>,
    nonce: String,
    resume_attempt: Option<bool>,
    launch_agent: Option<AgentId>,
    approval: codex_approval::Approval,
    approval_seq: u64,
    codex_turn: codex_turn::Observation,
    /// Detección del panel muerto (máquina pura de `agm-core`: consultas puntuales, sin sondeo).
    watch: agm_core::empty::DeadWatch,
    /// Se envió una orden (Enter) y aún no se programó la comprobación diferida; ver `arm_probe`.
    input_tx: Option<futures::channel::mpsc::UnboundedSender<Msg>>,
    probe_active: bool,
    last_wake: Instant,
    slot: Arc<Mutex<Option<TermSession>>>,
    layout: Arc<Mutex<Layout>>,
    cache: Arc<Mutex<RowCache>>,
    #[cfg(feature = "test-hooks")]
    probe: Arc<Mutex<Probe>>,
    status: Arc<Mutex<String>>,
    focus: FocusHandle,
    font: Font,
    /// Familia con la que se creó `font` (la Nerd Font se registra tras el primer frame, ver `fonts`).
    font_family: &'static str,
    metrics: Option<(f32, f32)>,
    /// Zoom (px) con el que se midió `metrics`; si cambia, se remide (story 105).
    zoom_px: u32,
    /// texto en composición IME; se envía a la PTY solo al confirmarse
    preedit: String,
    /// Ctrl+Espacio: el WM_CHAR ' ' posterior se descarta (ya se envió NUL en keydown)
    swallow_space: bool,
    /// QA 60 D2: la tecla que cierra el menú contextual no debe escribirse en el shell (su WM_CHAR llega ya con el menú cerrado).
    swallow_menu_char: bool,
    focused: bool,
    cfg: Option<TermConfig>,
    #[cfg(feature = "test-hooks")]
    bench: Option<BenchSpec>,
    start_dims: (u16, u16),
    log: Option<Arc<dyn Fn(String) + Send + Sync>>,
    t_main: Instant,
    #[cfg(feature = "test-hooks")]
    tput: Arc<Mutex<Tput>>,
    /// arrastre de selección en curso (botón izquierdo sin modo ratón de la aplicación, o con Shift)
    selecting: bool,
    /// Búfer de selección con scroll durante el arrastre (con tmux `scrolling_history == 0`).
    drag_buf: Arc<Mutex<DragScrollBuf>>,
    /// Última posición del puntero durante el arrastre de selección (para el auto-scroll fuera de bordes).
    drag_pos: Option<Point<Pixels>>,
    /// Temporizador ligero de auto-scroll activo mientras el arrastre está fuera de `top..bottom` (0 wakeups en reposo).
    autoscroll_active: bool,
    /// Contador de generación del auto-scroll para cancelar al instante al volver/soltar/limpiar.
    autoscroll_gen: u64,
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
    /// Story 91 (R4): se está sacando a tmux del modo copia antes de entregar una tecla; lo tecleado espera en `held`.
    leaving_copy: Cell<bool>,
    /// Story 60 (FR-41 b/c): menú contextual propio (Copiar/Pegar), aviso discreto de pegado y captura en curso.
    ctx_menu: Option<CtxMenu>,
    paste_note: Option<String>,
    paste_note_seq: u64,
    pasting_image: bool,
    /// Confirmación de pegado multilínea y consulta de Ctrl+V en vuelo.
    pending_paste: Option<PendingPaste>,
    ctrl_v_busy: bool,
    /// Story 160 (FR-109): banda de búsqueda en el historial del terminal (`Ctrl+Shift+F`).
    search: search::TermSearch,
    /// Solo verificación: portapapeles simulado (nunca se toca el del sistema cuando está presente).
    #[cfg(feature = "test-hooks")]
    fake_clip: Option<String>,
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
    #[cfg(feature = "test-hooks")]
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

/// Story 158 (FR-112, S336): pegado multilínea a la espera de confirmación («Pegar N líneas»). Mientras existe, el `ModalGuard`
/// cierra el `InputGate` y Intro lo pega, Esc lo cancela (sin escribir nada en la PTY).
struct PendingPaste {
    text: String,
    lines: usize,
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
            resume_attempt: cfg.resume_attempt,
            launch_agent: cfg.launch_agent,
            approval: Default::default(),
            approval_seq: 0,
            codex_turn: Default::default(),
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
            #[cfg(feature = "test-hooks")]
            probe: Arc::new(Mutex::new(Probe::default())),
            status: Arc::new(Mutex::new(String::new())),
            focus,
            font: font(crate::fonts::terminal_family()),
            font_family: crate::fonts::terminal_family(),
            metrics: None,
            zoom_px: crate::zoom::size(),
            preedit: String::new(),
            swallow_space: false,
            swallow_menu_char: false,
            focused: false,
            t_main: cfg.t_main,
            log: Some(cfg.log.clone()),
            cfg: Some(cfg),
            #[cfg(feature = "test-hooks")]
            bench: None,
            start_dims: (0, 0),
            #[cfg(feature = "test-hooks")]
            tput: Arc::new(Mutex::new(Tput::default())),
            selecting: false,
            drag_buf: Arc::new(Mutex::new(DragScrollBuf::default())),
            drag_pos: None,
            autoscroll_active: false,
            autoscroll_gen: 0,
            down_here: false,
            tmux,
            recover_action: None,
            ctx_menu: None,
            paste_note: None,
            paste_note_seq: 0,
            pending_paste: None,
            ctrl_v_busy: false,
            search: search::TermSearch::default(),
            #[cfg(feature = "test-hooks")]
            fake_clip: None,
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
            leaving_copy: Cell::new(false),
            client_exited: false,
            workspace_generation: 0,
            content_logged: false,
            sync_timer: None,
            #[cfg(feature = "test-hooks")]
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

    /// Se pidió `respawn-pane`: esperar la respuesta de tmux con una marca nueva.
    pub(crate) fn begin_respawn(&mut self, nonce: String, resume: bool, cx: &mut Context<Self>) {
        self.clear_codex_approval(cx);
        self.clear_codex_turn(cx);
        self.nonce = nonce;
        self.workspace_generation = self.workspace_generation.wrapping_add(1);
        self.resume_attempt = resume.then_some(true);
        self.watch.begin_respawn();
        self.ended = None;
        cx.notify();
    }

    pub(crate) fn finish_respawn(&mut self, ok: bool, cx: &mut Context<Self>) {
        let step = self.watch.finish_respawn(ok, Instant::now());
        if ok {
            self.run_step(step, None, cx);
        } else {
            self.ended = Some("No se pudo reiniciar el proceso en tmux.".into());
            cx.notify();
        }
    }

    /// Mira la línea con la marca única de este lanzamiento que tmux dibuja al pie de un panel muerto (solo 2 filas; sin
    /// sondeo: se llama al llegar salida y al volver una consulta).
    fn check_dead(&mut self, cx: &mut Context<Self>) {
        let found = self
            .with_session(|s| {
                agm_core::empty::parse_dead(&s.term.lock_ok().bottom_text(2), &self.nonce)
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
                let nonce = self.nonce.clone();
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(wait).await;
                    let _ = this.update(cx, |v, cx| {
                        if v.nonce != nonce {
                            return;
                        }
                        v.watch.recheck_fired();
                        v.check_dead(cx);
                    });
                })
                .detach();
            }
            Step::Query => {
                let nonce = self.nonce.clone();
                cx.spawn(async move |this, cx| {
                    let r = cx.background_executor().spawn(async move { f() }).await;
                    let _ = this.update(cx, |v, cx| {
                        if v.nonce == nonce {
                            v.dead_result(r, found, cx);
                        }
                    });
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
                self.clear_codex_approval(cx);
                self.clear_codex_turn(cx);
                self.ended = Some(agm_core::empty::ended_message(code, self.resume_attempt));
                #[cfg(feature = "test-hooks")]
                if let Some(message) = &self.ended {
                    self.log(format!("pty: banda de sesión terminada · {message}"));
                }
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
            let nonce = self.nonce.clone();
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |v, cx| {
                    if v.nonce != nonce {
                        return;
                    }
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
                    v.search.sync_tmux_scroll(&s);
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
        self.pending_paste = None; // story 158: la confirmación de pegado también se descarta (sin escribir nada)
        self.search.reset_local();
        self.cache.lock_ok().force_full = true;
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
        self.clear_codex_turn(cx);
        let (cols, rows) = {
            let l = self.layout.lock_ok();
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
        let l = self.layout.lock_ok();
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
        if self.search_focused() {
            self.search_type_text(text, cx);
            return;
        }
        // Story 91 (R4): un commit de texto (WM_CHAR/IME) en modo copia primero sale del modo (la tecla espera al `cancel`).
        self.leave_copy_mode(cx);
        self.input_text(text);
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
            let l = self.layout.lock_ok();
            if l.cols == 0 {
                (120, 30)
            } else {
                (l.cols, l.rows)
            }
        };
        self.start_dims = (cols, rows);
        *self.status.lock_ok() = "Iniciando…".into();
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
        #[cfg(feature = "test-hooks")]
        let TermConfig {
            open,
            bench,
            throughput,
            ..
        } = cfg;
        #[cfg(not(feature = "test-hooks"))]
        let TermConfig { open, .. } = cfg;
        #[cfg(feature = "test-hooks")]
        let remote = cfg.remote;
        #[cfg(feature = "test-hooks")]
        {
            self.bench = bench;
            self.throughput = throughput;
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
                if self.selecting && self.tmux.is_some() {
                    self.with_session(|s| {
                        let mut ts = s.term.lock_ok();
                        self::input::sync_drag_buf_with_term(&self.drag_buf, &mut ts.term);
                    });
                }
                if self.tmux.is_some() {
                    self.bar.borrow_mut().on_output(Instant::now());
                }
                if self.search.open {
                    self.search.dirty_output = true;
                }
                if !self.content_logged && self.has_content() {
                    self.content_logged = true;
                    cx.emit(TermEvent::StartDone);
                    self.log(format!(
                        "pty: contenido visible a {:.1} ms de main",
                        self.ms()
                    ));
                }
                self.after_output(cx);
                self.last_wake = Instant::now();
                self.check_dead(cx);
                self.check_codex_approval(cx);
                self.check_codex_turn(cx);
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
                self.workspace_generation = self.workspace_generation.wrapping_add(1);
                *self.slot.lock_ok() = Some(s);
                self.status.lock_ok().clear();
                // Story 52: reenganche tras morir el cliente: la banda de «Sesión terminada» ya no vale.
                if std::mem::take(&mut self.client_exited) {
                    self.ended = None;
                    self.copy_mode = false;
                    self.bar.borrow_mut().reset();
                }
                // el tamaño pudo cambiar mientras se abría
                let (cols, rows) = {
                    let l = self.layout.lock_ok();
                    (l.cols, l.rows)
                };
                if (cols, rows) != self.start_dims && cols > 0 {
                    if let Some(s) = self.slot.lock_ok().as_ref() {
                        s.send(Command::Resize { cols, rows });
                    }
                }
                self.cache.lock_ok().force_full = true;
                self.drain();
                if let Some((w, h)) = self.metrics {
                    self.with_session(|s| {
                        s.term
                            .lock_ok()
                            .set_cell_px(w.round() as u16, h.round() as u16)
                    });
                }
                #[cfg(feature = "test-hooks")]
                if let Some(b) = self.bench.take() {
                    self.start_bench(b, cx);
                }
                #[cfg(feature = "test-hooks")]
                if let Some(t) = self.throughput.take() {
                    self.start_throughput(t, cx);
                }
                #[cfg(feature = "test-hooks")]
                if let Some(r) = self.remote.take() {
                    self.start_remote(r, cx);
                }
                self.sync_focus_now();
                self.probe_on_attach(cx);
                self.check_codex_approval(cx);
                self.check_codex_turn(cx);
                cx.notify();
            }
            Msg::Bar => self.bar_pump(cx),
            Msg::LinkReady => self.on_link_ready(cx),
            Msg::Opened(Err(e)) => {
                self.log(format!("pty: error al abrir: {e}"));
                *self.status.lock_ok() = format!("No se pudo abrir el terminal: {e}");
                self.ended = Some(format!("No se pudo abrir la sesión: {e}"));
                self.clear_codex_turn(cx);
                cx.emit(TermEvent::StartDone);
                cx.notify();
            }
        }
    }

    /// Vacía los eventos del core y hace ack ANTES de que el paint lea la rejilla (QA 04 obs. 2): la salida que llegue
    /// después genera un nuevo `Wakeup`.
    fn drain(&mut self) {
        let mut exited = false;
        {
            let g = self.slot.lock_ok();
            let Some(s) = g.as_ref() else { return };
            while let Ok(ev) = s.events.try_recv() {
                if let Event::Exit(code) = ev {
                    *self.status.lock_ok() = format!("[proceso terminado con código {code}]");
                    // El código de `Event::Exit` es el del cliente `tmux attach` (siempre 0): no es fiable y no se muestra (QA 24 D3).
                    let _ = code;
                    self.ended = Some("Sesión terminada".to_string());
                    self.client_exited = true;
                    exited = true;
                    self.status.lock_ok().clear();
                }
            }
            s.ack_wakeup();
        }
        if exited {
            self.stop_autoscroll();
            // el estado informativo no sobrevive a la salida del cliente
        }
    }

    /// Tras procesar salida: copia al portapapeles lo que la aplicación pidió por OSC 52 y, si hay una actualización
    /// sincronizada (DEC 2026) abierta, programa el repintado para cuando venza su timeout aunque no llegue más salida
    /// (sin esto, un `ESC[?2026h` sin su `l` dejaría la pantalla congelada hasta la siguiente tecla/salida).
    fn after_output(&mut self, cx: &mut Context<Self>) {
        let (clips, dl) = self
            .with_session(|s| {
                let mut ts = s.term.lock_ok();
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
                        if v.with_session(|s| s.term.lock_ok().poll_sync()) == Some(true) {
                            v.check_codex_turn(cx);
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }

    fn with_session<R>(&self, f: impl FnOnce(&TermSession) -> R) -> Option<R> {
        self.slot.lock_ok().as_ref().map(f)
    }

    fn mode(&self) -> TermMode {
        self.with_session(|s| *s.term.lock_ok().term.mode())
            .unwrap_or(TermMode::empty())
    }

    fn write(&self, d: &[u8]) {
        self.write_kind(d, false);
    }

    /// Pegado: como `write`, pero un pegado grande no bloquea la UI (story 91, R3): si no cabe en la cola de pegado, un hilo de
    /// fondo lo entrega con backpressure (en trozos).
    pub(super) fn write_paste(&self, d: &[u8]) {
        self.write_kind(d, true);
    }

    fn write_kind(&self, d: &[u8], paste: bool) {
        // Una orden enviada (Enter) arma una única comprobación diferida de «¿murió el panel?» (ver `arm_probe`).
        if d.iter().any(|b| matches!(b, b'\r' | b'\n')) {
            if let Some(tx) = &self.input_tx {
                let _ = tx.unbounded_send(Msg::Input);
            }
        }
        // Story 72: mientras viaja el `cancel` de la barra (soltar en el fondo) lo tecleado espera a que tmux salga del modo
        // copia, para que no caiga en él; como mucho `HOLD_MAX` y `HELD_MAX` bytes. Story 91 (R4): lo mismo mientras se sale
        // del modo copia por teclear (`leaving_copy`): la tecla nunca se adelanta a la salida del modo.
        if (self.tmux.is_some() && self.bar.borrow().holding(Instant::now()))
            || self.leaving_copy.get()
        {
            let mut h = self.held.borrow_mut();
            if h.len() + d.len() <= HELD_MAX {
                h.extend_from_slice(d);
                return;
            }
        }
        self.flush_held();
        self.with_session(|s| {
            if !paste {
                s.write(d);
            } else if !s.try_write_paste(d) {
                let (pty, d) = (s.pty.clone(), d.to_vec());
                std::thread::spawn(move || pty.write_paste(&d));
            }
        });
    }

    /// Entrega lo retenido durante el `cancel` de la barra (en orden, antes de cualquier escritura nueva). Mientras se sale del
    /// modo copia por teclear no entrega nada: lo hace `leave_copy_mode` al terminar el `cancel`.
    fn flush_held(&self) {
        if self.leaving_copy.get() {
            return;
        }
        let held = std::mem::take(&mut *self.held.borrow_mut());
        if !held.is_empty() {
            self.with_session(|s| s.write(&held));
        }
    }

    /// Story 91 (R4, FR-77): teclear en modo copia de tmux sale del modo ANTES de entregar la tecla. `copy_mode` se limpia de
    /// forma optimista; el `cancel` (`send-keys -X cancel` por `wsl.exe`, ~100-200 ms) va en un hilo de fondo y lo tecleado
    /// espera en `held` hasta que termina (orden estricto, la UI no se bloquea).
    fn leave_copy_mode(&mut self, cx: &mut Context<Self>) {
        let Some(cancel) = self.cancel_copy.clone() else {
            return;
        };
        if !self.copy_mode || self.leaving_copy.get() {
            return;
        }
        self.log("modo copia de tmux: se sale al teclear".into());
        self.copy_mode = false;
        self.leaving_copy.set(true);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .spawn(async move { cancel() })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.leaving_copy.set(false);
                v.flush_held();
                v.arm_mode_probe(cx); // resincroniza la banda con lo que diga tmux
                cx.notify();
            });
        })
        .detach();
    }

    fn sync_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let f = window.is_window_active() && self.focus.is_focused(window);
        if !f && self.ctx_menu.take().is_some() {
            cx.notify(); // el menú contextual se cierra al perder el foco la terminal o la ventana
        }
        // Story 158 (QA): la confirmación de pegado cierra el `InputGate` de TODA la ventana; si el panel pierde el foco (clic en otro
        // panel o pestaña) se descarta sin escribir nada, o el texto tecleado en el otro panel se perdería en silencio.
        if self.pending_paste.is_some() && !self.focus.is_focused(window) {
            self.pending_paste = None;
            cx.notify();
        }
        if !f {
            // Story 82 (R55): sin foco ya no llegan los cambios de modificadores; el subrayado no puede quedarse obsoleto.
            self.link_mod = false;
            self.clear_hover(cx);
            self.search.preedit.clear();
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
            let mut ts = s.term.lock_ok();
            if ts.term.grid().display_offset() != 0 {
                ts.term.scroll_display(Scroll::Bottom);
            }
        });
    }
}

/// Story 91 (R4): ¿una pulsación saca a tmux del modo copia antes de entregarse? Texto imprimible o Intro; Esc, flechas,
/// RePág, etc. siguen siendo órdenes del propio modo copia.
pub(super) fn leaves_copy_mode(copy_mode: bool, key: &str, text_key: bool) -> bool {
    copy_mode && (text_key || key == "enter")
}

#[cfg(test)]
mod tests {
    use super::{leaves_copy_mode, mode_probe_remaining, sep_gate, MouseEv::*, MODE_PROBE_WAIT};
    use agm_core::term::appearance::dim;
    use std::time::Duration;

    #[test]
    fn teclear_en_modo_copia_lo_abandona_solo_con_texto_o_intro() {
        assert!(leaves_copy_mode(true, "l", true));
        assert!(leaves_copy_mode(true, "enter", false));
        assert!(
            !leaves_copy_mode(true, "escape", false),
            "Esc: lo gestiona tmux"
        );
        assert!(!leaves_copy_mode(true, "pageup", false));
        assert!(
            !leaves_copy_mode(false, "l", true),
            "fuera del modo copia no hay nada que cancelar"
        );
        assert!(!leaves_copy_mode(false, "enter", false));
    }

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
        use super::bar::TermSource;
        use super::Msg;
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
