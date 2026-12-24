use super::*;
use serde_json::json;
use std::process::Command;
const ORIGIN: &str = "https://pc.net-prueba.ts.net";

fn status() -> Value {
    json!({"BackendState":"Running","Self":{"DNSName":"pc.net-prueba.ts.net."},
        "Peer":{"peer":{"ID":"phone-1","OS":"android","Online":true,"HostName":"Mi móvil",
        "TailscaleIPs":["fd7a:115c:a1e0::1234","100.65.2.3"]}}})
}

fn serving() -> Value {
    json!({"Foreground":{"route":{"TCP":{"443":{
        "TCPForward":"127.0.0.1:3030","TerminateTLS":"pc.net-prueba.ts.net","ProxyProtocol":1
    }}}}})
}

#[test]
fn selects_only_online_android_with_private_ips_and_verified_origin() {
    let mut data = status();
    let mut offline = data["Peer"]["peer"].clone();
    offline["Online"] = json!(false);
    data["Peer"]["offline"] = offline;
    let network = parse_network(&data).unwrap();
    assert_eq!(network.origin, ORIGIN);
    assert_eq!(network.phones.len(), 1);
    assert_eq!(network.phones[0].name, "Mi móvil · 100.65.2.3");
    for (field, value) in [
        ("Online", json!(false)),
        ("Expired", json!(true)),
        ("OS", json!("linux")),
        ("ID", json!("")),
        ("ID", json!("peer\nwith-control")),
        ("HostName", json!("Mi\nPC")),
        ("TailscaleIPs", json!(["100.63.255.255"])),
        ("TailscaleIPs", json!(["100.128.0.1"])),
        ("TailscaleIPs", json!(["::1"])),
    ] {
        let mut bad = data.clone();
        bad["Peer"]["peer"][field] = value;
        assert!(parse_network(&bad).is_err());
    }
    for host in [
        "bad.net.ts.net.evil",
        "pc.net.ts.net:443",
        "evil@pc.net.ts.net",
        "pc.ts.net",
        "pc-.net.ts.net",
    ] {
        assert!(magic_dns(host).is_none());
    }
    assert!(Session::start(&network, 1, "Ubuntu", "/tmp", Limits::default()).is_err());
    assert!(Session::start(&network, 0, "Ubuntu", "C:/src", Limits::default()).is_err());
}

#[test]
fn rejects_invalid_consent_or_distribution_before_starting() {
    let network = parse_network(&status()).unwrap();
    let limits = Limits {
        share_answer: true,
        ..Limits::default()
    };
    assert!(Session::start(&network, 0, "Ubuntu", "/tmp", limits).is_err());
    let remember = Limits {
        remember: true,
        ..Limits::default()
    };
    assert!(Session::start(&network, 0, "Ubuntu", "/tmp", remember).is_err());
    for distro in ["", "--help", "Ubuntu\n"] {
        assert!(forget(distro).is_err());
    }
}

#[test]
fn forget_runs_only_the_local_helper_without_project_or_peer_arguments() {
    let cmd = transport::forget_command("Ubuntu 24.04");
    assert_eq!(
        cmd.get_args().collect::<Vec<_>>(),
        [
            "-d",
            "Ubuntu 24.04",
            "--exec",
            "/bin/sh",
            "-c",
            r#"exec "$HOME/.local/bin/agm-helper" --forget-remote"#
        ]
    );
}

#[test]
fn requires_exclusive_foreground_tls_proxy_to_current_port() {
    assert!(transport::our_route(&serving(), ORIGIN, 3030));
    assert!(!transport::our_route(&serving(), ORIGIN, 3031));
    assert!(!transport::our_route(
        &serving(),
        "https://otro.net-prueba.ts.net",
        3030
    ));
    for extra in ["AllowFunnel", "TCP", "Web"] {
        let mut other = serving();
        other[extra] = json!({});
        assert!(!transport::our_route(&other, ORIGIN, 3030));
    }
    let mut different = serving();
    different["Foreground"]["route"]["TCP"]["443"]["ProxyProtocol"] = json!(2);
    assert!(!transport::our_route(&different, ORIGIN, 3030));
    let cmd = System.serve(3030);
    assert_eq!(
        cmd.get_args().collect::<Vec<_>>(),
        [
            "serve",
            "--tls-terminated-tcp=443",
            "--proxy-protocol=1",
            "tcp://127.0.0.1:3030"
        ]
    );
    let launch = System.helper("Ubuntu");
    assert_eq!(
        launch.get_args().collect::<Vec<_>>(),
        [
            "-d",
            "Ubuntu",
            "--exec",
            "/bin/sh",
            "-c",
            r#"exec "$HOME/.local/bin/agm-helper" --remote"#
        ]
    );
}

struct Lab {
    initial: Value,
    started: AtomicBool,
    conflict: bool,
    cancel_during_prepare: bool,
}
impl Transport for Lab {
    fn status(&self) -> Result<Value, String> {
        Ok(self.initial.clone())
    }
    fn routes(&self) -> Result<Value, String> {
        if self.conflict {
            return Ok(json!({"Web":{}}));
        }
        Ok(if self.started.load(Ordering::Acquire) {
            serving()
        } else {
            json!({})
        })
    }
    fn helper(&self, _: &str) -> Command {
        let mut c = agm_git::proc::command("python3");
        c.args([
            "-I",
            "-u",
            "-c",
            r#"
import json,sys
start = json.loads(input())
assert start['project']=='/tmp/$(texto) con espacios'
print('{"event":"ready","port":3030}')
for line in sys.stdin:
    command = json.loads(line)['cmd']
    if command == 'resume':
        print('{"event":"remembered","device":"mobile","permissions":"read,instruction.submit","seconds":28800}')
    if command == 'revoke':
        print('{"event":"revoked"}')
        break
"#,
        ]);
        c
    }
    fn serve(&self, port: u16) -> Command {
        assert_eq!(port, 3030);
        self.started.store(true, Ordering::Release);
        let mut c = agm_git::proc::command("python3");
        c.args(["-I", "-c", "import time;time.sleep(10)"]);
        c
    }
    fn preflight(&self, _: &Start, _: u16, cancel: &AtomicBool) -> Result<(), String> {
        if self.cancel_during_prepare {
            cancel.store(true, Ordering::Release);
        }
        Ok(())
    }
}

fn exercise(lab: &Lab) -> (Result<(), String>, Receiver<Result<Event, String>>) {
    run_lab(lab, false, false)
}

fn run_lab(
    lab: &Lab,
    consent: bool,
    resume: bool,
) -> (Result<(), String>, Receiver<Result<Event, String>>) {
    let phone = parse_network(&status()).unwrap().phones.remove(0);
    let start = Start {
        project: "/tmp/$(texto) con espacios".into(),
        origin: ORIGIN.into(),
        ips: phone.ips.clone(),
        submit: true,
        decide: false,
        share_answer: false,
        remember_peer: consent.then(|| phone.id.clone()),
        workspace: None,
    };
    let (commands, inbox) = mpsc::sync_channel(2);
    let (out, events) = mpsc::sync_channel(4);
    let worker = Worker {
        inbox,
        out,
        cancel: Arc::new(AtomicBool::new(false)),
        revoking: AtomicBool::new(false),
        established: AtomicBool::new(false),
    };
    if resume {
        commands.send(Control::Resume).unwrap();
    }
    commands.send(Control::Revoke).unwrap();
    (worker.run(lab, "Ubuntu", &phone, &start), events)
}

#[cfg(unix)]
#[test]
fn only_explicit_consent_accepts_enrollment_events() {
    for consent in [false, true] {
        let lab = Lab {
            initial: status(),
            started: AtomicBool::new(false),
            conflict: false,
            cancel_during_prepare: false,
        };
        let (result, events) = run_lab(&lab, consent, true);
        assert!(matches!(events.try_recv(), Ok(Ok(Event::Ready { .. }))));
        if consent {
            result.unwrap();
            assert!(matches!(
                events.try_recv(),
                Ok(Ok(Event::Remembered { seconds: 28800, .. }))
            ));
            assert!(matches!(events.try_recv(), Ok(Ok(Event::Revoked))));
        } else {
            assert_eq!(result.unwrap_err(), LOST);
            assert!(events.try_recv().is_err());
        }
    }
}

#[test]
fn never_starts_serve_on_conflict_or_identity_change() {
    let mut lab = Lab {
        initial: status(),
        started: AtomicBool::new(false),
        conflict: true,
        cancel_during_prepare: false,
    };
    assert_eq!(exercise(&lab).0.unwrap_err(), OCCUPIED);
    lab.conflict = false;
    lab.initial["Peer"]["peer"]["ID"] = json!("reassigned");
    assert!(exercise(&lab).0.is_err());
    assert!(!lab.started.load(Ordering::Acquire));
}

#[cfg(unix)]
#[test]
fn fake_children_cover_cancel_and_revoke_without_network() {
    let mut lab = Lab {
        initial: status(),
        started: AtomicBool::new(false),
        conflict: false,
        cancel_during_prepare: true,
    };
    assert_eq!(exercise(&lab).0.unwrap_err(), CLOSED);
    assert!(!lab.started.load(Ordering::Acquire));
    lab.cancel_during_prepare = false;
    let (result, events) = exercise(&lab);
    result.unwrap();
    assert!(matches!(
        events.try_recv(),
        Ok(Ok(Event::Ready { port: 3030 }))
    ));
    assert!(matches!(events.try_recv(), Ok(Ok(Event::Revoked))));
}

#[test]
fn exclusive_until_cleanup_finishes() {
    let first = Lease::acquire().unwrap();
    assert!(Lease::acquire().is_err());
    drop(first);
    assert!(Lease::acquire().is_ok());
}

#[test]
fn workspace_discovery_includes_known_offline_android_without_changing_pilot() {
    let mut data = status();
    data["Peer"]["peer"]["Online"] = json!(false);
    assert!(parse_network(&data).is_err());
    assert_eq!(
        parse_workspace_network(&data, true).unwrap().phones.len(),
        1
    );
    data["Peer"]["peer"]["Expired"] = json!(true);
    assert!(parse_workspace_network(&data, true).is_err());
    let cmd = transport::forget_workspace_command("Ubuntu");
    assert_eq!(
        cmd.get_args().last().unwrap(),
        r#"exec "$HOME/.local/bin/agm-helper" --forget-workspace"#
    );
    assert!(forget_workspace("--help").is_err());
}

#[test]
fn workspace_permissions_may_shrink_but_never_expand() {
    let maximum = Permissions {
        files: true,
        screen: true,
        ..Permissions::default()
    };
    assert!(subset(Permissions::default(), maximum));
    assert!(subset(maximum, maximum));
    assert!(!subset(
        Permissions {
            input: true,
            ..maximum
        },
        maximum
    ));
    assert!(!subset(
        Permissions {
            open: true,
            ..maximum
        },
        maximum
    ));
}

#[cfg(unix)]
struct WorkspaceLab {
    checks: std::sync::atomic::AtomicUsize,
    launches: std::sync::atomic::AtomicUsize,
    forgotten: AtomicBool,
    disconnect: bool,
}
#[cfg(unix)]
impl Transport for WorkspaceLab {
    fn forget_workspace(&self, _: &str) -> Result<(), String> {
        self.forgotten.store(true, Ordering::Release);
        Ok(())
    }
    fn status(&self) -> Result<Value, String> {
        let mut value = status();
        // Tras el corte un teléfono reasignado jamás recibe otro helper.
        if self.disconnect && self.launches.load(Ordering::Acquire) > 0 {
            value["Peer"]["peer"]["ID"] = json!("another-device");
        }
        Ok(value)
    }
    fn routes(&self) -> Result<Value, String> {
        Ok(if self.checks.fetch_add(1, Ordering::AcqRel) % 3 == 2 {
            serving()
        } else {
            json!({})
        })
    }
    fn helper(&self, _: &str) -> Command {
        self.launches.fetch_add(1, Ordering::AcqRel);
        let mut cmd = agm_git::proc::command("python3");
        cmd.args(["-I", "-u", "-c", r#"
import json,sys
start=json.loads(input())
assert start['project']==''
assert not start['submit'] and not start['decide'] and not start.get('share_answer',False)
assert start['workspace']['peer']=='phone-1'
assert start['workspace']['permissions']['files']
print('{"event":"ready","port":3030}')
assert json.loads(input())['cmd']=='resume'
if sys.argv[1]=='cut': sys.exit(0)
print('{"event":"workspace_state","device":"phone","server":"pc","permissions":{"files":true,"open":false,"screen":false,"input":false},"connected":false}')
print('{"event":"workspace_request","id":"request","request":{"op":"projects.list"},"expires_ms":1000}')
reply=json.loads(input())
assert reply['cmd']=='workspace_reply' and reply['id']=='request'
assert json.loads(input())['cmd']=='revoke'
print('{"event":"revoked"}')
"#, if self.disconnect { "cut" } else { "live" }]);
        cmd
    }
    fn serve(&self, _: u16) -> Command {
        let mut cmd = agm_git::proc::command("python3");
        cmd.args(["-I", "-c", "import time;time.sleep(10)"]);
        cmd
    }
    fn preflight(&self, _: &Start, _: u16, _: &AtomicBool) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(unix)]
fn workspace_fixture() -> (
    Worker,
    SyncSender<Control>,
    Receiver<Result<Event, String>>,
    Phone,
    Start,
) {
    let phone = parse_network(&status()).unwrap().phones.remove(0);
    let start = Start {
        project: String::new(),
        origin: ORIGIN.into(),
        ips: phone.ips.clone(),
        submit: false,
        decide: false,
        share_answer: false,
        remember_peer: None,
        workspace: Some(WorkspaceConfig {
            peer: phone.id.clone(),
            permissions: Permissions {
                files: true,
                ..Permissions::default()
            },
        }),
    };
    let (commands, inbox) = mpsc::sync_channel(4);
    let (out, events) = mpsc::sync_channel(16);
    let worker = Worker {
        out,
        inbox,
        cancel: Arc::new(AtomicBool::new(false)),
        revoking: AtomicBool::new(false),
        established: AtomicBool::new(false),
    };
    (worker, commands, events, phone, start)
}

#[cfg(unix)]
#[test]
fn workspace_resumes_state_and_relays_requests_without_inviting_or_pilot_expiration() {
    let lab = WorkspaceLab {
        checks: 0.into(),
        launches: 0.into(),
        forgotten: AtomicBool::new(false),
        disconnect: false,
    };
    let (worker, commands, events, phone, start) = workspace_fixture();
    commands
        .send(Control::WorkspaceReply {
            id: "request".into(),
            response: json!({"ok":true}),
        })
        .unwrap();
    commands.send(Control::Revoke).unwrap();
    worker
        .workspace(&lab, "Ubuntu", &phone, &start, true)
        .unwrap();
    assert!(matches!(events.try_recv(), Ok(Ok(Event::Ready { .. }))));
    assert!(matches!(
        events.try_recv(),
        Ok(Ok(Event::WorkspaceState {
            connected: false,
            ..
        }))
    ));
    assert!(matches!(
        events.try_recv(),
        Ok(Ok(Event::WorkspaceRequest { .. }))
    ));
    assert!(matches!(events.try_recv(), Ok(Ok(Event::Revoked))));
    assert_eq!(lab.launches.load(Ordering::Acquire), 1);
}

#[cfg(unix)]
#[test]
fn workspace_loss_invalidates_channel_and_revalidates_identity_before_retry() {
    let lab = WorkspaceLab {
        checks: 0.into(),
        launches: 0.into(),
        forgotten: AtomicBool::new(false),
        disconnect: true,
    };
    let (worker, _commands, events, phone, start) = workspace_fixture();
    assert_eq!(
        worker
            .workspace(&lab, "Ubuntu", &phone, &start, true)
            .unwrap_err(),
        IDENTITY
    );
    assert!(matches!(events.try_recv(), Ok(Ok(Event::Ready { .. }))));
    assert!(matches!(events.try_recv(), Ok(Ok(Event::WorkspaceRetry))));
    assert_eq!(lab.launches.load(Ordering::Acquire), 1);
}

#[cfg(unix)]
#[test]
fn workspace_failed_activation_never_retries() {
    let lab = Lab {
        initial: status(),
        started: AtomicBool::new(false),
        conflict: true,
        cancel_during_prepare: false,
    };
    let (worker, _commands, _events, phone, start) = workspace_fixture();
    assert_eq!(
        worker
            .workspace(&lab, "Ubuntu", &phone, &start, true)
            .unwrap_err(),
        OCCUPIED
    );
    assert!(!worker.established.load(Ordering::Acquire));
    assert!(!lab.started.load(Ordering::Acquire));
}

#[cfg(unix)]
#[test]
fn workspace_never_reconnects_after_revoke_even_if_helper_dies_without_ack() {
    let lab = WorkspaceLab {
        checks: 0.into(),
        launches: 0.into(),
        forgotten: AtomicBool::new(false),
        disconnect: true,
    };
    let (worker, commands, _events, phone, start) = workspace_fixture();
    commands.send(Control::Revoke).unwrap();
    worker
        .workspace(&lab, "Ubuntu", &phone, &start, true)
        .unwrap();
    assert!(lab.forgotten.load(Ordering::Acquire));
    assert!(worker.revoking.load(Ordering::Acquire));
    assert_eq!(lab.launches.load(Ordering::Acquire), 1);
}
