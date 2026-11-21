//! Adaptador de Claude (story 26, architecture §8.2/R7): el ÚNICO módulo que conoce los formatos de los hooks de
//! Claude Code (entrada por stdin y salida del hook). Tolerante por diseño: `#[serde(default)]` + `flatten`; un evento
//! o campo desconocido se registra (ver [`Parsed::note`]) y se ignora, nunca falla. Contrastado con muestras reales de
//! Claude Code 2.1.329 (`tests/fixtures/hooks/`) y con campos inventados.
use agm_proto::{Decision, HookDecision, HookEvent};
use serde::Deserialize;
use serde_json::{Map, Value};

/// Versión de `claude` contra la que se capturaron los fixtures del contrato.
pub const CONTRACT_VERSION: &str = "2.1.329";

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
    "session_id", "transcript_path", "cwd", "scratchpad_dir", "prompt_id", "permission_mode", "effort", "hook_event_name",
    "tool_name", "tool_input", "tool_use_id", "tool_response", "permission_suggestions", "message", "notification_type",
    "title", "prompt", "source", "model", "reason", "stop_hook_active", "last_assistant_message", "background_tasks",
    "session_crons", "error", "error_type", "error_details", "agent_id", "agent_type", "duration_ms",
];

/// Entrada común de los hooks de Claude. Todo es opcional: no todos los eventos llevan todos los campos.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Input {
    pub session_id: String,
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
    pub kind: Kind,
    pub input: Input,
    pub raw: Value,
    /// Campos de primer nivel que el adaptador no conoce.
    pub unknown_fields: Vec<String>,
}

impl Parsed {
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
            p.push(format!("campos desconocidos [{}]", self.unknown_fields.join(", ")));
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

/// Interpreta un `HookEvent` de la trama. No falla nunca: si `raw` no es un objeto reconocible, queda un `Input`
/// vacío y el evento sigue entregándose con su `raw`.
pub fn parse(ev: &HookEvent) -> Parsed {
    let mut input: Input = serde_json::from_value(ev.raw.clone()).unwrap_or_default();
    // Un campo conocido con tipo inesperado hace fallar `from_value`; se recupera lo esencial de la cabecera.
    if input.session_id.is_empty() {
        input.session_id = ev.session_id.clone();
    }
    if input.cwd.is_empty() {
        input.cwd = ev.cwd.clone();
    }
    let unknown_fields = ev.raw.as_object().map(|o| o.keys().filter(|k| !KNOWN.contains(&k.as_str())).cloned().collect()).unwrap_or_default();
    Parsed { seq: ev.seq, kind: Kind::from_name(&ev.event), input, raw: ev.raw.clone(), unknown_fields }
}

/// Salida que `agm-hook` imprime para un `PermissionRequest` (idéntica a los fixtures `out.*.json` de 2.1.329).
pub fn permission_output(seq: u64, decision: Decision, reason: Option<&str>) -> Option<String> {
    agm_proto::permission_output(&HookDecision { seq, decision, reason: reason.map(Into::into) })
}

/// Extrae el número de versión de la salida de `claude --version` (`2.1.329 (Claude Code)` -> `2.1.329`).
pub fn parse_version(out: &str) -> Option<String> {
    let v = out.split_whitespace().next()?;
    (v.split('.').count() >= 2 && v.split('.').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))).then(|| v.to_string())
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
            seq,
            event: event.into(),
            session_id: raw["session_id"].as_str().unwrap_or_default().into(),
            cwd: raw["cwd"].as_str().unwrap_or_default().into(),
            transcript: None,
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
            ("PermissionRequest.bash.acceptedits.json", "PermissionRequest"),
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
            assert!(!p.input.session_id.is_empty() && p.input.cwd.starts_with('/'), "{f}");
            assert_eq!(p.input.hook_event_name.as_deref(), Some(name), "{f}");
            assert_eq!(p.unknown_fields, Vec::<String>::new(), "{f}: campo real no contemplado en KNOWN");
            assert!(p.note().is_none(), "{f}");
            assert_eq!(p.raw, raw, "{f}: raw íntegro");
        }
        let p = parse(&ev(2, "PermissionRequest", fx("PermissionRequest.bash.json")));
        assert_eq!(p.input.tool_name.as_deref(), Some("Bash"));
        assert!(p.input.tool_use_id.is_none(), "PermissionRequest no trae tool_use_id");
        assert!(p.input.tool_input.unwrap()["command"].as_str().unwrap().starts_with("touch"));
        assert_eq!(parse(&ev(3, "Notification", fx("Notification.json"))).notification_kind(), NotificationKind::PermissionPrompt);
        assert_eq!(parse(&ev(3, "StopFailure", fx("StopFailure.json"))).input.last_assistant_message.as_deref().map(|m| m.starts_with("API Error")), Some(true));
        // fixtures nuevos: idle real, modo de permisos y sub-agente
        assert_eq!(parse(&ev(3, "Notification", fx("Notification.idle.json"))).notification_kind(), NotificationKind::IdlePrompt);
        assert_eq!(parse(&ev(3, "PermissionRequest", fx("PermissionRequest.bash.acceptedits.json"))).input.permission_mode.as_deref(), Some("acceptEdits"));
        let wf = parse(&ev(3, "PermissionRequest", fx("PermissionRequest.webfetch.json")));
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
        assert_eq!(p.unknown_fields, vec!["campo_inventado".to_string(), "otro_nuevo".to_string()]);
        assert_eq!(p.input.extra["otro_nuevo"], json!(3));
        assert_eq!(p.raw, raw);
        let n = p.note().unwrap();
        assert!(n.contains("campo_inventado") && n.contains("#9") && n.contains(CONTRACT_VERSION), "{n}");
        // evento desconocido
        let p = parse(&ev(10, "EventoDelFuturo", json!({"session_id": "s", "cwd": "/x", "x": 1})));
        assert_eq!(p.kind, Kind::Unknown("EventoDelFuturo".into()));
        assert!(p.note().unwrap().contains("evento desconocido `EventoDelFuturo`"));
    }

    #[test]
    fn tipos_inesperados_no_hacen_fallar() {
        for raw in [json!({"session_id": 5, "cwd": ["x"], "tool_input": "texto", "stop_hook_active": "sí"}), json!([1, 2]), json!(null), json!("x")] {
            let mut e = ev(1, "Stop", raw);
            e.session_id = "s".into();
            e.cwd = "/c".into();
            let p = parse(&e);
            assert_eq!((p.input.session_id.as_str(), p.input.cwd.as_str()), ("s", "/c"));
        }
    }

    #[test]
    fn notification_idle_input_y_tipos_nuevos() {
        let base = fx("Notification.json");
        for (t, esperado) in [
            ("idle_prompt", NotificationKind::IdlePrompt),
            ("permission_prompt", NotificationKind::PermissionPrompt),
            ("elicitation_dialog", NotificationKind::Other("elicitation_dialog".into())),
        ] {
            let mut raw = base.clone();
            raw["notification_type"] = t.into();
            assert_eq!(parse(&ev(1, "Notification", raw)).notification_kind(), esperado);
        }
        let mut raw = base;
        raw.as_object_mut().unwrap().remove("notification_type");
        assert_eq!(parse(&ev(1, "Notification", raw)).notification_kind(), NotificationKind::None);
    }

    /// `PermissionRequest` no trae `tool_use_id` (A2): se correlaciona con `PreToolUse`/`PostToolUse` por
    /// sesión + herramienta + entrada.
    #[test]
    fn correlacion_de_permission_request_sin_tool_use_id() {
        let perm = parse(&ev(1, "PermissionRequest", fx("PermissionRequest.write.json")));
        let pre = parse(&ev(2, "PreToolUse", fx("PreToolUse.write.json")));
        assert!(perm.input.tool_use_id.is_none() && pre.input.tool_use_id.is_some());
        // Los fixtures son de llamadas distintas (rutas distintas); se construye la misma llamada a partir del permiso.
        let mut raw = perm.raw.clone();
        raw["hook_event_name"] = "PostToolUse".into();
        raw["tool_use_id"] = "toolu_x".into();
        raw["tool_response"] = json!({"ok": true});
        let post = parse(&ev(3, "PostToolUse", raw.clone()));
        assert!(post.same_call_as(&perm));
        for (k, v) in [("session_id", json!("otra")), ("tool_name", json!("Edit")), ("tool_input", json!({"file_path": "/otro"}))] {
            let mut r = raw.clone();
            r[k] = v;
            assert!(!parse(&ev(4, "PostToolUse", r)).same_call_as(&perm), "{k} distinto no es la misma llamada");
        }
        assert!(!pre.same_call_as(&perm) || pre.input.tool_input == perm.input.tool_input);
        // sin datos suficientes no se correlaciona nunca
        assert!(!parse(&ev(5, "Stop", fx("Stop.json"))).same_call_as(&perm));
    }

    /// La salida del hook coincide con lo que Claude Code 2.1.329 aceptó en el spike (fixtures `out.*`).
    #[test]
    fn salida_del_hook_igual_a_los_fixtures() {
        let allow: Value = serde_json::from_str(&permission_output(1, Decision::Allow, None).unwrap()).unwrap();
        assert_eq!(allow, fx("out.allow.json"));
        let deny: Value = serde_json::from_str(&permission_output(1, Decision::Deny, Some("Denegado por AGCIA spike")).unwrap()).unwrap();
        assert_eq!(deny, fx("out.deny.json"));
        assert!(permission_output(1, Decision::Ask, Some("x")).is_none());
        // Claude ignora campos extra en la salida (fixture out.allow-extra-fields): el formato base sigue siendo válido
        assert_eq!(fx("out.allow-extra-fields.json")["hookSpecificOutput"]["decision"]["behavior"], "allow");
    }

    #[test]
    fn version_de_claude() {
        assert_eq!(parse_version("2.1.329 (Claude Code)\n").as_deref(), Some("2.1.329"));
        assert_eq!(parse_version("2.1.329").as_deref(), Some("2.1.329"));
        assert_eq!(parse_version("bash: claude: not found"), None);
        assert_eq!(parse_version(""), None);
    }
}
