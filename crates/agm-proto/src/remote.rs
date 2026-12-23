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
    /// ID del par de Tailscale seleccionado, solo tras autorizar la inscripción en el PC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remember_peer: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case", deny_unknown_fields)]
pub enum Control {
    Invite,
    Resume,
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
