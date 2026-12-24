use super::*;

fn fixture() -> (tempfile::TempDir, Root, Apk) {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("settings.gradle.kts"), "").unwrap();
    let dir = tmp.path().join("app/build/outputs/apk/demoDebug");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("app.apk"), "fake artifact").unwrap();
    fs::write(dir.join("output-metadata.json"), serde_json::json!({"artifactType":{"type":"APK"},"applicationId":"org.example.app","variantName":"demoDebug","elements":[{"outputFile":"app.apk"}]}).to_string()).unwrap();
    fs::create_dir_all(tmp.path().join("app/src/main/kotlin")).unwrap();
    let root = Root::Local {
        path: tmp.path().to_string_lossy().into_owned(),
    };
    let apk = apk::discover(&root).unwrap().remove(0);
    (tmp, root, apk)
}
fn write(base: &Path, set: &str, name: &str, text: &str) {
    let path = base.join("app/src").join(set).join("kotlin").join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}
#[test]
fn parses_top_level_comments_jvm_and_configurations() {
    let text = r#"@file:JvmName("Screens")
package org.example
// @Preview @Composable fun Forged() {}
val noise = "@Preview @Composable fun Fake() {}"
class Box { @Preview @Composable fun Nested() {} }
@androidx.compose.ui.tooling.preview.Preview(name = "Day", showBackground = true)
@Preview(name = "Night", uiMode = 32)
@androidx.compose.runtime.Composable
fun Greeting() { Text("hello") }
"#;
    let p = parse(text, "/p/Main.kt").unwrap();
    assert_eq!(p.len(), 2);
    assert_eq!(p[0].class, "org.example.Screens");
    assert_eq!(p[0].function, "Greeting");
    assert_eq!(p[0].line, 9);
    assert!(p[0].name.contains("showBackground"));
}
#[test]
fn defaults_and_unsupported_parameters_are_filtered() {
    assert_eq!(
        parse(
            "@Preview @Composable fun A(n: Int = 3, title: String = \"ok\") {}",
            "/p/A.kt"
        )
        .unwrap()
        .len(),
        1
    );
    for args in [
        "n: Int",
        "n: Int = compute()",
        "@PreviewParameter(Foo::class) n: String",
        "title: String = \"$secret\"",
    ] {
        assert!(parse(
            &format!(
                "@Preview @Composable fun A({args}) {{}} @Preview @Composable fun Valid() {{}}"
            ),
            "/p/A.kt"
        )
        .unwrap()
        .iter()
        .all(|p| p.function == "Valid"));
    }
    assert!(
        parse("@Preview @Composable fun Widget.Preview() {}", "/p/A.kt")
            .unwrap()
            .is_empty()
    );
    assert!(parse("/* unfinished", "/p/A.kt").is_err());
}
#[test]
fn discovers_only_selected_module_and_source_sets_and_changes_hash() {
    let (tmp, root, artifact) = fixture();
    for set in [
        "main",
        "debug",
        "demo",
        "demoDebug",
        "release",
        "other",
        "test",
        "androidTest",
    ] {
        write(
            tmp.path(),
            set,
            &format!("{set}.kt"),
            &format!("@Preview @Composable fun {set}() {{}}"),
        );
    }
    let first = snapshot(&root, &artifact).unwrap();
    assert_eq!(first.previews.len(), 4);
    assert!(first
        .previews
        .iter()
        .all(|p| p.path.starts_with(root.path()) && p.line == 1));
    write(
        tmp.path(),
        "main",
        "main.kt",
        "@Preview @Composable fun main() { Text(\"changed\") }",
    );
    assert_ne!(first.hash, snapshot(&root, &artifact).unwrap().hash);
    let mut foreign = artifact.clone();
    foreign.module = ":other".into();
    assert!(discover(&root, &foreign).is_err());
}
#[cfg(unix)]
#[test]
fn does_not_follow_source_links() {
    let (tmp, root, artifact) = fixture();
    let external = tempfile::tempdir().unwrap();
    fs::write(
        external.path().join("Secret.kt"),
        "@Preview @Composable fun Secret() {}",
    )
    .unwrap();
    std::os::unix::fs::symlink(external.path(), tmp.path().join("app/src/main/linked")).unwrap();
    assert!(discover(&root, &artifact).unwrap().is_empty());
}
#[test]
fn cancellation_target_and_stale_selection_fail_before_tools() {
    let (tmp, root, artifact) = fixture();
    write(
        tmp.path(),
        "main",
        "Main.kt",
        "@Preview @Composable fun Greeting() {}",
    );
    let p = discover(&root, &artifact).unwrap().remove(0);
    assert!(render(
        &root,
        "emulator-5554",
        &artifact,
        &p,
        false,
        &AtomicBool::new(true),
        |_| {}
    )
    .unwrap_err()
    .contains("cancelada"));
    assert!(render(
        &root,
        "personal",
        &artifact,
        &p,
        false,
        &AtomicBool::new(false),
        |_| {}
    )
    .unwrap_err()
    .contains("emulador"));
    write(
        tmp.path(),
        "main",
        "Main.kt",
        "@Preview @Composable fun Other() {}",
    );
    assert!(render(
        &root,
        "emulator-5554",
        &artifact,
        &p,
        false,
        &AtomicBool::new(false),
        |_| {}
    )
    .unwrap_err()
    .contains("cambió"));
}
#[test]
fn launch_requires_exact_activity_and_status() {
    let c = "org.example/androidx.compose.ui.tooling.PreviewActivity";
    assert!(launch_result(&format!("Status: ok\nActivity: {c}\nComplete"), c).is_ok());
    assert!(launch_result(
        &format!(
            "Status: ok\nActivity: {c}\nWarning: Activity not started, intent has been delivered"
        ),
        c
    )
    .is_err());
    for s in [
        "Status: ok\nActivity: org.example/.Main",
        "Error: Activity class does not exist",
        "Status: timeout",
        "Status: ok\nException",
    ] {
        assert!(launch_result(s, c).is_err());
    }
}

#[test]
fn kotlin_file_facades_capitalize_and_sanitize() {
    for (file, class) in [
        ("home.kt", "HomeKt"),
        ("foo-bar.kt", "Foo_barKt"),
        ("Main.kt", "MainKt"),
    ] {
        assert_eq!(
            parse("@Preview @Composable fun A() {}", file).unwrap()[0].class,
            class
        );
    }
}
