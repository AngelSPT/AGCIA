use super::*;

struct Fixture {
    _dir: tempfile::TempDir,
    sdk: PathBuf,
    home: PathBuf,
    root: Root,
}
impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let sdk = dir.path().join("SDK with spaces");
        let home = dir.path().join("Android/avd");
        let project = dir.path().join("project");
        fs::create_dir_all(&project).unwrap();
        fs::create_dir_all(&home).unwrap();
        let image = sdk.join("system-images/android-30/default/x86_64");
        fs::create_dir_all(&image).unwrap();
        fs::write(image.join("system.img"), "fixture only").unwrap();
        fs::write(
            image.join("source.properties"),
            "SystemImage.Abi=x86_64\nSystemImage.TagId=default\n",
        )
        .unwrap();
        Self {
            _dir: dir,
            sdk,
            home,
            root: Root::Local {
                path: project.to_str().unwrap().into(),
            },
        }
    }
    fn apply(&self, action: Action) -> Result<String, String> {
        apply(&self.root, &self.sdk, &self.home, &action, &[])
    }
    fn create(&self) {
        self.apply(Action::Create {
            name: "AGCIA_Test".into(),
            image: "system-images/android-30/default/x86_64".into(),
            preset: 0,
        })
        .unwrap();
    }
    fn config(&self) -> PathBuf {
        self.home.join("AGCIA_Test.avd/config.ini")
    }
}

#[test]
fn installed_image_and_exclusive_creation() {
    let f = Fixture::new();
    assert_eq!(
        images(&f.root, &f.sdk).unwrap(),
        ["system-images/android-30/default/x86_64"]
    );
    f.create();
    let original = fs::read(f.config()).unwrap();
    let again = f.apply(Action::Create {
        name: "agcia_test".into(),
        image: "system-images/android-30/default/x86_64".into(),
        preset: 1,
    });
    assert!(again.is_err());
    assert_eq!(fs::read(f.config()).unwrap(), original);
    let config = String::from_utf8(original).unwrap();
    assert!(config.contains("image.sysdir.1=system-images/android-30/default/x86_64/"));
    assert!(config.contains("hw.ramSize=2048"));
}

#[test]
fn configure_preserves_other_settings_and_archive_preserves_data() {
    let f = Fixture::new();
    f.create();
    let mut config = fs::read_to_string(f.config()).unwrap();
    config.push_str("custom.setting=keep\nsnapshot.present=yes\n");
    fs::write(f.config(), config).unwrap();
    fs::write(f.home.join("AGCIA_Test.avd/userdata-qemu.img"), "preserved").unwrap();
    f.apply(Action::Configure {
        name: "AGCIA_Test".into(),
        preset: 2,
    })
    .unwrap();
    let config = fs::read_to_string(f.config()).unwrap();
    for expected in [
        "custom.setting=keep",
        "snapshot.present=yes",
        "hw.initialOrientation=landscape",
        "hw.lcd.width=1920",
        "hw.ramSize=4096",
        "hw.cpu.ncore=4",
    ] {
        assert!(config.contains(expected), "{expected}");
    }
    assert_eq!(config.matches("hw.ramSize=").count(), 1);
    f.apply(Action::Archive {
        name: "AGCIA_Test".into(),
    })
    .unwrap();
    assert!(!f.home.join("AGCIA_Test.ini").exists());
    assert!(f.home.join("AGCIA_Test.ini.agcia-archived").is_file());
    assert_eq!(
        fs::read_to_string(f.home.join("AGCIA_Test.avd/userdata-qemu.img")).unwrap(),
        "preserved"
    );
    assert!(f.config().exists());
}

#[test]
fn running_and_locked_profiles_are_protected() {
    let f = Fixture::new();
    f.create();
    let action = Action::Configure {
        name: "AGCIA_Test".into(),
        preset: 1,
    };
    assert!(apply(
        &f.root,
        &f.sdk,
        &f.home,
        &action,
        &[("AGCIA_Test".into(), "emulator-5554".into())]
    )
    .is_err());
    fs::create_dir(f.home.join("AGCIA_Test.avd/hardware-qemu.ini.lock")).unwrap();
    assert!(f.apply(action).is_err());
    assert!(f
        .apply(Action::Archive {
            name: "AGCIA_Test".into()
        })
        .is_err());
    assert!(f.home.join("AGCIA_Test.ini").is_file());
}

#[test]
fn unowned_or_redirected_profiles_are_protected() {
    let f = Fixture::new();
    f.create();
    let action = Action::Archive {
        name: "AGCIA_Test".into(),
    };
    fs::write(f.home.join("AGCIA_Test.avd/.agcia-owner"), "foreign").unwrap();
    assert!(f.apply(action.clone()).is_err());
    fs::write(
        f.home.join("AGCIA_Test.avd/.agcia-owner"),
        format!("{OWNER}AGCIA_Test\n"),
    )
    .unwrap();
    let profile = f.home.join("AGCIA_Test.ini");
    let before = fs::read_to_string(&profile).unwrap();
    fs::write(&profile, format!("{before}path=/somewhere/else\n")).unwrap();
    assert!(f.apply(action).is_err());
}

#[test]
fn names_presets_missing_images_and_project_paths_are_rejected() {
    let f = Fixture::new();
    for value in [
        "",
        "../outside",
        "x\ny",
        "x.ini",
        "CON",
        "lpt1",
        "a/b",
        "x;touch",
        "é",
    ] {
        assert!(name(value).is_err(), "{value}");
    }
    assert!(configured("", PRESETS.len()).is_err());
    assert!(image_path(&f.sdk, "system-images/../../outside").is_err());
    assert!(f
        .apply(Action::Create {
            name: "AGCIA_Test".into(),
            image: "system-images/android-35/default/x86_64".into(),
            preset: 0
        })
        .is_err());
    let project_home = Path::new(f.root.path()).join("avd");
    fs::create_dir(&project_home).unwrap();
    assert!(apply(
        &f.root,
        &f.sdk,
        &project_home,
        &Action::Archive {
            name: "AGCIA_Test".into()
        },
        &[]
    )
    .is_err());
}

#[test]
fn image_metadata_must_match_its_path() {
    let f = Fixture::new();
    fs::write(
        f.sdk
            .join("system-images/android-30/default/x86_64/source.properties"),
        "SystemImage.Abi=arm64-v8a\nSystemImage.TagId=default\n",
    )
    .unwrap();
    assert!(images(&f.root, &f.sdk).unwrap().is_empty());
    assert!(f
        .apply(Action::Create {
            name: "AGCIA_Test".into(),
            image: "system-images/android-30/default/x86_64".into(),
            preset: 0
        })
        .is_err());
}

#[cfg(unix)]
#[test]
fn symlinked_configuration_home_and_images_are_rejected() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    f.create();
    let target = f._dir.path().join("foreign.ini");
    fs::write(&target, "untouched").unwrap();
    fs::remove_file(f.config()).unwrap();
    symlink(&target, f.config()).unwrap();
    assert!(f
        .apply(Action::Configure {
            name: "AGCIA_Test".into(),
            preset: 1
        })
        .is_err());
    assert_eq!(fs::read_to_string(&target).unwrap(), "untouched");
    let linked = f._dir.path().join("linked-home");
    symlink(&f.home, &linked).unwrap();
    assert!(apply(
        &f.root,
        &f.sdk,
        &linked,
        &Action::Archive {
            name: "AGCIA_Test".into()
        },
        &[]
    )
    .is_err());
    let image = f
        .sdk
        .join("system-images/android-30/default/x86_64/system.img");
    fs::remove_file(&image).unwrap();
    symlink(&target, image).unwrap();
    assert!(images(&f.root, &f.sdk).unwrap().is_empty());
}
