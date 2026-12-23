//! Autorización recordada. El mismo bloqueo de Protocol serializa consumo,
//! sustitución de la sesión y revocación. Los desafíos nunca salen a disco.
use super::*;
use crate::store::{Record, Store};

const REMEMBER_SECONDS: u32 = 8 * 60 * 60;

struct Challenge {
    encoded: String,
    until: Deadline,
}

pub(super) struct Trust {
    pub(super) store: Store,
    pub(super) record: Option<Record>,
    pub(super) until: Option<Deadline>,
    origin: String,
    challenge: Option<Challenge>,
}

impl Trust {
    pub(super) fn new(store: Store, origin: String) -> Self {
        Self {
            store,
            record: None,
            until: None,
            origin,
            challenge: None,
        }
    }

    fn remember(&mut self, record: Record) -> Result<(), u16> {
        let ttl =
            Duration::try_from(record.expires - OffsetDateTime::now_utc()).map_err(|_| 410u16)?;
        if ttl.is_zero() || ttl > Duration::from_secs(REMEMBER_SECONDS.into()) {
            return Err(410);
        }
        self.until = Some(Deadline {
            monotonic: Instant::now() + ttl,
            utc: record.expires,
        });
        self.record = Some(record);
        Ok(())
    }

    fn checked(&self, id: &str) -> Result<(&Record, Deadline), u16> {
        let record = self.record.as_ref().ok_or(403u16)?;
        if record.id != id {
            return Err(403);
        }
        let until = self.until.ok_or(403u16)?;
        if until.expired() || !self.store.valid() {
            return Err(410);
        }
        Ok((record, until))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Enroll {
    device_id: String,
    project_id: String,
    permissions: Vec<String>,
    share_answer: bool,
    remember_seconds: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChallengeRequest {
    enrollment_id: String,
    permissions: Vec<String>,
    share_answer: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Resume {
    enrollment_id: String,
    challenge: String,
    proof: String,
}

fn body<T: serde::de::DeserializeOwned>(req: &Input) -> Result<T, u16> {
    serde_json::from_slice(req.body()).map_err(|_| 400)
}

impl Protocol {
    /// Solo tras la reactivación local. Ni esta carga ni el desafío inicializan Codex.
    pub(crate) fn restore_trust(&mut self) -> Result<(), u16> {
        if self.revoked || self.pairing.is_some() || self.access.is_some() {
            return Err(403);
        }
        let profile = self.profile.as_ref().ok_or(403u16)?;
        let trust = self.trust.as_mut().ok_or(403u16)?;
        let record = trust.store.load()?;
        let scopes = &record.permissions;
        if !profile.submit
            || profile.share_answer != record.share_answer
            || scopes.len() != 2 + usize::from(profile.decide)
            || !scopes.iter().any(|s| s == READ)
            || !scopes.iter().any(|s| s == SUBMIT)
            || scopes.iter().any(|s| s == RESOLVE) != profile.decide
        {
            return Err(403);
        }
        let pairing = Pairing {
            id: random_id(),
            public_key: record.key.clone(),
            permissions: record.permissions.clone(),
            approved: true,
            challenge: String::new(),
            until: Deadline::after(Duration::ZERO),
        };
        trust.remember(record)?;
        self.pairing = Some(pairing);
        self.secret.clear();
        Ok(())
    }

    /// El despachador ha verificado firma AGCIA-1, nonce y, para enroll, bearer.
    pub(super) fn trusted_request(&mut self, req: &Input) -> Result<Value, u16> {
        if self.revoked || self.trust.is_none() {
            return Err(403);
        }
        match req.uri().path() {
            "/v1/trust/enroll" => self.enroll(body(req)?),
            "/v1/trust/challenge" => {
                let nonce = single(req.headers(), "x-agcia-nonce").ok_or(401u16)?;
                self.challenge(body(req)?, nonce)
            }
            "/v1/trust/resume" => self.resume(body(req)?),
            _ => Err(404),
        }
    }

    fn enroll(&mut self, request: Enroll) -> Result<Value, u16> {
        let trust = self.trust.as_mut().ok_or(403u16)?;
        if trust.record.is_some() {
            return Err(409);
        }
        let profile = self.profile.as_ref().ok_or(403u16)?;
        let access = self.access.as_ref().ok_or(401u16)?;
        let p = self.pairing.as_mut().ok_or(403u16)?;
        if !p.approved
            || !profile.submit
            || !p.permissions.iter().any(|s| s == SUBMIT)
            || request.permissions != p.permissions
            || request.device_id != access.device_id
            || request.project_id != self.project_id
            || request.share_answer != profile.share_answer
            || request.remember_seconds != REMEMBER_SECONDS
        {
            return Err(403);
        }
        if access.until.expired() {
            return Err(401);
        }
        let record = trust
            .store
            .enroll(&p.public_key, &p.permissions, profile.share_answer)?;
        let reply = json!({
            "enrollment_id":record.id, "server_public_key":trust.store.public_key(),
            "expires_at":timestamp(record.expires),
        });
        if access.until.expired() || trust.remember(record).is_err() {
            trust.store.clear()?;
            return Err(410);
        }
        self.secret.clear();
        p.challenge.clear();
        p.until = Deadline::after(Duration::ZERO);
        self.receipts.retain(|r| !r.path.starts_with(CREATE));
        Ok(reply)
    }

    fn challenge(&mut self, request: ChallengeRequest, client_nonce: &str) -> Result<Value, u16> {
        let trust = self.trust.as_mut().ok_or(403u16)?;
        let (record, cap) = trust.checked(&request.enrollment_id)?;
        if record.permissions != request.permissions || record.share_answer != request.share_answer
        {
            return Err(403);
        }
        let until = Deadline::after(MINUTE).capped(cap);
        // La firma cubre la cadena ASCII transportada. El cliente no necesita
        // reconstruir JSON canónico ni interpretar bytes antes de verificarla.
        let claims = json!({
            "v":1, "purpose":"agcia.remote.resume", "enrollment_id":record.id,
            "origin":trust.origin, "server_public_key":trust.store.public_key(),
            "pc_id":self.pc_id, "project_id":self.project_id, "device_fingerprint":hash(&record.key),
            "permissions":record.permissions, "share_answer":record.share_answer,
            "client_nonce":client_nonce, "nonce":random_id(), "expires_at":timestamp(until.utc)
        });
        let encoded = B64.encode(claims.to_string());
        let signature = trust.store.sign(encoded.as_bytes())?;
        let reply = json!({"challenge":encoded, "signature":signature});
        // Un nuevo desafío sustituye cualquier desafío pendiente.
        trust.challenge = Some(Challenge { encoded, until });
        Ok(reply)
    }

    fn resume(&mut self, request: Resume) -> Result<Value, u16> {
        let trust = self.trust.as_mut().ok_or(403u16)?;
        // No eliminar un desafío más nuevo al recibir una respuesta retrasada.
        if trust
            .challenge
            .as_ref()
            .is_none_or(|c| c.encoded != request.challenge)
        {
            return Err(410);
        }
        let challenge = trust.challenge.take().ok_or(410u16)?;
        let (record, _) = trust.checked(&request.enrollment_id)?;
        if challenge.until.expired() {
            return Err(410);
        }
        verify(&record.key, &challenge.encoded, &request.proof)?;
        let profile = self.profile.as_ref().ok_or(403u16)?;
        let actions = if self.actions.is_none() {
            Some(Actions::start(
                &profile.binary,
                &profile.project,
                &self.pc_id,
                &self.project_id,
                &record.key,
                &record.permissions,
                profile,
            )?)
        } else {
            None
        };
        // El arranque del proveedor puede bloquear hasta varios segundos.
        trust.checked(&request.enrollment_id)?;
        if challenge.until.expired() || profile.cancel.as_ref().is_some_and(Cancel::stopped) {
            return Err(410);
        }
        if let Some(actions) = actions {
            self.actions = Some(actions);
        }
        self.receipts.clear();
        Ok(self.issue_access(Deadline::after(ACCESS)))
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING};
    use std::{fs, path::PathBuf};

    const ORIGIN: &str = "https://pc.lab.ts.net";

    struct Lab(PathBuf);

    impl Drop for Lab {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    impl Lab {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("agm-trust-{}", random_id()));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }

        fn pc(&self) -> Protocol {
            // Estos ensayos nunca deben llegar a ejecutar el proveedor.
            let mut p = Protocol::with_profile(Some(CodexProfile {
                binary: "/nonexistent/test-only".into(),
                project: self.0.to_str().unwrap().into(),
                submit: true,
                decide: false,
                share_answer: false,
                cancel: None,
            }));
            let store = Store::at(&self.0, &self.0, ORIGIN, "peer").unwrap();
            p.enable_trust(store, ORIGIN.into());
            p
        }

        fn paired(&self) -> (Protocol, Enroll) {
            let mut p = self.pc();
            let alg = &ECDSA_P256_SHA256_ASN1_SIGNING;
            let rng = rand::SystemRandom::new();
            let pkcs8 = EcdsaKeyPair::generate_pkcs8(alg, &rng).unwrap();
            let key = EcdsaKeyPair::from_pkcs8(alg, pkcs8.as_ref(), &rng).unwrap();
            let permissions = vec![READ.to_owned(), SUBMIT.to_owned()];
            p.pairing = Some(Pairing {
                id: random_id(),
                permissions: permissions.clone(),
                public_key: key.public_key().as_ref().to_vec(),
                challenge: random_id(),
                until: Deadline::after(MINUTE),
                approved: true,
            });
            let grant = p.issue_access(Deadline::after(ACCESS));
            let request = Enroll {
                device_id: grant["device_id"].as_str().unwrap().into(),
                project_id: p.project_id.clone(),
                permissions,
                share_answer: false,
                remember_seconds: REMEMBER_SECONDS,
            };
            (p, request)
        }
    }

    fn ask(enrollment_id: &str) -> ChallengeRequest {
        ChallengeRequest {
            enrollment_id: enrollment_id.into(),
            permissions: vec![READ.into(), SUBMIT.into()],
            share_answer: false,
        }
    }

    #[test]
    fn expired_access_and_wider_scope_cannot_enroll() {
        let lab = Lab::new();
        let (mut p, mut request) = lab.paired();
        request.share_answer = true;
        assert_eq!(p.enroll(request), Err(403));
        drop(p);
        let (mut p, request) = lab.paired();
        p.access.as_mut().unwrap().until = Deadline::after(Duration::ZERO);
        assert_eq!(p.enroll(request), Err(401));
        drop(p);
        assert_eq!(lab.pc().restore_trust(), Err(404));
    }

    #[test]
    fn restored_registration_pins_new_instance_and_does_not_grant_access() {
        let lab = Lab::new();
        let (mut p, request) = lab.paired();
        let enrollment = p.enroll(request).unwrap();
        let old = p.pc_id.clone();
        drop(p);
        let mut p = lab.pc();
        p.profile.as_mut().unwrap().decide = true;
        assert_eq!(p.restore_trust(), Err(403));
        p.profile.as_mut().unwrap().decide = false;
        p.restore_trust().unwrap();
        assert!(!p.linked() && p.actions.is_none());
        let id = enrollment["enrollment_id"].as_str().unwrap();
        let mut request = ask(id);
        request.permissions.push(RESOLVE.into());
        assert_eq!(p.challenge(request, "x"), Err(403));
        let signed = p.challenge(ask(id), "fresh").unwrap();
        let public = B64
            .decode(enrollment["server_public_key"].as_str().unwrap())
            .unwrap();
        let challenge = signed["challenge"].as_str().unwrap();
        verify(&public, challenge, signed["signature"].as_str().unwrap()).unwrap();
        let claims: Value = serde_json::from_slice(&B64.decode(challenge).unwrap()).unwrap();
        assert_eq!(claims["client_nonce"], "fresh");
        assert_eq!(claims["origin"], ORIGIN);
        assert_eq!(claims["pc_id"], p.pc_id);
        assert_ne!(claims["pc_id"], old);
        assert_eq!(claims["project_id"], p.project_id);
        assert_eq!(claims["server_public_key"], enrollment["server_public_key"]);
    }

    #[test]
    fn challenge_cannot_outlive_authorization_or_be_consumed_twice() {
        let lab = Lab::new();
        let (mut p, request) = lab.paired();
        let enrollment = p.enroll(request).unwrap();
        let id = enrollment["enrollment_id"].as_str().unwrap();
        p.access.as_mut().unwrap().until = Deadline::after(Duration::ZERO);
        p.expire_actions();
        assert!(!p.linked() && !p.expired());
        let cap = Deadline::after(Duration::from_secs(10));
        p.trust.as_mut().unwrap().until = Some(cap);
        let first = p.challenge(ask(id), "first").unwrap();
        assert_eq!(
            p.trust.as_ref().unwrap().challenge.as_ref().unwrap().until,
            cap
        );
        let second = p.challenge(ask(id), "second").unwrap();
        let resume = |c: &Value| Resume {
            enrollment_id: id.into(),
            challenge: c["challenge"].as_str().unwrap().into(),
            proof: "invalid".into(),
        };
        assert_eq!(p.resume(resume(&first)), Err(410));
        assert_eq!(p.resume(resume(&second)), Err(401));
        assert_eq!(p.resume(resume(&second)), Err(410));
        let third = p.challenge(ask(id), "third").unwrap();
        p.trust.as_mut().unwrap().challenge.as_mut().unwrap().until =
            Deadline::after(Duration::ZERO);
        assert_eq!(p.resume(resume(&third)), Err(410));
        p.trust.as_mut().unwrap().until = Some(Deadline::after(Duration::ZERO));
        assert_eq!(p.challenge(ask(id), "expired"), Err(410));
        assert!(!p.linked());
    }
}
