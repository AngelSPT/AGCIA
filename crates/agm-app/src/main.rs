#![cfg_attr(windows, windows_subsystem = "windows")]
//! agm-app: arranque que une core y ui. Ventana + primer frame, sin PTY (story 03).
//!
//! Medición: con `AGM_STATS=1` (o `--ready-file <ruta>`) se escribe un JSON con
//! `first_frame_ms` etc. (formato que lee `bench/startup.ps1 -ReadyFile`).
//! `--ready-file` implica medir; `AGM_STATS=1` sin ruta solo lo deja en el log.
#[macro_use]
mod logging;

use std::path::PathBuf;
use std::time::Instant;

/// ms transcurridos desde la creación del proceso (CreateProcess), vía GetProcessTimes.
#[cfg(windows)]
fn since_process_creation_ms() -> f64 {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    unsafe {
        let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        let _ = GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u);
        let now = GetSystemTimePreciseAsFileTime();
        let t = |f: FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64;
        (t(now) - t(c)) / 10_000.
    }
}
#[cfg(not(windows))]
fn since_process_creation_ms() -> f64 {
    0.
}

fn main() {
    let t_main = Instant::now();
    logging::init();
    let mut ready_file: Option<PathBuf> = None;
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        if a == "--ready-file" {
            ready_file = it.next().map(PathBuf::from);
        }
    }
    let stats = std::env::var("AGM_STATS").map(|v| v == "1").unwrap_or(false) || ready_file.is_some();
    // Desfase CreateProcess -> main(): ahora - tiempo de proceso - tiempo desde main.
    let cp_to_main = since_process_creation_ms() - t_main.elapsed().as_secs_f64() * 1000.;
    log!("arranque: main() a {cp_to_main:.1} ms de CreateProcess");

    agm_ui::run(agm_ui::UiOptions {
        title: "agm".into(),
        t_main,
        on_stats: if stats { Some(Box::new(|n| log!("stats renders={n}"))) } else { None },
        on_first_frame: Box::new(move |m| {
            let from_cp = cp_to_main + m.first_frame_ms;
            log!("primer frame: {:.1} ms desde main, {from_cp:.1} ms desde CreateProcess", m.first_frame_ms);
            if !stats {
                return;
            }
            let json = format!(
                "{{\"samples\":[{from_cp:.2}],\"first_frame_ms\":[{:.2}],\"first_frame_from_cp_ms\":[{from_cp:.2}],\"window_created_ms\":[{:.2}],\"first_render_ms\":[{:.2}],\"cp_to_main_ms\":[{cp_to_main:.2}]}}",
                m.first_frame_ms, m.window_created_ms, m.first_render_ms
            );
            if let Some(p) = &ready_file {
                let tmp = p.with_extension("tmp");
                if std::fs::write(&tmp, &json).is_ok() {
                    let _ = std::fs::rename(&tmp, p);
                }
            }
            log!("stats {json}");
        }),
    });
    log!("salida limpia");
}
