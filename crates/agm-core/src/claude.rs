//! Adaptador de Claude (story 26, architecture §8.2/R7): el ÚNICO módulo que conoce los formatos de los hooks de
//! Claude Code (entrada por stdin y salida del hook). Tolerante por diseño: `#[serde(default)]` + `flatten`; un evento
//! o campo desconocido se registra (ver [`Parsed::note`]) y se ignora, nunca falla. Contrastado con muestras reales de
//! Claude Code 2.1.329 (`tests/fixtures/hooks/`) y con campos inventados.
use agm_proto::{Decision, HookDecision, HookEvent};
use serde::Deserialize;
use serde_json::{Map, Value};

/// Versión de `claude` contra la que se capturaron los fixtures del contrato.
pub const CONTRACT_VERSION: &str = "2.1.329";

/// Proveedor/agente propietario de una sesión o evento de hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AgentId {
    #[default]
    Claude,
    Antigravity,
    Codex,
    Gemini,
    OpenCode,
}

impl AgentId {
    pub fn from_name(n: Option<&str>) -> Self {
        match n.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("antigravity" | "agy") => Self::Antigravity,
            Some("codex" | "codex-cli") => Self::Codex,
            Some("gemini" | "gemini-cli") => Self::Gemini,
            Some("opencode" | "opencode-cli") => Self::OpenCode,
            _ => Self::Claude,
        }
    }
    pub fn id(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Antigravity => "antigravity",
            Self::Codex => "codex",
            Self::Gemini => "gemini",
            Self::OpenCode => "opencode",
        }
    }
    pub fn as_str(self) -> &'static str {
        self.id()
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::Antigravity => "Antigravity",
            Self::Codex => "Codex",
            Self::Gemini => "Gemini",
            Self::OpenCode => "OpenCode",
        }
    }
    pub fn short(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::Antigravity => "AGY",
            Self::Codex => "Codex",
            Self::Gemini => "Gemini",
            Self::OpenCode => "OpenCode",
        }
    }
    pub fn cmd(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Antigravity => "agy",
            Self::Codex => "codex",
            Self::Gemini => "gemini",
            Self::OpenCode => "opencode",
        }
    }
}

/// Nombre del evento según `hook_event_name` / la trama.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    SessionStart,
    UserPromptSubmit,
    PreToolUse,
    PostToolUse,
    PostToolUseFailure,
    Notification,
    PermissionRequest,
    Stop,
    StopFailure,
    SessionEnd,
    /// Evento que esta versión de la app no conoce (se entrega igualmente, con `raw`).
    Unknown(String),
}
impl Kind {
    pub fn from_name(n: &str) -> Kind {
        match n {
            "SessionStart" => Kind::SessionStart,
            "UserPromptSubmit" => Kind::UserPromptSubmit,
            "PreToolUse" => Kind::PreToolUse,
            "PostToolUse" => Kind::PostToolUse,
            "PostToolUseFailure" => Kind::PostToolUseFailure,
            "Notification" => Kind::Notification,
            "PermissionRequest" => Kind::PermissionRequest,
            "Stop" => Kind::Stop,
            "StopFailure" => Kind::StopFailure,
            "SessionEnd" => Kind::SessionEnd,
            o => Kind::Unknown(o.to_string()),
        }
    }
}

/// Tipo de `Notification` (`notification_type`); los valores nuevos caen en `Other`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotificationKind {
    /// Claude espera una respuesta de permiso (visto en 2.1.329).
    PermissionPrompt,
    /// Claude terminó y espera nueva entrada del usuario.
    IdlePrompt,
    Other(String),
    /// El evento no trae `notification_type`.
    None,
}

/// Campos que esta versión del adaptador conoce; el resto va a `extra` y se registra.
const KNOWN: [&str; 30] = [
    "session_id",
    "transcript_path",
    "cwd",
    "scratchpad_dir",
    "prompt_id",
    "permission_mode",
    "effort",
    "hook_event_name",
    "tool_name",
    "tool_input",
    "tool_use_id",
    "tool_response",
    "permission_suggestions",
    "message",
    "notification_type",
    "title",
    "prompt",
    "source",
    "model",
    "reason",
    "stop_hook_active",
    "last_assistant_message",
    "background_tasks",
    "session_crons",
    "error",
    "error_type",
    "error_details",
    "agent_id",
    "agent_type",
    "duration_ms",
];

/// Entrada común de los hooks de Claude. Todo es opcional: no todos los eventos llevan todos los campos.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Input {
    pub session_id: String,
    /// Metadato del receptor Linux, nunca un campo deserializado de la entrada del agente.
    #[serde(skip)]
    pub codex_pid: Option<u32>,
    pub transcript_path: Option<String>,
    pub cwd: String,
    pub permission_mode: Option<String>,
    pub hook_event_name: Option<String>,
    pub tool_name: Option<String>,
    pub tool_input: Option<Value>,
    pub tool_use_id: Option<String>,
    pub message: Option<String>,
    pub notification_type: Option<String>,
    pub prompt: Option<String>,
    pub source: Option<String>,
    pub model: Option<String>,
    pub reason: Option<String>,
    pub stop_hook_active: Option<bool>,
    pub last_assistant_message: Option<String>,
    /// Presentes cuando el evento viene de un sub-agente (p. ej. `WebFetch` en `web-fetch`).
    pub agent_id: Option<String>,
    pub agent_type: Option<String>,
    /// Todo lo que este adaptador no conoce (campos nuevos de versiones futuras de `claude`).
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Evento interpretado, con la trama original (`raw` íntegro) conservada.
#[derive(Debug, Clone)]
pub struct Parsed {
    pub seq: u64,
    pub agent: AgentId,
    pub kind: Kind,
    pub input: Input,
    pub raw: Value,
    /// Campos de primer nivel que el adaptador no conoce.
    pub unknown_fields: Vec<String>,
}

impl Parsed {
    /// Identificador de turno si el proveedor lo incluye explícitamente en este evento.
    pub(crate) fn turn_id(&self) -> Option<&str> {
        let id = match self.agent {
            AgentId::Claude => self.raw.get("prompt_id")?.as_str()?,
            AgentId::Codex => crate::codex::turn_id(&self.raw)?,
            AgentId::Antigravity | AgentId::OpenCode | AgentId::Gemini => return None,
        };
        (!id.is_empty() && id.trim() == id && !id.chars().any(char::is_control)).then_some(id)
    }

    pub fn notification_kind(&self) -> NotificationKind {
        match self.input.notification_type.as_deref() {
            None => NotificationKind::None,
            Some("permission_prompt") => NotificationKind::PermissionPrompt,
            Some("idle_prompt") => NotificationKind::IdlePrompt,
            Some(o) => NotificationKind::Other(o.to_string()),
        }
    }
    /// Línea de log si hay algo nuevo (evento o campos desconocidos); `None` si todo es conocido.
    pub fn note(&self) -> Option<String> {
        let mut p = vec![];
        if let Kind::Unknown(n) = &self.kind {
            p.push(format!("evento desconocido `{n}`"));
        }
        if !self.unknown_fields.is_empty() {
            p.push(format!(
                "campos desconocidos [{}]",
                self.unknown_fields.join(", ")
            ));
        }
        (!p.is_empty()).then(|| format!("claude hook #{}: {} (se entrega y se ignora; claude {CONTRACT_VERSION} es la versión del contrato)", self.seq, p.join("; ")))
    }
    /// Clave de la llamada de herramienta, para correlacionar `PermissionRequest` (sin `tool_use_id`) con
    /// `PreToolUse`/`PostToolUse`: sesión + herramienta + entrada.
    pub fn call_key(&self) -> Option<String> {
        agm_proto::correlation_key(&self.raw)
    }
    /// ¿Este evento corresponde a la misma llamada que `permission`?
    pub fn same_call_as(&self, permission: &Parsed) -> bool {
        matches!((self.call_key(), permission.call_key()), (Some(a), Some(b)) if a == b)
    }
}

/// Campos conocidos en hooks de Antigravity CLI (`~/.gemini/config/hooks.json`).
const AGY_KNOWN: [&str; 17] = [
    "conversationId",
    "workspacePaths",
    "transcriptPath",
    "artifactDirectoryPath",
    "modelName",
    "lastUserInput",
    "hookEventName",
    "cwd",
    "toolCall",
    "stepIdx",
    "error",
    "executionNum",
    "terminationReason",
    "fullyIdle",
    "output",
    "timestamp",
    "source",
];

fn parse_antigravity(ev: &HookEvent) -> Parsed {
    let raw = &ev.raw;
    let s = |k: &str| raw.get(k).and_then(Value::as_str).map(str::to_string);
    let session_id = if !ev.session_id.is_empty() {
        ev.session_id.clone()
    } else {
        s("conversationId").unwrap_or_default()
    };
    let cwd = if !ev.cwd.is_empty() {
        ev.cwd.clone()
    } else {
        s("cwd")
            .or_else(|| {
                raw.get("workspacePaths")
                    .and_then(Value::as_array)
                    .and_then(|a| a.first())
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_default()
    };
    let transcript_path = ev
        .transcript
        .clone()
        .or_else(|| s("transcriptPath").filter(|t| !t.is_empty()));
    let tool_call = raw.get("toolCall");
    let tool_name = tool_call
        .and_then(|t| t.get("name"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let tool_input = tool_call.and_then(|t| t.get("args")).cloned();
    let tool_use_id = tool_call
        .and_then(|t| t.get("id"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let err_msg = raw.get("error").and_then(|e| match e {
        Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
        Value::Object(o) => o
            .get("message")
            .and_then(Value::as_str)
            .filter(|m| !m.trim().is_empty())
            .map(str::to_string),
        _ => None,
    });
    let term_reason = s("terminationReason");
    let mut notification_type = None;
    let kind = match ev.event.as_str() {
        "SessionStart" => Kind::SessionStart,
        "PreInvocation" => Kind::UserPromptSubmit,
        "PreToolUse" => {
            if tool_name.as_deref() == Some("ask_question") {
                notification_type = Some("input_needed".to_string());
                Kind::Notification
            } else {
                Kind::PreToolUse
            }
        }
        "PostToolUse" => {
            if err_msg.is_some() {
                Kind::PostToolUseFailure
            } else {
                Kind::PostToolUse
            }
        }
        "PostInvocation" => Kind::PostToolUse,
        "Stop" => {
            if err_msg.is_some()
                || term_reason
                    .as_deref()
                    .is_some_and(|r| r.eq_ignore_ascii_case("ERROR"))
            {
                Kind::StopFailure
            } else {
                Kind::Stop
            }
        }
        "SessionEnd" => Kind::SessionEnd,
        other => Kind::from_name(other),
    };
    let input = Input {
        session_id,
        transcript_path,
        cwd,
        hook_event_name: s("hookEventName").or_else(|| Some(ev.event.clone())),
        tool_name,
        tool_input,
        tool_use_id,
        notification_type,
        prompt: s("lastUserInput"),
        source: s("source"),
        model: s("modelName"),
        reason: term_reason,
        last_assistant_message: err_msg,
        ..Default::default()
    };
    let unknown_fields = raw
        .as_object()
        .map(|o| {
            o.keys()
                .filter(|k| !AGY_KNOWN.contains(&k.as_str()))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    Parsed {
        seq: ev.seq,
        agent: AgentId::Antigravity,
        kind,
        input,
        raw: ev.raw.clone(),
        unknown_fields,
    }
}

/// Interpreta un `HookEvent` de la trama. No falla nunca: si `raw` no es un objeto reconocible, queda un `Input`
/// vacío y el evento sigue entregándose con su `raw`.
pub fn parse(ev: &HookEvent) -> Parsed {
    let agent = match ev.agent.as_deref() {
        Some(a) => AgentId::from_name(Some(a)),
        None if ev.raw.get("conversationId").is_some() && ev.raw.get("session_id").is_none() => {
            AgentId::Antigravity
        }
        None => AgentId::Claude,
    };
    if agent == AgentId::Antigravity {
        return parse_antigravity(ev);
    }
    let mut input: Input = serde_json::from_value(ev.raw.clone()).unwrap_or_default();
    // Un campo conocido con tipo inesperado hace fallar `from_value`; se recupera lo esencial de la cabecera.
    if input.session_id.is_empty() {
        input.session_id = ev.session_id.clone();
    }
    if input.cwd.is_empty() {
        input.cwd = ev.cwd.clone();
    }
    if input.transcript_path.is_none() {
        input.transcript_path = ev.transcript.clone();
    }
    let unknown_fields = ev
        .raw
        .as_object()
        .map(|o| {
            o.keys()
                .filter(|k| !KNOWN.contains(&k.as_str()))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    Parsed {
        seq: ev.seq,
        agent,
        kind: Kind::from_name(&ev.event),
        input,
        raw: ev.raw.clone(),
        unknown_fields,
    }
}

/// Salida que `agm-hook` imprime para un `PermissionRequest` (idéntica a los fixtures `out.*.json` de 2.1.329).
pub fn permission_output(seq: u64, decision: Decision, reason: Option<&str>) -> Option<String> {
    agm_proto::permission_output(&HookDecision {
        seq,
        decision,
        reason: reason.map(Into::into),
    })
}

/// Extrae el número de versión de la salida de `claude --version` (`2.1.329 (Claude Code)` -> `2.1.329`).
pub fn parse_version(out: &str) -> Option<String> {
    let v = out.split_whitespace().next()?;
    (v.split('.').count() >= 2
        && v.split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())))
    .then(|| v.to_string())
}

// ---------------------------------------------------------------------------------------------
// Story 27: `GitInfo` y `claude agents --json`
// ---------------------------------------------------------------------------------------------

/// Estado de git de una carpeta tal como lo ve el core (lo consume el modelo de la story 28 y la UI de la 32).
#[derive(Debug, Clone, PartialEq)]
pub enum GitState {
    Repo(agm_proto::GitInfo),
    /// La carpeta no es un repositorio: «sin git» (no es un error).
    NoRepo,
    /// No se pudo consultar (git ausente: «n/d», S36; helper antiguo; git colgado…). El texto es solo para el log.
    Unavailable(String),
}

/// Interpreta el cuerpo de una trama `GitInfo`. Tolerante: campos ausentes toman su valor por defecto y los
/// desconocidos se ignoran; `None` solo si no es JSON de objeto.
pub fn parse_git_info(payload: &[u8]) -> Option<agm_proto::GitInfo> {
    serde_json::from_slice::<Value>(payload)
        .ok()
        .filter(Value::is_object)
        .and_then(|v| serde_json::from_value(v).ok())
}

/// Estado declarado de un agente/sesión en `claude agents --json`.
/// Valores observados con claude 2.1.330: `busy` (trabajando), `waiting` (diálogo de permiso abierto), `idle` (reposo)
/// en sesiones interactivas; `blocked` en sesiones en segundo plano.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentState {
    Working,
    Idle,
    /// Espera una decisión del usuario (permiso).
    Blocked,
    Done,
    /// Valor que esta versión no conoce (se conserva el texto).
    Other(String),
    /// El elemento no declara estado.
    Unknown,
}
impl AgentState {
    pub fn from_name(n: &str) -> AgentState {
        match n.to_ascii_lowercase().as_str() {
            "working" | "running" | "busy" | "active" => AgentState::Working,
            "idle" => AgentState::Idle,
            "waiting" | "blocked" | "needs_input" | "permission" => AgentState::Blocked,
            "done" | "completed" | "finished" | "stopped" => AgentState::Done,
            o => AgentState::Other(o.to_string()),
        }
    }
}

/// Una sesión de `claude agents --json`. Forma observada (2.1.330, ver `tests/fixtures/agents/`): array de objetos con
/// `cwd`, `kind` (`interactive`|`background`), `startedAt` (ms epoch), `sessionId`, `name` y `state` (background) o
/// `status` (interactive); las interactivas traen `pid`, las de segundo plano `id` corto. Todo opcional.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentSession {
    pub id: Option<String>,
    pub session_id: Option<String>,
    pub agent: AgentId,
    pub pid: Option<u32>,
    pub cwd: String,
    pub kind: String,
    pub name: Option<String>,
    pub state: AgentState,
    pub started_at_ms: Option<u64>,
    /// Campos de primer nivel que el adaptador no conoce (versiones futuras).
    pub extra: Map<String, Value>,
}

impl AgentSession {
    /// `waitingFor` del listado (`"permission prompt"`, `"input needed"`…), si lo trae (QA 28, O2).
    pub fn waiting_for(&self) -> Option<&str> {
        self.extra.get("waitingFor").and_then(Value::as_str)
    }
    /// El listado dice que la sesión espera algo del usuario que NO es un permiso: `"input needed"` (QA 28, O2) o cualquier otro
    /// `waitingFor` que no sea `"permission prompt"` (p. ej. `"dialog open"`, observado con 2.1.330 en un diálogo del TUI). Sin
    /// `waitingFor`, `blocked`/`waiting` sigue siendo un permiso (formato antiguo).
    pub fn waits_for_input(&self) -> bool {
        self.state == AgentState::Blocked
            && self
                .waiting_for()
                .is_some_and(|w| !w.to_ascii_lowercase().contains("permission"))
    }
}

const AGENT_KNOWN: [&str; 10] = [
    "id",
    "sessionId",
    "agent",
    "pid",
    "cwd",
    "kind",
    "name",
    "title",
    "state",
    "status",
];

/// Interpreta el stdout crudo de `claude agents --json`. Tolerante: acepta un array (lo observado) o un objeto con un
/// array en `agents`/`sessions`; un elemento que no es objeto se descarta; los campos desconocidos van a `extra`.
/// `Err` solo si no es JSON o no contiene una lista (la app degrada a lo que dicen los hooks, nunca falla).
pub fn parse_agents(raw: &[u8]) -> Result<Vec<AgentSession>, String> {
    let v: Value =
        serde_json::from_slice(raw).map_err(|e| format!("claude agents --json no es JSON: {e}"))?;
    let list = match v {
        Value::Array(a) => a,
        Value::Object(mut o) => match ["agents", "sessions"].iter().find_map(|k| o.remove(*k)) {
            Some(Value::Array(a)) => a,
            _ => return Err("claude agents --json no contiene una lista".into()),
        },
        _ => return Err("claude agents --json no contiene una lista".into()),
    };
    let s = |o: &Map<String, Value>, k: &str| o.get(k).and_then(Value::as_str).map(str::to_string);
    Ok(list
        .into_iter()
        .filter_map(|e| {
            let Value::Object(o) = e else { return None };
            let state = o
                .get("state")
                .or_else(|| o.get("status"))
                .and_then(Value::as_str)
                .map_or(AgentState::Unknown, AgentState::from_name);
            Some(AgentSession {
                id: s(&o, "id"),
                session_id: s(&o, "sessionId"),
                agent: AgentId::from_name(s(&o, "agent").as_deref()),
                pid: o
                    .get("pid")
                    .and_then(Value::as_u64)
                    .and_then(|p| u32::try_from(p).ok()),
                cwd: s(&o, "cwd").unwrap_or_default(),
                kind: s(&o, "kind").unwrap_or_default(),
                name: s(&o, "name").or_else(|| s(&o, "title")),
                state,
                started_at_ms: o.get("startedAt").and_then(Value::as_u64),
                extra: o
                    .iter()
                    .filter(|(k, _)| {
                        !AGENT_KNOWN.contains(&k.as_str()) && k.as_str() != "startedAt"
                    })
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const FIX: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/hooks");
    fn fx(n: &str) -> Value {
        serde_json::from_str(&std::fs::read_to_string(format!("{FIX}/{n}")).unwrap()).unwrap()
    }
    fn ev(seq: u64, event: &str, raw: Value) -> HookEvent {
        HookEvent {
            codex_pid: None,
            seq,
            event: event.into(),
            session_id: raw["session_id"].as_str().unwrap_or_default().into(),
            cwd: raw["cwd"].as_str().unwrap_or_default().into(),
            transcript: None,
            agent: None,
            raw,
        }
    }

    /// Contrato con las muestras reales de Claude Code 2.1.329: todo se interpreta y nada es "desconocido".
    #[test]
    fn contrato_con_muestras_reales_2_1_329() {
        let casos = [
            ("SessionStart.json", "SessionStart"),
            ("UserPromptSubmit.json", "UserPromptSubmit"),
            ("PreToolUse.bash.json", "PreToolUse"),
            ("PreToolUse.read.json", "PreToolUse"),
            ("PreToolUse.write.json", "PreToolUse"),
            ("PermissionRequest.bash.json", "PermissionRequest"),
            ("PermissionRequest.write.json", "PermissionRequest"),
            ("Notification.json", "Notification"),
            // capturados en la story 26 con claude 2.1.330 (idle, otros permission_mode, Edit/WebFetch en sub-agente, PostToolUse)
            ("StopFailure.json", "StopFailure"),
            ("Notification.idle.json", "Notification"),
            ("Notification.webfetch-permission.json", "Notification"),
            ("PermissionRequest.edit.json", "PermissionRequest"),
            ("PermissionRequest.webfetch.json", "PermissionRequest"),
            (
                "PermissionRequest.bash.acceptedits.json",
                "PermissionRequest",
            ),
            ("PostToolUse.write.json", "PostToolUse"),
            ("PostToolUse.edit.json", "PostToolUse"),
            ("Stop.json", "Stop"),
            ("SessionEnd.json", "SessionEnd"),
        ];
        for (f, name) in casos {
            let raw = fx(f);
            let p = parse(&ev(1, name, raw.clone()));
            assert_eq!(p.kind, Kind::from_name(name), "{f}");
            assert!(!matches!(p.kind, Kind::Unknown(_)), "{f}");
            assert!(
                !p.input.session_id.is_empty() && p.input.cwd.starts_with('/'),
                "{f}"
            );
            assert_eq!(p.input.hook_event_name.as_deref(), Some(name), "{f}");
            assert_eq!(
                p.unknown_fields,
                Vec::<String>::new(),
                "{f}: campo real no contemplado en KNOWN"
            );
            assert!(p.note().is_none(), "{f}");
            assert_eq!(p.raw, raw, "{f}: raw íntegro");
        }
        let p = parse(&ev(
            2,
            "PermissionRequest",
            fx("PermissionRequest.bash.json"),
        ));
        assert_eq!(p.input.tool_name.as_deref(), Some("Bash"));
        assert!(
            p.input.tool_use_id.is_none(),
            "PermissionRequest no trae tool_use_id"
        );
        assert!(p.input.tool_input.unwrap()["command"]
            .as_str()
            .unwrap()
            .starts_with("touch"));
        assert_eq!(
            parse(&ev(3, "Notification", fx("Notification.json"))).notification_kind(),
            NotificationKind::PermissionPrompt
        );
        assert_eq!(
            parse(&ev(3, "StopFailure", fx("StopFailure.json")))
                .input
                .last_assistant_message
                .as_deref()
                .map(|m| m.starts_with("API Error")),
            Some(true)
        );
        // fixtures nuevos: idle real, modo de permisos y sub-agente
        assert_eq!(
            parse(&ev(3, "Notification", fx("Notification.idle.json"))).notification_kind(),
            NotificationKind::IdlePrompt
        );
        assert_eq!(
            parse(&ev(
                3,
                "PermissionRequest",
                fx("PermissionRequest.bash.acceptedits.json")
            ))
            .input
            .permission_mode
            .as_deref(),
            Some("acceptEdits")
        );
        let wf = parse(&ev(
            3,
            "PermissionRequest",
            fx("PermissionRequest.webfetch.json"),
        ));
        assert_eq!(wf.input.tool_name.as_deref(), Some("WebFetch"));
        assert_eq!(wf.input.agent_type.as_deref(), Some("web-fetch"));
    }

    #[test]
    fn campos_y_eventos_inventados_se_ignoran_y_se_registran() {
        let mut raw = fx("Stop.json");
        raw["campo_inventado"] = json!({"a": [1, {"b": null}]});
        raw["otro_nuevo"] = json!(3);
        let p = parse(&ev(9, "Stop", raw.clone()));
        assert_eq!(p.kind, Kind::Stop);
        assert_eq!(
            p.unknown_fields,
            vec!["campo_inventado".to_string(), "otro_nuevo".to_string()]
        );
        assert_eq!(p.input.extra["otro_nuevo"], json!(3));
        assert_eq!(p.raw, raw);
        let n = p.note().unwrap();
        assert!(
            n.contains("campo_inventado") && n.contains("#9") && n.contains(CONTRACT_VERSION),
            "{n}"
        );
        // evento desconocido
        let p = parse(&ev(
            10,
            "EventoDelFuturo",
            json!({"session_id": "s", "cwd": "/x", "x": 1}),
        ));
        assert_eq!(p.kind, Kind::Unknown("EventoDelFuturo".into()));
        assert!(p
            .note()
            .unwrap()
            .contains("evento desconocido `EventoDelFuturo`"));
    }

    #[test]
    fn tipos_inesperados_no_hacen_fallar() {
        for raw in [
            json!({"session_id": 5, "cwd": ["x"], "tool_input": "texto", "stop_hook_active": "sí"}),
            json!([1, 2]),
            json!(null),
            json!("x"),
        ] {
            let mut e = ev(1, "Stop", raw);
            e.session_id = "s".into();
            e.cwd = "/c".into();
            let p = parse(&e);
            assert_eq!(
                (p.input.session_id.as_str(), p.input.cwd.as_str()),
                ("s", "/c")
            );
        }
    }

    #[test]
    fn notification_idle_input_y_tipos_nuevos() {
        let base = fx("Notification.json");
        for (t, esperado) in [
            ("idle_prompt", NotificationKind::IdlePrompt),
            ("permission_prompt", NotificationKind::PermissionPrompt),
            (
                "elicitation_dialog",
                NotificationKind::Other("elicitation_dialog".into()),
            ),
        ] {
            let mut raw = base.clone();
            raw["notification_type"] = t.into();
            assert_eq!(
                parse(&ev(1, "Notification", raw)).notification_kind(),
                esperado
            );
        }
        let mut raw = base;
        raw.as_object_mut().unwrap().remove("notification_type");
        assert_eq!(
            parse(&ev(1, "Notification", raw)).notification_kind(),
            NotificationKind::None
        );
    }

    /// `PermissionRequest` no trae `tool_use_id` (A2): se correlaciona con `PreToolUse`/`PostToolUse` por
    /// sesión + herramienta + entrada.
    #[test]
    fn correlacion_de_permission_request_sin_tool_use_id() {
        let perm = parse(&ev(
            1,
            "PermissionRequest",
            fx("PermissionRequest.write.json"),
        ));
        let pre = parse(&ev(2, "PreToolUse", fx("PreToolUse.write.json")));
        assert!(perm.input.tool_use_id.is_none() && pre.input.tool_use_id.is_some());
        // Los fixtures son de llamadas distintas (rutas distintas); se construye la misma llamada a partir del permiso.
        let mut raw = perm.raw.clone();
        raw["hook_event_name"] = "PostToolUse".into();
        raw["tool_use_id"] = "toolu_x".into();
        raw["tool_response"] = json!({"ok": true});
        let post = parse(&ev(3, "PostToolUse", raw.clone()));
        assert!(post.same_call_as(&perm));
        for (k, v) in [
            ("session_id", json!("otra")),
            ("tool_name", json!("Edit")),
            ("tool_input", json!({"file_path": "/otro"})),
        ] {
            let mut r = raw.clone();
            r[k] = v;
            assert!(
                !parse(&ev(4, "PostToolUse", r)).same_call_as(&perm),
                "{k} distinto no es la misma llamada"
            );
        }
        assert!(!pre.same_call_as(&perm) || pre.input.tool_input == perm.input.tool_input);
        // sin datos suficientes no se correlaciona nunca
        assert!(!parse(&ev(5, "Stop", fx("Stop.json"))).same_call_as(&perm));
    }

    /// La salida del hook coincide con lo que Claude Code 2.1.329 aceptó en el spike (fixtures `out.*`).
    #[test]
    fn salida_del_hook_igual_a_los_fixtures() {
        let allow: Value =
            serde_json::from_str(&permission_output(1, Decision::Allow, None).unwrap()).unwrap();
        assert_eq!(allow, fx("out.allow.json"));
        let deny: Value = serde_json::from_str(
            &permission_output(1, Decision::Deny, Some("Denegado por AGCIA spike")).unwrap(),
        )
        .unwrap();
        assert_eq!(deny, fx("out.deny.json"));
        assert!(permission_output(1, Decision::Ask, Some("x")).is_none());
        // Claude ignora campos extra en la salida (fixture out.allow-extra-fields): el formato base sigue siendo válido
        assert_eq!(
            fx("out.allow-extra-fields.json")["hookSpecificOutput"]["decision"]["behavior"],
            "allow"
        );
    }

    #[test]
    fn version_de_claude() {
        assert_eq!(
            parse_version("2.1.329 (Claude Code)\n").as_deref(),
            Some("2.1.329")
        );
        assert_eq!(parse_version("2.1.329").as_deref(), Some("2.1.329"));
        assert_eq!(parse_version("bash: claude: not found"), None);
        assert_eq!(parse_version(""), None);
    }

    const AGENTS_FIX: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/agents");

    #[test]
    fn agentes_muestra_real_2_1_330() {
        let raw = std::fs::read(format!("{AGENTS_FIX}/agents.2.1.330.json")).unwrap();
        let a = parse_agents(&raw).unwrap();
        assert_eq!(a.len(), 3);
        assert_eq!(
            (
                a[0].kind.as_str(),
                &a[0].state,
                a[0].id.as_deref(),
                a[0].pid
            ),
            ("background", &AgentState::Blocked, Some("aaaa0000"), None)
        );
        assert_eq!(
            (a[1].kind.as_str(), &a[1].state, a[1].pid),
            ("interactive", &AgentState::Idle, Some(1001))
        );
        assert!(
            a.iter().all(|s| s.extra.is_empty()
                && s.started_at_ms.is_some()
                && s.session_id.is_some()
                && !s.cwd.is_empty()),
            "campos conocidos: {a:?}"
        );
        assert_eq!(parse_agents(b"[]").unwrap(), vec![]);
    }

    #[test]
    fn estado_del_listado_valores_reales_y_desconocidos() {
        assert_eq!(AgentState::from_name("busy"), AgentState::Working);
        assert_eq!(
            AgentState::from_name("waiting"),
            AgentState::Blocked,
            "diálogo de permiso abierto, no reposo"
        );
        assert_eq!(AgentState::from_name("idle"), AgentState::Idle);
        assert_eq!(AgentState::from_name("IDLE"), AgentState::Idle);
        assert_eq!(AgentState::from_name("blocked"), AgentState::Blocked);
        assert_eq!(
            AgentState::from_name("hibernating"),
            AgentState::Other("hibernating".into())
        );
        assert_eq!(AgentState::from_name(""), AgentState::Other(String::new()));
    }

    #[test]
    fn agentes_tolerante_a_cambios_de_forma() {
        // campos nuevos, estado nuevo, elementos basura, envoltorio de objeto
        let a = parse_agents(br#"{"agents":[{"cwd":"/x","status":"hibernating","futuro":{"a":1},"startedAt":5},7,"x",{"state":"working"}]}"#).unwrap();
        assert_eq!(a.len(), 2);
        assert_eq!(a[0].state, AgentState::Other("hibernating".into()));
        assert_eq!(a[0].extra.get("futuro"), Some(&json!({"a":1})));
        assert_eq!(
            (a[1].state.clone(), a[1].cwd.as_str()),
            (AgentState::Working, "")
        );
        // no es una lista / no es JSON: Err (la app degrada, no falla)
        assert!(parse_agents(b"{\"x\":1}").is_err());
        assert!(parse_agents(b"42").is_err());
        assert!(parse_agents(b"Error: no se puede").is_err());
        assert!(parse_agents(b"").is_err());
    }

    #[test]
    fn git_info_tolerante() {
        let i = parse_git_info(
            br#"{"branch":"main","ahead":2,"futuro":[1],"files":[{"p":"a","x":"M"}]}"#,
        )
        .unwrap();
        assert_eq!(
            (
                i.branch.as_str(),
                i.ahead,
                i.behind,
                i.files.len(),
                i.files[0].y.as_str()
            ),
            ("main", 2, 0, 1, "")
        );
        assert!(parse_git_info(b"[]").is_none());
        assert!(parse_git_info(b"basura").is_none());
        assert_eq!(
            parse_git_info(b"{}").unwrap(),
            agm_proto::GitInfo::default()
        );
    }

    #[test]
    fn hooks_y_agentes_de_antigravity_se_normalizan() {
        let mk = |seq: u64, event: &str, raw: Value| HookEvent {
            codex_pid: None,
            seq,
            event: event.into(),
            session_id: String::new(),
            cwd: String::new(),
            transcript: None,
            agent: Some("antigravity".into()),
            raw,
        };
        let p = parse(&mk(
            1,
            "PreInvocation",
            json!({
                "conversationId": "conv-1",
                "workspacePaths": ["/work/app"],
                "transcriptPath": "/home/u/.gemini/antigravity-cli/brain/conv-1/.system_generated/logs/transcript.jsonl",
                "modelName": "gemini-4-neon-high",
                "lastUserInput": "hola"
            }),
        ));
        assert_eq!(p.agent, AgentId::Antigravity);
        assert_eq!(p.kind, Kind::UserPromptSubmit);
        assert_eq!(p.input.session_id, "conv-1");
        assert_eq!(p.input.cwd, "/work/app");
        assert_eq!(p.input.model.as_deref(), Some("gemini-4-neon-high"));
        assert!(p.input.transcript_path.is_some());
        assert!(p.unknown_fields.is_empty());

        let stop_err = parse(&mk(
            2,
            "Stop",
            json!({"conversationId": "conv-1", "terminationReason": "ERROR", "error": "boom"}),
        ));
        assert_eq!(stop_err.kind, Kind::StopFailure);
        assert_eq!(
            stop_err.input.last_assistant_message.as_deref(),
            Some("boom")
        );

        let stop_ok = parse(&mk(
            3,
            "Stop",
            json!({"conversationId": "conv-1", "terminationReason": "NO_TOOL_CALL"}),
        ));
        assert_eq!(stop_ok.kind, Kind::Stop);

        let a = parse_agents(br#"[{"sessionId":"conv-1","cwd":"/work/app","status":"busy","agent":"antigravity","title":"Hotfix","transcriptPath":"/t.jsonl"}]"#).unwrap();
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].agent, AgentId::Antigravity);
        assert_eq!(a[0].name.as_deref(), Some("Hotfix"));
        assert_eq!(a[0].state, AgentState::Working);
        assert_eq!(
            a[0].extra.get("transcriptPath").and_then(Value::as_str),
            Some("/t.jsonl")
        );
    }
}
