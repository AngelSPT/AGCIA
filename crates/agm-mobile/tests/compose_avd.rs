//! Recorrido completo con un SDK ficticio aislado en el entorno de un hijo.
#![cfg(unix)]
use agm_core::tree::Root;
use agm_mobile::{apk, compose};
use std::{fs, os::unix::fs::PermissionsExt, sync::atomic::AtomicBool};

#[test]
fn compose_avd() {
    if std::env::var_os("AGCIA_COMPOSE_TEST_CHILD").is_none() {
        let temp = tempfile::tempdir().unwrap();
        let sdk = temp.path().join("SDK de prueba");
        let exe = sdk.join("platform-tools/adb.exe");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(&exe, r#"#!/bin/sh
set -eu
echo "$*" >> "$ANDROID_HOME/args"
if [ "$1" = devices ]; then
    printf 'List of devices attached\nemulator-5554\tdevice\nPHONE\tdevice\n'
    exit 0
fi
[ "$1" = "-s" ] && [ "$2" = emulator-5554 ] || exit 1
shift 2
case "$*" in
  "install -r "*) echo Success ;;
  "shell pm path org.agcia.demo") echo package:/data/app/org.agcia.demo/base.apk ;;
  "shell am start "*) echo 'Status: ok'; echo 'Activity: org.agcia.demo/androidx.compose.ui.tooling.PreviewActivity'; echo Complete ;;
  "shell dumpsys activity "*) echo 'mResumedActivity: ActivityRecord{abc u0 org.agcia.demo/androidx.compose.ui.tooling.PreviewActivity t1}' ;;
  *) exit 2 ;;
esac
"#).unwrap();
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
        let shell = sdk.join("System32/cmd.exe");
        fs::create_dir_all(shell.parent().unwrap()).unwrap();
        fs::write(
            &shell,
            r#"#!/bin/sh
set -eu
test "$5" = ":app:assembleDebug"
test "$6" = "--rerun-tasks"
echo new >> app/build/outputs/apk/debug/app.apk
"#,
        )
        .unwrap();
        fs::set_permissions(&shell, fs::Permissions::from_mode(0o700)).unwrap();
        let status = agm_git::proc::command(std::env::current_exe().unwrap())
            .args(["--exact", "compose_avd", "--nocapture"])
            .env_clear()
            .env("ANDROID_HOME", &sdk)
            .env("SystemRoot", &sdk)
            .env("AGCIA_COMPOSE_TEST_CHILD", "1")
            .status()
            .unwrap();
        assert!(status.success());
        let log = fs::read_to_string(sdk.join("args")).unwrap();
        assert!(log.contains("-s emulator-5554 install -r "));
        assert!(log.contains("--es composable org.agcia.demo.HomeKt.CardDemo"));
        assert!(!log.contains("PHONE"));
        assert!(log.contains("am start -W -S"));
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = Root::Local {
        path: dir.path().display().to_string(),
    };
    let out = dir.path().join("app/build/outputs/apk/debug");
    let src = dir.path().join("app/src/main/java/org/agcia/demo");
    fs::create_dir_all(&out).unwrap();
    fs::create_dir_all(&src).unwrap();
    fs::write(dir.path().join("gradlew.bat"), "").unwrap();
    fs::write(dir.path().join("settings.gradle.kts"), "").unwrap();
    fs::write(
        src.join("Home.kt"),
        r#"package org.agcia.demo
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.runtime.Composable
@Preview(name = "Tarjeta", showBackground = true)
@Composable
fun CardDemo() {}
"#,
    )
    .unwrap();
    fs::write(out.join("output-metadata.json"), r#"{"artifactType":{"type":"APK"},"variantName":"debug","applicationId":"org.agcia.demo","elements":[{"outputFile":"app.apk"}]}"#).unwrap();
    fs::write(out.join("app.apk"), b"fixture").unwrap();
    let apk = apk::discover(&root).unwrap().pop().unwrap();
    let preview = compose::discover(&root, &apk).unwrap().pop().unwrap();
    let run = |serial| {
        compose::render(
            &root,
            serial,
            &apk,
            &preview,
            true,
            &AtomicBool::new(false),
            |_| {},
        )
    };
    assert!(run("PHONE").is_err());
    assert_ne!(run("emulator-5554").unwrap(), apk);
}
