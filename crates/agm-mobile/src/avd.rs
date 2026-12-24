//! Administración explícita de perfiles locales. Solo se editan perfiles creados aquí.
use crate::{device, emulator, parse_avds, parse_devices, probe::Windows, query, run as process};
use agm_core::tree::Root;
use std::{
    env,
    path::PathBuf,
    time::{Duration, Instant},
};

mod files;
pub const PRESETS: &[&str] = &[
    "Teléfono · 720×1280 · 2 GB · 2 CPU · vertical",
    "Teléfono · 1080×1920 · 4 GB · 4 CPU · vertical",
    "Tableta · 1920×1200 · 4 GB · 4 CPU · horizontal",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inventory {
    pub images: Vec<String>,
    pub profiles: Vec<String>,
    /// Pares (nombre AVD, serie ADB).
    pub running: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Create {
        image: String,
        name: String,
        preset: usize,
    },
    Configure {
        name: String,
        preset: usize,
    },
    Archive {
        name: String,
    },
    Stop {
        name: String,
        serial: String,
    },
    Restart {
        name: String,
        serial: String,
    },
}

fn home() -> Result<PathBuf, String> {
    let absolute = |key| {
        env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    absolute("ANDROID_AVD_HOME")
        .or_else(|| absolute("ANDROID_USER_HOME").map(|p| p.join("avd")))
        .or_else(|| absolute("ANDROID_EMULATOR_HOME").map(|p| p.join("avd")))
        .or_else(|| absolute("USERPROFILE").map(|p| p.join(".android/avd")))
        .ok_or_else(|| "No se encontró el directorio AVD de Windows".into())
}

fn serial(value: &str) -> Result<(), String> {
    if value
        .strip_prefix("emulator-")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    {
        Ok(())
    } else {
        Err("Selecciona una serie emulator-XXX válida".into())
    }
}

fn identity(text: &str) -> Result<String, String> {
    let lines: Vec<_> = text
        .lines()
        .map(|s| s.trim_end_matches('\r'))
        .filter(|s| !s.is_empty())
        .collect();
    if lines.is_empty() || lines.len() > 2 || (lines.len() == 2 && lines[1] != "OK") {
        return Err("No se pudo identificar el AVD".into());
    }
    files::name(lines[0])?;
    Ok(lines[0].into())
}

fn running(root: &Root) -> Result<Vec<(String, String)>, String> {
    let adb = Windows::current().tool(root, "platform-tools/adb.exe")?;
    let mut active = Vec::new();
    for d in query(&Ok(adb), "devices", parse_devices)? {
        if !d.serial.starts_with("emulator-") {
            continue;
        }
        serial(&d.serial)?;
        // Un destino sin identificar impide inferir que un AVD está apagado.
        let mut cmd = device::adb(root, &d.serial)?;
        cmd.args(["emu", "avd", "name"]);
        active.push((
            identity(&process::run(cmd, Duration::from_secs(5)).map_err(|e| e.to_string())?)?,
            d.serial,
        ));
    }
    Ok(active)
}

pub fn inventory(root: &Root) -> Result<Inventory, String> {
    let windows = Windows::current();
    let sdk = windows
        .sdk(root)
        .ok_or("No se encontró el SDK de Windows")?;
    Ok(Inventory {
        images: files::images(root, sdk)?,
        profiles: query(
            &windows.tool(root, "emulator/emulator.exe"),
            "-list-avds",
            parse_avds,
        )?,
        running: running(root)?,
    })
}

/// La UI presenta y confirma la acción exacta antes de llamar desde un worker.
pub fn run(root: &Root, action: &Action) -> Result<String, String> {
    if let Action::Stop {
        name,
        serial: selected,
    }
    | Action::Restart {
        name,
        serial: selected,
    } = action
    {
        files::name(name)?;
        serial(selected)?;
        let mut cmd = device::adb(root, selected)?;
        cmd.args(["emu", "avd", "name"]);
        if identity(&process::run(cmd, Duration::from_secs(5)).map_err(|e| e.to_string())?)?
            != *name
        {
            return Err("La serie ya no corresponde al AVD confirmado".into());
        }
        let mut cmd = device::adb(root, selected)?;
        cmd.args(["emu", "kill"]);
        process::run(cmd, Duration::from_secs(10)).map_err(|e| e.to_string())?;
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            if !running(root)?
                .iter()
                .any(|(n, s)| n == name || s == selected)
            {
                break;
            }
            if Instant::now() >= end {
                return Err("Se solicitó detener el AVD, pero ADB aún lo muestra activo".into());
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        return if matches!(action, Action::Restart { .. }) {
            emulator::start_avd(root, name, |_| {})
        } else {
            Ok(format!("AVD detenido · {name} · {selected}"))
        };
    }
    let windows = Windows::current();
    let sdk = windows
        .sdk(root)
        .ok_or("No se encontró el SDK de Windows")?;
    let active = running(root)?;
    files::apply(root, sdk, &home()?, action, &active)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identity_and_serial_are_strict() {
        assert_eq!(identity("Pixel\r\r\nOK\r\r\n").unwrap(), "Pixel");
        for text in ["", "../outside\nOK", "Pixel\nKO", "Pixel\nOK\nextra"] {
            assert!(identity(text).is_err());
        }
        for text in ["physical", "emulator-", "emulator-55;kill", "emulator-55\n"] {
            assert!(serial(text).is_err());
        }
    }
}
