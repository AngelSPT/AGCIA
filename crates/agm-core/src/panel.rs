//! Story 28 (FR-12, architecture §8.2): modelo de estado de las sesiones de Claude, backend del panel. Datos puros y
//! deterministas (el reloj entra siempre como `now_ms`, milisegundos desde la época): sin hilos, sin UI, sin helper.
//!
//! - [`SessionBook`] guarda una [`Session`] por `session_id`, alimentada por eventos de hook ya interpretados
//!   (`claude::Parsed`, [`SessionBook::apply_hook`]) y por la reconciliación con `claude agents --json`
//!   ([`SessionBook::apply_agents`]). Nunca se raspa pantalla.
//! - Los hooks son la fuente de verdad del estado; el listado de agentes solo descubre sesiones sin hooks, revive/retira
//!   las que ya no existen y aporta nombre/pid/hora de inicio.
//! - Orden y duplicados: cada evento lleva el `seq` monótono del helper; para una sesión se descarta todo `seq` menor o
//!   igual al último visto (duplicados y llegadas fuera de orden). [`SessionBook::on_connect`] reinicia esa memoria
//!   (el `seq` vuelve a 1 cuando arranca otro helper) y pide reconciliar.
//! - [`TurnEvidence`] permite a la cola observar un fin de turno aunque el panel siga en `Done`. Un turno ya cerrado
//!   con identificador explícito no vuelve a abrirse, cerrarse ni reclamar atención aunque el helper asigne otro `seq`.
//! - [`SessionBook::take_changed`] entrega el [`Snapshot`] que viaja en `monitor::Event::Sessions` solo cuando algo
//!   visible cambió (incremental); la UI no interpreta hooks.
//!
//! Tabla de transiciones (hook -> estado; «=» = sin cambio):
//!
//! | Evento | Efecto |
//! |---|---|
//! | `SessionStart` | sesión nueva/`Ended`/`Unknown` -> `Done`; si no, = (compactar/reanudar no pisa un `Working`) |
//! | `UserPromptSubmit` | -> `Working`, limpia `pending` |
//! | `PreToolUse` | -> `Working`; limpia `pending` si es la MISMA llamada (o el pendiente no tiene clave); otra llamada: = |
//! | `PermissionRequest` | -> `WaitingPermission`, `pending = {tool, resumen, seq}` |
//! | `PostToolUse`/`PostToolUseFailure` | misma llamada que el pendiente: limpia y vuelve a `Working`; sin pendiente: `Unknown` -> `Working`, el resto = |
//! | `Notification idle_prompt` | = (decisión S44: tras un `Stop` la sesión sigue `Done`; solo actualiza `last_event`) |
//! | `Notification` de solicitud de entrada | `Working`/`Done`/`Unknown`/`WaitingInput` -> `WaitingInput` |
//! | `Notification permission_prompt` y demás | = (el `PermissionRequest` es la señal autoritativa; la notificación puede llegar tras la respuesta) |
//! | `Stop` | -> `Done`, limpia `pending` y `detail` |
//! | `StopFailure` | -> `Error` (`detail` = mensaje), limpia `pending` |
//! | `SessionEnd` | -> `Ended` (causa: hook), limpia `pending`; solo `SessionStart`/`UserPromptSubmit` la reviven |
//! | evento desconocido | = (no crea sesiones) |
//!
//! Reconciliación con `claude agents --json` (`status`: `busy` = trabajando, `waiting` = diálogo de permiso abierto,
//! `idle` = reposo). Claude NO emite hook alguno al denegar un permiso en el TUI (o cerrar el diálogo con Esc) ni al
//! interrumpir un turno con Ctrl-C, así que para una sesión con hooks el listado corrige lo que los hooks ya no pueden:
//!
//! | Modelo (sesión con hooks) | Listado | Efecto |
//! |---|---|---|
//! | `WaitingPermission`/`Working`, ≥ 10 s desde `last_event_ms` | `idle` | -> `Done`, limpia `pending`, `detail = «reconciliado»` |
//! | `WaitingPermission`/`Working`, < 10 s desde el último evento | `idle` | = (margen frente a la carrera con el siguiente hook) |
//! | `Working` sin `pending` | `waiting` | -> `WaitingPermission` sin `pending` (no hay datos; el siguiente `PreToolUse`/`PostToolUse`/`Stop` lo resuelve) |
//! | cualquiera | `busy` | = |
//!
//! Política de sondeo «por eventos» (S51): ver [`SessionBook::reconcile_due`]. Con el Panel visible y una sesión `Working`/`WaitingPermission`
//! la reconciliación se pide cada 30 s; con el Panel oculto y en reposo, nunca.
use crate::agents::{fg_agent, fg_session_id, FG_SESSION_PREFIX};
use crate::claude::{AgentId, AgentSession, AgentState, Kind, Parsed};
use crate::model::to_wsl;
use crate::sessions::PaneProc;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Una sesión `Ended` se purga a los 10 minutos de terminar.
pub const PURGE_ENDED_MS: u64 = 10 * 60_000;
/// Cadencia de la reconciliación con el Panel visible y alguna sesión activa (`Working`/`WaitingPermission`/`WaitingInput`).
pub const RECONCILE_EVERY_MS: u64 = 30_000;
/// Margen desde el último evento antes de dar por atascada una sesión que el listado declara `idle`.
pub const STUCK_GRACE_MS: u64 = 10_000;
/// Una sesión ausente del listado y sin eventos durante este tiempo pasa a `Ended`.
pub const ABSENT_GRACE_MS: u64 = 120_000;
/// Longitud máxima del resumen de la herramienta/comando pendiente.
pub const SUMMARY_MAX: usize = 200;
/// Story 30: tiempo que el hook `PermissionRequest` espera una decisión (55 s, `agm-helper::hook::WAIT_MS`). Pasado ese plazo la
/// petición ya no se puede decidir desde la bandeja («responde en el terminal»).
pub const PERMISSION_WAIT_MS: u64 = 55_000;
/// Story 45 (S77, FR-34): una sesión en `WaitingPermission` sin ningún hook nuevo durante este tiempo ya no se da por esperando permiso:
/// pasa a `Unknown` («sin confirmar») y el listado de agentes no la repromueve (solo un hook nuevo). Plazo ÚNICO, no periódico.
pub const PERMISSION_STALE_MS: u64 = 120_000;
/// `detail` de una sesión degradada por [`PERMISSION_STALE_MS`] (la UI lo muestra junto al estado).
pub const STALE_DETAIL: &str = "sin confirmar";
/// Cota por sesión. Al agotarla se sigue pintando el estado y las entregas requieren revisión.
const MAX_CLOSED_TURNS: usize = 4096;
const MAX_CLOSED_REQUESTS: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SessionState {
    Working,
    WaitingPermission,
    WaitingInput,
    Done,
    Error,
    Ended,
    /// Sin estado conocido (el listado de agentes no declara uno que entendamos).
    Unknown,
}

impl SessionState {
    /// Prioridad común para el indicador del Panel, los avisos y el recorrido de pendientes.
    pub(crate) const ATTENTION: [Self; 3] =
        [Self::WaitingPermission, Self::Error, Self::WaitingInput];

    /// Urgencia para el estado del proyecto: permiso > error > espera > trabajando > (desconocido) > terminado.
    pub fn rank(self) -> u8 {
        match self {
            SessionState::WaitingPermission => 6,
            SessionState::Error => 5,
            SessionState::WaitingInput => 4,
            SessionState::Working => 3,
            SessionState::Unknown => 2,
            SessionState::Done => 1,
            SessionState::Ended => 0,
        }
    }
}

impl SessionState {
    /// Glifo estático de 12 px (UX §5, maqueta `Panel`): el color nunca va solo (glifo + texto + color).
    pub fn glyph(self) -> &'static str {
        match self {
            SessionState::Working => "◐",
            SessionState::WaitingPermission => "◆",
            SessionState::WaitingInput => "○",
            SessionState::Done => "✓",
            SessionState::Error => "✕",
            SessionState::Ended => "–",
            SessionState::Unknown => "?",
        }
    }
    /// Etiqueta de una sesión (singular, capitalizada) de la fila de la tarjeta.
    pub fn label(self) -> &'static str {
        match self {
            SessionState::Working => "Trabajando",
            SessionState::WaitingPermission => "Permiso",
            SessionState::WaitingInput => "Espera",
            SessionState::Done => "Terminado",
            SessionState::Error => "Error",
            SessionState::Ended => "Cerrada",
            SessionState::Unknown => "Desconocido",
        }
    }
    /// Texto del contador de la cabecera del panel y de la barra de estado: «1 esperando permiso», «2 trabajando»…
    pub fn count_label(self, n: usize) -> String {
        let s = match self {
            SessionState::Working => "trabajando".to_string(),
            SessionState::WaitingPermission => "esperando permiso".to_string(),
            SessionState::WaitingInput => "en espera".to_string(),
            SessionState::Done => if n == 1 { "terminada" } else { "terminadas" }.to_string(),
            SessionState::Error => if n == 1 { "error" } else { "errores" }.to_string(),
            SessionState::Ended => if n == 1 { "cerrada" } else { "cerradas" }.to_string(),
            SessionState::Unknown => if n == 1 {
                "desconocida"
            } else {
                "desconocidas"
            }
            .to_string(),
        };
        format!("{n} {s}")
    }
}

/// De dónde salió la sesión.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Se ha visto al menos un evento de hook.
    Hooks,
    /// Solo la conoce `claude agents --json` (sin hooks: hooks no instalados o app abierta después).
    Reconciled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndCause {
    Hook,
    Reconcile,
}

/// Herramienta/permiso pendiente de respuesta (lo que muestra la tarjeta y lo que decide la bandeja de la 30).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub tool: String,
    /// Comando (`Bash`), ruta (`Edit`/`Write`/`Read`), URL (`WebFetch`)…, recortado a [`SUMMARY_MAX`].
    pub summary: String,
    pub requested_ms: u64,
    /// `seq` del `HookEvent` (para `hook_decide`); 0 si se desconoce.
    pub seq: u64,
    /// Generación del helper que emitió el evento (`HelperPool`): un `seq` solo vale en el helper que lo asignó; tras una reconexión
    /// el `seq` vuelve a empezar y decidir con él respondería OTRA petición (story 30).
    pub gen: usize,
    /// La bandeja ya no puede decidirla: pasaron [`PERMISSION_WAIT_MS`], el helper cambió o el envío falló. Se muestra «Responde en el
    /// terminal»; el diálogo de `claude` sigue vivo. Nunca se decide por defecto ni por tiempo agotado.
    pub expired: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub session_id: String,
    pub agent: AgentId,
    pub cwd: String,
    /// El cwd de `apply_fg_with_cwds` tiene prioridad sobre la pestaña de la terminal.
    fg_explicit_cwd: bool,
    /// `ProjectRoot::id` al que pertenece; `None` = sesión «externa» (S8).
    pub project: Option<String>,
    pub state: SessionState,
    /// Hora absoluta (ms de época) en que entró en `state` (S35: «trabajando desde 18:42»).
    pub since_ms: u64,
    pub pending: Option<Pending>,
    /// Nombre del último evento de hook recibido (vacío si solo viene del listado) y cuándo.
    pub last_event: String,
    pub last_event_ms: u64,
    /// Última señal de vida (evento o aparición en el listado).
    pub last_seen_ms: u64,
    pub source: Source,
    pub end_cause: Option<EndCause>,
    pub name: Option<String>,
    pub pid: Option<u32>,
    pub started_at_ms: Option<u64>,
    pub model: Option<String>,
    pub permission_mode: Option<String>,
    /// Mensaje del `StopFailure` / motivo del `SessionEnd`.
    pub detail: Option<String>,
    /// Story 151 (S326): ruta del transcript según el último hook que la trajo (Linux, la da `claude`).
    pub transcript: Option<String>,
    /// Tokens de contexto de la última línea `assistant` del transcript (`None` = «n/d»: helper antiguo, transcript ilegible o aún sin pedir).
    pub ctx_tokens: Option<u64>,
    /// Ventana de contexto del modelo ([`ctx_window`]); `None` = desconocida (se muestran solo los tokens).
    pub ctx_window: Option<u64>,
    /// Ventana explícita recibida en un evento de hook (`model_context_window` / `context_window`), si la hubo.
    explicit_window: Option<u64>,
    /// Story 152: el último refresco falló (`busy`/timeout/ilegible) y `ctx_tokens` es el último valor válido, ya antiguo.
    pub ctx_stale: bool,
    last_seq: u64,
    turn: TurnEvidence,
    /// Huellas de turnos cerrados. Duran lo que la sesión, incluso si el helper se reconecta.
    closed_turns: HashSet<[u8; 32]>,
    pending_key: Option<String>,
    /// Identificadores explícitos de preguntas y permisos. Nunca se compara la entrada de la herramienta.
    request_id: Option<[u8; 32]>,
    closed_requests: HashSet<[u8; 32]>,
    /// El estado actual (`WaitingInput`) lo fijó el listado de agentes (`waitingFor`), no un hook: solo el listado puede
    /// sacarlo de ahí cuando el usuario lo resuelve en el TUI sin que Claude emita hook (Esc en `AskUserQuestion`).
    from_listing: bool,
    /// Story 45: el «Permiso» caducó sin hook (`PERMISSION_STALE_MS`); mientras sea `true` el listado no vuelve a promover la sesión a
    /// `WaitingPermission`. Un hook nuevo lo limpia.
    stale: bool,
    /// Story 45: hooks aceptados hasta ahora (monótono, ignora el reloj). `dismiss` guarda su valor; la fila vuelve con uno posterior.
    events: u64,
    dismissed_at: Option<u64>,
}

/// Raíz de un proyecto (pestaña) a efectos de mapeo; `path` puede ser `/mnt/c/x`, `C:\x` o `\\wsl.localhost\..`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRoot {
    pub id: String,
    pub path: String,
}

/// Último inicio o fin de turno observado en los hooks. No se persiste ni contiene texto de la conversación.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TurnEvidence {
    /// La secuencia solo es comparable dentro de la misma conexión al helper.
    pub epoch: u64,
    /// Cero si aún no hay un evento ordenable. No avanza con herramientas ni con la reconciliación.
    pub seq: u64,
    pub started: bool,
    pub turn_id: Option<[u8; 32]>,
    pub prompt: Option<[u8; 32]>,
}

/// Mismos saltos de línea que en el envío por PTY, sin el Intro final.
pub fn prompt_hash(text: &str) -> [u8; 32] {
    let text = text.trim_end_matches(['\r', '\n']);
    if text.contains('\r') {
        Sha256::digest(text.replace("\r\n", "\n").replace('\r', "\n")).into()
    } else {
        Sha256::digest(text).into()
    }
}

impl TurnEvidence {
    fn turn_key(p: &Parsed) -> Option<[u8; 32]> {
        p.turn_id().map(|id| Sha256::digest(id).into())
    }

    fn from_hook(p: &Parsed, epoch: u64) -> Option<Self> {
        let started = match p.kind {
            // OpenCode también llama UserPromptSubmit a busy, retry y permission.replied.
            Kind::UserPromptSubmit if p.agent != AgentId::OpenCode => true,
            Kind::Stop | Kind::StopFailure => false,
            _ => return None,
        };
        Some(Self {
            epoch,
            seq: p.seq,
            started,
            turn_id: Self::turn_key(p),
            prompt: p.input.prompt.as_deref().map(prompt_hash),
        })
    }
}

fn request_key(p: &Parsed) -> Option<[u8; 32]> {
    let id = match p.agent {
        AgentId::OpenCode => crate::opencode::permission_id(p)?,
        _ => p.input.tool_use_id.as_deref()?,
    };
    (!id.is_empty()).then(|| Sha256::digest(id).into())
}

/// Solo señales que piden entrada. El reposo y avisos como `input_submitted` no son preguntas.
fn asks_for_input(p: &Parsed) -> bool {
    matches!(
        p.input.notification_type.as_deref(),
        Some(
            "input"
                | "input_needed"
                | "input_required"
                | "needs_input"
                | "input_prompt"
                | "elicitation"
                | "elicitation_dialog"
        )
    )
}

/// Lo que la UI pinta de una sesión y la evidencia de turno que consume la cola.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionView {
    pub session_id: String,
    pub agent: AgentId,
    pub cwd: String,
    pub name: Option<String>,
    pub state: SessionState,
    pub turn: TurnEvidence,
    pub since_ms: u64,
    pub pending: Option<Pending>,
    pub external: bool,
    pub source: Source,
    pub permission_mode: Option<String>,
    pub detail: Option<String>,
    /// PID asociado a esta conversación, proveedor y carpeta. La UI vuelve a comprobarlo en tmux.
    pub pid: Option<u32>,
    /// Story 151 (FR-104): tokens de contexto y ventana (`None` = «n/d»). El coste es siempre «n/d» (S326: no existe en los datos).
    pub ctx_tokens: Option<u64>,
    pub ctx_window: Option<u64>,
    /// Story 152: `ctx_tokens` es el último valor válido de un refresco posterior fallido (se pinta como «antiguo», no «n/d»).
    pub ctx_stale: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectView {
    pub id: String,
    /// Estado de mayor prioridad entre sus sesiones vivas; `None` si no tiene ninguna.
    pub state: Option<SessionState>,
    /// Desde cuándo está el proyecto en ese estado (la sesión más antigua en él).
    pub since_ms: Option<u64>,
    /// Ordenadas por urgencia, luego por antigüedad.
    pub sessions: Vec<SessionView>,
}

impl SessionView {
    /// Estado para la cola. Una fila fg reconciliada de Codex sigue en Working
    /// aunque la evidencia visual de la terminal permita mostrarla en Done.
    pub fn queue_state(&self) -> SessionState {
        if self.state == SessionState::Done
            && self.agent == AgentId::Codex
            && self.source == Source::Reconciled
            && self.session_id.starts_with("fg:codex:")
        {
            SessionState::Working
        } else {
            self.state
        }
    }

    /// Una pregunta requiere una señal explícita del proveedor. El reposo se representa como `Done`.
    pub fn needs_attention(&self) -> bool {
        SessionState::ATTENTION.contains(&self.state)
    }

    /// Porcentaje de la ventana ocupado (0..=100+); `None` sin tokens o sin ventana.
    pub fn ctx_percent(&self) -> Option<u32> {
        let (t, w) = (self.ctx_tokens?, self.ctx_window?);
        (w > 0).then(|| (t.saturating_mul(100) / w).min(u32::MAX as u64) as u32)
    }
    /// Desde el 80 % la fila avisa (`theme.status.warn`, architecture §18.2).
    pub fn ctx_warn(&self) -> bool {
        self.ctx_percent().is_some_and(|p| p >= CTX_WARN_PERCENT)
    }
    /// Texto de contexto de la fila (story 152, FR-104): «75 %» con ventana, «150 mil tokens» sin ella, «n/d» sin dato.
    /// Un valor antiguo (refresco fallido) se conserva con el sufijo « (antiguo)». El aviso (≥ 80 %) lo añade la UI con glifo y color.
    pub fn ctx_label(&self) -> String {
        let base = match (self.ctx_percent(), self.ctx_tokens) {
            (Some(p), _) => format!("{p} %"),
            (None, Some(t)) => format!("{} tokens", crate::usage::fmt_tokens(t)),
            (None, None) => return "n/d".into(),
        };
        if self.ctx_stale {
            format!("{base} (antiguo)")
        } else {
            base
        }
    }
    /// `false` solo para `Ended` (no cuenta en los recuentos del encabezado).
    pub fn is_live(&self) -> bool {
        self.state != SessionState::Ended
    }
}

impl ProjectView {
    /// Sesiones no terminadas (las `Ended` siguen listadas hasta su purga, pero no se cuentan).
    pub fn live(&self) -> impl Iterator<Item = &SessionView> {
        self.sessions.iter().filter(|s| s.is_live())
    }
}

/// Estado completo del panel; `rev` crece con cada instantánea emitida.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub rev: u64,
    pub projects: Vec<ProjectView>,
    pub external: Vec<SessionView>,
}

impl Snapshot {
    /// Todas las sesiones no terminadas (proyectos + externas).
    pub fn live(&self) -> impl Iterator<Item = &SessionView> {
        self.projects
            .iter()
            .flat_map(|p| p.live())
            .chain(self.external.iter().filter(|s| s.is_live()))
    }

    /// Una fila por sesión, sin historial de eventos. A igual prioridad se conserva el orden
    /// de pestañas y, dentro de cada una, la antigüedad y el ID. Las externas van al final de cada grupo.
    pub fn attention(&self) -> impl Iterator<Item = &SessionView> {
        SessionState::ATTENTION
            .into_iter()
            .flat_map(move |state| self.live().filter(move |s| s.state == state))
    }

    /// Recorrido circular por identidad. Si la última sesión se resolvió o ya no existe,
    /// vuelve a la primera pendiente. La UI debe verificar el destino antes de cambiar el foco.
    pub fn next_attention(&self, after: Option<(AgentId, &str)>) -> Option<&SessionView> {
        let mut candidates = self.attention();
        let first = candidates.next()?;
        if let Some(key) = after {
            let mut previous = first;
            for current in candidates {
                if (previous.agent, previous.session_id.as_str()) == key {
                    return Some(current);
                }
                previous = current;
            }
        }
        Some(first)
    }
    /// Recuento de sesiones vivas en un estado (p. ej. «1 esperando permiso»); `Ended` nunca cuenta.
    pub fn count(&self, st: SessionState) -> usize {
        self.live().filter(|s| s.state == st).count()
    }
    /// Recuento de sesiones vivas («5 sesiones»).
    pub fn live_count(&self) -> usize {
        self.live().count()
    }
}

/// Story 151 (S326): ventana de contexto por defecto.
pub const CTX_WINDOW_DEFAULT: u64 = 200_000;
/// Ventana de contexto de modelos OpenAI/Codex (`gpt-5*` / `codex*`).
pub const CTX_WINDOW_CODEX: u64 = 400_000;
/// Story 151 (S326): ventana de los modelos con `[1m]` en su nombre.
pub const CTX_WINDOW_1M: u64 = 1_000_000;
/// Porcentaje de la ventana desde el que la fila usa el color de aviso.
pub const CTX_WARN_PERCENT: u32 = 80;
/// Tope de transcripts por petición `ctx` (`agm_proto::TRANSCRIPT_MAX_PATHS`).
const CTX_MAX_PATHS: usize = agm_proto::TRANSCRIPT_MAX_PATHS;

/// Story 151 (S326): ventana de contexto según el nombre de modelo: 1 M con `[1m]` o modelos Gemini,
/// 400 000 para `gpt-5*` / `codex*`, 200 000 para `o3*` / `o4*` / `gpt-4*` y resto; sin modelo, `None`.
pub fn ctx_window(model: Option<&str>) -> Option<u64> {
    let m = model?.trim();
    if m.is_empty() {
        return None;
    }
    let lo = m.to_ascii_lowercase();
    let base = lo.rsplit('/').next().unwrap_or(&lo);
    Some(if lo.contains("[1m]") || base.contains("gemini") {
        CTX_WINDOW_1M
    } else if base.starts_with("gpt-5") || base.contains("codex") {
        CTX_WINDOW_CODEX
    } else {
        // Incluye `o3*`, `o4*`, `gpt-4*` y modelos estándar de 200k.
        CTX_WINDOW_DEFAULT
    })
}

/// Resultado de `ctx` para una sesión (lo que el modelo necesita de `agm_proto::TranscriptCtx`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CtxSample {
    pub tokens: Option<u64>,
    pub model: Option<String>,
    pub window: Option<u64>,
}

#[derive(Debug, Default)]
pub struct SessionBook {
    /// Story 151: sesiones cuyo contexto hay que (re)pedir (`Stop`, `SessionStart`, Panel a visible). Sin plazo: solo eventos.
    ctx_want: std::collections::BTreeSet<String>,
    projects: Vec<ProjectRoot>,
    pane_projects: HashMap<String, String>,
    sessions: BTreeMap<String, Session>,
    /// Superposición efímera de diálogos Codex; no forma parte de las sesiones reales.
    codex_approvals: BTreeMap<String, Session>,
    /// Inicio de la evidencia visual de fin por fila fg de Codex.
    codex_done: HashMap<String, u64>,
    last_global_seq: Option<u64>,
    hook_epoch: u64,
    gap: bool,
    want_reconcile: bool,
    last_reconcile_ms: Option<u64>,
    /// La pestaña «Panel» está visible (S51): solo entonces hay sondeo periódico.
    panel_visible: bool,
    rev: u64,
    emitted: Option<(Vec<ProjectView>, Vec<SessionView>)>,
    dropped: u64,
}

/// Clave de comparación de rutas: Linux normalizado; las de unidad Windows (`/mnt/<x>/…`) sin distinguir mayúsculas.
/// No se resuelven symlinks. `None` si la ruta no es absoluta/válida.
fn path_key(p: &str) -> Option<String> {
    let w = collapse_dots(&to_wsl("", p)?);
    let drive = w.strip_prefix("/mnt/").is_some_and(|r| {
        let d = r.split('/').next().unwrap_or("");
        d.len() == 1 && d.chars().all(|c| c.is_ascii_alphabetic())
    });
    Some(if drive { w.to_lowercase() } else { w })
}

/// Colapsa `.` y `..` de una ruta absoluta Linux (léxicamente; sin resolver symlinks). `..` en la raíz se queda en ella.
fn collapse_dots(p: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for c in p.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    format!("/{}", out.join("/"))
}

fn within(key: &str, root: &str) -> bool {
    root == "/" || key == root || key.strip_prefix(root).is_some_and(|r| r.starts_with('/'))
}

/// Comprueba la pertenencia a una raíz concreta con las mismas reglas léxicas que el Panel.
/// Si dos pestañas comparten raíz, ambas coinciden y hay que resolver la sesión por identidad.
pub fn in_project(cwd: &str, root: &str) -> bool {
    matches!((path_key(cwd), path_key(root)), (Some(cwd), Some(root)) if within(&cwd, &root))
}

fn clip(s: &str) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= SUMMARY_MAX {
        one
    } else {
        let mut t: String = one.chars().take(SUMMARY_MAX - 1).collect();
        t.push('…');
        t
    }
}

/// Resumen legible de la herramienta pendiente.
fn summarize(tool: &str, input: Option<&Value>) -> String {
    let get = |k: &str| {
        input
            .and_then(|i| i.get(k))
            .and_then(Value::as_str)
            .map(clip)
    };
    let by_tool = match tool {
        "Bash" => get("command"),
        "Edit" | "Write" | "Read" | "MultiEdit" | "NotebookEdit" => {
            get("file_path").or_else(|| get("notebook_path"))
        }
        "WebFetch" => get("url"),
        "WebSearch" => get("query"),
        _ => None,
    };
    by_tool
        .or_else(|| get("command"))
        .or_else(|| get("file_path"))
        .or_else(|| {
            input
                .and_then(Value::as_object)
                .and_then(|o| o.values().find_map(Value::as_str))
                .map(clip)
        })
        .unwrap_or_default()
}

impl Session {
    fn new(id: &str, cwd: &str, now: u64, epoch: u64) -> Self {
        Session {
            session_id: id.to_string(),
            agent: AgentId::Claude,
            cwd: cwd.to_string(),
            fg_explicit_cwd: false,
            project: None,
            state: SessionState::Unknown,
            since_ms: now,
            pending: None,
            last_event: String::new(),
            last_event_ms: now,
            last_seen_ms: now,
            source: Source::Hooks,
            end_cause: None,
            name: None,
            pid: None,
            started_at_ms: None,
            model: None,
            permission_mode: None,
            detail: None,
            transcript: None,
            ctx_tokens: None,
            ctx_window: None,
            explicit_window: None,
            ctx_stale: false,
            last_seq: 0,
            turn: TurnEvidence {
                epoch,
                ..Default::default()
            },
            closed_turns: HashSet::new(),
            pending_key: None,
            request_id: None,
            closed_requests: HashSet::new(),
            from_listing: false,
            stale: false,
            events: 0,
            dismissed_at: None,
        }
    }
    /// ¿Oculta por «Descartar» (sin hooks posteriores)?
    fn hidden(&self) -> bool {
        self.dismissed_at.is_some_and(|d| self.events <= d)
    }
    fn accepts_codex_done(&self) -> bool {
        self.agent == AgentId::Codex
            && self.source == Source::Reconciled
            && self.state == SessionState::Working
    }
    fn enter(&mut self, st: SessionState, now: u64) {
        if self.state != st {
            self.set_request(None);
            self.state = st;
            self.since_ms = now;
            if st != SessionState::Unknown && self.detail.as_deref() == Some(STALE_DETAIL) {
                self.detail = None;
            }
        }
        if st != SessionState::Ended {
            self.end_cause = None;
        }
    }
    fn set_request(&mut self, id: Option<[u8; 32]>) {
        if id != self.request_id {
            self.remember_closed(self.request_id);
        }
        self.request_id = id;
    }
    fn remember_closed(&mut self, id: Option<[u8; 32]>) {
        if self.closed_requests.len() < MAX_CLOSED_REQUESTS {
            self.closed_requests.extend(id);
        }
    }
    fn clear_pending(&mut self) {
        self.pending = None;
        self.pending_key = None;
    }
    fn stale_turn(&self, next: TurnEvidence) -> bool {
        let Some(id) = next.turn_id else {
            return false;
        };
        if self.closed_turns.contains(&id) {
            return true;
        }
        // Si hay un turno abierto, ignorar otro inicio del mismo y los cierres ajenos.
        self.turn.started
            && self.turn.turn_id.is_some_and(
                |open| {
                    if next.started {
                        open == id
                    } else {
                        open != id
                    }
                },
            )
    }
    fn record_turn(&mut self, next: TurnEvidence) {
        if self.closed_turns.len() < MAX_CLOSED_TURNS {
            if self.turn.started {
                self.closed_turns.extend(self.turn.turn_id);
            }
            if !next.started {
                self.closed_turns.extend(next.turn_id);
            }
        }
        self.turn = next;
    }
    fn view(&self) -> SessionView {
        // No expulsar identificadores ni dar por nuevo un turno que ya no podemos distinguir.
        // Cambiar de época invalida también el recibo que estuviera en curso al llegar al límite.
        let turn = if self.closed_turns.len() >= MAX_CLOSED_TURNS {
            TurnEvidence {
                epoch: u64::MAX,
                prompt: None,
                turn_id: None,
                ..self.turn
            }
        } else {
            self.turn
        };
        SessionView {
            session_id: self.session_id.clone(),
            agent: self.agent,
            cwd: self.cwd.clone(),
            name: self.name.clone(),
            state: self.state,
            turn,
            since_ms: self.since_ms,
            pending: self.pending.clone(),
            external: self.project.is_none(),
            source: self.source,
            permission_mode: self.permission_mode.clone(),
            detail: self.detail.clone(),
            pid: self.pid,
            ctx_tokens: self.ctx_tokens,
            ctx_window: self.ctx_window,
            ctx_stale: self.ctx_stale,
        }
    }
}

impl SessionBook {
    pub fn new() -> Self {
        Self::default()
    }

    /// Fija las raíces de proyecto (pestañas abiertas) y vuelve a mapear todas las sesiones.
    pub fn set_projects(&mut self, projects: Vec<ProjectRoot>) {
        self.set_projects_with_panes(projects, HashMap::new());
    }

    /// Fija también el proyecto propietario de cada sesión de terminal tmux.
    pub fn set_projects_with_panes(
        &mut self,
        projects: Vec<ProjectRoot>,
        pane_projects: HashMap<String, String>,
    ) {
        self.projects = projects;
        self.pane_projects = pane_projects;
        let map: Vec<_> = self
            .sessions
            .values()
            .map(|s| {
                if s.agent == AgentId::Codex && s.source == Source::Reconciled {
                    if let Some(pane) = s.session_id.strip_prefix("fg:codex:") {
                        let explicit_cwd = if s.fg_explicit_cwd { &s.cwd } else { "" };
                        let (cwd, project) = self.fg_location(s.agent, pane, explicit_cwd);
                        return (s.session_id.clone(), project, Some(cwd));
                    }
                }
                let p = self.project_of(&s.cwd).or_else(|| {
                    s.session_id
                        .starts_with(FG_SESSION_PREFIX)
                        .then(|| {
                            s.name
                                .as_deref()
                                .and_then(|n| self.project_for_pane(n))
                                .map(|r| r.id.clone())
                        })
                        .flatten()
                });
                (s.session_id.clone(), p, None)
            })
            .collect();
        for (id, p, cwd) in map {
            if let Some(s) = self.sessions.get_mut(&id) {
                s.project = p;
                if let Some(cwd) = cwd {
                    s.cwd = cwd;
                }
            }
        }
    }

    fn fg_location(
        &self,
        agent: AgentId,
        tmux_session: &str,
        explicit_cwd: &str,
    ) -> (String, Option<String>) {
        if !explicit_cwd.is_empty() {
            return (explicit_cwd.to_owned(), self.project_of(explicit_cwd));
        }
        if agent == AgentId::Codex {
            if let Some(root) = self
                .pane_projects
                .get(tmux_session)
                .and_then(|id| self.projects.iter().find(|r| r.id == *id))
            {
                return (root.path.clone(), Some(root.id.clone()));
            }
        }
        self.project_for_pane(tmux_session)
            .map(|r| {
                let project = self.project_of(&r.path).unwrap_or_else(|| r.id.clone());
                (r.path.clone(), Some(project))
            })
            .unwrap_or_default()
    }

    /// Busca el proyecto dueño de una sesión tmux (`id == tmux_session`, o `<slug>-<n>` único).
    fn project_for_pane(&self, tmux_session: &str) -> Option<&ProjectRoot> {
        if let Some(r) = self.projects.iter().find(|r| r.id == tmux_session) {
            return Some(r);
        }
        fn strip_num(s: &str) -> Option<&str> {
            let (slug, num) = s.rsplit_once('-')?;
            (!slug.is_empty() && !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit()))
                .then_some(slug)
        }
        let slug = strip_num(tmux_session)?;
        let mut matches = self
            .projects
            .iter()
            .filter(|r| r.id == slug || strip_num(&r.id) == Some(slug));
        let first = matches.next()?;
        matches.next().is_none().then_some(first)
    }

    /// Proyecto de un `cwd`: prefijo de ruta más largo sobre rutas normalizadas; `None` = externa.
    /// Con raíces idénticas gana la primera registrada.
    pub fn project_of(&self, cwd: &str) -> Option<String> {
        let k = path_key(cwd)?;
        let mut best: Option<(usize, &ProjectRoot)> = None;
        for r in &self.projects {
            let Some(rk) = path_key(&r.path) else {
                continue;
            };
            if within(&k, &rk) && best.is_none_or(|(l, _)| rk.len() > l) {
                best = Some((rk.len(), r));
            }
        }
        best.map(|(_, r)| r.id.clone())
    }

    pub fn get(&self, session_id: &str) -> Option<&Session> {
        self.sessions.get(session_id)
    }
    pub fn len(&self) -> usize {
        self.sessions.len()
    }
    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty()
    }
    /// Eventos descartados por no traer `session_id`.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Conexión (o reconexión) con el helper: su `seq` vuelve a empezar, así que se olvida el orden visto y se pide
    /// reconciliar de inmediato.
    pub fn on_connect(&mut self) {
        self.last_global_seq = None;
        self.hook_epoch += 1;
        self.gap = false;
        self.want_reconcile = true;
        for s in self.sessions.values_mut() {
            s.last_seq = 0;
            s.turn.epoch = self.hook_epoch;
            s.turn.seq = 0;
            if s.agent == AgentId::Codex {
                s.pid = None;
            }
        }
        self.invalidate_pending();
    }

    /// Alimenta el modelo con un evento de hook. Devuelve `false` si se descartó (sin `session_id`, duplicado, fuera de
    /// orden, evento desconocido de una sesión no vista, o tardío tras `SessionEnd`).
    pub fn apply_hook(&mut self, p: &Parsed, now: u64) -> bool {
        let id = p.input.session_id.trim().to_string();
        if p.agent == AgentId::Codex && p.input.codex_pid.is_none() {
            // Un aviso sin origen verificable invalida también cualquier otro hilo citado por
            // alias contradictorios. Ninguno puede conservar una asociación de un aviso anterior.
            for claimed in agm_proto::CODEX_SESSION_FIELDS
                .iter()
                .filter_map(|key| p.raw.get(*key)?.as_str())
                .chain(std::iter::once(id.as_str()))
            {
                if let Some(s) = self
                    .sessions
                    .get_mut(claimed)
                    .filter(|s| s.agent == AgentId::Codex)
                {
                    s.pid = None;
                }
            }
        }
        if id.is_empty() {
            self.dropped += 1;
            return false;
        }
        if p.seq != 0 {
            if self
                .last_global_seq
                .is_some_and(|l| p.seq > l.saturating_add(1))
            {
                self.gap = true; // hueco de eventos: reconciliar
            }
            self.last_global_seq = Some(self.last_global_seq.map_or(p.seq, |l| l.max(p.seq)));
        }
        let next = TurnEvidence::from_hook(p, self.hook_epoch);
        let request = request_key(p);
        let permission_reply =
            p.agent == AgentId::OpenCode && p.kind == Kind::UserPromptSubmit && request.is_some();
        let existing = self.sessions.get_mut(&id);
        let is_new = existing.as_ref().is_none_or(|s| s.agent != p.agent);
        if let Some(s) = existing {
            if p.agent == AgentId::Codex
                && s.agent == p.agent
                && (p.input.codex_pid != s.pid || p.input.cwd != s.cwd)
            {
                s.pid = None;
            }
            if p.seq != 0 && p.seq <= s.last_seq {
                return false; // duplicado o fuera de orden
            }
            // Un permiso o pregunta puede volver a llegar después del fin, incluso tras reconectar.
            let stale_request = (p.kind == Kind::PermissionRequest
                || p.kind == Kind::Notification && asks_for_input(p))
                && (TurnEvidence::turn_key(p).is_some_and(|id| s.closed_turns.contains(&id))
                    || request.is_some_and(|id| s.closed_requests.contains(&id)));
            let stale_reply = permission_reply
                && request.is_some_and(|id| {
                    s.closed_requests.contains(&id) || s.request_id.is_some_and(|open| open != id)
                });
            if !is_new && stale_reply {
                s.remember_closed(request);
            }
            if !is_new
                && (stale_request || stale_reply || next.is_some_and(|turn| s.stale_turn(turn)))
            {
                s.last_seq = s.last_seq.max(p.seq);
                return false;
            }
            let revives = matches!(p.kind, Kind::SessionStart | Kind::UserPromptSubmit);
            if !is_new
                && s.state == SessionState::Ended
                && s.end_cause == Some(EndCause::Hook)
                && !revives
            {
                return false; // evento tardío de una sesión ya terminada
            }
        }
        if is_new && matches!(p.kind, Kind::Unknown(_)) {
            return false;
        }
        let mut s = self
            .sessions
            .remove(&id)
            // El ID por sí solo no autoriza a heredar el estado ni los permisos de otro proveedor.
            .filter(|s| s.agent == p.agent)
            .unwrap_or_else(|| Session::new(&id, &p.input.cwd, now, self.hook_epoch));
        if let Some(turn) = next {
            s.record_turn(turn);
        }
        // Un id reutilizado o reanudado no demuestra que siga siendo el mismo proceso.
        if s.agent != p.agent
            || s.state == SessionState::Ended
            || matches!(p.kind, Kind::SessionStart | Kind::SessionEnd)
            || (!p.input.cwd.is_empty() && p.input.cwd != s.cwd)
        {
            s.pid = None;
        }
        if p.agent == AgentId::Codex && (is_new || s.agent == p.agent && s.cwd == p.input.cwd) {
            s.pid = p.input.codex_pid;
        }
        if !p.input.cwd.is_empty() && p.input.cwd != s.cwd {
            s.cwd = p.input.cwd.clone();
        }
        s.project = self.project_of(&s.cwd);
        if p.seq != 0 {
            s.last_seq = p.seq;
        }
        s.last_seen_ms = now;
        s.agent = p.agent;
        s.last_event = p
            .raw
            .get("hook_event_name")
            .or_else(|| p.raw.get("hookEventName"))
            .and_then(Value::as_str)
            .map_or_else(|| format!("{:?}", p.kind), str::to_string);
        s.last_event_ms = now;
        s.events += 1;
        s.stale = false; // un hook nuevo es señal de vida: el «Permiso» (si lo hay) vuelve a ser fiable
        s.source = Source::Hooks;
        let prev_state = s.state;
        if let Some(m) = &p.input.model {
            s.model = Some(m.clone());
        }
        if let Some(w) = p
            .raw
            .get("model_context_window")
            .or_else(|| p.raw.get("context_window"))
            .or_else(|| p.raw.pointer("/info/model_context_window"))
            .or_else(|| p.raw.pointer("/properties/context_window"))
            .and_then(Value::as_u64)
            .filter(|&w| w > 0)
        {
            s.explicit_window = Some(w);
        }
        if let Some(m) = &p.input.permission_mode {
            s.permission_mode = Some(m.clone());
        }
        if let Some(t) = p.input.transcript_path.as_deref().filter(|t| !t.is_empty()) {
            if s.transcript.as_deref() != Some(t) {
                s.transcript = Some(t.to_string());
            }
        }
        if matches!(
            p.agent,
            AgentId::Claude | AgentId::Antigravity | AgentId::Codex | AgentId::OpenCode
        ) && (matches!(p.kind, Kind::Stop | Kind::SessionStart)
            || (is_new && p.agent == AgentId::OpenCode && p.kind == Kind::UserPromptSubmit))
        {
            self.ctx_want.insert(id.clone());
        }
        use SessionState as St;
        match &p.kind {
            Kind::SessionStart => {
                if is_new || matches!(s.state, St::Ended | St::Unknown) {
                    s.enter(St::Done, now);
                    s.clear_pending();
                    s.detail = None;
                }
            }
            Kind::UserPromptSubmit => {
                if permission_reply {
                    // Al conectar, la respuesta puede ser la primera noticia de este permiso.
                    s.remember_closed(request);
                }
                s.enter(St::Working, now);
                s.clear_pending();
                s.detail = None;
            }
            Kind::PreToolUse => {
                if Self::resolves(&s, p) {
                    s.clear_pending();
                }
                if s.pending.is_none() {
                    s.enter(St::Working, now);
                }
            }
            Kind::PostToolUse | Kind::PostToolUseFailure => {
                if s.pending.is_some() {
                    if Self::resolves(&s, p) {
                        s.clear_pending();
                        s.enter(St::Working, now);
                    }
                } else if matches!(s.state, St::Unknown | St::WaitingPermission)
                    || (s.state == St::WaitingInput
                        && matches!(
                            p.input.tool_name.as_deref(),
                            Some("ask_question" | "AskUserQuestion")
                        )
                        && (s.request_id.is_none() || s.request_id == request))
                {
                    // La herramienta terminó. El diálogo de permiso o de la pregunta correspondiente ya se cerró.
                    s.enter(St::Working, now);
                }
            }
            Kind::PermissionRequest => {
                let tool = p.input.tool_name.clone().unwrap_or_default();
                s.pending = Some(Pending {
                    summary: summarize(&tool, p.input.tool_input.as_ref()),
                    tool,
                    requested_ms: now,
                    seq: p.seq,
                    gen: 0,
                    // Solo Claude bloquea el socket esperando decisión desde la bandeja; otros agentes responden en terminal.
                    expired: p.agent != AgentId::Claude,
                });
                s.pending_key = p.call_key();
                s.enter(St::WaitingPermission, now);
                s.set_request(request);
            }
            Kind::Notification
                if asks_for_input(p)
                    && matches!(
                        s.state,
                        St::Working | St::Done | St::Unknown | St::WaitingInput
                    ) =>
            {
                s.enter(St::WaitingInput, now);
                s.set_request(request);
            }
            Kind::Notification => {} // S44: idle_prompt no cambia el estado.
            Kind::Stop => {
                s.enter(St::Done, now);
                s.clear_pending();
                s.detail = None;
            }
            Kind::StopFailure => {
                s.enter(St::Error, now);
                s.clear_pending();
                s.detail = p
                    .input
                    .last_assistant_message
                    .as_deref()
                    .or(p.raw.get("error").and_then(Value::as_str))
                    .map(clip);
            }
            Kind::SessionEnd => {
                s.enter(St::Ended, now);
                s.end_cause = Some(EndCause::Hook);
                s.clear_pending();
                s.detail = p.input.reason.clone();
            }
            Kind::Unknown(_) => {}
        }
        if s.state != prev_state {
            s.from_listing = false; // D1 (QA 29): un hook que no cambia el estado (p. ej. `permission_prompt` tardío) no lo toca
        }
        let proj = s.project.clone();
        let ag = s.agent;
        self.sessions.insert(id, s);
        if is_new
            && matches!(ag, AgentId::Codex | AgentId::Gemini | AgentId::OpenCode)
            && proj.is_some()
        {
            if let Some(fg_s) = self.sessions.values_mut().find(|x| {
                x.session_id.starts_with(FG_SESSION_PREFIX)
                    && x.agent == ag
                    && x.project == proj
                    && x.state != SessionState::Ended
            }) {
                fg_s.enter(SessionState::Ended, now);
                fg_s.end_cause = Some(EndCause::Reconcile);
                fg_s.clear_pending();
            }
        }
        true
    }

    /// ¿Este `PreToolUse`/`PostToolUse` corresponde a la llamada pendiente de `s`? Sin clave en el pendiente (el
    /// `PermissionRequest` no traía herramienta/entrada) cualquier evento de herramienta lo resuelve.
    fn resolves(s: &Session, p: &Parsed) -> bool {
        match (&s.pending_key, p.call_key()) {
            (Some(a), Some(b)) => *a == b,
            (None, _) => s.pending.is_some(),
            (Some(_), None) => false,
        }
    }

    /// Política de sondeo «por eventos» (S51, decidida por el usuario). Las sesiones se descubren y actualizan con los hooks (un hook
    /// de una sesión desconocida la crea). `claude agents --json` solo se pide:
    /// - al conectar o reconectar el helper ([`on_connect`](Self::on_connect));
    /// - al mostrar la pestaña «Panel» ([`set_panel_visible`](Self::set_panel_visible)) o al pulsar «Actualizar» ([`request_refresh`](Self::request_refresh));
    /// - cada [`RECONCILE_EVERY_MS`] (30 s) y SOLO mientras el Panel esté visible Y haya una sesión activa (`Working`/`WaitingPermission`/`WaitingInput`, S52: «Espera» puede quedar pegada tras Esc).
    ///
    /// Con el Panel oculto y en reposo: cero consultas y cero plazos.
    pub fn reconcile_due(&self, now: u64) -> bool {
        self.next_due(now).is_some_and(|d| d <= now)
    }

    /// Clave de petición de contexto para una sesión viva (`None` para Gemini o sesiones `fg:` sin id real).
    fn ctx_key(s: &Session) -> Option<String> {
        if s.state == SessionState::Ended {
            return None;
        }
        match s.agent {
            AgentId::Claude | AgentId::Antigravity => {
                s.transcript.clone().filter(|t| !t.is_empty())
            }
            AgentId::Codex => s.transcript.clone().filter(|t| !t.is_empty()).or_else(|| {
                crate::history::valid_id(&s.session_id).then(|| format!("codex:{}", s.session_id))
            }),
            AgentId::OpenCode => s.transcript.clone().filter(|t| !t.is_empty()).or_else(|| {
                crate::history::valid_id(&s.session_id)
                    .then(|| format!("opencode:{}", s.session_id))
            }),
            AgentId::Gemini => None,
        }
    }

    /// Fija si la pestaña «Panel» está visible; al pasar a visible pide una reconciliación (abrir/enfocar el Panel).
    pub fn set_panel_visible(&mut self, visible: bool) {
        if visible && !self.panel_visible {
            self.want_reconcile = true;
            let ids = self
                .sessions
                .values()
                .filter(|s| Self::ctx_key(s).is_some())
                .map(|s| s.session_id.clone());
            self.ctx_want.extend(ids);
        }
        self.panel_visible = visible;
    }

    /// Story 151: ¿hay sesiones con el contexto por pedir? (`false` en reposo: el driver no hace nada.)
    pub fn ctx_wanted(&self) -> bool {
        !self.ctx_want.is_empty()
    }

    /// Story 151: saca las peticiones de contexto pendientes como `(session_id, transcript)` (≤ 64, sin repetir ruta). Las sesiones
    /// terminadas, desconocidas o sin ruta/id válido se descartan. El driver las coalesce: como mucho una
    /// petición en vuelo; mientras tanto `ctx_want` conserva los eventos nuevos.
    pub fn take_ctx_requests(&mut self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        let mut keep = std::collections::BTreeSet::new();
        for id in std::mem::take(&mut self.ctx_want) {
            let Some(s) = self.sessions.get(&id) else {
                continue;
            };
            let Some(path) = Self::ctx_key(s) else {
                continue;
            };
            if out.len() >= CTX_MAX_PATHS {
                keep.insert(id); // lo que no cabe espera a la siguiente petición
            } else if !out.iter().any(|(_, p)| *p == path) {
                out.push((id, path));
            }
        }
        self.ctx_want = keep;
        out
    }

    /// Story 151: aplica el resultado de `ctx`. `None` (o sin tokens) = «n/d». La ventana sale de cualquier valor explícito
    /// del transcript/hook o, si no lo hay, del modelo del hook/transcript; `[1m]` en cualquiera de los dos ⇒ 1 M.
    pub fn apply_ctx(&mut self, items: &[(String, Option<CtxSample>)]) -> bool {
        let mut changed = false;
        for (id, sample) in items {
            let Some(s) = self.sessions.get_mut(id) else {
                continue;
            };
            // Story 152 (QA 151 L1): un fallo (`None`) conserva el último valor válido marcado como antiguo en vez de parpadear a «n/d».
            let Some(sample) = sample else {
                if s.ctx_tokens.is_some() && !s.ctx_stale {
                    s.ctx_stale = true;
                    changed = true;
                }
                continue;
            };
            let sample = Some(sample);
            let tokens = sample.as_ref().and_then(|c| c.tokens);
            let window = tokens.and_then(|_| {
                let tm = sample.as_ref().and_then(|c| c.model.as_deref());
                let explicit = sample
                    .as_ref()
                    .and_then(|c| c.window)
                    .filter(|&w| w > 0)
                    .or(s.explicit_window);
                explicit.or_else(|| {
                    let (a, b) = (ctx_window(s.model.as_deref()), ctx_window(tm));
                    a.max(b)
                })
            });
            if s.ctx_tokens != tokens || s.ctx_window != window || s.ctx_stale {
                s.ctx_tokens = tokens;
                s.ctx_window = window;
                s.ctx_stale = false;
                changed = true;
            }
        }
        changed
    }

    /// Botón «Actualizar»: pide una reconciliación inmediata.
    pub fn request_refresh(&mut self) {
        self.want_reconcile = true;
    }

    /// Próximo instante (ms de época) en que hay que consultar el listado, o `None` si no hay nada que esperar: es lo que permite
    /// al driver dormir SIN temporizador periódico. Ver [`reconcile_due`](Self::reconcile_due) para la política. Las sesiones `Ended`
    /// se purgan con [`tick`](Self::tick) en el siguiente mensaje, sin plazo propio.
    pub fn next_due(&self, now: u64) -> Option<u64> {
        if self.want_reconcile {
            return Some(now);
        }
        let active = self.sessions.values().any(|s| {
            matches!(
                s.state,
                SessionState::Working
                    | SessionState::WaitingPermission
                    | SessionState::WaitingInput
            )
        });
        (self.panel_visible && active).then(|| {
            self.last_reconcile_ms
                .map_or(now, |t| t + RECONCILE_EVERY_MS)
        })
    }

    /// Próximo despertar del driver: el plazo de la reconciliación ([`next_due`](Self::next_due)) o, con el Panel visible, el instante en
    /// que caduca la primera petición de permiso decidible (story 30: la tarjeta pasa a «responde en el terminal»). UN plazo puntual,
    /// sin periodicidad; con el Panel oculto no hay plazo de caducidad de 55 s (se aplica con [`tick`](Self::tick) al siguiente mensaje y
    /// al mostrar el Panel), pero sí el disparo único de 120 s de una sesión en «Permiso» (S83).
    pub fn next_wake(&self, now: u64) -> Option<u64> {
        let expiry = if self.panel_visible {
            self.sessions
                .values()
                .filter_map(|s| s.pending.as_ref())
                .filter(|p| !p.expired)
                .map(|p| p.requested_ms + PERMISSION_WAIT_MS)
                .min()
        } else {
            None
        };
        // Story 45 + S83: plazo ÚNICO en que una sesión en «Permiso» sin hooks nuevos se degrada a `Unknown` (S77). Existe también con el
        // Panel oculto (para que la insignia y la barra no cuenten un permiso caducado), pero solo mientras haya alguna en «Permiso»;
        // no es sondeo (0 consultas) y desaparece al aplicarse.
        let stale = self
            .sessions
            .values()
            .filter(|s| s.state == SessionState::WaitingPermission && !s.stale && !s.hidden())
            .map(|s| s.last_event_ms + PERMISSION_STALE_MS)
            .min();
        [self.next_due(now), expiry, stale]
            .into_iter()
            .flatten()
            .min()
    }

    /// «Descartar» una fila (story 45, S77): acción LOCAL de la UI; no toca la sesión de `claude`. La fila se oculta hasta que llegue un
    /// hook posterior. `true` si había una sesión que ocultar.
    pub fn dismiss(&mut self, session_id: &str) -> bool {
        match self.sessions.get_mut(session_id) {
            Some(s) if !s.hidden() => {
                s.dismissed_at = Some(s.events);
                true
            }
            _ => false,
        }
    }

    /// Petición pendiente de una sesión.
    pub fn pending_of(&self, session_id: &str) -> Option<&Pending> {
        self.sessions
            .get(session_id)
            .and_then(|s| s.pending.as_ref())
    }

    /// Anota la generación del helper en la petición `seq` de la sesión (el driver la conoce, el modelo no).
    pub fn tag_pending(&mut self, session_id: &str, seq: u64, gen: usize) {
        if let Some(p) = self
            .sessions
            .get_mut(session_id)
            .and_then(|s| s.pending.as_mut())
            .filter(|p| p.seq == seq)
        {
            p.gen = gen;
        }
    }

    /// El helper cambió (conexión nueva o caída): ninguna petición actual se puede decidir ya (sus hooks murieron con el helper y el
    /// `seq` de uno nuevo empezaría de cero). `claude` conserva su diálogo.
    pub fn invalidate_pending(&mut self) {
        for p in self
            .sessions
            .values_mut()
            .filter_map(|s| s.pending.as_mut())
        {
            p.expired = true;
        }
    }

    /// Marca la petición `seq` de la sesión como no decidible (envío fallido). `true` si cambió algo.
    pub fn mark_expired(&mut self, session_id: &str, seq: u64) -> bool {
        match self
            .sessions
            .get_mut(session_id)
            .and_then(|s| s.pending.as_mut())
            .filter(|p| p.seq == seq && !p.expired)
        {
            Some(p) => {
                p.expired = true;
                true
            }
            None => false,
        }
    }

    /// La decisión de la petición `seq` salió hacia el helper: se retira de la bandeja y la sesión vuelve a `Working` (denegar o permitir,
    /// `claude` sigue el turno). Si la petición ya no es esa (el usuario respondió en el terminal y llegó un hook), no hace nada.
    pub fn decision_applied(&mut self, session_id: &str, seq: u64, now: u64) -> bool {
        let Some(s) = self.sessions.get_mut(session_id) else {
            return false;
        };
        if s.pending.as_ref().is_none_or(|p| p.seq != seq) {
            return false;
        }
        s.clear_pending();
        if s.state == SessionState::WaitingPermission {
            s.enter(SessionState::Working, now);
        }
        s.from_listing = false;
        true
    }

    /// Aplica el resultado de la reconciliación. `Err` (comando ausente/fallido) se omite: solo se anota el intento
    /// para no insistir antes de tiempo. Devuelve si el modelo cambió.
    pub fn apply_agents(&mut self, res: &Result<Vec<AgentSession>, String>, now: u64) -> bool {
        self.last_reconcile_ms = Some(now);
        self.want_reconcile = false;
        self.gap = false;
        let Ok(list) = res else { return false };
        let before = self.views();
        let mut seen = std::collections::HashSet::new();
        for a in list {
            let Some(id) = a
                .session_id
                .as_deref()
                .map(str::trim)
                .filter(|i| !i.is_empty())
            else {
                continue;
            };
            if !seen.insert(id.to_string()) {
                // Dos entradas para el mismo id no identifican un proceso inequívoco.
                if let Some(s) = self.sessions.get_mut(id) {
                    s.pid = None;
                }
                continue;
            }
            let input = a.waits_for_input();
            let declared = match a.state {
                AgentState::Working => SessionState::Working,
                AgentState::Blocked if input => SessionState::WaitingInput,
                AgentState::Blocked => SessionState::WaitingPermission,
                AgentState::Idle | AgentState::Done => SessionState::Done,
                AgentState::Other(_) | AgentState::Unknown => SessionState::Unknown,
            };
            let project = self.project_of(&a.cwd);
            let tp = a
                .extra
                .get("transcriptPath")
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty());
            match self.sessions.get_mut(id) {
                Some(s) => {
                    if s.source == Source::Hooks && (s.agent != a.agent || s.cwd != a.cwd) {
                        s.pid = None;
                        continue;
                    }
                    s.last_seen_ms = now;
                    if s.source == Source::Reconciled {
                        s.agent = a.agent;
                        s.cwd.clone_from(&a.cwd);
                        s.project = project;
                    }
                    if s.transcript.is_none() {
                        if let Some(t) = tp {
                            s.transcript = Some(t.to_string());
                            if self.panel_visible {
                                self.ctx_want.insert(id.to_string());
                            }
                        }
                    }
                    s.name = a.name.clone().or(s.name.take());
                    if a.agent != AgentId::Codex {
                        s.pid = a.pid;
                    } else if s.source != Source::Hooks || s.pid != a.pid {
                        s.pid = None;
                    }
                    s.started_at_ms = a.started_at_ms.or(s.started_at_ms);
                    if s.state == SessionState::Ended && s.end_cause == Some(EndCause::Reconcile) {
                        s.enter(declared, now); // reapareció: no estaba muerta
                    } else if s.source == Source::Reconciled && s.state != SessionState::Ended {
                        // Sin hooks (no instalados, o sesión abierta antes que la app) el listado es la única fuente: la sigue.
                        if declared == SessionState::WaitingPermission && s.stale {
                            // Story 45: «Permiso» caducado sin hook: el listado por sí solo no lo repromueve.
                        } else if declared != SessionState::Unknown {
                            if declared != SessionState::WaitingPermission {
                                s.stale = false;
                            }
                            s.enter(declared, now);
                        }
                    } else if s.source == Source::Hooks {
                        let stuck = matches!(
                            s.state,
                            SessionState::Working | SessionState::WaitingPermission
                        ) || (s.state == SessionState::WaitingInput && s.from_listing);
                        let quiet = now.saturating_sub(s.last_event_ms) >= STUCK_GRACE_MS;
                        if stuck && quiet && matches!(a.state, AgentState::Idle | AgentState::Done)
                        {
                            // Denegar/Esc en el diálogo o Ctrl-C no emiten hook: el listado dice reposo, así que terminó.
                            s.enter(SessionState::Done, now);
                            s.clear_pending();
                            s.from_listing = false;
                            s.detail = Some("reconciliado".into());
                        } else if s.stale
                            && s.state == SessionState::Unknown
                            && matches!(a.state, AgentState::Idle | AgentState::Done)
                        {
                            // Story 45: el «Permiso» caducado y el listado dice reposo: terminó (no hay diálogo).
                            s.stale = false;
                            s.enter(SessionState::Done, now);
                        } else if a.state == AgentState::Blocked && input {
                            // O2 (QA 28): `waitingFor: "input needed"` (p. ej. `AskUserQuestion`) es una pregunta, no un permiso,
                            // aunque Claude emita también un `PermissionRequest`.
                            if matches!(
                                s.state,
                                SessionState::Working | SessionState::WaitingPermission
                            ) {
                                s.enter(SessionState::WaitingInput, now);
                                s.clear_pending();
                                s.from_listing = true;
                            }
                        } else if s.state == SessionState::Working
                            && s.pending.is_none()
                            && a.state == AgentState::Blocked
                        {
                            s.enter(SessionState::WaitingPermission, now); // diálogo abierto del que no llegó hook (sin datos)
                        } else if a.state == AgentState::Working
                            && quiet
                            && (s.state == SessionState::WaitingPermission
                                || (s.state == SessionState::WaitingInput && s.from_listing))
                        {
                            // O1 (QA 28): permiso aceptado en el TUI con una herramienta larga: ya no hay diálogo (el listado pasó de
                            // `waiting` a `busy`) pero el siguiente hook (`PostToolUse`) tardará lo que dure la herramienta.
                            s.enter(SessionState::Working, now);
                            s.clear_pending();
                            s.from_listing = false;
                        }
                    }
                }
                None => {
                    let mut s =
                        Session::new(id, &a.cwd, a.started_at_ms.unwrap_or(now), self.hook_epoch);
                    s.agent = a.agent;
                    s.source = Source::Reconciled;
                    s.project = project;
                    s.name = a.name.clone();
                    if a.agent != AgentId::Codex {
                        s.pid = a.pid;
                    }
                    s.started_at_ms = a.started_at_ms;
                    s.last_seen_ms = now;
                    s.state = declared;
                    if let Some(t) = tp {
                        s.transcript = Some(t.to_string());
                        if self.panel_visible {
                            self.ctx_want.insert(id.to_string());
                        }
                    }
                    self.sessions.insert(id.to_string(), s);
                }
            }
        }
        for s in self.sessions.values_mut() {
            if !seen.contains(&s.session_id)
                && matches!(s.agent, AgentId::Claude | AgentId::Antigravity)
                && !s.session_id.starts_with(FG_SESSION_PREFIX)
                && s.state != SessionState::Ended
                && now.saturating_sub(s.last_seen_ms) > ABSENT_GRACE_MS
            {
                s.enter(SessionState::Ended, now);
                s.end_cause = Some(EndCause::Reconcile);
                s.clear_pending();
            }
        }
        before != self.views()
    }

    /// Aplica procesos en primer plano de tmux (`sessions::parse_fg`) al abrir o refrescar el Panel:
    /// detecta `codex` / `gemini` sin hooks como sesiones `Working` (sin temporizadores nuevos) y retira
    /// las sesiones `fg:` que volvieron al shell o ya están cubiertas por hooks de ese agente en el proyecto.
    pub fn apply_fg(&mut self, procs: &[PaneProc], now: u64) -> bool {
        self.apply_fg_with_cwds(procs, &HashMap::new(), now)
    }

    /// Variante de [`Self::apply_fg`] con mapa opcional `tmux_session -> cwd`.
    pub fn apply_fg_with_cwds(
        &mut self,
        procs: &[PaneProc],
        cwds: &HashMap<String, String>,
        now: u64,
    ) -> bool {
        let before = self.views();
        let mut hook_counts: HashMap<(AgentId, String), usize> = HashMap::new();
        for s in self.sessions.values() {
            if s.source == Source::Hooks && s.state != SessionState::Ended {
                if let Some(p) = &s.project {
                    *hook_counts.entry((s.agent, p.clone())).or_default() += 1;
                }
            }
        }
        let mut seen_fg: HashSet<String> = HashSet::new();
        let mut valid_done = HashSet::new();
        for proc in procs {
            let Some(agent) = fg_agent(&proc.command) else {
                continue;
            };
            let explicit_cwd = cwds.get(&proc.session).map(String::as_str).unwrap_or("");
            let (cwd, project) = self.fg_location(agent, &proc.session, explicit_cwd);
            let id = fg_session_id(agent, &proc.session);
            if agent == AgentId::Codex && self.codex_done.contains_key(&id) {
                valid_done.insert(id.clone());
            }
            if let Some(ref proj) = project {
                if let Some(rem) = hook_counts.get_mut(&(agent, proj.clone())) {
                    if *rem > 0 {
                        *rem -= 1;
                        continue; // ya hay sesión con hooks para este agente/proyecto
                    }
                }
            }
            seen_fg.insert(id.clone());
            match self.sessions.get_mut(&id) {
                Some(s) => {
                    s.last_seen_ms = now;
                    s.agent = agent;
                    s.project = project;
                    if !cwd.is_empty() || agent == AgentId::Codex {
                        s.cwd = cwd;
                    }
                    if s.source == Source::Reconciled {
                        s.fg_explicit_cwd = !explicit_cwd.is_empty();
                        s.enter(SessionState::Working, now);
                    }
                }
                None => {
                    let mut s = Session::new(&id, &cwd, now, self.hook_epoch);
                    s.agent = agent;
                    s.source = Source::Reconciled;
                    s.fg_explicit_cwd = !explicit_cwd.is_empty();
                    s.project = project;
                    s.name = Some(proc.session.clone());
                    s.last_seen_ms = now;
                    s.state = SessionState::Working;
                    self.sessions.insert(id, s);
                }
            }
        }
        for s in self.sessions.values_mut() {
            if s.session_id.starts_with(FG_SESSION_PREFIX)
                && !seen_fg.contains(&s.session_id)
                && s.state != SessionState::Ended
            {
                s.enter(SessionState::Ended, now);
                s.end_cause = Some(EndCause::Reconcile);
                s.clear_pending();
            }
        }
        self.codex_done.retain(|id, _| valid_done.contains(id));
        before != self.views()
    }

    /// Sustituye las sesiones tmux con evidencia visual de fin de turno de Codex.
    /// La observación puede llegar antes de que se reconcilie la fila.
    pub fn set_codex_done(&mut self, panes: &[String], now: u64) -> bool {
        let before = self.views();
        let next: HashMap<_, _> = panes
            .iter()
            .map(|tmux| {
                let id = fg_session_id(AgentId::Codex, tmux);
                let since = self.codex_done.get(&id).copied().unwrap_or(now);
                (id, since)
            })
            .collect();
        for id in self.codex_done.keys().filter(|id| !next.contains_key(*id)) {
            if let Some(s) = self.sessions.get_mut(id).filter(|s| s.accepts_codex_done()) {
                s.since_ms = now;
            }
        }
        self.codex_done = next;
        before != self.views()
    }

    /// Sustituye el conjunto de diálogos Codex visibles `(id_proyecto, sesión_tmux)`.
    /// Las filas no guardan comando, PID, permiso pendiente ni evidencia de hooks.
    pub fn set_codex_approvals(&mut self, panes: &[(String, String)], now: u64) -> bool {
        let before = self.views();
        let mut next = BTreeMap::new();
        for (project, tmux) in panes {
            let id = fg_session_id(AgentId::Codex, tmux);
            let Some(root) = self.projects.iter().find(|p| p.id == *project) else {
                continue;
            };
            let mut s = self.codex_approvals.get(&id).cloned().unwrap_or_else(|| {
                let mut s = Session::new(&id, &root.path, now, self.hook_epoch);
                s.source = Source::Reconciled;
                s.name = Some(tmux.clone());
                s
            });
            s.agent = AgentId::Codex;
            s.project = Some(project.clone());
            s.state = SessionState::WaitingPermission;
            s.pending = None;
            s.pid = None;
            next.insert(id, s);
        }
        self.codex_approvals = next;
        before != self.views()
    }

    /// Mantenimiento: purga las sesiones `Ended` de hace ≥ 10 min. Devuelve si cambió algo.
    /// También caduca las peticiones de permiso con [`PERMISSION_WAIT_MS`] cumplidos (story 30).
    pub fn tick(&mut self, now: u64) -> bool {
        let n = self.sessions.len();
        self.sessions.retain(|_, s| {
            !(s.state == SessionState::Ended && now.saturating_sub(s.since_ms) >= PURGE_ENDED_MS)
        });
        let mut changed = n != self.sessions.len();
        for p in self
            .sessions
            .values_mut()
            .filter_map(|s| s.pending.as_mut())
            .filter(|p| !p.expired && now.saturating_sub(p.requested_ms) >= PERMISSION_WAIT_MS)
        {
            p.expired = true;
            changed = true;
        }
        // Story 45 (S77): «Permiso» sin hooks nuevos durante `PERMISSION_STALE_MS` -> `Unknown` («sin confirmar»), sin repromoción.
        for s in self.sessions.values_mut().filter(|s| {
            s.state == SessionState::WaitingPermission
                && !s.stale
                && now.saturating_sub(s.last_event_ms) >= PERMISSION_STALE_MS
        }) {
            s.enter(SessionState::Unknown, now);
            s.clear_pending();
            s.stale = true;
            s.from_listing = false;
            s.detail = Some(STALE_DETAIL.into());
            changed = true;
        }
        changed
    }

    fn views(&self) -> (Vec<ProjectView>, Vec<SessionView>) {
        // También cuentan sesiones ocultas y externas. Un mismo PID no identifica dos conversaciones.
        let mut seen = HashSet::new();
        let shared: HashSet<_> = self
            .sessions
            .values()
            .filter(|s| s.state != SessionState::Ended)
            .filter_map(|s| s.pid)
            .filter(|pid| !seen.insert(*pid))
            .collect();
        let view = |s: &Session| {
            let mut v = s.view();
            if let Some(since) = self
                .codex_done
                .get(&s.session_id)
                .filter(|_| s.accepts_codex_done())
            {
                v.state = SessionState::Done;
                v.since_ms = (*since).max(s.since_ms);
            }
            if v.agent == AgentId::Codex && v.pid.is_some_and(|pid| shared.contains(&pid)) {
                v.pid = None;
            }
            v
        };
        let order = |a: &SessionView, b: &SessionView| {
            b.state
                .rank()
                .cmp(&a.state.rank())
                .then(a.since_ms.cmp(&b.since_ms))
                .then(a.session_id.cmp(&b.session_id))
        };
        let projects = self
            .projects
            .iter()
            .map(|r| {
                let mut ss: Vec<SessionView> = self
                    .sessions
                    .values()
                    .filter(|s| {
                        !self.codex_approvals.contains_key(&s.session_id)
                            && !s.hidden()
                            && s.project.as_deref() == Some(r.id.as_str())
                    })
                    .map(view)
                    .collect();
                ss.extend(
                    self.codex_approvals
                        .values()
                        .filter(|s| s.project.as_deref() == Some(r.id.as_str()))
                        .map(view),
                );
                ss.sort_by(order);
                let live = ss.iter().filter(|s| s.state != SessionState::Ended);
                let top = live.clone().map(|s| s.state).max_by_key(|s| s.rank());
                let since_ms =
                    top.and_then(|t| live.filter(|s| s.state == t).map(|s| s.since_ms).min());
                ProjectView {
                    id: r.id.clone(),
                    state: top,
                    since_ms,
                    sessions: ss,
                }
            })
            .collect();
        let mut ext: Vec<SessionView> = self
            .sessions
            .values()
            .filter(|s| {
                !self.codex_approvals.contains_key(&s.session_id)
                    && !s.hidden()
                    && s.project.is_none()
            })
            .map(view)
            .collect();
        ext.sort_by(order);
        (projects, ext)
    }

    /// Instantánea actual (sin consumirla ni avanzar `rev`).
    pub fn snapshot(&self) -> Snapshot {
        let (projects, external) = self.views();
        Snapshot {
            rev: self.rev,
            projects,
            external,
        }
    }

    /// Instantánea solo si lo visible cambió desde la última entregada (la primera siempre se entrega).
    pub fn take_changed(&mut self) -> Option<Snapshot> {
        let v = self.views();
        if self.emitted.as_ref() == Some(&v) {
            return None;
        }
        self.rev += 1;
        let snap = Snapshot {
            rev: self.rev,
            projects: v.0.clone(),
            external: v.1.clone(),
        };
        self.emitted = Some(v);
        Some(snap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claude::{parse, parse_agents};
    use agm_proto::HookEvent;
    use SessionState as St;

    const T0: u64 = 1_790_000_000_000;

    fn fixture(name: &str) -> Value {
        let p = format!(
            "{}/tests/fixtures/hooks/{name}.json",
            env!("CARGO_MANIFEST_DIR")
        );
        serde_json::from_str(&std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{p}: {e}")))
            .unwrap()
    }
    /// Evento a partir de un fixture real, con sesión y cwd forzados (los fixtures traen UUID/cwd de prueba).
    fn ev_cwd(seq: u64, fx: &str, sid: &str, cwd: &str) -> Parsed {
        let mut raw = fixture(fx);
        // Estos escenarios mezclan capturas y reutilizan un fixture en distintos turnos. Las pruebas de
        // correlación con prompt_id usan las parejas originales a través de ev_agent.
        raw.as_object_mut().unwrap().remove("prompt_id");
        raw["session_id"] = sid.into();
        raw["cwd"] = cwd.into();
        let event = raw["hook_event_name"].as_str().unwrap().to_string();
        parse(&HookEvent {
            codex_pid: None,
            seq,
            event,
            session_id: sid.into(),
            cwd: cwd.into(),
            transcript: None,
            agent: None,
            raw,
        })
    }
    fn ev(seq: u64, fx: &str, sid: &str) -> Parsed {
        ev_cwd(seq, fx, sid, "/home/a/p")
    }
    /// `PostToolUse.write` con la entrada de la herramienta del `PermissionRequest.write` (los fixtures vienen de
    /// capturas distintas): misma llamada.
    fn post_same_call(seq: u64, sid: &str) -> Parsed {
        let mut raw = fixture("PostToolUse.write");
        raw["session_id"] = sid.into();
        raw["tool_input"] = fixture("PermissionRequest.write")["tool_input"].clone();
        parse(&HookEvent {
            codex_pid: None,
            seq,
            event: "PostToolUse".into(),
            session_id: sid.into(),
            cwd: "/home/a/p".into(),
            transcript: None,
            agent: None,
            raw,
        })
    }
    /// Notificación de entrada/elicitation (la única que da `WaitingInput`).
    fn notif_input(seq: u64, sid: &str) -> Parsed {
        let mut raw = fixture("Notification.idle");
        raw["session_id"] = sid.into();
        raw["cwd"] = "/home/a/p".into();
        raw["notification_type"] = "elicitation_dialog".into();
        parse(&HookEvent {
            codex_pid: None,
            seq,
            event: "Notification".into(),
            session_id: sid.into(),
            cwd: "/home/a/p".into(),
            transcript: None,
            agent: None,
            raw,
        })
    }
    fn book() -> SessionBook {
        let mut b = SessionBook::new();
        b.set_projects(vec![ProjectRoot {
            id: "p".into(),
            path: "/home/a/p".into(),
        }]);
        b.panel_visible = true; // los escenarios de sondeo suponen el Panel visible; la política oculto/visible se prueba aparte
        b
    }
    fn st(b: &SessionBook, sid: &str) -> St {
        b.get(sid).unwrap().state
    }

    #[test]
    fn atencion_recorre_solo_las_sesiones_pendientes_en_orden_circular() {
        let mut b = book();
        b.set_projects(vec![
            ProjectRoot {
                id: "p".into(),
                path: "/home/a/p".into(),
            },
            ProjectRoot {
                id: "q".into(),
                path: "/home/a/q".into(),
            },
        ]);
        let mut normal = ev(1, "UserPromptSubmit", "normal");
        normal.input.prompt = Some("¿Permiso? Error. Necesito una respuesta".into());
        b.apply_hook(&normal, T0);
        b.apply_hook(&ev(2, "Stop", "ociosa"), T0);
        b.apply_hook(&ev(3, "Notification.idle", "ociosa"), T0);
        b.apply_hook(&ev(4, "SessionEnd", "fin"), T0);
        assert!(b.snapshot().next_attention(None).is_none());

        let permission = ev_cwd(5, "PermissionRequest.bash", "permiso", "/home/a/q");
        assert!(b.apply_hook(&permission, T0));
        assert!(!b.apply_hook(&permission, T0 + 1));
        b.apply_hook(&notif_input(6, "pregunta"), T0 + 2);
        b.apply_hook(&notif_input(7, "pregunta"), T0 + 3);
        b.apply_hook(&ev(8, "StopFailure", "error"), T0 + 4);
        b.apply_hook(&ev_cwd(9, "StopFailure", "externa", "/otra"), T0 + 5);
        let snap = b.snapshot();
        let ids = snap
            .attention()
            .map(|s| s.session_id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(ids, ["permiso", "error", "externa", "pregunta"]);
        assert_eq!(
            snap.live().filter(|s| s.needs_attention()).count(),
            ids.len()
        );
        let mut after = None;
        for expected in ["permiso", "error", "externa", "pregunta", "permiso"] {
            let s = snap.next_attention(after).unwrap();
            assert_eq!(s.session_id, expected);
            after = Some((s.agent, s.session_id.as_str()));
        }
        assert_eq!(
            snap.next_attention(Some((AgentId::Gemini, "error")))
                .unwrap()
                .session_id,
            "permiso"
        );

        assert!(b.decision_applied("permiso", permission.seq, T0 + 6));
        assert!(!b.apply_hook(&permission, T0 + 7));
        b.apply_hook(&ev(10, "UserPromptSubmit", "error"), T0 + 8);
        b.dismiss("externa");
        assert_eq!(
            b.snapshot().next_attention(after).unwrap().session_id,
            "pregunta"
        );
        b.apply_hook(&ev(11, "Stop", "pregunta"), T0 + 9);
        assert!(b.snapshot().next_attention(None).is_none());
    }

    #[test]
    fn atencion_no_reabre_un_turno_cerrado_con_otro_seq() {
        let mut b = book();
        let mut permission = ev_agent(
            1,
            "codex",
            "notify",
            "codex/notify.approval-requested",
            "cx-1",
        );
        assert!(b.apply_hook(&permission, T0));
        assert!(b.snapshot().next_attention(None).is_some());
        assert!(b.apply_hook(&codex_done(2, "turn-2", "ok"), T0 + 1));
        permission.seq = 3;
        assert!(!b.apply_hook(&permission, T0 + 2));
        assert!(b.snapshot().next_attention(None).is_none());

        let mut question = notif_input(4, "s");
        question.raw["prompt_id"] = "t".into();
        assert!(b.apply_hook(&question, T0 + 3));
        let mut done = ev(5, "Stop", "s");
        done.raw["prompt_id"] = "t".into();
        assert!(b.apply_hook(&done, T0 + 4));
        b.on_connect();
        question.seq = 1;
        assert!(!b.apply_hook(&question, T0 + 5));
        assert!(b.snapshot().next_attention(None).is_none());
    }

    #[test]
    fn atencion_pregunta_observada_hasta_la_respuesta_de_su_llamada() {
        let mut b = book();
        let mut notice = notif_input(1, "s");
        notice.input.notification_type = Some("input_submitted".into());
        b.apply_hook(&notice, T0);
        assert!(b.snapshot().next_attention(None).is_none());

        let tool = |seq, event: &str, id: &str| {
            crate::agents::parse(&HookEvent {
                codex_pid: None,
                seq,
                event: event.into(),
                session_id: "ag".into(),
                cwd: "/home/a/p".into(),
                transcript: None,
                agent: Some("antigravity".into()),
                raw: serde_json::json!({"toolCall":{"name":"ask_question","id":id}}),
            })
        };
        b.apply_hook(&tool(2, "PreToolUse", "q"), T0 + 1);
        b.apply_hook(&tool(3, "PostToolUse", "otra"), T0 + 2);
        assert_eq!(
            b.snapshot().next_attention(None).unwrap().agent,
            AgentId::Antigravity
        );
        b.apply_hook(&tool(4, "PostToolUse", "q"), T0 + 3);
        assert!(b.snapshot().next_attention(None).is_none());
        b.apply_hook(&tool(5, "PreToolUse", "q"), T0 + 4);
        assert!(b.snapshot().next_attention(None).is_none());
        b.apply_hook(&tool(6, "PreToolUse", "q2"), T0 + 5);
        assert_eq!(b.snapshot().attention().count(), 1);
    }

    #[test]
    fn atencion_del_listado_se_actualiza_sin_necesitar_otro_hook() {
        let mut b = book();
        let mut question = agent("s", "/home/a/p", AgentState::Blocked);
        question
            .extra
            .insert("waitingFor".into(), "input needed".into());
        let list = Ok(vec![question.clone(), question]);
        b.apply_agents(&list, T0);
        b.apply_agents(&list, T0 + 1);
        let snap = b.snapshot();
        assert_eq!(snap.attention().count(), 1);
        let s = snap.next_attention(None).unwrap();
        assert_eq!((s.state, s.pid), (St::WaitingInput, None));
        b.apply_agents(&Ok(one("s", AgentState::Idle)), T0 + 2);
        assert!(b.snapshot().next_attention(None).is_none());
    }

    #[test]
    fn atencion_permiso_opencode_respondido_y_cambio_de_proveedor() {
        let mut b = book();
        let oc = |seq, event: &str, properties: Value| {
            crate::agents::parse(&HookEvent {
                codex_pid: None,
                seq,
                event: event.into(),
                session_id: "s".into(),
                cwd: "/home/a/p".into(),
                transcript: None,
                agent: Some("opencode".into()),
                raw: serde_json::json!({"properties": properties}),
            })
        };
        let ask = |seq, id| oc(seq, "permission.asked", serde_json::json!({"id": id}));
        let reply = |seq, id| {
            oc(
                seq,
                "permission.replied",
                serde_json::json!({"requestID": id}),
            )
        };
        assert!(b.apply_hook(&ask(1, "a"), T0));
        assert!(b.apply_hook(&reply(2, "a"), T0 + 1));
        assert!(!b.apply_hook(&ask(3, "a"), T0 + 2));
        assert!(b.snapshot().next_attention(None).is_none());
        assert!(b.apply_hook(&ask(4, "b"), T0 + 3));
        assert!(!b.apply_hook(&reply(5, "a"), T0 + 4));
        assert_eq!(
            b.snapshot().next_attention(None).unwrap().state,
            St::WaitingPermission
        );
        assert!(b.apply_hook(&reply(6, "b"), T0 + 5));
        assert!(!b.apply_hook(&ask(7, "a"), T0 + 6));
        assert!(b.apply_hook(&oc(8, "session.error", Value::Null), T0 + 7));
        assert_eq!(b.snapshot().next_attention(None).unwrap().state, St::Error);
        assert!(b.apply_hook(&ev(9, "SessionStart", "s"), T0 + 8));
        assert_eq!(b.get("s").unwrap().agent, AgentId::Claude);
        assert!(b.snapshot().next_attention(None).is_none());

        let mut late = book();
        assert!(late.apply_hook(&reply(1, "c"), T0));
        assert!(!late.apply_hook(&ask(2, "c"), T0 + 1));
        assert!(late.snapshot().next_attention(None).is_none());
    }

    #[test]
    fn atencion_compara_raices_como_el_panel() {
        assert!(in_project(
            "/mnt/c/Users/Uno/proyecto/sub",
            r"C:\Users\UNO\Proyecto"
        ));
        assert!(in_project("/p/../q", "/q"));
        assert!(!in_project("/p/../q", "/p"));
        assert!(!in_project("/proyecto", "/p"));
        assert!(!in_project("p", "/p"));
        assert!(!in_project("/home/Usuario", "/home/usuario"));
    }
    /// Aplica y devuelve el estado de la sesión tras cada evento.
    fn run(b: &mut SessionBook, evs: &[Parsed]) -> Vec<St> {
        evs.iter()
            .enumerate()
            .map(|(i, e)| {
                b.apply_hook(e, T0 + i as u64 * 1000);
                st(b, &e.input.session_id)
            })
            .collect()
    }
    fn agent(sid: &str, cwd: &str, state: AgentState) -> AgentSession {
        AgentSession {
            id: None,
            session_id: Some(sid.into()),
            agent: AgentId::Claude,
            pid: Some(7),
            cwd: cwd.into(),
            kind: "interactive".into(),
            name: Some("n".into()),
            state,
            started_at_ms: Some(T0 - 5000),
            extra: Default::default(),
        }
    }

    #[test]
    fn criterio_secuencia_prompt_permiso_pretool_stop() {
        let mut b = book();
        let evs = [
            ev(1, "UserPromptSubmit", "s"),
            ev(2, "PermissionRequest.bash", "s"),
            ev(3, "PreToolUse.bash", "s"),
            ev(4, "Stop", "s"),
        ];
        let mut out = vec![];
        for (i, e) in evs.iter().enumerate() {
            b.apply_hook(e, T0 + i as u64);
            out.push((st(&b, "s"), b.get("s").unwrap().pending.is_some()));
        }
        assert_eq!(
            out,
            vec![
                (St::Working, false),
                (St::WaitingPermission, true),
                (St::Working, false),
                (St::Done, false)
            ]
        );
    }

    #[test]
    fn orden_real_pretool_permiso_posttool_y_resumen_del_pendiente() {
        let mut b = book();
        let evs = [
            ev(1, "SessionStart", "s"),
            ev(2, "UserPromptSubmit", "s"),
            ev(3, "PreToolUse.write", "s"),
            ev(4, "PermissionRequest.write", "s"),
        ];
        assert_eq!(
            run(&mut b, &evs),
            vec![St::Done, St::Working, St::Working, St::WaitingPermission]
        );
        let pe = b.get("s").unwrap().pending.clone().unwrap();
        assert_eq!((pe.tool.as_str(), pe.seq), ("Write", 4));
        assert!(
            pe.summary.contains('/') && pe.summary.len() <= SUMMARY_MAX,
            "{pe:?}"
        );
        assert_eq!(b.get("s").unwrap().since_ms, T0 + 3000);
        // PostToolUse de OTRA llamada (otra entrada): el permiso sigue pendiente
        assert_eq!(
            run(&mut b, &[ev(5, "PostToolUse.write", "s")]),
            vec![St::WaitingPermission]
        );
        assert_eq!(
            run(&mut b, &[post_same_call(6, "s"), ev(7, "Stop", "s")]),
            vec![St::Working, St::Done]
        );
        assert!(b.get("s").unwrap().pending.is_none());
    }

    #[test]
    fn pendiente_de_bash_muestra_el_comando() {
        let mut b = book();
        b.apply_hook(&ev(1, "PermissionRequest.bash", "s"), T0);
        assert!(b
            .get("s")
            .unwrap()
            .pending
            .as_ref()
            .unwrap()
            .summary
            .starts_with("touch /tmp/spike18/proj/bash-ok.txt"));
    }

    #[test]
    fn otra_llamada_no_resuelve_el_pendiente() {
        // PermissionRequest(Bash) pendiente; un PreToolUse de OTRA llamada (Read) no lo borra.
        let mut b = book();
        b.apply_hook(&ev(1, "PermissionRequest.bash", "s"), T0);
        b.apply_hook(&ev(2, "PreToolUse.read", "s"), T0 + 1);
        assert_eq!(st(&b, "s"), St::WaitingPermission);
        assert!(b.get("s").unwrap().pending.is_some());
        b.apply_hook(&ev(3, "PreToolUse.bash", "s"), T0 + 2);
        assert_eq!(st(&b, "s"), St::Working);
    }

    #[test]
    fn dos_sesiones_en_un_proyecto_muestra_el_de_mayor_prioridad() {
        let mut b = book();
        run(
            &mut b,
            &[
                ev(1, "UserPromptSubmit", "a"),
                ev(2, "PermissionRequest.bash", "a"),
                ev(3, "UserPromptSubmit", "b"),
            ],
        );
        let s = b.snapshot();
        let p = &s.projects[0];
        assert_eq!(p.state, Some(St::WaitingPermission));
        assert_eq!(
            p.sessions
                .iter()
                .map(|v| v.session_id.as_str())
                .collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert_eq!(p.since_ms, Some(T0 + 1000));
    }

    #[test]
    fn prioridad_permiso_error_espera_trabajando_terminado() {
        let order = [
            St::WaitingPermission,
            St::Error,
            St::WaitingInput,
            St::Working,
            St::Unknown,
            St::Done,
            St::Ended,
        ];
        assert!(order.windows(2).all(|w| w[0].rank() > w[1].rank()));
        let mut b = book();
        run(
            &mut b,
            &[
                ev(1, "UserPromptSubmit", "w"),
                ev(2, "Stop", "d"),
                ev(3, "StopFailure", "e"),
                ev(4, "SessionEnd", "x"),
            ],
        );
        assert_eq!(b.snapshot().projects[0].state, Some(St::Error));
        b.apply_hook(&notif_input(5, "d"), T0 + 5000);
        // espera (d) < error (e)
        assert_eq!(b.snapshot().projects[0].state, Some(St::Error));
        run(&mut b, &[ev(6, "UserPromptSubmit", "e")]);
        assert_eq!(b.snapshot().projects[0].state, Some(St::WaitingInput));
        run(&mut b, &[ev(7, "UserPromptSubmit", "d")]);
        assert_eq!(b.snapshot().projects[0].state, Some(St::Working));
        run(
            &mut b,
            &[ev(8, "Stop", "d"), ev(9, "Stop", "e"), ev(10, "Stop", "w")],
        );
        assert_eq!(
            b.snapshot().projects[0].state,
            Some(St::Done),
            "Ended no cuenta"
        );
        let n = b.snapshot();
        assert_eq!((n.live_count(), n.count(St::Done)), (3, 3));
        run(
            &mut b,
            &[
                ev(11, "SessionEnd", "d"),
                ev(12, "SessionEnd", "e"),
                ev(13, "SessionEnd", "w"),
            ],
        );
        let n = b.snapshot();
        assert_eq!(n.projects[0].state, None);
        assert_eq!(
            (
                n.projects[0].sessions.len(),
                n.projects[0].live().count(),
                n.live_count()
            ),
            (4, 0, 0),
            "Ended listada pero sin contar"
        );
    }

    #[test]
    fn mapeo_por_prefijo_de_cwd_mas_largo() {
        let mut b = SessionBook::new();
        b.set_projects(vec![
            ProjectRoot {
                id: "win".into(),
                path: r"C:\Users\x\proy".into(),
            },
            ProjectRoot {
                id: "sub".into(),
                path: "/mnt/c/Users/x/proy/sub".into(),
            },
            ProjectRoot {
                id: "lin".into(),
                path: "/home/a/p".into(),
            },
        ]);
        assert_eq!(
            b.project_of("/mnt/c/Users/x/proy/otra/cosa").as_deref(),
            Some("win")
        );
        assert_eq!(
            b.project_of("/mnt/c/Users/x/proy/sub/deep").as_deref(),
            Some("sub"),
            "gana el prefijo más largo"
        );
        assert_eq!(b.project_of("/mnt/c/Users/x/proy").as_deref(), Some("win"));
        assert_eq!(
            b.project_of(r"c:\users\X\PROY\sub").as_deref(),
            Some("sub"),
            "unidades Windows sin mayúsculas"
        );
        assert_eq!(
            b.project_of("/mnt/c/Users/x/proy2"),
            None,
            "frontera de componente: proy2 no es proy"
        );
        assert_eq!(b.project_of("/home/a/otro"), None, "externa");
        assert_eq!(
            b.project_of("/home/A/p"),
            None,
            "Linux distingue mayúsculas"
        );
        assert_eq!(b.project_of("/home/a/p/./x//y").as_deref(), Some("lin"));
        assert_eq!(b.project_of("relativa/ruta"), None);
        assert_eq!(b.project_of(""), None);
        // sesión externa en el snapshot, y vuelve a asignarse al abrir la pestaña
        b.apply_hook(&ev_cwd(1, "UserPromptSubmit", "e", "/home/a/otro"), T0);
        assert!(b.get("e").unwrap().project.is_none());
        assert_eq!(b.snapshot().external.len(), 1);
        assert!(b.snapshot().external[0].external);
        b.set_projects(vec![ProjectRoot {
            id: "otro".into(),
            path: "/home/a/otro".into(),
        }]);
        assert_eq!(b.get("e").unwrap().project.as_deref(), Some("otro"));
        assert!(b.snapshot().external.is_empty());
    }

    #[test]
    fn cwd_cambia_entre_eventos_remapea() {
        let mut b = book();
        b.apply_hook(&ev_cwd(1, "UserPromptSubmit", "s", "/otro"), T0);
        assert!(b.get("s").unwrap().project.is_none());
        b.apply_hook(&ev_cwd(2, "Stop", "s", "/home/a/p/sub"), T0 + 1);
        assert_eq!(b.get("s").unwrap().project.as_deref(), Some("p"));
    }

    #[test]
    fn notification_idle_y_permiso() {
        let mut b = book();
        run(
            &mut b,
            &[ev(1, "UserPromptSubmit", "s"), ev(2, "Stop", "s")],
        );
        // S44: `idle_prompt` tras un Stop NO cambia el estado (sigue Done) pero sí cuenta como evento
        assert_eq!(
            run(&mut b, &[ev(3, "Notification.idle", "s")]),
            vec![St::Done]
        );
        assert_eq!(b.get("s").unwrap().last_event, "Notification");
        // WaitingInput solo con notificaciones de entrada/elicitation
        assert_eq!(run(&mut b, &[notif_input(4, "s")]), vec![St::WaitingInput]);
        assert_eq!(
            run(&mut b, &[ev(5, "Notification.idle", "s")]),
            vec![St::WaitingInput],
            "idle_prompt no lo cambia"
        );
        // idle mientras trabaja: contradictorio, gana Working
        run(&mut b, &[ev(6, "UserPromptSubmit", "s")]);
        assert_eq!(
            run(&mut b, &[ev(7, "Notification.idle", "s")]),
            vec![St::Working]
        );
        // la notificación de permiso no mueve el estado (lo hace el PermissionRequest)
        assert_eq!(
            run(&mut b, &[ev(8, "Notification", "s")]),
            vec![St::Working]
        );
        assert_eq!(
            run(&mut b, &[ev(9, "Notification.webfetch-permission", "s")]),
            vec![St::Working]
        );
        assert_eq!(b.get("s").unwrap().last_event, "Notification");
        // idle tras un error no lo tapa
        run(&mut b, &[ev(10, "StopFailure", "s")]);
        assert_eq!(
            run(&mut b, &[ev(11, "Notification.idle", "s")]),
            vec![St::Error]
        );
    }

    #[test]
    fn notification_de_entrada_nueva() {
        let mut b = book();
        let mut raw = fixture("Notification.idle");
        raw["session_id"] = "s".into();
        raw["notification_type"] = "elicitation_dialog".into();
        let p = parse(&HookEvent {
            codex_pid: None,
            seq: 1,
            event: "Notification".into(),
            session_id: "s".into(),
            cwd: "/home/a/p".into(),
            transcript: None,
            agent: None,
            raw,
        });
        b.apply_hook(&ev(1, "UserPromptSubmit", "s"), T0);
        let mut p = p;
        p.seq = 2;
        b.apply_hook(&p, T0 + 1);
        assert_eq!(st(&b, "s"), St::WaitingInput);
    }

    #[test]
    fn stopfailure_es_error_y_se_recupera() {
        let mut b = book();
        assert_eq!(
            run(
                &mut b,
                &[ev(1, "UserPromptSubmit", "s"), ev(2, "StopFailure", "s")]
            ),
            vec![St::Working, St::Error]
        );
        assert!(b
            .get("s")
            .unwrap()
            .detail
            .as_deref()
            .unwrap()
            .contains("Connection refused"));
        assert_eq!(
            run(&mut b, &[ev(3, "UserPromptSubmit", "s")]),
            vec![St::Working]
        );
        assert!(b.get("s").unwrap().detail.is_none());
    }

    #[test]
    fn sessionend_termina_ignora_tardios_y_se_purga() {
        let mut b = book();
        run(
            &mut b,
            &[
                ev(1, "UserPromptSubmit", "s"),
                ev(2, "PermissionRequest.bash", "s"),
                ev(3, "SessionEnd", "s"),
            ],
        );
        let s = b.get("s").unwrap();
        assert_eq!(
            (s.state, s.pending.is_none(), s.end_cause),
            (St::Ended, true, Some(EndCause::Hook))
        );
        assert_eq!(s.detail.as_deref(), Some("other"));
        // evento tardío (p. ej. Stop o PreToolUse con seq mayor) no la resucita
        assert!(!b.apply_hook(&ev(4, "PreToolUse.bash", "s"), T0 + 4000));
        assert_eq!(st(&b, "s"), St::Ended);
        // purga: a los 10 min exactos desde que terminó (T0+2000)
        assert!(!b.tick(T0 + 2000 + PURGE_ENDED_MS - 1));
        assert!(b.tick(T0 + 2000 + PURGE_ENDED_MS));
        assert!(b.is_empty());
    }

    #[test]
    fn sessionstart_y_prompt_reviven_una_sesion_terminada() {
        let mut b = book();
        run(&mut b, &[ev(1, "SessionEnd", "s")]);
        assert_eq!(run(&mut b, &[ev(2, "SessionStart", "s")]), vec![St::Done]);
        run(&mut b, &[ev(3, "SessionEnd", "s")]);
        assert_eq!(
            run(&mut b, &[ev(4, "UserPromptSubmit", "s")]),
            vec![St::Working]
        );
    }

    #[test]
    fn sessionstart_no_pisa_un_working() {
        let mut b = book();
        run(&mut b, &[ev(1, "UserPromptSubmit", "s")]);
        assert_eq!(
            run(&mut b, &[ev(2, "SessionStart", "s")]),
            vec![St::Working],
            "p. ej. source=compact"
        );
    }

    #[test]
    fn duplicados_y_fuera_de_orden_se_descartan_por_seq() {
        let mut b = book();
        assert!(b.apply_hook(&ev(5, "UserPromptSubmit", "s"), T0));
        assert!(
            !b.apply_hook(&ev(5, "UserPromptSubmit", "s"), T0 + 1),
            "duplicado"
        );
        assert!(b.apply_hook(&ev(7, "Stop", "s"), T0 + 2));
        assert!(
            !b.apply_hook(&ev(6, "PermissionRequest.bash", "s"), T0 + 3),
            "llega tarde: seq 6 < 7"
        );
        assert_eq!(st(&b, "s"), St::Done);
        assert!(b.get("s").unwrap().pending.is_none());
        // otra sesión no se ve afectada por el seq de ésta
        assert!(b.apply_hook(&ev(6, "UserPromptSubmit", "t"), T0 + 4));
    }

    #[test]
    fn evento_sin_orden_sobre_sesion_nueva_la_crea_por_el_estado_del_evento() {
        // hooks instalados con claude ya en marcha: el primer evento visto es mitad del turno
        let mut b = book();
        assert_eq!(
            run(&mut b, &[ev(1, "PostToolUse.write", "s")]),
            vec![St::Working]
        );
        let mut b = book();
        assert_eq!(run(&mut b, &[ev(1, "Stop", "s")]), vec![St::Done]);
        let mut b = book();
        assert_eq!(
            run(&mut b, &[ev(1, "PermissionRequest.edit", "s")]),
            vec![St::WaitingPermission]
        );
    }

    #[test]
    fn posttool_tardio_no_revive_una_sesion_terminada_de_turno() {
        let mut b = book();
        run(
            &mut b,
            &[ev(1, "UserPromptSubmit", "s"), ev(2, "Stop", "s")],
        );
        assert_eq!(
            run(&mut b, &[ev(3, "PostToolUse.write", "s")]),
            vec![St::Done]
        );
    }

    #[test]
    fn sin_session_id_se_descarta_y_se_cuenta() {
        let mut b = book();
        let p = parse(&HookEvent {
            codex_pid: None,
            seq: 1,
            event: "Stop".into(),
            session_id: String::new(),
            cwd: "/x".into(),
            transcript: None,
            agent: None,
            raw: serde_json::json!({"hook_event_name":"Stop"}),
        });
        assert!(!b.apply_hook(&p, T0));
        let p = parse(&HookEvent {
            codex_pid: None,
            seq: 2,
            event: "Stop".into(),
            session_id: "  ".into(),
            cwd: "/x".into(),
            transcript: None,
            agent: None,
            raw: serde_json::json!(null),
        });
        assert!(!b.apply_hook(&p, T0));
        assert_eq!((b.len(), b.dropped()), (0, 2));
    }

    #[test]
    fn session_id_y_cwd_de_la_cabecera_cuando_el_raw_no_los_trae() {
        let mut b = book();
        let p = parse(&HookEvent {
            codex_pid: None,
            seq: 1,
            event: "UserPromptSubmit".into(),
            session_id: "h".into(),
            cwd: "/home/a/p/z".into(),
            transcript: None,
            agent: None,
            raw: serde_json::json!({"hook_event_name":"UserPromptSubmit"}),
        });
        assert!(b.apply_hook(&p, T0));
        assert_eq!(
            (b.get("h").unwrap().project.as_deref(), st(&b, "h")),
            (Some("p"), St::Working)
        );
    }

    #[test]
    fn campos_y_eventos_desconocidos_no_rompen_nada() {
        let mut b = book();
        let mut raw = fixture("UserPromptSubmit");
        raw["session_id"] = "s".into();
        raw["campo_inventado"] = serde_json::json!({"a": [1, 2]});
        let p = parse(&HookEvent {
            codex_pid: None,
            seq: 1,
            event: "UserPromptSubmit".into(),
            session_id: "s".into(),
            cwd: "/home/a/p".into(),
            transcript: None,
            agent: None,
            raw,
        });
        assert!(b.apply_hook(&p, T0));
        assert_eq!(st(&b, "s"), St::Working);
        // evento desconocido: no cambia el estado de una sesión conocida (sí cuenta como señal de vida)...
        let u = parse(&HookEvent {
            codex_pid: None,
            seq: 2,
            event: "EventoDelFuturo".into(),
            session_id: "s".into(),
            cwd: "/home/a/p".into(),
            transcript: None,
            agent: None,
            raw: serde_json::json!({"session_id":"s"}),
        });
        assert!(b.apply_hook(&u, T0 + 9));
        assert_eq!(
            (st(&b, "s"), b.get("s").unwrap().last_seen_ms),
            (St::Working, T0 + 9)
        );
        // ...y no crea sesiones nuevas
        let u2 = parse(&HookEvent {
            codex_pid: None,
            seq: 3,
            event: "EventoDelFuturo".into(),
            session_id: "otra".into(),
            cwd: "/x".into(),
            transcript: None,
            agent: None,
            raw: serde_json::json!({"session_id":"otra"}),
        });
        assert!(!b.apply_hook(&u2, T0 + 10));
        assert!(b.get("otra").is_none());
        // tipo de campo inesperado: se recupera la cabecera
        let mut raw = fixture("Stop");
        raw["stop_hook_active"] = "no-es-bool".into();
        let p = parse(&HookEvent {
            codex_pid: None,
            seq: 4,
            event: "Stop".into(),
            session_id: "s".into(),
            cwd: "/home/a/p".into(),
            transcript: None,
            agent: None,
            raw,
        });
        assert!(b.apply_hook(&p, T0 + 11));
        assert_eq!(st(&b, "s"), St::Done);
    }

    #[test]
    fn todos_los_fixtures_de_hooks_se_aplican_sin_panico() {
        let dir = format!("{}/tests/fixtures/hooks", env!("CARGO_MANIFEST_DIR"));
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| {
                e.file_name()
                    .to_string_lossy()
                    .trim_end_matches(".json")
                    .to_string()
            })
            .filter(|n| !n.starts_with("out."))
            .collect();
        names.sort();
        assert!(names.len() >= 15);
        let mut b = book();
        for (i, n) in names.iter().enumerate() {
            b.apply_hook(&ev(i as u64 + 1, n, "s"), T0 + i as u64);
        }
        assert!(b.get("s").is_some());
        let _ = b.take_changed();
    }

    #[test]
    fn pid_de_conversacion_caduca_con_carpeta_proveedor_y_listado_ambiguo() {
        let mut b = book();
        let a = agent("s", "/home/a/p", AgentState::Done);
        b.apply_hook(&ev(1, "Stop", "s"), T0);
        b.apply_agents(&Ok(vec![a.clone()]), T0 + 1);
        assert_eq!(b.get("s").unwrap().pid, Some(7));
        b.apply_agents(&Ok(vec![a.clone(), a.clone()]), T0 + 2);
        assert_eq!(b.get("s").unwrap().pid, None);
        b.apply_agents(&Ok(vec![a.clone()]), T0 + 3);
        b.apply_hook(&ev_cwd(2, "Stop", "s", "/home/a/p/sub"), T0 + 4);
        assert_eq!(b.get("s").unwrap().pid, None);
        b.apply_agents(&Ok(vec![a.clone()]), T0 + 5);
        assert_eq!(b.get("s").unwrap().pid, None);
        b.apply_hook(&ev(3, "Stop", "s"), T0 + 6);
        b.apply_agents(&Ok(vec![a.clone()]), T0 + 7);
        assert_eq!(b.get("s").unwrap().pid, Some(7));
        let mut other = ev(4, "Stop", "s");
        other.agent = AgentId::Gemini;
        b.apply_hook(&other, T0 + 8);
        assert_eq!(b.get("s").unwrap().pid, None);
        b.apply_agents(&Ok(vec![a]), T0 + 9);
        assert_eq!(b.get("s").unwrap().pid, None);
        assert_eq!(b.get("s").unwrap().agent, AgentId::Gemini);
    }

    #[test]
    fn reconciliacion_descubre_sesiones_sin_hooks() {
        let mut b = book();
        let r = Ok(vec![
            agent("x", "/home/a/p/sub", AgentState::Working),
            agent("y", "/home/a/otro", AgentState::Blocked),
            agent("z", "/home/a/p", AgentState::Idle),
            agent("q", "/home/a/p", AgentState::Other("rarísimo".into())),
        ]);
        assert!(b.apply_agents(&r, T0));
        let x = b.get("x").unwrap();
        assert_eq!(
            (
                x.state,
                x.source,
                x.project.as_deref(),
                x.name.as_deref(),
                x.pid,
                x.since_ms
            ),
            (
                St::Working,
                Source::Reconciled,
                Some("p"),
                Some("n"),
                Some(7),
                T0 - 5000
            )
        );
        assert_eq!(
            (st(&b, "y"), b.get("y").unwrap().project.clone()),
            (St::WaitingPermission, None)
        );
        assert_eq!((st(&b, "z"), st(&b, "q")), (St::Done, St::Unknown));
        assert!(!b.apply_agents(&r, T0 + 1), "idempotente");
        // un evento de hook pasa a mandar sobre el estado declarado
        b.apply_hook(&ev(1, "Stop", "x"), T0 + 2);
        assert_eq!(
            (st(&b, "x"), b.get("x").unwrap().source),
            (St::Done, Source::Hooks)
        );
        b.apply_agents(
            &Ok(vec![agent("x", "/home/a/p", AgentState::Working)]),
            T0 + 3,
        );
        assert_eq!(
            st(&b, "x"),
            St::Done,
            "el listado no pisa lo que dicen los hooks"
        );
    }

    #[test]
    fn reconciliacion_con_el_fixture_real_de_agentes() {
        let raw = std::fs::read(format!(
            "{}/tests/fixtures/agents/agents.2.1.330.json",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        let mut b = SessionBook::new();
        b.set_projects(vec![ProjectRoot {
            id: "a".into(),
            path: "/home/user/proyecto-a".into(),
        }]);
        assert!(b.apply_agents(&parse_agents(&raw), T0));
        assert_eq!(b.len(), 3);
        let s = b.snapshot();
        assert_eq!(
            s.projects[0].state,
            Some(St::WaitingPermission),
            "background `blocked`"
        );
        assert_eq!(s.external.len(), 2);
        assert!(s.external.iter().all(|v| v.state == St::Done));
    }

    #[test]
    fn ausente_y_sin_eventos_mas_de_2_min_pasa_a_ended() {
        let mut b = book();
        b.apply_hook(&ev(1, "UserPromptSubmit", "s"), T0);
        b.apply_hook(&ev(2, "PermissionRequest.bash", "s"), T0 + 10);
        let vacio = Ok(vec![]);
        assert!(
            !b.apply_agents(&vacio, T0 + ABSENT_GRACE_MS + 9),
            "justo en el límite (120 s sin eventos): aún no"
        );
        assert_eq!(st(&b, "s"), St::WaitingPermission);
        assert!(b.apply_agents(&vacio, T0 + 10 + ABSENT_GRACE_MS + 1));
        let s = b.get("s").unwrap();
        assert_eq!(
            (s.state, s.end_cause, s.pending.is_none()),
            (St::Ended, Some(EndCause::Reconcile), true)
        );
        // presente en el listado: nunca se termina, aunque no haya eventos
        let mut b = book();
        b.apply_hook(&ev(1, "Stop", "s"), T0);
        b.apply_agents(
            &Ok(vec![agent("s", "/home/a/p", AgentState::Idle)]),
            T0 + 3_000_000,
        );
        assert_eq!(st(&b, "s"), St::Done);
        // si reaparece tras terminar por reconciliación, vuelve
        let mut b = book();
        b.apply_hook(&ev(1, "Stop", "s"), T0);
        b.apply_agents(&Ok(vec![]), T0 + ABSENT_GRACE_MS + 1);
        assert_eq!(st(&b, "s"), St::Ended);
        b.apply_agents(
            &Ok(vec![agent("s", "/home/a/p", AgentState::Working)]),
            T0 + ABSENT_GRACE_MS + 2,
        );
        assert_eq!(st(&b, "s"), St::Working);
    }

    #[test]
    fn evento_reciente_protege_de_la_reconciliacion() {
        let mut b = book();
        b.apply_hook(&ev(1, "UserPromptSubmit", "s"), T0);
        b.apply_agents(&Ok(vec![]), T0 + 500_000);
        assert_eq!(st(&b, "s"), St::Ended);
        let mut b = book();
        b.apply_hook(&ev(1, "UserPromptSubmit", "s"), T0 + 499_000);
        b.apply_agents(&Ok(vec![]), T0 + 500_000);
        assert_eq!(st(&b, "s"), St::Working);
    }

    #[test]
    fn si_el_comando_falla_se_omite_la_reconciliacion() {
        let mut b = book();
        b.apply_hook(&ev(1, "UserPromptSubmit", "s"), T0);
        assert!(!b.apply_agents(&Err("claude: command not found".into()), T0 + 10_000_000));
        assert_eq!(st(&b, "s"), St::Working, "no termina nada por un fallo");
    }

    #[test]
    fn cuando_toca_reconciliar() {
        let mut b = book();
        assert!(!b.reconcile_due(T0), "sin sesiones no hay nada que vigilar");
        b.on_connect();
        assert!(b.reconcile_due(T0), "al conectar");
        b.apply_agents(&Ok(vec![]), T0);
        assert!(!b.reconcile_due(T0 + 1000));
        b.apply_hook(&ev(1, "UserPromptSubmit", "s"), T0 + 1000);
        assert!(!b.reconcile_due(T0 + RECONCILE_EVERY_MS - 1));
        assert!(
            b.reconcile_due(T0 + RECONCILE_EVERY_MS),
            "cada 30 s con el Panel visible y una sesión trabajando"
        );
        b.apply_agents(&Err("x".into()), T0 + RECONCILE_EVERY_MS);
        assert!(
            !b.reconcile_due(T0 + RECONCILE_EVERY_MS + 1),
            "un fallo no provoca insistencia inmediata"
        );
        // un hueco de eventos ya no provoca consulta (S51: por eventos)
        b.apply_hook(&ev(5, "Stop", "s"), T0 + RECONCILE_EVERY_MS + 2);
        assert!(
            !b.reconcile_due(T0 + 10 * RECONCILE_EVERY_MS),
            "en reposo (Done) no hay sondeo"
        );
    }

    #[test]
    fn on_connect_olvida_el_orden_del_helper_anterior() {
        let mut b = book();
        b.apply_hook(&ev(50, "UserPromptSubmit", "s"), T0);
        assert!(
            !b.apply_hook(&ev(1, "Stop", "s"), T0 + 1),
            "seq menor: descartado"
        );
        b.on_connect(); // helper nuevo: seq empieza de 1
        assert!(b.apply_hook(&ev(1, "Stop", "s"), T0 + 2));
        assert_eq!(st(&b, "s"), St::Done);
        assert!(b.reconcile_due(T0 + 2));
    }

    #[test]
    fn snapshot_incremental_solo_si_cambia_lo_visible() {
        let mut b = book();
        let s1 = b.take_changed().expect("la primera siempre se entrega");
        assert_eq!(
            (s1.rev, s1.projects.len(), s1.projects[0].state),
            (1, 1, None)
        );
        assert!(b.take_changed().is_none());
        b.apply_hook(&ev(1, "UserPromptSubmit", "s"), T0);
        let s2 = b.take_changed().unwrap();
        assert_eq!((s2.rev, s2.projects[0].state), (2, Some(St::Working)));
        // PreToolUse/PostToolUse con el mismo estado: nada visible cambia
        b.apply_hook(&ev(2, "PreToolUse.bash", "s"), T0 + 5);
        b.apply_hook(&ev(3, "PostToolUse.write", "s"), T0 + 6);
        assert!(b.take_changed().is_none());
        b.apply_hook(&ev(4, "PermissionRequest.bash", "s"), T0 + 7);
        let s3 = b.take_changed().unwrap();
        assert_eq!(
            s3.projects[0].sessions[0].pending.as_ref().unwrap().tool,
            "Bash"
        );
        assert_eq!(b.snapshot().rev, 3);
    }

    #[test]
    fn working_conserva_su_hora_de_inicio_absoluta_s35() {
        let mut b = book();
        b.apply_hook(&ev(1, "UserPromptSubmit", "s"), T0);
        b.apply_hook(&ev(2, "PreToolUse.bash", "s"), T0 + 60_000);
        b.apply_hook(&ev(3, "PostToolUse.write", "s"), T0 + 90_000);
        assert_eq!(
            b.get("s").unwrap().since_ms,
            T0,
            "los eventos que siguen en Working no mueven la hora"
        );
        assert_eq!(b.snapshot().projects[0].since_ms, Some(T0));
    }

    #[test]
    fn varios_proyectos_y_orden_estable() {
        let mut b = SessionBook::new();
        b.set_projects(vec![
            ProjectRoot {
                id: "b".into(),
                path: "/b".into(),
            },
            ProjectRoot {
                id: "a".into(),
                path: "/a".into(),
            },
        ]);
        b.apply_hook(&ev_cwd(1, "UserPromptSubmit", "s1", "/a"), T0);
        b.apply_hook(&ev_cwd(2, "Stop", "s2", "/a"), T0 + 1);
        let s = b.snapshot();
        assert_eq!(
            s.projects.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            ["b", "a"],
            "orden de pestañas"
        );
        assert_eq!(s.projects[0].state, None);
        assert_eq!(
            s.projects[1]
                .sessions
                .iter()
                .map(|v| v.session_id.as_str())
                .collect::<Vec<_>>(),
            ["s1", "s2"]
        );
    }

    // ---- Ronda 2 (QA 28): secuencias REALES de claude 2.1.330 con reconciliación simulada y reloj inyectado ----

    const FAST: u64 = RECONCILE_EVERY_MS;
    /// Margen máximo de atasco desde que el listado dice `idle`: espera del sondeo (10 s) + gracia (10 s) + holgura.
    const MAX_STUCK: u64 = FAST + STUCK_GRACE_MS + 1_000;

    /// Simulador: avanza el reloj en pasos de 500 ms desde `T0`, entrega los hooks `(t_ms, evento)` en su instante y
    /// ejecuta la reconciliación (`apply_agents` con `agents(t)`) cada vez que `reconcile_due` lo pide.
    /// `obs(t, &book)` se llama tras cada paso.
    fn simulate(
        b: &mut SessionBook,
        evs: &[(u64, Parsed)],
        agents: impl Fn(u64) -> Vec<AgentSession>,
        end: u64,
        mut obs: impl FnMut(u64, &SessionBook),
    ) {
        let (mut t, mut next) = (0, 0);
        while t <= end {
            while next < evs.len() && evs[next].0 <= t {
                b.apply_hook(&evs[next].1, T0 + evs[next].0);
                next += 1;
            }
            if b.reconcile_due(T0 + t) {
                b.apply_agents(&Ok(agents(t)), T0 + t);
            }
            obs(t, b);
            t += 500;
        }
    }
    /// Línea de tiempo del estado de `sid`.
    fn timeline(
        b: &mut SessionBook,
        evs: &[(u64, Parsed)],
        agents: impl Fn(u64) -> Vec<AgentSession>,
        end: u64,
        sid: &str,
    ) -> Vec<(u64, St)> {
        let mut tl = vec![];
        simulate(b, evs, agents, end, |t, b| {
            if let Some(s) = b.get(sid) {
                tl.push((t, s.state));
            }
        });
        tl
    }
    fn at(tl: &[(u64, St)], t: u64) -> St {
        tl.iter().rev().find(|(x, _)| *x <= t).unwrap().1
    }
    fn one(sid: &str, st: AgentState) -> Vec<AgentSession> {
        vec![agent(sid, "/home/a/p", st)]
    }
    fn first(tl: &[(u64, St)], st: St, from: u64) -> Option<u64> {
        tl.iter().find(|(t, s)| *t >= from && *s == st).map(|x| x.0)
    }

    #[test]
    fn real_3_permiso_denegado_en_tui_no_queda_atascado_d1() {
        // UserPromptSubmit, PreToolUse, PermissionRequest, Notification(permission_prompt) y nada más.
        let evs = [
            (0, ev(1, "UserPromptSubmit", "s")),
            (1_000, ev(2, "PreToolUse.write", "s")),
            (1_025, ev(3, "PermissionRequest.write", "s")),
            (7_000, ev(4, "Notification", "s")),
        ];
        let deny = 20_000;
        let listing = |t: u64| {
            one(
                "s",
                if t < 1_000 {
                    AgentState::Working
                } else if t < deny {
                    AgentState::Blocked
                } else {
                    AgentState::Idle
                },
            )
        };
        let mut b = book();
        let tl = timeline(&mut b, &evs, listing, deny + 60_000, "s");
        assert_eq!(at(&tl, 3_000), St::WaitingPermission);
        assert_eq!(
            at(&tl, deny - 500),
            St::WaitingPermission,
            "el listado `waiting` no limpia un permiso vivo"
        );
        let done = first(&tl, St::Done, deny).expect("debe salir de WaitingPermission");
        assert!(done - deny <= MAX_STUCK, "atascada {} ms", done - deny);
        assert!(tl
            .iter()
            .filter(|(t, _)| *t >= done)
            .all(|(_, s)| *s == St::Done));
        let s = b.get("s").unwrap();
        assert_eq!(
            (s.pending.is_none(), s.detail.as_deref()),
            (true, Some("reconciliado"))
        );
        assert_eq!(b.snapshot().projects[0].state, Some(St::Done));
    }

    #[test]
    fn real_4b_esc_en_el_dialogo_no_queda_atascado_d1() {
        // Esc cierra el diálogo a los 12 s sin más eventos; el listado pasa de `waiting` a `idle`.
        let evs = [
            (0, ev(1, "UserPromptSubmit", "s")),
            (1_000, ev(2, "PreToolUse.bash", "s")),
            (1_030, ev(3, "PermissionRequest.bash", "s")),
            (7_000, ev(4, "Notification", "s")),
        ];
        let esc = 12_000;
        let listing = |t: u64| {
            one(
                "s",
                if t < esc {
                    AgentState::Blocked
                } else {
                    AgentState::Idle
                },
            )
        };
        let mut b = book();
        let tl = timeline(&mut b, &evs, listing, esc + 40_000, "s");
        let done = first(&tl, St::Done, esc).unwrap();
        assert!(done - esc <= MAX_STUCK, "atascada {} ms", done - esc);
        assert!(b.get("s").unwrap().pending.is_none());
    }

    #[test]
    fn real_4_ctrl_c_a_mitad_de_turno_no_queda_trabajando_d2() {
        // UserPromptSubmit y nada más (sin Stop); el listado dice `idle` justo tras la interrupción.
        let evs = [(0, ev(1, "UserPromptSubmit", "s"))];
        let ctrl_c = 5_000;
        let listing = |t: u64| {
            one(
                "s",
                if t < ctrl_c {
                    AgentState::Working
                } else {
                    AgentState::Idle
                },
            )
        };
        let mut b = book();
        let tl = timeline(&mut b, &evs, listing, 90_000, "s");
        assert_eq!(at(&tl, ctrl_c - 500), St::Working, "busy no limpia nada");
        let done = first(&tl, St::Done, 0).unwrap();
        assert!(
            done >= STUCK_GRACE_MS && done - ctrl_c <= MAX_STUCK,
            "Done a los {done} ms"
        );
        assert_eq!(b.get("s").unwrap().detail.as_deref(), Some("reconciliado"));
    }

    #[test]
    fn carrera_idle_reciente_no_pisa_un_estado_vivo() {
        let mut b = book();
        b.apply_hook(&ev(1, "UserPromptSubmit", "s"), T0);
        b.apply_agents(&Ok(one("s", AgentState::Idle)), T0 + STUCK_GRACE_MS - 1);
        assert_eq!(
            st(&b, "s"),
            St::Working,
            "< 10 s desde el último evento: puede ser la carrera con el siguiente hook"
        );
        b.apply_agents(&Ok(one("s", AgentState::Idle)), T0 + STUCK_GRACE_MS);
        assert_eq!(st(&b, "s"), St::Done);
        // un hook posterior lo revive (el listado nunca es la última palabra frente a un evento nuevo)
        b.apply_hook(&ev(2, "PreToolUse.bash", "s"), T0 + STUCK_GRACE_MS + 1);
        assert_eq!(st(&b, "s"), St::Working);
        // `waiting` con permiso vivo no limpia nada; `busy` < 10 s tras el evento tampoco (carrera con el siguiente hook)
        b.apply_hook(&ev(3, "PermissionRequest.bash", "s"), T0 + 20_000);
        b.apply_agents(&Ok(one("s", AgentState::Blocked)), T0 + 60_000);
        b.apply_agents(
            &Ok(one("s", AgentState::Working)),
            T0 + 20_000 + STUCK_GRACE_MS - 1,
        );
        let s = b.get("s").unwrap();
        assert_eq!(
            (s.state, s.pending.is_some()),
            (St::WaitingPermission, true)
        );
    }

    /// O1 (QA 28): permiso aceptado en el TUI con una herramienta larga: el listado pasa de `waiting` a `busy` y, pasado el
    /// margen, el modelo vuelve a `Working` y limpia el pendiente sin esperar al `PostToolUse`.
    #[test]
    fn o1_permiso_aceptado_en_el_tui_con_herramienta_larga_vuelve_a_working() {
        let mut b = book();
        run(&mut b, &[ev(1, "UserPromptSubmit", "s")]);
        b.apply_hook(&ev(2, "PermissionRequest.bash", "s"), T0 + 1_000);
        assert_eq!(st(&b, "s"), St::WaitingPermission);
        b.apply_agents(&Ok(one("s", AgentState::Blocked)), T0 + 3_000);
        assert_eq!(
            st(&b, "s"),
            St::WaitingPermission,
            "mientras el listado diga `waiting`, permiso"
        );
        b.apply_agents(
            &Ok(one("s", AgentState::Working)),
            T0 + 1_000 + STUCK_GRACE_MS,
        );
        let s = b.get("s").unwrap();
        assert_eq!(
            (s.state, s.pending.is_none(), s.since_ms),
            (St::Working, true, T0 + 1_000 + STUCK_GRACE_MS)
        );
        // el PostToolUse tardío no rompe nada y el Stop cierra
        b.apply_hook(&post_same_call(3, "s"), T0 + 40_000);
        b.apply_hook(&ev(4, "Stop", "s"), T0 + 41_000);
        assert_eq!(st(&b, "s"), St::Done);
    }

    /// O2 (QA 28): `waitingFor: "input needed"` es una pregunta (WaitingInput), no un permiso; con Esc el listado vuelve a
    /// `idle` y la sesión sale de ahí sin hooks.
    #[test]
    fn o2_input_needed_del_listado_es_espera_no_permiso() {
        let ask = |state, wf: &str| {
            let mut a = agent("s", "/home/a/p", state);
            a.extra.insert("waitingFor".into(), wf.into());
            Ok(vec![a])
        };
        let mut b = book();
        b.apply_hook(&ev(1, "UserPromptSubmit", "s"), T0);
        b.apply_hook(&ev(2, "PermissionRequest.bash", "s"), T0 + 500); // AskUserQuestion también emite PermissionRequest
        b.apply_agents(&ask(AgentState::Blocked, "input needed"), T0 + 2_000);
        let s = b.get("s").unwrap();
        assert_eq!((s.state, s.pending.is_none()), (St::WaitingInput, true));
        assert_eq!(b.snapshot().count(St::WaitingPermission), 0);
        assert_eq!(b.snapshot().count(St::WaitingInput), 1);
        // «permission prompt» sigue siendo un permiso
        let mut b2 = book();
        b2.apply_hook(&ev(1, "UserPromptSubmit", "s"), T0);
        b2.apply_agents(&ask(AgentState::Blocked, "permission prompt"), T0 + 2_000);
        assert_eq!(st(&b2, "s"), St::WaitingPermission);
        // Esc: el listado dice `idle` (sin hooks) -> Done pasado el margen
        b.apply_agents(&ask(AgentState::Idle, ""), T0 + 2_000 + STUCK_GRACE_MS);
        assert_eq!(st(&b, "s"), St::Done);
        // sesión solo del listado: `waiting`+input -> WaitingInput; un diálogo cualquiera (`dialog open`, visto en 2.1.330) tampoco es permiso
        let mut b3 = book();
        b3.apply_agents(&ask(AgentState::Blocked, "input needed"), T0);
        assert_eq!(st(&b3, "s"), St::WaitingInput);
        let mut b4 = book();
        b4.apply_agents(&ask(AgentState::Blocked, "dialog open"), T0);
        assert_eq!(st(&b4, "s"), St::WaitingInput);
        // sin `waitingFor` (formato antiguo) sigue siendo permiso
        let mut b5 = book();
        b5.apply_agents(&Ok(one("s", AgentState::Blocked)), T0);
        assert_eq!(st(&b5, "s"), St::WaitingPermission);
    }

    /// Sin hooks (listado como única fuente) el estado SIGUE al listado, no solo al crearse.
    #[test]
    fn sesion_solo_del_listado_sigue_los_cambios_del_listado() {
        let mut b = book();
        b.apply_agents(&Ok(one("s", AgentState::Working)), T0);
        assert_eq!(st(&b, "s"), St::Working);
        b.apply_agents(&Ok(one("s", AgentState::Idle)), T0 + 30_000);
        assert_eq!(st(&b, "s"), St::Done);
        b.apply_agents(&Ok(one("s", AgentState::Blocked)), T0 + 60_000);
        assert_eq!(st(&b, "s"), St::WaitingPermission);
    }

    #[test]
    fn live_count_excluye_ended_y_la_purga_no_tiene_plazo() {
        let mut b = book();
        run(
            &mut b,
            &[ev(1, "SessionStart", "s"), ev(2, "UserPromptSubmit", "s")],
        );
        b.apply_hook(&ev(4, "SessionEnd", "s"), T0 + 7);
        assert_eq!(b.snapshot().live_count(), 0, "Ended no cuenta");
        assert_eq!(
            b.next_due(T0 + 7),
            None,
            "la purga no programa plazos: se hace con tick en el siguiente mensaje"
        );
        assert!(b.tick(T0 + 7 + PURGE_ENDED_MS) && b.is_empty());
    }

    #[test]
    fn waiting_del_listado_con_working_sin_pending_marca_permiso_sin_inventar_pending() {
        let mut b = book();
        b.apply_hook(&ev(1, "UserPromptSubmit", "s"), T0);
        assert!(b.apply_agents(&Ok(one("s", AgentState::Blocked)), T0 + 1_000));
        let s = b.get("s").unwrap();
        assert_eq!(
            (s.state, s.pending.is_none(), s.since_ms),
            (St::WaitingPermission, true, T0 + 1_000)
        );
        // ese mismo estado se mantiene mientras el listado diga `waiting`
        b.apply_agents(&Ok(one("s", AgentState::Blocked)), T0 + 30_000);
        assert_eq!(st(&b, "s"), St::WaitingPermission);
        // la herramienta termina (PostToolUse sin pendiente) -> vuelve a Working; Stop -> Done
        b.apply_hook(&post_same_call(2, "s"), T0 + 31_000);
        assert_eq!(st(&b, "s"), St::Working);
        b.apply_hook(&ev(3, "Stop", "s"), T0 + 32_000);
        assert_eq!(st(&b, "s"), St::Done);
        // y si se deniega (nada más), `idle` lo saca
        let mut b = book();
        b.apply_hook(&ev(1, "UserPromptSubmit", "s"), T0);
        b.apply_agents(&Ok(one("s", AgentState::Blocked)), T0 + 1_000);
        b.apply_agents(&Ok(one("s", AgentState::Idle)), T0 + 20_000);
        assert_eq!(st(&b, "s"), St::Done);
    }

    #[test]
    fn d6_s52_waiting_input_se_sondea_con_panel_visible_y_se_cura_con_idle() {
        let every = RECONCILE_EVERY_MS;
        let mut b = book();
        b.apply_agents(&Ok(vec![]), T0);
        b.apply_hook(&ev(1, "UserPromptSubmit", "s"), T0 + 1);
        let mut a = agent("s", "/home/a/p", AgentState::Blocked);
        a.extra.insert("waitingFor".into(), "input needed".into());
        b.apply_agents(&Ok(vec![a]), T0 + 2_000);
        assert_eq!(st(&b, "s"), St::WaitingInput);
        assert_eq!(
            b.next_due(T0 + 2_500),
            Some(T0 + 2_000 + every),
            "Panel visible + Espera: se programa la reconciliación"
        );
        // Esc en «Espera» no emite hook: el listado `idle` la cura
        b.apply_agents(&Ok(one("s", AgentState::Idle)), T0 + 2_000 + every);
        assert_eq!(st(&b, "s"), St::Done);
        assert_eq!(b.next_due(T0 + every + 2_001), None);
        // con el Panel oculto, Espera no programa nada
        b.apply_hook(&ev(3, "UserPromptSubmit", "s"), T0 + every + 2_002);
        b.apply_hook(&notif_input(4, "s"), T0 + every + 2_003);
        assert_eq!(st(&b, "s"), St::WaitingInput);
        b.set_panel_visible(false);
        assert_eq!(b.next_due(T0 + every + 4), None);
        assert!(!b.reconcile_due(T0 + 100 * every));
    }

    #[test]
    fn politica_s51_plazos_con_panel_visible_u_oculto_y_con_o_sin_sesiones_activas() {
        let every = RECONCILE_EVERY_MS;
        let mut b = book();
        b.apply_agents(&Ok(vec![]), T0); // consulta de conexión ya hecha
                                         // visible + sin sesiones: nada
        assert_eq!(b.next_due(T0 + 1), None);
        // visible + sesión trabajando: 30 s después de la última consulta
        b.apply_hook(&ev(1, "UserPromptSubmit", "s"), T0 + 2);
        assert_eq!(b.next_due(T0 + 2), Some(T0 + every));
        assert!(!b.reconcile_due(T0 + every - 1) && b.reconcile_due(T0 + every));
        // visible + permiso: igual
        b.apply_hook(&ev(2, "PermissionRequest.bash", "s"), T0 + 3);
        assert_eq!(b.next_due(T0 + 3), Some(T0 + every));
        // visible + solo sesiones en reposo (Done/Error): nada
        b.apply_hook(&ev(3, "Stop", "s"), T0 + 4);
        assert_eq!(b.next_due(T0 + 4), None);
        // Panel oculto con una sesión trabajando: cero plazos
        b.apply_hook(&ev(4, "UserPromptSubmit", "s"), T0 + 5);
        b.set_panel_visible(false);
        assert_eq!(b.next_due(T0 + 6), None);
        assert!(!b.reconcile_due(T0 + 100 * every));
        // mostrar el Panel pide una consulta inmediata (y solo al pasar de oculto a visible)
        b.set_panel_visible(true);
        assert_eq!(b.next_due(T0 + 7), Some(T0 + 7));
        b.apply_agents(&Ok(vec![]), T0 + 7);
        b.set_panel_visible(true);
        assert!(
            !b.reconcile_due(T0 + 8),
            "enfocar un Panel ya visible no repite la consulta"
        );
        // «Actualizar»
        b.request_refresh();
        assert!(b.reconcile_due(T0 + 9));
        // al reconectar el helper, aunque el Panel esté oculto
        b.apply_agents(&Ok(vec![]), T0 + 9);
        b.set_panel_visible(false);
        assert!(!b.reconcile_due(T0 + 10));
        b.on_connect();
        assert!(b.reconcile_due(T0 + 10));
    }

    /// D2 (QA 29, S51): una sesión nacida DESPUÉS de conectar aparece por su hook, sin consulta al listado.
    #[test]
    fn una_sesion_nacida_tras_conectar_aparece_por_su_hook() {
        let mut b = book();
        b.on_connect();
        b.apply_agents(&Ok(vec![]), T0);
        assert_eq!(b.snapshot().live_count(), 0);
        b.apply_hook(&ev(1, "SessionStart", "nueva"), T0 + 60_000);
        assert_eq!(b.snapshot().live_count(), 1);
        // cualquier hook de una sesión desconocida la crea
        b.apply_hook(
            &ev_cwd(2, "PostToolUse.write", "otra", "/home/a/p"),
            T0 + 61_000,
        );
        b.apply_hook(&ev(3, "Stop", "tercera"), T0 + 62_000);
        assert_eq!(b.snapshot().live_count(), 3);
    }

    /// D1 (QA 29): la `permission_prompt` tardía no borra el origen «listado» de `WaitingInput`.
    #[test]
    fn d1_notificacion_que_no_cambia_el_estado_no_borra_from_listing() {
        let mut b = book();
        b.apply_hook(&ev(1, "UserPromptSubmit", "s"), T0);
        b.apply_hook(&ev(2, "PermissionRequest.bash", "s"), T0 + 1_800);
        let mut a = agent("s", "/home/a/p", AgentState::Blocked);
        a.extra.insert("waitingFor".into(), "input needed".into());
        b.apply_agents(&Ok(vec![a]), T0 + 3_200);
        b.apply_hook(&ev(3, "Notification", "s"), T0 + 7_000);
        assert_eq!(st(&b, "s"), St::WaitingInput);
        b.apply_agents(&Ok(one("s", AgentState::Idle)), T0 + 60_000);
        assert_eq!(st(&b, "s"), St::Done);
    }

    #[test]
    fn real_1_turno_sin_herramientas_idle_prompt_no_cambia_done_s44() {
        let evs = [
            (0, ev(1, "SessionStart", "s")),
            (100, ev(2, "UserPromptSubmit", "s")),
            (900, ev(3, "Stop", "s")),
            (60_500, ev(4, "Notification.idle", "s")),
        ];
        let listing = |t: u64| {
            one(
                "s",
                if (100..900).contains(&t) {
                    AgentState::Working
                } else {
                    AgentState::Idle
                },
            )
        };
        let mut b = book();
        let tl = timeline(&mut b, &evs, listing, 120_000, "s");
        assert_eq!(at(&tl, 0), St::Done);
        assert_eq!(at(&tl, 500), St::Working);
        assert!(
            tl.iter()
                .filter(|(t, _)| *t >= 1_000)
                .all(|(_, s)| *s == St::Done),
            "nunca WaitingInput tras idle_prompt"
        );
        assert_eq!(b.get("s").unwrap().last_event, "Notification");
    }

    #[test]
    fn real_2_permiso_aceptado_en_tui_y_nunca_se_da_por_terminada() {
        let evs = [
            (0, ev(1, "UserPromptSubmit", "s")),
            (1_000, ev(2, "PreToolUse.write", "s")),
            (1_025, ev(3, "PermissionRequest.write", "s")),
            (7_000, ev(4, "Notification", "s")),
            (12_000, post_same_call(5, "s")),
            (12_600, ev(6, "Stop", "s")),
        ];
        // `busy` -> `waiting` mientras el diálogo (1 s..12 s) -> `busy` -> `idle`
        let listing = |t: u64| {
            one(
                "s",
                if (1_000..12_000).contains(&t) {
                    AgentState::Blocked
                } else if t < 12_600 {
                    AgentState::Working
                } else {
                    AgentState::Idle
                },
            )
        };
        let mut b = book();
        let tl = timeline(&mut b, &evs, listing, 60_000, "s");
        assert_eq!(at(&tl, 8_000), St::WaitingPermission);
        assert_eq!(at(&tl, 12_500), St::Working);
        assert!(
            tl.iter()
                .filter(|(t, _)| *t < 12_600)
                .all(|(_, s)| *s != St::Done),
            "no se pisa un turno vivo"
        );
        assert!(tl
            .iter()
            .filter(|(t, _)| *t >= 12_600)
            .all(|(_, s)| *s == St::Done));
        assert!(b.get("s").unwrap().pending.is_none());
    }

    #[test]
    fn real_5_exit_y_7_resume_misma_sesion_sin_duplicar() {
        let evs = [
            (0, ev(1, "SessionStart", "s")),
            (500, ev(2, "UserPromptSubmit", "s")),
            (1_000, ev(3, "Stop", "s")),
            (5_000, ev(4, "SessionEnd", "s")),
            (60_000, ev(5, "SessionStart", "s")), // --resume: mismo session_id
            (60_500, ev(6, "UserPromptSubmit", "s")),
            (62_000, ev(7, "Stop", "s")),
        ];
        // el listado sigue devolviendo la sesión (idle) tras /exit: no la revive
        let listing = |_t: u64| one("s", AgentState::Idle);
        let mut b = book();
        let tl = timeline(&mut b, &evs, listing, 90_000, "s");
        assert_eq!(at(&tl, 6_000), St::Ended);
        assert_eq!(
            at(&tl, 59_500),
            St::Ended,
            "el listado no revive una sesión terminada por hook"
        );
        assert_eq!(at(&tl, 60_000), St::Done);
        assert_eq!(at(&tl, 61_000), St::Working);
        assert_eq!(at(&tl, 63_000), St::Done);
        assert_eq!(b.len(), 1);
    }

    #[test]
    fn real_6_dos_sesiones_una_en_permiso_y_otra_trabajando() {
        // A (en permiso 3 s..14 s, aceptado) y B (trabaja 2 s..9 s y 16 s..20 s) intercaladas.
        let evs = [
            (0, ev(1, "UserPromptSubmit", "a")),
            (2_000, ev(2, "UserPromptSubmit", "b")),
            (3_000, ev(3, "PreToolUse.write", "a")),
            (3_025, ev(4, "PermissionRequest.write", "a")),
            (9_000, ev(5, "Stop", "b")),
            (14_000, post_same_call(6, "a")),
            (14_500, ev(7, "Stop", "a")),
            (16_000, ev(8, "UserPromptSubmit", "b")),
            (20_000, ev(9, "Stop", "b")),
            (25_000, ev(10, "SessionEnd", "a")),
            (26_000, ev(11, "SessionEnd", "b")),
        ];
        let listing = |t: u64| {
            let a = if (3_000..14_000).contains(&t) {
                AgentState::Blocked
            } else if t < 14_500 {
                AgentState::Working
            } else {
                AgentState::Idle
            };
            let bb = if (2_000..9_000).contains(&t) || (16_000..20_000).contains(&t) {
                AgentState::Working
            } else {
                AgentState::Idle
            };
            vec![agent("a", "/home/a/p", a), agent("b", "/home/a/p", bb)]
        };
        let mut b = book();
        let mut proj = vec![];
        simulate(&mut b, &evs, listing, 40_000, |t, b| {
            proj.push((t, b.snapshot().projects[0].state, b.snapshot().live_count()))
        });
        let p = |t: u64| *proj.iter().rev().find(|x| x.0 <= t).unwrap();
        assert_eq!(p(8_000).1, Some(St::WaitingPermission));
        assert_eq!(
            p(12_000).1,
            Some(St::WaitingPermission),
            "B pasa a Done pero A sigue pidiendo permiso"
        );
        assert_eq!(p(15_000).1, Some(St::Done));
        assert_eq!(p(17_000).1, Some(St::Working));
        assert_eq!(p(21_000).1, Some(St::Done));
        assert_eq!((p(21_000).2, p(30_000).2), (2, 0), "Ended no cuenta");
        assert_eq!(b.snapshot().projects[0].state, None);
    }

    // ---- story 30: bandeja de permisos ----
    fn pedir(b: &mut SessionBook, seq: u64, sid: &str, gen: usize) {
        b.apply_hook(&ev(seq, "PermissionRequest.bash", sid), T0);
        b.tag_pending(sid, seq, gen);
    }

    #[test]
    fn decision_enviada_retira_la_peticion_y_la_sesion_vuelve_a_working() {
        let mut b = book();
        pedir(&mut b, 5, "s", 1);
        let p = b.pending_of("s").unwrap().clone();
        assert_eq!((p.seq, p.gen, p.expired), (5, 1, false));
        assert!(!b.decision_applied("s", 4, T0 + 1), "otro seq: nada");
        assert!(!b.decision_applied("otra", 5, T0 + 1), "otra sesión: nada");
        assert_eq!(st(&b, "s"), St::WaitingPermission);
        assert!(b.decision_applied("s", 5, T0 + 1));
        assert_eq!(st(&b, "s"), St::Working);
        assert!(b.pending_of("s").is_none());
        assert!(
            !b.decision_applied("s", 5, T0 + 2),
            "una segunda aplicación no hace nada"
        );
    }

    #[test]
    fn la_peticion_caduca_a_los_55_s_sin_decidir_por_defecto() {
        let mut b = book();
        pedir(&mut b, 1, "s", 1);
        assert!(!b.tick(T0 + PERMISSION_WAIT_MS - 1));
        assert!(!b.pending_of("s").unwrap().expired);
        assert!(
            b.tick(T0 + PERMISSION_WAIT_MS),
            "a los 55 s la petición caduca"
        );
        assert!(b.pending_of("s").unwrap().expired);
        assert_eq!(
            st(&b, "s"),
            St::WaitingPermission,
            "caducar no cambia el estado: el diálogo de claude sigue vivo"
        );
        assert!(
            !b.tick(T0 + PERMISSION_WAIT_MS + 1),
            "ya caducada: sin más cambios"
        );
        // la caducidad no es una decisión: `decision_applied` con la petición caducada solo la retiraría si el driver la enviara,
        // y el driver descarta las caducadas (ver tests/panel_driver.rs)
        assert!(
            b.snapshot().projects[0].sessions[0]
                .pending
                .as_ref()
                .unwrap()
                .expired
        );
    }

    #[test]
    fn el_plazo_de_caducidad_solo_existe_con_el_panel_visible() {
        let mut b = book();
        pedir(&mut b, 1, "s", 1);
        b.last_reconcile_ms = Some(T0);
        b.want_reconcile = false;
        let sondeo = T0 + RECONCILE_EVERY_MS;
        assert_eq!(
            b.next_wake(T0),
            Some(sondeo),
            "30 s de sondeo < 55 s de caducidad"
        );
        b.last_reconcile_ms = Some(T0 + 40_000);
        assert_eq!(
            b.next_wake(T0 + 40_000),
            Some(T0 + PERMISSION_WAIT_MS),
            "la caducidad llega antes que el siguiente sondeo"
        );
        b.set_panel_visible(false);
        b.want_reconcile = false;
        assert_eq!(
            b.next_wake(T0 + 40_000),
            Some(T0 + PERMISSION_STALE_MS),
            "Panel oculto: ni sondeo ni plazo de 55 s; solo el disparo único de 120 s (S83)"
        );
        assert!(b.tick(T0 + PERMISSION_WAIT_MS + 5), "la caducidad de 55 s con el Panel oculto se aplica al siguiente mensaje o al mostrarlo");
        // una vez caducada ya no hay plazo
        b.set_panel_visible(true);
        b.want_reconcile = false;
        b.last_reconcile_ms = Some(T0 + 60_000);
        assert_eq!(b.next_wake(T0 + 60_000), Some(T0 + 90_000));
    }

    #[test]
    fn cambio_de_helper_invalida_las_peticiones_pero_no_borra_la_tarjeta() {
        let mut b = book();
        pedir(&mut b, 1, "s", 1);
        b.on_connect();
        let p = b.pending_of("s").unwrap();
        assert!(
            p.expired,
            "el seq de un helper nuevo empezaría de cero: decidir respondería otra petición"
        );
        assert_eq!(st(&b, "s"), St::WaitingPermission);
        // una petición NUEVA del helper nuevo sí es decidible
        pedir(&mut b, 1, "s", 2);
        assert!(!b.pending_of("s").unwrap().expired);
        assert!(b.mark_expired("s", 1));
        assert!(!b.mark_expired("s", 1), "ya caducada");
        assert!(!b.mark_expired("s", 9), "otro seq");
    }

    #[test]
    fn respondiendo_en_el_terminal_los_hooks_posteriores_retiran_la_peticion() {
        // allow/deny en el TUI: el hook sigue vivo (QA 18); PostToolUse/PreToolUse de la misma llamada, o Stop, limpian el pendiente
        for fin in ["Stop", "PostToolUse"] {
            let mut b = book();
            pedir(&mut b, 1, "s", 1);
            let e = if fin == "Stop" {
                ev(2, "Stop", "s")
            } else {
                post_same_call(2, "s")
            };
            let e = if fin == "PostToolUse" {
                // el PermissionRequest.bash y el PostToolUse.write son de capturas distintas: misma llamada = misma entrada
                let mut raw = e.raw.clone();
                raw["tool_name"] = fixture("PermissionRequest.bash")["tool_name"].clone();
                raw["tool_input"] = fixture("PermissionRequest.bash")["tool_input"].clone();
                parse(&HookEvent {
                    codex_pid: None,
                    seq: 2,
                    event: "PostToolUse".into(),
                    session_id: "s".into(),
                    cwd: "/home/a/p".into(),
                    transcript: None,
                    agent: None,
                    raw,
                })
            } else {
                e
            };
            b.apply_hook(&e, T0 + 100);
            assert!(b.pending_of("s").is_none(), "{fin}");
        }
    }

    #[test]
    fn cwd_con_puntos_se_normaliza_antes_del_mapeo() {
        let b = {
            let mut b = SessionBook::new();
            b.set_projects(vec![
                ProjectRoot {
                    id: "p".into(),
                    path: "/mnt/c/x/proy".into(),
                },
                ProjectRoot {
                    id: "p2".into(),
                    path: r"C:\x\proy2".into(),
                },
            ]);
            b
        };
        assert_eq!(
            b.project_of("/mnt/c/x/proy/../proy2/q").as_deref(),
            Some("p2")
        );
        assert_eq!(b.project_of("/mnt/c/x/./proy/sub/..").as_deref(), Some("p"));
        assert_eq!(b.project_of("/mnt/c/x/proy/../../y"), None);
        assert_eq!(
            b.project_of("/mnt/c/x/proy/../../../../proy"),
            None,
            "`..` sobre la raíz se queda en la raíz"
        );
        assert_eq!(b.project_of(r"C:\x\proy2\a\..\b").as_deref(), Some("p2"));
    }

    // ---- story 45 (FR-34, S77): sesiones externas sin estado obsoleto ----
    const EXT: &str = "/home/a/alicia-agent";
    fn pedir_ext(b: &mut SessionBook, seq: u64, sid: &str, at: u64) {
        b.apply_hook(&ev_cwd(seq, "PermissionRequest.bash", sid, EXT), at);
        b.tag_pending(sid, seq, 1);
    }

    #[test]
    fn s45_permiso_sin_hooks_caduca_a_los_120_s_sin_repromocion_por_el_listado() {
        let mut b = book();
        pedir_ext(&mut b, 1, "x", T0);
        assert!(b.get("x").unwrap().project.is_none(), "sesión externa");
        assert!(
            !b.tick(T0 + PERMISSION_STALE_MS - 1) || b.pending_of("x").is_some_and(|p| p.expired),
            "antes del plazo solo cambia la caducidad de 55 s"
        );
        assert_eq!(st(&b, "x"), St::WaitingPermission);
        assert!(b.tick(T0 + PERMISSION_STALE_MS));
        let s = b.get("x").unwrap();
        assert_eq!(
            (s.state, s.pending.is_none(), s.detail.as_deref()),
            (St::Unknown, true, Some(STALE_DETAIL))
        );
        // el listado dice «waiting» (diálogo que parece abierto): sin hook nuevo NO vuelve a «Permiso»
        for k in 1..5 {
            b.apply_agents(
                &Ok(vec![agent("x", EXT, AgentState::Blocked)]),
                T0 + PERMISSION_STALE_MS + k * 30_000,
            );
            b.tick(T0 + PERMISSION_STALE_MS + k * 30_000);
            assert_eq!(st(&b, "x"), St::Unknown, "ronda {k}");
        }
        assert_eq!(b.snapshot().count(St::WaitingPermission), 0);
        // reposo en el listado: terminó
        b.apply_agents(&Ok(vec![agent("x", EXT, AgentState::Idle)]), T0 + 400_000);
        assert_eq!(st(&b, "x"), St::Done);
    }

    #[test]
    fn s45_un_hook_nuevo_repromueve_y_una_sesion_solo_del_listado_tambien_caduca() {
        let mut b = book();
        pedir_ext(&mut b, 1, "x", T0);
        b.tick(T0 + PERMISSION_STALE_MS);
        assert_eq!(st(&b, "x"), St::Unknown);
        pedir_ext(&mut b, 2, "x", T0 + 200_000);
        assert_eq!(
            st(&b, "x"),
            St::WaitingPermission,
            "un PermissionRequest nuevo SÍ es señal de vida"
        );
        assert!(b.pending_of("x").is_some());
        b.tick(T0 + 200_000 + PERMISSION_STALE_MS);
        assert_eq!(st(&b, "x"), St::Unknown, "y vuelve a caducar");
        // descubierta solo por `claude agents` (sin hooks), «waiting» desde hace horas
        let mut c = book();
        let mut a = agent("r", EXT, AgentState::Blocked);
        a.started_at_ms = Some(T0);
        c.apply_agents(&Ok(vec![a.clone()]), T0 + 3 * 3_600_000);
        assert_eq!(st(&c, "r"), St::WaitingPermission, "recién descubierta");
        c.tick(T0 + 3 * 3_600_000);
        assert_eq!(st(&c, "r"), St::Unknown, "«Permiso» de horas sin hook vivo");
        c.apply_agents(&Ok(vec![a]), T0 + 3 * 3_600_000 + 30_000);
        assert_eq!(st(&c, "r"), St::Unknown, "el listado no la repromueve");
    }

    #[test]
    fn s45_resolver_en_el_tui_con_hook_sale_de_permiso_sin_esperar_al_plazo() {
        let mut b = book();
        pedir_ext(&mut b, 1, "x", T0);
        b.apply_hook(&ev_cwd(2, "Stop", "x", EXT), T0 + 20_000);
        assert_eq!(st(&b, "x"), St::Done);
        b.tick(T0 + PERMISSION_STALE_MS + 1);
        assert_eq!(
            st(&b, "x"),
            St::Done,
            "la caducidad solo afecta a «Permiso»"
        );
    }

    #[test]
    fn s45_el_plazo_de_120_s_es_un_disparo_unico_tambien_con_el_panel_oculto() {
        let mut b = book();
        pedir_ext(&mut b, 1, "x", T0);
        b.want_reconcile = false;
        b.tick(T0 + PERMISSION_WAIT_MS); // la petición ya caducó (55 s): queda solo el plazo de 120 s
        b.last_reconcile_ms = Some(T0 + 100_000);
        assert_eq!(
            b.next_wake(T0 + 100_000),
            Some(T0 + PERMISSION_STALE_MS),
            "antes que el siguiente sondeo (130 s)"
        );
        b.tick(T0 + PERMISSION_STALE_MS);
        // ya degradada: ni plazo de caducidad ni sondeo (Unknown no es activa) -> el hilo del driver duerme sin plazo
        assert_eq!(
            b.next_wake(T0 + PERMISSION_STALE_MS),
            None,
            "disparo único: nada periódico después"
        );
        // Panel oculto en reposo: cero plazos
        let mut h = book();
        pedir_ext(&mut h, 1, "y", T0);
        h.set_panel_visible(false);
        h.want_reconcile = false;
        assert_eq!(
            h.next_wake(T0),
            Some(T0 + PERMISSION_STALE_MS),
            "S83: un único disparo a 120 s también con el Panel oculto"
        );
        assert!(
            !h.reconcile_due(T0 + 10 * PERMISSION_STALE_MS),
            "Panel oculto: cero consultas (S51)"
        );
        assert!(
            h.tick(T0 + PERMISSION_STALE_MS),
            "se aplica al siguiente mensaje / al mostrar el Panel"
        );
        assert_eq!(st(&h, "y"), St::Unknown);
    }

    #[test]
    fn s83_panel_oculto_el_disparo_de_120_s_baja_la_cuenta_y_sin_permisos_no_hay_plazo() {
        // reloj simulado: simula lo que hace el driver (dormir hasta `next_wake`, `tick`, instantánea)
        let mut b = book();
        b.set_panel_visible(false);
        b.want_reconcile = false;
        assert_eq!(
            b.next_wake(T0),
            None,
            "0 sesiones en Permiso: 0 despertares (S51)"
        );
        pedir_ext(&mut b, 1, "x", T0 + 10_000);
        pedir_ext(&mut b, 2, "y", T0 + 40_000);
        b.take_changed();
        assert_eq!(b.snapshot().count(St::WaitingPermission), 2);
        // 1.er disparo: la sesión en Permiso MÁS ANTIGUA
        let due = b.next_wake(T0 + 40_000).unwrap();
        assert_eq!(due, T0 + 10_000 + PERMISSION_STALE_MS);
        assert!(b.tick(due));
        let snap = b
            .take_changed()
            .expect("la instantánea cambia: insignia y barra se refrescan");
        assert_eq!(snap.count(St::WaitingPermission), 1);
        assert!(!b.reconcile_due(due), "ninguna consulta a claude agents");
        // 2.º disparo para la otra; luego nada
        let due2 = b.next_wake(due).unwrap();
        assert_eq!(due2, T0 + 40_000 + PERMISSION_STALE_MS);
        assert!(b.tick(due2));
        assert_eq!(b.take_changed().unwrap().count(St::WaitingPermission), 0);
        assert_eq!(
            b.next_wake(due2),
            None,
            "sin sesiones en Permiso vuelve a 0 despertares"
        );
        assert!(!b.reconcile_due(due2 + 10 * PERMISSION_STALE_MS));
    }

    #[test]
    fn d3_al_abrir_una_fila_externa_degradada_su_tarjeta_conserva_sin_confirmar_y_se_puede_descartar(
    ) {
        let mut b = book();
        pedir_ext(&mut b, 1, "x", T0);
        b.tick(T0 + PERMISSION_STALE_MS);
        assert_eq!(
            b.snapshot().external[0].detail.as_deref(),
            Some(STALE_DETAIL)
        );
        // «Abrir»: la carpeta pasa a ser un proyecto (pestaña) y la sesión a su tarjeta
        b.set_projects(vec![ProjectRoot {
            id: "alicia".into(),
            path: EXT.into(),
        }]);
        let snap = b.snapshot();
        assert!(snap.external.is_empty());
        let s = &snap.projects[0].sessions[0];
        assert_eq!(
            (s.state, s.detail.as_deref()),
            (St::Unknown, Some(STALE_DETAIL)),
            "la tarjeta conserva «sin confirmar»"
        );
        // «Descartar» desde la tarjeta: la oculta hasta un hook posterior
        assert!(b.dismiss("x"));
        assert!(b.snapshot().projects[0].sessions.is_empty());
        b.apply_hook(&ev_cwd(2, "PreToolUse.bash", "x", EXT), T0 + 200_000);
        assert_eq!(b.snapshot().projects[0].sessions[0].state, St::Working);
        assert_eq!(
            b.snapshot().projects[0].sessions[0].detail,
            None,
            "un hook nuevo borra «sin confirmar»"
        );
    }

    #[test]
    fn s45_descartar_oculta_la_fila_hasta_un_hook_posterior_y_no_toca_el_estado() {
        let mut b = book();
        pedir_ext(&mut b, 1, "x", T0);
        b.apply_hook(&ev_cwd(2, "UserPromptSubmit", "y", EXT), T0);
        b.take_changed();
        b.tick(T0 + PERMISSION_STALE_MS);
        assert_eq!(b.snapshot().external.len(), 2);
        assert!(b.dismiss("x"));
        assert!(!b.dismiss("x"), "ya oculta");
        assert!(!b.dismiss("nadie"));
        let snap = b.take_changed().expect("la fila desaparece del Panel");
        assert_eq!(
            snap.external
                .iter()
                .map(|s| s.session_id.as_str())
                .collect::<Vec<_>>(),
            ["y"]
        );
        assert_eq!(
            b.get("x").unwrap().state,
            St::Unknown,
            "el modelo conserva la sesión (acción local)"
        );
        // ni el listado ni el paso del tiempo la devuelven
        b.apply_agents(
            &Ok(vec![
                agent("x", EXT, AgentState::Blocked),
                agent("y", EXT, AgentState::Working),
            ]),
            T0 + 300_000,
        );
        b.tick(T0 + 900_000);
        assert!(b.snapshot().external.iter().all(|s| s.session_id != "x"));
        assert_eq!(
            b.snapshot().live_count(),
            1,
            "los recuentos tampoco la cuentan"
        );
        // un evento nuevo de esa sesión la hace reaparecer
        b.apply_hook(&ev_cwd(3, "UserPromptSubmit", "x", EXT), T0 + 1_000_000);
        assert!(b
            .snapshot()
            .external
            .iter()
            .any(|s| s.session_id == "x" && s.state == St::Working));
        // y se puede volver a descartar
        assert!(b.dismiss("x"));
        assert!(b.snapshot().external.iter().all(|s| s.session_id != "x"));
    }

    #[test]
    fn s45_sesion_externa_con_permiso_vivo_conserva_pending_decidible_con_su_seq() {
        let mut b = book();
        pedir_ext(&mut b, 7, "x", T0);
        let v = &b.snapshot().external[0];
        assert!(
            v.external
                && v.pending
                    .as_ref()
                    .is_some_and(|p| p.seq == 7 && p.gen == 1 && !p.expired),
            "la bandeja decide por session_id+seq aunque no haya proyecto"
        );
        // al abrir su carpeta como pestaña, project_of la reasigna a su tarjeta
        b.set_projects(vec![
            ProjectRoot {
                id: "p".into(),
                path: "/home/a/p".into(),
            },
            ProjectRoot {
                id: "alicia".into(),
                path: EXT.into(),
            },
        ]);
        assert_eq!(b.get("x").unwrap().project.as_deref(), Some("alicia"));
        assert!(b.snapshot().external.is_empty() && b.snapshot().projects[1].sessions.len() == 1);
    }

    // ---- QA 45: ronda 1 (tarjetas de proyecto con la caducidad de 120 s; decisión del orquestador: aplica a TODA sesión en Permiso) ----
    #[test]
    fn qa45_en_una_tarjeta_de_proyecto_cualquier_hook_nuevo_saca_de_desconocido_de_inmediato() {
        for (nombre, fx) in [
            ("PreToolUse", "PreToolUse.bash"),
            ("Stop", "Stop"),
            ("PermissionRequest", "PermissionRequest.bash"),
            ("UserPromptSubmit", "UserPromptSubmit"),
            ("SessionStart", "SessionStart"),
        ] {
            let mut b = book();
            b.apply_hook(&ev(1, "PermissionRequest.bash", "s"), T0);
            b.tag_pending("s", 1, 1);
            assert_eq!(st(&b, "s"), St::WaitingPermission);
            assert!(
                !b.tick(T0 + PERMISSION_STALE_MS - 1)
                    || b.pending_of("s").is_some_and(|p| p.expired),
                "{nombre}: antes de 120 s solo caduca la bandeja"
            );
            assert!(b.tick(T0 + PERMISSION_STALE_MS));
            assert_eq!(st(&b, "s"), St::Unknown, "{nombre}: degradada");
            assert_eq!(
                b.snapshot().projects[0].state,
                Some(St::Unknown),
                "{nombre}: la tarjeta lo refleja"
            );
            b.apply_hook(&ev(2, fx, "s"), T0 + PERMISSION_STALE_MS + 1_000);
            let s = b.get("s").unwrap();
            assert_ne!(
                s.state,
                St::Unknown,
                "{nombre}: un hook nuevo la saca de Desconocido en el mismo mensaje"
            );
            assert_ne!(
                s.detail.as_deref(),
                Some(STALE_DETAIL),
                "{nombre}: sin el texto «sin confirmar»"
            );
        }
        // PostToolUse de la MISMA llamada (el usuario aceptó en el TUI a los 3 min)
        let mut b = book();
        b.apply_hook(&ev(1, "PermissionRequest.write", "s"), T0);
        b.tag_pending("s", 1, 1);
        b.tick(T0 + PERMISSION_STALE_MS);
        assert_eq!(st(&b, "s"), St::Unknown);
        b.apply_hook(&post_same_call(2, "s"), T0 + 180_000);
        assert_eq!(st(&b, "s"), St::Working);
        assert_eq!(b.get("s").unwrap().detail, None);
    }

    #[test]
    fn qa45_tarjeta_con_listado_no_repromueve_y_fila_solo_listado_reciente_caduca_desde_su_arranque(
    ) {
        // sesión con hooks degradada en una tarjeta: el listado `waiting` no la vuelve a «Permiso»
        let mut b = book();
        b.apply_hook(&ev(1, "PermissionRequest.bash", "s"), T0);
        b.tag_pending("s", 1, 1);
        b.tick(T0 + PERMISSION_STALE_MS);
        for k in 1..4 {
            b.apply_agents(
                &Ok(vec![agent("s", "/home/a/p", AgentState::Blocked)]),
                T0 + PERMISSION_STALE_MS + k * 30_000,
            );
            b.tick(T0 + PERMISSION_STALE_MS + k * 30_000);
            assert_eq!(st(&b, "s"), St::Unknown);
        }
        // sesión SOLO del listado, bloqueada AHORA pero arrancada hace horas (agent() usa started_at = T0-5 s; aquí 3 h): ¿cuándo caduca?
        let mut c = book();
        let mut a = agent("r", "/home/a/p", AgentState::Blocked);
        a.started_at_ms = Some(T0 - 3 * 3_600_000);
        c.apply_agents(&Ok(vec![a]), T0);
        assert_eq!(st(&c, "r"), St::WaitingPermission);
        // Hallazgo QA 45 D2: sin hook, `last_event_ms` = arranque de la sesión, así que un diálogo REAL recién abierto en una sesión
        // antigua (solo-listado) se degrada en el primer `tick` y nunca llega a verse como «Permiso». Se documenta, no se corrige aquí.
        assert!(c.tick(T0 + 1), "documenta el comportamiento actual");
        assert_eq!(st(&c, "r"), St::Unknown);
    }

    /// QA 45b: simula el bucle del driver (`next_wake` -> dormir -> `tick`) con N sesiones en «Permiso» (Panel oculto): como mucho N
    /// disparos, ninguno en bucle; una descartada, una degradada y una `Working` no arman plazo.
    #[test]
    fn qa45b_next_wake_n_sesiones_n_disparos_como_mucho_sin_bucle_y_sin_plazo_para_descartada_degradada_o_sin_permiso(
    ) {
        let mut b = book();
        b.set_panel_visible(false);
        b.want_reconcile = false;
        let n = 6u64;
        for i in 0..n {
            pedir_ext(&mut b, i + 1, &format!("s{i}"), T0 + i * 7_000);
        }
        let mut now = T0 + 50_000;
        let mut disparos = 0;
        while let Some(due) = b.next_wake(now) {
            assert!(disparos < n, "bucle: mas disparos que sesiones");
            now = now.max(due);
            assert!(
                b.tick(now),
                "un disparo de next_wake debe producir cambio (si no, el driver girara en bucle)"
            );
            disparos += 1;
        }
        assert_eq!(disparos, n);
        assert_eq!(b.snapshot().count(St::WaitingPermission), 0);
        // descartada: no arma plazo (y no hay bucle); degradada: tampoco; Working: tampoco
        let mut c = book();
        c.set_panel_visible(false);
        c.want_reconcile = false;
        pedir_ext(&mut c, 1, "d", T0);
        assert!(c.dismiss("d"));
        assert_eq!(c.next_wake(T0), None, "descartada: sin plazo");
        c.apply_hook(&ev_cwd(2, "PreToolUse.bash", "w", EXT), T0);
        assert_eq!(c.next_wake(T0 + 1_000), None, "Working: sin plazo");
        pedir_ext(&mut c, 3, "e", T0);
        c.tick(T0 + PERMISSION_STALE_MS);
        assert_eq!(
            c.next_wake(T0 + PERMISSION_STALE_MS),
            None,
            "degradada: sin plazo"
        );
        // plazo vencido de hace mucho (reposo del PC): un solo tick lo resuelve, sin re-armar
        let mut d = book();
        d.set_panel_visible(false);
        d.want_reconcile = false;
        pedir_ext(&mut d, 1, "z", T0);
        let tarde = T0 + 10 * PERMISSION_STALE_MS;
        assert!(d.next_wake(tarde).is_some_and(|x| x <= tarde));
        assert!(d.tick(tarde));
        assert_eq!(d.next_wake(tarde), None);
        // un hook nuevo renueva el plazo (una sola vez, no acumula)
        let mut e = book();
        e.set_panel_visible(false);
        e.want_reconcile = false;
        pedir_ext(&mut e, 1, "k", T0);
        e.apply_hook(&ev_cwd(2, "PermissionRequest.bash", "k", EXT), T0 + 100_000);
        assert_eq!(
            e.next_wake(T0 + 100_000),
            Some(T0 + 100_000 + PERMISSION_STALE_MS)
        );
    }

    // ---- Story 151 (FR-104, S326): contexto de sesión por eventos ----

    /// Evento con `transcript_path` sintético (ruta ficticia: nunca se lee nada).
    fn ev_tp(seq: u64, fx: &str, sid: &str, tp: &str) -> Parsed {
        let mut raw = fixture(fx);
        raw["session_id"] = sid.into();
        raw["cwd"] = "/mnt/c/x/demo".into();
        raw["transcript_path"] = tp.into();
        let event = raw["hook_event_name"].as_str().unwrap().to_string();
        parse(&HookEvent {
            codex_pid: None,
            seq,
            event,
            session_id: sid.into(),
            cwd: "/mnt/c/x/demo".into(),
            transcript: None,
            agent: None,
            raw,
        })
    }
    fn sample(t: Option<u64>, m: Option<&str>) -> Option<CtxSample> {
        Some(CtxSample {
            tokens: t,
            model: m.map(String::from),
            window: None,
        })
    }

    #[test]
    fn ventana_200k_salvo_1m_y_sin_modelo_ninguna() {
        assert_eq!(ctx_window(Some("claude-opus-4-5")), Some(200_000));
        assert_eq!(ctx_window(Some("claude-sonnet-4-5[1m]")), Some(1_000_000));
        assert_eq!(ctx_window(Some("Sonnet[1M]")), Some(1_000_000));
        assert_eq!(ctx_window(Some("gemini-4-neon-high")), Some(1_000_000));
        assert_eq!(ctx_window(Some("gpt-5")), Some(400_000));
        assert_eq!(ctx_window(Some("openai/gpt-5.3-codex")), Some(400_000));
        assert_eq!(ctx_window(Some("codex-mini")), Some(400_000));
        assert_eq!(ctx_window(Some("o3-mini")), Some(200_000));
        assert_eq!(ctx_window(Some("o4-mini")), Some(200_000));
        assert_eq!(ctx_window(Some("gpt-4o")), Some(200_000));
        assert_eq!(ctx_window(Some("  ")), None);
        assert_eq!(ctx_window(None), None);
    }

    #[test]
    fn antigravity_ciclo_de_vida_y_reconciliacion() {
        let mut b = book();
        let mk = |seq: u64, event: &str, raw: Value| {
            parse(&HookEvent {
                codex_pid: None,
                seq,
                event: event.into(),
                session_id: "conv-ag".into(),
                cwd: "/home/a/p".into(),
                transcript: Some("/home/a/.gemini/antigravity-cli/brain/conv-ag/.system_generated/logs/transcript.jsonl".into()),
                agent: Some("antigravity".into()),
                raw,
            })
        };
        assert_eq!(
            run(
                &mut b,
                &[
                    mk(
                        1,
                        "SessionStart",
                        serde_json::json!({"conversationId":"conv-ag"})
                    ),
                    mk(
                        2,
                        "PreInvocation",
                        serde_json::json!({"conversationId":"conv-ag","modelName":"gemini-4-neon-high"})
                    ),
                    mk(
                        3,
                        "PostToolUse",
                        serde_json::json!({"conversationId":"conv-ag"})
                    ),
                    mk(
                        4,
                        "Stop",
                        serde_json::json!({"conversationId":"conv-ag","terminationReason":"NO_TOOL_CALL"})
                    ),
                ]
            ),
            vec![St::Done, St::Working, St::Working, St::Done]
        );
        let snap = b.snapshot();
        let sv = &snap.projects[0].sessions[0];
        assert_eq!(sv.agent, AgentId::Antigravity);
        assert!(b.ctx_wanted());
    }

    #[test]
    fn stop_pide_el_ctx_de_su_transcript_y_el_snapshot_trae_los_tokens() {
        let mut b = book();
        assert!(!b.ctx_wanted(), "en reposo no hay nada que pedir");
        b.apply_hook(
            &ev_tp(1, "Stop", "s1", "/home/u/.claude/projects/-x/s1.jsonl"),
            T0,
        );
        assert!(b.ctx_wanted());
        let reqs = b.take_ctx_requests();
        assert_eq!(
            reqs,
            vec![(
                "s1".to_string(),
                "/home/u/.claude/projects/-x/s1.jsonl".to_string()
            )]
        );
        assert!(!b.ctx_wanted(), "coalescido: se saca una sola vez");
        assert!(b.take_changed().is_some());
        assert!(b.apply_ctx(&[("s1".into(), sample(Some(50_000), Some("claude-opus-4-5")))]));
        let snap = b.take_changed().expect("el contexto cambia lo visible");
        let v = snap.live().next().unwrap();
        assert_eq!((v.ctx_tokens, v.ctx_window), (Some(50_000), Some(200_000)));
        assert_eq!(v.ctx_percent(), Some(25));
        assert!(!v.ctx_warn());
        // mismo dato otra vez: nada cambia
        assert!(!b.apply_ctx(&[("s1".into(), sample(Some(50_000), Some("claude-opus-4-5")))]));
        assert!(b.take_changed().is_none());
    }

    #[test]
    fn ventana_1m_del_modelo_del_hook_y_aviso_desde_80_por_ciento() {
        let mut b = book();
        let mut p = ev_tp(1, "SessionStart", "s1", "/p/s1.jsonl");
        p.input.model = Some("claude-opus-4-5[1m]".into());
        b.apply_hook(&p, T0);
        let _ = b.take_ctx_requests();
        b.apply_ctx(&[("s1".into(), sample(Some(900_000), Some("claude-opus-4-5")))]);
        let v = b.snapshot().live().next().unwrap().clone();
        assert_eq!(v.ctx_window, Some(1_000_000));
        assert!(v.ctx_warn());
        b.apply_ctx(&[("s1".into(), sample(Some(799_999), None))]);
        assert!(!b.snapshot().live().next().unwrap().ctx_warn());
    }

    #[test]
    fn sin_modelo_solo_tokens_y_n_d_si_no_hay_dato() {
        let mut b = book();
        b.apply_hook(&ev_tp(1, "Stop", "s1", "/p/s1.jsonl"), T0);
        let _ = b.take_ctx_requests();
        // el fixture puede traer modelo en el hook: lo anulamos para probar «solo tokens»
        b.sessions.get_mut("s1").unwrap().model = None;
        b.apply_ctx(&[("s1".into(), sample(Some(1234), None))]);
        let v = b.snapshot().live().next().unwrap().clone();
        assert_eq!(
            (v.ctx_tokens, v.ctx_window, v.ctx_percent()),
            (Some(1234), None, None)
        );
        // transcript ilegible / helper antiguo / última línea sin `usage` (QA 149 H3): n/d, la sesión sigue funcionando
        b.apply_ctx(&[("s1".into(), sample(None, Some("m")))]);
        let v = b.snapshot().live().next().unwrap().clone();
        assert_eq!((v.ctx_tokens, v.ctx_window), (None, None));
        assert_eq!(v.ctx_label(), "n/d");
        assert!(
            !b.apply_ctx(&[("s1".into(), None)]),
            "sin valor previo un fallo no cambia nada"
        );
        assert_ne!(v.state, St::Ended);
    }

    #[test]
    fn un_fallo_transitorio_conserva_el_ultimo_valor_como_antiguo() {
        let mut b = book();
        b.apply_hook(&ev_tp(1, "Stop", "s1", "/p/s1.jsonl"), T0);
        let _ = b.take_ctx_requests();
        b.apply_ctx(&[("s1".into(), sample(Some(150_000), Some("claude-opus-4-5")))]);
        assert!(b.apply_ctx(&[("s1".into(), None)]));
        let v = b.snapshot().live().next().unwrap().clone();
        assert_eq!(
            (v.ctx_tokens, v.ctx_percent(), v.ctx_stale),
            (Some(150_000), Some(75), true)
        );
        assert_eq!(v.ctx_label(), "75 % (antiguo)");
        assert!(!b.apply_ctx(&[("s1".into(), None)]), "idempotente");
        b.apply_ctx(&[("s1".into(), sample(Some(170_000), Some("claude-opus-4-5")))]);
        let v = b.snapshot().live().next().unwrap().clone();
        assert!(!v.ctx_stale);
        assert_eq!((v.ctx_label(), v.ctx_warn()), ("85 %".into(), true));
    }

    #[test]
    fn etiqueta_de_contexto_porcentaje_tokens_o_n_d() {
        let mut b = book();
        b.apply_hook(&ev_tp(1, "Stop", "s1", "/p/s1.jsonl"), T0);
        let _ = b.take_ctx_requests();
        b.sessions.get_mut("s1").unwrap().model = None;
        assert_eq!(b.snapshot().live().next().unwrap().ctx_label(), "n/d");
        b.apply_ctx(&[("s1".into(), sample(Some(22_900), None))]);
        assert_eq!(
            b.snapshot().live().next().unwrap().ctx_label(),
            "22,9 mil tokens"
        );
    }

    #[test]
    fn panel_visible_pide_las_sesiones_vivas_con_transcript_y_solo_al_pasar_a_visible() {
        let mut b = book();
        b.panel_visible = false; // `book()` lo da por visible
        b.apply_hook(&ev_tp(1, "Stop", "s1", "/p/s1.jsonl"), T0);
        b.apply_hook(&ev_tp(2, "Stop", "s2", "/p/s2.jsonl"), T0);
        let _ = b.take_ctx_requests();
        assert!(!b.ctx_wanted());
        b.set_panel_visible(true);
        let ids: Vec<String> = b.take_ctx_requests().into_iter().map(|r| r.0).collect();
        assert_eq!(ids, vec!["s1".to_string(), "s2".to_string()]);
        b.set_panel_visible(true); // ya visible: sin petición nueva
        assert!(!b.ctx_wanted());
        b.set_panel_visible(false);
        assert!(!b.ctx_wanted());
    }

    #[test]
    fn sin_transcript_terminada_o_repetida_no_se_pide() {
        let mut b = book();
        b.apply_hook(&ev(1, "Stop", "sin"), T0); // el fixture trae una ruta; la quitamos
        b.sessions.get_mut("sin").unwrap().transcript = None;
        b.ctx_want.insert("sin".into());
        b.apply_hook(&ev_tp(2, "Stop", "a", "/p/igual.jsonl"), T0);
        b.apply_hook(&ev_tp(3, "Stop", "b", "/p/igual.jsonl"), T0);
        b.apply_hook(&ev_tp(4, "SessionStart", "fin", "/p/fin.jsonl"), T0);
        b.apply_hook(&ev_tp(5, "SessionEnd", "fin", "/p/fin.jsonl"), T0);
        b.ctx_want.insert("fin".into());
        b.ctx_want.insert("fantasma".into());
        let reqs = b.take_ctx_requests();
        assert_eq!(reqs, vec![("a".to_string(), "/p/igual.jsonl".to_string())]);
    }

    #[test]
    fn el_ctx_no_programa_plazos_ni_reconcilia_en_reposo() {
        let mut b = book();
        for i in 0..6u64 {
            b.apply_hook(
                &ev_tp(i + 1, "Stop", &format!("s{i}"), &format!("/p/s{i}.jsonl")),
                T0,
            );
        }
        let _ = b.take_ctx_requests();
        b.apply_ctx(
            &(0..6)
                .map(|i| (format!("s{i}"), sample(Some(10), Some("m"))))
                .collect::<Vec<_>>(),
        );
        // 6 sesiones en reposo (`Done`): ni plazos del modelo ni reconciliación ni peticiones pendientes
        let _ = b.take_changed();
        assert!(!b.reconcile_due(T0 + 10_000_000));
        assert_eq!(b.next_wake(T0 + 10_000_000), None);
        assert!(!b.ctx_wanted());
        assert!(b.take_ctx_requests().is_empty());
    }

    #[test]
    fn mas_de_64_transcripts_se_piden_en_tandas() {
        let mut b = book();
        for i in 0..70u64 {
            b.apply_hook(
                &ev_tp(
                    i + 1,
                    "Stop",
                    &format!("s{i:02}"),
                    &format!("/p/s{i:02}.jsonl"),
                ),
                T0,
            );
        }
        assert_eq!(b.take_ctx_requests().len(), 64);
        assert!(b.ctx_wanted());
        assert_eq!(b.take_ctx_requests().len(), 6);
        assert!(!b.ctx_wanted());
    }

    // ---- Story 166 (FR-108): Codex y Gemini (hooks + proceso en primer plano) ----

    fn ev_agent(seq: u64, agent: &str, event: &str, fx_path: &str, sid: &str) -> Parsed {
        let p = format!(
            "{}/tests/fixtures/{fx_path}.json",
            env!("CARGO_MANIFEST_DIR")
        );
        let mut raw: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        if raw.get("thread-id").is_some() {
            raw["thread-id"] = sid.into();
        } else {
            raw["session_id"] = sid.into();
        }
        raw["cwd"] = "/home/a/p".into();
        crate::agents::parse(&HookEvent {
            codex_pid: None,
            seq,
            event: event.into(),
            session_id: sid.into(),
            cwd: "/home/a/p".into(),
            transcript: raw["transcript_path"].as_str().map(str::to_string),
            agent: Some(agent.into()),
            raw,
        })
    }

    fn codex_notify(seq: u64, id: &str, text: &str) -> HookEvent {
        HookEvent {
            codex_pid: Some(173),
            seq,
            event: "notify".into(),
            session_id: "cx-1".into(),
            cwd: "/home/a/p".into(),
            transcript: None,
            agent: Some("codex".into()),
            raw: serde_json::json!({
                "type": "agent-turn-complete",
                "thread-id": "cx-1",
                "cwd": "/home/a/p",
                "turn_id": id,
                "input_messages": [text]
            }),
        }
    }

    fn codex_done(seq: u64, id: &str, text: &str) -> Parsed {
        crate::agents::parse(&codex_notify(seq, id, text))
    }

    #[test]
    fn codex_pid_ambiguo_o_ausente_invalida_la_entrega_y_conserva_el_texto() {
        let changes: &[fn(&mut HookEvent)] = &[
            |ev| ev.codex_pid = None,
            |ev| ev.codex_pid = Some(1),
            |ev| ev.raw["thread_id"] = "otro".into(),
            |ev| ev.session_id = "otro".into(),
            |ev| ev.raw["error"] = serde_json::json!({"code": 503}),
            |ev| ev.raw["exit_code"] = "1".into(),
            |ev| ev.raw["status"] = "failure".into(),
            |ev| {
                ev.cwd.push_str("/sub");
                ev.raw["cwd"] = ev.cwd.clone().into();
            },
            |ev| {
                ev.codex_pid = None;
                ev.raw["turn_id"] = "prev".into(); // repetido, tampoco conserva el PID anterior
            },
        ];
        for change in changes {
            let mut b = book();
            let mut q = crate::promptq::QueueBook::new();
            b.apply_hook(&codex_done(1, "prev", "anterior"), T0);
            let initial = b.take_changed().unwrap();
            let before = &initial.projects[0].sessions[0];
            assert_eq!(before.pid, Some(173));
            let item = q.begin_immediate("cx-1", "uno").unwrap();
            q.enqueue("cx-1", "dos").unwrap();
            q.confirm_dispatch("cx-1", item.item.id, before).unwrap();
            let mut event = codex_notify(2, "actual", "uno");
            event.raw["pid"] = 173.into();
            event.raw["codex_pid"] = 173.into();
            change(&mut event);
            b.apply_hook(&crate::agents::parse(&event), T0 + 1);
            assert_eq!(b.get("cx-1").unwrap().pid, None);
            assert!(q.on_snapshot(&b.take_changed().unwrap(), true).is_empty());
            let queue = q.queue("cx-1").unwrap();
            assert!(queue.paused && queue.unconfirmed());
            assert_eq!((queue.items[0].text.as_str(), queue.len()), ("uno", 2));
        }
    }

    #[test]
    fn codex_no_hereda_pid_de_otro_proveedor_solo_por_listado() {
        let mut b = book();
        let mut listed = agent("cx-1", "/home/a/p", AgentState::Idle);
        b.apply_agents(&Ok(vec![listed.clone()]), T0);
        assert_eq!(b.get("cx-1").unwrap().pid, listed.pid);
        listed.agent = AgentId::Codex;
        b.apply_agents(&Ok(vec![listed]), T0 + 1);
        assert_eq!(b.get("cx-1").unwrap().pid, None);
    }

    #[test]
    fn codex_un_pid_compartido_no_identifica_dos_hilos_ni_al_ocultar_uno() {
        let mut b = book();
        b.apply_hook(&codex_done(1, "a", "uno"), T0);
        let mut other = codex_notify(2, "b", "dos");
        other.session_id = "cx-2".into();
        other.raw["thread-id"] = "cx-2".into();
        b.apply_hook(&crate::agents::parse(&other), T0 + 1);
        assert_eq!(b.snapshot().live_count(), 2);
        assert!(b.snapshot().live().all(|s| s.pid.is_none()));
        b.dismiss("cx-2");
        assert_eq!(b.snapshot().live_count(), 1);
        assert!(b.snapshot().live().all(|s| s.pid.is_none()));
        b.on_connect();
        assert_eq!(b.get("cx-1").unwrap().pid, None);
    }

    #[test]
    fn codex_dos_prompts_iguales_avanzan_una_vez_por_fin_aunque_siga_done() {
        let mut b = book();
        let mut q = crate::promptq::QueueBook::new();
        let sid = "cx-1";
        let text = "uno\ndos\ntres";
        let first = q.enqueue(sid, "uno\r\ndos\rtres\r\n").unwrap();
        let second = q.enqueue(sid, text).unwrap();
        b.apply_hook(&codex_done(1, "prev", text), T0);
        let initial = b.take_changed().unwrap();
        assert_eq!(q.on_snapshot(&initial, true)[0].item.id, first);
        q.confirm_dispatch(sid, first, &initial.projects[0].sessions[0])
            .unwrap();

        assert!(b.apply_hook(&codex_done(2, "actual", text), T0));
        let next = b
            .take_changed()
            .expect("Done → Done también llega a la cola");
        let sv = &next.projects[0].sessions[0];
        assert_eq!((sv.state, sv.since_ms), (St::Done, T0));
        assert_eq!(sv.turn.prompt, Some(prompt_hash(text)));
        assert!(!format!("{:?}", sv.turn).contains("uno"));
        let dispatched = q.on_snapshot(&next, true);
        assert_eq!((dispatched.len(), dispatched[0].item.id), (1, second));
        q.confirm_dispatch(sid, second, sv).unwrap();

        for (seq, id) in [(2, "actual"), (3, "actual"), (4, "prev"), (3, "otro")] {
            assert!(!b.apply_hook(&codex_done(seq, id, text), T0));
            assert!(b.take_changed().is_none());
            assert!(q.on_snapshot(&b.snapshot(), true).is_empty());
            assert_eq!(q.queue_len(sid), 1);
        }
        assert!(b.apply_hook(&codex_done(5, "nuevo", text), T0));
        assert!(q.on_snapshot(&b.take_changed().unwrap(), true).is_empty());
        assert_eq!(q.queue_len(sid), 0);
    }

    #[test]
    fn turno_claude_no_se_repite_con_otro_seq_o_tras_reconectar() {
        let mut b = book();
        let start = |seq| {
            ev_agent(
                seq,
                "claude",
                "UserPromptSubmit",
                "hooks/UserPromptSubmit",
                "s",
            )
        };
        let stop = |seq| ev_agent(seq, "claude", "Stop", "hooks/Stop", "s");
        assert!(b.apply_hook(&start(1), T0));
        let submitted = b.take_changed().unwrap().projects[0].sessions[0].turn;
        assert!(submitted.started && submitted.turn_id.is_some() && submitted.prompt.is_some());
        assert!(!b.apply_hook(&start(2), T0));
        assert!(b.apply_hook(&stop(3), T0));
        let done = b.take_changed().unwrap().projects[0].sessions[0].turn;
        assert!(!done.started && done.seq > submitted.seq);
        assert_eq!(done.turn_id, submitted.turn_id);
        assert!(!b.apply_hook(&start(4), T0));
        assert!(!b.apply_hook(&stop(5), T0));
        assert!(b.take_changed().is_none());
        b.on_connect();
        let new = b.take_changed().unwrap().projects[0].sessions[0].turn;
        assert_ne!(new.epoch, done.epoch);
        assert_eq!(new.seq, 0);
        assert!(!b.apply_hook(&stop(1), T0));
        assert_eq!(st(&b, "s"), St::Done);
    }

    #[test]
    fn al_agotar_identificadores_no_se_ofrece_evidencia_a_la_cola() {
        let mut b = book();
        b.apply_hook(&codex_done(1, "prev", "a"), T0);
        let s = b.sessions.get_mut("cx-1").unwrap();
        for id in 1..MAX_CLOSED_TURNS - 1 {
            s.closed_turns
                .insert(Sha256::digest(id.to_le_bytes()).into());
        }
        let before = s.view().turn;
        assert!(b.apply_hook(&codex_done(2, "actual", "b"), T0));
        assert!(b.apply_hook(&codex_done(3, "otro", "c"), T0));
        let s = b.get("cx-1").unwrap();
        let after = s.view().turn;
        assert_eq!(s.closed_turns.len(), MAX_CLOSED_TURNS);
        assert_eq!(s.state, St::Done);
        assert_ne!(after.epoch, before.epoch);
        assert_eq!((after.turn_id, after.prompt), (None, None));
        assert!(!b.apply_hook(&codex_done(4, "prev", "a"), T0));
    }

    #[test]
    fn codex_y_gemini_hooks_actualizan_estado_y_permiso_solo_en_terminal() {
        let mut b = book();
        assert_eq!(
            run(
                &mut b,
                &[
                    ev_agent(1, "codex", "notify", "codex/SessionStart", "cx-1"),
                    ev_agent(2, "codex", "notify", "codex/turn-started", "cx-1"),
                    ev_agent(
                        3,
                        "codex",
                        "notify",
                        "codex/notify.approval-requested",
                        "cx-1"
                    ),
                ]
            ),
            vec![St::Done, St::Working, St::WaitingPermission]
        );
        let pend = b.pending_of("cx-1").unwrap();
        assert!(
            pend.expired,
            "Codex no bloquea hook.sock: debe mostrarse 'Responde en el terminal'"
        );
        assert_eq!(pend.summary, "cargo test -p agm-core");
        // La captura de fin es de otro turno. Solo el fin del turno abierto resuelve el permiso.
        let late = ev_agent(4, "codex", "notify", "codex/notify.turn-complete", "cx-1");
        assert!(!b.apply_hook(&late, T0 + 4_000));
        assert_eq!(st(&b, "cx-1"), St::WaitingPermission);
        assert_eq!(
            run(
                &mut b,
                &[
                    ev_agent(5, "codex", "notify", "codex/tool-call-end", "cx-1"),
                    codex_done(6, "turn-2", "Ejecuta cargo test"),
                    ev_agent(7, "codex", "notify", "codex/turn-failed", "cx-1"),
                    ev_agent(8, "codex", "notify", "codex/SessionEnd", "cx-1"),
                ]
            ),
            vec![St::Working, St::Done, St::Error, St::Ended]
        );
        assert_eq!(b.get("cx-1").unwrap().agent, AgentId::Codex);

        let mut g = book();
        assert_eq!(
            run(
                &mut g,
                &[
                    ev_agent(1, "gemini", "SessionStart", "gemini/SessionStart", "gm-1"),
                    ev_agent(2, "gemini", "BeforeAgent", "gemini/BeforeAgent", "gm-1"),
                    ev_agent(
                        3,
                        "gemini",
                        "Notification",
                        "gemini/Notification.ToolPermission",
                        "gm-1"
                    ),
                    ev_agent(4, "gemini", "AfterTool", "gemini/AfterTool", "gm-1"),
                    ev_agent(5, "gemini", "AfterAgent", "gemini/AfterAgent", "gm-1"),
                    ev_agent(6, "gemini", "SessionEnd", "gemini/SessionEnd", "gm-1"),
                ]
            ),
            vec![
                St::Done,
                St::Working,
                St::WaitingPermission,
                St::Working,
                St::Done,
                St::Ended
            ]
        );
        assert_eq!(g.get("gm-1").unwrap().agent, AgentId::Gemini);
        assert_eq!(g.get("gm-1").unwrap().view().ctx_label(), "n/d");
    }

    #[test]
    fn codex_y_gemini_en_primer_plano_sin_hooks_y_retiro_al_salir() {
        let mut b = book();
        b.set_projects(vec![ProjectRoot {
            id: "p-0".into(),
            path: "/home/a/p".into(),
        }]);
        let procs =
            crate::sessions::parse_fg("p-0 0 codex\np-1 0 gemini\n", &["p-0".into(), "p-1".into()]);
        assert!(b.apply_fg(&procs, T0));
        let snap = b.take_changed().unwrap();
        assert_eq!(snap.projects[0].sessions.len(), 2);
        assert_eq!(snap.projects[0].sessions[0].agent, AgentId::Codex);
        assert_eq!(snap.projects[0].sessions[0].state, St::Working);
        assert_eq!(snap.projects[0].sessions[0].ctx_label(), "n/d");
        assert_eq!(snap.projects[0].sessions[1].agent, AgentId::Gemini);
        assert_eq!(snap.projects[0].sessions[1].state, St::Working);

        // `apply_agents` con lista vacía de Claude tras 2 min no mata las sesiones `fg:` vivas
        assert!(!b.apply_agents(&Ok(vec![]), T0 + ABSENT_GRACE_MS + 10_000));
        assert_eq!(b.snapshot().count(St::Working), 2);

        // si llegan hooks reales de Codex para ese proyecto, la sesión `fg:` sintética se retira sin duplicarse
        assert!(b.apply_hook(
            &ev_agent(1, "codex", "notify", "codex/turn-started", "cx-real"),
            T0 + 20_000
        ));
        let snap2 = b.snapshot();
        let live_codex: Vec<_> = snap2.live().filter(|s| s.agent == AgentId::Codex).collect();
        assert_eq!(live_codex.len(), 1);
        assert_eq!(live_codex[0].session_id, "cx-real");

        // al volver al shell en p-1, gemini `fg:` pasa a Ended
        let procs2 =
            crate::sessions::parse_fg("p-0 0 codex\np-1 0 bash\n", &["p-0".into(), "p-1".into()]);
        assert!(b.apply_fg(&procs2, T0 + 30_000));
        assert_eq!(
            b.snapshot()
                .live()
                .filter(|s| s.agent == AgentId::Gemini)
                .count(),
            0
        );
    }

    #[test]
    fn qa166_apply_agents_y_ctx_protegen_codex_gemini_y_opencode() {
        let mut b = book();
        assert!(b.apply_hook(
            &ev_agent(1, "codex", "notify", "codex/SessionStart", "cx-h"),
            T0
        ));
        assert!(b.apply_hook(
            &ev_agent(2, "gemini", "SessionStart", "gemini/SessionStart", "gm-h"),
            T0
        ));
        assert!(b.apply_hook(
            &ev_agent(3, "gemini", "AfterAgent", "gemini/AfterAgent", "gm-h"),
            T0 + 1_000
        ));
        let oc_hook = crate::agents::parse(&HookEvent {
            codex_pid: None,
            seq: 4,
            event: "session.created".into(),
            session_id: "oc-h".into(),
            cwd: "/home/a/p".into(),
            transcript: None,
            agent: Some("opencode".into()),
            raw: serde_json::json!({"type": "session.created", "properties": {"info": {"id": "oc-h", "directory": "/home/a/p"}}}),
        });
        assert!(b.apply_hook(&oc_hook, T0 + 1_500));

        // Codex y OpenCode SÍ entran en `ctx_want`; Gemini queda fuera.
        assert!(b.ctx_wanted());
        assert_eq!(
            b.take_ctx_requests(),
            vec![
                ("cx-h".to_string(), "codex:cx-h".to_string()),
                ("oc-h".to_string(), "opencode:oc-h".to_string()),
            ]
        );
        b.set_panel_visible(false);
        b.set_panel_visible(true);
        assert_eq!(
            b.take_ctx_requests(),
            vec![
                ("cx-h".to_string(), "codex:cx-h".to_string()),
                ("oc-h".to_string(), "opencode:oc-h".to_string()),
            ]
        );

        // Respuesta explícita de ventana en Codex (272k) se respeta sobre la tabla de modelo.
        assert!(b.apply_ctx(&[(
            "cx-h".into(),
            Some(CtxSample {
                tokens: Some(100_000),
                model: Some("gpt-5.3-codex".into()),
                window: Some(272_000),
            })
        )]));
        assert_eq!(b.get("cx-h").unwrap().ctx_window, Some(272_000));

        // Si conviven con Claude, Claude pide por ruta.
        assert!(b.apply_hook(
            &ev_tp(5, "Stop", "cl-1", "/home/u/.claude/projects/-x/cl-1.jsonl"),
            T0 + 2_000
        ));
        assert_eq!(
            b.take_ctx_requests(),
            vec![(
                "cl-1".to_string(),
                "/home/u/.claude/projects/-x/cl-1.jsonl".to_string()
            )]
        );

        // `apply_agents` (listado de Claude) tras >2 min cierra Claude ausente, pero conserva Codex, Gemini y OpenCode con hooks
        assert!(b.apply_agents(&Ok(vec![]), T0 + ABSENT_GRACE_MS + 10_000));
        assert_eq!(b.get("cl-1").unwrap().state, St::Ended);
        assert_eq!(b.get("cx-h").unwrap().state, St::Done);
        assert_eq!(b.get("gm-h").unwrap().state, St::Done);
        assert_eq!(b.get("oc-h").unwrap().state, St::Working);
    }

    #[test]
    fn opencode_en_primer_plano_sin_hooks_y_retiro_al_llegar_hook() {
        let mut b = book();
        b.set_projects(vec![ProjectRoot {
            id: "p-0".into(),
            path: "/home/a/p".into(),
        }]);
        let procs = crate::sessions::parse_fg("p-0 0 opencode\n", &["p-0".into()]);
        assert!(b.apply_fg(&procs, T0));
        let snap = b.snapshot();
        assert_eq!(snap.projects[0].sessions.len(), 1);
        assert_eq!(snap.projects[0].sessions[0].agent, AgentId::OpenCode);
        assert_eq!(snap.projects[0].sessions[0].state, St::Working);
        // `fg:opencode:p-0` no pide `ctx`.
        assert!(!b.ctx_wanted());

        let oc_hook = crate::agents::parse(&HookEvent {
            codex_pid: None,
            seq: 1,
            event: "session.created".into(),
            session_id: "oc-real".into(),
            cwd: "/home/a/p".into(),
            transcript: None,
            agent: Some("opencode".into()),
            raw: serde_json::json!({"type": "session.created", "properties": {"info": {"id": "oc-real", "directory": "/home/a/p"}}}),
        });
        assert!(b.apply_hook(&oc_hook, T0 + 5_000));
        let snap2 = b.snapshot();
        let live_oc: Vec<_> = snap2
            .live()
            .filter(|s| s.agent == AgentId::OpenCode)
            .collect();
        assert_eq!(live_oc.len(), 1);
        assert_eq!(live_oc[0].session_id, "oc-real");
    }

    #[test]
    fn permiso_codex_se_superpone_y_restauramos_la_fila_al_responder() {
        let mut b = SessionBook::new();
        b.set_projects(vec![
            ProjectRoot {
                id: "p".into(),
                path: "/home/a/p".into(),
            },
            ProjectRoot {
                id: "q".into(),
                path: "/home/a/p".into(),
            },
        ]);
        let procs = crate::sessions::parse_fg("p-0 0 codex\n", &["p-0".into()]);
        assert!(b.apply_fg(&procs, T0));
        assert!(b.set_codex_approvals(&[("p".into(), "p-0".into())], T0 + 1_000));
        let row = &b.snapshot().projects[0].sessions[0];
        assert_eq!(row.session_id, "fg:codex:p-0");
        assert!(b.snapshot().projects[1].sessions.is_empty());
        assert_eq!(row.state, St::WaitingPermission);
        assert!(row.pending.is_none());
        assert!(row.pid.is_none());
        assert!(!b.set_codex_approvals(&[("p".into(), "p-0".into())], T0 + 5_000));
        assert_eq!(b.snapshot().projects[0].sessions[0].since_ms, T0 + 1_000);
        let hook = crate::agents::parse(&HookEvent {
            codex_pid: None,
            seq: 1,
            event: "SessionStart".into(),
            session_id: "other-session".into(),
            cwd: "/home/a/p".into(),
            transcript: None,
            agent: None,
            raw: serde_json::json!({}),
        });
        b.apply_hook(&hook, T0 + 2_000);
        b.tick(T0 + PERMISSION_STALE_MS + 10_000);
        b.apply_fg(&procs, T0 + 20_000);
        let rows = &b.snapshot().projects[0].sessions;
        assert_eq!(rows.len(), 2);
        assert!(rows
            .iter()
            .any(|s| { s.session_id == "fg:codex:p-0" && s.state == St::WaitingPermission }));
        assert!(b.set_codex_approvals(&[], T0 + 11_000));
        let rows = &b.snapshot().projects[0].sessions;
        let fg = rows
            .iter()
            .find(|s| s.session_id == "fg:codex:p-0")
            .unwrap();
        assert_eq!(fg.state, St::Working);
        assert_eq!(fg.since_ms, T0);
    }

    #[test]
    fn fin_visible_codex_se_proyecta_por_terminal_y_persiste_al_refrescar() {
        let mut b = SessionBook::new();
        b.set_projects(vec![ProjectRoot {
            id: "p".into(),
            path: "/home/a/p".into(),
        }]);
        let panes = ["p-0".into(), "p-1".into(), "p-2".into()];
        let procs = crate::sessions::parse_fg("p-0 0 codex\np-1 0 codex\np-2 0 gemini\n", &panes);

        assert!(!b.set_codex_done(&["p-0".into(), "p-2".into(), "absent".into()], T0));
        assert_eq!(b.snapshot().live().count(), 0);
        assert!(b.apply_fg(&procs, T0 + 1));
        let snapshot = b.snapshot();
        let project = &snapshot.projects[0];
        assert_eq!(project.state, Some(St::Working));
        let done = project
            .sessions
            .iter()
            .find(|s| s.state == St::Done)
            .unwrap();
        assert_eq!(done.session_id, "fg:codex:p-0");
        let underlying = b.get(&done.session_id).unwrap();
        assert_eq!(underlying.state, St::Working);
        assert_eq!(done.turn, underlying.view().turn);
        assert_eq!(snapshot.count(St::Working), 2);
        let since = done.since_ms;

        assert!(!b.set_codex_done(&["p-0".into()], T0 + 2));
        assert!(!b.apply_fg(&procs, T0 + 3));
        let snapshot = b.snapshot();
        assert_eq!(
            snapshot
                .live()
                .find(|s| s.state == St::Done)
                .unwrap()
                .since_ms,
            since
        );

        assert!(b.set_codex_done(&["p-1".into()], T0 + 4));
        let snapshot = b.snapshot();
        assert_eq!(
            snapshot
                .live()
                .find(|s| s.state == St::Done)
                .unwrap()
                .session_id,
            "fg:codex:p-1"
        );
        let working = snapshot
            .live()
            .find(|s| s.session_id == "fg:codex:p-0")
            .unwrap();
        assert_eq!(working.state, St::Working);
        assert_eq!(working.since_ms, T0 + 4);
    }

    #[test]
    fn atribucion_fg_codex_usa_la_pestana_de_la_terminal_con_raices_identicas() {
        let mut b = SessionBook::new();
        let roots = vec![
            ProjectRoot {
                id: "primera-0".into(),
                path: "/home/a/p".into(),
            },
            ProjectRoot {
                id: "personalizada-0".into(),
                path: "/home/a/p".into(),
            },
        ];
        let panes = ["project-0".into(), "otra-0".into(), "externa-0".into()];
        let procs = crate::sessions::parse_fg(
            "project-0 0 codex\notra-0 0 codex\nexterna-0 0 codex\n",
            &panes,
        );
        let owners = |project: &str| {
            HashMap::from([
                ("project-0".into(), project.into()),
                ("otra-0".into(), "primera-0".into()),
            ])
        };

        b.set_projects_with_panes(roots.clone(), owners("personalizada-0"));
        assert!(b.apply_fg(&procs, T0));
        assert!(b.set_codex_done(&["project-0".into()], T0 + 1));
        let snap = b.snapshot();
        assert_eq!(snap.projects[0].state, Some(St::Working));
        assert_eq!(snap.projects[1].state, Some(St::Done));
        assert_eq!(
            snap.projects[1].sessions[0].session_id,
            "fg:codex:project-0"
        );
        assert_eq!(snap.external[0].session_id, "fg:codex:externa-0");

        b.set_projects_with_panes(roots.clone(), owners("primera-0"));
        let snap = b.snapshot();
        assert_eq!(snap.projects[0].sessions.len(), 2);
        assert!(snap.projects[1].sessions.is_empty());
        assert_eq!(snap.count(St::Done), 1);

        let cwd = HashMap::from([("project-0".into(), "/home/a/p/sub".into())]);
        b.set_projects_with_panes(roots.clone(), owners("personalizada-0"));
        assert!(b.apply_fg_with_cwds(&procs, &cwd, T0 + 2));
        b.set_projects_with_panes(roots.clone(), owners("personalizada-0"));
        let row = b.get("fg:codex:project-0").unwrap();
        assert_eq!(row.project.as_deref(), Some("primera-0"));
        assert_eq!(row.cwd, "/home/a/p/sub");

        b.apply_fg(&procs, T0 + 3);
        assert_eq!(b.snapshot().projects[1].state, Some(St::Done));
        b.set_projects(roots);
        let row = b.get("fg:codex:project-0").unwrap();
        assert!(row.project.is_none());
    }

    #[test]
    fn fin_visible_codex_respeta_permisos_y_hooks() {
        let mut b = SessionBook::new();
        b.set_projects(vec![ProjectRoot {
            id: "p".into(),
            path: "/home/a/p".into(),
        }]);
        let procs = crate::sessions::parse_fg("p-0 0 codex\n", &["p-0".into()]);
        assert!(b.apply_fg(&procs, T0));
        assert!(b.set_codex_done(&["p-0".into()], T0 + 1));
        assert_eq!(b.snapshot().projects[0].state, Some(St::Done));
        assert!(b.set_codex_approvals(&[("p".into(), "p-0".into())], T0 + 2));
        assert_eq!(b.snapshot().projects[0].state, Some(St::WaitingPermission));
        assert!(b.set_codex_approvals(&[], T0 + 3));
        assert_eq!(b.snapshot().projects[0].state, Some(St::Done));

        assert!(b.apply_hook(
            &ev_agent(1, "codex", "notify", "codex/turn-started", "cx-real"),
            T0 + 4,
        ));
        assert!(!b.set_codex_done(&["p-0".into()], T0 + 5));
        assert!(!b.apply_fg(&procs, T0 + 6));
        let snapshot = b.snapshot();
        let live: Vec<_> = snapshot.live().collect();
        assert_eq!(live.len(), 1);
        assert_eq!(
            (live[0].session_id.as_str(), live[0].state),
            ("cx-real", St::Working)
        );
    }

    #[test]
    fn fin_visible_codex_se_descarta_al_cerrar_o_reemplazar_el_proceso() {
        let mut b = SessionBook::new();
        let panes = ["p-0".into()];
        let codex = crate::sessions::parse_fg("p-0 0 codex\n", &panes);
        let shell = crate::sessions::parse_fg("p-0 0 bash\n", &panes);
        let gemini = crate::sessions::parse_fg("p-0 0 gemini\n", &panes);
        for (i, replacement) in [shell.as_slice(), gemini.as_slice(), &[]]
            .into_iter()
            .enumerate()
        {
            let now = T0 + i as u64 * 10;
            b.apply_fg(&codex, now);
            assert!(b.set_codex_done(&panes, now + 1));
            assert!(b.apply_fg(replacement, now + 2));
            assert!(b.apply_fg(&codex, now + 3));
            assert_eq!(b.snapshot().count(St::Done), 0);
            assert_eq!(b.snapshot().count(St::Working), 1);
        }

        // La UI también retira la observación al cerrar la terminal, antes del siguiente listado.
        assert!(b.set_codex_done(&panes, T0 + 31));
        assert!(b.set_codex_done(&[], T0 + 32));
        assert!(!b.apply_fg(&codex, T0 + 33));
        assert_eq!(b.snapshot().count(St::Done), 0);
    }
}
