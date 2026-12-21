//! Adaptador de Gemini CLI (story 166, FR-108, S338): interpreta eventos de `gemini hooks` (0.46.0)
//! de forma tolerante (`raw` íntegro, campos desconocidos en `unknown_fields`, sin fallar ante tipos inesperados).
use crate::claude::{AgentId, Input, Kind, Parsed};
use agm_proto::HookEvent;
use serde_json::{json, Map, Value};

/// Versión instalada de `gemini` CLI contra la que se contrastó el esquema de hooks.
pub const CONTRACT_VERSION: &str = "0.46.0";

const KNOWN: [&str; 23] = [
    "session_id",
    "transcript_path",
    "cwd",
    "hook_event_name",
    "timestamp",
    "source",
    "reason",
    "prompt",
    "prompt_response",
    "stop_hook_active",
    "tool_name",
    "tool_input",
    "tool_response",
    "mcp_context",
    "original_request_name",
    "notification_type",
    "message",
    "details",
    "trigger",
    "llm_request",
    "llm_response",
    "model",
    "error",
];

fn str_field(raw: &Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|k| raw.get(*k).and_then(Value::as_str))
        .map(str::to_string)
}

fn extract_error(v: Option<&Value>) -> Option<String> {
    match v {
        Some(Value::String(s)) if !s.trim().is_empty() => Some(s.clone()),
        Some(Value::Object(o)) => o
            .get("message")
            .and_then(Value::as_str)
            .filter(|m| !m.trim().is_empty())
            .map(str::to_string),
        _ => None,
    }
}

/// Interpreta un `HookEvent` emitido por Gemini CLI (`--agent gemini`). Nunca falla.
pub fn parse(ev: &HookEvent) -> Parsed {
    let raw = &ev.raw;
    let event_name = if !ev.event.is_empty() {
        ev.event.clone()
    } else {
        str_field(raw, &["hook_event_name"]).unwrap_or_default()
    };

    let session_id = if !ev.session_id.is_empty() {
        ev.session_id.clone()
    } else {
        str_field(raw, &["session_id"]).unwrap_or_default()
    };
    let cwd = if !ev.cwd.is_empty() {
        ev.cwd.clone()
    } else {
        str_field(raw, &["cwd"]).unwrap_or_default()
    };
    let transcript_path = ev
        .transcript
        .clone()
        .or_else(|| str_field(raw, &["transcript_path"]).filter(|t| !t.is_empty()));

    let tool_err = extract_error(raw.get("tool_response").and_then(|r| r.get("error")));
    let top_err = extract_error(raw.get("error"));
    let mut notification_type = str_field(raw, &["notification_type"]);
    if notification_type
        .as_deref()
        .is_some_and(|t| t.eq_ignore_ascii_case("idleprompt") || t == "idle_prompt")
    {
        notification_type = Some("idle_prompt".to_string());
    }

    let kind = match event_name.as_str() {
        "SessionStart" => Kind::SessionStart,
        "SessionEnd" => Kind::SessionEnd,
        "BeforeAgent" | "UserPromptSubmit" => Kind::UserPromptSubmit,
        "AfterAgent" | "Stop" => {
            if top_err.is_some() {
                Kind::StopFailure
            } else {
                Kind::Stop
            }
        }
        "StopFailure" => Kind::StopFailure,
        "BeforeTool" | "PreToolUse" | "BeforeModel" | "BeforeToolSelection" | "PreCompress" => {
            Kind::PreToolUse
        }
        "AfterTool" | "PostToolUse" => {
            if tool_err.is_some() || top_err.is_some() {
                Kind::PostToolUseFailure
            } else {
                Kind::PostToolUse
            }
        }
        "PostToolUseFailure" => Kind::PostToolUseFailure,
        "AfterModel" => Kind::PostToolUse,
        "PermissionRequest" => Kind::PermissionRequest,
        "Notification" => {
            if notification_type
                .as_deref()
                .is_some_and(|t| t.eq_ignore_ascii_case("ToolPermission"))
            {
                Kind::PermissionRequest
            } else {
                Kind::Notification
            }
        }
        other => Kind::Unknown(other.to_string()),
    };

    let details = raw.get("details");
    let message = str_field(raw, &["message"]);
    let tool_name = str_field(raw, &["tool_name"]).or_else(|| {
        if kind == Kind::PermissionRequest {
            details.and_then(|d| str_field(d, &["toolName", "tool_name", "title", "type"]))
        } else {
            None
        }
    });
    let tool_input = raw.get("tool_input").cloned().or_else(|| {
        if kind == Kind::PermissionRequest {
            details
                .cloned()
                .or_else(|| message.as_deref().map(|m| json!({ "message": m })))
        } else {
            None
        }
    });
    let last_assistant_message = match kind {
        Kind::StopFailure | Kind::PostToolUseFailure => tool_err
            .or(top_err)
            .or_else(|| str_field(raw, &["prompt_response"])),
        _ => str_field(raw, &["prompt_response"]),
    };
    let model = str_field(raw, &["model"]).or_else(|| {
        raw.get("llm_request")
            .and_then(|r| r.get("model"))
            .and_then(Value::as_str)
            .map(str::to_string)
    });

    let mut unknown_fields = Vec::new();
    let mut extra = Map::new();
    if let Some(o) = raw.as_object() {
        for (k, v) in o {
            if !KNOWN.contains(&k.as_str()) {
                unknown_fields.push(k.clone());
                extra.insert(k.clone(), v.clone());
            }
        }
    }

    let input = Input {
        session_id,
        transcript_path,
        cwd,
        hook_event_name: str_field(raw, &["hook_event_name"])
            .or_else(|| (!event_name.is_empty()).then_some(event_name)),
        tool_name,
        tool_input,
        message,
        notification_type,
        prompt: str_field(raw, &["prompt"]),
        source: str_field(raw, &["source"]),
        model,
        reason: str_field(raw, &["reason"]),
        stop_hook_active: raw.get("stop_hook_active").and_then(Value::as_bool),
        last_assistant_message,
        extra,
        ..Default::default()
    };

    Parsed {
        seq: ev.seq,
        agent: AgentId::Gemini,
        kind,
        input,
        raw: raw.clone(),
        unknown_fields,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const FIX: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/gemini");

    fn fx(name: &str) -> Value {
        serde_json::from_str(&std::fs::read_to_string(format!("{FIX}/{name}")).unwrap()).unwrap()
    }

    fn ev(seq: u64, event: &str, raw: Value) -> HookEvent {
        HookEvent {
            codex_pid: None,
            seq,
            event: event.into(),
            session_id: raw["session_id"].as_str().unwrap_or_default().into(),
            cwd: raw["cwd"].as_str().unwrap_or_default().into(),
            transcript: raw["transcript_path"].as_str().map(str::to_string),
            agent: Some("gemini".into()),
            raw,
        }
    }

    #[test]
    fn fixtures_gemini_se_normalizan_sin_campos_desconocidos() {
        let casos = [
            ("SessionStart.json", "SessionStart", Kind::SessionStart),
            ("BeforeAgent.json", "BeforeAgent", Kind::UserPromptSubmit),
            ("BeforeTool.json", "BeforeTool", Kind::PreToolUse),
            (
                "Notification.ToolPermission.json",
                "Notification",
                Kind::PermissionRequest,
            ),
            ("AfterTool.json", "AfterTool", Kind::PostToolUse),
            (
                "AfterTool.error.json",
                "AfterTool",
                Kind::PostToolUseFailure,
            ),
            ("AfterAgent.json", "AfterAgent", Kind::Stop),
            ("SessionEnd.json", "SessionEnd", Kind::SessionEnd),
        ];
        for (file, event, expected) in casos {
            let raw = fx(file);
            let p = parse(&ev(1, event, raw.clone()));
            assert_eq!(p.agent, AgentId::Gemini, "{file}");
            assert_eq!(p.kind, expected, "{file}");
            assert_eq!(p.input.session_id, "gem-0001", "{file}");
            assert_eq!(p.input.cwd, "/home/a/p", "{file}");
            assert_eq!(
                p.input.transcript_path.as_deref(),
                Some("/home/a/.gemini/tmp/p/chats/session-1.json"),
                "{file}"
            );
            assert!(
                p.unknown_fields.is_empty(),
                "{file}: {:?} sin contemplar",
                p.unknown_fields
            );
            assert_eq!(p.raw, raw, "{file}");
        }

        let perm = parse(&ev(
            2,
            "Notification",
            fx("Notification.ToolPermission.json"),
        ));
        assert_eq!(perm.input.tool_name.as_deref(), Some("Shell Command"));
        assert_eq!(
            perm.input
                .tool_input
                .as_ref()
                .and_then(|v| v["command"].as_str()),
            Some("git status --short")
        );

        let err = parse(&ev(3, "AfterTool", fx("AfterTool.error.json")));
        assert_eq!(
            err.input.last_assistant_message.as_deref(),
            Some("Exit code 1")
        );

        let stop = parse(&ev(4, "AfterAgent", fx("AfterAgent.json")));
        assert_eq!(
            stop.input.last_assistant_message.as_deref(),
            Some("El repositorio está al día.")
        );
    }

    #[test]
    fn campos_y_eventos_desconocidos_o_malformados_no_fallan() {
        let mut raw = fx("AfterAgent.json");
        raw["campo_nuevo"] = json!(true);
        let p = parse(&ev(5, "AfterAgent", raw));
        assert_eq!(p.kind, Kind::Stop);
        assert_eq!(p.unknown_fields, vec!["campo_nuevo".to_string()]);
        assert_eq!(p.input.extra["campo_nuevo"], json!(true));

        let unk = parse(&ev(
            6,
            "FutureGeminiHook",
            json!({"session_id": "g1", "cwd": "/p"}),
        ));
        assert_eq!(unk.kind, Kind::Unknown("FutureGeminiHook".into()));

        for bad in [
            json!({"session_id": 123, "cwd": false, "stop_hook_active": "no"}),
            json!(null),
            json!([1]),
            json!("str"),
        ] {
            let p = parse(&HookEvent {
                codex_pid: None,
                seq: 7,
                event: "BeforeAgent".into(),
                session_id: "g-fb".into(),
                cwd: "/fb".into(),
                transcript: None,
                agent: Some("gemini".into()),
                raw: bad,
            });
            assert_eq!(p.agent, AgentId::Gemini);
            assert_eq!(
                (p.input.session_id.as_str(), p.input.cwd.as_str()),
                ("g-fb", "/fb")
            );
        }
    }
}
