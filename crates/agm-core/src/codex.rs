//! Adaptador de Codex CLI (story 166, FR-108, R29/R109/S338): interpreta eventos `notify` y hooks de Codex
//! de forma tolerante (`raw` íntegro, campos desconocidos registrados en `unknown_fields` y nunca falla ante tipos
//! inesperados). Formato contrastado con fixtures sintéticos basados en `codex-cli` (`notify` JSON).
use crate::claude::{AgentId, Input, Kind, Parsed};
use agm_proto::HookEvent;
use serde_json::{json, Map, Value};

/// Versión objetivo de `codex-cli` del contrato (architecture §18.1).
pub const CONTRACT_VERSION: &str = "0.169.0";

const KNOWN: [&str; 34] = [
    "type",
    "event",
    "hook_event_name",
    "session_id",
    "session-id",
    "thread_id",
    "thread-id",
    "conversation_id",
    "turn_id",
    "turn-id",
    "cwd",
    "workdir",
    "transcript_path",
    "transcript-path",
    "rollout_path",
    "input-messages",
    "input_messages",
    "prompt",
    "last-assistant-message",
    "last_assistant_message",
    "model",
    "tool_name",
    "tool",
    "call_type",
    "tool_input",
    "input",
    "arguments",
    "command",
    "exit_code",
    "reason",
    "error",
    "message",
    "status",
    "timestamp",
];

fn str_field(raw: &Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|k| raw.get(*k).and_then(Value::as_str))
        .map(str::to_string)
}

fn non_empty_error(raw: &Value) -> Option<String> {
    match raw.get("error") {
        Some(Value::String(s)) if !s.trim().is_empty() => Some(s.clone()),
        Some(Value::Object(o)) => o
            .get("message")
            .and_then(Value::as_str)
            .filter(|m| !m.trim().is_empty())
            .map(str::to_string),
        _ => None,
    }
}

/// Interpreta un `HookEvent` emitido por Codex (`--agent codex`). Nunca falla.
pub fn parse(ev: &HookEvent) -> Parsed {
    let raw = &ev.raw;
    let event_name = if ev.event.is_empty() || ev.event.eq_ignore_ascii_case("notify") {
        str_field(raw, &["type", "hook_event_name", "event"]).unwrap_or_else(|| ev.event.clone())
    } else {
        ev.event.clone()
    };

    let session_id = if !ev.session_id.is_empty() {
        ev.session_id.clone()
    } else {
        str_field(
            raw,
            &[
                "session_id",
                "thread-id",
                "thread_id",
                "session-id",
                "conversation_id",
            ],
        )
        .unwrap_or_default()
    };
    let cwd = if !ev.cwd.is_empty() {
        ev.cwd.clone()
    } else {
        str_field(raw, &["cwd", "workdir"]).unwrap_or_default()
    };
    let transcript_path = ev.transcript.clone().or_else(|| {
        str_field(raw, &["transcript_path", "transcript-path", "rollout_path"])
            .filter(|t| !t.is_empty())
    });

    let err_msg = non_empty_error(raw);
    let exit_nonzero = raw
        .get("exit_code")
        .and_then(Value::as_i64)
        .is_some_and(|c| c != 0);

    let kind = match event_name.to_ascii_lowercase().as_str() {
        "sessionstart" | "session-start" | "session.start" => Kind::SessionStart,
        "userpromptsubmit" | "user-prompt-submit" | "agent-turn-start" | "turn-started"
        | "turn.started" => Kind::UserPromptSubmit,
        "pretooluse" | "tool-call-start" | "exec-command-begin" | "before-tool" => Kind::PreToolUse,
        "posttooluse" | "tool-call-end" | "exec-command-end" | "after-tool" => {
            if err_msg.is_some() || exit_nonzero {
                Kind::PostToolUseFailure
            } else {
                Kind::PostToolUse
            }
        }
        "posttoolusefailure" => Kind::PostToolUseFailure,
        "permissionrequest"
        | "approval-requested"
        | "approval_requested"
        | "exec-approval-request"
        | "apply-patch-approval-request"
        | "permission-request" => Kind::PermissionRequest,
        "notification" => Kind::Notification,
        "stop" | "agent-turn-complete" | "turn-complete" | "turn.completed" => Kind::Stop,
        "stopfailure" | "turn-failed" | "turn.failed" | "error" => Kind::StopFailure,
        "sessionend" | "session-end" | "session.end" => Kind::SessionEnd,
        _ => Kind::Unknown(event_name.clone()),
    };

    let cmd = raw.get("command").and_then(Value::as_str);
    let tool_name = str_field(raw, &["tool_name", "tool", "call_type"])
        .or_else(|| cmd.map(|_| "shell".to_string()));
    let tool_input = raw
        .get("tool_input")
        .or_else(|| raw.get("input"))
        .or_else(|| raw.get("arguments"))
        .cloned()
        .or_else(|| cmd.map(|c| json!({ "command": c })));
    let prompt = str_field(raw, &["prompt"]).or_else(|| {
        raw.get("input-messages")
            .or_else(|| raw.get("input_messages"))
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(Value::as_str)
            .map(str::to_string)
    });
    let last_assistant_message = if kind == Kind::StopFailure {
        err_msg.or_else(|| str_field(raw, &["message"]))
    } else {
        str_field(raw, &["last-assistant-message", "last_assistant_message"])
    };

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
        hook_event_name: (!event_name.is_empty()).then_some(event_name),
        tool_name,
        tool_input,
        message: str_field(raw, &["message"]),
        prompt,
        model: str_field(raw, &["model"]),
        reason: str_field(raw, &["reason"]),
        last_assistant_message,
        extra,
        ..Default::default()
    };

    Parsed {
        seq: ev.seq,
        agent: AgentId::Codex,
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

    const FIX: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/codex");

    fn fx(name: &str) -> Value {
        serde_json::from_str(&std::fs::read_to_string(format!("{FIX}/{name}")).unwrap()).unwrap()
    }

    fn ev(seq: u64, event: &str, raw: Value) -> HookEvent {
        HookEvent {
            seq,
            event: event.into(),
            session_id: raw["thread-id"].as_str().unwrap_or_default().into(),
            cwd: raw["cwd"].as_str().unwrap_or_default().into(),
            transcript: None,
            agent: Some("codex".into()),
            raw,
        }
    }

    #[test]
    fn fixtures_codex_se_normalizan_sin_campos_desconocidos() {
        let casos = [
            ("SessionStart.json", "notify", Kind::SessionStart),
            ("turn-started.json", "notify", Kind::UserPromptSubmit),
            ("tool-call-start.json", "notify", Kind::PreToolUse),
            ("tool-call-end.json", "notify", Kind::PostToolUse),
            (
                "notify.approval-requested.json",
                "notify",
                Kind::PermissionRequest,
            ),
            ("notify.turn-complete.json", "notify", Kind::Stop),
            ("turn-failed.json", "notify", Kind::StopFailure),
            ("SessionEnd.json", "notify", Kind::SessionEnd),
        ];
        for (file, event, expected) in casos {
            let raw = fx(file);
            let p = parse(&ev(1, event, raw.clone()));
            assert_eq!(p.agent, AgentId::Codex, "{file}");
            assert_eq!(p.kind, expected, "{file}");
            assert_eq!(
                p.input.session_id, "0194f1c2-0000-7000-8000-000000000001",
                "{file}"
            );
            assert_eq!(p.input.cwd, "/home/a/p", "{file}");
            assert!(
                p.unknown_fields.is_empty(),
                "{file}: {:?} sin contemplar",
                p.unknown_fields
            );
            assert_eq!(p.raw, raw, "{file}");
        }

        let appr = parse(&ev(2, "notify", fx("notify.approval-requested.json")));
        assert_eq!(appr.input.tool_name.as_deref(), Some("shell"));
        assert_eq!(
            appr.input
                .tool_input
                .as_ref()
                .and_then(|v| v["command"].as_str()),
            Some("cargo test -p agm-core")
        );

        let fail = parse(&ev(3, "notify", fx("turn-failed.json")));
        assert_eq!(
            fail.input.last_assistant_message.as_deref(),
            Some("API error: rate limit exceeded")
        );

        let done = parse(&ev(4, "notify", fx("notify.turn-complete.json")));
        assert_eq!(
            done.input.prompt.as_deref(),
            Some("Resume los cambios del repo")
        );
        assert_eq!(
            done.input.last_assistant_message.as_deref(),
            Some("Todo revisado y sin cambios pendientes.")
        );
    }

    #[test]
    fn campos_y_eventos_desconocidos_o_malformados_no_fallan() {
        let mut raw = fx("notify.turn-complete.json");
        raw["campo_futuro"] = json!({"x": 1});
        let p = parse(&ev(5, "notify", raw));
        assert_eq!(p.kind, Kind::Stop);
        assert_eq!(p.unknown_fields, vec!["campo_futuro".to_string()]);
        assert_eq!(p.input.extra["campo_futuro"], json!({"x": 1}));

        let unk = parse(&ev(
            6,
            "notify",
            json!({"type": "evento-nuevo", "thread-id": "t1", "cwd": "/p"}),
        ));
        assert_eq!(unk.kind, Kind::Unknown("evento-nuevo".into()));

        for bad in [
            json!({"thread-id": 99, "cwd": ["no"], "input-messages": "bad"}),
            json!(null),
            json!([1, 2]),
            json!("texto"),
        ] {
            let p = parse(&HookEvent {
                seq: 7,
                event: "notify".into(),
                session_id: "t-fb".into(),
                cwd: "/fb".into(),
                transcript: None,
                agent: Some("codex".into()),
                raw: bad,
            });
            assert_eq!(p.agent, AgentId::Codex);
            assert_eq!(
                (p.input.session_id.as_str(), p.input.cwd.as_str()),
                ("t-fb", "/fb")
            );
        }
    }
}
