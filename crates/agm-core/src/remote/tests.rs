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
    };
    let (commands, inbox) = mpsc::sync_channel(2);
    let (out, events) = mpsc::sync_channel(4);
    let worker = Worker {
        inbox,
        out,
        cancel: Arc::new(AtomicBool::new(false)),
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
