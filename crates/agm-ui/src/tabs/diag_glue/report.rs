//! Proyección de solo lectura compartida por el cuadro y el portapapeles.
//! Solo entran capacidades conocidas, estados y horas de recepción. Nunca sesiones ni errores del proceso.

use agm_core::claude::AgentId;
use agm_core::diag::{self, Versions, ND};
use agm_core::helper_install::{assess, HelperState};
use agm_core::panel_driver::{HooksState, PanelStatus, AGENTS};

pub(super) struct Report {
    pub included: String,
    pub rows: Vec<AgentRow>,
    pub pid: &'static str,
    pub advice: Vec<String>,
}

pub(super) struct AgentRow {
    pub name: &'static str,
    pub config: &'static str,
    pub events: &'static str,
    pub history: &'static str,
    pub last_event: String,
}

fn support(ok: bool) -> &'static str {
    if ok {
        "Disponible"
    } else {
        "Sin confirmar"
    }
}

fn event_time(ms: Option<u64>) -> String {
    use agm_core::{clock, usage};
    ms.map_or_else(
        || "Sin eventos".into(),
        |ms| {
            let day = usage::local_day(ms as i64, clock::local_offset_min(ms));
            format!("{} {}", usage::fmt_day(day), clock::hhmmss(ms))
        },
    )
}

impl Report {
    pub fn new(v: &Versions, status: &PanelStatus, embedded: Option<(&str, &str)>) -> Self {
        let h = v.helper.as_ref();
        let rows = AGENTS
            .into_iter()
            .map(|agent| {
                let caps = h.map(|h| h.agent(agent));
                let config = match status.configured(agent) {
                    HooksState::Installed => "Detectados",
                    HooksState::Missing => "Sin detectar",
                    HooksState::Unknown => ND,
                };
                let events = match h.zip(caps) {
                    None => ND,
                    Some((_, c)) if !c.events => "Sin confirmar",
                    Some((h, _)) if h.hooks_busy() => "Otra instancia",
                    Some((h, _)) if !h.receives_hooks() => "Sin conexión",
                    Some(_) if status.hooks_available(agent) => "Activos",
                    Some(_) => "Pendientes",
                };
                let history = caps.map_or(ND, |c| c.history.map_or("No aplica", support));
                let last_event = event_time(status.last_event_ms(agent));
                AgentRow {
                    name: agent.label(),
                    config,
                    events,
                    history,
                    last_event,
                }
            })
            .collect();
        let mut advice = Vec::new();
        let update = if embedded.is_some() {
            "Usa Ayuda → Actualizar helper de WSL."
        } else {
            "Actualiza el helper con scripts/install-helper.sh en WSL."
        };
        let version = embedded.map_or("", |(v, _)| v);
        match assess(
            h.map(|h| (h.version.as_str(), h.features.as_slice())),
            version,
        ) {
            HelperState::Outdated { missing, .. } => {
                let reason = if missing.is_empty() {
                    "El helper conectado es anterior al incluido.".to_string()
                } else {
                    format!("El helper no confirma {}.", missing.join(", "))
                };
                advice.push(format!("{reason} {update}"));
            }
            HelperState::Missing => {
                advice.push(format!(
                    "El helper no responde. Comprueba WSL y vuelve a intentarlo. {update}"
                ));
            }
            HelperState::Ok => {}
        }
        if let Some(h) = h {
            if h.hooks_busy() {
                advice.push("Otra instancia recibe los eventos. Consulta su panel o ciérrala y reinicia AGCIA.".into());
            } else if !h.receives_hooks() {
                advice.push(
                    "El receptor de eventos está inactivo. Comprueba la conexión con WSL.".into(),
                );
            } else if AGENTS
                .into_iter()
                .any(|a| status.configured(a) == HooksState::Missing && !status.hooks_available(a))
            {
                advice.push(if embedded.is_some() {
                    "Para recibir eventos de otros agentes, usa Ayuda → Instalar hooks."
                } else {
                    "Para recibir eventos de otros agentes, usa agm-helper install-hooks en WSL."
                }.into());
            }
        }
        Self {
            included: embedded.map_or_else(
                || "Sin helper incluido".into(),
                |(v, sha)| diag::build_label(v, Some(sha)),
            ),
            rows,
            pid: h
                .and_then(|h| h.agent(AgentId::Codex).verified_pid)
                .map_or(ND, support),
            advice,
        }
    }

    pub fn text(&self, v: &Versions) -> String {
        use std::fmt::Write;
        let mut text = diag::info_text(v);
        let _ = writeln!(text, "Helper incluido: {}", self.included);
        for row in &self.rows {
            let _ = writeln!(
                text,
                "{} · Hooks {} · Eventos {} · Historial {} · Último evento {}",
                row.name, row.config, row.events, row.history, row.last_event
            );
        }
        let _ = writeln!(text, "Verificación de PID de Codex: {}", self.pid);
        for note in &self.advice {
            let _ = writeln!(text, "{note}");
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agm_core::helper_install::{HelperReport, REQUIRED_FEATURES};
    use agm_core::panel_driver::{AgentHooks, Link};
    use agm_proto::{
        FEATURE_ANTIGRAVITY, FEATURE_HOOKS, FEATURE_HOOKS_BUSY, FEATURE_TRANSCRIPTS,
        FEATURE_TREE_IGNORED,
    };

    const INCLUDED: Option<(&str, &str)> = Some(("0.1.0", "0123456789ab"));

    fn only(agent: AgentId) -> PanelStatus {
        let mut agents = AgentHooks::from_config(AGENTS.map(|a| {
            (
                a,
                if agent == a {
                    HooksState::Installed
                } else {
                    HooksState::Missing
                },
            )
        }));
        for a in AGENTS {
            agents.set_support(a, true);
        }
        PanelStatus {
            link: Link::Up {
                hooks: true,
                busy: false,
            },
            hooks: HooksState::Installed,
            agents,
        }
    }

    fn versions(features: &[&str]) -> Versions {
        Versions {
            agcia: Some("0.1.0 · SHA-256 000000000001".into()),
            helper: Some(HelperReport {
                version: "0.1.0".into(),
                features: features.iter().map(|s| s.to_string()).collect(),
                build: Some("abcdef012345".into()),
            }),
            ..Default::default()
        }
    }

    #[test]
    fn con_el_helper_actual_solo_el_proveedor_configurado_recibe_eventos() {
        let mut features = REQUIRED_FEATURES.to_vec();
        features.push(FEATURE_HOOKS);
        let v = versions(&features);
        for a in AGENTS {
            let report = Report::new(&v, &only(a), INCLUDED);
            assert_eq!(report.rows.len(), 5);
            for row in &report.rows {
                assert_eq!(row.config == "Detectados", row.name == a.label());
                assert_eq!(row.events == "Activos", row.name == a.label());
                assert_eq!(row.history == "Disponible", row.name != "Gemini");
                assert_eq!(row.last_event, "Sin eventos");
            }
            let text = report.text(&v);
            assert!(text.contains("Ayuda → Instalar hooks"));
            assert!(!text.contains("Actualizar helper"));
            assert!(text.contains("SHA-256 000000000001"));
            assert!(text.contains("SHA-256 0123456789ab"));
            assert!(text.contains("SHA-256 abcdef012345"));
        }
    }

    #[test]
    fn v19_con_el_mismo_numero_identifica_funciones_y_accion_sin_exponer_texto() {
        let mut v = versions(&[
            FEATURE_HOOKS,
            FEATURE_ANTIGRAVITY,
            FEATURE_TRANSCRIPTS,
            FEATURE_TREE_IGNORED,
            "prompt privado",
        ]);
        v.helper.as_mut().unwrap().build = None;
        let report = Report::new(&v, &only(AgentId::OpenCode), INCLUDED);
        let text = report.text(&v);
        assert!(text.contains("Helper de WSL: 0.1.0 · SHA-256 n/d"));
        assert!(text.contains("historial de Codex"));
        assert!(text.contains("eventos de OpenCode"));
        assert!(text.contains("Ayuda → Actualizar helper de WSL"));
        assert!(text.contains("OpenCode · Hooks Detectados · Eventos Sin confirmar"));
        assert!(!text.contains("prompt privado"));
    }

    #[test]
    fn sin_receptor_o_sin_helper_no_se_afirma_que_hay_eventos() {
        let mut features = REQUIRED_FEATURES.to_vec();
        features.push(FEATURE_HOOKS_BUSY);
        let v = versions(&features);
        let mut status = only(AgentId::Codex);
        let report = Report::new(&v, &status, INCLUDED);
        assert!(report.rows.iter().all(|r| r.events == "Otra instancia"));
        assert!(!report.text(&v).contains("Actualizar helper"));
        status.link = Link::Down("ruta privada".into());
        let v = Versions::default();
        let report = Report::new(&v, &status, None);
        assert!(report
            .rows
            .iter()
            .all(|r| r.events == ND && r.history == ND));
        let text = report.text(&v);
        assert!(text.contains("Comprueba WSL"));
        assert!(!text.contains("Ayuda →") && !text.contains("ruta privada"));
    }

    #[test]
    fn el_ultimo_evento_distingue_segundos_y_no_infiere_actividad() {
        let t = 1_795_391_467_000;
        assert_eq!(event_time(None), "Sin eventos");
        assert!(event_time(Some(t)).ends_with(":07"));
        assert!(event_time(Some(t + 1000)).ends_with(":08"));
    }
}
