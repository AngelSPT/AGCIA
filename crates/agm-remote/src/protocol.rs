//! Perfil de autenticación de Desktop, arquitectura §21. El servidor serializa
//! las transiciones y suelta el bloqueo mientras consulta tmux.
use std::collections::{HashSet, VecDeque};
use std::time::{Duration, Instant};

use crate::actions::Actions;
use crate::codex::Cancel;
use agm_proto::remote::Activity;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use http::{HeaderMap, Method, Request, Response, StatusCode};
use ring::{digest, hmac, rand, signature};
use serde::Deserialize;
use serde_json::{json, Value};
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

mod trust;
mod watch;
use trust::Trust;
use watch::Watch;

type Input = Request<Vec<u8>>;
type Output = Response<Vec<u8>>;
pub const PAIRING_SECONDS: u32 = 60;
pub const ACCESS_SECONDS: u32 = 300;
const MINUTE: Duration = Duration::from_secs(PAIRING_SECONDS as u64);
const ACCESS: Duration = Duration::from_secs(ACCESS_SECONDS as u64);
const CREATE: &str = "/v1/pairings";
const SECRET: &str = "x-agcia-pairing-secret";
const AUTH: &str = "authorization";
const IDEM: &str = "idempotency-key";
const SUBMIT: &str = "instruction.submit";
const RESOLVE: &str = "approval.resolve";
const READ: &str = "read";

pub struct CodexProfile {
    pub binary: String,
    pub project: String,
    pub submit: bool,
    pub decide: bool,
    pub share_answer: bool,
    pub cancel: Option<Cancel>,
}

pub enum Decision {
    Reply(Output),
    Snapshot,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    device_public_key: String,
    device_label: String,
    requested_project_ids: Vec<String>,
    requested_permissions: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Confirm {
    device_public_key: String,
    proof: String,
    permissions_acknowledged: Vec<String>,
}

// El reloj monotónico impide prolongar la concesión al atrasar el reloj.
// UTC también hace caducar el permiso si el equipo estuvo suspendido.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Deadline {
    monotonic: Instant,
    utc: OffsetDateTime,
}

impl Deadline {
    fn remaining(self) -> u32 {
        let time = self
            .monotonic
            .saturating_duration_since(Instant::now())
            .min(
                (self.utc - OffsetDateTime::now_utc())
                    .max(time::Duration::ZERO)
                    .unsigned_abs(),
            );
        time.as_secs_f64().ceil() as u32
    }

    fn capped(self, max: Self) -> Self {
        Self {
            monotonic: self.monotonic.min(max.monotonic),
            utc: self.utc.min(max.utc),
        }
    }

    fn after(ttl: Duration) -> Self {
        Self {
            monotonic: Instant::now() + ttl,
            utc: OffsetDateTime::now_utc() + ttl,
        }
    }

    fn expired(self) -> bool {
        Instant::now() >= self.monotonic || OffsetDateTime::now_utc() >= self.utc
    }
}

struct Pairing {
    id: String,
    permissions: Vec<String>,
    public_key: Vec<u8>,
    challenge: String,
    until: Deadline,
    approved: bool,
}

struct Access {
    device_id: String,
    token_tag: hmac::Tag,
    until: Deadline,
}

struct Receipt {
    key: String,
    method: Method,
    path: String,
    body_hash: String,
    status: u16,
    payload: Value,
}

#[derive(Default)]
struct Window(VecDeque<Instant>);

impl Window {
    fn admit(&mut self, max: usize, now: Instant) -> Result<(), u16> {
        while self
            .0
            .front()
            .is_some_and(|t| now.duration_since(*t) >= MINUTE)
        {
            self.0.pop_front();
        }
        if self.0.len() >= max {
            let elapsed = now.duration_since(self.0[0]).as_secs();
            return Err((MINUTE.as_secs() - elapsed) as u16);
        }
        self.0.push_back(now);
        Ok(())
    }
}

pub struct Protocol {
    trust: Option<Trust>,
    watch: Option<Watch>,
    profile: Option<CodexProfile>,
    actions: Option<Actions>,
    project_id: String,
    pc_id: String,
    secret: String,
    secret_until: Deadline,
    local_key: hmac::Key,
    pairing: Option<Pairing>,
    access: Option<Access>,
    revoked: bool,
    // Acotados por las ventanas de lectura/escritura y la duración de la clave.
    nonces: HashSet<String>,
    receipts: Vec<Receipt>,
    attempts: Window,
    reads: Window,
    writes: Window,
}

fn random_id() -> String {
    let bytes = rand::generate::<[u8; 32]>(&rand::SystemRandom::new()).expect("RNG");
    B64.encode(bytes.expose())
}

fn hash(bytes: impl AsRef<[u8]>) -> String {
    B64.encode(digest::digest(&digest::SHA256, bytes.as_ref()))
}

fn timestamp(at: OffsetDateTime) -> String {
    at.format(&Rfc3339).expect("fecha UTC RFC 3339")
}

pub(super) fn single<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    let value = values.next()?.to_str().ok()?;
    (values.next().is_none() && !value.is_empty()).then_some(value)
}

fn identifier<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    single(headers, name).filter(|s| s.len() <= 200 && s.bytes().all(|c| c.is_ascii_graphic()))
}

fn reply(headers: &HeaderMap, status: u16, mut payload: Value) -> Output {
    let id = identifier(headers, "x-request-id")
        .map(str::to_owned)
        .unwrap_or_else(random_id);
    payload["request_id"] = json!(id);
    Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .header("cache-control", "no-store")
        .header("x-request-id", id)
        .body(serde_json::to_vec(&payload).expect("JSON"))
        .expect("cabeceras válidas")
}

pub fn error(headers: &HeaderMap, status: u16) -> Output {
    let code = match status {
        401 => "unauthorized",
        403 => "forbidden",
        404 => "not_found",
        409 => "idempotency_conflict",
        410 => "request_expired",
        422 => "unsupported_capability",
        429 => "rate_limited",
        503 => "unavailable",
        _ => "invalid_request",
    };
    reply(headers, status, error_payload(status, code))
}

fn error_payload(status: u16, code: &str) -> Value {
    json!({"error":{"code":code, "message":code, "retryable":matches!(status, 408 | 429 | 503)}})
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Operation {
    Enroll,
    Reconnect,
    StartWatch,
    Watch,
    Create,
    Confirm,
    Revoke,
    Capabilities,
    Snapshot,
    Action(&'static str),
}

fn safe_key(key: &str) -> bool {
    (16..=128).contains(&key.len()) && url_token(key)
}

fn url_token(text: &str) -> bool {
    text.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

fn valid_page(query: &str) -> bool {
    let (mut cursor, mut limit) = (false, false);
    for part in query.split('&') {
        match part.split_once('=') {
            Some(("cursor", value)) if !cursor && value.len() <= 512 && url_token(value) => {
                cursor = true
            }
            Some(("limit", value))
                if !limit
                    && value.bytes().all(|b| b.is_ascii_digit())
                    && matches!(value.parse::<u8>(), Ok(1..=50)) =>
            {
                limit = true
            }
            _ => return false,
        }
    }
    true
}

fn route(req: &Input) -> Result<Operation, u16> {
    let path = req.uri().path();
    let segment = |id: &str| !id.is_empty() && !id.contains('/');
    match (req.method(), path) {
        (&Method::POST, "/v1/trust/enroll") => Ok(Operation::Enroll),
        (&Method::POST, "/v1/trust/challenge" | "/v1/trust/resume") => Ok(Operation::Reconnect),
        (&Method::POST, "/v1/watch") => Ok(Operation::StartWatch),
        (&Method::GET | &Method::DELETE, "/v1/watch") => Ok(Operation::Watch),
        (&Method::POST, CREATE) => Ok(Operation::Create),
        (&Method::POST, _)
            if path
                .strip_prefix("/v1/pairings/")
                .and_then(|s| s.strip_suffix("/confirm"))
                .is_some_and(segment) =>
        {
            Ok(Operation::Confirm)
        }
        (&Method::DELETE, _) if path.strip_prefix("/v1/devices/").is_some_and(segment) => {
            Ok(Operation::Revoke)
        }
        (&Method::GET, "/v1/capabilities") => Ok(Operation::Capabilities),
        (&Method::GET, "/v1/snapshot") => Ok(Operation::Snapshot),
        (&Method::GET, _)
            if path
                .strip_prefix("/v1/sessions/")
                .and_then(|s| s.strip_suffix("/history"))
                .is_some_and(segment) =>
        {
            Ok(Operation::Action(READ))
        }
        (&Method::GET, "/v1/approvals") => Ok(Operation::Action(RESOLVE)),
        (&Method::GET, _) if path.strip_prefix("/v1/receipts/").is_some_and(safe_key) => {
            Ok(Operation::Action(SUBMIT))
        }
        (&Method::POST, _)
            if path
                .strip_prefix("/v1/sessions/")
                .and_then(|s| s.strip_suffix("/instructions"))
                .is_some_and(segment) =>
        {
            Ok(Operation::Action(SUBMIT))
        }
        (&Method::POST, _)
            if path
                .strip_prefix("/v1/approvals/")
                .and_then(|s| s.strip_suffix("/resolve"))
                .is_some_and(segment) =>
        {
            Ok(Operation::Action(RESOLVE))
        }
        _ if path.starts_with("/v1/") => Err(422),
        _ => Err(404),
    }
}

pub fn activity(req: &Input, status: StatusCode) -> Option<Activity> {
    if !status.is_success() {
        return Some(Activity::Rejected);
    }
    match route(req).ok()? {
        Operation::Capabilities | Operation::Snapshot | Operation::Action(READ) => {
            Some(Activity::Read)
        }
        Operation::Action(SUBMIT) if req.method() == Method::GET => Some(Activity::Receipt),
        Operation::Action(SUBMIT) => Some(Activity::Instruction),
        Operation::Action(RESOLVE) if req.method() == Method::GET => Some(Activity::Approvals),
        Operation::Action(RESOLVE) => Some(Activity::Decision),
        _ => None,
    }
}

fn verify(key: &[u8], message: &str, signature: &str) -> Result<(), u16> {
    let der = B64.decode(signature).map_err(|_| 401u16)?;
    signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_ASN1, key)
        .verify(message.as_bytes(), &der)
        .map_err(|_| 401)
}

impl Protocol {
    #[cfg(test)]
    pub fn new() -> Self {
        Self::with_profile(None)
    }

    pub fn with_profile(profile: Option<CodexProfile>) -> Self {
        Self {
            trust: None,
            watch: None,
            profile,
            actions: None,
            project_id: random_id(),
            pc_id: random_id(),
            secret: random_id(),
            secret_until: Deadline::after(MINUTE),
            local_key: hmac::Key::generate(hmac::HMAC_SHA256, &rand::SystemRandom::new())
                .expect("RNG"),
            pairing: None,
            access: None,
            revoked: false,
            nonces: HashSet::new(),
            receipts: Vec::new(),
            attempts: Window::default(),
            reads: Window::default(),
            writes: Window::default(),
        }
    }

    pub fn project_id(&self) -> &str {
        &self.project_id
    }

    pub fn secret(&self) -> &str {
        &self.secret
    }

    pub fn server_fingerprint(&self) -> String {
        hash(&self.pc_id)
    }

    pub fn secret_expires_at(&self) -> String {
        timestamp(self.secret_until.utc)
    }

    pub fn secret_expired(&self) -> bool {
        self.secret_until.expired()
    }

    pub fn awaiting_pairing(&self) -> bool {
        self.pairing.is_none() && !self.revoked
    }

    pub fn revoked(&self) -> bool {
        self.revoked
    }

    pub fn linked(&self) -> bool {
        self.access.is_some() && !self.revoked
    }

    pub(crate) fn enable_trust(&mut self, store: crate::store::Store, origin: String) {
        self.trust = Some(Trust::new(store, origin));
    }

    pub(crate) fn allow_remember(&mut self, origin: &str, peer: &str) -> Result<(), u16> {
        let profile = self.profile.as_ref().filter(|p| p.submit).ok_or(403u16)?;
        let store = crate::store::Store::open(&profile.project, origin, peer)?;
        self.enable_trust(store, origin.to_owned());
        Ok(())
    }

    fn trust_deadline(&self) -> Option<Deadline> {
        self.trust.as_ref()?.until
    }

    pub(crate) fn remembered(&self) -> Option<agm_proto::remote::Event> {
        let seconds = self.trust_deadline()?.remaining();
        let device = hash(&self.pairing.as_ref()?.public_key);
        Some(agm_proto::remote::Event::Remembered {
            device,
            permissions: self.permissions(),
            seconds,
        })
    }

    pub(crate) fn access_seconds(&self) -> u32 {
        self.access.as_ref().map_or(0, |a| a.until.remaining())
    }

    pub(crate) fn forget(&mut self) -> Result<(), u16> {
        if let Some(trust) = &self.trust {
            if trust.record.is_some() {
                trust.store.clear()?;
            }
        }
        self.revoke();
        Ok(())
    }

    pub fn expired(&self) -> bool {
        if let Some(until) = self.trust_deadline() {
            return until.expired();
        }
        let deadline = if let Some(access) = &self.access {
            access.until
        } else if let Some(pairing) = &self.pairing {
            pairing.until
        } else {
            self.secret_until
        };
        deadline.expired()
    }

    pub fn provider_disconnected(&self) -> bool {
        self.actions.as_ref().is_some_and(Actions::disconnected)
    }

    pub fn pending(&self) -> Option<(String, String)> {
        let p = self.pairing.as_ref()?;
        (!self.revoked && !p.approved && !p.until.expired())
            .then(|| (p.id.clone(), hash(&p.public_key)))
    }

    pub fn permissions(&self) -> String {
        self.pairing
            .as_ref()
            .map_or_else(|| "read".to_string(), |p| p.permissions.join(","))
    }

    pub fn expire_actions(&mut self) {
        if let Some(until) = self.trust_deadline() {
            if until.expired() {
                self.revoke();
                return;
            }
            if self.access.as_ref().is_some_and(|a| a.until.expired()) {
                self.access = None;
                self.receipts.clear();
            }
            if let Some(actions) = &mut self.actions {
                actions.refresh();
            }
            self.prune_watch();
            return;
        }
        if self.actions.is_some() && self.access.as_ref().is_none_or(|a| a.until.expired()) {
            self.revoke();
        } else if let Some(actions) = self.actions.as_mut() {
            // Persistir el fin de turno aunque el teléfono haya dejado de consultar.
            actions.refresh();
        }
    }

    pub fn approve(&mut self, id: &str) -> bool {
        let Some(p) = &mut self.pairing else {
            return false;
        };
        if self.revoked || p.id != id || p.approved || p.until.expired() {
            return false;
        }
        p.approved = true;
        true
    }

    pub fn revoke(&mut self) {
        self.revoked = true;
        self.watch = None;
        self.actions = None;
        self.secret.clear();
        self.receipts.retain(|r| r.method == Method::DELETE);
    }

    fn limit(&mut self, req: &Input) -> Result<(), u16> {
        let now = Instant::now();
        if req.method() == Method::GET {
            return self.reads.admit(60, now);
        }
        self.writes.admit(10, now)?;
        if req.method() == Method::POST && req.uri().path() == CREATE {
            self.attempts.admit(5, now)?;
        }
        Ok(())
    }

    pub fn handle(&mut self, req: &Input) -> Decision {
        if let Err(seconds) = self.limit(req) {
            let mut res = error(req.headers(), 429);
            res.headers_mut().insert("retry-after", seconds.into());
            return Decision::Reply(res);
        }
        self.dispatch(req)
            .unwrap_or_else(|status| Decision::Reply(error(req.headers(), status)))
    }

    fn bearer<'a>(&self, headers: &'a HeaderMap) -> Result<&'a str, u16> {
        let token = single(headers, AUTH)
            .and_then(|s| s.strip_prefix("Bearer "))
            .ok_or(401u16)?;
        let access = self.access.as_ref().ok_or(401u16)?;
        hmac::verify(&self.local_key, token.as_bytes(), access.token_tag.as_ref())
            .map_err(|_| 401u16)?;
        if access.until.expired() {
            return Err(401);
        }
        Ok(token)
    }

    fn credential<'a>(&self, op: Operation, headers: &'a HeaderMap) -> Result<&'a str, u16> {
        // Solo una baja previa puede consultarse después de revocar.
        if self.revoked && (op != Operation::Revoke || self.receipts.is_empty()) {
            return Err(401);
        }
        match op {
            Operation::Reconnect
                if !headers.contains_key(SECRET)
                    && !headers.contains_key(AUTH)
                    && self.trust_deadline().is_some() =>
            {
                Ok("")
            }
            Operation::Watch if !headers.contains_key(SECRET) => self.watch_token(headers),
            Operation::Create if !headers.contains_key(AUTH) => {
                let secret = single(headers, SECRET).ok_or(401u16)?;
                let expected = hmac::sign(&self.local_key, self.secret.as_bytes());
                hmac::verify(&self.local_key, secret.as_bytes(), expected.as_ref())
                    .map_err(|_| 401u16)?;
                let until = self.pairing.as_ref().map_or(self.secret_until, |p| p.until);
                if until.expired() {
                    return Err(410);
                }
                Ok(secret)
            }
            Operation::Confirm if !headers.contains_key(SECRET) && !headers.contains_key(AUTH) => {
                let pairing = self.pairing.as_ref().ok_or(401u16)?;
                // Una confirmación ya efectuada se puede recuperar hasta que venza el token.
                let until = self.access.as_ref().map_or(pairing.until, |a| a.until);
                if until.expired() {
                    return Err(410);
                }
                Ok("")
            }
            Operation::Enroll
            | Operation::StartWatch
            | Operation::Revoke
            | Operation::Capabilities
            | Operation::Snapshot
            | Operation::Action(_)
                if !headers.contains_key(SECRET) =>
            {
                self.bearer(headers)
            }
            _ => Err(401),
        }
    }

    fn dispatch(&mut self, req: &Input) -> Result<Decision, u16> {
        let op = route(req)?;
        if self.trust_deadline().is_some() {
            if matches!(
                op,
                Operation::Create | Operation::Confirm | Operation::Enroll
            ) {
                return Err(403);
            }
            if self.expired() || !self.trust.as_ref().is_some_and(|t| t.store.valid()) {
                return Err(410);
            }
        } else if matches!(
            op,
            Operation::Watch | Operation::StartWatch | Operation::Reconnect
        ) {
            return Err(403);
        }
        if matches!(op, Operation::Action(_)) && self.profile.is_none() {
            return Err(422);
        }
        let headers = req.headers();
        let uri = req.uri();
        let valid_query = match (op, uri.query()) {
            (Operation::Action(READ), query) => query == Some("limit=1"),
            (_, None) => true,
            (_, Some(query)) => uri.path() == "/v1/approvals" && valid_page(query),
        };
        if uri.scheme().is_some() || uri.authority().is_some() || !valid_query {
            return Err(400);
        }
        // Firmar también el cursor y el límite con los bytes recibidos.
        let path = uri.path_and_query().ok_or(400u16)?.as_str();
        let request_id = identifier(headers, "x-request-id").ok_or(400u16)?;
        let key = if req.method() == Method::GET {
            if headers.contains_key(IDEM) {
                return Err(400);
            }
            ""
        } else {
            let key = identifier(headers, IDEM).ok_or(400u16)?;
            if matches!(
                op,
                Operation::Action(_)
                    | Operation::Watch
                    | Operation::StartWatch
                    | Operation::Reconnect
                    | Operation::Enroll
            ) && !safe_key(key)
            {
                return Err(400);
            }
            key
        };
        if req.method() == Method::POST
            && !single(headers, "content-type").is_some_and(|s| {
                s.split(';')
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .eq_ignore_ascii_case("application/json")
            })
        {
            return Err(400);
        }
        let credential = self.credential(op, headers)?;
        let nonce = single(headers, "x-agcia-nonce")
            .filter(|s| B64.decode(s).is_ok_and(|v| v.len() == 16))
            .ok_or(401u16)?;
        let signature = single(headers, "x-agcia-signature").ok_or(401u16)?;
        let body_hash = hash(req.body());
        let signed = format!(
            "AGCIA-1\n{}\n{path}\n{request_id}\n{key}\n{nonce}\n{body_hash}\n{}",
            req.method(),
            hash(credential)
        );
        // En el primer intercambio la única clave disponible está en el JSON.
        // Desde entonces toda escritura, incluidos los reintentos, usa la clave vinculada.
        let creation = if op == Operation::Watch {
            let watch = self.watch.as_ref().ok_or(401u16)?;
            verify(&watch.key, &signed, signature)?;
            None
        } else if self.pairing.is_none() {
            let body: Create = serde_json::from_slice(req.body()).map_err(|_| 400u16)?;
            let public_key = B64.decode(&body.device_public_key).map_err(|_| 400u16)?;
            verify(&public_key, &signed, signature)?;
            Some((body, public_key))
        } else {
            let pairing = self.pairing.as_ref().ok_or(401u16)?;
            verify(&pairing.public_key, &signed, signature)?;
            None
        };
        if !self.nonces.insert(nonce.to_owned()) {
            return Err(401);
        }
        if let Operation::Action(permission) = op {
            let pairing = self.pairing.as_ref().ok_or(401u16)?;
            if !pairing.permissions.iter().any(|p| p == permission) {
                return Err(403);
            }
        }

        // Las credenciales auxiliares nunca pueden recuperar un recibo interactivo.
        if matches!(
            op,
            Operation::Watch | Operation::StartWatch | Operation::Reconnect | Operation::Enroll
        ) {
            if req.method() != Method::POST && !req.body().is_empty() {
                return Err(400);
            }
            let payload = if matches!(op, Operation::Watch | Operation::StartWatch) {
                self.watch_request(req)?
            } else {
                self.trusted_request(req)?
            };
            return Ok(Decision::Reply(reply(headers, 200, payload)));
        }
        if let Some(receipt) = self.receipts.iter().find(|r| r.key == key) {
            if receipt.method != *req.method()
                || receipt.path != path
                || receipt.body_hash != body_hash
            {
                return Err(409);
            }
            return Ok(Decision::Reply(reply(
                headers,
                receipt.status,
                receipt.payload.clone(),
            )));
        }
        if self.revoked {
            return Err(401);
        }
        if req.method() != Method::POST && !req.body().is_empty() {
            return Err(400);
        }
        let (status, payload) = match op {
            Operation::Watch | Operation::StartWatch | Operation::Reconnect | Operation::Enroll => {
                unreachable!()
            }
            Operation::Create => {
                let (body, public_key) = creation.ok_or(401u16)?;
                (201, self.create(body, public_key)?)
            }
            Operation::Confirm => (200, self.confirm(req)?),
            Operation::Revoke => {
                let access = self.access.as_ref().ok_or(401u16)?;
                if path.strip_prefix("/v1/devices/") != Some(&access.device_id) {
                    return Err(403);
                }
                let ack = json!({"device_id":access.device_id,"revoked":true,"revoked_at":timestamp(OffsetDateTime::now_utc())});
                self.forget()?;
                (200, ack)
            }
            Operation::Snapshot => {
                let Some(actions) = self.actions.as_mut() else {
                    return Ok(Decision::Snapshot);
                };
                let snapshot = actions.snapshot()?;
                self.bearer(headers)?;
                return Ok(Decision::Reply(reply(headers, 200, snapshot)));
            }
            Operation::Capabilities => {
                let mut caps = capabilities();
                if self.trust.is_some()
                    && self
                        .pairing
                        .as_ref()
                        .is_some_and(|p| p.permissions.iter().any(|s| s == SUBMIT))
                {
                    caps["capabilities"]["trust.enroll"] =
                        json!({"supported":self.trust_deadline().is_none()});
                    caps["capabilities"]["trust.resume"] =
                        json!({"supported":self.trust_deadline().is_some()});
                    caps["capabilities"]["turn.watch"] =
                        json!({"supported":self.trust_deadline().is_some()});
                }
                if let Some(actions) = self.actions.as_mut() {
                    actions.capabilities(&mut caps);
                    self.bearer(headers)?;
                }
                return Ok(Decision::Reply(reply(headers, 200, caps)));
            }
            Operation::Action(_) => {
                self.bearer(headers)?;
                // El mutex impide una revocación concurrente. El reloj, en cambio,
                // puede vencer durante la lectura de eventos o la reserva en disco.
                let until = self.access.as_ref().ok_or(401u16)?.until;
                let cancel = self
                    .profile
                    .as_ref()
                    .and_then(|profile| profile.cancel.as_ref());
                let actions = self.actions.as_mut().ok_or(403u16)?;
                let (status, payload) = match actions.request(req, key, || {
                    !until.expired() && !cancel.is_some_and(Cancel::stopped)
                }) {
                    Ok(result) => result,
                    Err((status, code)) => (status, error_payload(status, code)),
                };
                self.prune_watch();
                self.bearer(headers)?;
                // Una escritura con resultado incierto no debe volver al proveedor.
                if req.method() == Method::GET || (status >= 400 && status != 503) {
                    return Ok(Decision::Reply(reply(headers, status, payload)));
                }
                (status, payload)
            }
        };
        self.receipts.push(Receipt {
            key: key.into(),
            method: req.method().clone(),
            path: path.into(),
            body_hash,
            status,
            payload: payload.clone(),
        });
        Ok(Decision::Reply(reply(headers, status, payload)))
    }

    fn create(&mut self, body: Create, public_key: Vec<u8>) -> Result<Value, u16> {
        if !(1..=100).contains(&body.device_label.chars().count()) {
            return Err(400);
        }
        let permissions = body.requested_permissions;
        if body.requested_project_ids != [self.project_id.as_str()]
            || !permissions.iter().any(|p| p == "read")
            || permissions.len() > 3
            || permissions.iter().enumerate().any(|(i, p)| {
                permissions[..i].contains(p)
                    || !match p.as_str() {
                        "read" => true,
                        SUBMIT => self.profile.as_ref().is_some_and(|profile| profile.submit),
                        RESOLVE => self.profile.as_ref().is_some_and(|profile| profile.decide),
                        _ => false,
                    }
            })
        {
            return Err(403);
        }
        if self.secret_until.expired() {
            return Err(410);
        }
        let p = Pairing {
            id: random_id(),
            permissions,
            public_key,
            challenge: random_id(),
            until: Deadline::after(MINUTE),
            approved: false,
        };
        let payload = json!({
            "pairing_id":p.id, "challenge":p.challenge,
            "server_fingerprint":self.server_fingerprint(), "expires_at":timestamp(p.until.utc)
        });
        self.pairing = Some(p);
        Ok(payload)
    }

    fn confirm(&mut self, req: &Input) -> Result<Value, u16> {
        let p = self.pairing.as_ref().ok_or(401u16)?;
        if self.access.is_some() || req.uri().path() != format!("{CREATE}/{}/confirm", p.id) {
            return Err(403);
        }
        let body: Confirm = serde_json::from_slice(req.body()).map_err(|_| 400u16)?;
        if body.device_public_key != B64.encode(&p.public_key)
            || body.permissions_acknowledged != p.permissions
        {
            return Err(403);
        }
        verify(&p.public_key, &p.challenge, &body.proof)?;
        if !p.approved {
            return Err(403);
        }
        if p.until.expired() {
            return Err(410);
        }
        if p.permissions.len() > 1 {
            let profile = self.profile.as_ref().ok_or(403u16)?;
            let actions = Actions::start(
                &profile.binary,
                &profile.project,
                &self.pc_id,
                &self.project_id,
                &p.public_key,
                &p.permissions,
                profile,
            )?;
            if p.until.expired() {
                return Err(410);
            }
            self.actions = Some(actions);
        }
        Ok(self.issue_access(Deadline::after(ACCESS)))
    }

    fn issue_access(&mut self, until: Deadline) -> Value {
        let p = self.pairing.as_ref().expect("vínculo verificado");
        let token = random_id();
        let access = Access {
            token_tag: hmac::sign(&self.local_key, token.as_bytes()),
            device_id: random_id(),
            until: self
                .trust_deadline()
                .map_or(until, |limit| until.capped(limit)),
        };
        let payload = json!({
            "device_id":access.device_id, "access_token":token, "expires_at":timestamp(access.until.utc),
            "granted_permissions":p.permissions, "granted_project_ids":[self.project_id]
        });
        self.access = Some(access);
        payload
    }

    /// Solo para la misma solicitud que devolvió Decision::Snapshot. Revalidar
    /// tras el await antes de entregar ninguna información del proyecto.
    pub fn finish(&self, req: &Input, sessions: Result<Vec<String>, ()>) -> Output {
        let headers = req.headers();
        if self.revoked || self.bearer(headers).is_err() {
            return error(headers, 401);
        }
        let Ok(sessions) = sessions else {
            return error(headers, 503);
        };
        let at = timestamp(OffsetDateTime::now_utc());
        let caps = json!({"snapshot.get":{"supported":true}});
        let opaque = |id: &str| B64.encode(hmac::sign(&self.local_key, id.as_bytes()));
        let sessions: Vec<_> = sessions.iter().map(|id| json!({
            "pc_id":self.pc_id, "project_id":self.project_id, "provider":"other",
            "session_id":opaque(&format!("session/{id}")), "turn_id":opaque(&format!("turn/{id}")),
            "generation":0, "status":"unknown", "updated_at":at, "capabilities":caps
        })).collect();
        let snapshot = json!({
            "snapshot_id":random_id(), "cursor":random_id(), "generated_at":at,
            "projects":[{"pc_id":self.pc_id, "project_id":self.project_id, "name":"Proyecto", "capabilities":caps}],
            "sessions":sessions
        });
        let response = reply(headers, 200, snapshot);
        if self.bearer(headers).is_err() {
            return error(headers, 401);
        }
        response
    }
}

fn capabilities() -> Value {
    json!({
        "api_versions":["v1"],"selected_api_version":"v1","desktop_build":env!("CARGO_PKG_VERSION"),
        "limits":{"page_size_max":50,"instruction_utf8_bytes_max":8192,"git_diff_utf8_bytes_max":131072},
        "capabilities":{
            "pairing.create":{"supported":true},
            "pairing.confirm":{"supported":true},
            "auth.revoke_device":{"supported":true},
            "capabilities.list":{"supported":true},
            "snapshot.get":{"supported":true}
        },
        "providers":[]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING};

    struct Client(EcdsaKeyPair);

    impl Client {
        fn new() -> Self {
            let rng = rand::SystemRandom::new();
            let alg = &ECDSA_P256_SHA256_ASN1_SIGNING;
            let pkcs8 = EcdsaKeyPair::generate_pkcs8(alg, &rng).unwrap();
            Self(EcdsaKeyPair::from_pkcs8(alg, pkcs8.as_ref(), &rng).unwrap())
        }

        fn sign(&self, text: &str) -> String {
            B64.encode(
                self.0
                    .sign(&rand::SystemRandom::new(), text.as_bytes())
                    .unwrap(),
            )
        }

        fn request(&self, path: &str, key: &str, body: &str, credential: &str) -> Input {
            let method = if key.is_empty() {
                "GET"
            } else if path.starts_with("/v1/devices/") {
                "DELETE"
            } else {
                "POST"
            };
            let id = random_id();
            let nonce = B64.encode(&random_id().as_bytes()[..16]);
            let signed = [
                "AGCIA-1",
                method,
                path,
                &id,
                key,
                &nonce,
                &hash(body),
                &hash(credential),
            ]
            .join("\n");
            let mut builder = Request::builder()
                .method(method)
                .uri(path)
                .header("X-Request-Id", id)
                .header("X-AGCIA-Nonce", nonce)
                .header("X-AGCIA-Signature", self.sign(&signed));
            if !key.is_empty() {
                builder = builder.header("Idempotency-Key", key);
            }
            if method == "POST" {
                builder = builder.header("Content-Type", "application/json; charset=utf-8");
                if path == CREATE {
                    builder = builder.header(SECRET, credential);
                } else if !credential.is_empty() {
                    builder = builder.header(AUTH, format!("Bearer {credential}"));
                }
            } else {
                builder = builder.header(AUTH, format!("Bearer {credential}"));
            }
            builder.body(body.as_bytes().to_vec()).unwrap()
        }

        fn body(&self, p: &Protocol) -> Value {
            json!({
                "device_label":"Móvil", "device_public_key":B64.encode(self.0.public_key()),
                "requested_permissions":["read"], "requested_project_ids":[p.project_id()]
            })
        }

        fn begin(&self, p: &mut Protocol) -> (String, String) {
            let req = self.request(CREATE, "alta", &self.body(p).to_string(), p.secret());
            let response = check(p, &req, 201);
            let (pairing, fingerprint) = p.pending().unwrap();
            assert_eq!(response["pairing_id"], pairing);
            assert_eq!(fingerprint, hash(self.0.public_key()));
            let confirmation = json!({
                "device_public_key":B64.encode(self.0.public_key()),
                "proof":self.sign(response["challenge"].as_str().unwrap()),
                "permissions_acknowledged":["read"]
            });
            (
                format!("{CREATE}/{pairing}/confirm"),
                confirmation.to_string(),
            )
        }

        fn grant(&self, p: &mut Protocol) -> (String, String, Value) {
            let (path, body) = self.begin(p);
            assert!(p.approve(&p.pending().unwrap().0));
            let result = check(p, &self.request(&path, "confirmar", &body, ""), 200);
            (path, body, result)
        }
    }

    fn check(p: &mut Protocol, req: &Input, expected: u16) -> Value {
        let Decision::Reply(response) = p.handle(req) else {
            panic!("lectura inesperada")
        };
        assert_eq!(response.status(), expected);
        assert_eq!(response.headers()["cache-control"], "no-store");
        assert_eq!(
            response.headers()["x-request-id"],
            req.headers()["x-request-id"]
        );
        let value: Value = serde_json::from_slice(response.body()).unwrap();
        assert_eq!(
            value["request_id"],
            req.headers()["x-request-id"].to_str().unwrap()
        );
        if expected >= 400 {
            assert!(value["error"]["code"].is_string());
            assert_eq!(value.as_object().unwrap().len(), 2);
        }
        value
    }

    #[test]
    fn invitation_and_create_share_the_instance_and_keep_the_secret_deadline() {
        let mut p = Protocol::new();
        let c = Client::new();
        assert!(p.awaiting_pairing() && !p.secret_expired());
        assert_eq!(p.server_fingerprint(), hash(p.pc_id.as_bytes()));
        let fingerprint = p.server_fingerprint();
        p.secret_until = Deadline::after(Duration::from_secs(30));
        let deadline = p.secret_until;
        assert_eq!(p.secret_expires_at(), timestamp(deadline.utc));
        let create = c.request(CREATE, "alta", &c.body(&p).to_string(), p.secret());
        let response = check(&mut p, &create, 201);
        assert_eq!(response["server_fingerprint"], fingerprint);
        assert_eq!(p.secret_until, deadline);
        assert!(!p.awaiting_pairing());
        assert_ne!(p.server_fingerprint(), Protocol::new().server_fingerprint());
    }

    #[test]
    fn exact_scope_and_local_approval_are_required() {
        let mut p = Protocol::new();
        let c = Client::new();
        let mut other = c.body(&p);
        other["requested_project_ids"] = json!([p.project_id(), "otro"]);
        let mut extra = c.body(&p);
        extra["requested_permissions"] = json!(["read", "instruction.submit"]);
        for body in [other, extra] {
            let req = c.request(CREATE, "alta", &body.to_string(), p.secret());
            check(&mut p, &req, 403);
        }
        let req = c.request(CREATE, "alta", &c.body(&p).to_string(), "otro");
        check(&mut p, &req, 401);
        assert!(p.pending().is_none());

        let (path, body) = c.begin(&mut p);
        assert!(!p.approve("otra"));
        check(&mut p, &c.request(&path, "confirmar", &body, ""), 403);
        assert!(p.approve(&p.pending().unwrap().0));
        let mut wrong: Value = serde_json::from_str(&body).unwrap();
        wrong["proof"] = json!(c.sign("otro desafío"));
        check(
            &mut p,
            &c.request(&path, "prueba", &wrong.to_string(), ""),
            401,
        );
        check(
            &mut p,
            &Client::new().request(&path, "otro", &body, ""),
            401,
        );
        let ok = check(&mut p, &c.request(&path, "confirmar", &body, ""), 200);
        assert_eq!(ok["granted_project_ids"], json!([p.project_id()]));
        assert_eq!(ok["granted_permissions"], json!(["read"]));
    }

    #[test]
    fn codex_opt_in_never_upgrades_a_read_grant_and_queries_are_signed() {
        let mut p = Protocol::with_profile(Some(CodexProfile {
            binary: "/does-not-exist".into(),
            project: "/tmp".into(),
            submit: true,
            decide: true,
            share_answer: true,
            cancel: None,
        }));
        let c = Client::new();
        let (_, _, grant) = c.grant(&mut p);
        assert_eq!(grant["granted_permissions"], json!(["read"]));
        assert!(p.actions.is_none());
        let token = grant["access_token"].as_str().unwrap();
        let get = |path: &str| c.request(path, "", "", token);
        let caps = check(&mut p, &get("/v1/capabilities"), 200);
        assert_eq!(caps["capabilities"].as_object().unwrap().len(), 5);
        let mut altered = get("/v1/approvals?cursor=&limit=50");
        *altered.uri_mut() = "/v1/approvals?cursor=&limit=49".parse().unwrap();
        check(&mut p, &altered, 401);
        for path in [
            "/v1/approvals",
            "/v1/approvals?cursor=&limit=50",
            "/v1/approvals?limit=1&cursor=abcdef",
            "/v1/receipts/1234567890123456",
            "/v1/sessions/x/history?limit=1",
        ] {
            check(&mut p, &get(path), 403);
        }
        for path in ["/v1/sessions/x/instructions", "/v1/approvals/x/resolve"] {
            let post = |key| c.request(path, key, "{}", token);
            check(&mut p, &post("short"), 400);
            check(&mut p, &post("123456789012345/"), 400);
            check(&mut p, &post("1234567890123456"), 403);
        }
        for suffix in [
            "",
            "?limit=01",
            "?limit=2",
            "?limit=1&before=",
            "?limit=1&limit=1",
        ] {
            check(
                &mut p,
                &get(&format!("/v1/sessions/x/history{suffix}")),
                400,
            );
        }
        let mut changed = get("/v1/sessions/x/history?limit=2");
        *changed.uri_mut() = "/v1/sessions/x/history?limit=1".parse().unwrap();
        check(&mut p, &changed, 401);
        for bad in [
            "",
            "limit=0",
            "limit=51",
            "limit=2&limit=1",
            "cursor=foo&cursor=",
            "extra=3",
            "cursor=../",
        ] {
            check(&mut p, &get(&format!("/v1/approvals?{bad}")), 400);
        }
    }

    #[test]
    fn consent_binds_unique_known_scopes_and_cannot_be_widened() {
        let mut p = Protocol::with_profile(Some(CodexProfile {
            binary: "/does-not-exist".into(),
            project: "/tmp".into(),
            submit: true,
            decide: true,
            share_answer: false,
            cancel: None,
        }));
        let c = Client::new();
        let mut body = c.body(&p);
        for scopes in [
            json!([]),
            json!([SUBMIT]),
            json!(["read", RESOLVE, RESOLVE]),
            json!(["read", "command.run"]),
        ] {
            body["requested_permissions"] = scopes;
            let req = c.request(CREATE, "alta", &body.to_string(), p.secret());
            check(&mut p, &req, 403);
        }
        body["requested_permissions"] = json!(["read", SUBMIT]);
        let req = c.request(CREATE, "alta", &body.to_string(), p.secret());
        let grant = check(&mut p, &req, 201);
        assert_eq!(p.permissions(), "read,instruction.submit");
        let id = p.pending().unwrap().0;
        assert!(p.approve(&id));
        let path = format!("{CREATE}/{id}/confirm");
        for scopes in [
            json!(["read"]),
            json!(["read", RESOLVE]),
            json!(["read", SUBMIT, RESOLVE]),
        ] {
            let confirm = json!({
                "permissions_acknowledged":scopes,
                "device_public_key":body["device_public_key"],
                "proof":c.sign(grant["challenge"].as_str().unwrap())
            });
            check(
                &mut p,
                &c.request(&path, "conf", &confirm.to_string(), ""),
                403,
            );
            assert!(p.access.is_none() && p.actions.is_none());
        }
    }

    #[test]
    fn desktop_pairing_cannot_exceed_either_codex_permission() {
        let c = Client::new();
        for (allowed, denied) in [(SUBMIT, RESOLVE), (RESOLVE, SUBMIT)] {
            let mut p = Protocol::with_profile(Some(CodexProfile {
                binary: "/does-not-exist".into(),
                project: "/tmp".into(),
                submit: allowed == SUBMIT,
                decide: allowed == RESOLVE,
                share_answer: false,
                cancel: None,
            }));
            let mut body = c.body(&p);
            for scopes in [json!(["read", denied]), json!(["read", allowed, denied])] {
                body["requested_permissions"] = scopes;
                let req = c.request(CREATE, "alta", &body.to_string(), p.secret());
                check(&mut p, &req, 403);
                assert!(p.pending().is_none());
            }
            body["requested_permissions"] = json!(["read", allowed]);
            let req = c.request(CREATE, "alta", &body.to_string(), p.secret());
            let created = check(&mut p, &req, 201);
            let (id, fingerprint) = p.pending().unwrap();
            assert_eq!(created["pairing_id"], id);
            assert_eq!(fingerprint, hash(c.0.public_key().as_ref()));
            assert_eq!(p.permissions(), format!("read,{allowed}"));
            assert!(!p.approve("otro-id"));
            assert!(p.approve(&id));
            assert!(!p.linked());
            assert!(p.actions.is_none());
        }
    }

    #[test]
    fn retries_keep_expiration_and_require_new_nonces_with_identical_bytes() {
        let mut p = Protocol::new();
        let c = Client::new();
        let create = c.body(&p).to_string();
        let secret = p.secret().to_owned();
        let (path, body) = c.begin(&mut p);
        let retry = c.request(CREATE, "alta", &create, &secret);
        let result = check(&mut p, &retry, 201);
        assert_eq!(result["challenge"], p.pairing.as_ref().unwrap().challenge);
        check(&mut p, &retry, 401);
        check(&mut p, &c.request(CREATE, "otra", &create, &secret), 401);
        check(
            &mut p,
            &c.request(CREATE, "alta", &(create + " "), &secret),
            409,
        );
        assert!(p.approve(&p.pending().unwrap().0));
        check(&mut p, &c.request(&path, "alta", &body, ""), 409);
        let issued = check(&mut p, &c.request(&path, "ok", &body, ""), 200);
        let until = p.access.as_ref().unwrap().until;
        p.pairing.as_mut().unwrap().until.monotonic = Instant::now();
        let again = check(&mut p, &c.request(&path, "ok", &body, ""), 200);
        assert_ne!(again["request_id"], issued["request_id"]);
        assert_eq!(again["access_token"], issued["access_token"]);
        assert_eq!(again["expires_at"], issued["expires_at"]);
        assert_eq!(p.access.as_ref().unwrap().until, until);
        check(&mut p, &c.request(&path, "segunda", &body, ""), 403);
    }

    #[test]
    fn access_expires_after_suspend_even_if_monotonic_time_stopped() {
        let mut p = Protocol::new();
        let c = Client::new();
        let (_, _, grant) = c.grant(&mut p);
        let access = p.access.as_mut().unwrap();
        assert_eq!(grant["expires_at"], timestamp(access.until.utc));
        access.until.utc = OffsetDateTime::now_utc();
        let read = c.request(
            "/v1/snapshot",
            "",
            "",
            grant["access_token"].as_str().unwrap(),
        );
        check(&mut p, &read, 401);
    }

    #[test]
    fn expirations_and_local_denial_fail_closed() {
        let mut p = Protocol::new();
        let c = Client::new();
        p.secret_until.monotonic = Instant::now();
        assert!(p.expired());
        let expired = c.request(CREATE, "alta", &c.body(&p).to_string(), p.secret());
        check(&mut p, &expired, 410);
        for status in [401, 410] {
            let mut p = Protocol::new();
            let (path, body) = c.begin(&mut p);
            let id = p.pending().unwrap().0;
            if status == 401 {
                p.revoke();
            } else {
                p.pairing.as_mut().unwrap().until.monotonic = Instant::now();
                assert!(p.expired());
            }
            assert!(p.pending().is_none());
            assert!(!p.approve(&id));
            check(&mut p, &c.request(&path, "ok", &body, ""), status);
        }
        let mut p = Protocol::new();
        let (path, body, grant) = c.grant(&mut p);
        let read = c.request(
            "/v1/snapshot",
            "",
            "",
            grant["access_token"].as_str().unwrap(),
        );
        assert!(matches!(p.handle(&read), Decision::Snapshot));
        p.access.as_mut().unwrap().until.monotonic = Instant::now();
        assert!(p.expired());
        assert_eq!(p.finish(&read, Ok(vec![])).status(), 401);
        check(&mut p, &c.request(&path, "confirmar", &body, ""), 410);
    }

    #[test]
    fn read_is_signed_and_session_metadata_is_opaque() {
        let mut p = Protocol::new();
        let c = Client::new();
        let (_, _, grant) = c.grant(&mut p);
        let token = grant["access_token"].as_str().unwrap();
        let get = |path: &str| c.request(path, "", "", token);
        let read = get("/v1/snapshot");
        check(&mut Protocol::new(), &read, 401);
        check(
            &mut p,
            &Client::new().request("/v1/snapshot", "", "", token),
            401,
        );
        check(&mut p, &get("/v1/snapshot?x=y"), 400);
        check(&mut p, &get("/v1/stream"), 422);
        let caps = check(&mut p, &get("/v1/capabilities"), 200);
        assert_eq!(caps["capabilities"].as_object().unwrap().len(), 5);
        for name in [AUTH, "x-agcia-nonce", "x-agcia-signature"] {
            let mut bad = get("/v1/snapshot");
            let duplicate = bad.headers()[name].clone();
            bad.headers_mut().append(name, duplicate);
            check(&mut p, &bad, 401);
        }
        assert!(matches!(p.handle(&read), Decision::Snapshot));
        check(&mut p, &read, 401);
        let snapshot = |sessions| {
            let response = p.finish(&read, Ok(sessions));
            assert_eq!(response.status(), 200);
            assert!(!String::from_utf8_lossy(response.body()).contains("privado"));
            serde_json::from_slice::<Value>(response.body()).unwrap()
        };
        let first = snapshot(vec!["privado".into()]);
        let second = snapshot(vec!["otro".into(), "privado".into()]);
        assert_eq!(first["sessions"][0]["status"], "unknown");
        assert_eq!(
            first["sessions"][0]["session_id"],
            second["sessions"][1]["session_id"]
        );
        assert_ne!(
            second["sessions"][0]["session_id"],
            second["sessions"][1]["session_id"]
        );
        assert_eq!(snapshot(vec![])["sessions"], json!([]));
        assert_eq!(p.finish(&read, Err(())).status(), 503);
    }

    #[test]
    fn either_revocation_cancels_inflight_reads_and_cached_credentials() {
        for remote in [true, false] {
            let mut p = Protocol::new();
            let c = Client::new();
            let (path, body, grant) = c.grant(&mut p);
            let token = grant["access_token"].as_str().unwrap();
            let get = || c.request("/v1/snapshot", "", "", token);
            let read = get();
            assert!(matches!(p.handle(&read), Decision::Snapshot));
            if remote {
                let device = format!("/v1/devices/{}", grant["device_id"].as_str().unwrap());
                check(
                    &mut p,
                    &c.request("/v1/devices/otro", "baja", "", token),
                    403,
                );
                let ack = check(&mut p, &c.request(&device, "baja", "", token), 200);
                let retry = check(&mut p, &c.request(&device, "baja", "", token), 200);
                assert_eq!(retry["revoked_at"], ack["revoked_at"]);
                check(&mut p, &c.request(&device, "otra", "", token), 401);
            } else {
                p.revoke();
            }
            assert_eq!(p.finish(&read, Ok(vec!["privado".into()])).status(), 401);
            check(&mut p, &get(), 401);
            check(&mut p, &c.request(&path, "confirmar", &body, ""), 401);
        }
    }

    #[test]
    fn rolling_minute_limits_include_failures() {
        for (method, path, max) in [
            ("POST", CREATE, 5),
            ("GET", "/v1/snapshot", 60),
            ("DELETE", "/v1/devices/otro", 10),
        ] {
            let mut p = Protocol::new();
            let input = Request::builder()
                .method(method)
                .uri(path)
                .body(vec![])
                .unwrap();
            for attempt in 0..=max {
                let Decision::Reply(output) = p.handle(&input) else {
                    panic!()
                };
                if attempt == max {
                    assert_eq!(output.status(), 429);
                    assert!(output.headers().contains_key("retry-after"));
                    assert_eq!(output.headers()["cache-control"], "no-store");
                } else {
                    assert_eq!(output.status(), 400);
                }
            }
        }
        let start = Instant::now();
        let mut window = Window::default();
        assert_eq!(window.admit(1, start), Ok(()));
        assert_eq!(window.admit(1, start + Duration::from_secs(59)), Err(1));
        assert_eq!(window.admit(1, start + MINUTE), Ok(()));
    }
}
