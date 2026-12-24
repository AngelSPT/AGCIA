use super::*;
use crate::script;
use std::fs;
use tempfile::TempDir;

struct Fake(TempDir);
impl Fake {
    fn new() -> Self {
        let dir = tempfile::Builder::new()
            .prefix("ADB & $ fixture ")
            .tempdir()
            .unwrap();
        script(
            &dir.path().join("adb.exe"),
            r#"
printf '%s\n' "$*" >> calls
if test "$1" = devices; then
  printf 'List of devices attached\nPHONE:5555\t%s\nOTHER\tdevice\n' "$(cat state)"
  exit
fi
test "$1" = -s && test "$2" = PHONE:5555 || exit 73
shift 2
case "$*" in
  'shell pidof -s com.example.app') echo 413;;
  'shell am start -W -n com.example.app/.Main') printf 'Status: ok\n';;
  'install -r '* ) printf 'Success\n';;
  'logcat --pid=413') echo 'one'; echo 'two';;
  *) exit 74;;
esac
"#,
        );
        fs::write(dir.path().join("state"), "device").unwrap();
        Self(dir)
    }
    fn adb(&self, serial: &str) -> Result<Command, String> {
        selected(&self.0.path().join("adb.exe"), serial)
    }
    fn calls(&self) -> String {
        fs::read_to_string(self.0.path().join("calls")).unwrap_or_default()
    }
}

#[test]
fn selected_device_is_rechecked_and_never_redirected() {
    let f = Fake::new();
    for serial in ["", "-d", "PHONE;touch", "PHONE $(id)", "PHONE\nOTHER"] {
        assert!(f.adb(serial).is_err());
    }
    assert!(f.calls().is_empty());
    assert!(f.adb("MISSING").is_err());
    for state in ["offline", "unauthorized", "recovery"] {
        fs::write(f.0.path().join("state"), state).unwrap();
        assert!(f.adb("PHONE:5555").is_err());
    }
    assert!(!f.calls().contains("-s"));
    fs::write(f.0.path().join("state"), "device").unwrap();
    assert_eq!(
        ask(
            f.adb("PHONE:5555").unwrap(),
            &["shell", "pidof", "-s", "com.example.app"],
            Duration::from_secs(1)
        )
        .unwrap()
        .trim(),
        "413"
    );
    assert!(f
        .calls()
        .contains("-s PHONE:5555 shell pidof -s com.example.app"));
}

#[test]
fn safe_install_has_one_literal_path_and_requires_real_success() {
    let f = Fake::new();
    let mut cmd = f.adb("PHONE:5555").unwrap();
    cmd.args(["install", "-r"])
        .arg("/path with & $ and space/app.apk");
    installed(&run::run(cmd, Duration::from_secs(1)).unwrap()).unwrap();
    let calls = f.calls();
    assert!(calls.contains("install -r /path with & $ and space/app.apk"));
    assert!(!calls.contains(" -d"));
    for text in [
        "",
        "Failure [INSTALL_FAILED_VERSION_DOWNGRADE]",
        "Success\nFailure [bad]",
        "Error: nope\nSuccess",
    ] {
        assert!(installed(text).is_err());
    }
}

#[test]
fn untrusted_package_activity_and_pid_are_not_shell_arguments() {
    for text in [
        "com.good;id",
        "-p",
        "com.foo\nbar",
        "com.foo/Activity",
        "com..foo",
        "1com.app",
    ] {
        assert!(package(text).is_err(), "{text}");
    }
    package("com.example_app.debug").unwrap();
    assert_eq!(
        component(
            "priority=0\ncom.example.app/.Main$Nested\n",
            "com.example.app"
        )
        .unwrap(),
        "com.example.app/.Main$Nested"
    );
    for text in [
        "other.package/.Main",
        "com.example.app/.Main;id",
        "No activity found",
        "com.example.app/.A\ncom.example.app/.B",
    ] {
        assert!(component(text, "com.example.app").is_err());
    }
    for text in ["", "0", "12 34", "12;id", "4294967296"] {
        assert!(parse_pid(text).is_err());
    }
    assert_eq!(parse_pid("413\r\n").unwrap(), "413");
}

fn shell(text: &str) -> Command {
    let mut cmd = command("/bin/sh");
    cmd.args(["-c", text]);
    cmd
}

#[test]
fn capture_streams_large_badging_without_the_query_limit() {
    let mut lines = Vec::new();
    stream(
        shell(
            "printf \"package: name='com.example.app'\\n\"; yes 'resource label' | head -n 15000",
        ),
        &AtomicBool::new(false),
        Duration::from_secs(2),
        1024 * 1024,
        |l| lines.push(l),
    )
    .unwrap();
    assert_eq!(lines.len(), 15001);
    assert!(lines[0].contains("com.example.app"));
}

#[test]
fn capture_cancels_own_process_and_bounds_silent_or_flooding_tools() {
    let stopped = AtomicBool::new(false);
    let start = std::time::Instant::now();
    let result = stream(
        shell("printf 'ready\\n'; exec sleep 5"),
        &stopped,
        Duration::from_secs(2),
        1024,
        |_| stopped.store(true, Ordering::Relaxed),
    )
    .unwrap();
    assert!(result.contains("detenido"));
    assert!(start.elapsed() < Duration::from_secs(1));
    assert!(stream(
        shell("exec sleep 5"),
        &AtomicBool::new(false),
        Duration::from_millis(30),
        1024,
        |_| {}
    )
    .unwrap_err()
    .contains("agotado"));
    assert!(stream(
        shell("head -c 100000 /dev/zero"),
        &AtomicBool::new(false),
        Duration::from_secs(1),
        1024,
        |_| {}
    )
    .unwrap_err()
    .contains("límite"));
    assert!(stream(
        shell("echo disconnected >&2; exit 1"),
        &AtomicBool::new(false),
        Duration::from_secs(1),
        1024,
        |_| {}
    )
    .unwrap_err()
    .contains("disconnected"));
}

#[test]
fn logcat_preserves_a_bounded_final_snapshot() {
    let tail = capture_log(shell("seq 1 120"), &AtomicBool::new(false), |_| {}).unwrap();
    assert!(tail.starts_with("21\n22\n"));
    assert!(tail.contains("119\n120\nCaptura"));
}
