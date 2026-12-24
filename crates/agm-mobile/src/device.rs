//! Operaciones explícitas sobre una única serie. Nunca se usa el destino por defecto de ADB.
use crate::{parse_devices, probe::Windows, query, run};
use agm_core::tree::Root;
use agm_git::proc::command;
use std::{
    io::{self, Read},
    path::Path,
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

fn package(value: &str) -> Result<(), String> {
    if value.len() > 255
        || !value.contains('.')
        || !value.split('.').all(|part| {
            let mut bytes = part.bytes();
            bytes
                .next()
                .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
                && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
    {
        return Err("Identificador de aplicación inválido".into());
    }
    Ok(())
}

fn selected(exe: &Path, serial: &str) -> Result<Command, String> {
    if serial.is_empty()
        || serial.len() > 255
        || serial.starts_with('-')
        || !serial
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
    {
        return Err("Serie ADB inválida; actualiza y selecciona el destino".into());
    }
    let devices = query(&Ok(exe.to_path_buf()), "devices", parse_devices)?;
    let matching: Vec<_> = devices.iter().filter(|d| d.serial == serial).collect();
    if matching.len() != 1 || matching[0].state != "device" {
        return Err(format!(
            "{serial} no está disponible y autorizado; actualiza los destinos"
        ));
    }
    let mut cmd = command(exe);
    cmd.current_dir(exe.parent().ok_or("Ruta ADB inválida")?)
        .args(["-s", serial]);
    Ok(cmd)
}

pub(crate) fn adb(root: &Root, serial: &str) -> Result<Command, String> {
    selected(
        &Windows::current().tool(root, "platform-tools/adb.exe")?,
        serial,
    )
}

fn ask(mut cmd: Command, args: &[&str], timeout: Duration) -> Result<String, String> {
    cmd.args(args);
    run::run(cmd, timeout).map_err(|e| format!("ADB · {e}"))
}

/// Revalida el artefacto y el destino antes de instalar, conservando los datos.
pub fn install(
    root: &Root,
    serial: &str,
    apk: &crate::apk::Apk,
    stop: &AtomicBool,
) -> Result<String, String> {
    package(&apk.package)?;
    let path = crate::apk::validated_path(root, apk)?;
    verify_badging(root, &path, &apk.package, stop)?;
    // aapt puede tardar: revalidar la huella después de inspeccionarlo.
    let path = crate::apk::validated_path(root, apk)?;
    let mut cmd = adb(root, serial)?;
    cmd.args(["install", "-r"]).arg(path);
    let text = run::run_until(cmd, Duration::from_secs(180), stop)
        .map_err(|e| format!("Instalación · {e}. Revisa firma, versión y espacio disponible"))?;
    installed(&text)?;
    let present = ask(
        adb(root, serial)?,
        &["shell", "pm", "path", &apk.package],
        Duration::from_secs(10),
    )?;
    if !present
        .lines()
        .any(|line| line.starts_with("package:") && line.ends_with(".apk"))
    {
        return Err("ADB no confirmó el paquete instalado".into());
    }
    Ok(format!("Instalado · {} · {serial}", apk.package))
}

fn installed(text: &str) -> Result<(), String> {
    if text.lines().any(|s| s.trim() == "Success")
        && !text.contains("Failure")
        && !text.contains("Error")
        && !text.contains("error:")
    {
        Ok(())
    } else {
        Err(format!(
            "ADB no confirmó la instalación · {}",
            text.chars().take(512).collect::<String>()
        ))
    }
}

fn verify_badging(
    root: &Root,
    apk: &Path,
    expected: &str,
    stop: &AtomicBool,
) -> Result<(), String> {
    let windows = Windows::current();
    let adb = windows.tool(root, "platform-tools/adb.exe")?;
    let Some(sdk) = adb.parent().and_then(Path::parent) else {
        return Ok(());
    };
    let Ok(entries) = std::fs::read_dir(sdk.join("build-tools")) else {
        return Ok(());
    };
    let mut versions: Vec<_> = entries
        .take(128)
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_str()?.to_owned();
            (name.len() < 100
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b)))
            .then_some(name)
        })
        .collect();
    versions.sort();
    for version in versions.into_iter().rev() {
        let Ok(exe) = windows.tool(root, &format!("build-tools/{version}/aapt.exe")) else {
            continue;
        };
        let mut cmd = command(&exe);
        cmd.current_dir(exe.parent().unwrap())
            .args(["dump", "badging"])
            .arg(apk);

        let mut found = None;
        stream(
            cmd,
            stop,
            Duration::from_secs(20),
            16 * 1024 * 1024,
            |line| {
                if let Some(name) = line
                    .strip_prefix("package: name='")
                    .and_then(|s| s.split_once('\'').map(|p| p.0))
                {
                    found = Some(name.to_owned());
                }
            },
        )?;
        if found.as_deref() != Some(expected) {
            return Err("La identidad del APK no coincide con la selección; vuelve a compilar y seleccionar".into());
        }
        break;
    }
    Ok(())
}

/// Resuelve la actividad MAIN/LAUNCHER del paquete exacto y comprueba am start.
pub fn launch(root: &Root, serial: &str, name: &str, stop: &AtomicBool) -> Result<String, String> {
    package(name)?;
    let resolved = ask(
        adb(root, serial)?,
        &[
            "shell",
            "cmd",
            "package",
            "resolve-activity",
            "--brief",
            "-a",
            "android.intent.action.MAIN",
            "-c",
            "android.intent.category.LAUNCHER",
            "-p",
            name,
        ],
        Duration::from_secs(10),
    )?;
    let component = component(&resolved, name)?;
    // adb shell recompone argv para sh: proteger también las clases $Inner.
    let quoted = format!("'{component}'");
    let mut start = adb(root, serial)?;
    start.args([
        "shell",
        "am",
        "start",
        "-W",
        "-a",
        "android.intent.action.MAIN",
        "-c",
        "android.intent.category.LAUNCHER",
        "-n",
        &quoted,
    ]);
    let text = run::run_until(start, Duration::from_secs(30), stop).map_err(|e| e.to_string())?;
    if !text.lines().any(|l| l.trim() == "Status: ok")
        || text.contains("Error")
        || text.contains("Exception")
    {
        return Err(format!(
            "No se pudo abrir {name} · {}",
            text.chars().take(512).collect::<String>()
        ));
    }
    Ok(format!("Aplicación abierta · {name} · {serial}"))
}

fn component(text: &str, name: &str) -> Result<String, String> {
    let candidates: Vec<_> = text
        .lines()
        .filter(|line| {
            line.split_once('/').is_some_and(|(pkg, class)| {
                pkg == name
                    && !class.is_empty()
                    && class
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._$".contains(&b))
            })
        })
        .collect();
    if candidates.len() != 1 {
        return Err("El paquete no tiene una actividad launcher inequívoca".into());
    }
    Ok(candidates[0].into())
}

pub(crate) fn pid(root: &Root, serial: &str, name: &str) -> Result<String, String> {
    package(name)?;
    let text = ask(
        adb(root, serial)?,
        &["shell", "pidof", "-s", name],
        Duration::from_secs(5),
    )?;
    parse_pid(&text)
}

fn parse_pid(text: &str) -> Result<String, String> {
    let value = text.trim();
    if value.is_empty()
        || value.len() > 10
        || !value.bytes().all(|b| b.is_ascii_digit())
        || value.parse::<u32>().ok().filter(|n| *n > 0).is_none()
    {
        return Err("La aplicación no está en ejecución; ábrela antes de consultar Logcat".into());
    }
    Ok(value.into())
}

/// Captura viva de la aplicación: hasta 120 s o 2 MiB. No borra el búfer del dispositivo.
pub fn logcat(
    root: &Root,
    serial: &str,
    name: &str,
    errors_only: bool,
    stop: &AtomicBool,
    mut progress: impl FnMut(String),
) -> Result<String, String> {
    if stop.load(Ordering::Relaxed) {
        return Ok("Logcat detenido".into());
    }
    let pid = pid(root, serial, name)?;
    let mut cmd = adb(root, serial)?;
    cmd.args([
        "logcat",
        "-v",
        "brief",
        "-T",
        "1",
        &format!("--pid={pid}"),
        if errors_only { "*:E" } else { "*:V" },
    ]);
    capture_log(cmd, stop, &mut progress)
}

// La interfaz sustituye el resultado en cada notificación. Mantener una cola
// también al cerrar, sin grabar registros en el disco ni inundar la UI.
fn capture_log(
    cmd: Command,
    stop: &AtomicBool,
    mut progress: impl FnMut(String),
) -> Result<String, String> {
    let mut tail = std::collections::VecDeque::<String>::new();
    let mut size = 0;
    let mut sent: Option<std::time::Instant> = None;
    let result = stream(
        cmd,
        stop,
        Duration::from_secs(120),
        2 * 1024 * 1024,
        |mut line| {
            const LIMIT: usize = 16384;
            if line.len() >= LIMIT {
                let mut end = LIMIT - 1;
                while !line.is_char_boundary(end) {
                    end -= 1;
                }
                line.truncate(end);
            }
            line.push('\n');
            size += line.len();
            tail.push_back(line);
            while size > LIMIT || tail.len() > 100 {
                size -= tail.pop_front().unwrap().len();
            }
            if sent.is_none_or(|t| t.elapsed() >= Duration::from_millis(100)) {
                progress(tail.iter().cloned().collect());
                sent = Some(std::time::Instant::now());
            }
        },
    );
    let mut message = tail.into_iter().collect::<String>();
    match result {
        Ok(status) => {
            message.push_str(&status);
            Ok(message)
        }
        Err(status) => {
            message.push_str(&status);
            Err(message)
        }
    }
}

fn stream(
    cmd: Command,
    stop: &AtomicBool,
    timeout: Duration,
    cap: usize,
    mut line: impl FnMut(String),
) -> Result<String, String> {
    let mut pending = Vec::new();
    let mut diagnostic = Vec::new();
    let mut total = 0usize;
    let status = run::process(cmd, Some(timeout), |out, err| {
        if stop.load(Ordering::Relaxed) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Captura detenida",
            ));
        }
        let mut received = 0;
        for (pipe, is_error) in [(out, false), (err, true)] {
            let n = run::available(pipe)?;
            if n > cap.saturating_sub(total) {
                return Err(io::Error::other(
                    "Captura detenida: límite de contenido alcanzado",
                ));
            }
            let mut bytes = vec![0; n];
            pipe.read_exact(&mut bytes)?;
            total += n;
            received += n;
            if total > cap {
                return Err(io::Error::other(
                    "Captura detenida: límite de contenido alcanzado",
                ));
            }
            if is_error {
                if diagnostic.len() + n > 64 * 1024 {
                    return Err(io::Error::other("Diagnóstico Logcat demasiado grande"));
                }
                diagnostic.extend(bytes);
            } else {
                pending.extend(bytes);
                while let Some(end) = pending.iter().position(|b| *b == b'\n') {
                    let bytes: Vec<_> = pending.drain(..=end).collect();
                    line(
                        String::from_utf8_lossy(&bytes)
                            .trim_end_matches(['\r', '\n'])
                            .to_owned(),
                    );
                }
                if pending.len() > 64 * 1024 {
                    return Err(io::Error::other("Línea de captura demasiado grande"));
                }
            }
        }
        Ok(received)
    });
    match status {
        Err(e) if e.kind() == io::ErrorKind::Interrupted => Ok("Logcat detenido".into()),
        Err(e) => Err(e.to_string()),
        Ok(status) if !status.success() || !diagnostic.is_empty() => Err(format!(
            "Captura · {status} · {}",
            String::from_utf8_lossy(&diagnostic)
                .chars()
                .take(512)
                .collect::<String>()
        )),
        Ok(_) => {
            if !pending.is_empty() {
                line(String::from_utf8_lossy(&pending).into_owned());
            }
            Ok("Captura finalizada".into())
        }
    }
}

#[cfg(all(test, unix))]
mod tests;
