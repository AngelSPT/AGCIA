//! Espacio de trabajo con pestañas de proyecto (story 08): barra de pestañas + un `TermView` por pestaña.
//! El modelo (orden, sesiones, rutas) vive en `agm_core::model`; aquí solo se pinta y se cablean los atajos.
//!
//! Atajos (se interceptan en fase de captura, antes de que el terminal los reciba):
//! `Ctrl+Shift+T` abrir carpeta · `Ctrl+Shift+W` y `×` cerrar pestaña (mata las sesiones tmux de TODOS sus paneles; con un
//! proceso distinto del shell en primer plano piden confirmación, story 23/S42; cerrar la ventana no mata nada) ·
//! `Ctrl+Shift+B` (y `Ctrl+B` fuera del terminal) mostrar/ocultar el árbol de archivos (story 13, 106; `Ctrl+Shift+F` reservado) · `Ctrl+1…9` proyecto N (106) · `Ctrl+Shift+P` paleta de archivos (`Ctrl+P` solo con el foco
//! fuera del terminal; en el terminal sigue a readline/claude, story 20) · `Ctrl+Shift+K` cierra la pestaña SIN terminar sus sesiones (siguen vivas en tmux; sin confirmación, S43) · `Ctrl+Shift+←/→` reordenar · `Ctrl+PgUp/PgDn` o
//! `Ctrl+(Shift+)Tab` cambiar. También: clic, `×`, `+` y arrastrar una pestaña sobre otra.
//!
//! Paneles (story 09, `panes.rs`): `Ctrl+Shift+D` dividir a la derecha · `Ctrl+Shift+E` dividir abajo (S82: TODA terminal
//! nueva es un shell, también `Ctrl+Shift+H`/`J`, sus alias (story 106), y el «+» de la story 41) · `Ctrl+Shift+X` cerrar el panel
//! (mata su sesión tmux) · `Ctrl+Shift+L` «Abrir Claude aquí» (story 40: panel `claude` nuevo, repartido como el «+»; las pestañas nuevas
//! abren un shell, sin `claude`) · `Alt+Shift+flechas` mover el foco · arrastrar un separador redimensiona.
mod android;
mod attention;
mod cli_open;
mod close_recover;
mod diag_glue;
mod git_review;
mod helper_glue;
mod history_glue;
pub use diag_glue::DiagConfig;
pub use helper_glue::HelperInstallConfig;
mod bridge;
mod keys;
mod layout_glue;
mod links_palette;
mod menus;
mod monitor;
mod panes_ops;
mod prompts;
mod queue_glue;
mod remote;
mod rename;
mod render;
mod restart;
#[cfg(feature = "test-hooks")]
mod script;
mod search_glue;
mod settings_glue;
mod start_queue;
mod startup;
mod tasks_glue;
mod tree_editor;
mod usage_manual;

use crate::code_view::{ClosePlan, CloseTarget, CodeEvent, CodeView, Gone, PendingFile};
use crate::divider::{self, DivDrag, DividerId};
use crate::input_gate::{InputGate, ModalGuard, ModalSink, ModalText};
use crate::manual_view::{self, ManualEvent, ManualView};
use crate::palette::{PaletteEvent, PaletteView};
use crate::panel_view::{self, Badge, CardData, PanelData};
use crate::panes::{self, TabPanes};
use crate::search_view::{SearchUiEvent, SearchView};
use crate::settings_view::{SettingsEvent, SettingsView};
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
use agm_core::opening::{Begin, OpenState, Openings};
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

/// Ajustes (story 104, FR-83): dónde vive `config.toml` y el escritor coalescente que lo guarda (el mismo que se vacía al salir).
pub struct SettingsConfig {
    pub dir: std::path::PathBuf,
    pub writer: Arc<agm_core::settings::ConfigWriter>,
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
    /// Espera (con tope) a que el escritor en segundo plano de `persist` termine: guardado final al cerrar (story 93).
    pub flush: Arc<dyn Fn()>,
    /// Mata una sesión tmux por nombre (`true` = ya no existe). Se llama en hilos de fondo al cerrar una pestaña o un panel.
    pub kill: Killer,
    /// Conjunto de sesiones con el kill en vuelo (no se reutiliza su nombre) y anotación de los fallidos (story 19).
    pub tracker: Arc<KillTracker>,
    /// Sondeo de apertura (story 94, FR-71): comprueba la carpeta y trae las sesiones tmux vivas con UNA sola llamada a WSL.
    /// SIEMPRE corre en un hilo de fondo; `Err` = mensaje que la pestaña «abriendo…» muestra con «Reintentar/Cerrar».
    pub probe: Arc<dyn Fn(&str) -> Result<agm_core::wslprobe::OpenProbe, String> + Send + Sync>,
    /// Carpetas de `--open` por abrir tras el primer fotograma (en segundo plano; no retrasan la ventana).
    pub open_on_start: Vec<String>,
    /// Sesiones vivas del servidor tmux (nombre + carpeta), para no reenganchar la de otra carpeta homónima.
    pub live: Arc<dyn Fn() -> Vec<LiveSession> + Send + Sync>,
    pub log: Arc<dyn Fn(String) + Send + Sync>,
    pub tree: Option<TreeConfig>,
    /// Procesos en primer plano de las sesiones dadas (tmux `pane_current_command`); corre en un hilo de fondo. `Err` =
    /// no se pudo comprobar. Lo usa la confirmación al cerrar una pestaña (story 23, S42).
    pub fg: Arc<dyn Fn(&[String]) -> Result<Vec<PaneProc>, String> + Send + Sync>,
    /// Marca sesiones como restauradas al reabrir una pestaña desacoplada o al solicitar «Continuar».
    pub mark_restored: Arc<dyn Fn(&[String])>,
    /// `respawn-pane` sin matar procesos vivos. Recibe sesión, comando, si debe reanudar,
    /// argumentos por identificador y marca única. Devuelve si tmux aceptó el relanzamiento.
    pub respawn: Arc<dyn Fn(&str, &str, bool, &[String], &str) -> bool + Send + Sync>,
    /// Panel global (story 29); `None` = sin driver (pruebas).
    pub panel: Option<PanelConfig>,
    /// Favoritas y recientes (story 43); `None` = no se alimentan (CLI efímeras, pruebas).
    pub folders: Option<Arc<agm_core::folders::FolderStore>>,
    /// Story 156 (FR-106): biblioteca de plantillas (`library.json`); `None` = sin carpeta de estado/pruebas (sin plantillas).
    pub library: Option<Arc<agm_core::library::LibraryStore>>,
    /// Las colas de prompts requieren `queues.json`. Sin almacenamiento se conserva el texto en el diálogo.
    pub queues: Option<Arc<agm_core::promptq::QueueStore>>,
    /// Story 162 (FR-110): confianza por sha256 de `.agcia/tasks.toml` (`tasks-trust.json`); `None` = confianza solo en memoria de sesión.
    pub tasks_trust: Option<Arc<agm_core::tasks::TrustStore>>,
    /// ¿Existe cada carpeta (rutas originales, mismo orden)? Corre en un hilo de fondo al abrir el menú «Archivo»
    /// (story 44, AC3); la app lo implementa con `ExistCache` (Windows con `fs::metadata`, WSL en un lote).
    pub exists: Arc<dyn Fn(&[String]) -> Vec<bool> + Send + Sync>,
    /// Story 104: guardado de `config.toml` desde «Ajustes»; `None` = sin carpeta de configuración (los cambios rigen, no se guardan).
    pub settings: Option<SettingsConfig>,
    /// Story 110 (FR-87): instalación del helper embebido; `None` = sin helper embebido/pruebas (sin banda ni comandos).
    pub helper: Option<helper_glue::HelperInstallConfig>,
    /// Story 111 (FR-86): «Diagnóstico»; `None` = sin log/pruebas (las filas siguen y avisan).
    pub diag: Option<DiagConfig>,
}

pub struct WorkspaceView {
    window: AnyWindowHandle,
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
    tree_motion: crate::motion::Motion,
    tree_focus_watch: Option<(FocusHandle, Subscription, Subscription)>,
    focus_motion: crate::motion::Selection<BodyFocus>,
    tab_motion: crate::motion::Selection<BodyKey>,
    view_motion: crate::motion::Motion,
    last_body_key: BodyKey,
    menu_motion: crate::motion::Motion,
    /// Visores de código por sesión de pestaña (story 14): se crean al abrir un archivo o al restaurar `Tab::file`.
    viewers: HashMap<String, Entity<CodeView>>,
    /// Pestañas (`tab.session`) con el visor maximizado al 100 % del área principal (oculta divisor y terminales).
    viewer_maximized: HashSet<String>,
    /// Búsqueda rápida de archivos por nombre (Ctrl+Shift+P, story 14/20).
    palette: Option<PaletteSlot>,
    /// Story 154 (FR-105): selector «Historial de sesiones» del proyecto activo (Ctrl+Shift+A); un solo modal a la vez.
    history: Option<history_glue::HistorySlot>,
    git_review: Option<git_review::Review>,
    android: android::Android,
    bridge: bridge::Bridge,
    sharing: remote::Sharing,
    remote: Option<remote::Panel>,
    /// Story 156: diálogo de valor/confirmación de la inserción de una plantilla de prompt.
    ask: Option<prompts::AskSlot>,
    /// Story 165 (FR-107): colas de prompts por sesión, casillas del Panel y modales de envío/cola.
    queues: queue_glue::QueueBackend,
    panel_checked: HashSet<String>,
    pane_sessions: HashMap<String, String>,
    send_to: Option<queue_glue::SendToSlot>,
    prompt_drafts: queue_glue::PromptDrafts,
    queue_destinations: HashMap<String, queue_glue::DeliveryRequest>,
    queue_ed: Option<queue_glue::QueueEdSlot>,
    /// Story 162 (FR-110): tareas por proyecto cacheadas por clave de raíz (`project_key`), confianza de sesión y diálogo de ejecución.
    project_tasks: HashMap<String, tasks_glue::ProjectTasks>,
    session_trust: agm_core::tasks::TrustBook,
    task_run: Option<tasks_glue::TaskRunSlot>,
    pending_tasks: HashMap<gpui::EntityId, agm_core::tasks::Task>,
    /// Story 163 (FR-111): modales de guardar y aplicar plantillas de layout.
    layout_save: Option<layout_glue::LayoutSaveSlot>,
    layout_apply: Option<layout_glue::LayoutApplySlot>,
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
    monitor: Option<monitor::Monitor>,
    monitor_preferences: monitor::Preferences,
    /// Última visibilidad efectiva del Panel (`panel_active && !overlay_view()`): evita consultas `fg` repetidas si no cambia.
    panel_was_visible: bool,
    /// Generación de la consulta puntual de procesos en primer plano (`self.cfg.fg`) para el Panel.
    fg_gen: u64,
    /// Story 64 (S122): la vista especial «Uso de IA y trabajo» está abierta sobre el área principal (tiene prioridad sobre el
    /// Panel y los proyectos; Esc o cualquier cambio de pestaña vuelve). La entidad se crea al abrir por primera vez.
    usage_active: bool,
    usage: Option<Entity<UsageView>>,
    _usage_sub: Option<Subscription>,
    /// Story 67 (FR-49, S128): la vista especial del manual de usuario está abierta sobre el área principal (prioridad sobre el
    /// Panel, la vista de uso y los proyectos; Esc, × o cualquier cambio de pestaña vuelven). La entidad se crea al abrir por primera
    /// vez y se reutiliza (reabrir no duplica). `manual_prev` = quién tenía el foco al abrirla. No se persiste.
    manual_active: bool,
    manual: Option<Entity<ManualView>>,
    _manual_sub: Option<Subscription>,
    manual_prev: Restore,
    /// Story 104 (FR-83): la vista especial «Ajustes» está abierta (mismo patrón que el manual; no se persiste).
    settings_active: bool,
    settings: Option<Entity<SettingsView>>,
    _settings_sub: Option<Subscription>,
    settings_prev: Restore,
    /// Story 140 (FR-96): el panel «Buscar» (Ctrl+Shift+F). La entidad se conserva al cerrar (reabrir muestra lo último);
    /// `search_root` = raíz de esa búsqueda (otra raíz la vacía).
    search_active: bool,
    search: Option<Entity<SearchView>>,
    _search_sub: Option<Subscription>,
    search_prev: Restore,
    search_root: Option<Root>,
    /// Al abrir, el campo de texto toma el foco con su contenido seleccionado (se aplica en el siguiente pintado).
    search_focus_query: bool,
    /// Desplegable «Ayuda» abierto (story 67); nunca a la vez que el de «Archivo».
    help_menu: Option<HelpMenu>,
    /// Story 115 (FR-91): edición en línea del nombre de una pestaña o terminal, y menú contextual de la pestaña.
    rename: Option<rename::Rename>,
    /// La caja de edicion debe tomar el foco en el proximo render (D1 QA 115: `activate` deja `focus_pending` y lo pisaba).
    rename_focus: bool,
    tab_menu: Option<rename::TabMenu>,
    /// Driver del modelo de sesiones (se crea en `go_live`, tras el primer frame) y lo último que emitió.
    panel_driver: Option<PanelDriver>,
    /// Pares (proyecto, terminal) que el driver ya conoce. Solo duran mientras se ve el diálogo.
    codex_approvals: Vec<(String, String)>,
    /// Sesiones tmux validadas con evidencia de fin para el Panel.
    codex_done: Vec<String>,
    panel_rx: Option<std::sync::mpsc::Receiver<Event>>,
    snapshot: Option<Snapshot>,
    conversation_check_running: bool,
    conversation_check_pending: bool,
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
    /// Los saltos y las restauraciones de foco aplazados caducan ante otra navegación.
    focus_gen: u64,
    attention_after: Option<(agm_core::claude::AgentId, String)>,
    /// Resultado de casar una sesión de Claude con su panel (generación, proyecto, panel).
    focus_tx: std::sync::mpsc::Sender<(u64, String, Option<String>)>,
    focus_rx: std::sync::mpsc::Receiver<(u64, String, Option<String>)>,
    /// Avisos de Windows (story 31): deduplicación, anfitrión WinRT y si la ventana tiene el foco (evento, sin sondeo).
    notifier: Notifier,
    toasts: Option<ToastHost>,
    /// Banda de helper ausente/antiguo (story 110).
    helper_ui: helper_glue::HelperUi,
    /// Stories 111 y 176: consulta compartida entre el cuadro de agentes y «Copiar información».
    diag_ui: diag_glue::DiagUi,
    window_active: bool,
    /// Desplegable «Archivo» abierto (story 44, FR-29/30, S70).
    file_menu: Option<FileMenu>,
    /// Story 52 (FR-37, §10.1 3b): guard del selector nativo de carpeta, en un CAMPO (no en el futuro) para poder soltarlo
    /// por tope de tiempo o con «Recuperar terminal» si el selector queda oculto o no responde. `pick_gen` identifica el selector vigente.
    pick_guard: Option<ModalGuard>,
    pick_gen: u64,
    /// Story 94 (FR-71, R65): aperturas de proyecto en curso (pestañas «abriendo…» o con error). No son pestañas de `ws`
    /// hasta que llega el sondeo; `opening_view` = la que ocupa el área principal.
    openings: Openings,
    opening_view: Option<u64>,
    opening_files: HashMap<u64, Vec<String>>,
    /// `--open` pendientes de lanzar (se abren en el primer render posterior a `go_live`, ya con la ventana visible).
    start_open: Vec<String>,
    /// Story 95 (FR-74 b): planificador del arranque escalonado y deadline del único temporizador armado (solo con cola).
    start_q: start_queue::StartQueue,
    start_timer: Option<std::time::Instant>,
}

/// Tope del `ModalGuard` del selector nativo de carpeta (story 52).
const PICK_GUARD_MAX: std::time::Duration = std::time::Duration::from_secs(60);

/// Tope de una apertura de proyecto (story 94): por encima del timeout de 10 s del sondeo de WSL; cubre un sondeo colgado.
const OPEN_MAX: std::time::Duration = std::time::Duration::from_secs(15);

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
    /// Fila resaltada (0 = manual; 1 = «Actualizar helper»; 2 = «Instalar hooks»; story 110).
    sel: usize,
    _guard: ModalGuard,
}

/// Diálogo de confirmación al cerrar una pestaña con un proceso distinto del shell en primer plano.
struct CloseConfirm {
    /// Solo se descartan estas revisiones, y únicamente si se confirma el cierre.
    discarded: Vec<PendingFile>,
    session: String,
    project: String,
    /// Sesiones de terminal que se terminarían (todos los paneles).
    sessions: usize,
    /// Programas en primer plano (uno por panel que no está en el shell).
    procs: Vec<String>,
    /// Si se va a cerrar un agente, avisar del turno en curso e indicar dónde elegir conversación.
    agent_active: bool,
    /// No se pudo comprobar qué corre: se pregunta por precaución.
    unknown: bool,
    dont_ask: bool,
    /// Variante «terminal» (story 42): cierra solo este panel (id y etiqueta visible) en vez de toda la pestaña.
    pane: Option<(agm_core::layout::PaneId, String)>,
    /// Control con el foco: 0 Cancelar (inicial), 1 casilla «no preguntar», 2 casilla «conservar cola», 3 confirmar.
    focus: usize,
    /// Mostrar la casilla «No volver a preguntar» (oculta si solo se pregunta por conservar la cola).
    ask_dont_ask: bool,
    /// Sesiones de agente (`session_id`) con cola afectada por este cierre (story 165, AC4).
    queue_sessions: Vec<String>,
    /// Total de prompts en esas colas.
    queue_items: usize,
    /// AC4: conservar la cola al cerrar (`CloseAction::Keep`) en lugar de descartarla.
    keep_queue: bool,
    _guard: ModalGuard,
}

/// Paleta abierta: la vista (consulta, índice, resultados), la pestaña a la que pertenece y lo que la mantiene viva.
/// Soltar el slot (Esc, Enter, cambio/cierre de pestaña, destrucción de la vista) suelta su `ModalGuard`: el terminal
/// vuelve a recibir texto y se retira el receptor del texto desviado.
/// Qué ocupó el área principal en el último fotograma: al cambiar se dispara `view_motion`.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum BodyKey {
    Search,
    Settings,
    Manual,
    Usage,
    Panel,
    Opening(u64),
    Tab(String),
    Empty,
}

#[derive(Clone, PartialEq)]
pub(super) enum BodyFocus {
    Tree,
    Pane(agm_core::layout::PaneId),
}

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

/// Título de la pestaña: el nombre que le dio el usuario (story 115) o el del proyecto (nunca el sufijo de la sesión: al cerrar el panel 0 la sesión de la
/// pestaña pasa a ser la de otro panel y el título no debe cambiar; QA 09 obs. 2).
fn title(t: &Tab) -> String {
    agm_core::names::tab_title(&t.project, t.name.as_deref()).to_string()
}

impl WorkspaceView {
    pub fn new(mut cfg: WorkspaceConfig, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut ws = std::mem::take(&mut cfg.ws);
        let start_open = std::mem::take(&mut cfg.open_on_start);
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
                this.close_remote(false, cx);
                this.save_now();
                // Story 44 (QA 43 D2): el hilo de guardado de `folders.json` se vacía antes de cerrar (última apertura incluida).
                if let Some(f) = &this.cfg.folders {
                    f.flush();
                }
                if let Some(l) = &this.cfg.library {
                    l.flush(); // story 156: la biblioteca de plantillas llega a disco antes de cerrar
                }
                if let Some(q) = &this.cfg.queues {
                    q.flush(); // story 165: las colas de prompts llegan a disco antes de cerrar
                }
                if let Some(tt) = &this.cfg.tasks_trust {
                    tt.flush(); // story 162: la confianza de tareas llega a disco antes de cerrar
                }
                (this.cfg.flush)(); // state.json: guardado final garantizado (tope 2 s)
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
        // Una ventana visible en otro monitor sigue actualizándose aunque no tenga el foco.
        cx.observe_window_visibility(window, |this, _, window, cx| {
            if !window.is_visible() {
                this.release_monitor_focus(window, cx);
                if let Some(monitor) = &mut this.monitor {
                    monitor.pause();
                }
            }
            if this.monitor.is_some() {
                cx.notify();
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
        let queue_warn = cfg
            .queues
            .as_ref()
            .and_then(|q| q.warning())
            .map(str::to_string);
        if let Some(w) = &queue_warn {
            (cfg.log)(format!("cola: {w}"));
        }
        let queues = queue_glue::QueueBackend::from_opt(cfg.queues.clone());
        let ease = cx.theme().motion.ease_out;
        let tree_motion = crate::motion::Motion::new(if tree_visible { 1.0 } else { 0.0 }, ease);
        let view_motion = crate::motion::Motion::new(1.0, ease);
        let menu_motion = crate::motion::Motion::new(1.0, ease);
        let last_body_key = ws
            .tabs
            .get(ws.active)
            .map(|t| BodyKey::Tab(t.session.clone()))
            .unwrap_or(BodyKey::Empty);
        WorkspaceView {
            window: window.window_handle(),
            ws,
            views,
            cfg,
            focus_pending: true,
            restore: Restore::Terminal,
            prev_focus: Restore::Terminal,
            live: false,
            notice: queue_warn,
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
            tree_motion,
            tree_focus_watch: None,
            focus_motion: crate::motion::Selection::new(),
            tab_motion: crate::motion::Selection::new(),
            view_motion,
            last_body_key,
            menu_motion,
            viewers: HashMap::new(),
            viewer_maximized: HashSet::new(),
            palette: None,
            history: None,
            git_review: None,
            android: android::Android::default(),
            bridge: Default::default(),
            sharing: Default::default(),
            remote: None,
            ask: None,
            queues,
            panel_checked: HashSet::new(),
            pane_sessions: HashMap::new(),
            send_to: None,
            prompt_drafts: queue_glue::PromptDrafts::default(),
            queue_destinations: HashMap::new(),
            queue_ed: None,
            project_tasks: HashMap::new(),
            session_trust: agm_core::tasks::TrustBook::default(),
            task_run: None,
            pending_tasks: HashMap::new(),
            layout_save: None,
            layout_apply: None,
            win,
            save_gen: 0,
            gate,
            confirm: None,
            checking: false,
            scale: window.scale_factor(),
            sep_drag: None,
            div_drag: None,
            panel_active: false,
            monitor: None,
            monitor_preferences: monitor::Preferences::default(),
            panel_was_visible: false,
            fg_gen: 0,
            usage_active: false,
            usage: None,
            _usage_sub: None,
            manual_active: false,
            manual: None,
            _manual_sub: None,
            manual_prev: Restore::Terminal,
            settings_active: false,
            settings: None,
            _settings_sub: None,
            settings_prev: Restore::Terminal,
            search_active: false,
            search: None,
            _search_sub: None,
            search_prev: Restore::Terminal,
            search_root: None,
            search_focus_query: false,
            help_menu: None,
            rename: None,
            rename_focus: false,
            tab_menu: None,
            panel_driver: None,
            codex_approvals: Vec::new(),
            codex_done: Vec::new(),
            panel_rx: None,
            snapshot: None,
            conversation_check_running: false,
            conversation_check_pending: false,
            panel_status: PanelStatus {
                link: Link::Connecting,
                hooks: HooksState::Unknown,
                agents: Default::default(),
            },
            panel_sel: None,
            panel_scroll: panel_view::PanelScroll::new(cx),
            proj_info: HashMap::new(),
            info_tx,
            info_rx,
            panel_notify: None,
            focus_gen: 0,
            attention_after: None,
            focus_tx,
            focus_rx,
            notifier: Notifier::new(),
            toasts: None,
            helper_ui: Default::default(),
            diag_ui: Default::default(),
            window_active: window.is_window_active(),
            file_menu: None,
            pick_guard: None,
            pick_gen: 0,
            openings: Openings::default(),
            opening_view: None,
            opening_files: HashMap::new(),
            start_open,
            start_q: start_queue::StartQueue::from_env(),
            start_timer: None,
        }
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
