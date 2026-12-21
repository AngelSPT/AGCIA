//! Notificaciones de Windows (story 31, FR-15, architecture §8.2): QUÉ avisar y CUÁNDO, sin UI ni WinRT (testeable en Linux).
//!
//! Regla: un aviso solo cuando una sesión ENTRA en `WaitingPermission | WaitingInput | Error`; deduplicado por sesión+estado
//! (mientras la sesión siga en ese estado no se repite, aunque lleguen más instantáneas iguales); y nunca si el usuario ya
//! está mirando esa sesión (ventana activa con la pestaña del proyecto visible). S44: `idle_prompt` tras un `Stop` no cambia
//! el estado (lo decide `panel.rs`), así que aquí no hay nada que filtrar. Sin temporizadores: se llama solo cuando llega una
//! instantánea nueva (`Event::Sessions`).
use crate::panel::{SessionState, SessionView, Snapshot};
use std::collections::HashMap;

/// Un aviso listo para mostrar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastRequest {
    /// Pestaña de proyecto (`ProjectRoot::id`) a la que llevar al hacer clic; `None` = sesión externa.
    pub project: Option<String>,
    pub session_id: String,
    pub state: SessionState,
    pub title: String,
    pub body: String,
}

/// Contexto de la ventana en el momento de la instantánea.
pub struct WindowCtx<'a> {
    /// La ventana tiene el foco del sistema.
    pub active: bool,
    /// Proyecto cuya pestaña se está viendo (`None` si está el Panel global u otra vista que no es un proyecto).
    pub visible_project: Option<&'a str>,
    /// Nombre a mostrar de un proyecto (título de su pestaña).
    pub name_of: &'a dyn Fn(&str) -> String,
}

/// Estados que avisan (FR-15).
pub fn is_notifiable(s: SessionState) -> bool {
    SessionState::ATTENTION.contains(&s)
}

/// Deduplicación por sesión+estado: recuerda el último estado visto de cada sesión.
#[derive(Debug, Default)]
pub struct Notifier {
    last: HashMap<String, SessionState>,
}

impl Notifier {
    pub fn new() -> Self {
        Self::default()
    }

    /// Procesa una instantánea y devuelve los avisos nuevos. Una sesión que cambia a un estado avisable genera UN aviso; si ya
    /// estaba en ese estado en la instantánea anterior, ninguno. Si la ventana mira esa sesión, no hay aviso pero el estado se
    /// registra igual (al perder el foco después no sale un aviso viejo). Las sesiones que ya no están se olvidan.
    pub fn observe(&mut self, snap: &Snapshot, win: &WindowCtx) -> Vec<ToastRequest> {
        self.observe_with_hidden(snap, win, |_| false)
    }

    /// Una vista maximizada puede ocultar otras terminales del mismo proyecto.
    pub fn observe_with_hidden(
        &mut self,
        snap: &Snapshot,
        win: &WindowCtx,
        hidden: impl Fn(&SessionView) -> bool,
    ) -> Vec<ToastRequest> {
        let mut out = Vec::new();
        let mut seen: HashMap<String, SessionState> = HashMap::new();
        let all = snap
            .projects
            .iter()
            .flat_map(|p| p.sessions.iter().map(move |s| (Some(p.id.as_str()), s)))
            .chain(snap.external.iter().map(|s| (None, s)));
        for (project, s) in all {
            seen.insert(s.session_id.clone(), s.state);
            if self.last.get(&s.session_id) == Some(&s.state) || !is_notifiable(s.state) {
                continue;
            }
            let looking = win.active && project.is_some() && project == win.visible_project;
            if !looking || hidden(s) {
                out.push(request(project, s, win));
            }
        }
        self.last = seen;
        out
    }
}

fn request(project: Option<&str>, s: &SessionView, win: &WindowCtx) -> ToastRequest {
    let name = match project {
        Some(p) => (win.name_of)(p),
        None => base_name(&s.cwd),
    };
    let agent = s.agent.label();
    let (what, body) = match s.state {
        SessionState::WaitingPermission => {
            let b = match &s.pending {
                Some(p) if !p.summary.is_empty() => format!("{}: {}", p.tool, p.summary),
                Some(p) => p.tool.clone(),
                None => format!("{agent} espera tu permiso"),
            };
            ("pide permiso", b)
        }
        SessionState::WaitingInput => (
            "espera tu respuesta",
            format!("{agent} necesita que le respondas"),
        ),
        _ => (
            "terminó con error",
            s.detail
                .clone()
                .filter(|d| !d.is_empty())
                .unwrap_or_else(|| format!("La sesión de {agent} falló")),
        ),
    };
    ToastRequest {
        project: project.map(str::to_string),
        session_id: s.session_id.clone(),
        state: s.state,
        title: format!("{name}: {agent} {what}"),
        body: clip(&body, 160),
    }
}

fn base_name(cwd: &str) -> String {
    let t = cwd.trim_end_matches(['/', '\\']);
    t.rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("Sesión externa")
        .to_string()
}

fn clip(s: &str, max: usize) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= max {
        return one;
    }
    let mut t: String = one.chars().take(max.saturating_sub(1)).collect();
    t.push('…');
    t
}

/// XML del toast (plantilla `ToastGeneric`, activación en primer plano; el contenido va escapado).
pub fn toast_xml(r: &ToastRequest) -> String {
    format!(
        "<toast activationType=\"foreground\" launch=\"agcia-focus\"><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>",
        xml_escape(&r.title),
        xml_escape(&r.body)
    )
}

/// Etiqueta del toast (≤ 16 caracteres; sustituye al anterior de la misma sesión en el centro de notificaciones).
pub fn toast_tag(session_id: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in session_id.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

fn xml_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&apos;"),
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => o.push(c),
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::{Pending, ProjectView, Source};

    fn sv(id: &str, st: SessionState) -> SessionView {
        SessionView {
            session_id: id.into(),
            agent: crate::claude::AgentId::Claude,
            cwd: "/mnt/c/x/demo".into(),
            name: None,
            state: st,
            turn: Default::default(),
            since_ms: 1,
            pending: None,
            external: false,
            source: Source::Hooks,
            permission_mode: None,
            detail: None,
            pid: None,
            ctx_tokens: None,
            ctx_window: None,
            ctx_stale: false,
        }
    }
    fn snap(sessions: Vec<SessionView>, external: Vec<SessionView>) -> Snapshot {
        Snapshot {
            rev: 1,
            projects: vec![ProjectView {
                id: "p1".into(),
                state: None,
                since_ms: None,
                sessions,
            }],
            external,
        }
    }
    fn name(p: &str) -> String {
        format!("Proy-{p}")
    }
    fn ctx<'a>(active: bool, visible: Option<&'a str>) -> WindowCtx<'a> {
        WindowCtx {
            active,
            visible_project: visible,
            name_of: &name,
        }
    }

    #[test]
    fn solo_estados_de_espera_y_error() {
        let mut n = Notifier::new();
        for st in [
            SessionState::Working,
            SessionState::Done,
            SessionState::Ended,
            SessionState::Unknown,
        ] {
            assert!(
                n.observe(&snap(vec![sv("a", st)], vec![]), &ctx(false, None))
                    .is_empty(),
                "{st:?}"
            );
        }
        for st in [
            SessionState::WaitingPermission,
            SessionState::WaitingInput,
            SessionState::Error,
        ] {
            let mut n = Notifier::new();
            let r = n.observe(&snap(vec![sv("a", st)], vec![]), &ctx(false, None));
            assert_eq!(r.len(), 1, "{st:?}");
            assert_eq!(r[0].project.as_deref(), Some("p1"));
        }
    }

    #[test]
    fn permiso_codex_oculto_en_la_pestana_activa_avisa_una_vez_y_sin_comando() {
        let mut n = Notifier::new();
        let mut row = sv("fg:codex:p1-2", SessionState::WaitingPermission);
        row.agent = crate::claude::AgentId::Codex;
        let s = snap(vec![row.clone()], vec![]);
        let win = ctx(true, Some("p1"));
        let notices = n.observe_with_hidden(&s, &win, |_| true);
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].session_id, row.session_id);
        assert_eq!(notices[0].body, "Codex espera tu permiso");
        assert!(n.observe_with_hidden(&s, &win, |_| true).is_empty());
        assert!(n.observe(&snap(vec![], vec![]), &win).is_empty());
        assert!(n.observe(&s, &win).is_empty());
    }

    #[test]
    fn dos_eventos_iguales_seguidos_un_solo_aviso() {
        let mut n = Notifier::new();
        let s = snap(vec![sv("a", SessionState::WaitingPermission)], vec![]);
        assert_eq!(n.observe(&s, &ctx(false, None)).len(), 1);
        assert!(n.observe(&s, &ctx(false, None)).is_empty());
        assert!(n.observe(&s, &ctx(false, None)).is_empty());
    }

    #[test]
    fn vuelve_a_avisar_tras_salir_del_estado_o_cambiar_de_estado_avisable() {
        let mut n = Notifier::new();
        let w = |st| snap(vec![sv("a", st)], vec![]);
        assert_eq!(
            n.observe(&w(SessionState::WaitingPermission), &ctx(false, None))
                .len(),
            1
        );
        assert!(n
            .observe(&w(SessionState::Working), &ctx(false, None))
            .is_empty());
        assert_eq!(
            n.observe(&w(SessionState::WaitingPermission), &ctx(false, None))
                .len(),
            1
        );
        // permiso -> error directo: otro estado avisable = otro aviso
        assert_eq!(
            n.observe(&w(SessionState::Error), &ctx(false, None)).len(),
            1
        );
    }

    #[test]
    fn dedup_es_por_sesion() {
        let mut n = Notifier::new();
        let a = sv("a", SessionState::WaitingInput);
        let b = sv("b", SessionState::WaitingInput);
        assert_eq!(
            n.observe(&snap(vec![a.clone()], vec![]), &ctx(false, None))
                .len(),
            1
        );
        let r = n.observe(&snap(vec![a, b], vec![]), &ctx(false, None));
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].session_id, "b");
    }

    #[test]
    fn sin_aviso_si_la_ventana_mira_ese_proyecto() {
        let mut n = Notifier::new();
        let s = snap(vec![sv("a", SessionState::WaitingPermission)], vec![]);
        assert!(n.observe(&s, &ctx(true, Some("p1"))).is_empty());
        // al perder el foco después, el mismo estado no genera un aviso viejo
        assert!(n.observe(&s, &ctx(false, None)).is_empty());
    }

    #[test]
    fn con_aviso_si_ventana_inactiva_otra_pestana_o_panel() {
        for c in [
            ctx(false, Some("p1")),
            ctx(true, Some("otro")),
            ctx(true, None),
        ] {
            let mut n = Notifier::new();
            assert_eq!(
                n.observe(
                    &snap(vec![sv("a", SessionState::WaitingPermission)], vec![]),
                    &c
                )
                .len(),
                1
            );
        }
    }

    #[test]
    fn externa_avisa_con_su_carpeta_y_sin_proyecto() {
        let mut n = Notifier::new();
        let r = n.observe(
            &snap(vec![], vec![sv("e", SessionState::WaitingInput)]),
            &ctx(true, Some("p1")),
        );
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].project, None);
        assert!(r[0].title.starts_with("demo:"), "{}", r[0].title);
    }

    #[test]
    fn contenido_permiso_y_error() {
        let mut n = Notifier::new();
        let mut a = sv("a", SessionState::WaitingPermission);
        a.pending = Some(Pending {
            tool: "Bash".into(),
            summary: "rm -rf <x> & \"y\"".into(),
            requested_ms: 1,
            seq: 1,
            gen: 0,
            expired: false,
        });
        let r = n.observe(&snap(vec![a], vec![]), &ctx(false, None));
        assert_eq!(r[0].title, "Proy-p1: Claude pide permiso");
        assert_eq!(r[0].body, "Bash: rm -rf <x> & \"y\"");
        let x = toast_xml(&r[0]);
        assert!(x.contains("rm -rf &lt;x&gt; &amp; &quot;y&quot;") && !x.contains("<x>"));
        let mut e = sv("e", SessionState::Error);
        e.detail = Some("rate limit".into());
        let r = Notifier::new().observe(&snap(vec![e], vec![]), &ctx(false, None));
        assert_eq!(r[0].body, "rate limit");
    }

    #[test]
    fn olvida_sesiones_desaparecidas_y_etiqueta_corta() {
        let mut n = Notifier::new();
        n.observe(
            &snap(vec![sv("a", SessionState::Error)], vec![]),
            &ctx(false, None),
        );
        n.observe(&snap(vec![], vec![]), &ctx(false, None));
        assert_eq!(
            n.observe(
                &snap(vec![sv("a", SessionState::Error)], vec![]),
                &ctx(false, None)
            )
            .len(),
            1
        );
        assert_eq!(toast_tag("abc").len(), 16);
        assert_ne!(toast_tag("a"), toast_tag("b"));
    }
}
