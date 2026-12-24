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
    pub(super) fn from_rows(rows: &[String]) -> Option<Self> {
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
    ConfirmForget,
    Forgetting,
    Preparing,
    Ready,
    Resuming,
    Generating,
    Scan(Arc<Qr>),
    Verify { checked: bool },
    Approving,
    Approved,
    Linked,
    Dormant,
    Revoking,
    Stopping,
    End(End),
}

pub(super) enum End {
    Cancelled,
    Stopped,
    Forgotten,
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
    pub remembered_until: Option<Instant>,
    pub watch_until: Option<Instant>,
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
            remembered_until: None,
            watch_until: None,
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
            self.limits.remember = false;
        }
    }

    pub fn toggle_remember(&mut self) {
        self.limits.remember = self.limits.submit && !self.limits.remember;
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

    fn accepts_enrollment(&self, device: &str, permissions: &str) -> bool {
        if !self.limits.remember
            || self.remembered_until.is_some()
            || device.trim().is_empty()
            || device.chars().any(char::is_control)
            || !self.permits(permissions)
            || !permissions.split(',').any(|p| p == "instruction.submit")
        {
            return false;
        }
        match self.phase {
            Phase::Resuming => true,
            Phase::Linked => self
                .request
                .as_ref()
                .is_some_and(|req| req.device == device && req.permissions == permissions),
            _ => false,
        }
    }

    /// La lectura del resultado es una opción local. El móvil puede pedir menos permisos.
    pub fn shares_answer(&self) -> bool {
        self.limits.share_answer && self.requested_submission()
    }

    pub fn requested_submission(&self) -> bool {
        self.request.as_ref().is_some_and(|req| {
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
        self.remembered_until = None;
        self.watch_until = None;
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
        self.rejecting = matches!(self.phase, Phase::Verify { .. });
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
            Event::Remembered {
                device,
                permissions,
                seconds,
            } if (1..=8 * 3600).contains(&seconds)
                && self.accepts_enrollment(&device, &permissions) =>
            {
                let until = now + Duration::from_secs(u64::from(seconds));
                self.remembered_until = Some(until);
                if matches!(self.phase, Phase::Linked) {
                    // Recordar no renueva el plazo de la sesión interactiva.
                    self.deadline = self.deadline.map(|d| d.min(until));
                    Phase::Linked
                } else {
                    self.request = Some(Request {
                        id: String::new(),
                        device,
                        permissions,
                    });
                    Phase::Dormant
                }
            }
            Event::Linked { seconds }
                if (matches!(self.phase, Phase::Approved)
                    || (matches!(self.phase, Phase::Linked | Phase::Dormant)
                        && self.remembered_until.is_some_and(|until| until > now)))
                    && (1..=300).contains(&seconds) =>
            {
                let until = now + Duration::from_secs(u64::from(seconds));
                self.deadline = Some(self.remembered_until.map_or(until, |d| d.min(until)));
                Phase::Linked
            }
            Event::Dormant
                if matches!(self.phase, Phase::Linked) && self.remembered_until.is_some() =>
            {
                self.deadline = None;
                Phase::Dormant
            }
            Event::Watching { seconds }
                if (matches!(self.phase, Phase::Linked)
                    || (matches!(self.phase, Phase::Dormant) && seconds == 0))
                    && self.remembered_until.is_some()
                    && seconds <= 2 * 3600 =>
            {
                self.watch_until = self
                    .remembered_until
                    .filter(|_| seconds > 0)
                    .map(|d| d.min(now + Duration::from_secs(u64::from(seconds))));
                return true;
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
                let reason = if matches!(self.phase, Phase::Resuming) {
                    "No se pudo reactivar el vínculo. Verifica su vigencia, el teléfono, el proyecto, el origen HTTPS y los mismos permisos máximos."
                } else {
                    "El auxiliar interrumpió la sesión privada."
                };
                self.end(End::Failed(reason.into()));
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

    const SUBMIT: &str = "read,instruction.submit";

    fn remembered(seconds: u32) -> Event {
        Event::Remembered {
            device: "huella-teléfono".into(),
            permissions: SUBMIT.into(),
            seconds,
        }
    }

    fn linked(now: Instant) -> Access {
        let mut access = inviting(now);
        access.toggle_submit();
        access.toggle_remember();
        assert!(access.apply(request(SUBMIT), now));
        access.phase = Phase::Approving;
        assert!(access.apply(Event::Approved, now));
        assert!(access.apply(Event::Linked { seconds: 300 }, now));
        access
    }

    #[test]
    fn recordar_y_seguir_no_renuevan_la_sesion_interactiva() {
        let now = Instant::now();
        let mut access = linked(now);
        let after = |seconds| now + Duration::from_secs(seconds);
        assert!(access.apply(remembered(28800), after(30)));
        assert!(access.apply(Event::Watching { seconds: 7200 }, after(60)));
        assert_eq!(access.remembered_until, Some(after(28830)));
        assert_eq!(access.watch_until, Some(after(7260)));
        assert_eq!(access.remaining(after(60)), Some(240));
        assert!(access.apply(Event::Dormant, after(300)));
        assert!(matches!(access.phase, Phase::Dormant));
        assert!(access.deadline.is_none());
        assert_eq!(access.watch_until, Some(after(7260)));
        assert!(access.apply(Event::Linked { seconds: 300 }, after(400)));
        assert!(access.apply(Event::Linked { seconds: 300 }, after(500)));
        assert_eq!(access.deadline, Some(after(800)));
        assert_eq!(access.remembered_until, Some(after(28830)));
        assert!(access.apply(Event::Watching { seconds: 0 }, after(600)));
        assert!(access.watch_until.is_none());
        access.stop();
        assert!(access.remembered_until.is_none());
        assert!(!access.apply(Event::Revoked, after(610)));
        assert!(matches!(access.phase, Phase::End(End::Stopped)));
    }

    #[test]
    fn reactivar_espera_al_movil_y_permite_revocar_sin_sesion() {
        let now = Instant::now();
        let mut access = Access {
            phase: Phase::Resuming,
            ..Access::default()
        };
        access.toggle_submit();
        access.toggle_remember();
        assert!(access.apply(remembered(60), now));
        assert!(matches!(access.phase, Phase::Dormant));
        assert!(access.deadline.is_none() && access.invite.is_none());
        assert!(access.approval(now).is_none());
        assert!(access.apply(Event::Linked { seconds: 300 }, now));
        assert_eq!(access.remaining(now), Some(60));
        assert!(access.apply(Event::Watching { seconds: 7200 }, now));
        assert_eq!(access.watch_until, access.remembered_until);
        assert!(access.apply(Event::Dormant, now));
        access.revoke();
        assert!(!access.apply(Event::Revoked, now));
        assert!(matches!(access.phase, Phase::End(End::Revoked)));
        assert!(access.watch_until.is_none() && access.remembered_until.is_none());
        assert!(access.request.is_none() && !access.limits.remember);
    }

    #[test]
    fn rechaza_ampliaciones_y_transiciones_sin_consentimiento() {
        let now = Instant::now();
        for event in [
            Event::Dormant,
            Event::Watching { seconds: 7200 },
            Event::Linked { seconds: 300 },
            remembered(0),
            remembered(28801),
            Event::Remembered {
                device: "otra".into(),
                permissions: SUBMIT.into(),
                seconds: 1,
            },
            Event::Remembered {
                device: "huella-teléfono".into(),
                permissions: "read".into(),
                seconds: 1,
            },
        ] {
            let mut access = linked(now);
            assert!(!access.apply(event, now));
            assert!(matches!(access.phase, Phase::End(End::Failed(_))));
        }
        let mut access = linked(now);
        access.limits.remember = false;
        assert!(!access.apply(remembered(1), now));
        for event in [remembered(2), Event::Watching { seconds: 7201 }] {
            let mut access = linked(now);
            assert!(access.apply(remembered(1), now));
            assert!(!access.apply(event, now));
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
    fn retirar_el_envio_borra_el_consentimiento_de_respuesta_e_inscripcion() {
        let mut access = Access::default();
        access.toggle_remember();
        assert!(!access.limits.remember);
        access.toggle_share_answer();
        assert!(!access.limits.share_answer);
        access.toggle_submit();
        access.toggle_remember();
        assert!(access.limits.remember);
        assert!(!access.limits.share_answer);
        access.toggle_share_answer();
        assert!(access.limits.share_answer);
        assert!(!access.limits.decide);
        access.toggle_submit();
        access.toggle_submit();
        assert!(!access.limits.remember);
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
                ..Limits::default()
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
