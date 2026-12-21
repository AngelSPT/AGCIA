//! Despachador multi-agente (story 166, FR-108, S338): enruta cada [`HookEvent`] al adaptador de su proveedor
//! (`claude`, `antigravity`, `codex`, `gemini`, `opencode`) y traduce procesos en primer plano de tmux (`sessions::fg_argv`/
//! `sessions::parse_fg`) en sesiones sintéticas cuando un agente corre sin hooks.
use crate::claude::{self, AgentId, AgentSession, AgentState, Parsed};
use crate::sessions::PaneProc;
use agm_proto::HookEvent;
use serde_json::Map;

/// Prefijo de los `session_id` sintéticos creados a partir de un proceso en primer plano sin hooks.
pub const FG_SESSION_PREFIX: &str = "fg:";

/// Determina el proveedor de un [`HookEvent`] a partir de `ev.agent` (ausente = `Claude`, salvo forma Antigravity).
pub fn detect_agent(ev: &HookEvent) -> AgentId {
    match ev.agent.as_deref() {
        Some(a) => AgentId::from_name(Some(a)),
        None if ev.raw.get("conversationId").is_some() && ev.raw.get("session_id").is_none() => {
            AgentId::Antigravity
        }
        None => AgentId::Claude,
    }
}

/// Interpreta cualquier [`HookEvent`] despachándolo al adaptador de su agente (`claude.rs` queda intacto).
pub fn parse(ev: &HookEvent) -> Parsed {
    match detect_agent(ev) {
        AgentId::Codex => crate::codex::parse(ev),
        AgentId::Gemini => crate::gemini::parse(ev),
        AgentId::OpenCode => crate::opencode::parse(ev),
        AgentId::Claude | AgentId::Antigravity => claude::parse(ev),
    }
}

/// Identifica un proceso en primer plano (`#{pane_current_command}`) sin hooks como `Codex`, `Gemini` u `OpenCode`.
/// Los shells y demás comandos devuelven `None`.
pub fn fg_agent(command: &str) -> Option<AgentId> {
    let base = command
        .trim()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim_start_matches('-');
    match base.to_ascii_lowercase().as_str() {
        "codex" | "codex-cli" => Some(AgentId::Codex),
        "gemini" | "gemini-cli" => Some(AgentId::Gemini),
        "opencode" | "opencode-cli" => Some(AgentId::OpenCode),
        _ => None,
    }
}

/// `session_id` determinista para una sesión detectada solo por su proceso en primer plano en `tmux_session`.
pub fn fg_session_id(agent: AgentId, tmux_session: &str) -> String {
    format!("{FG_SESSION_PREFIX}{}:{tmux_session}", agent.id())
}

/// Convierte un [`PaneProc`] en una [`AgentSession`] sintética (`AgentState::Working`) si el proceso en primer plano
/// es `codex` o `gemini`.
pub fn fg_agent_session(proc: &PaneProc, cwd: &str) -> Option<AgentSession> {
    let agent = fg_agent(&proc.command)?;
    Some(AgentSession {
        id: Some(proc.session.clone()),
        session_id: Some(fg_session_id(agent, &proc.session)),
        agent,
        pid: None,
        cwd: cwd.to_string(),
        kind: "foreground".to_string(),
        name: Some(proc.session.clone()),
        state: AgentState::Working,
        started_at_ms: None,
        extra: Map::new(),
    })
}

/// Convierte una lista de procesos en primer plano (`sessions::parse_fg`) en sesiones `AgentSession` de Codex/Gemini.
pub fn fg_sessions<'a>(
    procs: &[PaneProc],
    mut cwd_of: impl FnMut(&str) -> &'a str,
) -> Vec<AgentSession> {
    procs
        .iter()
        .filter_map(|p| fg_agent_session(p, cwd_of(&p.session)))
        .collect()
}

/// Atajo sobre la salida cruda de `sessions::fg_argv` (`tmux list-panes ...`): interpreta los paneles de `sessions`
/// y devuelve las sesiones de `codex`/`gemini` activas en primer plano.
pub fn parse_fg_sessions(out: &str, sessions: &[String]) -> Vec<AgentSession> {
    let procs = crate::sessions::parse_fg(out, sessions);
    fg_sessions(&procs, |_| "")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn despacha_por_agent_y_preserva_claude_por_defecto() {
        let claude_ev = HookEvent {
            codex_pid: None,
            seq: 1,
            event: "Stop".into(),
            session_id: "c1".into(),
            cwd: "/p".into(),
            transcript: None,
            agent: None,
            raw: json!({"session_id": "c1", "cwd": "/p", "hook_event_name": "Stop"}),
        };
        let pc = parse(&claude_ev);
        assert_eq!(pc.agent, AgentId::Claude);
        assert_eq!(pc.kind, claude::Kind::Stop);

        let codex_ev = HookEvent {
            codex_pid: None,
            seq: 2,
            event: "notify".into(),
            session_id: String::new(),
            cwd: String::new(),
            transcript: None,
            agent: Some("codex".into()),
            raw: json!({"type": "agent-turn-complete", "thread-id": "t1", "cwd": "/p"}),
        };
        let px = parse(&codex_ev);
        assert_eq!(px.agent, AgentId::Codex);
        assert_eq!(px.kind, claude::Kind::Stop);
        assert_eq!(px.input.session_id, "t1");

        let gem_ev = HookEvent {
            codex_pid: None,
            seq: 3,
            event: "BeforeAgent".into(),
            session_id: String::new(),
            cwd: String::new(),
            transcript: None,
            agent: Some("gemini".into()),
            raw: json!({"session_id": "g1", "cwd": "/p", "hook_event_name": "BeforeAgent"}),
        };
        let pg = parse(&gem_ev);
        assert_eq!(pg.agent, AgentId::Gemini);
        assert_eq!(pg.kind, claude::Kind::UserPromptSubmit);
        assert_eq!(pg.input.session_id, "g1");

        let oc_ev = HookEvent {
            codex_pid: None,
            seq: 4,
            event: "session.created".into(),
            session_id: String::new(),
            cwd: String::new(),
            transcript: None,
            agent: Some("opencode".into()),
            raw: json!({"type": "session.created", "properties": {"info": {"id": "o1", "directory": "/p"}}}),
        };
        let po = parse(&oc_ev);
        assert_eq!(po.agent, AgentId::OpenCode);
        assert_eq!(po.kind, claude::Kind::UserPromptSubmit);
        assert_eq!(po.input.session_id, "o1");
        assert_eq!(po.input.cwd, "/p");
    }

    #[test]
    fn fg_detecta_codex_y_gemini_e_ignora_shells_y_otros() {
        assert_eq!(fg_agent("codex"), Some(AgentId::Codex));
        assert_eq!(fg_agent("/usr/local/bin/codex"), Some(AgentId::Codex));
        assert_eq!(fg_agent("gemini"), Some(AgentId::Gemini));
        assert_eq!(fg_agent("gemini-cli"), Some(AgentId::Gemini));
        assert_eq!(fg_agent("opencode"), Some(AgentId::OpenCode));
        assert_eq!(fg_agent("opencode-cli"), Some(AgentId::OpenCode));
        assert_eq!(fg_agent("bash"), None);
        assert_eq!(fg_agent("-bash"), None);
        assert_eq!(fg_agent("claude"), None);
        assert_eq!(fg_agent("vim"), None);

        let out = "p-0 0 bash\np-1 0 codex\np-2 0 gemini\np-3 1 codex\np-4 0 opencode\n";
        let sessions = vec![
            "p-0".into(),
            "p-1".into(),
            "p-2".into(),
            "p-3".into(),
            "p-4".into(),
        ];
        let list = parse_fg_sessions(out, &sessions);
        assert_eq!(list.len(), 3, "panel muerto p-3 y bash p-0 se excluyen");
        assert_eq!(
            (
                list[0].agent,
                list[0].state.clone(),
                list[0].session_id.as_deref()
            ),
            (AgentId::Codex, AgentState::Working, Some("fg:codex:p-1"))
        );
        assert_eq!(
            (
                list[1].agent,
                list[1].state.clone(),
                list[1].session_id.as_deref()
            ),
            (AgentId::Gemini, AgentState::Working, Some("fg:gemini:p-2"))
        );
        assert_eq!(
            (
                list[2].agent,
                list[2].state.clone(),
                list[2].session_id.as_deref()
            ),
            (
                AgentId::OpenCode,
                AgentState::Working,
                Some("fg:opencode:p-4")
            )
        );
    }
}
