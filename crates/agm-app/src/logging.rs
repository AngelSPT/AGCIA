//! Log a fichero en `%LOCALAPPDATA%\agm\logs\agm.log` (el exe es de subsistema Windows: no hay consola).
//! Fuera de Windows usa `$XDG_STATE_HOME`/`~/.local/state` solo para poder compilar en WSL.
#[macro_export]
macro_rules! log {
    ($($a:tt)*) => { $crate::logging::write(format_args!($($a)*)) };
}
use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;

static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();

fn log_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("agm").join("logs"))
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/state/agm/logs"))
    }
}

pub fn init() {
    PATH.get_or_init(|| {
        let d = log_dir()?;
        std::fs::create_dir_all(&d).ok()?;
        let p = d.join("agm.log");
        // Rotación simple: si supera 1 MB, se conserva el anterior como agm.log.1
        if std::fs::metadata(&p)
            .map(|m| m.len() > 1_000_000)
            .unwrap_or(false)
        {
            let _ = std::fs::rename(&p, d.join("agm.log.1"));
        }
        Some(p)
    });
    log!("--- AGCIA {} ---", env!("CARGO_PKG_VERSION"));
}

/// Ruta de `agm.log` (story 111: «Diagnóstico»); `None` si no hay carpeta de logs.
pub fn path() -> Option<PathBuf> {
    PATH.get().cloned().flatten()
}

pub fn write(line: std::fmt::Arguments) {
    if let Some(Some(p)) = PATH.get() {
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
        {
            let ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            // Una sola escritura: `writeln!` sobre un File hace varias y, con paneles abriéndose en hilos, las líneas se entremezclaban.
            let _ = f.write_all(format!("[{ms}] {line}\n").as_bytes());
        }
    }
}
