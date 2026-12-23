//! Perfil 194. Una instancia privada de App Server, sin transporte de red.
//! Las operaciones se serializan con el consentimiento local (arquitectura §24).
use crate::actions::Decision;
use agm_git::proc::command;
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, ChildStdin, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, TryRecvError},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

pub(crate) const VERSION: &str = "0.180.0";
const TIMEOUT: Duration = Duration::from_secs(2);
const MAX_LINE: usize = 1024 * 1024;
const MAX_EVENTS: usize = 64;
const COMMAND: &str = "item/commandExecution/requestApproval";
const RESOLVED: &str = "serverRequest/resolved";

#[derive(Clone, Default)]
pub(crate) struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub(crate) fn stop(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub(crate) fn stopped(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

fn recv_before<T>(rx: &Receiver<T>, end: Instant, cancel: Option<&Cancel>) -> Result<T, ()> {
    let Some(cancel) = cancel else {
        return rx
            .recv_timeout(end.saturating_duration_since(Instant::now()))
            .map_err(|_| ());
    };
    while !cancel.stopped() {
        let remaining = end.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        match rx.recv_timeout(remaining.min(Duration::from_millis(20))) {
            Ok(value) if !cancel.stopped() => return Ok(value),
            Err(RecvTimeoutError::Timeout) => (),
            _ => break,
        }
    }
    Err(())
}

struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn check_version(binary: &str, cancel: Option<&Cancel>) -> Result<(), ()> {
    if cancel.is_some_and(Cancel::stopped) {
        return Err(());
    }
    let mut child = Process(
        command(binary)
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| ())?,
    );
    let end = Instant::now() + TIMEOUT;
    while child.0.try_wait().map_err(|_| ())?.is_none() {
        if Instant::now() >= end || cancel.is_some_and(Cancel::stopped) {
            return Err(());
        }
        thread::sleep(Duration::from_millis(10));
    }
    if !child.0.wait().map_err(|_| ())?.success() {
        return Err(());
    }
    let out = child.0.stdout.take().ok_or(())?;
    let (tx, rx) = mpsc::sync_channel(1);
    thread::Builder::new()
        .spawn(move || {
            let mut buf = String::new();
            if out.take(128).read_to_string(&mut buf).is_ok() {
                let _ = tx.send(buf);
            }
        })
        .map_err(|_| ())?;
    let version = recv_before(&rx, Instant::now() + TIMEOUT, cancel)?;
    if version.len() == 128 || version.trim_end() != format!("codex-cli {VERSION}") {
        return Err(());
    }
    Ok(())
}

fn read_frame(input: &mut impl BufRead) -> Result<Value, ()> {
    let mut line = Vec::new();
    input
        .take(MAX_LINE as u64)
        .read_until(b'\n', &mut line)
        .map_err(|_| ())?;
    if !line.ends_with(b"\n") {
        return Err(());
    }
    let v: Value = serde_json::from_slice(&line).map_err(|_| ())?;
    if !v.is_object() {
        return Err(());
    }
    Ok(v)
}

// Los deltas pueden contener el texto íntegro del turno. No retenerlos, ni
// acumular el historial de salida de una herramienta en la cola de control.
fn control(frame: Value) -> Result<Option<Value>, ()> {
    let Some(name) = frame.get("method") else {
        return frame.get("id").is_some().then_some(Some(frame)).ok_or(());
    };
    let method = name.as_str().ok_or(())?;
    let p = &frame["params"];
    if frame.get("id").is_some() {
        // Una petición de otro tipo exige intervención local.
        return if method == COMMAND && p.is_object() {
            Ok(Some(frame))
        } else {
            Err(())
        };
    }
    let params = match method {
        RESOLVED => json!({"threadId":p["threadId"],"requestId":p["requestId"]}),
        "turn/started" | "turn/completed" => json!({
            "threadId":p["threadId"],
            "turn":{"id":p["turn"]["id"],"status":p["turn"]["status"]}
        }),
        "item/completed" if p["item"]["type"] == "commandExecution" => json!({
            "threadId":p["threadId"],"turnId":p["turnId"],
            "item":{"id":p["item"]["id"],"type":"commandExecution"}
        }),
        COMMAND => return Err(()),
        _ => return Ok(None),
    };
    opaque(&params["threadId"])?;
    Ok(Some(json!({"method":method,"params":params})))
}

pub(crate) struct Codex {
    process: Option<Process>,
    input: Option<ChildStdin>,
    frames: Receiver<Value>,
    pending: Vec<Value>,
    thread: String,
    next_id: u64,
    cancel: Option<Cancel>,
}

impl Codex {
    pub(crate) fn start(binary: &str, project: &str, cancel: Option<Cancel>) -> Result<Self, ()> {
        if !Path::new(binary).is_absolute() || !Path::new(project).is_absolute() {
            return Err(());
        }
        check_version(binary, cancel.as_ref())?;
        let child = command(binary)
            .arg("app-server")
            .current_dir(project)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| ())?;
        let mut rpc = Self::connect(Process(child))?;
        rpc.cancel = cancel;
        let init = rpc.call(
            "initialize",
            json!({
                "clientInfo":{"name":"agcia_remote","version":env!("CARGO_PKG_VERSION")}
            }),
        )?;
        if !init["userAgent"].is_string() {
            return Err(());
        }
        rpc.send(json!({"method":"initialized"}))?;
        let result = rpc.call(
            "thread/start",
            json!({
                "cwd":project, "ephemeral":true, "sandbox":"read-only",
                "approvalPolicy":"on-request", "approvalsReviewer":"user"
            }),
        )?;
        rpc.thread = validate_thread(&result, project)?;
        Ok(rpc)
    }

    fn connect(mut process: Process) -> Result<Self, ()> {
        let input = process.0.stdin.take().ok_or(())?;
        let output = process.0.stdout.take().ok_or(())?;
        let (tx, frames) = mpsc::sync_channel(MAX_EVENTS);
        thread::Builder::new()
            .spawn(move || {
                let mut input = BufReader::new(output);
                while let Ok(frame) = read_frame(&mut input).and_then(control) {
                    if let Some(msg) = frame {
                        if tx.try_send(msg).is_err() {
                            break;
                        }
                    }
                }
            })
            .map_err(|_| ())?;
        Ok(Self {
            process: Some(process),
            input: Some(input),
            frames,
            pending: vec![],
            thread: String::new(),
            next_id: 0,
            cancel: None,
        })
    }

    pub(crate) fn thread(&self) -> &str {
        &self.thread
    }

    // Una escritura grande puede bloquear si el servidor deja de leer. El
    // llamador aborta el proceso al agotar el plazo, sin reusar su tubería.
    fn send(&mut self, msg: Value) -> Result<(), ()> {
        let mut input = self.input.take().ok_or(())?;
        let (tx, rx) = mpsc::sync_channel(1);
        let mut line = serde_json::to_vec(&msg).map_err(|_| ())?;
        line.push(b'\n');
        let cancel = self.cancel.clone();
        thread::Builder::new()
            .spawn(move || {
                if !cancel.as_ref().is_some_and(Cancel::stopped) && input.write_all(&line).is_ok() {
                    let _ = tx.send(input);
                }
            })
            .map_err(|_| ())?;
        self.input = Some(recv_before(
            &rx,
            Instant::now() + TIMEOUT,
            self.cancel.as_ref(),
        )?);
        Ok(())
    }

    fn receive(&mut self, deadline: Instant) -> Result<Value, ()> {
        recv_before(&self.frames, deadline, self.cancel.as_ref())
    }

    fn queue(&mut self, v: Value) -> Result<(), ()> {
        if self.pending.len() >= MAX_EVENTS || !v["method"].is_string() {
            return Err(());
        }
        self.pending.push(v);
        Ok(())
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, ()> {
        self.next_id += 1;
        self.send(json!({"id":self.next_id,"method":method,"params":params}))?;
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let mut frame = self.receive(deadline)?;
            if frame.get("method").is_some() {
                self.queue(frame)?;
            } else if frame["id"] == self.next_id
                && frame["result"].is_object()
                && frame.get("error").is_none()
            {
                return Ok(frame["result"].take());
            } else {
                return Err(());
            }
        }
    }

    fn poll(&mut self) -> Result<(), ()> {
        if self.cancel.as_ref().is_some_and(Cancel::stopped) {
            return Err(());
        }
        if self
            .process
            .as_mut()
            .ok_or(())?
            .0
            .try_wait()
            .map_err(|_| ())?
            .is_some()
        {
            return Err(());
        }
        loop {
            match self.frames.try_recv() {
                Ok(msg) => self.queue(msg)?,
                Err(TryRecvError::Empty) => return Ok(()),
                Err(TryRecvError::Disconnected) => return Err(()),
            }
        }
    }

    fn guarded<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T, ()>) -> Result<T, ()> {
        let outcome = self.poll().and_then(|_| f(self));
        if outcome.is_err() {
            self.process.take();
            self.input.take();
            self.pending.clear();
        }
        outcome
    }

    pub(crate) fn drain(&mut self) -> Result<Vec<Value>, ()> {
        self.guarded(|rpc| Ok(std::mem::take(&mut rpc.pending)))
    }

    pub(crate) fn submit(&mut self, text: &str) -> Result<String, ()> {
        self.guarded(|rpc| {
            if !rpc.pending.is_empty() || text.is_empty() || text.len() > 8192 {
                return Err(());
            }
            let response = rpc.call(
                "turn/start",
                json!({
                    "threadId":rpc.thread,"input":[{"type":"text","text":text}]
                }),
            )?;
            if response["turn"]["status"] != "inProgress" {
                return Err(());
            }
            opaque(&response["turn"]["id"])
        })
    }

    pub(crate) fn resolve(&mut self, id: &Value, decision: Decision) -> Result<(), ()> {
        self.guarded(|rpc| {
            // Actions ha cotejado la solicitud en el último drain. No emitir
            // una decisión si ha entrado un cambio de estado desde entonces.
            if !rpc.pending.is_empty() || !(id.is_i64() || id.is_string()) {
                return Err(());
            }
            let provider_decision = match decision {
                Decision::Accept => "accept",
                Decision::Decline => "decline",
                Decision::Cancel => "cancel",
            };
            rpc.send(json!({"id":id,"result":{"decision":provider_decision}}))?;
            let deadline = Instant::now() + TIMEOUT;
            loop {
                let msg = rpc.receive(deadline)?;
                let ack = msg["method"] == RESOLVED
                    && msg["params"]["threadId"] == rpc.thread
                    && msg["params"]["requestId"] == *id;
                if msg["method"] == "turn/completed"
                    || (msg["method"] == COMMAND && msg["id"] == *id)
                {
                    return Err(());
                }
                rpc.queue(msg)?;
                if ack {
                    return Ok(());
                }
            }
        })
    }
}

fn opaque(id: &Value) -> Result<String, ()> {
    let s = id.as_str().ok_or(())?;
    if s.is_empty() || s.len() > 200 || s.chars().any(char::is_control) {
        return Err(());
    }
    Ok(s.to_owned())
}

fn validate_thread(result: &Value, project: &str) -> Result<String, ()> {
    let thread = &result["thread"];
    let sandbox = &result["sandbox"];
    if thread["cliVersion"] != VERSION
        || thread["ephemeral"] != true
        || thread["cwd"] != project
        || result["cwd"] != project
        || result["approvalPolicy"] != "on-request"
        || result["approvalsReviewer"] != "user"
        || sandbox["type"] != "readOnly"
        || sandbox.get("networkAccess").is_some_and(|v| v != false)
    {
        return Err(());
    }
    opaque(&thread["id"])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_policy_and_identity_before_any_turn() {
        let valid = json!({
            "thread":{"id":"thread-1","cliVersion":VERSION,"ephemeral":true,"cwd":"/project"},
            "cwd":"/project", "sandbox":{"type":"readOnly","networkAccess":false},
            "approvalPolicy":"on-request","approvalsReviewer":"user"
        });
        assert_eq!(validate_thread(&valid, "/project").unwrap(), "thread-1");
        for (path, value) in [
            ("/thread/cliVersion", json!("0.179.0")),
            ("/thread/ephemeral", json!(false)),
            ("/thread/id", json!("")),
            ("/cwd", json!("/other")),
            ("/thread/cwd", json!("/other")),
            ("/sandbox/type", json!("dangerFullAccess")),
            ("/sandbox/networkAccess", json!(true)),
            ("/approvalPolicy", json!("never")),
            ("/approvalsReviewer", json!("auto_review")),
        ] {
            let mut other = valid.clone();
            *other.pointer_mut(path).unwrap() = value;
            assert!(validate_thread(&other, "/project").is_err());
        }
    }

    #[test]
    fn framing_controls_size_eof_and_payload_retention() {
        let mut oversized = vec![b' '; MAX_LINE];
        oversized.extend_from_slice(b"{}\n");
        assert!(read_frame(&mut oversized.as_slice()).is_err());
        assert!(read_frame(&mut &b"{}"[..]).is_err());
        assert!(read_frame(&mut &b"[]\n"[..]).is_err());
        let delta = json!({"method":"item/agentMessage/delta","params":{"delta":"private"}});
        assert!(control(delta).unwrap().is_none());
        let done = json!({"method":"turn/completed","params":{
            "threadId":"t","turn":{"id":"turn","status":"completed","items":["private"]}
        }});
        let event = control(done).unwrap().unwrap();
        assert_eq!(event["params"]["turn"]["id"], "turn");
        assert!(!event.to_string().contains("private"));
        assert!(control(json!({"id":1,"method":"item/fileChange/requestApproval"})).is_err());
    }

    #[cfg(unix)]
    fn provider(script: &str) -> Codex {
        let child = command("python3")
            .args(["-I", "-B", "-u", "-c", script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut rpc = Codex::connect(Process(child)).unwrap();
        rpc.thread = "thread-1".to_owned();
        rpc
    }

    #[cfg(unix)]
    #[test]
    fn interleaved_events_keep_original_id_and_text_is_one_argument() {
        let mut rpc = provider(
            r#"
import json, sys
msg = json.loads(input())
assert msg['params'] == {'threadId':'thread-1','input':[{'type':'text','text':'a\nb "c"'}]}
print(json.dumps({'id':7,'method':'item/commandExecution/requestApproval','params':{}}))
print(json.dumps({'id':msg['id'],'result':{'turn':{'id':'turn-1','status':'inProgress'}}}))
reply = json.loads(input())
assert reply == {'id':7,'result':{'decision':'decline'}}
print(json.dumps({'method':'serverRequest/resolved','params':{'requestId':7,'threadId':'thread-1'}}))
sys.stdin.read()
"#,
        );
        assert_eq!(rpc.submit("a\nb \"c\"").unwrap(), "turn-1");
        let question = rpc.drain().unwrap();
        assert_eq!(question[0]["id"], 7);
        rpc.resolve(&question[0]["id"], Decision::Decline).unwrap();
        assert_eq!(rpc.drain().unwrap()[0]["method"], RESOLVED);
    }

    #[cfg(unix)]
    #[test]
    fn cancel_is_sent_as_cancel_and_waits_for_matching_ack() {
        let mut rpc = provider(
            r#"
import json, sys
reply = json.loads(input())
assert reply == {'id':7,'result':{'decision':'cancel'}}
print(json.dumps({'method':'serverRequest/resolved','params':{'requestId':7,'threadId':'thread-1'}}))
sys.stdin.read()
"#,
        );
        rpc.resolve(&json!(7), Decision::Cancel).unwrap();
        assert_eq!(rpc.drain().unwrap()[0]["method"], RESOLVED);
    }

    #[cfg(unix)]
    #[test]
    fn desktop_stop_unblocks_a_pending_rpc_and_reaps_the_provider() {
        let mut rpc = provider("import sys; sys.stdin.read()");
        let cancel = Cancel::default();
        rpc.cancel = Some(cancel.clone());
        let stop = thread::spawn(move || {
            thread::sleep(Duration::from_millis(30));
            cancel.stop();
        });
        let started = Instant::now();
        assert!(rpc.submit("sin respuesta").is_err());
        assert!(started.elapsed() < Duration::from_secs(1));
        assert!(rpc.process.is_none());
        stop.join().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn change_after_validation_invalidates_decision() {
        let mut rpc = provider("import sys; sys.stdin.read()");
        rpc.queue(json!({
            "method":RESOLVED,"params":{"threadId":"thread-1","requestId":4}
        }))
        .unwrap();
        assert!(rpc.resolve(&json!(4), Decision::Accept).is_err());
        assert!(rpc.process.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn mismatch_or_eof_closes_the_channel() {
        let mut rpc = provider(
            r#"
import json
msg = json.loads(input())
print(json.dumps({'id':msg['id'] + 1,'result':{'turn':{'id':'other','status':'inProgress'}}}))
"#,
        );
        assert!(rpc.submit("test").is_err());
        assert!(rpc.drain().is_err());
        let mut rpc = provider(
            r#"
import json
msg = json.loads(input())
print(json.dumps({'method':'serverRequest/resolved','params':{'requestId':'7','threadId':'thread-1'}}))
"#,
        );
        assert!(rpc.resolve(&json!(7), Decision::Accept).is_err());
        assert!(rpc.drain().is_err());
    }
}
