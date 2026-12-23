//! Presentación de los eventos del canal privado. La autorización sigue a cargo del auxiliar.
use agm_core::remote::Limits;
use agm_proto::remote::{Activity, Event};
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

const ACTIVITY_LIMIT: usize = 6;

pub(super) struct Invitation {
    pub project_id: String,
    pub server: String,
}

/// Un tramo negro horizontal en coordenadas de módulos. Los márgenes blancos ya vienen en el QR.
pub(super) struct Run {
    pub x: usize,
    pub y: usize,
    pub width: usize,
}

pub(super) struct Qr {
    pub side: usize,
    pub runs: Vec<Run>,
}

impl Qr {
    fn from_rows(rows: &[String]) -> Option<Self> {
        let side = rows.len();
        // QR modelo 2 (177 módulos como máximo), incluido el borde blanco de cuatro módulos.
        if !(29..=185).contains(&side) || !(side - 29).is_multiple_of(4) {
            return None;
        }
        let mut runs = Vec::new();
        for (y, row) in rows.iter().enumerate() {
            if row.len() != side {
                return None;
            }
            let mut x = 0;
            for chunk in row.as_bytes().chunk_by(|a, b| a == b) {
                match chunk[0] {
                    b'0' => {}
                    b'1' if x >= 4 && y >= 4 && y < side - 4 && x + chunk.len() <= side - 4 => {
                        runs.push(Run {
                            x,
                            y,
                            width: chunk.len(),
                        });
                    }
                    _ => return None,
                }
                x += chunk.len();
            }
        }
        (!runs.is_empty()).then_some(Self { side, runs })
    }
}

pub(super) struct Request {
    pub id: String,
    pub device: String,
    pub permissions: String,
}

pub(super) enum Phase {
    Setup,
    Preparing,
    Ready,
    Generating,
    Scan(Arc<Qr>),
    Verify { checked: bool },
    Approving,
    Approved,
    Linked,
    Revoking,
    Stopping,
    End(End),
}

pub(super) enum End {
    Cancelled,
    Stopped,
    Rejected,
    Revoked,
    Expired,
    Failed(String),
}

pub(super) struct Access {
    pub phase: Phase,
    pub limits: Limits,
    pub invite: Option<Invitation>,
    pub request: Option<Request>,
    pub deadline: Option<Instant>,
    pub activity: VecDeque<(Instant, Activity)>,
    rejecting: bool,
}

impl Default for Access {
    fn default() -> Self {
        Self {
            phase: Phase::Setup,
            limits: Limits::default(),
            invite: None,
            request: None,
            deadline: None,
            activity: VecDeque::new(),
            rejecting: false,
        }
    }
}

impl Access {
    pub fn toggle_submit(&mut self) {
        self.limits.submit = !self.limits.submit;
        if !self.limits.submit {
            self.limits.share_answer = false;
        }
    }

    pub fn toggle_share_answer(&mut self) {
        self.limits.share_answer = self.limits.submit && !self.limits.share_answer;
    }

    fn permits(&self, request: &str) -> bool {
        let mut read = false;
        let mut seen = Limits::default();
        for permission in request.split(',') {
            match permission {
                "read" if !read => read = true,
                "instruction.submit" if self.limits.submit && !seen.submit => seen.submit = true,
                "approval.resolve" if self.limits.decide && !seen.decide => seen.decide = true,
                _ => return false,
            }
        }
        read
    }

    /// La lectura del resultado es una opción local. El móvil puede pedir menos permisos.
    pub fn shares_answer(&self) -> bool {
        self.limits.share_answer
            && self.request.as_ref().is_some_and(|req| {
                req.permissions
                    .split(',')
                    .any(|p| p == "instruction.submit")
            })
    }

    pub fn end(&mut self, end: End) {
        self.phase = Phase::End(end);
        self.clear_identity();
        self.limits = Limits::default();
    }

    fn clear_identity(&mut self) {
        self.invite = None;
        self.request = None;
        self.deadline = None;
    }

    pub fn remaining(&self, now: Instant) -> Option<u64> {
        let duration = self.deadline?.saturating_duration_since(now);
        Some(duration.as_secs() + u64::from(duration.subsec_nanos() != 0))
    }

    pub fn approval(&self, now: Instant) -> Option<&Request> {
        (matches!(self.phase, Phase::Verify { checked: true }) && self.remaining(now)? > 0)
            .then_some(self.request.as_ref())
            .flatten()
    }

    pub fn revoke(&mut self) {
        self.rejecting = !matches!(self.phase, Phase::Linked);
        self.phase = Phase::Revoking;
        self.clear_identity();
    }

    pub fn stop(&mut self) {
        self.phase = Phase::Stopping;
        self.clear_identity();
    }

    /// False indica que el worker ya puede soltarse. Una transición inesperada cierra el acceso.
    pub fn apply(&mut self, event: Event, now: Instant) -> bool {
        let deadline = |seconds| Some(now + Duration::from_secs(u64::from(seconds)));
        self.phase = match event {
            Event::Ready { .. } if matches!(self.phase, Phase::Preparing) => Phase::Ready,
            Event::Invitation {
                project_id,
                server,
                rows,
                seconds,
            } if matches!(self.phase, Phase::Generating)
                && !project_id.is_empty()
                && !server.is_empty()
                && (1..=60).contains(&seconds) =>
            {
                let Some(qr) = Qr::from_rows(&rows) else {
                    self.end(End::Failed(
                        "El auxiliar devolvió un código QR inválido.".into(),
                    ));
                    return false;
                };
                self.invite = Some(Invitation { project_id, server });
                self.deadline = deadline(seconds);
                Phase::Scan(Arc::new(qr))
            }
            Event::Pending {
                id,
                device,
                permissions,
                seconds,
            } if matches!(self.phase, Phase::Scan(_))
                && !id.is_empty()
                && !device.is_empty()
                && self.permits(&permissions)
                && (1..=60).contains(&seconds) =>
            {
                self.request = Some(Request {
                    id,
                    device,
                    permissions,
                });
                self.deadline = deadline(seconds);
                Phase::Verify { checked: false }
            }
            Event::Approved if matches!(self.phase, Phase::Approving) => Phase::Approved,
            Event::Linked { seconds }
                if matches!(self.phase, Phase::Approved) && (1..=300).contains(&seconds) =>
            {
                self.deadline = deadline(seconds);
                Phase::Linked
            }
            Event::Activity { action } if !matches!(self.phase, Phase::Setup | Phase::End(_)) => {
                self.activity.push_front((now, action));
                self.activity.truncate(ACTIVITY_LIMIT);
                return true;
            }
            Event::Revoked => {
                self.end(if matches!(self.phase, Phase::Stopping) {
                    End::Stopped
                } else if self.rejecting {
                    End::Rejected
                } else {
                    End::Revoked
                });
                return false;
            }
            Event::Expired => {
                self.end(End::Expired);
                return false;
            }
            Event::Failed => {
                self.end(End::Failed(
                    "El auxiliar interrumpió la sesión privada.".into(),
                ));
                return false;
            }
            _ => {
                // El auxiliar puede haber emitido un evento justo antes de procesar la revocación.
                if matches!(self.phase, Phase::Revoking | Phase::Stopping) {
                    return true;
                }
                self.end(End::Failed(
                    "El auxiliar devolvió un estado inesperado.".into(),
                ));
                return false;
            }
        };
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inviting(now: Instant) -> Access {
        let mut access = Access {
            phase: Phase::Preparing,
            ..Access::default()
        };
        assert!(access.apply(Event::Ready { port: 5678 }, now));
        assert!(access.invite.is_none());
        access.phase = Phase::Generating;
        let mut rows = vec!["0".repeat(29); 29];
        rows[4].replace_range(4..7, "111");
        assert!(access.apply(
            Event::Invitation {
                project_id: "proyecto-efímero".into(),
                server: "huella-pc".into(),
                rows,
                seconds: 60,
            },
            now,
        ));
        assert!(matches!(&access.phase, Phase::Scan(qr) if qr.side == 29
            && qr.runs.len() == 1 && qr.runs[0].width == 3));
        access
    }

    fn request(permissions: &str) -> Event {
        Event::Pending {
            id: "solicitud".into(),
            device: "huella-teléfono".into(),
            permissions: permissions.into(),
            seconds: 60,
        }
    }

    #[test]
    fn aguarda_el_cotejo_y_desecha_el_qr_al_usarlo() {
        let now = Instant::now();
        let mut access = inviting(now);
        assert!(access.apply(request("read"), now));
        assert!(matches!(access.phase, Phase::Verify { checked: false }));
        assert!(access.approval(now).is_none());
        access.phase = Phase::Verify { checked: true };
        assert_eq!(access.approval(now).unwrap().id, "solicitud");
        assert!(access.approval(now + Duration::from_secs(60)).is_none());
        access.phase = Phase::Approving;
        assert!(access.apply(Event::Approved, now));
        assert!(access.apply(Event::Linked { seconds: 300 }, now));
        assert_eq!(access.remaining(now), Some(300));
        assert!(!access.apply(Event::Expired, now + Duration::from_secs(300)));
        assert!(matches!(access.phase, Phase::End(End::Expired)));
        assert!(access.invite.is_none() && access.request.is_none());
    }

    #[test]
    fn permisos_adicionales_son_independientes_y_empiezan_apagados() {
        let now = Instant::now();
        for (submit, decide, permissions, expected) in [
            (false, false, "read", true),
            (false, false, "read,instruction.submit", false),
            (false, false, "read,approval.resolve", false),
            (true, false, "read,instruction.submit", true),
            (true, false, "read,approval.resolve", false),
            (false, true, "read,approval.resolve", true),
            (false, true, "read,instruction.submit", false),
            (true, true, "read,instruction.submit,approval.resolve", true),
            (true, true, "instruction.submit,approval.resolve,read", true),
            (
                true,
                true,
                "read,instruction.submit,instruction.submit",
                false,
            ),
            (true, true, "approval.resolve", false),
        ] {
            let mut access = inviting(now);
            access.limits = Limits {
                submit,
                decide,
                ..Limits::default()
            };
            assert_eq!(access.apply(request(permissions), now), expected);
            if !expected {
                assert!(matches!(access.phase, Phase::End(End::Failed(_))));
                assert!(access.invite.is_none() && access.request.is_none());
            }
        }
    }

    #[test]
    fn retirar_el_envio_borra_el_consentimiento_de_respuesta() {
        let mut access = Access::default();
        access.toggle_share_answer();
        assert!(!access.limits.share_answer);
        access.toggle_submit();
        assert!(!access.limits.share_answer);
        access.toggle_share_answer();
        assert!(access.limits.share_answer);
        assert!(!access.limits.decide);
        access.toggle_submit();
        access.toggle_submit();
        assert!(!access.limits.share_answer);
    }

    #[test]
    fn comparte_solo_si_el_vinculo_solicita_envio_y_el_pc_lo_autoriza() {
        let now = Instant::now();
        for (consent, permissions, expected) in [
            (false, "read,instruction.submit", false),
            (true, "read", false),
            (true, "read,approval.resolve", false),
            (true, "instruction.submit,read", true),
        ] {
            let mut access = inviting(now);
            access.limits = Limits {
                submit: true,
                decide: true,
                share_answer: consent,
            };
            assert!(access.apply(request(permissions), now));
            assert_eq!(access.shares_answer(), expected);
            assert!(!access.apply(Event::Expired, now));
            assert!(!access.shares_answer());
            assert!(!access.limits.share_answer);
        }
    }

    #[test]
    fn rechazar_o_detener_invalida_la_invitacion_y_el_cotejo() {
        let now = Instant::now();
        let mut access = inviting(now);
        assert!(access.apply(request("read"), now));
        access.revoke();
        assert!(access.invite.is_none() && access.request.is_none());
        assert!(access.approval(now).is_none());
        assert!(!access.apply(Event::Revoked, now));
        assert!(matches!(access.phase, Phase::End(End::Rejected)));

        let mut access = inviting(now);
        access.stop();
        assert!(access.invite.is_none());
        assert!(!access.apply(Event::Revoked, now));
        assert!(matches!(access.phase, Phase::End(End::Stopped)));
    }

    #[test]
    fn actividad_acotada_y_sin_cuerpo() {
        let now = Instant::now();
        let mut access = inviting(now);
        for _ in 0..ACTIVITY_LIMIT + 1 {
            assert!(access.apply(
                Event::Activity {
                    action: Activity::Read
                },
                now
            ));
        }
        assert!(access.apply(
            Event::Activity {
                action: Activity::Rejected
            },
            now
        ));
        assert_eq!(access.activity.len(), ACTIVITY_LIMIT);
        assert!(matches!(
            access.activity.front(),
            Some((_, Activity::Rejected))
        ));
    }

    #[test]
    fn un_qr_con_margen_roto_cierra_el_acceso() {
        let now = Instant::now();
        let mut access = Access {
            phase: Phase::Generating,
            ..Access::default()
        };
        let mut rows = vec!["0".repeat(29); 29];
        rows[1].replace_range(4..5, "1");
        assert!(!access.apply(
            Event::Invitation {
                project_id: "proyecto".into(),
                server: "PC".into(),
                rows,
                seconds: 60,
            },
            now,
        ));
        assert!(matches!(access.phase, Phase::End(End::Failed(_))));
        assert!(access.invite.is_none() && access.deadline.is_none());
    }
}
