use super::*;
use crate::diagnose_with;
use std::{
    fs,
    os::unix::fs::{symlink, PermissionsExt},
};

fn tool(path: &Path, code: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, format!("#!/bin/sh\n{code}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn fixture(dir: &Path) -> (Windows, PathBuf) {
    let sdk = dir.join("SDK & equipo $()");
    let project = dir.join("mi árbol & $(exit 75); 'test'");
    fs::create_dir_all(&project).unwrap();
    for sub in ["platforms", "build-tools"] {
        fs::create_dir_all(sdk.join(sub)).unwrap();
    }
    tool(
        &sdk.join("emulator/emulator.exe"),
        r#"
        case "$1" in
          -list-avds) printf 'Pixel_8\r\nOtro-API.34\r\n';;
          -accel-check) printf 'accel:\n0\nWHPX disponible\naccel\n';;
          *) exit 72;;
        esac"#,
    );
    tool(
        &sdk.join("platform-tools/adb.exe"),
        r#"
        [ "$1" = devices ] || exit 74
        printf '* daemon started successfully\n' >&2
        printf 'List of devices attached\r\nABC\tunauthorized\r\nemulator-5554\toffline\r\n\r\n'"#,
    );
    let jdk = dir.join("JDK");
    for exe in ["bin/java.exe", "bin/javac.exe"] {
        tool(
            &jdk.join(exe),
            &format!("touch '{}/executed'", dir.display()),
        );
    }
    (
        Windows {
            sdks: vec![sdk],
            jdks: vec![jdk],
            wsl: None,
        },
        project,
    )
}

#[test]
fn windows_independent_queries_and_disconnect() {
    let tmp = tempfile::tempdir().unwrap();
    let (windows, project) = fixture(tmp.path());
    let root = Root::Local {
        path: project.display().to_string(),
    };
    let witness = tmp.path().join("executed");
    for name in ["settings.gradle.kts", "build.gradle", "gradlew.bat"] {
        tool(
            &project.join(name),
            &format!("touch '{}'", witness.display()),
        );
    }
    let result = diagnose_with(&root, &windows);
    assert!(result.checks.iter().all(|c| c.ok), "{result:?}");
    assert_eq!(result.checks[0].detail, "settings.gradle.kts, build.gradle");
    assert_eq!(result.avds.unwrap(), ["Pixel_8", "Otro-API.34"]);
    let devices = result.devices.unwrap();
    assert_eq!(devices.len(), 2);
    assert_eq!(devices[0].serial, "ABC");
    assert_eq!(devices[0].state, "unauthorized");
    assert_eq!(devices[1].serial, "emulator-5554");
    assert_eq!(devices[1].state, "offline");
    tool(
        &windows.sdks[0].join("platform-tools/adb.exe"),
        "printf 'List of devices attached\\n\\n'",
    );
    tool(
        &windows.sdks[0].join("emulator/emulator.exe"),
        r#"
        if [ "$1" = -accel-check ]; then echo 'WHPX desactivado' >&2; exit 1; fi"#,
    );
    let refreshed = diagnose_with(&root, &windows);
    assert!(refreshed.devices.unwrap().is_empty());
    assert!(refreshed.avds.unwrap().is_empty());
    assert!(refreshed.checks[5].ok);
    assert!(!refreshed.checks[6].ok);
    assert!(refreshed.checks[6].detail.contains("WHPX desactivado"));
    assert!(!witness.exists());
}

#[test]
fn wsl_selected_distribution_literal_arguments_no_profiles() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut windows, project) = fixture(tmp.path());
    let root = Root::Wsl {
        distro: "Ubuntu de pruebas".into(),
        path: project.display().to_string(),
    };
    let wsl = tmp.path().join("wsl.exe");
    tool(
        &wsl,
        r#"
        [ "$1" = -d ] && [ "$2" = "Ubuntu de pruebas" ] && [ "$3" = --exec ] || exit 42
        shift 3
        export BASH_ENV="$(dirname "$0")/profile"
        export JAVA_HOME="$(dirname "$0")/Linux Java"
        export ANDROID_HOME="$(dirname "$0")/Linux SDK"
        exec "$@""#,
    );
    windows.wsl = Some(wsl);
    let witness = tmp.path().join("executed");
    for path in [
        project.join("gradlew"),
        project.join("build.gradle.kts"),
        tmp.path().join("profile"),
        tmp.path().join("Linux Java/bin/java"),
        tmp.path().join("Linux Java/bin/javac"),
    ] {
        tool(&path, &format!("touch '{}'", witness.display()));
    }
    for sub in ["platforms", "build-tools"] {
        fs::create_dir_all(tmp.path().join("Linux SDK").join(sub)).unwrap();
    }
    let result = diagnose_with(&root, &windows);
    assert!(result.checks.iter().all(|c| c.ok), "{result:?}");
    assert_eq!(result.checks[1].detail, "./gradlew");
    assert!(result.checks[2].detail.ends_with("Linux Java"));
    assert!(result.checks[3].detail.ends_with("Linux SDK"));
    assert_eq!(result.devices.unwrap().len(), 2);
    fs::set_permissions(project.join("gradlew"), fs::Permissions::from_mode(0o644)).unwrap();
    assert!(!windows.build_checks(&root)[1].ok);
    windows.wsl = None;
    let failed = diagnose_with(&root, &windows);
    assert!(!failed.checks[0].ok);
    assert_eq!(failed.avds.unwrap().len(), 2);
    assert!(!witness.exists());
}

#[test]
fn only_external_tools_and_failure_preserves_other_checks() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut windows, project) = fixture(tmp.path());
    let root = Root::Local {
        path: project.display().to_string(),
    };
    let fake = project.join("platform-tools/adb.exe");
    for sub in ["platforms", "build-tools"] {
        fs::create_dir_all(project.join(sub)).unwrap();
    }
    let witness = tmp.path().join("executed");
    tool(&fake, &format!("touch '{}'", witness.display()));
    assert!(external(&root, &fake).is_none());
    assert!(external(&root, Path::new("platform-tools/adb.exe")).is_none());
    let alias = tmp.path().join("alias");
    fs::create_dir_all(alias.join("platform-tools")).unwrap();
    symlink(&fake, alias.join("platform-tools/adb.exe")).unwrap();
    windows.sdks = vec![project, alias];
    let report = diagnose_with(&root, &windows);
    assert!(report.devices.unwrap_err().contains("adb.exe"));
    assert!(report.avds.is_err());
    assert!(report.checks[2].ok);
    assert!(!report.checks[3].ok);
    assert!(!witness.exists());

    windows.sdks = vec![tmp.path().join("SDK & equipo $()")];
    let adb = windows.sdks[0].join("platform-tools/adb.exe");
    fs::set_permissions(adb, fs::Permissions::from_mode(0o644)).unwrap();
    let report = diagnose_with(&root, &windows);
    assert!(report.devices.is_err());
    assert!(report.avds.is_ok() && report.checks[6].ok);
}
