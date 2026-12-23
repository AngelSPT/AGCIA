//! El móvil nunca elige qué ID JSON-RPC recibirá la respuesta.
use super::{at, fresh, hash, Failure, Reply, EXPIRED, INVALID, VERSION};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Instant;
use time::{Duration, OffsetDateTime};

const RESOLVED: Failure = (409, "already_resolved");
const CHANGED: Failure = (409, "approval_changed");
const CURSOR: Failure = (410, "cursor_expired");
const METHOD: &str = "item/commandExecution/requestApproval";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Resolution {
    idempotency_key: String,
    target: Value,
    provider: String,
    provider_version: String,
    thread_id: String,
    item_id: String,
    request_id: String,
    expected_content_hash: String,
    decision: String,
    confirmed_at: String,
}

struct Pending {
    rpc: Value,
    value: Value,
    expires: OffsetDateTime,
    deadline: Instant,
}

fn field(value: &Value, max: usize) -> Option<&str> {
    value.as_str().filter(|s| {
        !s.trim().is_empty()
            && s.chars().count() <= max
            && !s.chars().any(|c| {
                c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
            })
    })
}

impl Pending {
    fn from_event(event: &Value, target: &Value, project: &str) -> Option<Self> {
        let p = &event["params"];
        if p["turnId"] != target["turn_id"]
            || p["cwd"] != project
            || p.as_object()?.keys().any(|k| {
                !matches!(
                    k.as_str(),
                    "command"
                        | "cwd"
                        | "turnId"
                        | "threadId"
                        | "itemId"
                        | "startedAtMs"
                        | "reason"
                        | "kind"
                        | "commandActions"
                        | "approvalId"
                        | "proposedExecpolicyAmendment"
                ) && !p[k].is_null()
            })
            || p.get("kind").is_some_and(|v| v != "command")
        {
            return None;
        }
        let command = field(&p["command"], 8192)?;
        let cwd = field(&p["cwd"], 1000)?;
        let reason = if p["reason"].is_null() || p["reason"] == "" {
            ""
        } else {
            field(&p["reason"], 2000)?
        };
        let item = field(&p["itemId"], 200)?;
        let thread = field(&p["threadId"], 200)?;
        let rpc = event["id"].clone();
        let request = if let Some(n) = rpc.as_i64() {
            n.to_string()
        } else {
            field(&rpc, 200)?.to_owned()
        };
        let now = OffsetDateTime::now_utc();
        let start = OffsetDateTime::from_unix_timestamp_nanos(
            i128::from(p["startedAtMs"].as_i64()?) * 1_000_000,
        )
        .ok()?;
        if start.year() < 1970 || start > now + Duration::seconds(2) {
            return None;
        }
        let expires = start + Duration::minutes(1);
        let deadline = Instant::now() + (expires - now).max(Duration::ZERO).unsigned_abs();
        let id = hash(json!([thread, target, item, rpc]).to_string().as_bytes());
        let mut value = json!({
            "approval_id":id,"provider":"codex","provider_version":VERSION,"target":target,
            "thread_id":thread,"item_id":item,"request_id":request,
            "action":"Ejecutar comando","command":command,"directory_label":cwd,
            "scope":"Una ejecución en el directorio indicado","reason":reason,"risk":"unknown",
            "expires_at":at(expires),"status":"pending"
        });
        value["content_hash"] = json!(hash(json!([value, p]).to_string().as_bytes()));
        Some(Self {
            rpc,
            value,
            expires,
            deadline,
        })
    }

    fn expired(&self) -> bool {
        Instant::now() >= self.deadline || OffsetDateTime::now_utc() >= self.expires
    }
}
#[derive(Default)]
pub(super) struct Approvals {
    pending: Vec<Pending>,
    seen: Vec<Value>,
    review: bool,
}

impl Approvals {
    pub(super) fn clear(&mut self) {
        self.pending.clear();
        self.seen.clear();
        self.review = false;
    }
    pub(super) fn waiting(&self) -> bool {
        self.review || !self.pending.is_empty()
    }
    pub(super) fn review_on_pc(&self) -> bool {
        self.review || self.pending.iter().any(Pending::expired)
    }

    pub(super) fn event(&mut self, event: &Value, target: &Value, project: &str) {
        let p = &event["params"];
        match event["method"].as_str() {
            Some("serverRequest/resolved") => self.pending.retain(|a| a.rpc != p["requestId"]),
            Some("item/completed") if p["turnId"] == target["turn_id"] => self
                .pending
                .retain(|a| a.value["item_id"] != p["item"]["id"]),
            Some(METHOD) => {
                // Un cambio o un ID ambiguo impide decidir sobre el comando anterior.
                if !self.review
                    && self.seen.len() < 50
                    && !self.seen.contains(&event["id"])
                    && !self
                        .pending
                        .iter()
                        .any(|a| a.value["item_id"] == p["itemId"])
                {
                    if let Some(a) = Pending::from_event(event, target, project) {
                        self.seen.push(a.rpc.clone());
                        self.pending.push(a);
                        return;
                    }
                }
                self.review = true;
                self.pending.clear();
            }
            _ => {}
        }
    }

    pub(super) fn page(&self, query: Option<&str>) -> Reply {
        let mut cursor = "";
        let mut limit = 50;
        if let Some(query) = query {
            for arg in query.split('&') {
                match arg.split_once('=') {
                    Some(("limit", n)) => {
                        limit = n
                            .parse::<usize>()
                            .ok()
                            .filter(|n| (1..=50).contains(n))
                            .ok_or(INVALID)?
                    }
                    Some(("cursor", id)) => cursor = id,
                    _ => return Err(INVALID),
                }
            }
        }
        let mut items: Vec<_> = self
            .pending
            .iter()
            .filter(|a| !self.review && !a.expired())
            .map(|a| &a.value)
            .collect();
        if !cursor.is_empty() {
            let i = items
                .iter()
                .position(|v| v["approval_id"] == cursor)
                .ok_or(CURSOR)?;
            items.drain(..i);
        }
        let next = items.get(limit).map(|v| &v["approval_id"]);
        Ok((
            200,
            json!({"items":&items[..items.len().min(limit)],"page":{"next_cursor":next,"limit":limit}}),
        ))
    }

    pub(super) fn consume(
        &mut self,
        id: &str,
        target: &Value,
        body: &[u8],
        key: &str,
    ) -> Result<(Value, bool), Failure> {
        let r: Resolution = serde_json::from_slice(body).map_err(|_| INVALID)?;
        if key != r.idempotency_key {
            return Err(INVALID);
        }
        let accept = match r.decision.as_str() {
            "approve_once" => true,
            "deny" => false,
            _ => return Err(INVALID),
        };
        if self.review {
            return Err(CHANGED);
        }
        let i = self
            .pending
            .iter()
            .position(|a| a.value["approval_id"] == id)
            .ok_or(RESOLVED)?;
        let a = &self.pending[i];
        if a.expired() {
            return Err(EXPIRED);
        }
        if self.review_on_pc() {
            return Err((422, "unsupported_capability"));
        }
        let v = &a.value;
        if &r.target != target
            || v["target"] != r.target
            || v["provider"] != r.provider
            || v["provider_version"] != r.provider_version
            || v["thread_id"] != r.thread_id
            || v["item_id"] != r.item_id
            || v["request_id"] != r.request_id
            || v["content_hash"] != r.expected_content_hash
        {
            return Err(CHANGED);
        }
        fresh(&r.confirmed_at)?;
        Ok((self.pending.remove(i).rpc, accept))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn event() -> Value {
        json!({"method":METHOD,"id":4,"params":{"threadId":"thread","turnId":"turn","itemId":"item","cwd":"/project",
            "command":"cargo check","startedAtMs":OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000}})
    }
    fn setup() -> (Approvals, Value, Value, String) {
        let target = json!({"turn_id":"turn"});
        let mut approvals = Approvals::default();
        approvals.event(&event(), &target, "/project");
        let v = &approvals.pending[0].value;
        let id = v["approval_id"].as_str().unwrap().to_owned();
        let request = json!({"idempotency_key":"key","target":target,"provider":"codex","provider_version":VERSION,"thread_id":"thread",
            "item_id":"item","request_id":"4","expected_content_hash":v["content_hash"],"decision":"approve_once","confirmed_at":at(OffsetDateTime::now_utc())});
        (approvals, target, request, id)
    }
    #[test]
    fn bound_to_one_request_and_content() {
        let (mut a, t, mut r, id) = setup();
        for k in [
            "target",
            "provider",
            "provider_version",
            "thread_id",
            "item_id",
            "request_id",
            "expected_content_hash",
        ] {
            let mut changed = r.clone();
            changed[k] = json!("other");
            assert_eq!(
                a.consume(&id, &t, changed.to_string().as_bytes(), "key"),
                Err(CHANGED)
            );
        }
        r["decision"] = json!("acceptForSession");
        assert_eq!(
            a.consume(&id, &t, r.to_string().as_bytes(), "key"),
            Err(INVALID)
        );
        r["decision"] = json!("deny");
        let data = serde_json::to_vec(&r).unwrap();
        assert_eq!(a.consume(&id, &t, &data, "key"), Ok((json!(4), false)));
        assert_eq!(a.consume(&id, &t, &data, "key"), Err(RESOLVED));
        a.event(&event(), &t, "/project");
        assert_eq!(a.consume(&id, &t, &data, "key"), Err(CHANGED));
    }
    #[test]
    fn ambiguity_or_unsupported_scope_requires_pc() {
        for (k, v) in [
            ("networkApprovalContext", json!({})),
            ("additionalPermissions", json!({})),
            ("kind", json!("stdin")),
            ("command", Value::Null),
            ("cwd", json!("/elsewhere")),
            ("turnId", json!("different")),
        ] {
            let mut e = event();
            e["params"][k] = v;
            let mut a = Approvals::default();
            a.event(&e, &json!({"turn_id":"turn"}), "/project");
            assert!(a.review_on_pc());
            assert!(a.pending.is_empty());
        }
        let (mut a, t, r, id) = setup();
        let mut e = event();
        e["params"]["command"] = json!("different");
        a.event(&e, &t, "/project");
        assert_eq!(
            a.consume(&id, &t, r.to_string().as_bytes(), "key"),
            Err(CHANGED)
        );
    }
    #[test]
    fn expiry_or_resolution_invalidates_before_dispatch() {
        let (mut a, t, r, id) = setup();
        let body = serde_json::to_vec(&r).unwrap();
        a.pending[0].deadline = Instant::now();
        assert_eq!(a.consume(&id, &t, &body, "key"), Err(EXPIRED));
        assert_eq!(a.page(None).unwrap().1["items"], json!([]));
        a.event(
            &json!({"method":"serverRequest/resolved","params":{"requestId":4}}),
            &t,
            "/project",
        );
        assert_eq!(a.consume(&id, &t, &body, "key"), Err(RESOLVED));
    }
    #[test]
    fn expired_sibling_blocks_decisions_as_advertised() {
        let (mut a, target, r, id) = setup();
        let mut other = event();
        other["id"] = json!(5);
        other["params"]["itemId"] = json!("second");
        a.event(&other, &target, "/project");
        a.pending[1].deadline = Instant::now();
        assert!(a.review_on_pc());
        let data = serde_json::to_vec(&r).unwrap();
        assert_eq!(
            a.consume(&id, &target, &data, "key"),
            Err((422, "unsupported_capability"))
        );
        assert_eq!(a.pending.len(), 2);
    }

    #[test]
    fn paging_with_opaque_cursor() {
        let (mut a, t, _, _) = setup();
        let mut e = event();
        e["id"] = json!("id-2");
        e["params"]["itemId"] = json!("item-2");
        a.event(&e, &t, "/project");
        let first = a.page(Some("cursor=&limit=1")).unwrap().1;
        let cursor = first["page"]["next_cursor"].as_str().unwrap();
        assert_eq!(first["items"][0]["item_id"], "item");
        let second = a.page(Some(&format!("limit=1&cursor={cursor}"))).unwrap().1;
        assert_eq!(second["items"][0]["item_id"], "item-2");
        assert!(second["page"]["next_cursor"].is_null());
        assert_eq!(a.page(Some("cursor=bad")), Err(CURSOR));
    }
}
