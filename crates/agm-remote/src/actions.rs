//! Perfil voluntario para un hilo efímero. El mutex del protocolo serializa
//! las decisiones y las transiciones del turno con la revocación.
mod approvals;
use crate::{
    codex::{Cancel, Codex, VERSION},
    journal::Journal,
    protocol::CodexProfile,
};
use approvals::Approvals;
pub(crate) use approvals::Decision;
use http::{Method, Request};
use ring::digest::{digest, SHA256};
use serde::Deserialize;
use serde_json::{json, Value};
use time::{format_description::well_known::Rfc3339, Duration, OffsetDateTime};

type Failure = (u16, &'static str);
type Reply = Result<(u16, Value), Failure>;
const INVALID: Failure = (400, "invalid_request");
const UNAVAILABLE: Failure = (503, "unavailable");
const FORBIDDEN: Failure = (403, "forbidden");
const STALE: Failure = (409, "stale_target");
const CONFLICT: Failure = (409, "idempotency_conflict");
const EXPIRED: Failure = (410, "request_expired");

fn hash(data: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(64);
    for b in digest(&SHA256, data).as_ref() {
        write!(&mut out, "{b:02x}").unwrap();
    }
    out
}

fn at(time: OffsetDateTime) -> String {
    time.format(&Rfc3339).expect("hora UTC")
}

fn fresh(date: &str) -> Result<(), Failure> {
    let when = OffsetDateTime::parse(date, &Rfc3339).map_err(|_| INVALID)?;
    if (OffsetDateTime::now_utc() - when).abs() > Duration::minutes(1) {
        return Err(EXPIRED);
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Instruction {
    idempotency_key: String,
    target: Value,
    confirmed_at: String,
    text: String,
}

impl Instruction {
    fn parse(body: &[u8], key: &str, session: &str) -> Result<Self, Failure> {
        let item: Self = serde_json::from_slice(body).map_err(|_| INVALID)?;
        if item.idempotency_key != key || item.text.trim().is_empty() || item.text.len() > 8192 {
            return Err(INVALID);
        }
        if item.target["session_id"] != session {
            return Err(STALE);
        }
        Ok(item)
    }
}

pub struct Actions {
    provider: Option<Codex>,
    project: String,
    journal: Journal,
    send: bool,
    decide: bool,
    share_answer: bool,
    answer: Option<Value>,
    target: Value,
    active_key: Option<String>,
    status: &'static str,
    approvals: Approvals,
    cancelled_turn: Option<String>,
}

impl Actions {
    pub fn start(
        binary: &str,
        project: &str,
        pc_id: &str,
        project_id: &str,
        public_key: &[u8],
        permissions: &[String],
        profile: &CodexProfile,
    ) -> Result<Self, u16> {
        if profile.cancel.as_ref().is_some_and(Cancel::stopped) {
            return Err(503);
        }
        let send = permissions.iter().any(|p| p == "instruction.submit");
        let share_answer = profile.share_answer && send && permissions.iter().any(|p| p == "read");
        let journal = Journal::open(project, public_key)?;
        let provider = Codex::start(binary, project, profile.cancel.clone(), share_answer)
            .map_err(|_| 503u16)?;
        let session = hash(format!("{pc_id}:{}", provider.thread()).as_bytes());
        Ok(Self {
            provider: Some(provider),
            project: project.to_owned(),
            journal,
            send,
            share_answer,
            answer: None,
            decide: permissions.iter().any(|p| p == "approval.resolve"),
            target: json!({"pc_id":pc_id,"project_id":project_id,"provider":"codex","session_id":session,"generation":0,"turn_id":"initial"}),
            active_key: None,
            status: "awaiting_input",
            approvals: Approvals::default(),
            cancelled_turn: None,
        })
    }

    fn flags(&self) -> Value {
        let live = self.provider.is_some();
        let mut flags = json!({"snapshot.get":{"supported":true}});
        if self.send {
            flags["instruction.submit"] = json!({"supported":live});
            flags["receipt.get"] = json!({"supported":true});
        }
        if self.decide {
            flags["approval.list"] = json!({"supported":live});
            flags["approval.resolve"] = json!({"supported":live && !self.approvals.review_on_pc()});
        }
        if self.share_answer && live {
            flags["history.page"] = json!({"supported": true});
        }
        flags
    }

    pub fn capabilities(&mut self, base: &mut Value) {
        self.refresh();
        let flags = self.flags();
        for (name, value) in flags.as_object().expect("capacidades") {
            base["capabilities"][name] = value.clone();
        }
        base["providers"] = json!([{"provider":"codex","provider_version":VERSION,"adapter_version":"1","capabilities":flags}]);
    }

    pub fn snapshot(&mut self) -> Result<Value, u16> {
        self.refresh();
        let flags = self.flags();
        let now = at(OffsetDateTime::now_utc());
        let id = hash(format!("{}:{now}", self.target["session_id"]).as_bytes());
        let mut session = self.target.clone();
        session["provider_version"] = json!(VERSION);
        session["capabilities"] = flags.clone();
        session["updated_at"] = json!(now);
        session["status"] = json!(if self.approvals.waiting() {
            "awaiting_permission"
        } else {
            self.status
        });
        if self.approvals.review_on_pc() {
            session["last_event_summary"] = json!("Revisa la solicitud en el PC.");
        }
        Ok(json!({"snapshot_id":id,"cursor":id,"generated_at":now,
            "projects":[{"pc_id":self.target["pc_id"],"project_id":self.target["project_id"],"name":"Proyecto","capabilities":flags}],
            "sessions":[session]}))
    }

    fn disconnect(&mut self) {
        self.provider = None;
        self.answer = None;
        self.approvals = Approvals::default();
        self.status = "disconnected";
    }

    pub(crate) fn disconnected(&self) -> bool {
        self.provider.is_none()
    }

    // El canal de avisos nunca necesita construir una instantánea completa.
    pub(crate) fn turn_status(&self, target: &Value) -> Option<&'static str> {
        if self.target != *target || self.disconnected() {
            return None;
        }
        Some(if self.approvals.waiting() {
            "awaiting_permission"
        } else {
            self.status
        })
    }

    pub(crate) fn refresh(&mut self) {
        let Some(provider) = &mut self.provider else {
            return;
        };
        let Ok(events) = provider.drain() else {
            return self.disconnect();
        };
        let thread = provider.thread().to_owned();
        for event in events {
            let p = &event["params"];
            if p["threadId"] != thread {
                // Una petición con el mismo ID en otro hilo hace ambiguo el canal RPC.
                if event.get("id").is_some() {
                    return self.disconnect();
                }
                continue;
            }
            match event["method"].as_str() {
                Some("item/completed") if p["item"]["type"] == "agentMessage" => {
                    // El adaptador ya descartó las fases intermedias. Conservar
                    // la generación de esta sesión al recibir el resultado.
                    if self.share_answer
                        && self.active_key.is_some()
                        && p["turnId"] == self.target["turn_id"]
                    {
                        self.answer = Some(json!({
                            "item_id":p["item"]["id"], "kind":"assistant_message",
                            "turn_id":p["turnId"], "generation":self.target["generation"],
                            "occurred_at":at(OffsetDateTime::now_utc()),
                            "text":p["item"]["text"], "truncated":p["item"]["truncated"]
                        }));
                    }
                }
                Some("turn/started")
                    if self.active_key.is_none() || p["turn"]["id"] != self.target["turn_id"] =>
                {
                    return self.disconnect()
                }
                Some("turn/completed") if p["turn"]["id"] == self.target["turn_id"] => {
                    let Some(key) = self.active_key.take() else {
                        continue;
                    };
                    self.approvals.clear();
                    let success = p["turn"]["status"] == "completed";
                    if !success {
                        self.answer = None;
                    }
                    let cancelled = self.cancelled_turn.as_deref()
                        == self.target["turn_id"].as_str()
                        && p["turn"]["status"] == "interrupted";
                    self.cancelled_turn = None;
                    self.status = if cancelled {
                        "awaiting_input"
                    } else if success {
                        "completed"
                    } else {
                        "error"
                    };
                    if success && self.update(&key, "completed").is_err() {
                        return self.disconnect();
                    }
                    if cancelled && self.update(&key, "rejected").is_err() {
                        return self.disconnect();
                    }
                }
                _ if self.active_key.is_some() => {
                    self.approvals.event(&event, &self.target, &self.project)
                }
                _ => {}
            }
        }
    }

    fn update(&self, key: &str, status: &str) -> Result<(), Failure> {
        let (_, mut receipt) = self
            .journal
            .load(key)
            .map_err(|_| UNAVAILABLE)?
            .ok_or(UNAVAILABLE)?;
        receipt["status"] = json!(status);
        receipt["updated_at"] = json!(at(OffsetDateTime::now_utc()));
        self.journal.update(key, &receipt).map_err(|_| UNAVAILABLE)
    }

    fn submit(&mut self, session: &str, body: &[u8], key: &str, live: impl Fn() -> bool) -> Reply {
        if !self.send {
            return Err(FORBIDDEN);
        }
        let instruction = Instruction::parse(body, key, session)?;
        let body_hash = hash(body);
        if let Some((previous, receipt)) = self.journal.load(key).map_err(|_| UNAVAILABLE)? {
            if previous != body_hash {
                return Err(CONFLICT);
            }
            return Ok((202, json!({"receipt":receipt})));
        }
        fresh(&instruction.confirmed_at)?;
        if self.active_key.is_some() || self.target != instruction.target {
            return Err(STALE);
        }
        let provider = self.provider.as_mut().ok_or(UNAVAILABLE)?;
        let now = OffsetDateTime::now_utc();
        let mut receipt = json!({"receipt_id":key,"idempotency_key":key,"target":self.target,"status":"uncertain",
            "created_at":at(now),"updated_at":at(now),"expires_at":at(now+Duration::days(1))});
        // La reserva impide otro turn/start tras perder la respuesta o reiniciar.
        self.journal
            .reserve(key, &body_hash, &receipt)
            .map_err(|code| if code == 409 { CONFLICT } else { UNAVAILABLE })?;
        if !live() {
            return Err((401, "unauthorized"));
        }
        self.answer = None;
        match provider.submit(&instruction.text) {
            Ok(turn) if !turn.is_empty() && turn.len() <= 200 && self.target["turn_id"] != turn => {
                self.target["turn_id"] = json!(turn);
                self.active_key = Some(key.to_owned());
                self.status = "working";
                if self.update(key, "delivered").is_ok() {
                    receipt["status"] = json!("received");
                } else {
                    self.disconnect();
                }
            }
            _ => self.disconnect(),
        }
        Ok((202, json!({"receipt":receipt})))
    }

    pub fn request(&mut self, req: &Request<Vec<u8>>, key: &str, live: impl Fn() -> bool) -> Reply {
        self.refresh();
        let path = req.uri().path();
        match (req.method(), path) {
            (&Method::GET, _) if path.starts_with("/v1/sessions/") => {
                let session = path
                    .strip_prefix("/v1/sessions/")
                    .and_then(|tail| tail.strip_suffix("/history"))
                    .ok_or(INVALID)?;
                if req.uri().query() != Some("limit=1") {
                    return Err(INVALID);
                }
                if !self.share_answer {
                    return Err(FORBIDDEN);
                }
                if self.target["session_id"] != session {
                    return Err(STALE);
                }
                self.provider.as_ref().ok_or(UNAVAILABLE)?;
                if !live() {
                    return Err((401, "unauthorized"));
                }
                Ok((
                    200,
                    answer_page(&self.target, self.status, self.answer.as_ref()),
                ))
            }
            (&Method::GET, "/v1/approvals") => {
                if !self.decide {
                    return Err(FORBIDDEN);
                }
                self.provider.as_ref().ok_or(UNAVAILABLE)?;
                self.approvals.page(req.uri().query())
            }
            (&Method::GET, _) if path.starts_with("/v1/receipts/") => {
                if !self.send {
                    return Err(FORBIDDEN);
                }
                let id = &path["/v1/receipts/".len()..];
                let (_, receipt) = self
                    .journal
                    .load(id)
                    .map_err(|_| UNAVAILABLE)?
                    .ok_or((404, "not_found"))?;
                Ok((200, json!({"receipt":receipt})))
            }
            (&Method::POST, _) => {
                if let Some(session) = path
                    .strip_prefix("/v1/sessions/")
                    .and_then(|p| p.strip_suffix("/instructions"))
                {
                    return self.submit(session, req.body(), key, live);
                }
                if !self.decide {
                    return Err(FORBIDDEN);
                }
                let id = path
                    .strip_prefix("/v1/approvals/")
                    .and_then(|p| p.strip_suffix("/resolve"))
                    .ok_or(INVALID)?;
                let provider = self.provider.as_mut().ok_or(UNAVAILABLE)?;
                if !live() {
                    return Err((401, "unauthorized"));
                }
                let (rpc, decision) = self.approvals.consume(id, &self.target, req.body(), key)?;
                if provider.resolve(&rpc, decision).is_err() {
                    self.disconnect();
                    return Err(UNAVAILABLE);
                }
                let (response_decision, status) = match decision {
                    Decision::Accept => ("approve_once", "approved"),
                    Decision::Decline | Decision::Cancel => ("deny", "denied"),
                };
                if decision == Decision::Cancel {
                    self.cancelled_turn = self.target["turn_id"].as_str().map(str::to_owned);
                }
                Ok((
                    200,
                    json!({"approval_id":id,"decision":response_decision,"status":status,"resolved_at":at(OffsetDateTime::now_utc())}),
                ))
            }
            _ => Err((422, "unsupported_capability")),
        }
    }
}

fn answer_page(target: &Value, status: &str, answer: Option<&Value>) -> Value {
    let item = answer.filter(|msg| {
        status == "completed"
            && msg["turn_id"] == target["turn_id"]
            && msg["generation"] == target["generation"]
    });
    json!({"target":target,"items":item.as_slice(),"page":{"limit":1,"next_cursor":null}})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_completed_answer_for_exact_generation_and_turn() {
        let target = json!({"turn_id":"two", "generation":2});
        let item = json!({"turn_id":"two", "generation":2, "text":"respuesta"});
        let page = answer_page(&target, "completed", Some(&item));
        assert_eq!(page["items"], json!([item]));
        assert_eq!(page["target"], target);
        assert_eq!(page["page"], json!({"limit":1,"next_cursor":null}));
        for status in ["working", "awaiting_input", "error", "disconnected"] {
            assert_eq!(
                answer_page(&target, status, Some(&item))["items"],
                json!([])
            );
        }
        for other in [
            json!({"turn_id":"one", "generation":2}),
            json!({"turn_id":"two", "generation":1}),
        ] {
            assert_eq!(
                answer_page(&other, "completed", Some(&item))["items"],
                json!([])
            );
        }
        assert_eq!(answer_page(&target, "completed", None)["items"], json!([]));
    }

    #[test]
    fn instruction_limit_in_bytes_and_scope() {
        let mut v = json!({"idempotency_key":"key","target":{"session_id":"s"},"text":"ñ".repeat(4096),"confirmed_at":"when"});
        let body = serde_json::to_vec(&v).unwrap();
        assert!(Instruction::parse(&body, "key", "s").is_ok());
        assert!(matches!(
            Instruction::parse(&body, "key", "other"),
            Err(STALE)
        ));
        assert!(matches!(
            Instruction::parse(&body, "other", "s"),
            Err(INVALID)
        ));
        v["text"] = json!("ñ".repeat(4097));
        assert!(Instruction::parse(&serde_json::to_vec(&v).unwrap(), "key", "s").is_err());
        assert_eq!(fresh("2000-01-01T00:00:00Z"), Err(EXPIRED));
    }
}
