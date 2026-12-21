//! QA 29 (D1): carrera real observada con `claude` 2.1.330 y `AskUserQuestion`: el listado convierte el «permiso» en `WaitingInput`
//! (O2, `from_listing = true`) ANTES de que llegue la `Notification permission_prompt` (~6 s tras el `PermissionRequest`); esa
//! notificación no cambia el estado pero `apply_hook` pone `from_listing = false`, y entonces el listado ya no puede sacar la sesión
//! de «en espera» cuando el usuario pulsa Esc (Claude no emite ningún hook): la tarjeta queda en «Espera» hasta el siguiente prompt.
use agm_core::claude::{parse, AgentSession, AgentState};
use agm_core::panel::{ProjectRoot, SessionBook, SessionState};
use agm_proto::HookEvent;

const T0: u64 = 1_795_000_000_000;

fn hook(seq: u64, name: &str, fixture: &str) -> agm_core::claude::Parsed {
    let path = format!(
        "{}/tests/fixtures/hooks/{fixture}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut raw: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    raw["session_id"] = "s".into();
    raw["cwd"] = "/home/a/p".into();
    parse(&HookEvent {
        codex_pid: None,
        seq,
        event: name.into(),
        session_id: "s".into(),
        cwd: "/home/a/p".into(),
        transcript: None,
        agent: None,
        raw,
    })
}

fn listing(state: AgentState, waiting_for: &str) -> Result<Vec<AgentSession>, String> {
    let mut a = AgentSession {
        id: None,
        session_id: Some("s".into()),
        agent: agm_core::claude::AgentId::Claude,
        pid: Some(7),
        cwd: "/home/a/p".into(),
        kind: "interactive".into(),
        name: Some("n".into()),
        state,
        started_at_ms: Some(T0 - 5000),
        extra: Default::default(),
    };
    if !waiting_for.is_empty() {
        a.extra.insert("waitingFor".into(), waiting_for.into());
    }
    Ok(vec![a])
}

#[test]
fn ask_user_question_con_la_notificacion_tardia_y_esc_no_debe_quedar_en_espera_para_siempre() {
    let mut b = SessionBook::new();
    b.set_projects(vec![ProjectRoot {
        id: "p".into(),
        path: "/home/a/p".into(),
    }]);
    b.apply_hook(&hook(1, "UserPromptSubmit", "UserPromptSubmit"), T0);
    b.apply_hook(
        &hook(2, "PermissionRequest", "PermissionRequest.bash"),
        T0 + 1_800,
    );
    // el listado (reconciliación en curso) ya dice `waiting` + `input needed` -> en espera, sin pending
    b.apply_agents(&listing(AgentState::Blocked, "input needed"), T0 + 3_200);
    assert_eq!(b.get("s").unwrap().state, SessionState::WaitingInput);
    // llega tarde la notificación `permission_prompt` (no cambia el estado)
    b.apply_hook(&hook(3, "Notification", "Notification"), T0 + 7_000);
    assert_eq!(b.get("s").unwrap().state, SessionState::WaitingInput);
    // el usuario pulsa Esc: el listado pasa a idle y Claude no emite hooks; un minuto después la sesión debe estar terminada
    b.apply_agents(&listing(AgentState::Idle, ""), T0 + 30_000);
    b.apply_agents(&listing(AgentState::Idle, ""), T0 + 60_000);
    assert_eq!(
        b.get("s").unwrap().state,
        SessionState::Done,
        "la sesión sigue en «Espera» aunque el listado diga idle (QA 29 D1)"
    );
}
