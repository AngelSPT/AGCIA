//! Transporte /v2 aislado del piloto. No ejecuta operaciones: las correlaciona con Desktop.
use crate::{
    desktop::Proxy,
    invitation::Origin,
    workspace_store::{random_id, Store},
    MAX_CONNECTIONS, READ_TIMEOUT,
};
use agm_proto::remote::{Control, Event, Permissions, Start};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use http::{Request, Response};
use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    body::{Bytes, Incoming},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use ring::{
    digest::{digest, SHA256},
    signature::{UnparsedPublicKey, ECDSA_P256_SHA256_ASN1},
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    io,
    net::Ipv4Addr,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{
    net::TcpListener,
    sync::{mpsc, oneshot, Semaphore},
    task::JoinSet,
    time::timeout,
};
const LIMIT: usize = 512 * 1024;
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn bits(p: Permissions) -> String {
    [p.files, p.open, p.screen, p.input]
        .iter()
        .map(|b| if *b { '1' } else { '0' })
        .collect()
}
fn fingerprint(k: &str) -> String {
    B64.encode(digest(&SHA256, &B64.decode(k).unwrap_or_default()))
}
fn message(path: &str, fields: Value) -> Vec<u8> {
    format!("AGCIA-WORKSPACE-2\nPOST\n{path}\n{fields}").into_bytes()
}
fn verify(key: &str, path: &str, fields: Value, sig: &str) -> Result<(), u16> {
    let k = B64.decode(key).map_err(|_| 400u16)?;
    let s = B64.decode(sig).map_err(|_| 400u16)?;
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, k)
        .verify(&message(path, fields), &s)
        .map_err(|_| 403)
}
fn response(status: u16, value: Value) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .header("cache-control", "no-store")
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from(value.to_string())))
        .unwrap()
}
struct Pending {
    id: String,
    key: String,
    expires: Instant,
}
struct Auth {
    enabled: bool,
    store: Store,
    origin: String,
    permissions: Permissions,
    invite: Option<(String, Instant)>,
    pending: Option<Pending>,
    challenge: Option<(String, Instant)>,
    session: Option<String>,
    nonces: HashSet<String>,
    last: Instant,
    rate: (Instant, u32),
}
impl Auth {
    fn state(&self) -> Event {
        Event::WorkspaceState {
            device: self
                .store
                .record
                .as_ref()
                .map(|r| fingerprint(&r.key))
                .unwrap_or_default(),
            server: fingerprint(&self.store.public_key()),
            permissions: self
                .store
                .record
                .as_ref()
                .map(|r| r.permissions)
                .unwrap_or(self.permissions),
            connected: self.session.is_some(),
        }
    }
    fn invalidate(&mut self) {
        self.session = None;
        self.challenge = None;
        self.nonces.clear();
    }
    fn request(
        &mut self,
        path: &str,
        data: &[u8],
        events: &mpsc::Sender<Event>,
    ) -> Result<Value, u16> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Enroll {
            invitation: String,
            key: String,
            device: String,
            signature: String,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Connect {
            id: String,
            signature: String,
        }
        let server = self.store.public_key();
        match path {
            "/v2/enroll" => {
                if self.store.record.is_some() {
                    return Err(409);
                }
                let req: Enroll = serde_json::from_slice(data).map_err(|_| 400u16)?;
                let (inv, expiry) = self.invite.as_ref().ok_or(403u16)?;
                if inv != &req.invitation || *expiry <= Instant::now() {
                    return Err(403);
                }
                if req.device.is_empty()
                    || req.device.len() > 80
                    || req.device.chars().any(char::is_control)
                {
                    return Err(400);
                }
                verify(
                    &req.key,
                    path,
                    json!([
                        self.origin,
                        server,
                        req.invitation,
                        req.key,
                        req.device,
                        bits(self.permissions)
                    ]),
                    &req.signature,
                )?;
                self.invite = None;
                let id = random_id()?;
                events
                    .try_send(Event::Pending {
                        id: id.clone(),
                        device: fingerprint(&req.key),
                        permissions: bits(self.permissions),
                        seconds: 60,
                    })
                    .map_err(|_| 503u16)?;
                self.pending = Some(Pending {
                    id: id.clone(),
                    key: req.key,
                    expires: Instant::now() + Duration::from_secs(60),
                });
                Ok(json!({"id":id}))
            }
            "/v2/session" => {
                let req: Connect = serde_json::from_slice(data).map_err(|_| 400u16)?;
                let (id, expiry) = self.challenge.take().ok_or(403u16)?;
                if id != req.id || expiry <= Instant::now() {
                    return Err(403);
                }
                let record = self.store.record.as_ref().ok_or(403u16)?;
                verify(
                    &record.key,
                    path,
                    json!([
                        self.origin,
                        server,
                        record.key,
                        id,
                        bits(record.permissions)
                    ]),
                    &req.signature,
                )?;
                let session = random_id()?;
                let signature = self.store.sign(&message(
                    "/v2/consent",
                    json!([
                        self.origin,
                        server,
                        record.key,
                        id,
                        session,
                        bits(record.permissions)
                    ]),
                ))?;
                self.session = Some(session.clone());
                self.nonces.clear();
                self.last = Instant::now();
                events.try_send(self.state()).map_err(|_| 503u16)?;
                Ok(
                    json!({"session":session,"permissions":record.permissions,"signature":signature}),
                )
            }
            _ => Err(404),
        }
    }
    fn rpc(&mut self, data: &[u8]) -> Result<Value, u16> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Rpc {
            session: String,
            nonce: String,
            request: String,
            signature: String,
        }
        let req: Rpc = serde_json::from_slice(data).map_err(|_| 400u16)?;
        if self.last.elapsed() >= Duration::from_secs(15) {
            // La sesión anterior puede caducar entre GET challenge y POST session.
            // Se mantiene el desafío nuevo y la rutina del servidor notifica el corte.
            self.session = None;
            self.nonces.clear();
            return Err(403);
        }
        if self.session.as_ref() != Some(&req.session) {
            return Err(403);
        }
        if req.nonce.len() != 43
            || B64.decode(&req.nonce).map_or(true, |v| v.len() != 32)
            || self.nonces.contains(&req.nonce)
            || self.nonces.len() >= 4096
        {
            return Err(409);
        }
        let r = self.store.record.as_ref().ok_or(403u16)?;
        verify(
            &r.key,
            "/v2/rpc",
            json!([self.origin, req.session, req.nonce, req.request]),
            &req.signature,
        )?;
        self.nonces.insert(req.nonce);
        if self.rate.0.elapsed() >= Duration::from_secs(1) {
            self.rate = (Instant::now(), 0);
        }
        if self.rate.1 >= 30 {
            return Err(429);
        }
        self.rate.1 += 1;
        let bytes = B64.decode(req.request).map_err(|_| 400u16)?;
        let value: Value = serde_json::from_slice(&bytes).map_err(|_| 400u16)?;
        let allowed = match value["op"].as_str() {
            Some("projects.list" | "device.revoke") => true,
            Some("project.open") => r.permissions.open,
            Some("files.list" | "files.read") => r.permissions.files,
            Some("terminal.screen") => r.permissions.screen,
            Some("terminal.input") => r.permissions.input && r.permissions.screen,
            _ => return Err(400),
        };
        if !allowed {
            return Err(403);
        }
        self.last = Instant::now();
        Ok(value)
    }
}
struct Inflight {
    tx: oneshot::Sender<Value>,
    effect: Option<(Value, u64)>,
}

struct Server {
    auth: Mutex<Auth>,
    origin: Origin,
    proxy: Proxy,
    events: mpsc::Sender<Event>,
    replies: Mutex<HashMap<String, Inflight>>,
}
impl Auth {
    fn challenge(&mut self) -> Result<Value, u16> {
        let record = self.store.record.clone().ok_or(403u16)?;
        let id = random_id()?;
        self.challenge = Some((id.clone(), Instant::now() + Duration::from_secs(30)));
        let key = self.store.public_key();
        let signature = self.store.sign(&message(
            "/v2/challenge",
            json!([self.origin, key, record.key, id, bits(record.permissions)]),
        ))?;
        Ok(
            json!({"id":id,"server_key":key,"permissions":record.permissions,"seconds":30,"signature":signature}),
        )
    }

    fn invitation(&mut self) -> Result<Event, u16> {
        if self.store.record.is_some() {
            return Err(409);
        }
        let id = random_id()?;
        let key = self.store.public_key();
        let payload = json!({
            "v":2,"origin":self.origin,"path":"/v2","server_key":key,
            "server":fingerprint(&key),"invitation":id,
            "expires_ms":now()+60000,"permissions":self.permissions
        });
        let qr = qrcode::QrCode::new(payload.to_string()).map_err(|_| 503u16)?;
        let side = qr.width() + 8;
        let rows = (0..side)
            .map(|y| {
                (0..side)
                    .map(|x| {
                        let inside = x >= 4 && y >= 4 && x < side - 4 && y < side - 4;
                        if inside && qr[(x - 4, y - 4)] == qrcode::Color::Dark {
                            '1'
                        } else {
                            '0'
                        }
                    })
                    .collect()
            })
            .collect();
        self.pending = None;
        self.invite = Some((id, Instant::now() + Duration::from_secs(60)));
        Ok(Event::Invitation {
            project_id: "workspace".into(),
            server: fingerprint(&key),
            rows,
            seconds: 60,
        })
    }
}

impl Server {
    fn emit(&self, event: Event) -> Result<(), u16> {
        self.events.try_send(event).map_err(|_| 503)
    }

    async fn forward(&self, bytes: &[u8]) -> Result<Value, u16> {
        let (id, rx) = {
            let mut auth = self.auth.lock().unwrap();
            let active = auth.session.is_some();
            let result = auth.rpc(bytes);
            if active && auth.session.is_none() {
                self.replies.lock().unwrap().clear();
                self.emit(auth.state())?;
            }
            let request = result?;
            if request["op"] == "device.revoke" {
                auth.store.clear()?;
                auth.invalidate();
                self.replies.lock().unwrap().clear();
                self.emit(auth.state())?;
                return Ok(json!({"ok":true,"state":"revoked"}));
            }
            let id = random_id()?;
            let (tx, rx) = oneshot::channel();
            // Antes de entregar una acción con efectos, confirmar que la GUI ya
            // está atendiendo esta sesión y que la solicitud HTTP sigue pendiente.
            let expires_ms = now() + 3000;
            let (effect, event) = if matches!(
                request["op"].as_str(),
                Some("terminal.input" | "project.open")
            ) {
                (
                    Some((request, expires_ms)),
                    Event::WorkspaceCheck { id: id.clone() },
                )
            } else {
                (
                    None,
                    Event::WorkspaceRequest {
                        id: id.clone(),
                        request,
                        expires_ms,
                    },
                )
            };
            self.replies
                .lock()
                .unwrap()
                .insert(id.clone(), Inflight { tx, effect });
            if let Err(status) = self.emit(event) {
                self.replies.lock().unwrap().remove(&id);
                return Err(status);
            }
            (id, rx)
        };
        // Si Hyper cancela el futuro al desconectar el socket no queda un emisor huérfano.
        struct Waiting<'a>(&'a Server, String);
        impl Drop for Waiting<'_> {
            fn drop(&mut self) {
                if self.0.replies.lock().unwrap().remove(&self.1).is_some() {
                    let _ = self
                        .0
                        .emit(Event::WorkspaceCancelled { id: self.1.clone() });
                }
            }
        }
        let _guard = Waiting(self, id);
        let reply = timeout(Duration::from_secs(3), rx).await;
        reply.map_err(|_| 504u16)?.map_err(|_| 503)
    }

    async fn dispatch(&self, parts: http::request::Parts, body: Incoming) -> Result<Value, u16> {
        if !self.auth.lock().unwrap().enabled {
            return Err(503);
        }
        let path = parts.uri.path();
        if parts.method == http::Method::GET && path == "/v2/challenge" {
            return self.auth.lock().unwrap().challenge();
        }
        if parts.method != http::Method::POST {
            return Err(404);
        }
        let body = timeout(READ_TIMEOUT, Limited::new(body, LIMIT / 2).collect())
            .await
            .map_err(|_| 408u16)?
            .map_err(|_| 413u16)?;
        if body.trailers().is_some() {
            return Err(400);
        }
        let bytes = body.to_bytes();
        if path == "/v2/rpc" {
            return self.forward(&bytes).await;
        }
        let result = self
            .auth
            .lock()
            .unwrap()
            .request(path, &bytes, &self.events);
        if path == "/v2/session" && result.is_ok() {
            self.replies.lock().unwrap().clear();
        }
        result
    }

    async fn handle(&self, req: Request<Incoming>) -> Response<Full<Bytes>> {
        let (parts, body) = req.into_parts();
        if !self.origin.matches(&parts.headers) || parts.uri.query().is_some() {
            return response(403, json!({"error":"forbidden"}));
        }
        if parts.uri.path() == "/v1/capabilities" {
            return response(503, json!({"error":"unavailable"}));
        }
        if parts.headers.contains_key("origin") {
            return response(403, json!({"error":"forbidden"}));
        }
        let success = if parts.uri.path() == "/v2/enroll" {
            202
        } else {
            200
        };
        match self.dispatch(parts, body).await {
            Ok(value) => response(success, value),
            Err(status) => {
                let error = match status {
                    400 => "invalid_request",
                    403 => "forbidden",
                    404 => "not_found",
                    409 => "conflict",
                    413 => "too_large",
                    429 => "rate_limited",
                    504 => "timeout",
                    _ => "unavailable",
                };
                response(status, json!({"error":error}))
            }
        }
    }

    fn check_expiry(&self) -> Result<(), u16> {
        let mut auth = self.auth.lock().unwrap();
        if auth
            .invite
            .as_ref()
            .is_some_and(|(_, end)| *end <= Instant::now())
        {
            auth.invite = None;
        }
        if auth
            .pending
            .as_ref()
            .is_some_and(|pending| pending.expires <= Instant::now())
        {
            auth.pending = None;
        }
        if auth.session.is_some() && auth.last.elapsed() >= Duration::from_secs(15) {
            auth.session = None;
            auth.nonces.clear();
            self.replies.lock().unwrap().clear();
            self.emit(auth.state())?;
        }
        Ok(())
    }

    fn control(&self, command: Control) -> Result<Option<crate::desktop::End>, u16> {
        let mut auth = self.auth.lock().unwrap();
        match command {
            Control::Stop => unreachable!("handled by transport loop"),
            Control::Revoke => {
                auth.store.clear()?;
                auth.invalidate();
                self.replies.lock().unwrap().clear();
                return Ok(Some(crate::desktop::End::Revoked));
            }
            Control::Resume => {
                auth.enabled = true;
                self.emit(auth.state())?;
            }
            Control::Approve { id } => {
                let pending = auth.pending.take().ok_or(409u16)?;
                if pending.id != id || pending.expires <= Instant::now() {
                    return Err(403);
                }
                let permissions = auth.permissions;
                auth.store.enroll(pending.key, permissions)?;
                self.emit(Event::Approved)?;
                self.emit(auth.state())?;
            }
            Control::WorkspaceValidate { id } => {
                if auth.session.is_some() && auth.last.elapsed() < Duration::from_secs(15) {
                    let mut entries = self.replies.lock().unwrap();
                    if let Some(entry) = entries.get_mut(&id).filter(|e| !e.tx.is_closed()) {
                        if let Some((request, expires_ms)) = entry.effect.take() {
                            if now() + 1800 < expires_ms {
                                self.emit(Event::WorkspaceRequest {
                                    id,
                                    request,
                                    expires_ms,
                                })?;
                            } else if let Some(entry) = entries.remove(&id) {
                                let _ = entry.tx.send(json!({"ok":false,"error":"busy"}));
                            }
                        }
                    }
                }
            }
            Control::WorkspaceReply { id, response } => {
                if let Some(entry) = self.replies.lock().unwrap().remove(&id) {
                    let _ = entry.tx.send(response);
                }
            }
            Control::Invite => self.emit(auth.invitation()?)?,
        }
        Ok(None)
    }

    async fn connection(self: Arc<Self>, stream: tokio::net::TcpStream) {
        let Some(stream) = self.proxy.read(stream).await else {
            return;
        };
        let service = service_fn(|request| async {
            Ok::<_, std::convert::Infallible>(self.handle(request).await)
        });
        let _ = http1::Builder::new()
            .keep_alive(false)
            .timer(TokioTimer::new())
            .header_read_timeout(READ_TIMEOUT)
            .max_buf_size(16384)
            .serve_connection(TokioIo::new(stream), service)
            .await;
    }
}

fn configuration(start: &Start) -> Result<Origin, u16> {
    let config = start.workspace.as_ref().ok_or(400u16)?;
    let invalid = !start.project.is_empty()
        || start.submit
        || start.decide
        || start.share_answer
        || start.remember_peer.is_some()
        || config.peer.is_empty()
        || config.peer.len() > 256
        || config.peer.chars().any(char::is_control)
        || !matches!(start.ips.len(), 1 | 2)
        || !start.ips.iter().all(crate::desktop::tailscale_ip)
        || (start.ips.len() == 2 && start.ips[0].is_ipv4() == start.ips[1].is_ipv4())
        || (config.permissions.input && !config.permissions.screen);
    if invalid {
        return Err(400);
    }
    Origin::parse(start.origin.clone()).ok_or(400)
}

async fn run(
    start: Start,
    events: &mpsc::Sender<Event>,
    commands: &mut mpsc::Receiver<io::Result<Vec<u8>>>,
) -> Result<Option<crate::desktop::End>, u16> {
    let origin = configuration(&start)?;
    let config = start.workspace.unwrap();
    let store = Store::open(&start.origin, &config.peer)?;
    // El registro manda incluso si en el arranque se marcaron permisos de más.
    let permissions = store
        .record
        .as_ref()
        .map_or(config.permissions, |r| r.permissions);
    if !config.permissions.includes(permissions) {
        return Err(403);
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(|_| 503u16)?;
    let port = listener.local_addr().map_err(|_| 503u16)?.port();
    let server = Arc::new(Server {
        auth: Mutex::new(Auth {
            enabled: false,
            store,
            origin: start.origin,
            permissions,
            invite: None,
            pending: None,
            challenge: None,
            session: None,
            nonces: HashSet::new(),
            last: Instant::now(),
            rate: (Instant::now(), 0),
        }),
        origin,
        proxy: Proxy {
            ips: start.ips,
            port,
        },
        events: events.clone(),
        replies: Mutex::default(),
    });
    events
        .send(Event::Ready { port })
        .await
        .map_err(|_| 503u16)?;
    let permits = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let mut jobs = JoinSet::new();
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    let end = loop {
        tokio::select! {
            _ = events.closed() => break Err(503),
            _ = tick.tick() => server.check_expiry()?,
            line = commands.recv() => {
                let Some(line) = line else { break Ok(None) };
                let command: Control = serde_json::from_slice(&line.map_err(|_| 400u16)?)
                    .map_err(|_| 400u16)?;
                if matches!(command, Control::Stop) { break Ok(None) }
                if let Some(end) = server.control(command)? { break Ok(Some(end)) }
            }
            incoming = listener.accept() => {
                let (stream, _) = incoming.map_err(|_| 503u16)?;
                if let Ok(permit) = permits.clone().try_acquire_owned() {
                    let server = server.clone();
                    jobs.spawn(async move {
                        let _permit = permit;
                        server.connection(stream).await;
                    });
                }
            }
            _ = jobs.join_next(), if !jobs.is_empty() => (),
        }
    };
    server.replies.lock().unwrap().clear();
    jobs.shutdown().await;
    end
}

pub(super) async fn serve(
    start: Start,
    events: &mpsc::Sender<Event>,
    commands: &mut mpsc::Receiver<io::Result<Vec<u8>>>,
) -> io::Result<Option<crate::desktop::End>> {
    run(start, events, commands)
        .await
        .map_err(|_| io::Error::other("espacio de trabajo no disponible"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::{
        rand::SystemRandom,
        signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING},
    };
    struct Lab(std::path::PathBuf);
    impl Lab {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("workspace-{}", random_id().unwrap()));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Lab {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn key() -> EcdsaKeyPair {
        let rng = SystemRandom::new();
        let alg = &ECDSA_P256_SHA256_ASN1_SIGNING;
        let bytes = EcdsaKeyPair::generate_pkcs8(alg, &rng).unwrap();
        EcdsaKeyPair::from_pkcs8(alg, bytes.as_ref(), &rng).unwrap()
    }
    fn sign(key: &EcdsaKeyPair, path: &str, fields: Value) -> String {
        B64.encode(
            key.sign(&SystemRandom::new(), &message(path, fields))
                .unwrap(),
        )
    }
    fn auth(lab: &Lab) -> Auth {
        Auth {
            enabled: true,
            store: Store::at(&lab.0, "https://pc.red.ts.net", "peer").unwrap(),
            origin: "https://pc.red.ts.net".into(),
            permissions: Permissions {
                files: true,
                open: false,
                screen: true,
                input: false,
            },
            invite: None,
            pending: None,
            challenge: None,
            session: None,
            nonces: HashSet::new(),
            last: Instant::now(),
            rate: (Instant::now(), 0),
        }
    }
    fn rpc(a: &Auth, key: &EcdsaKeyPair, nonce: &str, op: &str) -> Vec<u8> {
        let session = a.session.clone().unwrap();
        let request = B64.encode(json!({"op":op}).to_string());
        let signature = sign(key, "/v2/rpc", json!([a.origin, session, nonce, request]));
        serde_json::to_vec(
            &json!({"session":session,"nonce":nonce,"request":request,"signature":signature}),
        )
        .unwrap()
    }
    #[test]
    fn pairing_requires_phone_signature_and_explicit_pc_consent() {
        let lab = Lab::new();
        let mut a = auth(&lab);
        let k = key();
        let phone = B64.encode(k.public_key());
        let server = a.store.public_key();
        let id = random_id().unwrap();
        a.invite = Some((id.clone(), Instant::now() + Duration::from_secs(60)));
        let (tx, _rx) = mpsc::channel(8);
        let payload = |signature| {
            serde_json::to_vec(
                &json!({"invitation":id,"key":phone,"device":"Teléfono","signature":signature}),
            )
            .unwrap()
        };
        assert!(a
            .request("/v2/enroll", &payload("invalid".into()), &tx)
            .is_err());
        let signature = sign(
            &k,
            "/v2/enroll",
            json!([a.origin, server, id, phone, "Teléfono", bits(a.permissions)]),
        );
        assert!(a.request("/v2/enroll", &payload(signature), &tx).is_ok());
        assert!(a.store.record.is_none());
        assert!(a.pending.is_some());
        assert!(a.invite.is_none());
        assert!(a
            .request("/v2/enroll", &payload("invalid".into()), &tx)
            .is_err());
    }
    #[test]
    fn reconnect_requires_fresh_proof_and_replay_never_crosses_sessions() {
        let lab = Lab::new();
        let mut a = auth(&lab);
        let k = key();
        let phone = B64.encode(k.public_key());
        a.store.enroll(phone.clone(), a.permissions).unwrap();
        let (tx, _rx) = mpsc::channel(8);
        let challenge = random_id().unwrap();
        a.challenge = Some((challenge.clone(), Instant::now() + Duration::from_secs(30)));
        let signature = sign(
            &k,
            "/v2/session",
            json!([
                a.origin,
                a.store.public_key(),
                phone,
                challenge,
                bits(a.permissions)
            ]),
        );
        let data = serde_json::to_vec(&json!({"id":challenge,"signature":signature})).unwrap();
        let connected = a.request("/v2/session", &data, &tx).unwrap();
        assert!(connected["session"].is_string());
        assert_eq!(a.request("/v2/session", &data, &tx), Err(403));
        let nonce = random_id().unwrap();
        let request = rpc(&a, &k, &nonce, "projects.list");
        assert!(a.rpc(&request).is_ok());
        assert_eq!(a.rpc(&request), Err(409));
        let denied = rpc(&a, &k, &random_id().unwrap(), "terminal.input");
        assert_eq!(a.rpc(&denied), Err(403));
        a.invalidate();
        a.session = Some(random_id().unwrap());
        assert_eq!(a.rpc(&request), Err(403));
        let request = rpc(&a, &k, &random_id().unwrap(), "files.read");
        a.last = Instant::now() - Duration::from_secs(16);
        assert_eq!(a.rpc(&request), Err(403));
        assert!(a.session.is_none());
    }
    #[test]
    fn persistent_single_phone_scope_and_signed_store_fail_closed() {
        let lab = Lab::new();
        let mut a = auth(&lab);
        let k = key();
        let phone = B64.encode(k.public_key());
        let identity = a.store.public_key();
        a.store.enroll(phone.clone(), a.permissions).unwrap();
        assert_eq!(a.store.enroll(phone, a.permissions), Err(409));
        assert!(Store::at(&lab.0, &a.origin, "peer").is_err());
        drop(a);
        assert!(Store::at(&lab.0, "https://pc.red.ts.net", "other-peer").is_err());
        let mut a = auth(&lab);
        assert_eq!(identity, a.store.public_key());
        assert!(a.store.record.is_some());
        a.store.clear().unwrap();
        drop(a);
        let a = auth(&lab);
        assert!(a.store.record.is_none());
        drop(a);
        let mut a = auth(&lab);
        a.store
            .enroll(B64.encode(k.public_key()), a.permissions)
            .unwrap();
        drop(a);
        let path = lab.0.join(".agcia-workspace/phone.json");
        let mut saved: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        saved["record"]["permissions"]["input"] = json!(true);
        std::fs::write(&path, saved.to_string()).unwrap();
        assert!(Store::at(&lab.0, "https://pc.red.ts.net", "peer").is_err());
    }
}
