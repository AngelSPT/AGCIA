//! Delegación de solo estado. El registro requiere la firma interactiva y
//! prueba de posesión de una segunda clave. No guarda el token en claro.
use super::*;

const MAX_WATCH: Duration = Duration::from_secs(7200);

pub(super) struct Watch {
    pub(super) key: Vec<u8>,
    token_tag: hmac::Tag,
    until: Deadline,
    target: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Register {
    target: Value,
    watch_public_key: String,
    proof: String,
}

impl Protocol {
    pub(crate) fn watch_seconds(&self) -> u32 {
        self.watch.as_ref().map_or(0, |w| w.until.remaining())
    }

    pub(super) fn prune_watch(&mut self) {
        if self.watch.as_ref().is_some_and(|watch| {
            watch.until.expired()
                || self
                    .actions
                    .as_ref()
                    .and_then(|a| a.turn_status(&watch.target))
                    .is_none()
        }) {
            self.watch = None;
        }
    }

    pub(super) fn watch_token<'a>(&self, headers: &'a HeaderMap) -> Result<&'a str, u16> {
        let watch = self.watch.as_ref().ok_or(401u16)?;
        let token = single(headers, AUTH)
            .and_then(|v| v.strip_prefix("Bearer "))
            .ok_or(401u16)?;
        if watch.until.expired() {
            return Err(410);
        }
        hmac::verify(&self.local_key, token.as_bytes(), watch.token_tag.as_ref())
            .map_err(|_| 401u16)?;
        Ok(token)
    }

    pub(super) fn watch_request(&mut self, req: &Input) -> Result<Value, u16> {
        let cap = self.trust_deadline().ok_or(403u16)?;
        if cap.expired() || self.revoked {
            return Err(410);
        }
        if req.method() == Method::DELETE {
            self.watch = None;
            return Ok(json!({"stopped":true}));
        }
        let actions = self.actions.as_mut().ok_or(403u16)?;
        actions.refresh();
        if req.method() == Method::GET {
            let watch = self.watch.as_ref().ok_or(410u16)?;
            let status = actions.turn_status(&watch.target).ok_or(410u16)?;
            if watch.until.expired() {
                return Err(410);
            }
            // El cliente asocia el token al destino comprobado al darlo de alta.
            // Ningún dato del proyecto, texto o identificador viaja en esta lectura.
            if !matches!(status, "working" | "awaiting_permission") {
                self.watch = None;
            }
            return Ok(json!({"status":status}));
        }
        let body: Register = serde_json::from_slice(req.body()).map_err(|_| 400u16)?;
        if !matches!(
            actions.turn_status(&body.target),
            Some("working" | "awaiting_permission")
        ) {
            return Err(409);
        }
        let key = B64.decode(&body.watch_public_key).map_err(|_| 400u16)?;
        if key.len() != 65 || key[0] != 4 || key == self.pairing.as_ref().ok_or(403u16)?.public_key
        {
            return Err(403);
        }
        let nonce = single(req.headers(), "x-agcia-nonce").ok_or(401u16)?;
        verify(&key, &format!("AGCIA-WATCH-1\n{nonce}"), &body.proof)?;
        self.bearer(req.headers())?;
        let until = Deadline::after(MAX_WATCH).capped(cap);
        if until.expired() {
            return Err(410);
        }
        let token = random_id();
        self.watch = Some(Watch {
            key,
            token_tag: hmac::sign(&self.local_key, token.as_bytes()),
            until,
            target: body.target,
        });
        Ok(json!({"watch_token":token,"expires_at":timestamp(until.utc)}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follow_is_capped_and_separate_from_interactive_access() {
        let mut p = Protocol::new();
        let cap = Deadline::after(Duration::from_secs(600));
        let until = Deadline::after(MAX_WATCH).capped(cap);
        assert_eq!(until, cap);
        let mut expired = Deadline::after(ACCESS);
        expired.monotonic = Instant::now();
        p.access = Some(Access {
            device_id: random_id(),
            token_tag: hmac::sign(&p.local_key, b"session"),
            until: expired,
        });
        p.watch = Some(Watch {
            key: vec![],
            token_tag: hmac::sign(&p.local_key, b"watch"),
            until,
            target: Value::Null,
        });
        let mut h = HeaderMap::new();
        h.insert(AUTH, "Bearer watch".parse().unwrap());
        assert!(p.bearer(&h).is_err());
        assert_eq!(p.watch_token(&h).unwrap(), "watch");
        h.insert(AUTH, "Bearer session".parse().unwrap());
        assert!(p.watch_token(&h).is_err());
        assert!(p.bearer(&h).is_err());
        h.insert(AUTH, "Bearer watch".parse().unwrap());
        p.watch.as_mut().unwrap().until.utc = OffsetDateTime::now_utc();
        assert_eq!(p.watch_token(&h), Err(410));
        p.revoke();
        assert!(p.watch.is_none());
    }
}
