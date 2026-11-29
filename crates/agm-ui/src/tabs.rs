//! Espacio de trabajo con pestañas de proyecto (story 08): barra de pestañas + un `TermView` por pestaña.
//! El modelo (orden, sesiones, rutas) vive en `agm_core::model`; aquí solo se pinta y se cablean los atajos.
//!
//! Atajos (se interceptan en fase de captura, antes de que el terminal los reciba):
//! `Ctrl+Shift+T` abrir carpeta · `Ctrl+Shift+W` y `×` cerrar pestaña (mata las sesiones tmux de TODOS sus paneles; con un
//! proceso distinto del shell en primer plano piden confirmación, story 23/S42; cerrar la ventana no mata nada) ·
//! `Ctrl+Shift+F` mostrar/ocultar el árbol de archivos (story 13) · `Ctrl+Shift+P` paleta de archivos (`Ctrl+P` solo con el foco
//! fuera del terminal; en el terminal sigue a readline/claude, story 20) · `Ctrl+Shift+K` cierra la pestaña SIN terminar sus sesiones (siguen vivas en tmux; sin confirmación, S43) · `Ctrl+Shift+←/→` reordenar · `Ctrl+PgUp/PgDn` o
//! `Ctrl+(Shift+)Tab` cambiar. También: clic, `×`, `+` y arrastrar una pestaña sobre otra.
//!
//! Paneles (story 09, `panes.rs`): `Ctrl+Shift+D` dividir a la derecha · `Ctrl+Shift+E` dividir abajo (S82: TODA terminal
//! nueva es un shell, también `Ctrl+Shift+B`/`N`, sus alias, y el «+» de la story 41) · `Ctrl+Shift+X` cerrar el panel
//! (mata su sesión tmux) · `Ctrl+Shift+L` «Abrir Claude aquí» (story 40: panel `claude` nuevo, repartido como el «+»; las pestañas nuevas
//! abren un shell, sin `claude`) · `Alt+Shift+flechas` mover el foco · arrastrar un separador redimensiona.
use crate::code_view::{CodeEvent, CodeView, Gone, Next};
use crate::divider::{self, DivDrag, DividerId};
use crate::input_gate::{InputGate, ModalGuard, ModalSink, ModalText};
use crate::manual_view;
use crate::palette::{PaletteEvent, PaletteView};
use crate::panel_view::{self, Badge, CardData, PanelData};
use crate::panes::{self, TabPanes};
use crate::term_view::{TermConfig, TermEvent, TermView};
use crate::theme::{self as th, ActiveTheme};
use crate::toast::ToastHost;
use crate::tree_view::{TreeEvent, TreeView};
use crate::usage_view::{UsageEvent, UsageView};
use agm_core::claude::GitState;
use agm_core::file_menu::{self, Cmd, Row};
use agm_core::layout::{Axis, Dir, PaneKind};
use agm_core::model::{self, LiveSession, Tab, Workspace};
use agm_core::monitor::Event;
use agm_core::notify::{Notifier, WindowCtx};
use agm_core::panel::{ProjectRoot, SessionState, Snapshot};
use agm_core::panel_driver::{DriverConfig, HooksState, Link, PanelDriver, PanelStatus};
use agm_core::sessions::{self, KillTracker, Killer, PaneProc};
use agm_core::state::WindowState;
use agm_core::termlink::Target;
use agm_core::tree::{HelperPool, Root};
use futures::StreamExt;
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Árbol de archivos (story 13): qué carpeta muestra cada pestaña y el helper compartido por distro.
pub struct TreeConfig {
    pub pool: Arc<HelperPool>,
    /// Raíz del árbol de una pestaña (`None` = sin carpeta, sin árbol).
    pub root_for: Arc<dyn Fn(&Tab) -> Option<Root>>,
}

/// Panel global (story 29): el helper compartido y la distro cuyos hooks y agentes alimentan el modelo de sesiones.
pub struct PanelConfig {
    pub pool: Arc<HelperPool>,
    pub distro: String,
    /// Socket tmux de la app (`-L`): casa cada sesión de Claude con su panel por pid (story 30, QA 29 D5).
    pub socket: String,
}

/// Lo que aporta la app (el crate de UI no conoce wsl/tmux ni el disco).
pub struct WorkspaceConfig {
    pub ws: Workspace,
    /// Comando por defecto de las pestañas nuevas.
    pub cmd: String,
    /// Cómo abrir el terminal de una pestaña.
    pub make_term: Box<dyn Fn(&Tab) -> TermConfig>,
    /// Se llama tras cada cambio de pestañas/orden/activa (la app persiste `state.json`).
    pub persist: Arc<dyn Fn(&Workspace)>,
    /// Mata una sesión tmux por nombre (`true` = ya no existe). Se llama en hilos de fondo al cerrar una pestaña o un panel.
    pub kill: Killer,
    /// Conjunto de sesiones con el kill en vuelo (no se reutiliza su nombre) y anotación de los fallidos (story 19).
    pub tracker: Arc<KillTracker>,
    /// Valida una carpeta elegida (p.ej. que exista); `Err` = mensaje para la barra.
    pub check: Arc<dyn Fn(&str) -> Result<(), String>>,
    /// Sesiones vivas del servidor tmux (nombre + carpeta), para no reenganchar la de otra carpeta homónima.
    pub live: Arc<dyn Fn() -> Vec<LiveSession> + Send + Sync>,
    pub log: Arc<dyn Fn(String) + Send + Sync>,
    pub tree: Option<TreeConfig>,
    /// Procesos en primer plano de las sesiones dadas (tmux `pane_current_command`); corre en un hilo de fondo. `Err` =
    /// no se pudo comprobar. Lo usa la confirmación al cerrar una pestaña (story 23, S42).
    pub fg: Arc<dyn Fn(&[String]) -> Result<Vec<PaneProc>, String> + Send + Sync>,
    /// Marca sesiones como «restauradas» (si ya no existen en tmux se recuperan con `--continue`, story 11): lo usa la
    /// reapertura de una pestaña cerrada con `Ctrl+Shift+K` (story 23, S43).
    pub mark_restored: Arc<dyn Fn(&[String])>,
    /// `respawn-pane -k` de la sesión dada con el comando del panel (`true` = continuar la conversación: `--continue`).
    /// Corre en un hilo de fondo (S47).
    /// El último argumento es la marca única del nuevo lanzamiento (QA 24 D8).
    pub respawn: Arc<dyn Fn(&str, &str, bool, &str) + Send + Sync>,
    /// Panel global (story 29); `None` = sin driver (pruebas).
    pub panel: Option<PanelConfig>,
    /// Favoritas y recientes (story 43); `None` = no se alimentan (CLI efímeras, pruebas).
    pub folders: Option<Arc<agm_core::folders::FolderStore>>,
    /// ¿Existe cada carpeta (rutas originales, mismo orden)? Corre en un hilo de fondo al abrir el menú «Archivo»
    /// (story 44, AC3); la app lo implementa con `ExistCache` (Windows con `fs::metadata`, WSL en un lote).
    pub exists: Arc<dyn Fn(&[String]) -> Vec<bool> + Send + Sync>,
}

/// Story 80: destino de una apertura por enlace pendiente de que el editor actual resuelva sus cambios.
struct LinkOpen {
    full: String,
    root: Root,
    inside: bool,
    goto: Option<(u32, u32)>,
}

pub struct WorkspaceView {
    ws: Workspace,
    views: Vec<TabPanes>,
    cfg: WorkspaceConfig,
    /// Enfocar el terminal activo en el siguiente render (hace falta `Window`).
    focus_pending: bool,
    /// Dónde devolver el foco al cerrar la paleta (el que tenía al abrirla; tras Enter con resultado, el visor).
    restore: Restore,
    /// Foco que tenía al abrir la paleta (se copia a `restore` al cerrarla con Esc/Enter).
    prev_focus: Restore,
    /// Si el primer frame ya se presentó (antes de eso no se crea ninguna ConPTY, architecture §5).
    live: bool,
    notice: Option<String>,
    /// Story 80: apertura desde un enlace de la terminal que espera a que el visor con cambios sin guardar se resuelva
    /// (`Next::Open` solo lleva la ruta; la raíz y la posición se recuperan aquí en `open_file`).
    link_open: Option<LinkOpen>,
    /// Foco del contenedor raíz: lo toma cuando no hay pestañas, para que `Ctrl+Shift+T` siga funcionando.
    focus: FocusHandle,
    /// Desplazamiento horizontal de la barra (muchas pestañas) y última pestaña activa mostrada.
    bar_scroll: ScrollHandle,
    /// Fotogramas restantes en que se reclama el desplazamiento a la pestaña activa.
    scroll_retry: u8,
    shown_active: Option<usize>,
    /// Gancho de pruebas (`AGM_TEST_SCRIPT`): acciones separadas por `,` que se ejecutan una vez tras el primer
    /// frame, p.ej. `activate:1,move:1:0,close:2,kill:0,open:/tmp/x`. Permite verificar sin teclado sintético.
    #[cfg(feature = "test-hooks")]
    script: Option<String>,
    /// Árboles de archivos por sesión (clave única por pestaña); se crean al mostrar la pestaña y se podan al cerrarla.
    trees: HashMap<String, Entity<TreeView>>,
    tree_visible: bool,
    /// Visores de código por sesión de pestaña (story 14): se crean al abrir un archivo o al restaurar `Tab::file`.
    viewers: HashMap<String, Entity<CodeView>>,
    /// Búsqueda rápida de archivos por nombre (Ctrl+Shift+P, story 14/20).
    palette: Option<PaletteSlot>,
    /// Tamaño y posición de la ventana (story 10), actualizados al moverla/redimensionarla.
    win: Option<WindowState>,
    /// Generación del guardado con retardo: solo el último temporizador pendiente guarda (debounce).
    save_gen: u64,
    /// Puerta de entrada de ESTA ventana (story 19): la comparten sus terminales y la cierra el modal abierto.
    gate: InputGate,
    /// Diálogo «¿Cerrar «proyecto»?» abierto (story 23, S42).
    confirm: Option<CloseConfirm>,
    /// Hay una comprobación de procesos en primer plano en vuelo (no se encadenan cierres).
    checking: bool,
    /// Escala de la ventana: si cambia (otro monitor) se recargan los iconos (QA 17 obs. 3).
    scale: f32,
    /// Separador que se está arrastrando (ruta en el árbol): se pinta en acento hasta soltar (QA 23 D4).
    sep_drag: Option<Vec<bool>>,
    /// Divisor de la story 57 que se está arrastrando (se pinta en acento hasta soltar).
    div_drag: Option<DividerId>,
    /// La pestaña fija «Panel» (S43) es la activa: el cuerpo es el panel global y no un proyecto.
    panel_active: bool,
    /// Story 64 (S122): la vista especial «Uso de IA y trabajo» está abierta sobre el área principal (tiene prioridad sobre el
    /// Panel y los proyectos; Esc o cualquier cambio de pestaña vuelve). La entidad se crea al abrir por primera vez.
    usage_active: bool,
    usage: Option<Entity<UsageView>>,
    _usage_sub: Option<Subscription>,
    /// Story 67 (FR-49, S128): la vista especial del manual de usuario está abierta sobre el área principal (prioridad sobre el
    /// Panel, la vista de uso y los proyectos; Esc, × o cualquier cambio de pestaña vuelven). La entidad se crea al abrir por primera
    /// vez y se reutiliza (reabrir no duplica). `manual_prev` = quién tenía el foco al abrirla. No se persiste.
    manual_active: bool,
    manual: Option<Entity<CodeView>>,
    _manual_sub: Option<Subscription>,
    manual_prev: Restore,
    /// Desplegable «Ayuda» abierto (story 67); nunca a la vez que el de «Archivo».
    help_menu: Option<HelpMenu>,
    /// Driver del modelo de sesiones (se crea en `go_live`, tras el primer frame) y lo último que emitió.
    panel_driver: Option<PanelDriver>,
    panel_rx: Option<std::sync::mpsc::Receiver<Event>>,
    snapshot: Option<Snapshot>,
    panel_status: PanelStatus,
    /// Fila del panel seleccionada con el teclado (índice en `panel_view::targets`).
    panel_sel: Option<usize>,
    /// Story 70: desplazamiento y barra del Panel (persisten entre fotogramas).
    panel_scroll: panel_view::PanelScroll,
    /// Rama y fase `agf` de los proyectos SIN árbol creado (D4, QA 29): lectura puntual al arrancar y al mostrar el Panel, sin
    /// vigilantes ni temporizadores; los proyectos con árbol usan lo vivo de su vigilante.
    proj_info: HashMap<String, (Option<String>, Option<agm_core::agf::AgfState>)>,
    info_tx: std::sync::mpsc::Sender<(String, Option<String>, Option<agm_core::agf::AgfState>)>,
    info_rx: std::sync::mpsc::Receiver<(String, Option<String>, Option<agm_core::agf::AgfState>)>,
    panel_notify: Option<Arc<dyn Fn() + Send + Sync>>,
    /// Resultado de casar una sesión de Claude con su panel (`(proyecto, sesión tmux del panel)`; `None` = no se pudo casar).
    focus_tx: std::sync::mpsc::Sender<(String, Option<String>)>,
    focus_rx: std::sync::mpsc::Receiver<(String, Option<String>)>,
    /// Avisos de Windows (story 31): deduplicación, anfitrión WinRT y si la ventana tiene el foco (evento, sin sondeo).
    notifier: Notifier,
    toasts: Option<ToastHost>,
    window_active: bool,
    /// Desplegable «Archivo» abierto (story 44, FR-29/30, S70).
    file_menu: Option<FileMenu>,
    /// Story 52 (FR-37, §10.1 3b): guard del selector nativo de carpeta, en un CAMPO (no en el futuro) para poder soltarlo
    /// por tope de tiempo o con «Recuperar terminal» si el selector queda oculto o no responde. `pick_gen` identifica el selector vigente.
    pick_guard: Option<ModalGuard>,
    pick_gen: u64,
}

/// Tope del `ModalGuard` del selector nativo de carpeta (story 52).
const PICK_GUARD_MAX: std::time::Duration = std::time::Duration::from_secs(60);

/// Aspecto de una fila de carpeta del desplegable.
struct FolderRowState {
    favorite_row: bool,
    fav: bool,
    missing: bool,
    on: bool,
}

/// Desplegable «Archivo»: filas, selección de teclado y qué carpetas no existen (llega tras el lote en segundo plano).
/// Soltarlo suelta su `ModalGuard`: el terminal vuelve a recibir texto.
struct FileMenu {
    rows: Vec<Row>,
    sel: usize,
    missing: HashSet<String>,
    scroll: ScrollHandle,
    prev_focus: Restore,
    _guard: ModalGuard,
}

/// Desplegable «Ayuda» (story 67): una sola fila («Manual de usuario»); soltarlo suelta su `ModalGuard`.
struct HelpMenu {
    prev_focus: Restore,
    _guard: ModalGuard,
}

/// Diálogo de confirmación al cerrar una pestaña con un proceso distinto del shell en primer plano.
struct CloseConfirm {
    session: String,
    project: String,
    /// Sesiones de terminal que se terminarían (todos los paneles).
    sessions: usize,
    /// Programas en primer plano (uno por panel que no está en el shell).
    procs: Vec<String>,
    /// Algún panel de claude está en primer plano: la conversación se puede reanudar con `claude --continue`.
    claude: bool,
    /// No se pudo comprobar qué corre: se pregunta por precaución.
    unknown: bool,
    dont_ask: bool,
    /// Variante «terminal» (story 42): cierra solo este panel (id y etiqueta visible) en vez de toda la pestaña.
    pane: Option<(agm_core::layout::PaneId, String)>,
    /// Control con el foco: 0 Cancelar (inicial), 1 casilla, 2 confirmar.
    focus: usize,
    _guard: ModalGuard,
}

/// Paleta abierta: la vista (consulta, índice, resultados), la pestaña a la que pertenece y lo que la mantiene viva.
/// Soltar el slot (Esc, Enter, cambio/cierre de pestaña, destrucción de la vista) suelta su `ModalGuard`: el terminal
/// vuelve a recibir texto y se retira el receptor del texto desviado.
#[derive(Clone, Copy, PartialEq)]
enum Restore {
    Terminal,
    Tree,
    Viewer,
}

struct PaletteSlot {
    view: Entity<PaletteView>,
    session: String,
    _guard: ModalGuard,
    _sub: Subscription,
}

#[derive(Clone)]
struct DragTab(usize, String);
pub(crate) struct DragGhost(pub(crate) String);
impl Render for DragGhost {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        th::text(div(), t.text.base)
            .font_family(crate::fonts::ui_family())
            .px(px(t.space.s3))
            .py(px(t.space.s1))
            .bg(th::color(t.bg.overlay))
            .text_color(th::color(t.fg.primary))
            .rounded(px(t.radii.sm))
            .child(self.0.clone())
    }
}

/// Título de la pestaña: el nombre del proyecto (nunca el sufijo de la sesión: al cerrar el panel 0 la sesión de la
/// pestaña pasa a ser la de otro panel y el título no debe cambiar; QA 09 obs. 2).
fn title(t: &Tab) -> String {
    t.project.clone()
}

impl WorkspaceView {
    pub fn new(mut cfg: WorkspaceConfig, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut ws = std::mem::take(&mut cfg.ws);
        let gate = InputGate::new();
        // Story 10: cada pestaña recupera sus paneles y divisiones (las vistas se crean ya, pero ninguna PTY hasta `go_live`).
        let views = ws
            .tabs
            .iter()
            .map(|t| {
                TabPanes::restore(t, &cfg.cmd, |pt| {
                    Self::new_term((cfg.make_term)(pt), gate.clone(), window, cx)
                })
            })
            .collect();
        for t in ws.tabs.iter_mut() {
            t.layout = None; // el layout vivo es el de `views`
        }
        let tree_visible = !ws.tree_hidden;
        let win = Some(win_state(window));
        // Al cerrar la ventana se guarda el estado (además del guardado en cada cambio).
        let me = cx.weak_entity();
        window.on_window_should_close(cx, move |_w, cx| {
            // Story 34: con cambios sin guardar en el editor, cerrar la ventana pide confirmación (no se cierra aún).
            let blocked = me.update(cx, |this, cx| {
                this.save_now();
                // Story 44 (QA 43 D2): el hilo de guardado de `folders.json` se vacía antes de cerrar (última apertura incluida).
                if let Some(f) = &this.cfg.folders {
                    f.flush();
                }
                this.guard_window(cx)
            });
            !blocked.unwrap_or(false)
        });
        // Mover/redimensionar la ventana: guardado con retardo.
        cx.observe_window_bounds(window, |this, window, cx| {
            // Otro monitor con otro DPI: los iconos de ventana/barra de tareas se recargan al tamaño nuevo (QA 17 obs. 3).
            let sf = window.scale_factor();
            if (sf - this.scale).abs() > f32::EPSILON {
                this.scale = sf;
                crate::window::refresh_window_icons();
            }
            // Story 38: el glifo de la barra de título alterna maximizar/restaurar.
            if crate::window_frame::maximized_changed(window) {
                cx.notify();
            }
            let w = win_state(window);
            if this.win != Some(w) {
                this.win = Some(w);
                this.save_soon(cx);
            }
        })
        .detach();
        // Story 31: el foco de la ventana decide si un aviso sobra (el usuario ya está mirando); solo cambia por eventos.
        cx.observe_window_activation(window, |this, window, cx| {
            this.window_active = window.is_window_active();
            // Story 64 (S108): la vista de uso solo refresca con la ventana activa; al volver se recarga si sus datos ya son viejos.
            if let Some(u) = this.usage.clone().filter(|_| this.usage_active) {
                let on = this.window_active;
                u.update(cx, |u, cx| u.set_visible(on, cx));
            }
            // Story 38: la barra de título propia atenúa marca y nombre con la ventana inactiva.
            cx.notify();
        })
        .detach();
        let (info_tx, info_rx) = std::sync::mpsc::channel();
        let (focus_tx, focus_rx) = std::sync::mpsc::channel();
        WorkspaceView {
            ws,
            views,
            cfg,
            focus_pending: true,
            restore: Restore::Terminal,
            prev_focus: Restore::Terminal,
            live: false,
            notice: None,
            link_open: None,
            focus: cx.focus_handle(),
            bar_scroll: ScrollHandle::new(),
            scroll_retry: 0,
            shown_active: None,
            #[cfg(feature = "test-hooks")]
            script: std::env::var("AGM_TEST_SCRIPT")
                .ok()
                .filter(|s| !s.is_empty()),
            trees: HashMap::new(),
            tree_visible,
            viewers: HashMap::new(),
            palette: None,
            win,
            save_gen: 0,
            gate,
            confirm: None,
            checking: false,
            scale: window.scale_factor(),
            sep_drag: None,
            div_drag: None,
            panel_active: false,
            usage_active: false,
            usage: None,
            _usage_sub: None,
            manual_active: false,
            manual: None,
            _manual_sub: None,
            manual_prev: Restore::Terminal,
            help_menu: None,
            panel_driver: None,
            panel_rx: None,
            snapshot: None,
            panel_status: PanelStatus {
                link: Link::Connecting,
                hooks: HooksState::Unknown,
            },
            panel_sel: None,
            panel_scroll: panel_view::PanelScroll::new(cx),
            proj_info: HashMap::new(),
            info_tx,
            info_rx,
            panel_notify: None,
            focus_tx,
            focus_rx,
            notifier: Notifier::new(),
            toasts: None,
            window_active: window.is_window_active(),
            file_menu: None,
            pick_guard: None,
            pick_gen: 0,
        }
    }

    /// Foto del estado a guardar: pestañas con su layout vivo, árbol visible y ventana.
    fn snapshot(&self) -> Workspace {
        let mut ws = self.ws.clone();
        for (t, tp) in ws.tabs.iter_mut().zip(&self.views) {
            t.layout = Some(tp.export());
        }
        ws.tree_hidden = !self.tree_visible;
        ws.window = self.win;
        ws
    }

    /// Guarda ya (cambio estructural o cierre de la ventana). Invalida cualquier guardado con retardo pendiente.
    fn save_now(&mut self) {
        self.save_gen += 1;
        (self.cfg.persist)(&self.snapshot());
    }

    /// Guarda dentro de unos instantes (debounce): arrastres de separador, foco, mover/redimensionar la ventana.
    fn save_soon(&mut self, cx: &mut Context<Self>) {
        self.save_gen += 1;
        let gen = self.save_gen;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(400))
                .await;
            let _ = this.update(cx, |this, _| {
                if this.save_gen == gen {
                    this.save_now();
                }
            });
        })
        .detach();
    }

    /// Tras el primer frame: arranca los paneles, primero los de la pestaña activa (story 10: restauración).
    pub fn go_live(&mut self, cx: &mut Context<Self>) {
        self.live = true;
        // Carga de syntaxes/temas fuera del primer frame y del hilo de UI (NFR-1).
        std::thread::spawn(agm_core::viewer::preload);
        // Story 19: kills fallidos de una ejecución anterior (solo lo anotado por la app; nunca las sesiones de las
        // pestañas y paneles restaurados).
        let protected = self.live_sessions();
        let n = sessions::retry_pending(&self.cfg.tracker, &protected, self.cfg.kill.clone()).len();
        if n > 0 {
            (self.cfg.log)(format!(
                "kill-session: reintentando {n} sesión(es) huérfana(s) de una ejecución anterior"
            ));
        }
        self.ensure_started(cx);
        self.ensure_tree(cx);
        self.start_panel(cx);
        cx.notify();
    }

    /// Arranca el driver del panel global (tras el primer frame: NFR-1). El hilo del driver avisa por un canal futuro y la
    /// vista solo se repinta cuando cambia el estado de las sesiones (sin temporizadores, NFR-6).
    fn start_panel(&mut self, cx: &mut Context<Self>) {
        let Some(pc) = &self.cfg.panel else { return };
        if self.panel_driver.is_some() {
            return;
        }
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
        let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let _ = tx.unbounded_send(());
        });
        let (ev_tx, ev_rx) = std::sync::mpsc::channel::<Event>();
        self.panel_notify = Some(notify.clone());
        let driver = PanelDriver::spawn(
            DriverConfig::real(pc.pool.clone(), &pc.distro),
            ev_tx,
            notify,
        );
        self.panel_driver = Some(driver);
        self.panel_rx = Some(ev_rx);
        // Story 31: clic en un toast (hilo COM) -> canal futuro -> `Command::Focus` + ventana al frente en el hilo de UI.
        let (atx, mut arx) = futures::channel::mpsc::unbounded::<(Option<String>, String)>();
        self.toasts = Some(ToastHost::new(
            Arc::new(move |p, s| {
                let _ = atx.unbounded_send((p, s));
            }),
            self.cfg.log.clone(),
        ));
        cx.spawn(async move |this, cx| {
            while let Some((project, session)) = arx.next().await {
                if this
                    .update(cx, |v, cx| v.activate_from_toast(project, session, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        self.sync_projects();
        self.refresh_project_info();
        cx.spawn(async move |this, cx| {
            while rx.next().await.is_some() {
                if this.update(cx, |v, cx| v.drain_panel(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Recoge lo que emitió el driver (`Event::Sessions` y `Event::Panel`).
    fn drain_panel(&mut self, cx: &mut Context<Self>) {
        let mut any = false;
        for (project, pane) in self.focus_rx.try_iter().collect::<Vec<_>>() {
            self.apply_pane_focus(&project, pane.as_deref(), cx);
        }
        for (k, branch, agf) in self.info_rx.try_iter().collect::<Vec<_>>() {
            self.proj_info.insert(k, (branch, agf));
            any = true;
        }
        let Some(rx) = &self.panel_rx else {
            if any {
                cx.notify();
            }
            return;
        };
        for ev in rx.try_iter().collect::<Vec<_>>() {
            match ev {
                Event::Sessions(s) => {
                    (self.cfg.log)(format!(
                        "panel: rev {} · {} sesiones vivas · {} esperando permiso",
                        s.rev,
                        s.live_count(),
                        s.count(SessionState::WaitingPermission)
                    ));
                    self.toast_new(&s);
                    self.snapshot = Some(s);
                    any = true;
                }
                Event::Panel(st) => {
                    (self.cfg.log)(format!(
                        "panel: enlace {:?} · hooks {:?}",
                        st.link, st.hooks
                    ));
                    self.panel_status = st;
                    any = true;
                }
                _ => {}
            }
        }
        if any {
            cx.notify();
        }
    }

    /// Avisos de Windows de lo que cambió en esta instantánea (story 31): solo entradas a Permiso/Espera/Error, sin repetir y
    /// sin avisar si la ventana tiene el foco en la pestaña de ese proyecto.
    fn toast_new(&mut self, snap: &Snapshot) {
        let Some(host) = &self.toasts else { return };
        let visible = (!self.special())
            .then(|| self.ws.tabs.get(self.ws.active).map(|t| t.session.as_str()))
            .flatten();
        let names: HashMap<&str, &str> = self
            .ws
            .tabs
            .iter()
            .map(|t| (t.session.as_str(), t.project.as_str()))
            .collect();
        let name_of = |id: &str| {
            names
                .get(id)
                .map(|s| s.to_string())
                .unwrap_or_else(|| id.to_string())
        };
        let ctx = WindowCtx {
            active: self.window_active,
            visible_project: visible,
            name_of: &name_of,
        };
        for r in self.notifier.observe(snap, &ctx) {
            (self.cfg.log)(format!(
                "toast: {} · {:?} · {}",
                r.session_id, r.state, r.title
            ));
            host.show(r);
        }
    }

    /// Clic en un toast: trae la ventana al frente y va a la pestaña/panel de la sesión (`Command::Focus`); una sesión externa
    /// (sin pestaña) lleva al Panel global.
    fn activate_from_toast(
        &mut self,
        project: Option<String>,
        session: String,
        cx: &mut Context<Self>,
    ) {
        (self.cfg.log)(format!(
            "toast: activado · proyecto {project:?} · sesión {session}"
        ));
        crate::window::raise_main_window();
        match project {
            Some(p) if self.ws.tabs.iter().any(|t| t.session == p) => {
                self.focus_session(&p, Some(&session), cx)
            }
            _ => self.show_panel(cx),
        }
    }

    /// Lectura PUNTUAL de rama y fase `agf` de los proyectos sin árbol (D4, QA 29): un hilo por proyecto, una sola vez (al arrancar y
    /// al mostrar el Panel). Sin vigilantes, sin watches y sin temporizadores.
    fn refresh_project_info(&self) {
        let (Some(tc), Some(notify)) = (&self.cfg.tree, &self.panel_notify) else {
            return;
        };
        for t in self
            .ws
            .tabs
            .iter()
            .filter(|t| !self.trees.contains_key(&t.session))
        {
            let Some(root) = (tc.root_for)(t) else {
                continue;
            };
            let (pool, tx, notify, key) = (
                tc.pool.clone(),
                self.info_tx.clone(),
                notify.clone(),
                t.session.clone(),
            );
            std::thread::spawn(move || {
                let git = match &root {
                    Root::Wsl { distro, path } => {
                        agm_core::monitor::git_state(pool.git_status(distro, path))
                    }
                    Root::Local { path } => agm_core::monitor::local_git_state(path),
                };
                let branch = match git {
                    GitState::Repo(i) => Some(i.branch),
                    _ => None,
                };
                let agf = agm_core::agf::read(&root, &pool);
                if tx.send((key, branch, agf)).is_ok() {
                    notify();
                }
            });
        }
    }

    /// El área principal no muestra un proyecto: Panel o «Uso de IA y trabajo» (story 64).
    fn special(&self) -> bool {
        self.panel_active || self.usage_active || self.manual_active
    }

    /// Una vista especial (uso de IA o manual) tapa al Panel y a los proyectos.
    fn overlay_view(&self) -> bool {
        self.usage_active || self.manual_active
    }

    /// Informa al driver de que el Panel se muestra u oculta (consulta inmediata al mostrarlo; sondeo solo mientras es visible).
    /// Cualquier cambio de pestaña (Panel o proyecto) cierra la vista de uso que estuviera encima (story 64).
    fn set_panel_active(&mut self, on: bool, cx: &mut Context<Self>) {
        let was_usage = self.usage_active;
        if was_usage {
            self.close_usage(cx);
        }
        self.close_manual(false, cx);
        if self.panel_active == on {
            if was_usage && on {
                self.sync_panel_visible(); // el Panel vuelve a verse tras cerrar la vista de uso
            }
            return;
        }
        self.panel_active = on;
        self.sync_panel_visible();
        if on {
            self.refresh_project_info();
        }
    }

    /// El driver del Panel solo sondea mientras el Panel es visible (y no está tapado por la vista de uso).
    fn sync_panel_visible(&self) {
        if let Some(d) = &self.panel_driver {
            d.set_panel_visible(self.panel_active && !self.overlay_view());
        }
    }

    /// Abre la vista «Uso de IA y trabajo» (menú «Archivo» o `Ctrl+Alt+U`); si ya está abierta, la cierra.
    fn toggle_usage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.usage_active {
            self.close_usage(cx);
        } else {
            self.open_usage(window, cx);
        }
    }

    fn open_usage(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.confirm.is_some() {
            return;
        }
        let Some(pc) = &self.cfg.panel else {
            self.notice = Some("Sin helper de WSL: no hay datos de uso de IA".into());
            cx.notify();
            return;
        };
        self.palette = None; // un solo modal a la vez
        if self.usage.is_none() {
            let view = cx.new(|_| {
                UsageView::new(
                    pc.pool.clone(),
                    pc.distro.clone(),
                    self.cfg.log.clone(),
                    self.ws.usage.as_ref(),
                )
            });
            self._usage_sub = Some(
                cx.subscribe(&view, |this, v, ev: &UsageEvent, cx| match ev {
                    UsageEvent::Close => this.close_usage(cx),
                    UsageEvent::Prefs => {
                        this.ws.usage = Some(v.read(cx).prefs());
                        this.save_soon(cx);
                    }
                }),
            );
            self.usage = Some(view);
        }
        self.close_manual(false, cx); // Story 67: una sola vista especial a la vez
        self.usage_active = true;
        self.sync_panel_visible();
        let on = window.is_window_active();
        if let Some(v) = self.usage.clone() {
            let projects = self.work_projects();
            v.update(cx, |v, cx| v.open(on, projects, cx));
        }
        self.focus_pending = true;
        cx.notify();
    }

    /// Story 67 (FR-49): abre el manual de usuario en su vista especial. Con la vista ya abierta no se duplica: solo se enfoca.
    /// `prev` = quién tenía el foco antes (Esc/× lo devuelven ahí).
    fn open_manual(&mut self, prev: Restore, cx: &mut Context<Self>) {
        if self.confirm.is_some() {
            return;
        }
        self.palette = None; // un solo modal a la vez
        if !self.manual_active {
            self.manual_prev = prev;
            self.close_usage(cx);
        }
        if self.manual.is_none() {
            let (log, gate) = (self.cfg.log.clone(), self.gate.clone());
            let view = cx.new(|cx| {
                CodeView::new_static(
                    manual_view::TITLE,
                    manual_view::SYNTAX_NAME,
                    manual_view::TEXT,
                    log,
                    gate,
                    cx,
                )
            });
            self._manual_sub = Some(
                cx.subscribe(&view, |this, _v, ev: &CodeEvent, cx| match ev {
                    // Esc, × (y cualquier salida): cierra la vista y devuelve el foco
                    CodeEvent::Close | CodeEvent::ReturnFocus | CodeEvent::Proceed(_) => {
                        this.close_manual(true, cx)
                    }
                    CodeEvent::DialogChanged | CodeEvent::Reveal(_) | CodeEvent::LoadFailed(_) => {}
                }),
            );
            self.manual = Some(view);
        }
        (self.cfg.log)("manual: abierto".to_string());
        self.manual_active = true;
        self.sync_panel_visible();
        self.focus_pending = true;
        cx.notify();
    }

    /// Cierra el manual. `restore`: devolver el foco a quien lo tenía (Esc, ×); un cambio de pestaña lo decide por sí mismo.
    fn close_manual(&mut self, restore: bool, cx: &mut Context<Self>) {
        if !self.manual_active {
            return;
        }
        self.manual_active = false;
        (self.cfg.log)("manual: cerrado".to_string());
        self.sync_panel_visible();
        self.focus_pending = true;
        if restore {
            let to = self.manual_prev;
            self.restore = to;
            self.focus_now(to, cx);
        }
        cx.notify();
    }

    /// Proyectos abiertos en AGCIA para el tab «Trabajo» (story 65): su raíz (WSL o Windows) y su nombre visible.
    fn work_projects(&self) -> Vec<agm_core::work::WorkProject> {
        let Some(tc) = &self.cfg.tree else {
            return vec![];
        };
        self.ws
            .tabs
            .iter()
            .filter_map(|t| {
                (tc.root_for)(t).map(|root| agm_core::work::WorkProject {
                    name: t.project.clone(),
                    root,
                })
            })
            .collect()
    }

    /// Cierra la vista de uso: cancela su petición y suelta su temporizador (cerrada = 0 wakeups, S108) y vuelve al área anterior.
    fn close_usage(&mut self, cx: &mut Context<Self>) {
        if !self.usage_active {
            return;
        }
        self.usage_active = false;
        if let Some(v) = self.usage.clone() {
            v.update(cx, |v, cx| v.close(cx));
        }
        self.sync_panel_visible();
        self.focus_pending = true;
        cx.notify();
    }

    /// Las pestañas abiertas son las raíces de proyecto del modelo (mapeo de sesiones por `cwd`).
    fn sync_projects(&self) {
        if let Some(d) = &self.panel_driver {
            d.set_projects(
                self.ws
                    .tabs
                    .iter()
                    .map(|t| ProjectRoot {
                        id: t.session.clone(),
                        path: if t.cwd.is_empty() {
                            t.origin.clone()
                        } else {
                            t.cwd.clone()
                        },
                    })
                    .collect(),
            );
        }
    }

    /// `Command::Focus{project, session}` (clic en una tarjeta o fila del panel, «Ir al terminal ›»): activa la pestaña del proyecto
    /// y enfoca el panel `claude` de ESA sesión. Con un solo panel `claude` es inmediato. Con varios (QA 29 D5) la sesión se casa con su
    /// panel por el `pid` del listado de agentes frente a los procesos de los paneles de tmux, en un hilo de fondo; si no se puede casar
    /// (sin `pid`, `claude` fuera de la app) se enfoca el primer panel `claude`, como antes.
    pub(crate) fn focus_session(
        &mut self,
        project: &str,
        session: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let Some(i) = self.ws.tabs.iter().position(|t| t.session == project) else {
            return;
        };
        self.set_panel_active(false, cx);
        self.ws.activate(i);
        let claude = self.views.get(i).map_or(0, |tp| {
            tp.panes
                .values()
                .filter(|p| p.kind == PaneKind::Claude)
                .count()
        });
        match session.filter(|_| claude > 1) {
            Some(sid) => self.locate_session_pane(project, sid),
            None => self.apply_pane_focus(project, None, cx),
        }
        self.changed(cx);
    }

    /// Da el foco al panel `claude` cuya sesión tmux es `pane` (o, sin ella, al primero) de la pestaña `project`, si el usuario sigue
    /// en esa pestaña (el casado va en segundo plano y puede llegar tarde).
    fn apply_pane_focus(&mut self, project: &str, pane: Option<&str>, cx: &mut Context<Self>) {
        let Some(i) = self.ws.tabs.iter().position(|t| t.session == project) else {
            return;
        };
        if self.special() || self.ws.active != i {
            return;
        }
        let Some(tp) = self.views.get_mut(i) else {
            return;
        };
        let mut ids = tp.layout.panes();
        ids.sort_unstable();
        let claude = |id: &agm_core::layout::PaneId| {
            tp.panes.get(id).is_some_and(|p| p.kind == PaneKind::Claude)
        };
        let target = pane
            .and_then(|s| {
                ids.iter()
                    .copied()
                    .find(|id| claude(id) && tp.panes.get(id).is_some_and(|p| p.session == s))
            })
            .or_else(|| ids.iter().copied().find(|id| claude(id)));
        if let Some(id) = target {
            tp.layout.set_focus(id);
        }
        self.changed(cx);
    }

    /// Casa la sesión de Claude `sid` con su panel (hilo de fondo): `pid` del modelo o, si falta, del listado de agentes; luego los
    /// procesos de los paneles de tmux. El resultado vuelve por `focus_rx`.
    fn locate_session_pane(&self, project: &str, sid: &str) {
        let (Some(pc), Some(notify)) = (&self.cfg.panel, &self.panel_notify) else {
            return;
        };
        let known = self
            .snapshot
            .as_ref()
            .and_then(|s| {
                s.projects
                    .iter()
                    .flat_map(|p| p.sessions.iter())
                    .chain(s.external.iter())
                    .find(|x| x.session_id == sid)
            })
            .and_then(|x| x.pid);
        let (pool, distro, socket, tx, notify) = (
            pc.pool.clone(),
            pc.distro.clone(),
            pc.socket.clone(),
            self.focus_tx.clone(),
            notify.clone(),
        );
        let (project, sid) = (project.to_string(), sid.to_string());
        std::thread::spawn(move || {
            let pid = known.or_else(|| match agm_core::monitor::fetch_agents(&pool, &distro) {
                Event::Agents(Ok(list)) => list
                    .into_iter()
                    .find(|a| a.session_id.as_deref() == Some(sid.as_str()))
                    .and_then(|a| a.pid),
                _ => None,
            });
            let pane = pid.and_then(|p| agm_core::sessions::locate_pane(&distro, &socket, p));
            if tx.send((project, pane)).is_ok() {
                notify();
            }
        });
    }

    /// Permitir/Denegar desde la bandeja: el ÚNICO camino por el que sale una decisión de permiso (clic explícito en el botón). El
    /// driver la descarta si la petición ya no es la vigente, caducó o cambió el helper.
    pub(crate) fn decide_pending(
        &mut self,
        session: &str,
        seq: u64,
        decision: agm_core::panel_driver::Decision,
    ) {
        (self.cfg.log)(format!("bandeja: {decision:?} sesión {session} seq {seq}"));
        if let Some(d) = &self.panel_driver {
            d.decide(session, seq, decision);
        }
    }

    /// Fila externa del Panel (story 45, FR-34): «Abrir» = `open_or_focus` de su carpeta (`to_windows(cwd)`): una pestaña con shell
    /// (AGCIA no puede adjuntar un `claude` que corre en otro terminal, FR-27) o, si ya hay una de esa carpeta, la activa; al haber
    /// pestaña, `project_of(cwd)` reasigna la sesión a su tarjeta. Carpeta inexistente: aviso (`cfg.check`), sin pestaña.
    pub(crate) fn open_external(&mut self, cwd: &str, window: &mut Window, cx: &mut Context<Self>) {
        let distro = self
            .cfg
            .panel
            .as_ref()
            .map(|p| p.distro.clone())
            .unwrap_or_default();
        let path = agm_core::model::to_windows(cwd, &distro);
        (self.cfg.log)(format!("panel: abrir sesión externa cwd={cwd} -> {path}"));
        self.open_or_focus(&path, window, cx);
    }

    /// «Descartar» una fila externa (story 45, S77): acción local; el driver oculta la fila hasta un hook posterior de esa sesión.
    pub(crate) fn dismiss_external(&mut self, session: &str) {
        (self.cfg.log)(format!("panel: descartar sesión externa {session}"));
        if let Some(d) = &self.panel_driver {
            d.dismiss(session);
        }
    }

    /// Estado de sesión que lleva la cabecera de los paneles `claude` de la pestaña `i`: solo si la pestaña tiene UN panel
    /// `claude` (con varios no se puede saber qué sesión es de cuál: el listado no trae el panel). Es el estado más urgente de
    /// las sesiones vivas del proyecto.
    fn pane_state(&self, i: usize) -> Option<(SessionState, u64)> {
        let (tab, tp) = (self.ws.tabs.get(i)?, self.views.get(i)?);
        if tp
            .panes
            .values()
            .filter(|p| p.kind == PaneKind::Claude)
            .count()
            != 1
        {
            return None;
        }
        let p = self
            .snapshot
            .as_ref()?
            .projects
            .iter()
            .find(|p| p.id == tab.session)?;
        p.state.zip(p.since_ms)
    }

    /// Estado agregado de la pestaña `i` (el más urgente de las sesiones vivas del proyecto) para el glifo de las filas `claude` de
    /// la lista de terminales (story 41): no se casa cada fila con su sesión por `pid` en reposo (R-S63).
    fn tab_state(&self, i: usize) -> Option<SessionState> {
        let tab = self.ws.tabs.get(i)?;
        self.snapshot
            .as_ref()?
            .projects
            .iter()
            .find(|p| p.id == tab.session)?
            .state
    }

    /// Datos del panel: una tarjeta por pestaña (con rama y fase de `agf` si su árbol ya existe) y las sesiones externas.
    fn panel_data(&self, cx: &App) -> PanelData {
        let mut cards: Vec<CardData> = self
            .ws
            .tabs
            .iter()
            .map(|t| {
                let tree = self.trees.get(&t.session).map(|v| v.read(cx));
                let known = self.proj_info.get(&t.session);
                let branch = match tree {
                    Some(v) => match v.git() {
                        Some(GitState::Repo(i)) => Some(i.branch.clone()),
                        _ => None,
                    },
                    None => known.and_then(|k| k.0.clone()),
                };
                let badge = match (tree, known) {
                    (Some(v), _) => v.agf().map_or(Badge::None, |a| Badge::label(a.label())),
                    (None, Some(k)) => {
                        k.1.as_ref()
                            .map_or(Badge::None, |a| Badge::label(a.label()))
                    }
                    (None, None) => Badge::Unknown,
                };
                CardData {
                    project: t.session.clone(),
                    name: title(t),
                    path: t.origin_or_cwd().to_string(),
                    branch,
                    badge,
                    view: self
                        .snapshot
                        .as_ref()
                        .and_then(|s| s.projects.iter().find(|p| p.id == t.session).cloned()),
                }
            })
            .collect();
        panel_view::order_cards(&mut cards);
        PanelData {
            cards,
            external: self
                .snapshot
                .as_ref()
                .map(|s| s.external.clone())
                .unwrap_or_default(),
            status: self.panel_status.clone(),
            selected: self.panel_sel,
            scroll: self.panel_scroll.clone(),
        }
    }

    fn ensure_started(&mut self, cx: &mut Context<Self>) {
        if !self.live {
            return;
        }
        // Los paneles de la pestaña activa primero y luego los de las demás: así los 10 paneles de una restauración
        // tienen contenido sin esperar a activar cada pestaña (NFR-7). Un panel de una pestaña nueva arranca al crearse.
        let order = std::iter::once(self.ws.active)
            .chain((0..self.views.len()).filter(|i| *i != self.ws.active));
        for i in order {
            let Some(tp) = self.views.get_mut(i) else {
                continue;
            };
            let mut ids = tp.layout.panes();
            ids.sort_unstable();
            for id in ids {
                if let Some(p) = tp.panes.get_mut(&id).filter(|p| !p.started) {
                    p.started = true;
                    p.view.update(cx, |t, cx| t.start(cx));
                }
            }
        }
    }

    /// Crea (una vez) el árbol de la pestaña activa y poda los de pestañas cerradas.
    fn ensure_tree(&mut self, cx: &mut Context<Self>) {
        // Nada antes del primer frame (architecture §5): el árbol se crea desde `go_live`.
        if self.cfg.tree.is_none() || !self.live {
            return;
        }
        let sessions: Vec<&str> = self.ws.tabs.iter().map(|t| t.session.as_str()).collect();
        self.trees.retain(|k, _| sessions.contains(&k.as_str()));
        self.viewers.retain(|k, _| sessions.contains(&k.as_str()));
        self.ensure_viewer(cx);
        // QA 32 D1: la entidad del árbol (y con ella el vigilante único y los monitores de git y `agf`) existe también con
        // el árbol oculto; solo se deja de pintar. Así la barra de estado no depende de un ajuste de interfaz.
        let Some(tab) = self.ws.tabs.get(self.ws.active) else {
            return;
        };
        if self.trees.contains_key(&tab.session) {
            return;
        }
        let Some(tc) = &self.cfg.tree else { return };
        let Some(root) = (tc.root_for)(tab) else {
            return;
        };
        let (pool, log, session) = (tc.pool.clone(), self.cfg.log.clone(), tab.session.clone());
        let gate = self.gate.clone();
        let tree = cx.new(|cx| {
            let mut t = TreeView::new(root, pool, log, cx);
            t.set_gate(gate); // story 47: menú contextual y diálogos del árbol cierran el gate de la ventana
            t
        });
        let log = self.cfg.log.clone();
        let tree_session = session.clone();
        cx.subscribe(&tree, move |this, _t, ev: &TreeEvent, cx| match ev {
            // Story 68 (FR-50): el vigilante del árbol tocó el archivo abierto de esta pestaña (o su carpeta).
            TreeEvent::FileChanged(paths) => {
                if let Some(v) = this.viewers.get(&tree_session).cloned() {
                    v.update(cx, |v, cx| v.file_event(paths, cx));
                }
            }
            TreeEvent::PreviewFile(p) => {
                // QA 59 (S-QA59): vista previa: abre en el visor pero el foco se queda en el árbol (Ctrl+V pega en el árbol).
                log(format!("arbol: PreviewFile {p}"));
                this.open_file(p.clone(), cx);
                if this.restore == Restore::Viewer {
                    this.restore = Restore::Tree;
                }
                this.focus_pending = true;
                this.focus_now(Restore::Tree, cx);
            }
            TreeEvent::OpenFile(p) => {
                log(format!("arbol: OpenFile {p}"));
                this.open_file(p.clone(), cx);
                // FR-38/S87 (QA 55 D1): apertura a propósito (clic/Intro en el árbol) → el foco va al editor, se puede teclear de inmediato.
                if this.viewers.contains_key(
                    &this
                        .ws
                        .tabs
                        .get(this.ws.active)
                        .map(|t| t.session.clone())
                        .unwrap_or_default(),
                ) && !this.viewers.values().any(|v| v.read(cx).has_dialog())
                {
                    this.restore = Restore::Viewer;
                    this.focus_pending = true;
                    this.focus_now(Restore::Viewer, cx);
                }
            }
            TreeEvent::ReturnFocus => {
                this.focus_pending = true;
                cx.notify();
            }
            TreeEvent::Info => cx.notify(),
            // Story 47 (AC6): renombrar/mover/eliminar actualiza el visor y el editor abiertos sin perder texto.
            TreeEvent::Moved { from, to } => this.file_moved(from, to, cx),
            TreeEvent::Deleted(p) => this.file_deleted(p, cx),
            // Al cerrarse un diálogo del árbol el foco vuelve al árbol, nunca al terminal (lo tecleado iría a la shell).
            TreeEvent::DialogChanged => {
                this.restore = Restore::Tree;
                this.focus_pending = true;
                this.focus_now(Restore::Tree, cx);
                cx.notify();
            }
        })
        .detach();
        self.trees.insert(session, tree);
    }

    /// Story 47: `from` pasó a ser `to` (renombrar o mover desde el árbol): los visores/editores abiertos de CUALQUIER
    /// pestaña y las rutas persistidas (`Tab::file`) siguen al archivo; el texto sin guardar no se toca.
    fn file_moved(&mut self, from: &str, to: &str, cx: &mut Context<Self>) {
        for v in self.viewers.values().cloned().collect::<Vec<_>>() {
            v.update(cx, |v, cx| v.retarget(from, to, cx));
        }
        let mut changed = false;
        for t in self.ws.tabs.iter_mut() {
            if let Some(n) = t
                .file
                .as_deref()
                .and_then(|f| agm_core::treeops::retarget(f, from, to))
            {
                t.file = Some(n);
                changed = true;
            }
        }
        if changed {
            self.save_now();
        }
        cx.notify();
    }

    /// Story 47: `path` (archivo o carpeta) se eliminó. Un visor limpio se cierra; con cambios sin guardar se queda
    /// abierto marcado «sin archivo» (el texto es lo único que queda).
    fn file_deleted(&mut self, path: &str, cx: &mut Context<Self>) {
        let mut close: Vec<String> = Vec::new();
        for (s, v) in self.viewers.iter() {
            let (s, v) = (s.clone(), v.clone());
            if v.update(cx, |v, cx| v.file_deleted(path, cx)) == Gone::Close {
                close.push(s);
            }
        }
        let mut changed = false;
        for t in self.ws.tabs.iter_mut() {
            let Some(f) = t.file.clone() else { continue };
            // Sin visor creado (pestaña aún no mostrada) no hay texto que perder: la ruta persistida se limpia.
            let gone = agm_core::treeops::under(&f, path).is_some();
            if gone && (close.contains(&t.session) || !self.viewers.contains_key(&t.session)) {
                t.file = None;
                changed = true;
            }
        }
        for s in &close {
            self.viewers.remove(s);
        }
        if !close.is_empty() {
            self.focus_pending = true;
        }
        if changed {
            self.save_now();
        }
        cx.notify();
    }

    /// Crea el visor de `full` para la pestaña activa (sin tocar `Tab::file`).
    fn make_viewer(&mut self, full: String, focus_on_open: bool, cx: &mut Context<Self>) {
        self.make_viewer_in(full, focus_on_open, None, cx);
    }

    /// Como `make_viewer`, con la lectura desde otra raíz (`outside`: archivo fuera del proyecto, story 80) y, si viene de
    /// un enlace de la terminal, `link = Some(posición)`: el visor la aplica al cargar y avisa si no puede leer el archivo.
    fn make_viewer_in(
        &mut self,
        full: String,
        focus_on_open: bool,
        link: Option<(Option<Root>, Option<(u32, u32)>)>,
        cx: &mut Context<Self>,
    ) {
        let Some(tc) = &self.cfg.tree else { return };
        let Some(tab) = self.ws.tabs.get(self.ws.active) else {
            return;
        };
        let Some(tab_root) = (tc.root_for)(tab) else {
            return;
        };
        let (outside, goto) = link.clone().unwrap_or((None, None));
        let root = outside.clone().unwrap_or(tab_root);
        let (pool, log, session) = (tc.pool.clone(), self.cfg.log.clone(), tab.session.clone());
        let gate = self.gate.clone();
        let hub = if outside.is_some() {
            None
        } else {
            self.trees.get(&session).map(|t| t.read(cx).file_hub())
        };
        let v = cx.new(|cx| CodeView::new(full, root, pool, log, gate, focus_on_open, hub, cx));
        if link.is_some() {
            v.update(cx, |v, _| v.open_from_link(goto));
        }
        cx.subscribe(&v, |this, _v, ev: &CodeEvent, cx| match ev {
            CodeEvent::Close => this.close_file(cx),
            CodeEvent::ReturnFocus => {
                this.focus_pending = true;
                cx.notify();
            }
            CodeEvent::Proceed(next) => this.proceed_editor(next.clone(), cx),
            CodeEvent::Reveal(full) => {
                // Story 74: «Mostrar en el árbol» de una imagen que no se muestra (árbol visible, archivo seleccionado y foco)
                let s = this
                    .ws
                    .tabs
                    .get(this.ws.active)
                    .map(|t| t.session.clone())
                    .unwrap_or_default();
                if let Some(tree) = this.trees.get(&s).cloned() {
                    if tree.update(cx, |t, cx| t.reveal(full, cx)) {
                        if !this.tree_visible {
                            this.toggle_tree(cx);
                        }
                        this.restore = Restore::Tree;
                        this.focus_pending = true;
                        this.focus_now(Restore::Tree, cx);
                    }
                }
                cx.notify();
            }
            CodeEvent::LoadFailed(p) => {
                // Story 80 (FR-67 AC6): archivo borrado entre el hover y el clic (o ilegible): aviso, sin pánico
                this.notice = Some(format!("No se puede abrir {p}"));
                cx.notify();
            }
            CodeEvent::DialogChanged => {
                // D1 (QA 34): al cerrar el diálogo el foco vuelve al editor/visor, nunca al terminal (lo tecleado iría a la shell)
                this.restore = Restore::Viewer;
                this.focus_pending = true;
                this.focus_now(Restore::Viewer, cx); // D5 (QA 34): además del foco pendiente del render, se pide ya (teclado real)
                cx.notify();
            }
        })
        .detach();
        self.viewers.insert(session, v);
    }

    /// Story 34: ¿el visor de `session` tiene cambios sin guardar? Si los tiene, abre su diálogo «¿Guardar?» (activando
    /// su pestaña) y devuelve `true`: quien llama NO continúa; al resolverse, el visor emite `Proceed(next)`.
    fn guard_viewer(&mut self, session: &str, next: Next, cx: &mut Context<Self>) -> bool {
        let Some(v) = self.viewers.get(session).cloned() else {
            return false;
        };
        let blocked = v.update(cx, |v, cx| v.guard(next, cx));
        if blocked {
            if let Some(i) = self.ws.tabs.iter().position(|t| t.session == session) {
                if i != self.ws.active {
                    self.activate(i, cx);
                }
            }
        }
        blocked
    }

    /// Cerrar la ventana con cambios sin guardar en algún editor: `true` = bloqueado (hay diálogo abierto).
    fn guard_window(&mut self, cx: &mut Context<Self>) -> bool {
        let dirty = self
            .ws
            .tabs
            .iter()
            .find(|t| {
                self.viewers
                    .get(&t.session)
                    .is_some_and(|v| v.read(cx).is_dirty() || v.read(cx).has_dialog())
            })
            .map(|t| t.session.clone());
        match dirty {
            Some(s) => self.guard_viewer(&s, Next::CloseWindow, cx),
            None => false,
        }
    }

    /// El editor ya no tiene cambios pendientes: continúa lo que los motivó.
    fn proceed_editor(&mut self, next: Next, cx: &mut Context<Self>) {
        match next {
            Next::Open(p) => self.open_file(p, cx),
            Next::CloseTab(s) => {
                if let Some(i) = self.ws.tabs.iter().position(|t| t.session == s) {
                    self.request_close(i, cx);
                }
            }
            Next::DetachTab(s) => {
                if let Some(i) = self.ws.tabs.iter().position(|t| t.session == s) {
                    self.detach_at(i, cx);
                }
            }
            Next::CloseWindow => {
                if let Some(h) = cx.windows().into_iter().next() {
                    cx.defer(move |cx| {
                        let _ = h.update(cx, |_, w, _| w.remove_window());
                    });
                }
            }
            Next::Close | Next::ExitEdit => {}
        }
    }

    /// Abre `full` en el visor de la pestaña activa y lo persiste (FR-9).
    fn open_file(&mut self, full: String, cx: &mut Context<Self>) {
        let a = self.ws.active;
        if self.ws.tabs.get(a).is_none() {
            return;
        }
        let session = self.ws.tabs[a].session.clone();
        if self.guard_viewer(&session, Next::Open(full.clone()), cx) {
            return;
        }
        // Story 80: una apertura por enlace que esperaba al editor sucio recupera su raíz y su posición
        let link = self.link_open.take().filter(|l| l.full == full);
        match link {
            Some(l) => {
                if l.inside {
                    self.ws.tabs[a].file = Some(full.clone());
                }
                self.make_viewer_in(
                    full,
                    true,
                    Some((
                        if l.inside { None } else { Some(l.root) },
                        Some(l.goto.unwrap_or((1, 1))),
                    )),
                    cx,
                );
                self.focus_viewer(cx);
            }
            None => {
                self.ws.tabs[a].file = Some(full.clone());
                self.make_viewer(full, true, cx);
            }
        }
        self.save_now();
        cx.notify();
    }

    /// El foco va al visor/editor (apertura a propósito), salvo que haya un diálogo abierto.
    fn focus_viewer(&mut self, cx: &mut Context<Self>) {
        let session = self
            .ws
            .tabs
            .get(self.ws.active)
            .map(|t| t.session.clone())
            .unwrap_or_default();
        if self.viewers.contains_key(&session)
            && !self.viewers.values().any(|v| v.read(cx).has_dialog())
        {
            self.restore = Restore::Viewer;
            self.focus_pending = true;
            self.focus_now(Restore::Viewer, cx);
        }
    }

    /// Story 82: crea un terminal y atiende su `TermEvent::OpenLink` (Ctrl+clic en un enlace) con `open_target`.
    fn new_term(
        cfg: TermConfig,
        gate: InputGate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TermView> {
        let view = cx.new(|cx| TermView::new(cfg, gate, window, cx));
        cx.subscribe(&view, |this, _v, ev: &TermEvent, cx| match ev {
            TermEvent::OpenLink(t) => this.open_target(t.clone(), cx),
        })
        .detach();
        view
    }

    /// Story 80 (FR-65/67/69, §13.5): abre lo que resolvió un enlace de la terminal. Archivo => `open_at`; carpeta => la
    /// despliega y selecciona en el árbol (sin `OpenFile` ni cambiar el visor); URL => navegador de Windows.
    pub fn open_target(&mut self, t: Target, cx: &mut Context<Self>) {
        match t {
            Target::File {
                root,
                full,
                line,
                col,
            } => self.open_at(root, full, line.map(|l| (l, col.unwrap_or(1))), cx),
            Target::Dir { root, full } => self.reveal_dir(&root, &full, cx),
            Target::Url(u) => {
                // Solo verificación: `AGM_TEST_URL_LOG=1` anota la llamada y NO abre el navegador.
                #[cfg(feature = "test-hooks")]
                if std::env::var("AGM_TEST_URL_LOG").is_ok_and(|v| v == "1") {
                    (self.cfg.log)(format!(
                        "enlace: open_url({u:?}) interceptada (AGM_TEST_URL_LOG), no se abre"
                    ));
                    return;
                }
                if let Err(e) = agm_core::shellopen::open_url(&u) {
                    (self.cfg.log)(format!("enlace: no se pudo abrir la URL: {e}"));
                    self.notice = Some(format!("No se puede abrir el enlace: {e}"));
                    cx.notify();
                }
            }
        }
    }

    /// Raíz de la pestaña activa.
    fn active_root(&self) -> Option<Root> {
        let tc = self.cfg.tree.as_ref()?;
        (tc.root_for)(self.ws.tabs.get(self.ws.active)?)
    }

    /// Carpeta de un enlace: si cuelga de la raíz del proyecto, `TreeView::reveal` + árbol visible + foco (como
    /// `CodeEvent::Reveal`); fuera, aviso informativo (S187). No emite `OpenFile` ni toca el visor.
    fn reveal_dir(&mut self, root: &Root, full: &str, cx: &mut Context<Self>) {
        let tab = self.active_root();
        let session = self
            .ws
            .tabs
            .get(self.ws.active)
            .map(|t| t.session.clone())
            .unwrap_or_default();
        let tree = (tab.as_ref() == Some(root))
            .then(|| self.trees.get(&session).cloned())
            .flatten();
        let shown = tree.is_some_and(|tree| tree.update(cx, |t, cx| t.reveal(full, cx)));
        if shown {
            self.notice = None;
            if !self.tree_visible {
                self.toggle_tree(cx);
            }
            self.restore = Restore::Tree;
            self.focus_pending = true;
            self.focus_now(Restore::Tree, cx);
        } else {
            self.notice = Some(format!("La carpeta está fuera del proyecto: {full}"));
        }
        cx.notify();
    }

    /// Story 80 (FR-67, S200): abre `full` (en el sistema de `root`) y lleva el cursor a `goto` (línea, columna; 1-based;
    /// sin posición, la línea 1). Si el visor ya muestra ese archivo, solo mueve el cursor y da el foco (el búfer sin
    /// guardar se conserva, sin duplicar). Dentro del proyecto igual que abrir desde el árbol; fuera, se lee desde su
    /// propia raíz, sin tocar el árbol ni el archivo persistido de la pestaña.
    pub fn open_at(
        &mut self,
        root: Root,
        full: String,
        goto: Option<(u32, u32)>,
        cx: &mut Context<Self>,
    ) {
        let a = self.ws.active;
        let Some(session) = self.ws.tabs.get(a).map(|t| t.session.clone()) else {
            return;
        };
        let inside = self.active_root().as_ref() == Some(&root);
        let (l, c) = goto.unwrap_or((1, 1));
        if let Some(v) = self.viewers.get(&session).cloned() {
            if v.read(cx).shows(&root, &full) {
                self.notice = None;
                v.update(cx, |v, cx| v.goto(l, c, cx));
                self.focus_viewer(cx);
                cx.notify();
                return;
            }
        }
        if self.guard_viewer(&session, Next::Open(full.clone()), cx) {
            self.link_open = Some(LinkOpen {
                full,
                root,
                inside,
                goto,
            });
            return;
        }
        self.notice = None;
        if inside {
            self.ws.tabs[a].file = Some(full.clone());
        }
        self.make_viewer_in(
            full,
            true,
            Some((if inside { None } else { Some(root) }, Some((l, c)))),
            cx,
        );
        self.focus_viewer(cx);
        if inside {
            self.save_now();
        }
        cx.notify();
    }

    fn close_file(&mut self, cx: &mut Context<Self>) {
        let a = self.ws.active;
        let Some(t) = self.ws.tabs.get_mut(a) else {
            return;
        };
        t.file = None;
        let s = t.session.clone();
        self.viewers.remove(&s);
        self.focus_pending = true;
        self.save_now();
        cx.notify();
    }

    /// Restaura el archivo abierto de la pestaña activa (al arrancar o al activarla).
    fn ensure_viewer(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.ws.tabs.get(self.ws.active) else {
            return;
        };
        let Some(f) = tab.file.clone().filter(|f| !f.is_empty()) else {
            return;
        };
        if !self.viewers.contains_key(&tab.session) {
            self.make_viewer(f, false, cx);
        }
    }

    /// Abre la paleta de la pestaña activa. El foco pasa al terminal (si estaba en el árbol/visor): es el que tiene el
    /// `EntityInputHandler` registrado y desvía a la paleta el texto WM_CHAR/IME mientras el gate esté cerrado.
    fn open_palette(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            return;
        }
        let Some(t) = self.ws.tabs.get(self.ws.active) else {
            return;
        };
        self.prev_focus = if self
            .trees
            .get(&t.session)
            .is_some_and(|v| v.read(cx).focus_handle().is_focused(window))
        {
            Restore::Tree
        } else if self
            .viewers
            .get(&t.session)
            .is_some_and(|v| v.read(cx).focus_handle().is_focused(window))
        {
            Restore::Viewer
        } else {
            Restore::Terminal
        };

        let Some(tree) = self.trees.get(&t.session) else {
            return;
        };
        let files = tree.read(cx).files();
        let session = t.session.clone();
        let log = self.cfg.log.clone();
        (log)(format!("paleta: abierta ({} rutas)", files.len()));
        let view = cx.new(|cx| PaletteView::new(files, log, cx));
        // Story 44: fuente `Commands` (prefijo `>`) según el estado de la pestaña activa.
        let pinned = self
            .cfg
            .folders
            .as_ref()
            .is_some_and(|f| f.snapshot().is_favorite(&t.origin_or_cwd().to_string()));
        let has_recents = self
            .cfg
            .folders
            .as_ref()
            .is_some_and(|f| !f.snapshot().recents.is_empty());
        let has_viewer = self.viewers.contains_key(&t.session);
        let cmds = file_menu::commands(!self.special(), pinned, has_recents, has_viewer);
        view.update(cx, |v, _| v.set_commands(cmds));
        let weak = view.downgrade();
        let sink: ModalSink = std::rc::Rc::new(move |t: ModalText<'_>, cx: &mut App| {
            let _ = weak.update(cx, |p, cx| match t {
                ModalText::Commit(s) => p.commit(s, cx),
                ModalText::Preedit(s) => p.preedit(s, cx),
            });
        });
        let _guard = self.gate.block_with(sink);
        let _sub = cx.subscribe_in(&view, window, |this, _v, ev: &PaletteEvent, window, cx| {
            let session = this.palette.as_ref().map(|p| p.session.clone());
            (this.cfg.log)(match ev {
                PaletteEvent::Close => "paleta: cerrada".to_string(),
                PaletteEvent::Pick(r) => format!("paleta: elegida {r}"),
                PaletteEvent::Command(c) => format!("paleta: comando {c:?}"),
            });
            this.palette = None; // soltar la paleta suelta su ModalGuard: el terminal vuelve a recibir texto
            this.restore = this.prev_focus;
            this.focus_pending = true;
            this.focus_now(this.prev_focus, cx); // O5 (QA 34): devuelve el foco a quien lo tenía antes de abrir la paleta
            if let PaletteEvent::Command(c) = ev {
                this.run_command(*c, window, cx);
            }
            if let (PaletteEvent::Pick(rel), Some(s)) = (ev, session) {
                if let Some(tree) = this.trees.get(&s).cloned() {
                    tree.update(cx, |t, cx| t.open_path(rel, cx));
                    this.restore = Restore::Viewer;
                }
            }
            cx.notify();
        });
        self.palette = Some(PaletteSlot {
            view,
            session,
            _guard,
            _sub,
        });
        self.focus_pending = true;
        cx.notify();
    }

    /// Pide el foco de teclado para el árbol o el visor de la pestaña activa en cuanto acaben los efectos pendientes
    /// (con entrada real, el `focus()` hecho solo durante el render no dejaba el teclado en el visor). El terminal sigue
    /// el camino de `focus_pending`.
    fn focus_now(&mut self, who: Restore, cx: &mut Context<Self>) {
        let Some(s) = self.ws.tabs.get(self.ws.active).map(|t| t.session.clone()) else {
            return;
        };
        let h = match who {
            Restore::Tree => self.trees.get(&s).map(|v| v.read(cx).focus_handle()),
            Restore::Viewer => self.viewers.get(&s).map(|v| v.read(cx).focus_handle()),
            Restore::Terminal if !self.special() => self
                .views
                .get(self.ws.active)
                .and_then(|tp| tp.focused())
                .map(|p| p.view.read(cx).focus_handle()),
            Restore::Terminal => None,
        };
        let (Some(h), Some(w)) = (h, cx.windows().into_iter().next()) else {
            return;
        };
        let log = self.cfg.log.clone();
        cx.spawn(async move |_this, cx| {
            // varios intentos: algo desenfoca la ventana justo tras mostrarse/ocultarse el diálogo
            for ms in [10u64, 60, 200] {
                cx.background_executor().timer(std::time::Duration::from_millis(ms)).await;
                let h = h.clone();
                let log = log.clone();
                // Story 36 (telemetría): solo se anota cuando el intento realmente tuvo que enfocar. Medido (focusreal, 5 casos):
                // el de 10 ms enfoca siempre (visor desenfocado con la ventana activa) y los de 60/200 ms ya no hacían nada; sin
                // `focus_now` el teclado real se pierde (gate34 focusreal: 2 de 2 FALLOS). El desenfoque ocurre tras el render de
                // restauración (`focus_pending`), con la ventana activa y otro elemento enfocado; causa no hallada en el lado app.
                let _ = cx.update(|cx| {
                    w.update(cx, |_, window, cx| {
                        if !h.is_focused(window) {
                            log(format!("foco-ahora: tras esperar {ms} ms el destino no tenía el foco (ventana_activa={}); se reenfoca", window.is_window_active()));
                        }
                        h.focus(window, cx)
                    })
                });
            }
        })
        .detach();
    }

    /// Cierra la paleta por un clic fuera de su caja (D1): el clic sigue su curso y el foco lo decide él.
    fn dismiss_palette(&mut self, cx: &mut Context<Self>) {
        if self.palette.take().is_some() {
            (self.cfg.log)("paleta: cerrada".to_string());
            cx.notify();
        }
    }

    /// ¿Algún terminal de la pestaña activa tiene el foco? (Ctrl+P solo abre la paleta si NO lo tiene.)
    fn terminal_focused(&self, window: &Window, cx: &App) -> bool {
        self.views.get(self.ws.active).is_some_and(|tp| {
            tp.panes
                .values()
                .any(|p| p.view.read(cx).focus_handle().is_focused(window))
        })
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        // La paleta es de una pestaña: si esa pestaña ya no es la activa (cerrada, otra activada), la paleta se descarta
        // y con ella su ModalGuard (otro camino de cierre distinto de Esc/Enter).
        if self.palette.as_ref().is_some_and(|p| {
            self.ws.tabs.get(self.ws.active).map(|t| &t.session) != Some(&p.session)
        }) {
            self.palette = None;
        }
        // Story 56: el maximizado sigue al foco y desaparece con < 2 paneles (cerrar/crear con uno maximizado).
        for tp in &mut self.views {
            tp.sync_zoom();
        }
        self.save_now();
        self.ensure_started(cx);
        self.sync_projects();
        self.focus_pending = true;
        cx.notify();
    }

    /// Abre una pestaña por carpeta (ruta Windows o Linux).
    pub fn open_folder(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(e) = (self.cfg.check)(path) {
            self.notice = Some(e);
            cx.notify();
            return;
        }
        self.set_panel_active(false, cx);
        let live = (self.cfg.live)();
        // sin reutilizar sesiones de paneles de otras pestañas ni nombres con el kill en vuelo (story 19)
        let extra = self.used_sessions();
        match self
            .ws
            .open_folder_excluding(path, panes::SHELL_CMD, &live, &extra)
        {
            Ok(i) => {
                (self.cfg.log)(format!(
                    "pestaña abierta: {} cwd={} sesion={} reservadas={:?}",
                    path,
                    self.ws.tabs[i].cwd,
                    self.ws.tabs[i].session,
                    self.cfg.tracker.reserved()
                ));
                if let Some(f) = &self.cfg.folders {
                    f.touch(path); // story 43: solo apertura explícita con éxito (no al restaurar)
                }
                if let Some(tab) = self.reattach_detached(i, &extra) {
                    // S43: pestaña cerrada con Ctrl+Shift+K: vuelve con todos sus paneles y divisiones, reenganchados.
                    let gate = self.gate.clone();
                    let make = &self.cfg.make_term;
                    let tp = TabPanes::restore(&tab, &self.cfg.cmd, |pt| {
                        Self::new_term(make(pt), gate.clone(), window, cx)
                    });
                    self.views.push(tp);
                    self.ws.tabs[i].layout = None;
                    self.notice = None;
                    self.changed(cx);
                    return;
                }
                let tc = (self.cfg.make_term)(&self.ws.tabs[i]);
                let t = &self.ws.tabs[i];
                self.views.push(TabPanes::new(
                    Self::new_term(tc, self.gate.clone(), window, cx),
                    &t.session,
                    &t.cmd,
                ));
                self.notice = None;
                self.changed(cx);
            }
            Err(e) => {
                self.notice = Some(e);
                cx.notify();
            }
        }
    }

    /// Favoritas/recientes (story 43): activa la pestaña de esa carpeta si ya está abierta (y la sube a recientes) o la abre.
    pub fn open_or_focus(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(i) = self.ws.find_open(path) {
            if let Some(f) = &self.cfg.folders {
                f.touch(path);
            }
            self.activate(i, cx);
            self.focus_pending = true;
            return;
        }
        self.open_folder(path, window, cx);
    }

    /// Si la pestaña recién abierta (`i`) es de una carpeta cerrada antes con `Ctrl+Shift+K`, la sustituye por la guardada
    /// (sesión y layout) y marca todas sus sesiones como restauradas. Si alguna sesión choca con otra pestaña, no se usa.
    fn reattach_detached(&mut self, i: usize, used: &[String]) -> Option<Tab> {
        let cwd = self.ws.tabs[i].cwd.clone();
        let d = self.ws.take_detached(&cwd)?;
        let mut sess: Vec<String> = d
            .layout
            .iter()
            .flat_map(|l| l.panes.iter().map(|p| p.session.clone()))
            .collect();
        if !sess.contains(&d.session) {
            sess.push(d.session.clone());
        }
        if sess
            .iter()
            .any(|s| !model::valid_session(s) || used.contains(s))
        {
            (self.cfg.log)(format!(
                "pestaña desacoplada de {cwd}: sesiones en conflicto {sess:?}; se abre limpia"
            ));
            return None;
        }
        (self.cfg.log)(format!(
            "pestaña desacoplada de {cwd}: se restaura con sesiones {sess:?}"
        ));
        (self.cfg.mark_restored)(&sess);
        self.ws.tabs[i] = d.clone();
        Some(d)
    }

    /// Selector nativo de carpeta (admite varias a la vez); cada una abre una pestaña. `focus_existing` (menú «Archivo»,
    /// FR-29) enfoca la pestaña de esa carpeta si ya está abierta en vez de duplicarla; `Ctrl+Shift+T` y «+» siguen
    /// abriendo pestaña nueva (homónimas, story 08). Story 44 (S71): `IFileOpenDialog` ya no bloquea el hilo de GPUI;
    /// el `gate` queda cerrado mientras espera y se pide el foco al volver (GPUI desenfoca tras el diálogo, deuda 34).
    fn pick_folder(&mut self, focus_existing: bool, window: &mut Window, cx: &mut Context<Self>) {
        (self.cfg.log)(format!(
            "selector de carpeta: abierto focus_existing={focus_existing}"
        ));
        let prev = self.focus_kind(window, cx);
        self.pick_gen += 1;
        let gen = self.pick_gen;
        self.pick_guard = Some(self.gate.block());
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some("Abrir carpeta de proyecto".into()),
        });
        // Tope (story 52): si el selector queda oculto o no resuelve, el gate se abre a los 60 s (una sola espera, solo con el selector abierto).
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PICK_GUARD_MAX).await;
            let _ = this.update(cx, |this, cx| {
                if this.pick_gen == gen && this.pick_guard.take().is_some() {
                    (this.cfg.log)("selector de carpeta: sin respuesta tras el tope; se libera la entrada del terminal".into());
                    cx.notify();
                }
            });
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            let res = rx.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.pick_gen == gen {
                    this.pick_guard = None;
                }
                let mut opened = false;
                if let Ok(Ok(Some(paths))) = res {
                    opened = !paths.is_empty();
                    for p in paths {
                        let p = p.to_string_lossy();
                        if focus_existing {
                            this.open_or_focus(&p, window, cx);
                        } else {
                            this.open_folder(&p, window, cx);
                        }
                    }
                }
                (this.cfg.log)("selector de carpeta: cerrado".to_string());
                // GPUI desenfoca tras el diálogo (deuda 34): el foco vuelve a quien lo tenía (o al terminal nuevo) con reintentos.
                let back = if opened { Restore::Terminal } else { prev };
                this.restore = back;
                this.focus_pending = true;
                this.focus_now(back, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Story 52 (FR-37), paso 1 de «Recuperar terminal»: cancela por sus DUEÑOS todo lo que cierra el `InputGate` (ver
    /// `input_gate::RESET_OWNERS`): confirmaciones, menú «Archivo», paleta, selector de carpeta (guard con tope), diálogos y menús del
    /// árbol y diálogos del visor de TODAS las pestañas. Devuelve cuántos guards quedaron sin dueño (fuga) tras cancelar.
    fn recover_overlays(&mut self, cx: &mut Context<Self>) -> u32 {
        self.confirm = None;
        self.file_menu = None;
        self.help_menu = None;
        self.palette = None;
        self.pick_guard = None;
        for t in self.trees.values().cloned().collect::<Vec<_>>() {
            t.update(cx, |t, cx| t.dismiss_modals(cx));
        }
        for v in self.viewers.values().cloned().collect::<Vec<_>>() {
            v.update(cx, |v, cx| {
                v.dismiss_dialog(cx);
            });
        }
        let holders = self.gate.holders();
        let leaked = self.gate.reset();
        debug_assert_eq!(holders, leaked);
        if leaked > 0 {
            (self.cfg.log)(format!("recuperar terminal: FUGA de gate: {leaked} guard(s) sin dueño vivo (epoch {}); entrada liberada por la fuerza", self.gate.epoch()));
        }
        leaked
    }

    /// «Recuperar terminal» (menú «Archivo», paleta `>`, `Ctrl+Shift+R`, banda de modo copia): paso 1 en el hilo de UI (overlays,
    /// gate, estado local del terminal, foco) y paso 2 en un hilo de fondo (modo copia de tmux y reenganche del cliente a la
    /// MISMA sesión; ver `TermView::recover`). `target`: el panel de la banda; `None` = el panel con el foco de la pestaña activa.
    pub(crate) fn recover_terminal(
        &mut self,
        target: Option<agm_core::layout::PaneId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let leaked = self.recover_overlays(cx);
        (self.cfg.log)(format!(
            "recuperar terminal: overlays cancelados (fugas: {leaked})"
        ));
        self.restore = Restore::Terminal;
        let view = self.views.get(self.ws.active).and_then(|tp| match target {
            Some(id) => tp.panes.get(&id),
            None => tp.focused(),
        });
        if let Some(p) = view.map(|p| p.view.clone()) {
            p.update(cx, |v, cx| v.recover(window, cx));
        } else {
            self.focus_pending = true;
        }
        cx.notify();
    }

    /// `Ctrl+Shift+W`: igual que el `×` de la pestaña activa.
    fn close_active(&mut self, cx: &mut Context<Self>) {
        self.request_close(self.ws.active, cx);
    }

    /// Pide cerrar la pestaña `i` (`×`, `Ctrl+Shift+W`; S42): si algún panel tiene en primer plano un proceso distinto
    /// del shell (p. ej. `claude`) abre el diálogo de confirmación; si todos están en el shell, cierra sin preguntar. La
    /// consulta a tmux (`wsl.exe`) corre en un hilo de fondo. Con «No volver a preguntar» activado cierra directamente.
    fn request_close(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(session) = self.ws.tabs.get(i).map(|t| t.session.clone()) else {
            return;
        };
        if self.confirm.is_some() || self.checking {
            return;
        }
        if self.guard_viewer(&session, Next::CloseTab(session.clone()), cx) {
            return;
        }
        if self.ws.skip_close_confirm {
            self.close_at(i, cx);
            return;
        }
        let key = session.clone();
        let mut sessions = self
            .views
            .get(i)
            .map(|tp| tp.sessions())
            .unwrap_or_default();
        if !sessions.contains(&key) {
            sessions.push(key.clone());
        }
        let claude: Vec<String> = self
            .views
            .get(i)
            .map(|tp| {
                tp.panes
                    .values()
                    .filter(|p| p.kind == PaneKind::Claude)
                    .map(|p| p.session.clone())
                    .collect()
            })
            .unwrap_or_default();
        let fg = self.cfg.fg.clone();
        let list = sessions.clone();
        self.checking = true;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { fg(&list) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.finish_close_check(key, sessions.len(), claude, res, cx)
            });
        })
        .detach();
    }

    /// Resultado de la consulta de procesos: cierra, o abre el diálogo si hay algo en primer plano (o no se pudo saber).
    fn finish_close_check(
        &mut self,
        key: String,
        n: usize,
        claude: Vec<String>,
        res: Result<Vec<PaneProc>, String>,
        cx: &mut Context<Self>,
    ) {
        self.checking = false;
        let Some(i) = self.ws.tabs.iter().position(|t| t.session == key) else {
            return;
        };
        let (procs, unknown, has_claude) = match &res {
            Ok(v) => {
                let busy: Vec<&PaneProc> = v
                    .iter()
                    .filter(|p| !sessions::is_shell(&p.command))
                    .collect();
                let names = busy
                    .iter()
                    .map(|p| {
                        if claude.contains(&p.session) {
                            "claude".to_string()
                        } else {
                            p.command.clone()
                        }
                    })
                    .collect::<Vec<_>>();
                (
                    names,
                    false,
                    busy.iter().any(|p| claude.contains(&p.session)),
                )
            }
            Err(_) => (Vec::new(), true, false),
        };
        if procs.is_empty() && !unknown {
            (self.cfg.log)(format!(
                "cerrar pestaña {key}: todos los paneles en el shell; sin confirmación"
            ));
            self.close_at(i, cx);
            return;
        }
        (self.cfg.log)(format!("cerrar pestaña {key}: confirmación (en primer plano: {procs:?}, no comprobado: {unknown})"));
        let project = self.ws.tabs[i].project.clone();
        self.confirm = Some(CloseConfirm {
            session: key,
            project,
            sessions: n,
            procs,
            claude: has_claude,
            unknown,
            dont_ask: false,
            pane: None,
            focus: 0,
            _guard: self.gate.block(),
        });
        cx.notify();
    }

    /// «Cerrar y terminar»: guarda «No volver a preguntar» si está marcada y cierra la pestaña (mata sus sesiones).
    fn confirm_close(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.confirm.take() else { return };
        if c.dont_ask {
            self.ws.skip_close_confirm = true;
            self.save_now();
        }
        if let Some(i) = self.ws.tabs.iter().position(|t| t.session == c.session) {
            match c.pane {
                // el último terminal de la pestaña (los demás se cerraron mientras tanto) = cerrar la pestaña
                Some((id, _)) if self.views.get(i).is_some_and(|tp| tp.layout.len() > 1) => {
                    self.close_pane_at(i, id, cx)
                }
                _ => self.close_at(i, cx),
            }
        }
        self.focus_pending = true;
        cx.notify();
    }

    fn cancel_close(&mut self, cx: &mut Context<Self>) {
        if self.confirm.take().is_some() {
            (self.cfg.log)("cerrar: cancelado".to_string());
            self.focus_pending = true;
            cx.notify();
        }
    }

    /// Teclas con el diálogo abierto: Esc cancela; Tab/flechas mueven el foco; Enter/Espacio activan el control enfocado.
    fn confirm_key(&mut self, key: &str, shift: bool, cx: &mut Context<Self>) {
        let Some(c) = self.confirm.as_mut() else {
            return;
        };
        match key {
            "escape" => self.cancel_close(cx),
            "tab" | "left" | "right" => {
                let back = (key == "tab" && shift) || key == "left";
                c.focus = if back {
                    (c.focus + 2) % 3
                } else {
                    (c.focus + 1) % 3
                };
                cx.notify();
            }
            "enter" | "space" => match c.focus {
                0 if key == "enter" => self.cancel_close(cx),
                1 => {
                    c.dont_ask = !c.dont_ask;
                    cx.notify();
                }
                2 if key == "enter" => self.confirm_close(cx),
                _ => {}
            },
            _ => {}
        }
    }

    /// `Ctrl+Shift+K` (S43): cierra la pestaña SIN terminar sus sesiones y sin confirmación. Al soltar las vistas se cierran
    /// las ConPTY (clientes de tmux); las sesiones siguen vivas y se reenganchan al reabrir la carpeta (como al cerrar la ventana).
    fn detach_at(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(mut t) = self.ws.close(i) else {
            return;
        };
        let tp = self.views.remove(i);
        let sessions = tp.sessions();
        t.layout = Some(tp.export());
        self.ws.remember_detached(&t); // layout completo: se restaura al reabrir la carpeta
        drop(tp);
        (self.cfg.log)(format!(
            "pestaña cerrada sin terminar sesiones: sesion={} paneles={} siguen vivas={sessions:?}",
            t.session,
            sessions.len()
        ));
        self.changed(cx);
    }

    /// Cierra la pestaña `i` y mata las sesiones tmux de TODOS sus paneles (FR-25 b). Los nombres quedan reservados
    /// (conjunto "en vuelo") hasta que cada `kill-session` confirme; los `wsl.exe` corren en hilos de fondo. Cerrar la
    /// VENTANA no pasa por aquí: no mata nada.
    fn close_at(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(t) = self.ws.close(i) else { return };
        let tp = self.views.remove(i); // al soltar las vistas se cierran las ConPTY
        let mut sessions = tp.sessions();
        drop(tp);
        if !sessions.contains(&t.session) {
            sessions.push(t.session.clone());
        }
        (self.cfg.log)(format!(
            "pestaña cerrada: sesion={} paneles={} kill={sessions:?}",
            t.session,
            sessions.len()
        ));
        let c = sessions::close_sessions(&self.cfg.tracker, sessions, self.cfg.kill.clone());
        for r in c.rejected {
            (self.cfg.log)(format!(
                "kill-session: nombre no válido {r:?}; no se mata nada con él"
            ));
        }
        self.changed(cx);
    }

    fn move_tab(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if from >= self.views.len() || to >= self.views.len() || from == to {
            return;
        }
        self.ws.move_tab(from, to);
        let e = self.views.remove(from);
        self.views.insert(to, e);
        self.changed(cx);
    }

    fn activate(&mut self, i: usize, cx: &mut Context<Self>) {
        if i < self.views.len() {
            self.set_panel_active(false, cx);
            self.ws.activate(i);
            self.changed(cx);
        }
    }

    /// Muestra la pestaña fija «Panel» (S43).
    fn show_panel(&mut self, cx: &mut Context<Self>) {
        self.set_panel_active(true, cx);
        self.panel_sel = None;
        self.focus_pending = true;
        cx.notify();
    }

    /// Ctrl+PgUp/PgDn y Ctrl+(Shift+)Tab: la pestaña «Panel» es la primera de la rueda.
    fn cycle_tab(&mut self, back: bool, cx: &mut Context<Self>) {
        let n = self.ws.tabs.len();
        let pos = if self.panel_active {
            0
        } else {
            self.ws.active + 1
        }; // 0 = Panel
        let next = if back {
            (pos + n) % (n + 1)
        } else {
            (pos + 1) % (n + 1)
        };
        if next == 0 {
            self.show_panel(cx);
        } else {
            self.activate(next - 1, cx);
        }
    }

    /// Teclado del panel: Arriba/Abajo mueven la selección, Intro va a la sesión seleccionada.
    fn panel_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let d = self.panel_data(cx);
        let t = panel_view::targets(&d.cards);
        if t.is_empty() {
            return false;
        }
        match key {
            "down" => self.panel_sel = Some(self.panel_sel.map_or(0, |i| (i + 1).min(t.len() - 1))),
            "up" => {
                self.panel_sel = Some(self.panel_sel.map_or(t.len() - 1, |i| i.saturating_sub(1)))
            }
            "enter" => match self.panel_sel.and_then(|i| t.get(i)) {
                Some((p, s)) => {
                    let (p, s) = (p.clone(), s.clone());
                    self.focus_session(&p, s.as_deref(), cx);
                    return true;
                }
                None => return false,
            },
            _ => return false,
        }
        cx.notify();
        true
    }

    // ------------------------------------------------------------ paneles (story 09)
    /// Sesiones de las pestañas y paneles abiertos.
    fn live_sessions(&self) -> Vec<String> {
        self.views
            .iter()
            .flat_map(|tp| tp.sessions())
            .chain(self.ws.tabs.iter().map(|t| t.session.clone()))
            .collect()
    }

    /// Todas las sesiones en uso (pestañas y paneles) más las que tienen el kill en vuelo: una pestaña o panel nuevo no
    /// puede reutilizar ninguna.
    fn used_sessions(&self) -> Vec<String> {
        let mut v = self.live_sessions();
        v.extend(self.cfg.tracker.reserved());
        v
    }

    /// Divide el panel con foco: el nuevo es una sesión tmux propia `<proyecto>-<n>` en la misma carpeta, toma el foco.
    /// La consulta de sesiones vivas (`wsl.exe`, ~100-200 ms) corre en segundo plano; el hilo de UI no se bloquea.
    fn split_pane(
        &mut self,
        axis: Axis,
        kind: PaneKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.add_pane(Some(axis), kind, window, cx)
    }

    /// «+» (story 41, S63): terminal nuevo (shell) repartiendo la hoja de mayor área (`Layout::add_balanced`).
    pub(crate) fn add_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ws.tabs.is_empty() {
            return;
        }
        self.add_pane(None, PaneKind::Bash, window, cx)
    }

    /// Área aproximada de los paneles (px lógicos) para repartir con `add_balanced`: ventana menos barras, árbol y lista.
    fn pane_area(&self, window: &Window, cx: &App) -> (f32, f32) {
        let t = cx.theme();
        let v = window.viewport_size();
        let (mut w, h) = (f32::from(v.width), f32::from(v.height));
        let a = self.ws.active;
        if self.tree_visible
            && self
                .ws
                .tabs
                .get(a)
                .is_some_and(|t| self.trees.contains_key(&t.session))
        {
            w -= self.tree_width(w, cx);
        }
        w -= t.widths.term_list;
        (
            w.max(1.),
            (h - t.heights.tab_bar - t.heights.status_bar - t.heights.pane_header).max(1.),
        )
    }

    /// Ancho del árbol (px lógicos) con `ws.tree_w` acotado a [160, 50 % de la ventana] (story 57, S93).
    fn tree_width(&self, window_w: f32, cx: &App) -> f32 {
        let def = cx.theme().widths.tree;
        divider::clamp_tree(self.ws.tree_w.unwrap_or(def), def, window_w)
    }

    /// Ancho (px) del área principal (visor + terminales) a la derecha del árbol, y si hay árbol visible en esta pestaña.
    fn main_width(&self, window_w: f32, cx: &App) -> f32 {
        let a = self.ws.active;
        let tree = self.tree_visible
            && !self.special()
            && self
                .ws
                .tabs
                .get(a)
                .is_some_and(|t| self.trees.contains_key(&t.session));
        if tree {
            window_w - self.tree_width(window_w, cx) - agm_core::layout::SEP
        } else {
            window_w
        }
    }

    fn set_divider(
        &mut self,
        id: DividerId,
        px_a: f32,
        window_w: f32,
        avail: f32,
        cx: &mut Context<Self>,
    ) {
        match id {
            DividerId::Tree => {
                self.ws.tree_w = Some(divider::clamp_tree(px_a, cx.theme().widths.tree, window_w))
            }
            DividerId::Viewer => {
                let r = divider::ratio_from_px(px_a, avail, divider::VIEWER_MIN, divider::TERM_MIN);
                if let Some(t) = self.ws.tabs.get_mut(self.ws.active) {
                    t.split = Some(r);
                }
            }
        }
        self.div_drag = Some(id);
        self.save_soon(cx);
        cx.notify();
    }

    /// Doble clic en el asa: vuelve al ancho (árbol) o proporción (visor) por defecto.
    fn reset_divider(&mut self, id: DividerId, cx: &mut Context<Self>) {
        match id {
            DividerId::Tree => self.ws.tree_w = None,
            DividerId::Viewer => {
                if let Some(t) = self.ws.tabs.get_mut(self.ws.active) {
                    t.split = None;
                }
            }
        }
        self.save_soon(cx);
        cx.notify();
    }

    /// Teclado (S90): `Ctrl+Alt+←/→` mueve el divisor del panel con foco (árbol → su divisor; visor u otro foco fuera del
    /// terminal → visor↔terminal si hay visor, si no el del árbol). `false` si no aplica (p. ej. foco en el terminal).
    fn divider_key(
        &mut self,
        dir: i32,
        big: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let a = self.ws.active;
        let Some(tab) = self.ws.tabs.get(a) else {
            return false;
        };
        if self.terminal_focused(window, cx) {
            return false;
        }
        let has_viewer = self.viewers.contains_key(&tab.session);
        let tree_here = self.tree_visible && self.trees.contains_key(&tab.session);
        let tree_focus = self
            .trees
            .get(&tab.session)
            .is_some_and(|v| v.read(cx).focus_handle().is_focused(window));
        let vw = f32::from(window.viewport_size().width);
        let def = cx.theme().widths.tree;
        if tree_here && (tree_focus || !has_viewer) {
            self.ws.tree_w = Some(divider::step_tree(
                self.ws.tree_w.unwrap_or(def),
                def,
                vw,
                dir,
                big,
            ));
        } else if has_viewer {
            let avail = self.main_width(vw, cx) - agm_core::layout::SEP;
            let cur = self.ws.tabs[a].split.unwrap_or(divider::DEFAULT_SPLIT);
            self.ws.tabs[a].split = Some(divider::step_key(
                cur,
                avail,
                dir,
                big,
                divider::VIEWER_MIN,
                divider::TERM_MIN,
            ));
        } else {
            return false;
        }
        self.save_soon(cx);
        cx.notify();
        true
    }

    /// Suelta cualquier arrastre de separador/divisor (deja de pintarse en acento).
    fn end_drag(&mut self, cx: &mut Context<Self>) {
        let a = self.sep_drag.take().is_some();
        let b = self.div_drag.take().is_some();
        if a || b {
            cx.notify();
        }
    }

    /// Cuerpo de una pestaña de proyecto (story 57): `[árbol | divisor] [visor | divisor] terminales`. Los dos divisores
    /// son arrastrables (`divider.rs`); el árbol mide `ws.tree_w` y el visor `split · ancho` (ambos acotados al pintar,
    /// así que cualquier ancho de ventana respeta mínimos/máximos).
    fn render_body_row(
        &mut self,
        tree: Option<Entity<TreeView>>,
        viewer: Option<Entity<CodeView>>,
        panes_el: AnyElement,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let vw = f32::from(window.viewport_size().width);
        let dragging = self.div_drag;
        let reset = |id: DividerId, cx: &mut Context<Self>| {
            let me = cx.weak_entity();
            move |_w: &mut Window, app: &mut App| {
                let _ = me.update(app, |this, cx| this.reset_divider(id, cx));
            }
        };
        let tree_w = self.tree_width(vw, cx);
        let main_w = if tree.is_some() {
            vw - tree_w - agm_core::layout::SEP
        } else {
            vw
        };
        let main = match viewer {
            Some(v) => {
                let avail = (main_w - agm_core::layout::SEP).max(1.);
                let split = self
                    .ws
                    .tabs
                    .get(self.ws.active)
                    .and_then(|t| t.split)
                    .unwrap_or(divider::DEFAULT_SPLIT);
                let viewer_w =
                    divider::clamp_ratio(split, avail, divider::VIEWER_MIN, divider::TERM_MIN)
                        * avail;
                // Story 62 (FR-48): color y letra git del archivo abierto, según el estado vigente del árbol de la pestaña.
                let deco = self
                    .ws
                    .tabs
                    .get(self.ws.active)
                    .and_then(|t| self.trees.get(&t.session))
                    .and_then(|tr| tr.read(cx).deco_of(v.read(cx).path()));
                v.update(cx, |v, _| {
                    v.set_avail_w(viewer_w);
                    v.set_git(deco);
                });
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_row()
                    .on_drag_move::<DivDrag>(cx.listener(
                        move |this, ev: &DragMoveEvent<DivDrag>, w, cx| {
                            if ev.drag(cx).0 != DividerId::Viewer {
                                return;
                            }
                            let a_px = f32::from(ev.event.position.x - ev.bounds.origin.x)
                                - agm_core::layout::SEP / 2.;
                            let avail = f32::from(ev.bounds.size.width) - agm_core::layout::SEP;
                            this.set_divider(
                                DividerId::Viewer,
                                a_px,
                                f32::from(w.viewport_size().width),
                                avail,
                                cx,
                            );
                        },
                    ))
                    .child(div().w(px(viewer_w)).h_full().flex_none().flex().child(v))
                    .child(divider::handle(
                        DividerId::Viewer,
                        dragging == Some(DividerId::Viewer),
                        reset(DividerId::Viewer, cx),
                        cx,
                    ))
                    .child(div().flex_1().min_w_0().h_full().child(panes_el))
            }
            None => div().flex_1().min_w_0().h_full().child(panes_el),
        };
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_row()
            .on_drag_move::<DivDrag>(cx.listener(
                move |this, ev: &DragMoveEvent<DivDrag>, w, cx| {
                    if ev.drag(cx).0 != DividerId::Tree {
                        return;
                    }
                    let a_px = f32::from(ev.event.position.x - ev.bounds.origin.x)
                        - agm_core::layout::SEP / 2.;
                    this.set_divider(
                        DividerId::Tree,
                        a_px,
                        f32::from(w.viewport_size().width),
                        0.,
                        cx,
                    );
                },
            ))
            .when_some(tree, |d, t| {
                d.child(div().w(px(tree_w)).h_full().flex_none().child(t))
                    .child(divider::handle(
                        DividerId::Tree,
                        dragging == Some(DividerId::Tree),
                        reset(DividerId::Tree, cx),
                        cx,
                    ))
            })
            .child(main)
    }

    fn can_add(layout: &agm_core::layout::Layout, axis: Option<Axis>) -> bool {
        if axis.is_some() {
            layout.can_split()
        } else {
            layout.len() < agm_core::layout::MAX_PANES
        }
    }

    /// `axis`: `Some` divide el panel con foco; `None` reparte equilibrado (`add_balanced`).
    fn add_pane(
        &mut self,
        axis: Option<Axis>,
        kind: PaneKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let a = self.ws.active;
        let Some(tab) = self.ws.tabs.get(a).cloned() else {
            return;
        };
        let (aw, ah) = self.pane_area(window, cx);
        // «+» (`axis == None`) elige él mismo la hoja (`add_balanced`, QA 41 D2): solo cuenta el tope de paneles; con un eje
        // explícito se divide la hoja enfocada y también cuenta su profundidad.
        if !Self::can_add(&self.views[a].layout, axis) {
            self.notice = Some(format!(
                "límite de paneles: máximo {} por pestaña y {} niveles de división",
                agm_core::layout::MAX_PANES,
                agm_core::layout::MAX_DEPTH
            ));
            cx.notify();
            return;
        }
        let live_fn = self.cfg.live.clone();
        cx.spawn_in(window, async move |this, cx| {
            let live = cx.background_executor().spawn(async move { live_fn() }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                // la pestaña activa pudo cambiar o cerrarse mientras tanto: entonces no se divide nada
                if this.ws.tabs.get(a).map(|t| &t.session) != Some(&tab.session) {
                    return;
                }
                if !Self::can_add(&this.views[a].layout, axis) {
                    return;
                }
                let used = this.used_sessions();
                let used: Vec<&str> = used.iter().map(String::as_str).collect();
                let session = model::pick_free_session(&model::session_slug(&tab.project), &tab.cwd, &used, &live);
                let pane_tab = Tab { session: session.clone(), cmd: panes::cmd_for(kind, &this.cfg.cmd), ..tab.clone() };
                let view = Self::new_term((this.cfg.make_term)(&pane_tab), this.gate.clone(), window, cx);
                let tp = &mut this.views[a];
                let id = match axis {
                    Some(axis) => tp.layout.split(axis),
                    None => {
                        let (rects, _) = tp.layout.rects(aw, ah);
                        match tp.layout.add_balanced(&rects) {
                            Some(id) => id,
                            None => {
                                this.notice = Some("no cabe otro terminal: los paneles quedarían demasiado pequeños".into());
                                cx.notify();
                                return;
                            }
                        }
                    }
                };
                tp.panes.insert(id, panes::Pane { view, started: false, session: session.clone(), kind });
                (this.cfg.log)(format!("panel {id} abierto: sesion={session} tipo={kind:?} paneles={}", tp.layout.len()));
                this.notice = None;
                // QA 56 O1: el terminal nuevo recibe el foco de teclado aunque la división se pidiera desde el visor o el árbol.
                this.restore = Restore::Terminal;
                this.focus_pending = true;
                this.changed(cx);
            });
        })
        .detach();
    }

    /// «Abrir Claude aquí» (story 40, FR-27, S60): panel NUEVO de tipo `claude` en la carpeta de la pestaña activa; nunca
    /// escribe nada en un shell existente. Reparte como «+» (`add_balanced`, story 41).
    pub(crate) fn open_claude_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ws.tabs.is_empty() {
            return;
        }
        self.add_pane(None, PaneKind::Claude, window, cx);
    }

    /// Cierra un panel y mata su sesión tmux (un panel cerrado no deja procesos): el hermano ocupa su espacio y el
    /// foco pasa al vecino. El único panel de una pestaña no se cierra aquí (para eso está `Ctrl+Shift+W`).
    /// El `kill-session` (`wsl.exe`) corre en segundo plano.
    fn close_pane(&mut self, id: agm_core::layout::PaneId, cx: &mut Context<Self>) {
        self.close_pane_at(self.ws.active, id, cx)
    }

    /// `×` de una fila de la lista (story 42, S42, S63): con el último terminal equivale a cerrar la pestaña; un panel
    /// muerto o con «No volver a preguntar» se cierra directo; si no, `fg(&[sesión])` en segundo plano (el hilo de UI no
    /// espera a `wsl.exe`) y, con un proceso distinto del shell en primer plano (o sin poder saberlo), diálogo S42.
    pub(crate) fn request_close_pane(
        &mut self,
        id: agm_core::layout::PaneId,
        cx: &mut Context<Self>,
    ) {
        let a = self.ws.active;
        let Some(tab) = self.ws.tabs.get(a) else {
            return;
        };
        let Some(tp) = self.views.get(a) else { return };
        if self.confirm.is_some() || self.checking {
            return;
        }
        if tp.layout.len() <= 1 {
            return self.request_close(a, cx);
        }
        let Some(p) = tp.panes.get(&id) else { return };
        if self.ws.skip_close_confirm || p.view.read(cx).dead_in_tmux() {
            (self.cfg.log)(format!(
                "cerrar terminal {id}: {}; sin confirmación",
                if self.ws.skip_close_confirm {
                    "sin preguntar"
                } else {
                    "panel muerto"
                }
            ));
            return self.close_pane_at(a, id, cx);
        }
        let (key, session, kind) = (tab.session.clone(), p.session.clone(), p.kind);
        let fg = self.cfg.fg.clone();
        let list = vec![session.clone()];
        self.checking = true;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { fg(&list) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.finish_close_pane_check(key, id, session, kind, res, cx)
            });
        })
        .detach();
    }

    fn finish_close_pane_check(
        &mut self,
        key: String,
        id: agm_core::layout::PaneId,
        session: String,
        kind: PaneKind,
        res: Result<Vec<PaneProc>, String>,
        cx: &mut Context<Self>,
    ) {
        self.checking = false;
        let Some(i) = self.ws.tabs.iter().position(|t| t.session == key) else {
            return;
        };
        // el panel pudo cerrarse (o reiniciarse con otra sesión) mientras se consultaba tmux
        if self
            .views
            .get(i)
            .and_then(|tp| tp.panes.get(&id))
            .map(|p| &p.session)
            != Some(&session)
        {
            return;
        }
        let (procs, unknown) = match &res {
            Ok(v) => (
                v.iter()
                    .filter(|p| !sessions::is_shell(&p.command))
                    .map(|p| {
                        if kind == PaneKind::Claude {
                            "claude".to_string()
                        } else {
                            p.command.clone()
                        }
                    })
                    .collect::<Vec<_>>(),
                false,
            ),
            Err(_) => (Vec::new(), true),
        };
        if procs.is_empty() && !unknown {
            (self.cfg.log)(format!(
                "cerrar terminal {id} ({session}): en el shell; sin confirmación"
            ));
            if self.views[i].layout.len() > 1 {
                self.close_pane_at(i, id, cx)
            } else {
                self.close_at(i, cx)
            }
            return;
        }
        (self.cfg.log)(format!("cerrar terminal {id} ({session}): confirmación (en primer plano: {procs:?}, no comprobado: {unknown})"));
        let project = self.ws.tabs[i].project.clone();
        let has_claude = kind == PaneKind::Claude && !procs.is_empty();
        let label = crate::term_list::label(kind, &session);
        self.confirm = Some(CloseConfirm {
            session: key,
            project,
            sessions: 1,
            procs,
            claude: has_claude,
            unknown,
            dont_ask: false,
            pane: Some((id, label)),
            focus: 0,
            _guard: self.gate.block(),
        });
        cx.notify();
    }

    fn close_pane_at(&mut self, a: usize, id: agm_core::layout::PaneId, cx: &mut Context<Self>) {
        let Some(tab) = self.ws.tabs.get(a).cloned() else {
            return;
        };
        let tp = &mut self.views[a];
        let Some(focus) = tp.layout.close(id) else {
            self.notice = Some("es el único panel: Ctrl+Shift+W cierra la pestaña".into());
            cx.notify();
            return;
        };
        let Some(p) = tp.panes.remove(&id) else {
            return;
        };
        let session = p.session.clone();
        drop(p); // suelta la vista: se cierra la ConPTY
                 // La sesión de la pestaña ya no existe si se cerró su panel: pasa a la del panel que recibe el foco,
                 // para que `state.json` no apunte a una sesión muerta.
        if session == tab.session {
            if let Some(np) = self.views[a].panes.get(&focus) {
                self.ws.tabs[a].session = np.session.clone();
            }
        }
        (self.cfg.log)(format!(
            "panel {id} cerrado: sesion={session} foco={focus} paneles={}",
            self.views[a].layout.len()
        ));
        // El nombre queda reservado hasta que el `kill-session` termine: una división inmediata no lo reutiliza.
        let c = sessions::close_sessions(&self.cfg.tracker, vec![session], self.cfg.kill.clone());
        for r in c.rejected {
            (self.cfg.log)(format!(
                "kill-session: nombre no válido {r:?}; no se mata nada con él"
            ));
        }
        self.notice = None;
        self.changed(cx);
    }

    pub(crate) fn focus_pane(&mut self, id: agm_core::layout::PaneId, cx: &mut Context<Self>) {
        if let Some(tp) = self.views.get_mut(self.ws.active) {
            if tp.layout.focus() != id && tp.layout.set_focus(id) {
                tp.sync_zoom(); // maximizado: el nuevo activo pasa a ser el maximizado (story 56)
                self.save_soon(cx);
                cx.notify();
            }
        }
        // Un clic en el terminal recupera siempre el foco (p. ej. tras haber clicado el árbol).
        self.focus_pending = true;
        cx.notify();
    }

    /// Maximiza el panel activo o restaura (story 56, FR-36; botón de la cabecera y `Ctrl+Shift+M`). Es solo estado de la
    /// UI: el `Layout` y las sesiones tmux no cambian; el cambio de tamaño de cada vista llega por su pintado (una sola
    /// resize de ConPTY por transición).
    pub(crate) fn toggle_maximize(&mut self, cx: &mut Context<Self>) {
        let Some(tp) = self.views.get_mut(self.ws.active) else {
            return;
        };
        if tp.toggle_zoom() {
            let m = tp.zoomed();
            (self.cfg.log)(format!(
                "terminal {}: {}",
                tp.layout.focus(),
                if m.is_some() {
                    "maximizado"
                } else {
                    "restaurado"
                }
            ));
            self.focus_pending = true;
            self.save_now();
            cx.notify();
        }
    }

    /// Siguiente/anterior terminal del proyecto en el orden de la lista, con vuelta (story 56; `Ctrl+Shift+AvPág/RePág`).
    /// Con uno maximizado el nuevo activo pasa a ser el maximizado. Con uno solo no hace nada.
    pub(crate) fn cycle_terminal(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(tp) = self.views.get_mut(self.ws.active) else {
            return;
        };
        if tp.layout.cycle_focus(forward).is_some() {
            tp.sync_zoom();
            self.save_soon(cx);
            self.focus_pending = true;
            cx.notify();
        }
    }

    fn focus_dir(&mut self, dir: Dir, cx: &mut Context<Self>) -> bool {
        let Some(tp) = self.views.get_mut(self.ws.active) else {
            return false;
        };
        let ok = tp.layout.focus_dir(dir, 1000., 1000.);
        if ok {
            tp.sync_zoom();
            self.save_soon(cx);
            self.focus_pending = true;
            cx.notify();
        }
        ok
    }

    /// Arrastre de un separador: `pos` y `size` en píxeles dentro del contenedor de la división.
    pub(crate) fn drag_sep(&mut self, path: &[bool], pos: f32, size: f32, cx: &mut Context<Self>) {
        if self.sep_drag.as_deref() != Some(path) {
            self.sep_drag = Some(path.to_vec());
            cx.notify();
        }
        if let Some(tp) = self.views.get_mut(self.ws.active) {
            if tp.layout.drag_in(path, pos, size) {
                self.save_soon(cx);
                cx.notify();
            }
        }
    }

    #[cfg(feature = "test-hooks")]
    fn run_script(&mut self, sc: &str, window: &mut Window, cx: &mut Context<Self>) {
        let step_ms = std::env::var("AGM_TEST_STEP_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(2500u64);
        let steps: Vec<String> = sc
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        cx.spawn_in(window, async move |this, cx| {
            for step in steps {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(step_ms))
                    .await; // deja arrancar cada sesión
                if this
                    .update_in(cx, |this, window, cx| this.run_step(&step, window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    /// Verificación: decide la primera petición vigente del modelo (equivale al clic). `true` si había una.
    #[cfg(feature = "test-hooks")]
    fn test_decide(&mut self, d: agm_core::panel_driver::Decision) -> bool {
        let first = self.snapshot.as_ref().and_then(|s| {
            s.projects
                .iter()
                .flat_map(|p| p.sessions.iter())
                .chain(s.external.iter())
                .find_map(|x| {
                    x.pending
                        .as_ref()
                        .filter(|p| !p.expired && p.seq != 0)
                        .map(|p| (x.session_id.clone(), p.seq))
                })
        });
        match first {
            Some((sid, seq)) => {
                self.decide_pending(&sid, seq, d);
                true
            }
            None => false,
        }
    }

    #[cfg(feature = "test-hooks")]
    fn run_step(&mut self, step: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (op, arg) = step.split_once(':').unwrap_or((step, ""));
        let idx = |a: &str| a.parse::<usize>().unwrap_or(usize::MAX);
        (self.cfg.log)(format!("script: {step}"));
        match op {
            "activate" => self.activate(idx(arg), cx),
            // Story 52 (solo verificación, AC2): `orphan` filtra un `ModalGuard` sin dueño (simula un diálogo huérfano que retiene el
            // teclado), `gate52` registra guards/epoch del gate y `recover` ejecuta «Recuperar terminal» (lo mismo que Ctrl+Shift+R).
            "orphan" => std::mem::forget(self.gate.block()),
            "gate52" => (self.cfg.log)(format!(
                "gate52: bloqueado={} guards={} epoch={}",
                self.gate.blocked(),
                self.gate.holders(),
                self.gate.epoch()
            )),
            "recover" => self.recover_terminal(None, window, cx),
            // `armprobe`: lo que arma la rueda/soltar el ratón sobre el terminal con foco (consulta diferida de modo copia).
            "armprobe" => {
                if let Some(p) = self.views.get(self.ws.active).and_then(|tp| tp.focused()) {
                    p.view.update(cx, |v, cx| v.test_arm_mode_probe(cx));
                }
            }
            // Story 29: `panel` muestra la pestaña fija «Panel»; `panelkey:<tecla>` entrega una tecla al panel (`down`, `up`,
            // `enter`); `focus_session:<n>` = clic en el proyecto `n` (Command::Focus).
            "panel" => self.show_panel(cx),
            "panelkey" => {
                self.panel_key(arg, cx);
            }
            // Story 30 (solo verificación): `decide:allow|deny` hace lo mismo que el clic en Permitir/Denegar sobre la primera petición
            // vigente del modelo. Con la feature `test-hooks` ausente (producción) este camino no existe.
            "decide" => {
                // Reintenta cada 300 ms hasta 90 s: la petición llega cuando `claude` la pide, no cuando toca el paso del guion.
                let d = if arg == "allow" {
                    agm_core::panel_driver::Decision::Allow
                } else {
                    agm_core::panel_driver::Decision::Deny
                };
                cx.spawn(async move |this, cx| {
                    for _ in 0..300 {
                        if this.update(cx, |v, _| v.test_decide(d)).unwrap_or(true) {
                            break;
                        }
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(300))
                            .await;
                    }
                })
                .detach();
            }
            // Story 45 (solo verificación): `openext:<n|texto>` = clic en la fila externa n-ésima (viva y visible) o la primera cuyo cwd contiene el texto; `dismissext:<n|texto>` = «Descartar».
            "openext" | "dismissext" => {
                // `<n>` = fila n-ésima; otro texto = primera fila cuyo `cwd` lo contiene.
                let ext = self.snapshot.as_ref().and_then(|s| {
                    let mut live = s.external.iter().filter(|x| x.is_live());
                    match arg.parse::<usize>() {
                        Ok(n) => live.nth(n),
                        Err(_) => live.find(|x| x.cwd.contains(arg)),
                    }
                    .map(|x| (x.cwd.clone(), x.session_id.clone()))
                });
                match (op, ext) {
                    ("openext", Some((cwd, _))) => self.open_external(&cwd, window, cx),
                    ("dismissext", Some((_, sid))) => self.dismiss_external(&sid),
                    _ => (self.cfg.log)(format!("script: {step}: sin fila externa")),
                }
            }
            "focus_session" => {
                if let Some(t) = self.ws.tabs.get(idx(arg)).map(|t| t.session.clone()) {
                    self.focus_session(&t, None, cx)
                }
            }
            "move" => {
                let (f, t) = arg.split_once(':').unwrap_or(("", ""));
                self.move_tab(idx(f), idx(t), cx)
            }
            "close" | "kill" => self.close_at(idx(arg), cx),
            // Story 23: `closereq` = flujo del `×`/Ctrl+Shift+W (con confirmación); `detach` = Ctrl+Shift+K;
            // `confirm:<tecla>` entrega una tecla al diálogo (`escape`, `tab`, `space`, `enter`).
            "closereq" => self.request_close(idx(arg), cx),
            "detach" => self.detach_at(idx(arg), cx),
            "confirm" => self.confirm_key(arg, false, cx),
            "open" => self.open_folder(arg, window, cx),
            "openfocus" => self.open_or_focus(arg, window, cx),
            // Paneles: split:h|v[:bash] · closepane[:id] · focus:<id>|left|right|up|down · ratio:<ruta 0/1 o ->:<0..1>
            // · type:<texto con \r> (al panel con foco) · sizes (log de columnas x filas de cada panel)
            "split" => {
                let (ax, kind) = arg.split_once(':').unwrap_or((arg, ""));
                let axis = if ax == "v" {
                    Axis::Vertical
                } else {
                    Axis::Horizontal
                };
                self.split_pane(
                    axis,
                    if kind == "claude" {
                        PaneKind::Claude
                    } else {
                        PaneKind::Bash
                    },
                    window,
                    cx,
                )
            }
            // Story 41: «+» (terminal nuevo equilibrado) y volcado de las etiquetas de la lista al log.
            "plus" => self.add_terminal(window, cx),
            "labels" => {
                if let Some(tp) = self.views.get(self.ws.active) {
                    let l: Vec<String> = crate::term_list::rows(tp)
                        .iter()
                        .map(|r| format!("{}{}", r.label, if r.active { "*" } else { "" }))
                        .collect();
                    (self.cfg.log)(format!("script: etiquetas {}", l.join(" | ")));
                }
            }
            "claude" => self.open_claude_here(window, cx),
            // `closereq[:id]` = «×» de la fila (con la confirmación S42); `closepane` cierra directo (sin confirmar).
            "closepanereq" => {
                let id = arg
                    .parse()
                    .ok()
                    .or_else(|| self.views.get(self.ws.active).map(|tp| tp.layout.focus()));
                if let Some(id) = id {
                    self.request_close_pane(id, cx)
                }
            }
            // Story 44: `menu` alterna «Archivo»; `menustate` vuelca al log filas/selección/inexistentes y el foco del terminal;
            // `pin:<ruta>`/`unpin:<ruta>` fijan o quitan una favorita (sin pasar por el menú).
            "menu" => self.toggle_file_menu(window, cx),
            // Story 67: `help` alterna «Ayuda»; `manual` abre el manual; `manualstate` vuelca el estado al log.
            "help" => self.toggle_help_menu(window, cx),
            "manual" => {
                let prev = self.focus_kind(window, cx);
                self.open_manual(prev, cx)
            }
            "manualstate" => {
                let fh = self
                    .manual
                    .as_ref()
                    .map(|m| m.read(cx).focus_handle().is_focused(window));
                (self.cfg.log)(format!(
                    "script: manual activo={} ayuda={} archivo={} foco_visor={fh:?} gate={}",
                    self.manual_active,
                    self.help_menu.is_some(),
                    self.file_menu.is_some(),
                    self.gate.blocked()
                ));
            }
            "menustate" => {
                let foco = self
                    .views
                    .get(self.ws.active)
                    .and_then(|tp| tp.focused())
                    .map(|p| p.view.read(cx).focus_handle().is_focused(window));
                match &self.file_menu {
                    Some(m) => (self.cfg.log)(format!("script: menu abierto sel={} inexistentes={} filas={:?} terminal_con_foco={foco:?} gate={}", m.sel, m.missing.len(), m.rows, self.gate.blocked())),
                    None => (self.cfg.log)(format!("script: menu cerrado terminal_con_foco={foco:?} gate={}", self.gate.blocked())),
                }
            }
            "pin" | "unpin" => {
                if let Some(f) = &self.cfg.folders {
                    if op == "pin" {
                        f.pin(arg)
                    } else {
                        f.unpin(arg)
                    };
                }
            }
            "closepane" => {
                let id = arg
                    .parse()
                    .ok()
                    .or_else(|| self.views.get(self.ws.active).map(|tp| tp.layout.focus()));
                if let Some(id) = id {
                    self.close_pane(id, cx)
                }
            }
            "focus" => match arg {
                "left" | "right" | "up" | "down" => {
                    let d = match arg {
                        "left" => Dir::Left,
                        "right" => Dir::Right,
                        "up" => Dir::Up,
                        _ => Dir::Down,
                    };
                    self.focus_dir(d, cx);
                }
                _ => {
                    if let Ok(id) = arg.parse() {
                        self.focus_pane(id, cx);
                        self.focus_pending = true;
                        cx.notify();
                    }
                }
            },
            // Story 56: maximizar/restaurar y navegar sin teclado (los atajos reales se prueban con SendInput).
            "max" => self.toggle_maximize(cx),
            "next" | "prev" => self.cycle_terminal(op == "next", cx),
            "ratio" => {
                let (p, r) = arg.split_once(':').unwrap_or(("-", "0.5"));
                let path: Vec<bool> = p
                    .chars()
                    .filter(|c| *c == '0' || *c == '1')
                    .map(|c| c == '1')
                    .collect();
                if let Some(tp) = self.views.get_mut(self.ws.active) {
                    tp.layout
                        .set_ratio(&path, r.parse().unwrap_or(0.5), 1000., 1000.);
                    self.save_soon(cx);
                    cx.notify();
                }
            }
            "type" => {
                if let Some(p) = self.views.get(self.ws.active).and_then(|tp| tp.focused()) {
                    p.view.read(cx).send_text(&arg.replace("\\r", "\r"));
                }
            }
            "sizes" => {
                if let Some(tp) = self.views.get(self.ws.active) {
                    let mut ids = tp.layout.panes();
                    ids.sort();
                    for id in ids {
                        if let Some(p) = tp.panes.get(&id) {
                            let (c, r) = p.view.read(cx).grid_size();
                            (self.cfg.log)(format!(
                                "panel {id}: sesion={} tipo={:?} {c}x{r}{}{}",
                                p.session,
                                p.kind,
                                if tp.layout.focus() == id {
                                    " (foco)"
                                } else {
                                    ""
                                },
                                if tp.zoomed() == Some(id) {
                                    " (maximizado)"
                                } else {
                                    ""
                                }
                            ));
                        }
                    }
                }
            }
            "tree" => self.toggle_tree(cx),
            "palette" => {
                self.open_palette(window, cx);
                if let Some(p) = self.palette.as_ref() {
                    p.view.update(cx, |v, cx| v.set_query(arg, cx));
                }
            }
            // Story 24: `key:<pulsación>` (p. ej. `key:tab`, `key:shift-tab`, `key:enter`) entra por el despacho de teclado de GPUI.
            "key" => {
                if let Ok(k) = Keystroke::parse(Box::leak(arg.to_string().into_boxed_str())) {
                    // Diferido: el despacho vuelve a entrar en esta vista, que ahora está prestada.
                    let log = self.cfg.log.clone();
                    let name = arg.to_string();
                    window.defer(cx, move |window, cx| {
                        let handled = window.dispatch_keystroke(k, cx);
                        log(format!("script: key {name} tratada={handled}"));
                    });
                }
            }
            "termfocus" => {
                let on = self
                    .views
                    .get(self.ws.active)
                    .and_then(|tp| tp.focused())
                    .map(|p| p.view.read(cx).focus_handle().is_focused(window));
                (self.cfg.log)(format!("script: terminal con foco={on:?}"));
            }
            "palettepick" => {
                if let (Some(p), Ok(k)) = (self.palette.as_ref(), Keystroke::parse("enter")) {
                    p.view.update(cx, |v, cx| {
                        v.key(
                            &KeyDownEvent {
                                keystroke: k,
                                is_held: false,
                                prefer_character_input: false,
                            },
                            cx,
                        )
                    });
                }
            }
            // Story 19: `ime:<texto>` entrega texto por el camino de WM_CHAR/IME (pasa por el InputGate);
            // `palettedrop` destruye la paleta sin pasar por Esc/Enter; `gate` anota el estado del gate en el log.
            "ime" => {
                if let Some(p) = self.views.get(self.ws.active).and_then(|tp| tp.focused()) {
                    p.view
                        .update(cx, |t, cx| t.ime_text(&arg.replace("\\r", "\r"), cx));
                }
            }
            "palettedrop" => {
                self.palette = None;
                cx.notify();
            }
            "gate" => {
                let q = self
                    .palette
                    .as_ref()
                    .map(|p| p.view.read(cx).query().to_string());
                (self.cfg.log)(format!(
                    "gate: bloqueado={} paleta={} consulta={:?} receptor={}",
                    self.gate.blocked(),
                    self.palette.is_some(),
                    q.unwrap_or_default(),
                    self.gate.has_sink()
                ))
            }
            "closefile" => self.close_file(cx),
            "noticestate" => (self.cfg.log)(format!("script: aviso={:?}", self.notice)),
            // Story 80: `openat:<in|wsl|win>|<ruta>[|línea[|col]]`, `opendir:<in|wsl|win>|<ruta>` y `openurl:<url>` ejercen
            // `open_target` como lo hará la terminal (sin ratón). `in` = raíz de la pestaña; `wsl`/`win` = fuera del proyecto.
            "openat" | "opendir" | "openurl" | "linktext" => {
                let mut it = arg.split('|');
                if op == "linktext" {
                    // `linktext:<texto>`: detecta el enlace al principio del texto y lo abre por el camino real (detect -> variants
                    // -> target_for -> open_target); sin consulta de existencia (la 81): vale la primera variante.
                    let tab = self.active_root();
                    let distro = self
                        .cfg
                        .panel
                        .as_ref()
                        .map(|p| p.distro.clone())
                        .unwrap_or_default();
                    let base = match &tab {
                        Some(Root::Wsl { path, .. }) => Some(path.clone()),
                        Some(Root::Local { path }) => agm_core::model::to_wsl(path),
                        None => None,
                    };
                    let bases = agm_core::termlink::Bases {
                        home: Some("/home/angel".into()),
                        cwd: base.clone(),
                        root: base,
                        distro: distro.clone(),
                    };
                    let chars: Vec<char> = arg.chars().collect();
                    let t = agm_core::termlink::detect(&chars, 0).and_then(|c| match c.kind {
                        agm_core::termlink::Kind::Url => Some(Target::Url(c.raw)),
                        agm_core::termlink::Kind::Path => {
                            agm_core::termlink::variants(&c, &bases).first().map(|r| {
                                agm_core::termlink::target_for(
                                    r,
                                    arg.trim_end().ends_with('/'),
                                    tab.as_ref(),
                                    &distro,
                                )
                            })
                        }
                    });
                    (self.cfg.log)(format!("script: linktext {arg:?} => {t:?}"));
                    if let Some(t) = t {
                        self.open_target(t, cx);
                    }
                } else if op == "openurl" {
                    self.open_target(Target::Url(arg.to_string()), cx);
                } else {
                    let kind = it.next().unwrap_or("in");
                    let full = it.next().unwrap_or("").to_string();
                    let distro = self
                        .cfg
                        .panel
                        .as_ref()
                        .map(|p| p.distro.clone())
                        .unwrap_or_default();
                    let root = match (kind, self.active_root()) {
                        ("win", _) => Some(Root::Local {
                            path: String::new(),
                        }),
                        ("wsl", _) => Some(Root::Wsl {
                            distro,
                            path: String::new(),
                        }),
                        (_, r) => r,
                    };
                    let (line, col) = (
                        it.next().and_then(|v| v.parse().ok()),
                        it.next().and_then(|v| v.parse().ok()),
                    );
                    match root {
                        Some(root) if op == "openat" => self.open_target(
                            Target::File {
                                root,
                                full,
                                line,
                                col,
                            },
                            cx,
                        ),
                        Some(root) => self.open_target(Target::Dir { root, full }, cx),
                        None => (self.cfg.log)("script: sin raíz".to_string()),
                    }
                }
                let shown = self
                    .ws
                    .tabs
                    .get(self.ws.active)
                    .and_then(|t| self.viewers.get(&t.session))
                    .map(|v| v.read(cx).path().to_string());
                (self.cfg.log)(format!(
                    "script: openlink aviso={:?} visor={shown:?} arbol_visible={}",
                    self.notice, self.tree_visible
                ));
            }
            // Story 34: pasos del editor (ver `CodeView::test_step`) sobre el visor de la pestaña activa.
            "edit" | "eexit" | "eclose" | "etype" | "epreedit" | "ekey" | "ecursor" | "esave"
            | "edlg" | "edlgkey" | "estate" | "elat" | "ewrap" | "iz" | "itext" | "istate" => {
                if let Some(v) = self
                    .ws
                    .tabs
                    .get(self.ws.active)
                    .and_then(|t| self.viewers.get(&t.session))
                    .cloned()
                {
                    if op == "edit" {
                        v.read(cx).focus_handle().focus(window, cx); // como un clic en «Editar»: el visor recibe el teclado
                    }
                    if op == "estate" {
                        let f = v.read(cx).focus_handle().is_focused(window);
                        (self.cfg.log)(format!("editor-foco: visor_enfocado={f}"));
                    }
                    v.update(cx, |v, cx| v.test_step(op, arg, cx));
                }
            }
            // Story 79: selección y lotes del árbol (ver `TreeView::script_sel`).
            "selall" | "selclear" | "selclick" | "selstate" | "seldelete" | "seldrop"
            | "treedlg" => {
                let Some(t) = self
                    .ws
                    .tabs
                    .get(self.ws.active)
                    .and_then(|t| self.trees.get(&t.session))
                    .cloned()
                else {
                    return;
                };
                t.update(cx, |t, cx| t.script_sel(op, arg, window, cx));
            }
            "expand" | "treeopen" => {
                let Some(t) = self
                    .ws
                    .tabs
                    .get(self.ws.active)
                    .and_then(|t| self.trees.get(&t.session))
                    .cloned()
                else {
                    return;
                };
                t.update(cx, |t, cx| {
                    if op == "expand" {
                        t.toggle(arg, cx)
                    } else {
                        t.open(arg, cx)
                    }
                });
            }
            _ => (self.cfg.log)(format!("script: paso desconocido {step}")),
        }
    }

    fn toggle_tree(&mut self, cx: &mut Context<Self>) {
        self.tree_visible = !self.tree_visible;
        self.save_now();
        cx.notify();
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Story 38: Alt+Espacio abre el menú del sistema (el terminal lo enviaba a tmux como ESC+espacio, nunca llegaba a Windows).
        if crate::window_frame::is_system_menu_chord(&ev.keystroke) {
            crate::window_frame::open_system_menu();
            cx.stop_propagation();
            return;
        }
        if self.confirm.is_some() {
            // Diálogo abierto: nada llega al terminal ni a los atajos (el texto WM_CHAR/IME lo descarta el `InputGate`).
            self.confirm_key(ev.keystroke.key.as_str(), ev.keystroke.modifiers.shift, cx);
            cx.stop_propagation();
            return;
        }
        // Story 67: con el desplegable «Ayuda» abierto recibe todas las teclas.
        if self.help_menu.is_some() {
            self.help_menu_key(ev, window, cx);
            cx.stop_propagation();
            return;
        }
        // Story 44: con el desplegable «Archivo» abierto recibe todas las teclas (nada llega al terminal ni a los atajos).
        if self.file_menu.is_some() {
            self.file_menu_key(ev, window, cx);
            cx.stop_propagation();
            return;
        }
        // Story 47: diálogo del árbol abierto (eliminar, reemplazar...): recibe todas las teclas.
        if let Some(t) = self
            .ws
            .tabs
            .get(self.ws.active)
            .and_then(|t| self.trees.get(&t.session))
            .cloned()
        {
            if t.read(cx).has_dialog() {
                t.update(cx, |t, cx| {
                    t.dialog_key(ev.keystroke.key.as_str(), ev.keystroke.modifiers.shift, cx)
                });
                cx.stop_propagation();
                return;
            }
        }
        // Story 34: diálogo del editor abierto (conflicto, salir sin guardar...): recibe todas las teclas.
        if let Some(v) = self
            .ws
            .tabs
            .get(self.ws.active)
            .and_then(|t| self.viewers.get(&t.session))
            .cloned()
        {
            if v.read(cx).has_dialog() {
                v.update(cx, |v, cx| {
                    v.dialog_key(ev.keystroke.key.as_str(), ev.keystroke.modifiers.shift, cx)
                });
                cx.stop_propagation();
                return;
            }
        }
        if let Some(p) = &self.palette {
            // Con la paleta abierta nada llega al terminal ni a los atajos: la paleta consume todo salvo las teclas de
            // TEXTO, cuyo texto llega por WM_CHAR/IME (y el terminal lo desvía a la paleta, ver `input_gate`).
            let v = p.view.clone();
            if v.update(cx, |v, cx| v.key(ev, cx)) {
                cx.stop_propagation();
            }
            return;
        }
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        // Story 44 (S81): Alt+F abre «Archivo» SOLO con el foco fuera del terminal; en el terminal sigue a readline
        // (`forward-word`) y no se consume.
        if ks.key == "f"
            && m.alt
            && !m.control
            && !m.shift
            && !m.platform
            && !self.terminal_focused(window, cx)
        {
            self.toggle_file_menu(window, cx);
            cx.stop_propagation();
            return;
        }
        // Story 67 (S127): Alt+H abre «Ayuda» SOLO con el foco fuera del terminal (en el terminal sigue a readline) y F1 desde
        // cualquier foco (el terminal no lo usa; capturarlo aquí evita que llegue como ESC O P al TUI).
        if (ks.key == "h"
            && m.alt
            && !m.control
            && !m.shift
            && !m.platform
            && !self.terminal_focused(window, cx))
            || (ks.key == "f1" && !m.control && !m.alt && !m.shift && !m.platform)
        {
            self.toggle_help_menu(window, cx);
            cx.stop_propagation();
            return;
        }
        // Story 64 (S122): Ctrl+Alt+U abre/cierra «Uso de IA y trabajo» desde cualquier foco (libre: no hay otro atajo con esa
        // combinación; en el terminal no se reenvía). Con la vista abierta: Esc limpia el filtro de agente y, sin filtro, vuelve;
        // ←/→ cambian de tab; solo se admiten abrir carpeta y cambiar de pestaña (como en el Panel).
        // QA 64: si la combinación produce un carácter (AltGr+U en US-Internacional = «ú») es texto y no se intercepta.
        if ks.key == "u"
            && m.control
            && m.alt
            && !m.shift
            && !m.platform
            && ks.key_char.as_deref().is_none_or(str::is_empty)
        {
            self.toggle_usage(window, cx);
            cx.stop_propagation();
            return;
        }
        if self.usage_active {
            if !m.control && !m.alt && !m.platform {
                match ks.key.as_str() {
                    "escape" => {
                        let cleared = self
                            .usage
                            .clone()
                            .is_some_and(|u| u.update(cx, |u, cx| u.escape(cx)));
                        if !cleared {
                            self.close_usage(cx);
                        }
                        cx.stop_propagation();
                        return;
                    }
                    k @ ("left" | "right") if !m.shift => {
                        if let Some(u) = self.usage.clone() {
                            u.update(cx, |u, cx| u.step_tab(if k == "left" { -1 } else { 1 }, cx));
                        }
                        cx.stop_propagation();
                        return;
                    }
                    _ => {}
                }
            }
            let nav = matches!(
                (ks.key.as_str(), m.shift),
                ("t", true) | ("o", true) | ("pageup", false) | ("pagedown", false) | ("tab", _)
            );
            if !(m.control && !m.alt && !m.platform && nav) {
                return;
            }
        }
        // Story 67: con el manual abierto las teclas llegan a su visor (flechas, RePág/AvPág, Alt+Z, Esc); solo se admiten abrir
        // carpeta, el menú «Archivo» y cambiar de pestaña, como en la vista de uso.
        if self.manual_active {
            let nav = matches!(
                (ks.key.as_str(), m.shift),
                ("t", true) | ("o", true) | ("pageup", false) | ("pagedown", false) | ("tab", _)
            );
            if !(m.control && !m.alt && !m.platform && nav) {
                return;
            }
        }
        // Pestaña «Panel» activa: Arriba/Abajo/Intro navegan por las sesiones; con Ctrl solo se admiten abrir carpeta y cambiar
        // de pestaña (los atajos de panel/árbol/cierre actúan sobre un proyecto que no se está viendo).
        if self.panel_active {
            if !m.control && !m.alt && !m.platform && self.panel_key(ks.key.as_str(), cx) {
                cx.stop_propagation();
                return;
            }
            let nav = matches!(
                (ks.key.as_str(), m.shift),
                ("t", true) | ("o", true) | ("pageup", false) | ("pagedown", false) | ("tab", _)
            );
            if !(m.control && !m.alt && !m.platform && nav) {
                return;
            }
        }
        // Alt+Shift+flechas: foco entre paneles (sin Ctrl: AltGr llega como Ctrl+Alt y no debe interceptarse).
        if m.alt && m.shift && !m.control && !m.platform {
            let d = match ks.key.as_str() {
                "left" => Some(Dir::Left),
                "right" => Some(Dir::Right),
                "up" => Some(Dir::Up),
                "down" => Some(Dir::Down),
                _ => None,
            };
            // con un solo panel no hay a dónde mover el foco: la combinación sigue a la PTY
            let multi = self
                .views
                .get(self.ws.active)
                .is_some_and(|tp| tp.layout.len() > 1);
            if let (Some(d), true) = (d, multi) {
                self.focus_dir(d, cx);
                cx.stop_propagation();
            }
            return;
        }
        // Story 57 (S90): Ctrl+Alt+←/→ mueve el divisor con el foco FUERA del terminal (en el terminal sigue a la PTY).
        if m.control && m.alt && !m.platform && !self.special() {
            let dir = match ks.key.as_str() {
                "left" => -1,
                "right" => 1,
                _ => 0,
            };
            if dir != 0 && self.divider_key(dir, m.shift, window, cx) {
                cx.stop_propagation();
                return;
            }
        }
        if !m.control || m.alt || m.platform {
            return;
        }
        let n = self.ws.tabs.len();
        let a = self.ws.active;
        let handled = match (ks.key.as_str(), m.shift) {
            ("t", true) => {
                self.pick_folder(false, window, cx);
                true
            }
            // Story 44 (S81): menú «Archivo» desde cualquier foco (el terminal no usa Ctrl+Shift+O).
            ("o", true) => {
                self.toggle_file_menu(window, cx);
                true
            }
            ("f", true) => {
                self.toggle_tree(cx);
                true
            }
            // Ctrl+Shift+P (S38): buscar archivo por nombre, desde cualquier foco. Ctrl+P a secas solo abre la paleta si el
            // foco está FUERA del terminal (árbol/visor); con el foco en el terminal sigue a readline/claude (historial).
            // Sin modelo de árbol (arranque con `tree_hidden` y aún no mostrado) no hay índice de archivos: la tecla
            // NO se consume y sigue al terminal; tras mostrar el árbol una vez, la paleta funciona.
            ("p", shift)
                if n > 0
                    && self.cfg.tree.is_some()
                    && self
                        .ws
                        .tabs
                        .get(a)
                        .is_some_and(|t| self.trees.contains_key(&t.session))
                    && (shift || !self.terminal_focused(window, cx)) =>
            {
                self.open_palette(window, cx);
                true
            }
            ("w", true) => {
                self.close_active(cx);
                true
            }
            ("d", true) | ("e", true) | ("b", true) | ("n", true) if n > 0 => {
                let axis = if matches!(ks.key.as_str(), "d" | "b") {
                    Axis::Horizontal
                } else {
                    Axis::Vertical
                };
                // S82: toda terminal nueva es un shell (también d/e); `claude` solo con «Abrir Claude aquí» (Ctrl+Shift+L).
                self.split_pane(axis, PaneKind::Bash, window, cx);
                true
            }
            ("l", true) if n > 0 => {
                self.open_claude_here(window, cx);
                true
            }
            // Story 56 (FR-36): maximizar/restaurar el panel activo y navegar entre terminales. Libres: el terminal no usa
            // Ctrl+Shift+M ni Ctrl+Shift+RePág/AvPág (Shift+RePág sin Ctrl es el historial local). Con un solo panel no se
            // consumen y siguen a la PTY.
            ("m", true) if n > 0 && self.views.get(a).is_some_and(|tp| tp.layout.len() > 1) => {
                self.toggle_maximize(cx);
                true
            }
            ("pageup", true) | ("pagedown", true)
                if n > 0 && self.views.get(a).is_some_and(|tp| tp.layout.len() > 1) =>
            {
                self.cycle_terminal(ks.key == "pagedown", cx);
                true
            }
            // Story 52 (FR-37): «Recuperar terminal» desde cualquier foco (libre: el terminal no usa Ctrl+Shift+R).
            ("r", true) => {
                self.recover_terminal(None, window, cx);
                true
            }
            ("x", true) if n > 0 => {
                if let Some(tp) = self.views.get(a) {
                    let id = tp.layout.focus();
                    // varios terminales: con la confirmación S42 (como «×»); el único se queda con su aviso
                    if tp.layout.len() > 1 {
                        self.request_close_pane(id, cx)
                    } else {
                        self.close_pane(id, cx)
                    }
                }
                true
            }
            ("k", true) if n > 0 => {
                let session = self.ws.tabs[a].session.clone();
                if !self.guard_viewer(&session, Next::DetachTab(session.clone()), cx) {
                    self.detach_at(a, cx);
                }
                true
            }
            ("left", true) if n > 1 => {
                self.move_tab(a, if a == 0 { n - 1 } else { a - 1 }, cx);
                true
            }
            ("right", true) if n > 1 => {
                self.move_tab(a, (a + 1) % n, cx);
                true
            }
            ("pageup", false) | ("tab", true) if n >= 1 => {
                self.cycle_tab(true, cx);
                true
            }
            ("pagedown", false) | ("tab", false) if n >= 1 => {
                self.cycle_tab(false, cx);
                true
            }
            _ => false,
        };
        if handled {
            cx.stop_propagation();
        }
    }
}

impl Render for WorkspaceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.focus_pending {
            self.focus_pending = false;
            let sess = self.ws.tabs.get(self.ws.active).map(|t| t.session.clone());
            let want = std::mem::replace(&mut self.restore, Restore::Terminal);
            let mut done = false;
            if let Some(s) = &sess {
                match want {
                    Restore::Tree => {
                        if let Some(v) = self.trees.get(s) {
                            v.read(cx).focus_handle().focus(window, cx);
                            done = true;
                        }
                    }
                    Restore::Viewer => {
                        if let Some(v) = self.viewers.get(s) {
                            let fh = v.read(cx).focus_handle();
                            fh.focus(window, cx);
                            done = true;
                        }
                    }
                    Restore::Terminal => {}
                }
            }
            match self
                .views
                .get(self.ws.active)
                .filter(|_| !done && !self.special())
            {
                Some(tp) => {
                    if let Some(p) = tp.focused() {
                        p.view.read(cx).focus_handle().focus(window, cx)
                    }
                }
                None => self.focus.focus(window, cx),
            }
        }
        // Story 67: con el manual abierto el foco de teclado va a su visor (flechas, RePág/AvPág, Alt+Z, Esc).
        if self.manual_active {
            if let Some(m) = self.manual.clone() {
                let fh = m.read(cx).focus_handle();
                if !fh.is_focused(window) {
                    fh.focus(window, cx);
                }
            }
        }
        #[cfg(feature = "test-hooks")]
        if self.live {
            if let Some(sc) = self.script.take() {
                self.run_script(&sc, window, cx);
            }
        }
        self.ensure_tree(cx);
        let active = self.ws.active;
        // QA 47 D1: los modales del árbol de una pestaña que no se ve (otra pestaña activa, Panel, árbol oculto) se cancelan.
        {
            let shown = (self.tree_visible && !self.special())
                .then(|| self.ws.tabs.get(active).map(|t| t.session.as_str()))
                .flatten();
            let open: Vec<String> = self
                .trees
                .iter()
                .filter(|(_, v)| v.read(cx).overlay_open())
                .map(|(k, _)| k.clone())
                .collect();
            let stale = stale_modal_sessions(shown, &open);
            if !stale.is_empty() {
                let views: Vec<Entity<TreeView>> = stale
                    .iter()
                    .filter_map(|k| self.trees.get(k).cloned())
                    .collect();
                cx.defer(move |cx| {
                    for v in views {
                        v.update(cx, |t, cx| t.dismiss_modals(cx));
                    }
                });
            }
        }
        // Story 52 (§10.1 3a): el diálogo del visor de una pestaña que no es la activa no se pinta ni recibe teclas, pero su
        // `ModalGuard` cierra el gate de toda la ventana: se cancela (equivale a «Cancelar»; el texto editado se conserva).
        {
            let shown = self.ws.tabs.get(active).map(|t| t.session.as_str());
            let open: Vec<String> = self
                .viewers
                .iter()
                .filter(|(_, v)| v.read(cx).has_dialog())
                .map(|(k, _)| k.clone())
                .collect();
            let stale = stale_modal_sessions(shown, &open);
            if !stale.is_empty() {
                let views: Vec<Entity<CodeView>> = stale
                    .iter()
                    .filter_map(|k| self.viewers.get(k).cloned())
                    .collect();
                cx.defer(move |cx| {
                    for v in views {
                        v.update(cx, |v, cx| {
                            v.dismiss_dialog(cx);
                        });
                    }
                });
            }
        }
        if self.shown_active != Some(active) && !self.ws.tabs.is_empty() {
            self.shown_active = Some(active);
            self.scroll_retry = 4;
        }
        // En las primeras pasadas la barra aún no tiene medidas (al restaurar muchas pestañas el desplazamiento
        // se perdía): se reclama la pestaña activa unos fotogramas seguidos.
        if self.scroll_retry > 0 && !self.ws.tabs.is_empty() {
            self.scroll_retry -= 1;
            self.bar_scroll.scroll_to_item(active);
            cx.notify();
        }
        let t = cx.theme();
        let (c, px_) = (th::color, px);
        // Las pestañas se desplazan dentro de su propio contenedor; el `+` y el aviso quedan siempre visibles.
        let mut tabs_bar = div()
            .id("barra")
            .overflow_x_scroll()
            .track_scroll(&self.bar_scroll)
            .flex()
            .flex_row()
            .items_end()
            .flex_1()
            .min_w_0()
            .h_full()
            .gap(px_(t.space.s1));
        let attn = self.snapshot.as_ref().map_or(0, panel_view::attention);
        let panel_on = self.panel_active && !self.overlay_view();
        let usage_on = self.usage_active && !self.manual_active;
        let manual_on = self.manual_active;
        let panel_tab = {
            let mut el = div()
                .id("tab-panel")
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap(px_(t.space.s2))
                .h(px_(t.heights.tab))
                .px(px_(t.space.s3))
                .rounded_t(px_(t.radii.sm))
                .cursor_pointer()
                .text_color(c(if panel_on {
                    t.fg.primary
                } else {
                    t.fg.secondary
                }))
                .font_weight(th::weight(if panel_on {
                    t.text.md.weight
                } else {
                    t.text.base.weight
                }));
            el = if panel_on {
                el.bg(c(t.bg.raised))
                    .border_b(px_(t.borders.marker))
                    .border_color(c(t.accent.base))
            } else {
                el.hover(|s| s.bg(c(t.bg.raised)).text_color(c(t.fg.primary)))
            };
            el.on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| this.show_panel(cx)))
                .child("Panel")
                .when(attn > 0, |d| {
                    d.child(
                        th::text(div(), t.text.xs)
                            .px(px_(t.space.s2))
                            .rounded(px_(t.radii.sm))
                            .bg(c(t.status.waiting.tint))
                            .text_color(c(t.status.waiting.fg))
                            .child(attn.to_string()),
                    )
                })
        };
        // Story 64: mientras la vista de uso está abierta aparece su pestaña junto a «Panel» (×/Esc la cierran).
        let usage_tab = usage_on.then(|| {
            th::text(div(), t.text.base)
                .id("tab-uso")
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap(px_(t.space.s2))
                .h(px_(t.heights.tab))
                .pl(px_(t.space.s3))
                .pr(px_(t.space.s2))
                .rounded_t(px_(t.radii.sm))
                .bg(c(t.bg.raised))
                .border_b(px_(t.borders.marker))
                .border_color(c(t.accent.base))
                .text_color(c(t.fg.primary))
                .font_weight(th::weight(t.text.md.weight))
                .child("Uso de IA")
                .child(
                    th::control_icon("uso-cerrar", t)
                        .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| this.close_usage(cx)))
                        .child("×"),
                )
        });
        // Story 67: mientras el manual está abierto aparece su pestaña junto a «Panel» (×/Esc la cierran).
        let manual_tab =
            manual_on.then(|| {
                th::text(div(), t.text.base)
                    .id("tab-manual")
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px_(t.space.s2))
                    .h(px_(t.heights.tab))
                    .pl(px_(t.space.s3))
                    .pr(px_(t.space.s2))
                    .rounded_t(px_(t.radii.sm))
                    .bg(c(t.bg.raised))
                    .border_b(px_(t.borders.marker))
                    .border_color(c(t.accent.base))
                    .text_color(c(t.fg.primary))
                    .font_weight(th::weight(t.text.md.weight))
                    .child(manual_view::TITLE)
                    .child(
                        th::control_icon("manual-cerrar", t)
                            .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                                this.close_manual(true, cx)
                            }))
                            .child("×"),
                    )
            });
        tabs_bar = tabs_bar
            .child(panel_tab)
            .children(usage_tab)
            .children(manual_tab)
            .child(
                div()
                    .flex_none()
                    .w(px_(t.borders.hairline))
                    .h(px_(t.space.s4))
                    .mx(px_(t.space.s2))
                    .mb(px_(t.space.s2))
                    .bg(c(t.border.default)),
            );
        for (i, tab) in self.ws.tabs.iter().enumerate() {
            let label = title(tab);
            let on = i == active && !panel_on && !usage_on && !manual_on;
            let pstate = self
                .snapshot
                .as_ref()
                .and_then(|sn| sn.projects.iter().find(|p| p.id == tab.session))
                .and_then(|p| p.state);
            let mut tip = format!("{}  ·  {}", tab.origin_or_cwd(), tab.session);
            if let Some(st) = pstate {
                tip.push_str(&format!("  ·  {}", st.label()));
            }
            if let Some(a) = self
                .trees
                .get(&tab.session)
                .and_then(|t| t.read(cx).agf().cloned())
            {
                tip.push_str(&format!("  ·  {}", a.label()));
            }
            let group: SharedString = format!("tab-{i}").into();
            let mut el = div()
                .id(("tab", i))
                .group(group.clone())
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap(px_(t.space.s2))
                .h(px_(t.heights.tab))
                .min_w(px_(t.widths.tab_min))
                .max_w(px_(t.widths.tab_max))
                .pl(px_(t.space.s3))
                .pr(px_(t.space.s2))
                .rounded_t(px_(t.radii.sm))
                .cursor_pointer()
                .text_color(c(if on { t.fg.primary } else { t.fg.secondary }))
                .font_weight(th::weight(if on {
                    t.text.md.weight
                } else {
                    t.text.base.weight
                }));
            el = if on {
                el.bg(c(t.bg.raised))
                    .border_b(px_(t.borders.marker))
                    .border_color(c(t.accent.base))
            } else {
                el.hover(|s| s.bg(c(t.bg.raised)).text_color(c(t.fg.primary)))
            };
            tabs_bar = tabs_bar.child(
                el.tooltip(move |_w, cx| cx.new(|_| DragGhost(tip.clone())).into())
                    .on_click(
                        cx.listener(move |this, _e: &ClickEvent, _w, cx| this.activate(i, cx)),
                    )
                    .on_drag(DragTab(i, label.clone()), |d, _pos, _w, cx| {
                        cx.new(|_| DragGhost(d.1.clone()))
                    })
                    .drag_over::<DragTab>(move |s, _, _, _| s.bg(c(t.bg.overlay)))
                    .on_drop(
                        cx.listener(move |this, d: &DragTab, _w, cx| this.move_tab(d.0, i, cx)),
                    )
                    .when_some(pstate, |d, st| {
                        d.child(
                            th::text(div(), t.text.sm)
                                .flex_none()
                                .text_color(c(panel_view::state_colors(t, st).0))
                                .child(st.glyph()),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(label),
                    )
                    .child({
                        // «×»: visible en la activa y al pasar por la pestaña; `muted` -> `primary` al pasar por encima.
                        let x = th::control_icon(("close", i), t)
                            .on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| {
                                cx.stop_propagation();
                                this.request_close(i, cx)
                            }))
                            .child("×");
                        if on {
                            x
                        } else {
                            x.invisible().group_hover(group, |s| s.visible())
                        }
                    }),
            );
        }
        let mut bar = th::text(div(), t.text.base)
            .flex()
            .flex_row()
            .items_end()
            .h(px_(t.heights.tab_bar))
            .w_full()
            .flex_none()
            .px(px_(t.space.s2))
            .bg(c(t.bg.base))
            .border_b(px_(t.borders.hairline))
            .border_color(c(t.border.subtle))
            .child(tabs_bar)
            .child(
                th::control_button("nueva", t)
                    .size(px_(t.heights.tab))
                    .on_click(
                        cx.listener(|this, _e: &ClickEvent, w, cx| this.pick_folder(false, w, cx)),
                    )
                    .child("+"),
            );
        if let Some(n) = &self.notice {
            bar = bar.child(
                th::text(div(), t.text.sm)
                    .flex_none()
                    .h(px_(t.heights.tab))
                    .flex()
                    .items_center()
                    .ml(px_(t.space.s3))
                    .text_color(c(t.status.warn.fg))
                    .child(n.clone()),
            );
        }
        let panel_body = (self.panel_active && !self.overlay_view()).then(|| {
            let data = self.panel_data(cx);
            let go = cx.listener(|this, t: &(String, Option<String>), _w, cx| {
                this.focus_session(&t.0, t.1.as_deref(), cx)
            });
            let go: panel_view::Go = std::rc::Rc::new(move |p, s, w, app| {
                go(&(p.to_string(), s.map(str::to_string)), w, app)
            });
            let dec = cx.listener(
                |this, t: &(String, u64, agm_core::panel_driver::Decision), _w, _cx| {
                    this.decide_pending(&t.0, t.1, t.2)
                },
            );
            let decide: panel_view::Decide = std::rc::Rc::new(move |sid, seq, d, w, app| {
                dec(&(sid.to_string(), seq, d), w, app)
            });
            let open = cx.listener(|this, cwd: &String, w, cx| this.open_external(cwd, w, cx));
            let open: panel_view::ExtAct =
                std::rc::Rc::new(move |cwd, w, app| open(&cwd.to_string(), w, app));
            let dis = cx.listener(|this, sid: &String, _w, _cx| this.dismiss_external(sid));
            let dismiss: panel_view::ExtAct =
                std::rc::Rc::new(move |sid, w, app| dis(&sid.to_string(), w, app));
            let again = cx.listener(|this, _: &(), _w, _cx| {
                if let Some(d) = &this.panel_driver {
                    d.recheck_hooks();
                    d.refresh();
                }
                this.refresh_project_info();
            });
            let again: crate::empty_state::Action =
                std::rc::Rc::new(move |w, app| again(&(), w, app));
            panel_view::render(&data, go, decide, open, dismiss, again, window, cx)
        });
        // Story 64: la vista de uso ocupa el área principal con prioridad sobre el Panel y los proyectos.
        let usage_body = self
            .usage
            .clone()
            .filter(|_| self.usage_active && !self.manual_active);
        // Story 67: el manual tiene prioridad sobre todo lo demás.
        let manual_body = self.manual.clone().filter(|_| self.manual_active);
        if let Some(m) = &manual_body {
            // el ajuste de línea necesita el ancho exacto (todo el área principal) antes de pintar
            let vw = f32::from(window.viewport_size().width);
            m.update(cx, |m, _| m.set_avail_w(vw));
        }
        let body = match self
            .views
            .get(active)
            .filter(|_| panel_body.is_none() && usage_body.is_none() && manual_body.is_none())
        {
            Some(tp) => {
                let viewer = self
                    .ws
                    .tabs
                    .get(active)
                    .and_then(|t| self.viewers.get(&t.session))
                    .cloned();
                let tree = if self.tree_visible {
                    self.ws
                        .tabs
                        .get(active)
                        .and_then(|t| self.trees.get(&t.session))
                        .cloned()
                } else {
                    None
                };
                let pstate = self.pane_state(active);
                let agg = self.tab_state(active);
                let panes_el = panes::render_panes(tp, self.sep_drag.as_deref(), pstate, agg, cx);
                self.render_body_row(tree, viewer, panes_el, window, cx)
            }
            None if manual_body.is_some() => div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .child(manual_body.unwrap()),
            None if usage_body.is_some() => {
                div().flex_1().min_h_0().w_full().child(usage_body.unwrap())
            }
            None if panel_body.is_some() => {
                div().flex_1().min_h_0().w_full().child(panel_body.unwrap())
            }
            None => {
                // Story 24: sin proyectos -> estado vacío con la acción «Abrir carpeta…».
                let open = cx.listener(|this, _: &(), w, cx| this.pick_folder(true, w, cx));
                let action: crate::empty_state::Action =
                    std::rc::Rc::new(move |w, app| open(&(), w, app));
                div().flex_1().w_full().child(crate::empty_state::render(
                    &crate::empty_state::Empty::NoProjects,
                    "sin-proyectos",
                    Some(action),
                    window,
                    cx,
                ))
            }
        };
        // Barra de estado (UX §5, maqueta `Workspace`): ruta del proyecto (mono), rama y recuentos de git, fase/feature de
        // `agf` y, a la derecha, el nº de sesiones; ninguna sin pestañas.
        let summary = self
            .snapshot
            .as_ref()
            .map(panel_view::summary_counts)
            .filter(|v| !v.is_empty());
        let summary_el = |t: &'static agm_theme::Theme, v: Vec<(SessionState, usize)>| {
            let n = v.len();
            div()
                .flex_none()
                .ml(px_(t.space.s4))
                .flex()
                .flex_row()
                .gap(px_(t.space.s2))
                .children(v.into_iter().enumerate().map(|(i, (st, k))| {
                    div()
                        .flex()
                        .flex_row()
                        .gap(px_(t.space.s2))
                        .child(
                            div()
                                .text_color(c(panel_view::state_colors(t, st).0))
                                .child(format!("{} {}", st.glyph(), st.count_label(k))),
                        )
                        .when(i + 1 < n, |d| {
                            d.child(div().text_color(c(t.fg.muted)).child("·"))
                        })
                }))
        };
        let status = self
            .ws
            .tabs
            .get(active)
            .filter(|_| !self.special())
            .map(|tab| {
                let n = self
                    .views
                    .get(active)
                    .map(|tp| tp.layout.len())
                    .unwrap_or(1);
                let tree = self.trees.get(&tab.session).map(|t| t.read(cx));
                let mono = crate::fonts::terminal_family();
                let git = tree.and_then(|tv| tv.git().map(|g| (g.clone(), tv.git_counts())));
                let agf = tree.and_then(|tv| tv.agf().cloned());
                let git_el = git.map(|(g, cn)| match g {
                    GitState::Repo(i) => {
                        let mut det: Vec<String> = Vec::new();
                        for (l, v) in [
                            ("M", cn.modified),
                            ("A", cn.added),
                            ("?", cn.untracked),
                            ("!", cn.conflicted),
                        ] {
                            if v > 0 {
                                det.push(format!("{l} {v}"));
                            }
                        }
                        if i.ahead > 0 {
                            det.push(format!("↑{}", i.ahead));
                        }
                        if i.behind > 0 {
                            det.push(format!("↓{}", i.behind));
                        }
                        let det = if det.is_empty() {
                            "sin cambios".to_string()
                        } else {
                            det.join(" · ")
                        };
                        div()
                            .id("barra-git")
                            .flex_none()
                            .flex()
                            .flex_row()
                            .gap(px_(t.space.s2))
                            .child(
                                div()
                                    .font_family(mono)
                                    .text_color(c(t.fg.secondary))
                                    .child(i.branch.clone()),
                            )
                            .child(div().text_color(c(t.fg.muted)).child(det))
                    }
                    _ => div()
                        .id("barra-git")
                        .flex_none()
                        .text_color(c(t.fg.muted))
                        .child("git n/d"),
                });
                let agf_el = agf.map(|a| {
                    div()
                        .id("barra-agf")
                        .flex()
                        .flex_row()
                        .min_w_0()
                        .gap(px_(t.space.s2))
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_color(c(t.fg.secondary))
                                .child(a.label()),
                        )
                        .when_some(a.progress(), |d, p| {
                            d.child(div().flex_none().text_color(c(t.fg.muted)).child(p))
                        })
                });
                th::text(div(), t.text.xs)
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .h(px_(t.heights.status_bar))
                    .w_full()
                    .px(px_(t.space.s3))
                    .bg(c(t.bg.base))
                    .border_t(px_(t.borders.hairline))
                    .border_color(c(t.border.subtle))
                    .text_color(c(t.fg.secondary))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px_(t.space.s4))
                            .min_w_0()
                            .overflow_hidden()
                            .child(
                                div()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .font_family(mono)
                                    .child(tab.origin_or_cwd().to_string()),
                            )
                            .when_some(git_el, |d, e| d.child(e))
                            .when_some(agf_el, |d, e| d.child(e)),
                    )
                    .child(match summary.clone() {
                        Some(v) => summary_el(t, v).into_any_element(),
                        None => div()
                            .flex_none()
                            .ml(px_(t.space.s4))
                            .child(if n == 1 {
                                "1 sesión".to_string()
                            } else {
                                format!("{n} sesiones")
                            })
                            .into_any_element(),
                    })
            });
        // Con «Panel» activo la barra de estado solo lleva el resumen de sesiones.
        let status = status.or_else(|| {
            self.panel_active.then(|| {
                th::text(div(), t.text.xs)
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_end()
                    .h(px_(t.heights.status_bar))
                    .w_full()
                    .px(px_(t.space.s3))
                    .bg(c(t.bg.base))
                    .border_t(px_(t.borders.hairline))
                    .border_color(c(t.border.subtle))
                    .text_color(c(t.fg.secondary))
                    .child(match summary.clone() {
                        Some(v) => summary_el(t, v).into_any_element(),
                        None => div().child("Sin sesiones de Claude").into_any_element(),
                    })
            })
        });
        // Story 38 (S54): título del sistema = «AGCIA — {proyecto}» y barra propia (nombre = proyecto de la pestaña activa).
        let project = self
            .ws
            .tabs
            .get(active)
            .filter(|_| !self.special())
            .map(title);
        crate::window_frame::sync_title(window, project.as_deref());
        // Story 44: botón «Archivo» y su desplegable (anclado bajo el botón; con barra nativa, en la esquina de la ventana).
        let menu_el = self
            .file_menu
            .as_ref()
            .map(|m| self.render_file_menu(m, cx));
        let help_el = self.help_menu.is_some().then(|| self.render_help_menu(cx));
        let (menu_in_bar, menu_floating) = if crate::window_frame::custom() {
            (menu_el, None)
        } else {
            (None, menu_el)
        };
        let (help_in_bar, help_floating) = if crate::window_frame::custom() {
            (help_el, None)
        } else {
            (None, help_el)
        };
        let titlebar = crate::window_frame::custom().then(|| {
            let me = cx.weak_entity();
            let me2 = me.clone();
            let file = crate::window_frame::BarMenu {
                id: "titlebar-archivo",
                label: file_menu::FILE_LABEL,
                open: self.file_menu.is_some(),
                on_toggle: Box::new(move |w, cx| {
                    let _ = me.update(cx, |this, cx| this.toggle_file_menu(w, cx));
                }),
                menu: menu_in_bar,
            };
            let help = crate::window_frame::BarMenu {
                id: "titlebar-ayuda",
                label: file_menu::HELP_LABEL,
                open: self.help_menu.is_some(),
                on_toggle: Box::new(move |w, cx| {
                    let _ = me2.update(cx, |this, cx| this.toggle_help_menu(w, cx));
                }),
                menu: help_in_bar,
            };
            crate::window_frame::titlebar(project.as_deref(), file, help, window, cx)
        });
        let dialog = self.confirm.as_ref().map(|d| self.render_confirm(d, cx));
        let editor_dialog = self
            .ws
            .tabs
            .get(active)
            .and_then(|t| self.viewers.get(&t.session))
            .and_then(|v| v.read(cx).dialog_view());
        let tree_dialog = self
            .ws
            .tabs
            .get(active)
            .and_then(|t| self.trees.get(&t.session))
            .and_then(|v| v.read(cx).dialog_view());
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .font_family(crate::fonts::ui_family())
            .text_color(c(t.fg.primary))
            .bg(c(t.bg.base))
            .track_focus(&self.focus)
            .on_any_mouse_down(cx.listener(|this, _e: &MouseDownEvent, _w, cx| {
                this.dismiss_palette(cx);
                this.close_help_menu(false, cx);
                this.close_file_menu(false, cx); // clic fuera: el clic decide el foco (los del propio menú no llegan aquí)
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _e: &MouseUpEvent, _w, cx| this.end_drag(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _e: &MouseUpEvent, _w, cx| this.end_drag(cx)),
            )
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, w, cx| this.on_key(ev, w, cx)))
            .when_some(titlebar, |d, tb| d.child(tb))
            .child(bar)
            .child(body)
            .when_some(status, |d, s| d.child(s))
            .when_some(self.palette.as_ref().map(|p| p.view.clone()), |d, v| {
                d.child(v)
            })
            .when_some(menu_floating, |d, m| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .child(deferred(m).with_priority(1)),
                )
            })
            .when_some(help_floating, |d, m| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .child(deferred(m).with_priority(1)),
                )
            })
            .when_some(dialog, |d, v| d.child(v))
            .when_some(editor_dialog, |d, v| d.child(v))
            .when_some(tree_dialog, |d, v| d.child(v))
    }
}

impl WorkspaceView {
    /// Story 24: recrea el panel `id` de la pestaña activa (su sesión terminó o no se pudo abrir); la sesión tmux se
    /// reengancha o se crea con el mismo nombre.
    pub(crate) fn restart_pane(
        &mut self,
        id: agm_core::layout::PaneId,
        resume: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let a = self.ws.active;
        let Some(tab) = self.ws.tabs.get(a).cloned() else {
            return;
        };
        let Some(p) = self.views.get(a).and_then(|tp| tp.panes.get(&id)) else {
            return;
        };
        let pane_tab = Tab {
            session: p.session.clone(),
            cmd: panes::cmd_for(p.kind, &self.cfg.cmd),
            layout: None,
            file: None,
            ..tab
        };
        (self.cfg.log)(format!(
            "panel {id}: reiniciar sesion={} continuar={resume}",
            pane_tab.session
        ));
        // S47: el panel murió pero tmux lo conserva con su salida: `respawn-pane -k` relanza el proceso en el mismo panel
        // (la vista y su rejilla siguen; la banda se oculta). El hilo de fondo evita bloquear la UI con `wsl.exe`.
        if p.view.read(cx).dead_in_tmux() {
            let view = p.view.clone();
            let nonce = agm_core::empty::new_nonce();
            let n2 = nonce.clone();
            view.update(cx, |v, cx| v.begin_respawn(n2, cx));
            let (f, session, cmd) = (
                self.cfg.respawn.clone(),
                pane_tab.session.clone(),
                pane_tab.cmd.clone(),
            );
            cx.background_executor()
                .spawn(async move { f(&session, &cmd, resume, &nonce) })
                .detach();
            self.restore = Restore::Terminal;
            self.focus_pending = true;
            cx.notify();
            return;
        }
        // «Continuar»: la sesión se recrea con `claude --continue` (como tras reiniciar WSL, story 11); «Nueva»: `claude` limpio.
        if resume {
            (self.cfg.mark_restored)(std::slice::from_ref(&pane_tab.session));
        }
        let view = Self::new_term(
            (self.cfg.make_term)(&pane_tab),
            self.gate.clone(),
            window,
            cx,
        );
        if let Some(p) = self.views[a].panes.get_mut(&id) {
            p.view = view;
            p.started = false;
        }
        self.ensure_started(cx);
        // QA 24 D4: el terminal nuevo recibe el foco.
        self.restore = Restore::Terminal;
        self.focus_pending = true;
        cx.notify();
    }

    /// Diálogo de confirmación (UX §5, maqueta `Componentes`): nivel 2, 400 px, radio `lg`, relleno `s5`, velo al 55 %.
    /// Cancelar (secundario) tiene el foco inicial; confirmar es secundario con borde y texto `status.error`
    /// (destruye): nunca un botón rojo relleno. Esc cancela.
    fn render_confirm(&self, d: &CloseConfirm, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let c = th::color;
        let n = d.sessions;
        let mut body = if n == 1 {
            "Se terminará 1 sesión de terminal.".to_string()
        } else {
            format!("Se terminarán {n} sesiones de terminal.")
        };
        if d.unknown {
            body.push_str(" No se pudo comprobar si hay programas en ejecución.");
        } else if n == 1 {
            body.push_str(&format!(
                " Tiene en ejecución {}.",
                d.procs.first().cloned().unwrap_or_default()
            ));
        } else if d.procs.len() == 1 {
            body.push_str(&format!(" Una tiene en ejecución {}.", d.procs[0]));
        } else {
            let mut u = d.procs.clone();
            u.sort();
            u.dedup();
            body.push_str(&format!(
                " {} tienen programas en ejecución ({}).",
                d.procs.len(),
                u.join(", ")
            ));
        }
        let mut hl = Vec::new();
        if d.claude {
            let cmd = "claude --continue";
            body.push_str(" Su conversación se podrá reanudar con ");
            let start = body.len();
            body.push_str(cmd);
            hl.push((
                start..start + cmd.len(),
                HighlightStyle {
                    color: Some(c(t.fg.primary)),
                    ..Default::default()
                },
            ));
            body.push_str(", pero se perderá el turno en curso.");
        }
        let button =
            |id: &'static str, label: &'static str, focused: bool, color: u32, border: u32| {
                let mut b = th::text(div().id(id), t.text.sm)
                    .font_weight(th::weight(t.text.md.weight))
                    .flex()
                    .items_center()
                    .h(px(t.heights.button))
                    .px(px(t.space.s3))
                    .rounded(px(t.radii.md))
                    .border(px(t.borders.hairline))
                    .border_color(c(border))
                    .bg(c(t.bg.raised))
                    .text_color(c(color))
                    .cursor_pointer()
                    .hover(|s| s.bg(c(t.bg.overlay)))
                    .child(label);
                if focused {
                    b = b.shadow(vec![th::ring(c(t.focus), t.borders.marker)]);
                }
                b
            };
        let check = div()
            .id("no-preguntar")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(t.space.s2))
            .cursor_pointer()
            .child({
                let mut bx = div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(t.heights.checkbox))
                    .rounded(px(t.radii.sm))
                    .border(px(t.borders.hairline))
                    .border_color(c(if d.dont_ask {
                        t.accent.base
                    } else {
                        t.border.strong
                    }))
                    .when(d.dont_ask, |b| {
                        b.bg(c(t.accent.base))
                            .text_color(c(t.accent.on_accent))
                            .child("✓")
                    });
                if d.focus == 1 {
                    bx = bx.shadow(vec![th::ring(c(t.focus), t.borders.marker)]);
                }
                bx
            })
            .child(
                th::text(div(), t.text.sm)
                    .text_color(c(t.fg.secondary))
                    .child("No volver a preguntar"),
            )
            .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                if let Some(d) = this.confirm.as_mut() {
                    d.dont_ask = !d.dont_ask;
                    d.focus = 1;
                    cx.notify();
                }
            }));
        let card = div()
            .id("dialogo-cerrar")
            .w(px(t.widths.dialog))
            .flex()
            .flex_col()
            .gap(px(t.space.s4))
            .p(px(t.space.s5))
            .bg(c(t.bg.overlay))
            .border(px(t.borders.hairline))
            .border_color(c(t.border.default))
            .rounded(px(t.radii.lg))
            .shadow(vec![th::shadow(t.elevation.level2)])
            .on_any_mouse_down(|_e, _w, cx| cx.stop_propagation())
            .child(
                th::text(div(), t.text.lg)
                    .text_color(c(t.fg.primary))
                    .child(match &d.pane {
                        Some((_, label)) => format!("¿Cerrar el terminal «{label}»?"),
                        None => format!("¿Cerrar «{}»?", d.project),
                    }),
            )
            .child(
                th::text(div(), t.text.base)
                    .text_color(c(t.fg.secondary))
                    .child(StyledText::new(body).with_highlights(hl)),
            )
            .child(check)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap(px(t.space.s2))
                    .child(
                        button(
                            "cancelar",
                            "Cancelar",
                            d.focus == 0,
                            t.fg.primary,
                            t.border.strong,
                        )
                        .on_click(
                            cx.listener(|this, _e: &ClickEvent, _w, cx| this.cancel_close(cx)),
                        ),
                    )
                    .child(
                        button(
                            "terminar",
                            "Cerrar y terminar",
                            d.focus == 2,
                            t.status.error.fg,
                            t.status.error.fg,
                        )
                        .on_click(
                            cx.listener(|this, _e: &ClickEvent, _w, cx| this.confirm_close(cx)),
                        ),
                    ),
            );
        div()
            .id("velo")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(th::alpha(t.scrim))
            .on_any_mouse_down(cx.listener(|this, _e: &MouseDownEvent, _w, cx| {
                this.cancel_close(cx);
                cx.stop_propagation();
            }))
            .child(card)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Menú «Archivo» (story 44, FR-29/30, S70/S71/S81, architecture §9.3) y comandos de la paleta (FR-27)
// ---------------------------------------------------------------------------------------------------------------
impl WorkspaceView {
    /// Qué tiene el foco ahora (para devolvérselo al cerrar un modal con Esc/Enter).
    fn focus_kind(&self, window: &Window, cx: &App) -> Restore {
        let Some(t) = self.ws.tabs.get(self.ws.active) else {
            return Restore::Terminal;
        };
        if self
            .trees
            .get(&t.session)
            .is_some_and(|v| v.read(cx).focus_handle().is_focused(window))
        {
            Restore::Tree
        } else if self
            .viewers
            .get(&t.session)
            .is_some_and(|v| v.read(cx).focus_handle().is_focused(window))
        {
            Restore::Viewer
        } else {
            Restore::Terminal
        }
    }

    fn menu_rows(&self) -> Vec<Row> {
        let claude = !self.ws.tabs.is_empty() && !self.special();
        match &self.cfg.folders {
            Some(f) => file_menu::rows(&f.snapshot(), claude, true),
            None => file_menu::rows(&Default::default(), claude, false), // sesión efímera: sin listas
        }
    }

    pub(crate) fn toggle_file_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_menu.is_some() {
            self.close_file_menu(true, cx);
        } else {
            self.open_file_menu(window, cx);
        }
    }

    fn open_file_menu(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.confirm.is_some() {
            return;
        }
        self.palette = None; // un solo modal a la vez
                             // Story 67: solo un menú a la vez; si «Ayuda» estaba abierto se cierra y se hereda su foco previo.
        let prev_focus = self
            .help_menu
            .take()
            .map(|m| m.prev_focus)
            .unwrap_or_else(|| self.focus_kind(window, cx));
        let rows = self.menu_rows();
        let paths = file_menu::paths(&rows);
        let sel = file_menu::first(&rows);
        (self.cfg.log)(format!(
            "menu archivo: abierto filas={} carpetas={}",
            rows.len(),
            paths.len()
        ));
        self.file_menu = Some(FileMenu {
            rows,
            sel,
            missing: HashSet::new(),
            scroll: ScrollHandle::new(),
            prev_focus,
            _guard: self.gate.block(),
        });
        // Existencia (AC3): en segundo plano (Windows `fs::metadata`; WSL en UN lote, caché 30 s); hasta que llega no se atenúa nada.
        if !paths.is_empty() {
            let exists = self.cfg.exists.clone();
            cx.spawn(async move |this, cx| {
                let p2 = paths.clone();
                let ok = cx
                    .background_executor()
                    .spawn(async move { exists(&p2) })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if let Some(m) = &mut this.file_menu {
                        m.missing = paths
                            .into_iter()
                            .zip(ok)
                            .filter(|(_, e)| !e)
                            .map(|(p, _)| p)
                            .collect();
                        (this.cfg.log)(format!("menu archivo: inexistentes={}", m.missing.len()));
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// Cierra el desplegable. `restore`: devolver el foco a quien lo tenía (Esc, Enter, alternar); un clic fuera NO lo
    /// hace, porque el clic ya eligió el destino del foco.
    fn close_file_menu(&mut self, restore: bool, cx: &mut Context<Self>) {
        if let Some(m) = self.file_menu.take() {
            (self.cfg.log)("menu archivo: cerrado".to_string());
            if restore {
                self.restore = m.prev_focus;
                self.focus_pending = true;
                self.focus_now(m.prev_focus, cx);
            }
            cx.notify();
        }
    }

    /// Reconstruye las filas tras fijar/quitar/borrar, conservando la fila seleccionada si sigue existiendo.
    fn refresh_file_menu(&mut self, cx: &mut Context<Self>) {
        let rows = self.menu_rows();
        let Some(m) = &mut self.file_menu else { return };
        let old = m.rows.get(m.sel).cloned();
        m.sel = rows
            .iter()
            .position(|r| old.as_ref().is_some_and(|o| file_menu::same_row(o, r)))
            .unwrap_or_else(|| {
                let s = m.sel.min(rows.len().saturating_sub(1));
                if rows.get(s).is_some_and(Row::selectable) {
                    s
                } else {
                    let up = file_menu::step(&rows, s, -1);
                    if up != s {
                        up
                    } else {
                        file_menu::step(&rows, s, 1)
                    }
                }
            });
        m.rows = rows;
        cx.notify();
    }

    fn file_menu_hover(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(m) = &mut self.file_menu {
            if m.sel != i && m.rows.get(i).is_some_and(Row::selectable) {
                m.sel = i;
                cx.notify();
            }
        }
    }

    /// ★/☆ (clic o Espacio): fija o quita la favorita.
    fn file_menu_toggle_pin(&mut self, path: &str, cx: &mut Context<Self>) {
        if let Some(f) = &self.cfg.folders {
            if f.snapshot().is_favorite(path) {
                f.unpin(path);
            } else {
                f.pin(path);
            }
        }
        self.refresh_file_menu(cx);
    }

    /// «×» (clic o Supr): quita una reciente; sobre una favorita, la desfija.
    fn file_menu_remove(&mut self, path: &str, favorite_row: bool, cx: &mut Context<Self>) {
        if let Some(f) = &self.cfg.folders {
            if favorite_row {
                f.unpin(path);
            } else {
                f.remove_recent(path);
            }
        }
        self.refresh_file_menu(cx);
    }

    fn file_menu_activate(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.file_menu.as_ref().and_then(|m| m.rows.get(i)).cloned() else {
            return;
        };
        match row {
            Row::Open => {
                self.close_file_menu(false, cx);
                self.pick_folder(true, window, cx);
            }
            Row::ClaudeHere => {
                self.close_file_menu(true, cx);
                self.open_claude_here(window, cx);
            }
            Row::Recover => {
                self.close_file_menu(false, cx);
                self.recover_terminal(None, window, cx);
            }
            Row::Usage => {
                self.close_file_menu(false, cx);
                self.open_usage(window, cx);
            }
            Row::Favorite(p) | Row::Recent { path: p, .. } => {
                self.close_file_menu(false, cx);
                self.open_or_focus(&p, window, cx);
                self.focus_pending = true;
            }
            Row::ClearRecents => {
                if let Some(f) = &self.cfg.folders {
                    f.clear_recents();
                }
                self.refresh_file_menu(cx);
            }
            Row::Header(_) | Row::Empty(_) => {}
        }
    }

    fn file_menu_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        let key = ks.key.as_str();
        // Los atajos de apertura también lo cierran (alternan).
        if (key == "o" && m.control && m.shift && !m.alt)
            || (key == "f" && m.alt && !m.control && !m.shift)
        {
            self.close_file_menu(true, cx);
            return;
        }
        // Story 67: Alt+H / F1 con «Archivo» abierto lo sustituyen por «Ayuda» (solo un menú abierto a la vez).
        if (key == "h" && m.alt && !m.control && !m.shift)
            || (key == "f1" && !m.control && !m.alt && !m.shift)
        {
            self.open_help_menu(window, cx);
            return;
        }
        let Some(menu) = &mut self.file_menu else {
            return;
        };
        let (n, sel) = (menu.rows.len(), menu.sel);
        let go = |menu: &mut FileMenu, to: usize| {
            menu.sel = to;
            menu.scroll.scroll_to_item(to);
        };
        match key {
            "escape" => self.close_file_menu(true, cx),
            "down" => go(menu, file_menu::step(&menu.rows, sel, 1)),
            "up" => go(menu, file_menu::step(&menu.rows, sel, -1)),
            "home" => go(menu, file_menu::first(&menu.rows)),
            "end" => {
                let last = n.saturating_sub(1);
                let to = if menu.rows.get(last).is_some_and(Row::selectable) {
                    last
                } else {
                    file_menu::step(&menu.rows, last, -1)
                };
                go(menu, to)
            }
            "enter" => self.file_menu_activate(sel, window, cx),
            "delete" | "space" => {
                let row = menu.rows.get(sel).cloned();
                match (key, row) {
                    ("delete", Some(Row::Favorite(p))) => self.file_menu_remove(&p, true, cx),
                    ("delete", Some(Row::Recent { path, .. })) => {
                        self.file_menu_remove(&path, false, cx)
                    }
                    ("space", Some(Row::Favorite(p) | Row::Recent { path: p, .. })) => {
                        self.file_menu_toggle_pin(&p, cx)
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        cx.notify();
    }

    // ------------------------------------------------------------ menú «Ayuda» (story 67, FR-49)
    pub(crate) fn toggle_help_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.help_menu.is_some() {
            self.close_help_menu(true, cx);
        } else {
            self.open_help_menu(window, cx);
        }
    }

    fn open_help_menu(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.confirm.is_some() {
            return;
        }
        self.palette = None; // un solo modal a la vez
                             // solo un menú a la vez: si «Archivo» estaba abierto se cierra y se hereda su foco previo
        let prev_focus = self
            .file_menu
            .take()
            .map(|m| m.prev_focus)
            .or(self.help_menu.take().map(|m| m.prev_focus))
            .unwrap_or_else(|| self.focus_kind(window, cx));
        (self.cfg.log)("menu ayuda: abierto".to_string());
        self.help_menu = Some(HelpMenu {
            prev_focus,
            _guard: self.gate.block(),
        });
        cx.notify();
    }

    fn close_help_menu(&mut self, restore: bool, cx: &mut Context<Self>) {
        if let Some(m) = self.help_menu.take() {
            (self.cfg.log)("menu ayuda: cerrado".to_string());
            if restore {
                self.restore = m.prev_focus;
                self.focus_pending = true;
                self.focus_now(m.prev_focus, cx);
            }
            cx.notify();
        }
    }

    /// «Manual de usuario»: cierra el menú (el foco previo pasa a la vista, que lo devuelve con Esc) y abre el manual.
    fn help_menu_manual(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.help_menu.take() else {
            return;
        };
        self.open_manual(m.prev_focus, cx);
    }

    fn help_menu_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        match ks.key.as_str() {
            "escape" => self.close_help_menu(true, cx),
            "enter" | "space" => self.help_menu_manual(cx),
            // los atajos de apertura también lo cierran (alternan); los de «Archivo» lo sustituyen
            "f1" if !m.control && !m.alt => self.close_help_menu(true, cx),
            "h" if m.alt && !m.control && !m.shift => self.close_help_menu(true, cx),
            "f" if m.alt && !m.control && !m.shift => self.open_file_menu(window, cx),
            "o" if m.control && m.shift && !m.alt => self.open_file_menu(window, cx),
            _ => {} // una sola fila: ↑/↓/Inicio/Fin no tienen a dónde ir
        }
        cx.notify();
    }

    /// Desplegable «Ayuda»: mismo estilo que «Archivo» (`bg.overlay`, borde `default`, sombra `level1`), una fila.
    fn render_help_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let c = th::color;
        let row = th::text(div(), t.text.base)
            .id("ayuda-fila-manual")
            .h(px(t.heights.palette_row))
            .flex_none()
            .pl(px(t.space.s3 - t.borders.marker))
            .pr(px(t.space.s3))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(t.space.s3))
            .cursor_pointer()
            .bg(c(t.selection))
            .border_l(px(t.borders.marker))
            .border_color(c(t.accent.base))
            .text_color(c(t.fg.primary))
            .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| this.help_menu_manual(cx)))
            .child(div().flex_1().child(file_menu::MANUAL));
        div()
            .id("ayuda-menu")
            .absolute()
            .top_full()
            .left_0()
            .w(px(t.widths.menu))
            .occlude()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(c(t.bg.overlay))
            .border(px(t.borders.hairline))
            .border_color(c(t.border.default))
            .rounded(px(t.radii.lg))
            .shadow(vec![th::shadow(t.elevation.level1)])
            .on_any_mouse_down(|_e, _w, cx| cx.stop_propagation())
            .child(row)
            .child(
                th::text(div(), t.text.xs)
                    .h(px(t.heights.palette_row))
                    .flex_none()
                    .px(px(t.space.s3))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(t.space.s3))
                    .border_t(px(t.borders.hairline))
                    .border_color(c(t.border.default))
                    .text_color(c(t.fg.muted))
                    .child("Enter abrir")
                    .child("Esc cerrar"),
            )
            .into_any_element()
    }

    /// Acción de la paleta con prefijo `>` (FR-27/29/30).
    fn run_command(&mut self, c: Cmd, window: &mut Window, cx: &mut Context<Self>) {
        match c {
            Cmd::ClaudeHere => self.open_claude_here(window, cx),
            Cmd::NewTerminal => self.add_terminal(window, cx),
            Cmd::RecoverTerminal => self.recover_terminal(None, window, cx),
            Cmd::ToggleWrap => {
                if let Some(v) = self
                    .ws
                    .tabs
                    .get(self.ws.active)
                    .and_then(|t| self.viewers.get(&t.session))
                    .cloned()
                {
                    v.update(cx, |v, cx| v.toggle_wrap(cx));
                }
            }
            Cmd::ToggleFavorite => {
                if let (Some(f), Some(t)) = (&self.cfg.folders, self.ws.tabs.get(self.ws.active)) {
                    let p = t.origin_or_cwd().to_string();
                    if f.snapshot().is_favorite(&p) {
                        f.unpin(&p);
                    } else {
                        f.pin(&p);
                    }
                }
            }
            Cmd::ClearRecents => {
                if let Some(f) = &self.cfg.folders {
                    f.clear_recents();
                }
            }
        }
    }

    /// Una fila de acción simple («Abrir carpeta…», «Abrir Claude aquí», «Borrar recientes») con su atajo a la derecha.
    fn menu_action_row(
        &self,
        i: usize,
        label: &'static str,
        hint: Option<&'static str>,
        on: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.theme();
        let c = th::color;
        th::text(div(), t.text.base)
            .id(("archivo-fila", i))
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
            .cursor_pointer()
            .when(on, |d| {
                d.bg(c(t.selection))
                    .border_l(px(t.borders.marker))
                    .border_color(c(t.accent.base))
            })
            .text_color(c(if on { t.fg.primary } else { t.fg.secondary }))
            .on_hover(cx.listener(move |this, h: &bool, _w, cx| {
                if *h {
                    this.file_menu_hover(i, cx)
                }
            }))
            .on_click(
                cx.listener(move |this, _e: &ClickEvent, w, cx| this.file_menu_activate(i, w, cx)),
            )
            .child(div().flex_1().child(label))
            .when_some(hint, |d, h| {
                d.child(
                    th::text(div(), t.text.xs)
                        .flex_none()
                        .text_color(c(t.fg.muted))
                        .child(h),
                )
            })
            .into_any_element()
    }

    /// Fila de carpeta (favorita o reciente): nombre, ruta atenuada, aviso si no existe, ★/☆ y (recientes) «×».
    fn menu_folder_row(
        &self,
        i: usize,
        path: &str,
        st: FolderRowState,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let FolderRowState {
            favorite_row,
            fav,
            missing,
            on,
        } = st;
        let t = cx.theme();
        let c = th::color;
        let name = file_menu::display_name(path);
        let (p_star, p_x) = (path.to_string(), path.to_string());
        let glyph = |id: &'static str, g: &'static str, color: u32, label: &'static str| {
            th::text(div(), t.text.md)
                .id((id, i))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .size(px(t.heights.icon_button))
                .rounded(px(t.radii.sm))
                .cursor_pointer()
                .text_color(c(color))
                .hover(move |s| s.bg(c(t.bg.raised)).text_color(c(t.fg.primary)))
                .role(Role::Button)
                .aria_label(label)
                .child(g)
        };
        th::text(div(), t.text.base)
            .id(("archivo-fila", i))
            .h(px(t.heights.palette_row))
            .flex_none()
            .pl(px(if on {
                t.space.s3 - t.borders.marker
            } else {
                t.space.s3
            }))
            .pr(px(t.space.s2))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(t.space.s3))
            .cursor_pointer()
            .when(on, |d| {
                d.bg(c(t.selection))
                    .border_l(px(t.borders.marker))
                    .border_color(c(t.accent.base))
            })
            .on_hover(cx.listener(move |this, h: &bool, _w, cx| {
                if *h {
                    this.file_menu_hover(i, cx)
                }
            }))
            .on_click(
                cx.listener(move |this, _e: &ClickEvent, w, cx| this.file_menu_activate(i, w, cx)),
            )
            // Inexistente: nombre en `fg.muted` y tachado (los pares de contraste ya cubren `fg.muted` sobre overlay/selection).
            .child(
                div()
                    .flex_none()
                    .max_w(relative(t.widths.menu_name))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_color(c(if missing {
                        t.fg.muted
                    } else if on {
                        t.fg.primary
                    } else {
                        t.fg.secondary
                    }))
                    .when(missing, |d| d.line_through())
                    .child(name),
            )
            .child(
                th::text(div(), t.text.xs)
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .font_family(crate::fonts::terminal_family())
                    .text_color(c(t.fg.muted))
                    .child(path.to_string()),
            )
            // Aviso de carpeta inexistente: etiqueta propia (no se corta con la ruta larga).
            .when(missing, |d| {
                d.child(
                    th::text(div(), t.text.xs)
                        .flex_none()
                        .text_color(c(t.fg.muted))
                        .child(file_menu::MISSING),
                )
            })
            .child(
                glyph(
                    if favorite_row {
                        "archivo-quitar-fav"
                    } else {
                        "archivo-fav"
                    },
                    if fav { "★" } else { "☆" },
                    if fav { t.accent.text } else { t.fg.muted },
                    if fav {
                        "Quitar de favoritas"
                    } else {
                        "Fijar como favorita"
                    },
                )
                .on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| {
                    cx.stop_propagation();
                    this.file_menu_toggle_pin(&p_star, cx)
                })),
            )
            .when(!favorite_row, |d| {
                d.child(
                    glyph("archivo-x", "×", t.fg.muted, "Quitar de recientes").on_click(
                        cx.listener(move |this, _e: &ClickEvent, _w, cx| {
                            cx.stop_propagation();
                            this.file_menu_remove(&p_x, false, cx)
                        }),
                    ),
                )
            })
            .into_any_element()
    }

    /// Desplegable «Archivo»: overlay propio de nivel 1 (`bg.overlay`, borde `default`, sombra `level1`), sin velo.
    fn render_file_menu(&self, m: &FileMenu, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let c = th::color;
        let rows: Vec<AnyElement> = m
            .rows
            .iter()
            .enumerate()
            .map(|(i, row)| {
                let on = i == m.sel;
                match row {
                    Row::Open => self.menu_action_row(i, file_menu::OPEN_FOLDER, None, on, cx),
                    Row::ClaudeHere => self.menu_action_row(
                        i,
                        agm_core::empty::CLAUDE_HERE,
                        Some(agm_core::shortcuts::keys(agm_core::shortcuts::CLAUDE_HERE)),
                        on,
                        cx,
                    ),
                    Row::Recover => self.menu_action_row(
                        i,
                        file_menu::RECOVER_TERMINAL,
                        Some(agm_core::shortcuts::keys(agm_core::shortcuts::RECOVER)),
                        on,
                        cx,
                    ),
                    Row::Usage => self.menu_action_row(
                        i,
                        file_menu::USAGE,
                        Some(agm_core::shortcuts::keys(agm_core::shortcuts::USAGE)),
                        on,
                        cx,
                    ),
                    Row::ClearRecents => {
                        self.menu_action_row(i, file_menu::CLEAR_RECENTS, None, on, cx)
                    }
                    Row::Header(h) => th::text(div(), t.text.xs)
                        .flex_none()
                        .h(px(t.heights.palette_row))
                        .px(px(t.space.s3))
                        .flex()
                        .items_center()
                        .border_t(px(t.borders.hairline))
                        .border_color(c(t.border.subtle))
                        .text_color(c(t.fg.muted))
                        .child(*h)
                        .into_any_element(),
                    Row::Empty(e) => th::text(div(), t.text.sm)
                        .flex_none()
                        .h(px(t.heights.palette_row))
                        .px(px(t.space.s3))
                        .flex()
                        .items_center()
                        .text_color(c(t.fg.muted))
                        .child(*e)
                        .into_any_element(),
                    Row::Favorite(p) => self.menu_folder_row(
                        i,
                        p,
                        FolderRowState {
                            favorite_row: true,
                            fav: true,
                            missing: m.missing.contains(p),
                            on,
                        },
                        cx,
                    ),
                    Row::Recent { path, fav } => self.menu_folder_row(
                        i,
                        path,
                        FolderRowState {
                            favorite_row: false,
                            fav: *fav,
                            missing: m.missing.contains(path),
                            on,
                        },
                        cx,
                    ),
                }
            })
            .collect();
        div()
            .id("archivo-menu")
            .absolute()
            .top_full()
            .left_0()
            .w(px(t.widths.menu))
            .occlude()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(c(t.bg.overlay))
            .border(px(t.borders.hairline))
            .border_color(c(t.border.default))
            .rounded(px(t.radii.lg))
            .shadow(vec![th::shadow(t.elevation.level1)])
            .on_any_mouse_down(|_e, _w, cx| cx.stop_propagation())
            .child(
                th::text(div(), t.text.base)
                    .id("archivo-lista")
                    .max_h(px(t.heights.menu_max))
                    .overflow_y_scroll()
                    .track_scroll(&m.scroll)
                    .flex()
                    .flex_col()
                    .children(rows),
            )
            .child(
                th::text(div(), t.text.xs)
                    .h(px(t.heights.palette_row))
                    .flex_none()
                    .px(px(t.space.s3))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(t.space.s3))
                    .border_t(px(t.borders.hairline))
                    .border_color(c(t.border.default))
                    .text_color(c(t.fg.muted))
                    .child("↑↓ moverse")
                    .child("Enter abrir")
                    .child("Espacio ★")
                    .child("Supr quitar")
                    .child("Esc cerrar"),
            )
            .into_any_element()
    }
}

/// Tamaño y posición actuales de la ventana en píxeles físicos (GPUI da lógicos con la escala de la ventana);
/// maximizada guarda los de restauración.
fn win_state(w: &Window) -> WindowState {
    let (b, maximized) = match w.window_bounds() {
        WindowBounds::Windowed(b) => (b, false),
        WindowBounds::Maximized(b) => (b, true),
        WindowBounds::Fullscreen(b) => (b, false),
    };
    let f = |p: Pixels| f32::from(p);
    agm_core::winplace::to_state(
        [
            f(b.origin.x),
            f(b.origin.y),
            f(b.size.width),
            f(b.size.height),
        ],
        w.scale_factor(),
        maximized,
    )
}

trait TabExt {
    fn origin_or_cwd(&self) -> &str;
}
impl TabExt for Tab {
    fn origin_or_cwd(&self) -> &str {
        if self.origin.is_empty() {
            &self.cwd
        } else {
            &self.origin
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{title, WorkspaceView};
    use agm_core::layout::{Axis, Layout, MAX_DEPTH};
    use agm_core::model::Tab;

    /// QA 41 D2: con el foco en una hoja a `MAX_DEPTH`, «+» (sin eje) sigue permitido si hay otra hoja divisible; la
    /// división explícita de la hoja enfocada no.
    #[test]
    fn mas_no_se_rechaza_por_la_profundidad_de_la_hoja_enfocada() {
        let mut l = Layout::new();
        while l.can_split() {
            l.split(Axis::Horizontal);
        }
        assert!(!WorkspaceView::can_add(&l, Some(Axis::Horizontal)));
        assert!(WorkspaceView::can_add(&l, None));
        let (rects, _) = l.rects(4000., 3000.);
        assert!(
            l.add_balanced(&rects).is_some(),
            "otra hoja menos profunda admite la división (MAX_DEPTH={MAX_DEPTH})"
        );
    }

    /// QA 09 obs. 2 (story 19): el título no se deriva del sufijo de `session`: al cerrar el panel 0 la sesión de la
    /// pestaña pasa a ser otra (`p3-0` -> `p3-2`) y el título no cambia (`p3`, nunca `p3 #2`).
    #[test]
    fn el_titulo_no_depende_de_la_sesion() {
        let mut t = Tab {
            project: "p3".into(),
            session: "p3-0".into(),
            ..Default::default()
        };
        assert_eq!(title(&t), "p3");
        t.session = "p3-2".into();
        assert_eq!(title(&t), "p3");
    }
}

/// Sesiones cuyo árbol tiene un diálogo o menú abierto sin ser el árbol visible (QA 47 D1): hay que cancelarlos.
pub(crate) fn stale_modal_sessions(shown: Option<&str>, with_modal: &[String]) -> Vec<String> {
    with_modal
        .iter()
        .filter(|s| Some(s.as_str()) != shown)
        .cloned()
        .collect()
}

#[cfg(test)]
mod modal_tests {
    use super::stale_modal_sessions;
    #[test]
    fn los_modales_de_arboles_no_visibles_se_cancelan() {
        let open = vec!["a".to_string(), "b".to_string()];
        assert_eq!(
            stale_modal_sessions(Some("a"), &open),
            vec!["b".to_string()]
        );
        assert_eq!(
            stale_modal_sessions(None, &open),
            open,
            "Panel u árbol oculto: todos"
        );
        assert!(stale_modal_sessions(Some("a"), &["a".to_string()]).is_empty());
        assert!(stale_modal_sessions(Some("a"), &[]).is_empty());
    }
}
