//! Arranque confirmado de un AVD en Windows. La reserva y el proceso sobreviven
//! al cierre del panel. Solo se consulta su estado durante una acción explícita.
use super::{parse_accel, parse_avds, parse_devices, probe::Windows, query, run};
use agm_core::tree::Root;
use agm_git::proc::command;
use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant},
};

struct Launch {
    name: String,
    process: Child,
}

static LAUNCH: Mutex<Option<Launch>> = Mutex::new(None);

/// Ejecutar en segundo plano. El único éxito es un arranque comprobado por ADB.
pub fn start_avd(root: &Root, name: &str, progress: impl FnMut(String)) -> Result<String, String> {
    let windows = Windows::current();
    start(
        &LAUNCH,
        windows.tool(root, "emulator/emulator.exe")?,
        windows.tool(root, "platform-tools/adb.exe")?,
        name,
        Duration::from_secs(120),
        Duration::from_secs(2),
        progress,
    )
}

fn tool(path: &Path) -> Command {
    let mut cmd = command(path);
    cmd.current_dir(path.parent().unwrap());
    cmd
}

fn start(
    slot: &Mutex<Option<Launch>>,
    emulator: PathBuf,
    adb: PathBuf,
    name: &str,
    timeout: Duration,
    interval: Duration,
    mut progress: impl FnMut(String),
) -> Result<String, String> {
    let mut launch = slot
        .try_lock()
        .map_err(|_| "Ya hay un arranque de AVD en curso")?;
    progress(format!(
        "Comprobando {name}, aceleración y dispositivos activos…"
    ));
    let exe = Ok(emulator.clone());
    if !query(&exe, "-list-avds", parse_avds)?
        .iter()
        .any(|avd| avd == name)
    {
        return Err(format!(
            "El perfil {name} ya no existe. Actualiza la lista de AVD"
        ));
    }
    query(&exe, "-accel-check", parse_accel).map_err(|e| format!(
        "Aceleración no disponible · {e}. Revisa la virtualización y la Plataforma de hipervisor de Windows"
    ))?;

    // Una petición posterior puede volver a comprobar el proceso tras vencer el
    // plazo. Nunca lo detenemos, ni siquiera si ADB deja de verlo.
    if let Some(previous) = launch.as_mut() {
        if previous
            .process
            .try_wait()
            .map_err(|e| e.to_string())?
            .is_some()
        {
            *launch = None;
        } else if previous.name != name {
            return Err(format!("Ya está en ejecución el AVD {}", previous.name));
        }
    }
    let initial = status(&adb, name, Instant::now() + Duration::from_secs(20))?;
    match initial {
        Status::Ready(serial) => return Ok(ready(name, &serial)),
        Status::Absent if launch.is_none() => {
            // Sin opciones de snapshot: se conserva Quick Boot cuando está disponible.
            let process = tool(&emulator)
                .args(["-avd", name, "-gpu", "auto", "-accel", "on"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("No se pudo iniciar {name} · {e}"))?;
            *launch = Some(Launch {
                name: name.into(),
                process,
            });
            progress(format!("Inicio solicitado para {name}"));
        }
        _ => {}
    }

    progress(format!("Esperando a que Android arranque en {name}…"));
    let end = Instant::now() + timeout;
    let mut detail = String::from("ADB aún no muestra el emulador");
    while Instant::now() < end {
        if let Some(child) = launch.as_mut() {
            if let Some(exit) = child.process.try_wait().map_err(|e| e.to_string())? {
                *launch = None;
                if !exit.success() {
                    return Err(format!("El emulador de {name} terminó antes de arrancar · {exit}. Revisa el perfil en Device Manager"));
                }
            }
        }
        detail = match status(&adb, name, end) {
            Ok(Status::Ready(serial)) => return Ok(ready(name, &serial)),
            Ok(Status::Absent) => "ADB aún no muestra el emulador".into(),
            Ok(Status::Waiting(why)) | Err(why) => why,
        };
        std::thread::sleep(interval.min(end.saturating_duration_since(Instant::now())));
    }
    Err(format!(
        "Tiempo de espera agotado para {name} · {detail}. Vuelve a comprobar el AVD"
    ))
}

fn ready(name: &str, serial: &str) -> String {
    format!("Android listo · {name} · {serial}")
}

enum Status {
    Absent,
    Waiting(String),
    Ready(String),
}

fn status(adb: &Path, name: &str, end: Instant) -> Result<Status, String> {
    let ask = |args: &[&str]| {
        if Instant::now() >= end {
            return Err("Tiempo agotado al consultar ADB".to_owned());
        }
        let mut cmd = tool(adb);
        cmd.args(args);
        run::capture(cmd).map_err(|e| format!("No se pudo consultar ADB · {e}"))
    };
    let mut other = None;
    for device in parse_devices(&ask(&["devices"])?)? {
        let serial = device.serial;
        if !serial.starts_with("emulator-") {
            continue;
        }
        // No confiar en el orden de ADB. Ante una serie sin identificar, se
        // continúa buscando el perfil entre las demás, sin lanzar otro AVD.
        let identified =
            ask(&["-s", &serial, "emu", "avd", "name"]).and_then(|text| avd_name(&text));
        let active = match identified {
            Err(e) => {
                other = Some(format!("No se pudo identificar {serial} · {e}"));
                continue;
            }
            Ok(active) => active,
        };
        if active != name {
            other = Some(format!("El AVD {active} ya está activo en {serial}"));
            continue;
        }
        if device.state != "device" {
            return Ok(Status::Waiting(format!("{serial} · {}", device.state)));
        }
        let boot = ask(&["-s", &serial, "shell", "getprop", "sys.boot_completed"])?;
        return Ok(if boot.trim() == "1" {
            Status::Ready(serial)
        } else {
            Status::Waiting(format!("Android aún no completó el arranque en {serial}"))
        });
    }
    match other {
        Some(reason) => Err(format!(
            "{reason}. Revisa los emuladores activos antes de iniciar {name}"
        )),
        None => Ok(Status::Absent),
    }
}

fn avd_name(text: &str) -> Result<String, String> {
    // adb emu en Windows puede terminar las líneas con CR CR LF.
    let mut lines = text
        .lines()
        .map(|s| s.trim_end_matches('\r'))
        .filter(|s| !s.is_empty());
    let name = lines.next().ok_or("Falta el nombre de AVD")?;
    if !matches!(lines.next(), None | Some("OK")) || lines.next().is_some() {
        return Err("Respuesta de emu avd name ilegible".into());
    }
    parse_avds(name)?;
    Ok(name.into())
}

#[test]
fn windows_adb_emu_double_carriage_return() {
    assert_eq!(
        avd_name("AGCIA_QA_190\r\r\nOK\r\r\n").unwrap(),
        "AGCIA_QA_190"
    );
    assert!(avd_name("AGCIA_QA_190\r\r\nKO\r\r\n").is_err());
    assert!(avd_name("AGCIA_QA_190\r\r\nOK\r\r\nextra\r\r\n").is_err());
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::script;
    use std::fs;
    use tempfile::TempDir;

    struct Fake {
        dir: TempDir,
        slot: Mutex<Option<Launch>>,
    }

    impl Fake {
        fn new() -> Self {
            let dir = tempfile::Builder::new()
                .prefix("SDK & $$ ")
                .tempdir()
                .unwrap();
            let emulator = dir.path().join("emulator.exe");
            let adb = dir.path().join("adb.exe");
            script(
                &emulator,
                r#"
case "$*" in
  -list-avds) printf 'Otro\nPixel_API_35\n';;
  -accel-check)
    if test -e disabled; then printf 'accel:\n1\nWHPX no disponible\naccel\n'
    else printf 'accel:\n0\nWHPX\naccel\n'; fi;;
  '-avd Pixel_API_35 -gpu auto -accel on')
    echo started >> launches
    test ! -e fail || exit 8
    for i in $(seq 1 200); do test -e quit && exit 0; sleep .01; done;;
  *) exit 17;;
esac"#,
            );
            script(
                &adb,
                r#"
echo "$*" >> calls
case "$*" in
  devices)
    test ! -e corrupt || exit 1
    printf 'List of devices attached\nPHONE\tdevice\n'
    if test -e other; then printf 'emulator-5554\tdevice\n'; fi
    if test -e target; then printf 'emulator-5556\t%s\n' "$(cat target)"; fi;;
  '-s emulator-5554 emu avd name') printf 'Otro\nOK\n';;
  '-s emulator-5556 emu avd name') printf 'Pixel_API_35\r\nOK\r\n';;
  '-s emulator-5554 shell getprop sys.boot_completed') echo 1;;
  '-s emulator-5556 shell getprop sys.boot_completed') cat boot;;
  *) exit 73;;
esac"#,
            );
            Self {
                dir,
                slot: Mutex::new(None),
            }
        }

        fn set(&self, file: &str, value: &str) {
            fs::write(self.dir.path().join(file), value).unwrap();
        }

        fn read(&self, file: &str) -> String {
            fs::read_to_string(self.dir.path().join(file)).unwrap_or_default()
        }

        fn run(&self, name: &str, progress: impl FnMut(String)) -> Result<String, String> {
            start(
                &self.slot,
                self.dir.path().join("emulator.exe"),
                self.dir.path().join("adb.exe"),
                name,
                Duration::from_millis(180),
                Duration::from_millis(15),
                progress,
            )
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            self.set("quit", "");
            if let Some(launch) = self.slot.get_mut().unwrap().as_mut() {
                let _ = launch.process.wait();
            }
        }
    }

    #[test]
    fn no_launch_when_preconditions_fail() {
        let f = Fake::new();
        assert!(f
            .run("Pixel_API_35; exit", |_| {})
            .unwrap_err()
            .contains("ya no existe"));
        f.set("disabled", "");
        assert!(f
            .run("Pixel_API_35", |_| {})
            .unwrap_err()
            .contains("WHPX no disponible"));
        fs::remove_file(f.dir.path().join("disabled")).unwrap();
        f.set("corrupt", "");
        assert!(f.run("Pixel_API_35", |_| {}).unwrap_err().contains("ADB"));
        fs::remove_file(f.dir.path().join("corrupt")).unwrap();
        f.set("other", "");
        assert!(f.run("Pixel_API_35", |_| {}).unwrap_err().contains("Otro"));
        assert!(f.read("launches").is_empty());
    }

    #[test]
    fn ready_requires_selected_name_device_and_boot_on_same_serial() {
        let f = Fake::new();
        f.set("other", "");
        f.set("target", "offline");
        f.set("boot", "1");
        assert!(f.run("Pixel_API_35", |_| {}).is_err());
        assert!(!f.read("calls").contains("getprop"));
        f.set("target", "device");
        f.set("boot", "0");
        assert!(f.run("Pixel_API_35", |_| {}).is_err());
        f.set("boot", "1\r\n");
        assert_eq!(
            f.run("Pixel_API_35", |_| {}).unwrap(),
            "Android listo · Pixel_API_35 · emulator-5556"
        );
        assert!(!f.read("calls").contains("-s emulator-5554 shell"));
        assert!(f.read("launches").is_empty());
    }

    #[test]
    fn timeout_preserves_process_and_retry_only_checks_status() {
        let f = Fake::new();
        let mut events = Vec::new();
        let error = f
            .run("Pixel_API_35", |message| {
                if message.starts_with("Inicio solicitado") {
                    assert!(f
                        .run("Pixel_API_35", |_| {})
                        .unwrap_err()
                        .contains("en curso"));
                }
                events.push(message);
            })
            .unwrap_err();
        assert!(error.contains("Tiempo de espera agotado"), "{error}");
        assert!(
            matches!(events.as_slice(), [_, request, waiting] if request.contains("Inicio solicitado") && waiting.contains("Esperando")),
            "{events:?}"
        );
        assert!(f
            .slot
            .lock()
            .unwrap()
            .as_mut()
            .unwrap()
            .process
            .try_wait()
            .unwrap()
            .is_none());
        f.run("Pixel_API_35", |message| {
            if message.starts_with("Esperando") {
                f.set("target", "device");
                f.set("boot", "1");
            }
        })
        .unwrap();
        assert_eq!(f.read("launches"), "started\n");
    }

    #[test]
    fn failed_process_releases_reservation() {
        let f = Fake::new();
        f.set("fail", "");
        let error = f.run("Pixel_API_35", |_| {}).unwrap_err();
        assert!(error.contains("terminó"), "{error}");
        assert!(f.slot.lock().unwrap().is_none());
        fs::remove_file(f.dir.path().join("fail")).unwrap();
        f.run("Pixel_API_35", |message| {
            if message.starts_with("Inicio solicitado") {
                f.set("target", "device");
                f.set("boot", "1");
            }
        })
        .unwrap();
        assert_eq!(f.read("launches"), "started\nstarted\n");
    }
}
