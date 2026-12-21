//! Adaptador de OpenCode: interpreta los eventos emitidos por el plugin `~/.config/opencode/plugins/agcia-hooks.js`
//! (`--agent opencode <event.type>`) de forma tolerante (`raw` íntegro, campos desconocidos en `unknown_fields` y sin fallar
//! ante tipos inesperados).
use crate::claude::{AgentId, Input, Kind, Parsed};
use agm_proto::HookEvent;
use serde_json::{json, Map, Value};

const KNOWN: [&str; 12] = [
    "type",
    "event",
    "properties",
    "session_id",
    "sessionID",
    "cwd",
    "directory",
    "status",
    "error",
    "permission",
    "model",
    "modelID",
];

fn str_in(v: Option<&Value>, keys: &[&str]) -> Option<String> {
    let o = v?;
    keys.iter()
        .find_map(|k| o.get(*k).and_then(Value::as_str))
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn extract_error(v: Option<&Value>) -> Option<String> {
    let v = v?;
    match v {
        Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
        Value::Object(o) => o
            .get("data")
            .and_then(|d| d.get("message"))
            .and_then(Value::as_str)
            .or_else(|| o.get("message").and_then(Value::as_str))
            .or_else(|| o.get("name").and_then(Value::as_str))
            .filter(|m| !m.trim().is_empty())
            .map(str::to_string),
        _ => None,
    }
}

/// OpenCode identifica la misma petición con nombres distintos al solicitarla y al responderla.
pub(crate) fn permission_id(p: &Parsed) -> Option<&str> {
    let field = match p.input.hook_event_name.as_deref()? {
        "permission.asked" | "permission.updated" => "id",
        "permission.replied" => "requestID",
        _ => return None,
    };
    p.raw.get("properties")?.get(field)?.as_str()
}

/// Interpreta un `HookEvent` emitido por OpenCode (`--agent opencode`). Nunca falla.
pub fn parse(ev: &HookEvent) -> Parsed {
    let raw = &ev.raw;
    let props = raw.get("properties");
    let props_info = props.and_then(|p| p.get("info"));

    let event_name = if !ev.event.is_empty() {
        ev.event.clone()
    } else {
        str_in(Some(raw), &["type", "event"]).unwrap_or_default()
    };

    let session_id = if !ev.session_id.is_empty() {
        ev.session_id.clone()
    } else {
        str_in(Some(raw), &["session_id", "sessionID"])
            .or_else(|| str_in(props, &["sessionID"]))
            .or_else(|| str_in(props_info, &["id"]))
            .unwrap_or_default()
    };

    let cwd = if !ev.cwd.is_empty() {
        ev.cwd.clone()
    } else {
        str_in(Some(raw), &["cwd", "directory"])
            .or_else(|| str_in(props, &["directory"]))
            .or_else(|| str_in(props_info, &["directory"]))
            .unwrap_or_default()
    };

    let status_type = props
        .and_then(|p| p.get("status"))
        .or_else(|| raw.get("status"))
        .and_then(|s| s.get("type"))
        .and_then(Value::as_str)
        .map(|s| s.to_ascii_lowercase());

    let err_msg = extract_error(props.and_then(|p| p.get("error")))
        .or_else(|| extract_error(raw.get("error")));

    let kind = match event_name.as_str() {
        "session.created" => Kind::UserPromptSubmit,
        "session.status" => match status_type.as_deref() {
            Some("busy" | "retry") => Kind::UserPromptSubmit,
            Some("idle") => Kind::Stop,
            _ => Kind::Unknown(event_name.clone()),
        },
        "session.idle" => Kind::Stop,
        "session.error" => Kind::StopFailure,
        "permission.asked" | "permission.updated" => Kind::PermissionRequest,
        "permission.replied" => Kind::UserPromptSubmit,
        "session.deleted" => Kind::SessionEnd,
        _ => Kind::Unknown(event_name.clone()),
    };

    let tool_name = if kind == Kind::PermissionRequest {
        str_in(props, &["permission", "type", "title", "tool_name"])
            .or_else(|| str_in(Some(raw), &["permission", "tool_name"]))
    } else {
        None
    };

    let tool_input = if kind == Kind::PermissionRequest {
        props
            .and_then(|p| p.get("metadata"))
            .filter(|m| m.is_object())
            .cloned()
            .or_else(|| {
                let title = str_in(props, &["title"]);
                let first_pat = props
                    .and_then(|p| p.get("patterns"))
                    .and_then(Value::as_array)
                    .and_then(|a| a.first())
                    .and_then(Value::as_str)
                    .map(str::to_string);
                first_pat.or(title).map(|s| json!({ "command": s }))
            })
    } else {
        None
    };

    let model = str_in(props, &["modelID"])
        .or_else(|| str_in(props_info, &["modelID"]))
        .or_else(|| str_in(Some(raw), &["modelID", "model"]));

    let last_assistant_message = if kind == Kind::StopFailure {
        err_msg
    } else {
        None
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
        transcript_path: ev.transcript.clone(),
        cwd,
        hook_event_name: (!event_name.is_empty()).then_some(event_name),
        tool_name,
        tool_input,
        model,
        last_assistant_message,
        extra,
        ..Default::default()
    };

    Parsed {
        seq: ev.seq,
        agent: AgentId::OpenCode,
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

    fn ev(seq: u64, event: &str, raw: Value) -> HookEvent {
        HookEvent {
            codex_pid: None,
            seq,
            event: event.into(),
            session_id: String::new(),
            cwd: String::new(),
            transcript: None,
            agent: Some("opencode".into()),
            raw,
        }
    }

    #[test]
    fn eventos_opencode_se_normalizan() {
        let p = parse(&ev(
            1,
            "session.created",
            json!({"type": "session.created", "properties": {"info": {"id": "ses-1", "directory": "/work/oc"}}}),
        ));
        assert_eq!(p.agent, AgentId::OpenCode);
        assert_eq!(p.kind, Kind::UserPromptSubmit);
        assert_eq!(p.input.session_id, "ses-1");
        assert_eq!(p.input.cwd, "/work/oc");

        for st in ["busy", "retry"] {
            let p = parse(&ev(
                2,
                "session.status",
                json!({"type": "session.status", "properties": {"sessionID": "ses-1", "status": {"type": st}}}),
            ));
            assert_eq!(p.kind, Kind::UserPromptSubmit, "{st}");
        }

        let idle_status = parse(&ev(
            3,
            "session.status",
            json!({"type": "session.status", "properties": {"sessionID": "ses-1", "status": {"type": "idle"}}}),
        ));
        assert_eq!(idle_status.kind, Kind::Stop);

        let idle = parse(&ev(
            4,
            "session.idle",
            json!({"type": "session.idle", "properties": {"sessionID": "ses-1"}}),
        ));
        assert_eq!(idle.kind, Kind::Stop);

        let err = parse(&ev(
            5,
            "session.error",
            json!({"type": "session.error", "properties": {"sessionID": "ses-1", "error": {"name": "APIError", "data": {"message": "Quota exceeded"}}}}),
        ));
        assert_eq!(err.kind, Kind::StopFailure);
        assert_eq!(
            err.input.last_assistant_message.as_deref(),
            Some("Quota exceeded")
        );

        let perm = parse(&ev(
            6,
            "permission.asked",
            json!({"type": "permission.asked", "properties": {"sessionID": "ses-1", "permission": "bash", "patterns": ["cargo test"]}}),
        ));
        assert_eq!(perm.kind, Kind::PermissionRequest);
        assert_eq!(perm.input.tool_name.as_deref(), Some("bash"));
        assert_eq!(
            perm.input
                .tool_input
                .as_ref()
                .and_then(|v| v["command"].as_str()),
            Some("cargo test")
        );

        let upd = parse(&ev(
            7,
            "permission.updated",
            json!({"type": "permission.updated", "properties": {"sessionID": "ses-1", "title": "Edit file"}}),
        ));
        assert_eq!(upd.kind, Kind::PermissionRequest);

        let rep = parse(&ev(
            8,
            "permission.replied",
            json!({"type": "permission.replied", "properties": {"sessionID": "ses-1", "reply": "once"}}),
        ));
        assert_eq!(rep.kind, Kind::UserPromptSubmit);
    }

    #[test]
    fn opencode_campos_desconocidos_y_malformados_no_fallan() {
        let p = parse(&ev(
            1,
            "session.idle",
            json!({"type": "session.idle", "sessionID": "s1", "campo_extra": 42}),
        ));
        assert_eq!(p.kind, Kind::Stop);
        assert_eq!(p.unknown_fields, vec!["campo_extra".to_string()]);
        assert_eq!(p.input.extra["campo_extra"], json!(42));

        let unk = parse(&ev(2, "future.event", json!({"type": "future.event"})));
        assert_eq!(unk.kind, Kind::Unknown("future.event".into()));

        for bad in [json!(null), json!([1, 2]), json!("x")] {
            let p = parse(&HookEvent {
                codex_pid: None,
                seq: 3,
                event: "session.idle".into(),
                session_id: "fb".into(),
                cwd: "/fb".into(),
                transcript: None,
                agent: Some("opencode".into()),
                raw: bad,
            });
            assert_eq!(p.agent, AgentId::OpenCode);
            assert_eq!(p.input.session_id, "fb");
            assert_eq!(p.input.cwd, "/fb");
        }
    }
}
