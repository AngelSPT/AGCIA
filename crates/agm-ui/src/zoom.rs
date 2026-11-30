//! Zoom de fuente (story 105, FR-84; S216, S288): tamaño único para terminal y editor/visor, 8–32 px, paso 1.
//!
//! El estado vive en un `AtomicU32` (lo leen el pintado del terminal y del visor en cada fotograma). Las medidas
//! derivadas son proporcionales al token por defecto (13 px): `línea = tamaño · línea_token / 13` (terminal 18/13, editor
//! 20/13). Cada cambio se persiste en `config.toml` (`font_px`) con el escritor coalescente (`ConfigWriter`), sin
//! temporizadores y sin E/S en el hilo de la UI.

use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;

use agm_core::settings::{ConfigWriter, SettingValue, FONT_PX_RANGE};

/// Tamaño por defecto (el token `text.terminal.size` / `text.base.size`) y valor de `reset()`.
pub const DEFAULT_PX: u32 = 13;
pub const MIN_PX: u32 = *FONT_PX_RANGE.start();
pub const MAX_PX: u32 = *FONT_PX_RANGE.end();

static SIZE: AtomicU32 = AtomicU32::new(DEFAULT_PX);
static WRITER: OnceLock<ConfigWriter> = OnceLock::new();

/// Tamaño actual en px (siempre dentro de 8–32).
pub fn size() -> u32 {
    SIZE.load(Ordering::Relaxed).clamp(MIN_PX, MAX_PX)
}

/// Factor respecto al token por defecto.
pub fn scale() -> f32 {
    size() as f32 / DEFAULT_PX as f32
}

/// Escala una medida del tema (definida a 13 px) al zoom actual.
pub fn scaled(v: f32) -> f32 {
    v * scale()
}

/// Altura de celda/línea para una línea de tema `line_token` (a 13 px): entera y nunca menor que 1 px.
pub fn line(line_token: f32) -> f32 {
    scaled(line_token).round().max(1.)
}

/// Arranque: fija el tamaño leído de `config.toml` (ya validado; fuera de rango se recorta) y el escritor de ajustes.
pub fn init(
    dir: Option<&Path>,
    font_px: Option<u32>,
    log: impl Fn(String) + Send + Sync + 'static,
) {
    if let Some(px) = font_px {
        SIZE.store(px.clamp(MIN_PX, MAX_PX), Ordering::Relaxed);
    }
    if let Some(d) = dir {
        let _ = WRITER.set(ConfigWriter::new(d, log));
    }
}

/// Fija el tamaño (recortado a 8–32). Devuelve `true` si cambió; persiste el cambio.
pub fn set(px: u32) -> bool {
    let px = px.clamp(MIN_PX, MAX_PX);
    if SIZE.swap(px, Ordering::Relaxed) == px {
        return false;
    }
    if let Some(w) = WRITER.get() {
        w.submit("font_px", SettingValue::Int(px as i64));
    }
    true
}

/// Sube o baja `delta` pasos. `true` si el tamaño cambió.
pub fn step(delta: i32) -> bool {
    let n = (size() as i32 + delta).clamp(MIN_PX as i32, MAX_PX as i32);
    set(n as u32)
}

/// Vuelve a 13 px.
pub fn reset() -> bool {
    set(DEFAULT_PX)
}

/// Espera a que `font_px` esté en disco (salida de la aplicación).
pub fn flush() {
    if let Some(w) = WRITER.get() {
        w.flush(std::time::Duration::from_secs(2));
    }
}

/// Tecla de zoom con Ctrl (sin Alt/Plataforma): `+`/`=` (cualquier layout), `-`, `0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoomKey {
    In,
    Out,
    Reset,
}

/// Clasifica una pulsación (`key`, `key_char`, Shift). Ctrl+Shift+0 no es zoom.
pub fn classify(key: &str, key_char: Option<&str>, shift: bool) -> Option<ZoomKey> {
    match key {
        "=" | "+" | "plus" | "add" => Some(ZoomKey::In),
        "-" | "minus" | "subtract" => Some(ZoomKey::Out),
        "0" if !shift => Some(ZoomKey::Reset),
        _ => match key_char {
            // layouts donde `+` o `-` no son la tecla física que reporta `key` (p. ej. ES: `+` es una tecla propia)
            Some("+") => Some(ZoomKey::In),
            Some("-") => Some(ZoomKey::Out),
            _ => None,
        },
    }
}

/// Aplica la tecla de zoom. `true` si cambió el tamaño.
pub fn apply(k: ZoomKey) -> bool {
    match k {
        ZoomKey::In => step(1),
        ZoomKey::Out => step(-1),
        ZoomKey::Reset => reset(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Un único test con estado: el estado es global.
    #[test]
    fn limites_pasos_y_reset() {
        reset();
        assert_eq!(size(), 13);
        for _ in 0..40 {
            step(1);
        }
        assert_eq!(size(), 32);
        assert!(!step(1), "ya en el máximo no cambia");
        for _ in 0..40 {
            step(-1);
        }
        assert_eq!(size(), 8);
        assert!(!step(-1));
        assert!(line(18.) >= 1. && line(20.) >= 1.);
        assert_eq!(line(18.), (8. * 18. / 13_f32).round());
        assert!(reset());
        assert_eq!(size(), 13);
        assert_eq!(line(18.), 18.);
        assert_eq!(line(20.), 20.);
        set(1000);
        assert_eq!(size(), 32);
        set(0);
        assert_eq!(size(), 8);
        reset();
    }

    #[test]
    fn clasifica_teclas() {
        assert_eq!(classify("=", Some("="), false), Some(ZoomKey::In));
        assert_eq!(classify("=", Some("+"), true), Some(ZoomKey::In));
        assert_eq!(classify("-", Some("-"), false), Some(ZoomKey::Out));
        assert_eq!(classify("0", Some("0"), false), Some(ZoomKey::Reset));
        assert_eq!(classify("0", Some(")"), true), None);
        assert_eq!(classify("a", Some("a"), false), None);
        assert_eq!(classify("1", Some("1"), false), None);
    }
}
