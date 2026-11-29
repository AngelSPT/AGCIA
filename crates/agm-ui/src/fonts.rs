//! Fuentes embebidas (story 22, architecture §8.1, A10).
//!
//! Los bytes los aporta la app (`include_bytes!` de `crates/agm-app/assets/fonts/`); este módulo solo los registra en el
//! sistema de texto de GPUI y decide la familia del terminal:
//! - ANTES del primer frame: Space Grotesk 400/500 (`register_ui`; presupuesto +5 ms de NFR-1).
//! - DESPUÉS del primer frame, en un hilo de fondo y ANTES de abrir la primera PTY: Space Grotesk 700 y la Nerd Font
//!   (`register_mono`). Si la puerta A10 aprobó la Nerd Font (variante NL, sin ligaduras, S45), el terminal usa `JetBrainsMonoNL Nerd Font Mono`.
//! - Cualquier fallo (registro o familia no resoluble) = Cascadia Mono + aviso en el log; nunca un error.
use std::borrow::Cow;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Familia de respaldo del terminal (instalada con Windows 11).
pub const FALLBACK_MONO: &str = "Cascadia Mono";

/// Variable de entorno que fuerza el fallo del registro de fuentes (prueba del criterio «fallo forzado»).
pub const ENV_FORCE_FAIL: &str = "AGM_FONT_FAIL";
/// Variable de entorno de medición: `cascadia` o `nerd` fuerza la fuente del terminal (puerta A10, misma ruta).
pub const ENV_TERM_FONT: &str = "AGM_TERM_FONT";

/// Bytes de las fuentes (TTF estáticos), agrupados por momento de registro.
#[derive(Clone, Default)]
pub struct FontBytes {
    /// Antes del primer frame (Space Grotesk 400/500).
    pub ui_first: Vec<&'static [u8]>,
    /// Tras el primer frame (Space Grotesk 700).
    pub ui_late: Vec<&'static [u8]>,
    /// Fuente del terminal tras el primer frame (JetBrainsMonoNL Nerd Font Mono Regular+Bold).
    pub mono: Vec<&'static [u8]>,
}

/// Configuración de fuentes de la app.
#[derive(Clone)]
pub struct FontConfig {
    pub bytes: FontBytes,
    /// Decisión de la puerta A10: `true` = la Nerd Font es la fuente del terminal.
    pub terminal_nerd: bool,
    pub log: Arc<dyn Fn(String) + Send + Sync>,
}

static NERD_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Familia del terminal y del visor de código: la Nerd Font solo si se registró y la puerta la aprobó.
pub fn terminal_family() -> &'static str {
    if NERD_ACTIVE.load(Ordering::Acquire) {
        agm_theme::dark().fonts.mono
    } else {
        FALLBACK_MONO
    }
}

/// ¿Está activa la Nerd Font? Sin ella los glifos de icono (área de uso privado) no se pintan: el árbol y la paleta
/// usan el respaldo sin iconos de tipo.
pub fn nerd_active() -> bool {
    NERD_ACTIVE.load(Ordering::Acquire)
}

/// Familia de la interfaz (Space Grotesk) si se registró; si no, `None` y la UI usa la del sistema.
pub fn ui_family() -> &'static str {
    agm_theme::dark().fonts.ui
}

/// Alta de bytes en el sistema de texto (en producción `TextSystem::add_fonts`).
pub type Adder<'a> = &'a dyn Fn(Vec<Cow<'static, [u8]>>) -> Result<(), String>;
/// ¿Resuelve la familia en el sistema de texto?
pub type Probe<'a> = &'a dyn Fn(&str) -> bool;

fn add(adder: Adder, force_fail: bool, bytes: &[&'static [u8]]) -> Result<(), String> {
    if force_fail {
        return Err(format!("fallo forzado ({ENV_FORCE_FAIL}=1)"));
    }
    if bytes.is_empty() {
        return Ok(());
    }
    adder(bytes.iter().map(|b| Cow::Borrowed(*b)).collect())
}

/// Registra Space Grotesk 400/500 (antes del primer frame). Sin sondeo de familias (enumerarlas cuesta más que el
/// presupuesto de +5 ms): la comprobación de resolución se hace en `register_mono`, ya tras el primer frame.
pub fn register_ui(
    adder: Adder,
    bytes: &FontBytes,
    force_fail: bool,
    log: &dyn Fn(String),
) -> bool {
    match add(adder, force_fail, &bytes.ui_first) {
        Ok(()) => true,
        Err(e) => {
            log(format!(
                "aviso: no se pudo registrar {}: {e}; se usa la fuente del sistema",
                ui_family()
            ));
            false
        }
    }
}

/// Registra Space Grotesk 700 y la Nerd Font (tras el primer frame, antes de la primera PTY) y fija la familia del
/// terminal. `want_nerd` = decisión de la puerta A10. Devuelve la familia elegida.
pub fn register_mono(
    adder: Adder,
    probe: Probe,
    bytes: &FontBytes,
    want_nerd: bool,
    force_fail: bool,
    log: &dyn Fn(String),
) -> &'static str {
    let mut late = bytes.ui_late.clone();
    if want_nerd {
        late.extend(bytes.mono.iter().copied());
    }
    NERD_ACTIVE.store(false, Ordering::Release);
    if let Err(e) = add(adder, force_fail, &late) {
        log(format!("aviso: no se pudieron registrar las fuentes embebidas: {e}; el terminal usa {FALLBACK_MONO}"));
        return FALLBACK_MONO;
    }
    if !want_nerd {
        log(format!("fuente del terminal: {FALLBACK_MONO} (puerta A10)"));
        return FALLBACK_MONO;
    }
    if !probe(ui_family()) {
        log(format!(
            "aviso: {} registrada pero no resoluble; la UI usa la fuente del sistema",
            ui_family()
        ));
    }
    let nerd = agm_theme::dark().fonts.mono;
    if probe(nerd) {
        NERD_ACTIVE.store(true, Ordering::Release);
        log(format!("fuente del terminal: {nerd}"));
        nerd
    } else {
        log(format!(
            "aviso: {nerd} registrada pero no resoluble; el terminal usa {FALLBACK_MONO}"
        ));
        FALLBACK_MONO
    }
}

/// Resuelve la decisión efectiva: `AGM_TERM_FONT=cascadia|nerd` manda sobre la puerta (solo para medir).
pub fn want_nerd(gate: bool) -> bool {
    match std::env::var(ENV_TERM_FONT).as_deref() {
        Ok("cascadia") => false,
        Ok("nerd") => true,
        _ => gate,
    }
}

pub fn force_fail() -> bool {
    std::env::var(ENV_FORCE_FAIL)
        .map(|v| v == "1")
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static LOCK: Mutex<()> = Mutex::new(());
    static B: &[u8] = &[0, 1, 0, 0];

    fn bytes() -> FontBytes {
        FontBytes {
            ui_first: vec![B],
            ui_late: vec![B],
            mono: vec![B],
        }
    }

    #[test]
    fn registro_correcto_activa_la_nerd_font() {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let logs = Mutex::new(Vec::new());
        let log = |s: String| logs.lock().unwrap().push(s);
        let ok: Adder = &|v| {
            if v.is_empty() {
                Err("vacío".into())
            } else {
                Ok(())
            }
        };
        assert!(register_ui(ok, &bytes(), false, &log));
        assert_eq!(
            register_mono(ok, &|_| true, &bytes(), true, false, &log),
            agm_theme::dark().fonts.mono
        );
        assert_eq!(terminal_family(), agm_theme::dark().fonts.mono);
        assert!(logs.lock().unwrap().iter().all(|l| !l.starts_with("aviso")));
    }

    #[test]
    fn fallo_forzado_arranca_con_cascadia_y_avisa() {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let logs = Mutex::new(Vec::new());
        let log = |s: String| logs.lock().unwrap().push(s);
        let ok: Adder = &|_| Ok(());
        assert!(!register_ui(ok, &bytes(), true, &log));
        assert_eq!(
            register_mono(ok, &|_| true, &bytes(), true, true, &log),
            FALLBACK_MONO
        );
        assert_eq!(terminal_family(), FALLBACK_MONO);
        let l = logs.lock().unwrap();
        assert!(
            l.iter().filter(|s| s.starts_with("aviso")).count() >= 2,
            "{l:?}"
        );
    }

    #[test]
    fn error_del_sistema_de_texto_o_familia_irresoluble_dan_cascadia() {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let logs = Mutex::new(Vec::new());
        let log = |s: String| logs.lock().unwrap().push(s);
        let bad: Adder = &|_| Err("DirectWrite".into());
        assert_eq!(
            register_mono(bad, &|_| true, &bytes(), true, false, &log),
            FALLBACK_MONO
        );
        let ok: Adder = &|_| Ok(());
        assert_eq!(
            register_mono(ok, &|_| false, &bytes(), true, false, &log),
            FALLBACK_MONO
        );
        assert_eq!(terminal_family(), FALLBACK_MONO);
        assert_eq!(
            logs.lock()
                .unwrap()
                .iter()
                .filter(|s| s.starts_with("aviso"))
                .count(),
            3
        );
    }

    #[test]
    fn la_puerta_en_cascadia_no_registra_la_nerd_font() {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let n = Mutex::new(0usize);
        let counting: Adder = &|v| {
            *n.lock().unwrap() += v.len();
            Ok(())
        };
        assert_eq!(
            register_mono(counting, &|_| true, &bytes(), false, false, &|_| {}),
            FALLBACK_MONO
        );
        assert_eq!(*n.lock().unwrap(), 1); // solo ui_late
    }
}
