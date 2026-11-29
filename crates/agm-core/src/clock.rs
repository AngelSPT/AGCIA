//! Reloj y hora local absoluta para el panel (S35: «trabajando desde 18:42», sin contadores). `now_ms` es el reloj del modelo
//! (`SessionBook` recibe siempre `now`); `hhmm`/`hhmmss` pasan una marca de tiempo (ms de época) a la hora local del equipo.
use std::time::{SystemTime, UNIX_EPOCH};

/// Milisegundos desde la época Unix.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Segundos del día (0..86400) de `ms` con un desfase local de `offset_min` minutos respecto a UTC (puro y testeable).
pub fn secs_of_day(ms: u64, offset_min: i64) -> u32 {
    let s = (ms / 1000) as i64 + offset_min * 60;
    s.rem_euclid(86_400) as u32
}

fn fmt(ms: u64, offset_min: i64, seconds: bool) -> String {
    let d = secs_of_day(ms, offset_min);
    let (h, m, s) = (d / 3600, d % 3600 / 60, d % 60);
    if seconds {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{h:02}:{m:02}")
    }
}

/// Desfase local (minutos) en el instante `ms`. En Windows lo da el sistema (con horario de verano); en Linux, UTC salvo que
/// `AGM_TZ_OFFSET_MIN` diga otra cosa (solo pruebas).
pub fn local_offset_min(ms: u64) -> i64 {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
        use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
        let ticks = (ms + 11_644_473_600_000) * 10_000;
        let ft = FILETIME {
            dwLowDateTime: ticks as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
        // SAFETY: estructuras locales válidas; la API solo las rellena.
        unsafe {
            if FileTimeToSystemTime(&ft, &mut utc).is_ok()
                && SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_ok()
            {
                let l = local.wHour as i64 * 60 + local.wMinute as i64;
                let u = utc.wHour as i64 * 60 + utc.wMinute as i64;
                let mut d = l - u;
                if d > 12 * 60 {
                    d -= 24 * 60;
                } else if d < -12 * 60 {
                    d += 24 * 60;
                }
                return d;
            }
        }
        0
    }
    #[cfg(not(windows))]
    {
        let _ = ms;
        std::env::var("AGM_TZ_OFFSET_MIN")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    }
}

/// «18:42» en hora local.
pub fn hhmm(ms: u64) -> String {
    fmt(ms, local_offset_min(ms), false)
}

/// «18:42:07» en hora local.
pub fn hhmmss(ms: u64) -> String {
    fmt(ms, local_offset_min(ms), true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hora_absoluta_con_desfase() {
        // 2026-11-22 23:51:07 UTC
        let ms = 1_795_391_467_000;
        assert_eq!(fmt(ms, 0, false), "23:51");
        assert_eq!(fmt(ms, 0, true), "23:51:07");
        assert_eq!(fmt(ms, -180, false), "20:51");
        assert_eq!(fmt(ms, 120, false), "01:51", "cruza la medianoche");
        assert_eq!(fmt(0, -60, true), "23:00:00");
        assert!(now_ms() > 1_700_000_000_000);
    }
}
