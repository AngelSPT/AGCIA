use super::*;
use std::sync::mpsc;

#[test]
fn installed_apk_requires_single_safe_path_and_matching_sha256() {
    let temp = tempfile::tempdir().unwrap();
    let local = temp.path().join("app.apk");
    fs::write(&local, b"abc").unwrap();
    let hash = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    let stop = AtomicBool::new(false);
    let path = "/data/app/~~abc/org.example-123/base.apk";
    for expected in [
        hash,
        "0000000000000000000000000000000000000000000000000000000000000000",
    ] {
        let mut calls = Vec::new();
        let result = verify_installed(&local, "org.example", &stop, |args, _| {
            calls.push(args.join(" "));
            Ok(if args[1] == "pm" {
                format!("package:{path}\n")
            } else {
                format!("{expected}  {path}\n")
            })
        });
        assert_eq!(result.is_ok(), expected == hash);
        assert_eq!(
            calls,
            [
                "shell pm path org.example".to_owned(),
                format!("shell sha256sum {path}")
            ]
        );
    }
    for text in [
        "",
        "package:/data/app/x/base.apk\npackage:/data/app/x/split.apk",
        "package:/data/app/x;id/base.apk",
        "package:/data/app/../base.apk",
        "package:/data/app/$(id)/base.apk",
        "package:/system/app/x/base.apk",
    ] {
        let mut calls = 0;
        assert!(verify_installed(&local, "org.example", &stop, |_, _| {
            calls += 1;
            Ok(text.into())
        })
        .is_err());
        assert_eq!(calls, 1);
    }
    assert!(remote_hash(&format!("{hash} /data/app/other/base.apk"), path).is_err());
}

fn location() -> crate::source::Location {
    crate::source::Location {
        class: "org.example.Main".into(),
        path: "/project/Main.java".into(),
        line: 7,
        dirty: false,
    }
}

#[test]
fn changed_breakpoint_source_blocks_continue_before_jdb_receives_it() {
    let (tx, rx) = mpsc::channel();
    tx.send(Action::Observe(location())).unwrap();
    tx.send(Action::Breakpoint(location())).unwrap();
    tx.send(Action::Continue).unwrap();
    let mut validations = 0;
    let mut output = String::new();
    let result = session(
        shell("printf '> '; while IFS= read -r line; do printf '%s\nmain[1] ' \"$line\"; done"),
        &AtomicBool::new(false),
        rx,
        QUERY,
        |sources| {
            assert_eq!(sources, &[location()]);
            validations += 1;
            if validations > 1 {
                Err("Fuente desactualizada".into())
            } else {
                Ok(())
            }
        },
        |text| output = text,
    );
    assert!(result.unwrap_err().contains("Fuente desactualizada"));
    assert!(output.contains("stop at org.example.Main:7"));
    assert!(!output.contains("cont"));
}

#[test]
fn clearing_breakpoint_keeps_its_source_under_observation() {
    let stop = AtomicBool::new(false);
    let (tx, rx) = mpsc::channel();
    tx.send(Action::Observe(location())).unwrap();
    tx.send(Action::Breakpoint(location())).unwrap();
    tx.send(Action::Clear(location().class, 7)).unwrap();
    tx.send(Action::Next).unwrap();
    let mut validations = Vec::new();
    session(
        shell("printf '> '; while IFS= read -r line; do printf '%s\nmain[1] ' \"$line\"; done"),
        &stop,
        rx,
        QUERY,
        |sources| {
            validations.push(sources.len());
            Ok(())
        },
        |text| {
            if text.contains("next") {
                stop.store(true, Ordering::Release);
            }
        },
    )
    .unwrap();
    assert_eq!(validations, [1, 1]);
}

fn shell(text: &str) -> Command {
    let mut cmd = command("/bin/sh");
    cmd.args(["-c", text]);
    cmd
}

#[test]
fn only_structured_commands_reach_jdb() {
    assert_eq!(
        Action::Set("org.example.Main$Inner".into(), 7)
            .text()
            .unwrap(),
        "stop at org.example.Main$Inner:7"
    );
    assert_eq!(
        Action::Clear("Main".into(), 1).text().unwrap(),
        "clear Main:1"
    );
    for class in [
        "",
        "Main\nrun",
        "Main;exit",
        "Main foo",
        "../Main",
        "-Main",
        "Main:7",
        "Main()",
    ] {
        assert!(Action::Set(class.into(), 1).text().is_err());
    }
    assert!(Action::Set("Main".into(), 0).text().is_err());
    for (action, expected) in [
        (Action::Pause, "suspend"),
        (Action::Continue, "cont"),
        (Action::Step, "step"),
        (Action::Next, "next"),
        (Action::Out, "step up"),
        (Action::Stack, "where"),
        (Action::Locals, "locals"),
    ] {
        assert_eq!(action.text().unwrap(), expected);
    }
    for invalid in ["", "0", "65536", "12\n13", "127.0.0.1:3", "-1", "12;id"] {
        assert!(port(invalid).is_err());
    }
}

#[test]
fn jdwp_stream_is_bounded_and_killed_without_waiting_for_eof() {
    let stop = AtomicBool::new(false);
    let start = Instant::now();
    jdwp(
        shell("printf '12\n413\n'; exec sleep 8"),
        "413",
        &stop,
        QUERY,
    )
    .unwrap();
    assert!(jdwp(
        shell("printf '4130\n'; exec sleep 8"),
        "413",
        &stop,
        Duration::from_millis(60)
    )
    .is_err());
    assert!(jdwp(shell("head -c 150000 /dev/zero"), "413", &stop, QUERY).is_err());
    stop.store(true, Ordering::Release);
    assert!(jdwp(shell("exec sleep 8"), "413", &stop, QUERY).is_err());
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[test]
fn interactive_snapshot_is_not_duplicated_and_child_is_stopped() {
    let stop = AtomicBool::new(false);
    let (tx, rx) = mpsc::channel();
    tx.send(Action::Stack).unwrap();
    tx.send(Action::Locals).unwrap();
    let mut updates = Vec::new();
    let final_text = session(
        shell("printf '> '; while IFS= read -r line; do printf '%s\nmain[1] ' \"$line\"; done"),
        &stop,
        rx,
        QUERY,
        |_| Ok(()),
        |text| {
            if text.contains("locals") {
                stop.store(true, Ordering::Release);
            }
            updates.push(text);
        },
    )
    .unwrap();
    assert_eq!(updates.last(), Some(&final_text));
    assert_eq!(final_text.matches("where").count(), 1);
    assert_eq!(final_text.matches("locals").count(), 1);
}

#[test]
fn session_bounds_output_timeout_and_errors() {
    let (_tx, rx) = mpsc::channel();
    assert!(session(
        shell("exec sleep 8"),
        &AtomicBool::new(false),
        rx,
        Duration::from_millis(60),
        |_| Ok(()),
        |_| {}
    )
    .unwrap_err()
    .contains("agotado"));
    let (_tx, rx) = mpsc::channel();
    assert!(session(
        shell("head -c 150000 /dev/zero"),
        &AtomicBool::new(false),
        rx,
        QUERY,
        |_| Ok(()),
        |_| {}
    )
    .unwrap_err()
    .contains("límite"));
    let (_tx, rx) = mpsc::channel();
    assert!(session(
        shell("echo 'attach refused'; exit 3"),
        &AtomicBool::new(false),
        rx,
        QUERY,
        |_| Ok(()),
        |_| {}
    )
    .unwrap_err()
    .contains("refused"));
}

#[test]
fn forward_cleanup_is_exact_and_runs_on_error_paths() {
    let temp = tempfile::tempdir().unwrap();
    let exe = temp.path().join("adb with & spaces.exe");
    crate::script(&exe, "printf '%s\\n' \"$@\" > \"$0.calls\"");
    let mut cleanup = command(&exe);
    cleanup.args(["-s", "PHONE:5555", "forward", "--remove", "tcp:49152"]);
    let fail = || -> Result<(), String> {
        let _forward = Forward {
            cleanup: Some(cleanup),
        };
        Err("jdb failed to spawn".into())
    };
    assert!(fail().is_err());
    assert_eq!(
        fs::read_to_string(temp.path().join("adb with & spaces.exe.calls")).unwrap(),
        "-s\nPHONE:5555\nforward\n--remove\ntcp:49152\n"
    );
    assert!(!temp.path().join("spaces.exe").exists());
}

#[test]
fn safe_directory_has_no_startup_scripts_and_is_removed() {
    let path;
    {
        let dir = SafeDir::new().unwrap();
        path = dir.0.clone();
        assert_eq!(fs::read_dir(&path).unwrap().count(), 0);
        assert!(!path.join("jdb.ini").exists());
        assert!(!path.join(".jdbrc").exists());
    }
    assert!(!path.exists());
}

#[test]
fn forward_is_removed_even_if_adb_fails_after_allocating_port() {
    let temp = tempfile::tempdir().unwrap();
    let exe = temp.path().join("adb.exe");
    crate::script(&exe, "printf '%s\\n' \"$@\" > \"$0.calls\"");
    let mut cleanup = command(&exe);
    cleanup.args(["-s", "PHONE"]);
    assert!(forward(shell("printf '49153\\n'; exit 3"), cleanup).is_err());
    assert_eq!(
        fs::read_to_string(temp.path().join("adb.exe.calls")).unwrap(),
        "-s\nPHONE\nforward\n--remove\ntcp:49153\n"
    );
}
