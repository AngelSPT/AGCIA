//! Diagnóstico Android bajo demanda. La UI agrupa las peticiones y llama desde un worker.
use agm_core::tree::Root;
use agm_git::proc::command;
use std::path::PathBuf;

pub mod apk;
pub mod avd;
pub mod compose;
pub mod debug;
pub mod deploy;
pub mod device;
pub mod emulator;
pub mod gradle;
mod probe;
mod run;
pub mod screen;
pub mod source;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub inventory: Result<avd::Inventory, String>,
    pub apks: Result<Vec<apk::Apk>, String>,
    pub checks: Vec<Check>,
    pub avds: Result<Vec<String>, String>,
    pub devices: Result<Vec<Device>, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub label: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub serial: String,
    pub state: String,
}

impl Check {
    fn new(label: &str, evidence: Result<String, String>, remedy: &str) -> Self {
        Self {
            label: label.into(),
            ok: evidence.is_ok(),
            detail: evidence.unwrap_or_else(|why| format!("{why}. {remedy}")),
        }
    }
}

/// Consulta secuencial, con un único proceso propio a la vez. No ejecuta Gradle.
pub fn diagnose(root: &Root) -> Report {
    diagnose_with(root, &probe::Windows::current())
}

fn diagnose_with(root: &Root, windows: &probe::Windows) -> Report {
    let mut checks = windows.build_checks(root);
    let adb = windows.tool(root, "platform-tools/adb.exe");
    let emulator = windows.tool(root, "emulator/emulator.exe");
    let devices = query(&adb, "devices", parse_devices);
    let avds = query(&emulator, "-list-avds", parse_avds);
    let accel = query(&emulator, "-accel-check", parse_accel);
    checks.push(Check::new(
        "ADB · Windows",
        devices
            .as_ref()
            .map(|_| adb.unwrap().display().to_string())
            .map_err(Clone::clone),
        "Revisa Android SDK Platform-Tools en SDK Manager",
    ));
    checks.push(Check::new(
        "Emulador · Windows",
        avds.as_ref()
            .map(|_| emulator.unwrap().display().to_string())
            .map_err(Clone::clone),
        "Revisa Android Emulator en SDK Manager",
    ));
    checks.push(Check::new(
        "Aceleración · Windows",
        accel,
        "Comprueba la virtualización y la Plataforma de hipervisor de Windows",
    ));
    Report {
        inventory: avd::inventory(root),
        apks: apk::discover(root),
        checks,
        avds,
        devices,
    }
}

fn query<T>(
    tool: &Result<PathBuf, String>,
    arg: &str,
    parse: fn(&str) -> Result<T, String>,
) -> Result<T, String> {
    let exe = tool.as_ref().map_err(Clone::clone)?;
    let mut cmd = command(exe);
    cmd.current_dir(exe.parent().unwrap()).arg(arg);
    run::capture(cmd)
        .and_then(|s| parse(&s))
        .map_err(|e| format!("{} {arg} · {e}", exe.display()))
}

fn parse_devices(text: &str) -> Result<Vec<Device>, String> {
    let mut lines = text.lines();
    if lines.next() != Some("List of devices attached") {
        return Err("Falta la cabecera de adb devices".into());
    }
    let mut devices = Vec::new();
    for line in lines.filter(|s| !s.is_empty()) {
        let Some((serial, state)) = line.split_once('\t') else {
            return Err("Respuesta ADB ilegible".into());
        };
        if serial.is_empty()
            || serial.chars().any(|c| c.is_control() || c.is_whitespace())
            || !matches!(
                state,
                "device"
                    | "offline"
                    | "unauthorized"
                    | "recovery"
                    | "sideload"
                    | "bootloader"
                    | "rescue"
                    | "host"
                    | "authorizing"
                    | "connecting"
                    | "unknown"
            )
        {
            return Err("Serie o estado ADB ilegible".into());
        }
        devices.push(Device {
            serial: serial.into(),
            state: state.into(),
        });
    }
    Ok(devices)
}

fn parse_avds(text: &str) -> Result<Vec<String>, String> {
    text.lines()
        .filter(|s| !s.is_empty())
        .map(|name| {
            if name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
            {
                Ok(name.into())
            } else {
                Err("Nombre de AVD ilegible".into())
            }
        })
        .collect()
}

fn parse_accel(text: &str) -> Result<String, String> {
    let mut lines = text.lines();
    if lines.next() != Some("accel:") {
        return Err("Respuesta de aceleración ilegible".into());
    }
    let code = lines.next();
    let detail = lines
        .next()
        .filter(|s| !s.is_empty() && *s != "accel")
        .ok_or("Falta el resultado de aceleración")?;
    if code == Some("0") {
        Ok(detail.into())
    } else {
        Err(detail.into())
    }
}

// Al hacer fork en paralelo, otro test podría heredar un descriptor abierto
// para escritura y provocar ETXTBSY en exec. Solo el hijo abre el archivo.
#[cfg(all(test, unix))]
fn script(path: &std::path::Path, text: &str) {
    use std::{fs, os::unix::fs::PermissionsExt};
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    assert!(command("/bin/sh")
        .args([
            "-c",
            r#"printf '%s\n' '#!/bin/sh' "$2" > "$1""#,
            "write-fixture"
        ])
        .arg(path)
        .arg(text)
        .status()
        .unwrap()
        .success());
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_results_are_not_empty_lists() {
        for invalid in [
            "",
            "error",
            "List of devices attached\npartial",
            "List of devices attached\nABC\tdevi",
        ] {
            assert!(parse_devices(invalid).is_err());
        }
        assert!(parse_avds("Pixel_8\nERROR: corrupt AVD").is_err());
        assert!(parse_accel("accel:\n5\nWHPX desactivado\naccel").is_err());
    }
}
