//! Canal privado de una instancia de agm-helper --remote, independiente de --stdio.
//! JSON por líneas. Ningún evento implementa Debug para no registrar la invitación.
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Start {
    pub project: String,
    pub origin: String,
    pub ips: Vec<IpAddr>,
    pub submit: bool,
    pub decide: bool,
    // La versión 196 rechaza campos desconocidos. Solo enviar el nuevo con consentimiento.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub share_answer: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case", deny_unknown_fields)]
pub enum Control {
    Invite,
    Approve { id: String },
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
    Activity {
        action: Activity,
    },
    Revoked,
    Expired,
    Failed,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn respuestas_solo_con_consentimiento_y_compatibles_con_el_auxiliar_196() {
        let legacy = json!({
            "project": "/tmp/proyecto", "origin": "https://pc.red.ts.net",
            "ips": ["100.64.2.1"], "submit": true, "decide": false
        });
        let mut start: Start = serde_json::from_value(legacy.clone()).unwrap();
        assert!(!start.share_answer);
        assert_eq!(serde_json::to_value(&start).unwrap(), legacy);
        start.share_answer = true;
        let enabled = serde_json::to_value(&start).unwrap();
        assert_eq!(enabled["share_answer"], true);
        assert!(
            serde_json::from_value::<Start>(enabled)
                .unwrap()
                .share_answer
        );
    }
}
