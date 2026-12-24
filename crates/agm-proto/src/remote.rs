//! Canal privado de una instancia de agm-helper --remote, independiente de --stdio.
//! JSON por líneas. Ningún evento implementa Debug para no registrar la invitación.
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Start {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<WorkspaceConfig>,
    pub project: String,
    pub origin: String,
    pub ips: Vec<IpAddr>,
    pub submit: bool,
    pub decide: bool,
    // La versión 196 rechaza campos desconocidos. Solo enviar el nuevo con consentimiento.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub share_answer: bool,
    /// ID del par de Tailscale seleccionado, solo tras autorizar la inscripción en el PC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remember_peer: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case", deny_unknown_fields)]
pub enum Control {
    WorkspaceValidate {
        id: String,
    },
    WorkspaceReply {
        id: String,
        response: serde_json::Value,
    },
    Invite,
    Resume,
    Approve {
        id: String,
    },
    Revoke,
    Stop,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Activity {
    Read,
    Instruction,
    Receipt,
    Approvals,
    Decision,
    Rejected,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case", deny_unknown_fields)]
pub enum Event {
    WorkspaceCheck {
        id: String,
    },
    WorkspaceCancelled {
        id: String,
    },
    WorkspaceRequest {
        id: String,
        request: serde_json::Value,
        expires_ms: u64,
    },
    WorkspaceState {
        device: String,
        server: String,
        permissions: Permissions,
        connected: bool,
    },
    WorkspaceRetry,
    Ready {
        port: u16,
    },
    Invitation {
        project_id: String,
        server: String,
        // Cuadrado con margen blanco. Cada fila contiene '1' negro y '0' blanco.
        rows: Vec<String>,
        seconds: u32,
    },
    Pending {
        id: String,
        device: String,
        permissions: String,
        seconds: u32,
    },
    Approved,
    Linked {
        seconds: u32,
    },
    Remembered {
        device: String,
        permissions: String,
        seconds: u32,
    },
    Dormant,
    Watching {
        seconds: u32,
    },
    Activity {
        action: Activity,
    },
    Revoked,
    Expired,
    Failed,
}

/// Perfil separado del piloto. El catálogo es el único permiso implícito.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceConfig {
    pub peer: String,
    pub permissions: Permissions,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Permissions {
    pub files: bool,
    pub open: bool,
    pub screen: bool,
    pub input: bool,
}
impl Permissions {
    pub fn allows(&self, op: &str) -> bool {
        match op {
            "projects.list" => true,
            "files.list" | "files.read" => self.files,
            "project.open" => self.open,
            "terminal.screen" => self.screen,
            "terminal.input" => self.input && self.screen,
            _ => false,
        }
    }

    pub fn includes(&self, permissions: Self) -> bool {
        (!permissions.files || self.files)
            && (!permissions.open || self.open)
            && (!permissions.screen || self.screen)
            && (!permissions.input || (self.input && permissions.screen))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn acciones_desconocidas_y_escritura_sin_pantalla_quedan_cerradas() {
        let mut p = Permissions {
            input: true,
            ..Default::default()
        };
        assert!(!p.allows("terminal.input"));
        assert!(!p.includes(p));
        p.screen = true;
        assert!(p.allows("terminal.input"));
        assert!(p.includes(Permissions::default()));
        assert!(!p.allows("terminal.exec"));
        assert!(!p.allows("files.read"));
        assert!(!p.allows("project.open"));
        assert!(p.allows("projects.list"));
        assert!(!Permissions::default().includes(p));
    }

    #[test]
    fn respuestas_solo_con_consentimiento_y_compatibles_con_el_auxiliar_196() {
        let legacy = json!({
            "project": "/tmp/proyecto", "origin": "https://pc.red.ts.net",
            "ips": ["100.64.2.1"], "submit": true, "decide": false
        });
        let mut start: Start = serde_json::from_value(legacy.clone()).unwrap();
        assert!(!start.share_answer);
        assert!(start.remember_peer.is_none());
        assert_eq!(serde_json::to_value(&start).unwrap(), legacy);
        start.share_answer = true;
        let enabled = serde_json::to_value(&start).unwrap();
        assert_eq!(enabled["share_answer"], true);
        assert!(
            serde_json::from_value::<Start>(enabled)
                .unwrap()
                .share_answer
        );
        start.remember_peer = Some("phone-1".into());
        assert_eq!(
            serde_json::to_value(start).unwrap()["remember_peer"],
            "phone-1"
        );
    }

    #[test]
    fn reconexion_y_seguimiento_sin_contenido() {
        assert_eq!(
            serde_json::to_value(Control::Resume).unwrap(),
            json!({"cmd":"resume"})
        );
        for data in [
            json!({"event":"remembered","device":"key","permissions":"read,instruction.submit","seconds":28800}),
            json!({"event":"dormant"}),
            json!({"event":"watching","seconds":7200}),
            json!({"event":"watching","seconds":0}),
        ] {
            let event: Event = serde_json::from_value(data.clone()).unwrap();
            assert_eq!(serde_json::to_value(event).unwrap(), data);
        }
        assert!(serde_json::from_value::<Event>(
            json!({"event":"watching","seconds":5,"answer":"extra"})
        )
        .is_err());
    }
}
