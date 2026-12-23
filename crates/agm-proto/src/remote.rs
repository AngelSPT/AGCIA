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
