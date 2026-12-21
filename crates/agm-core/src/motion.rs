//! Movimiento bajo demanda (story 24, FR-22, architecture §8.1, S35).
//!
//! Un [`Motion`] por elemento anima un escalar 0..1 hacia un destino con inicio, duración y curva. Mientras `active(now)`
//! la vista pide el siguiente frame (`request_animation_frame`); al terminar no pide ninguno y el `VSyncProvider` bajo
//! demanda vuelve a dormir. No hay temporizadores periódicos, spinners ni pulsos. La duración nunca pasa de [`MAX_MS`]
//! (tope del PRD) y vale 0 cuando Windows pide reducir animaciones (`SPI_GETCLIENTAREAANIMATION`, ver `agm-ui::motion`).
//!
//! Los contadores globales son diagnóstico: `wakeups()` cuenta los frames pedidos por movimiento y debe quedar en ~0
//! en reposo (`AGM_STATS=1` lo escribe junto a los renders).
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

/// Tope de cualquier duración (PRD: microinteracciones ≤ 150 ms).
pub const MAX_MS: u32 = 150;

static REDUCE: AtomicBool = AtomicBool::new(false);
static WAKEUPS: AtomicU64 = AtomicU64::new(0);

/// «Reducir animaciones» activo (lo fija la capa de UI al arrancar y en `WM_SETTINGCHANGE`).
pub fn reduce() -> bool {
    REDUCE.load(Ordering::Relaxed)
}
pub fn set_reduce(on: bool) {
    REDUCE.store(on, Ordering::Relaxed);
}
/// Anota un frame pedido por un movimiento.
pub fn count_wakeup() {
    WAKEUPS.fetch_add(1, Ordering::Relaxed);
}
/// Frames pedidos por movimientos desde el arranque.
pub fn wakeups() -> u64 {
    WAKEUPS.load(Ordering::Relaxed)
}

/// Duración efectiva: 0 con «reducir animaciones»; si no, `ms` acotado a [`MAX_MS`].
pub fn effective_ms(ms: u32, reduce: bool) -> u32 {
    if reduce {
        0
    } else {
        ms.min(MAX_MS)
    }
}

/// Curva bézier cúbica `(x1, y1, x2, y2)` de CSS evaluada en `x` (0..1): resuelve `x(t) = x` por bisección.
pub fn ease(curve: (f32, f32, f32, f32), x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if x == 0.0 || x == 1.0 {
        return x;
    }
    let (x1, y1, x2, y2) = curve;
    let b = |t: f32, a: f32, c: f32| {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * c + t * t * t
    };
    let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if b(mid, x1, x2) < x {
            lo = mid
        } else {
            hi = mid
        }
    }
    b((lo + hi) / 2.0, y1, y2)
}

/// Animación de un escalar hacia un destino. En reposo `value` es el destino y `active` es falso.
#[derive(Clone, Copy, Debug)]
pub struct Motion {
    from: f32,
    to: f32,
    start: Option<Instant>,
    dur_ms: u32,
    curve: (f32, f32, f32, f32),
}

impl Motion {
    /// En reposo en `value`, con la curva dada (la del tema: `Theme::motion.ease_out`).
    pub fn new(value: f32, curve: (f32, f32, f32, f32)) -> Self {
        Motion {
            from: value,
            to: value,
            start: None,
            dur_ms: 0,
            curve,
        }
    }

    /// Valor en `now` (0..1 si se anima entre 0 y 1).
    pub fn value(&self, now: Instant) -> f32 {
        let Some(s) = self.start else { return self.to };
        if self.dur_ms == 0 {
            return self.to;
        }
        let x = now.saturating_duration_since(s).as_secs_f32() * 1000.0 / self.dur_ms as f32;
        if x >= 1.0 {
            self.to
        } else {
            self.from + (self.to - self.from) * ease(self.curve, x)
        }
    }

    /// ¿Queda animación por dibujar en `now`? Falso al terminar: la vista deja de pedir frames.
    pub fn active(&self, now: Instant) -> bool {
        match self.start {
            Some(s) if self.dur_ms > 0 => {
                now.saturating_duration_since(s).as_millis() < self.dur_ms as u128
            }
            _ => false,
        }
    }

    pub fn target(&self) -> f32 {
        self.to
    }

    /// Duración de la animación en curso o la última (ms).
    pub fn duration_ms(&self) -> u32 {
        self.dur_ms
    }

    /// Anima desde el valor actual hacia `to` en `ms` (acotado a [`MAX_MS`]; 0 con «reducir animaciones»).
    pub fn retarget(&mut self, to: f32, now: Instant, ms: u32) {
        self.retarget_with(to, now, ms, reduce());
    }

    /// Como [`Motion::retarget`] con el indicador de «reducir animaciones» explícito (tests).
    pub fn retarget_with(&mut self, to: f32, now: Instant, ms: u32, reduce: bool) {
        let dur = effective_ms(ms, reduce);
        if (to - self.to).abs() < f32::EPSILON && (dur > 0 || self.dur_ms == 0) {
            return;
        }
        let cur = self.value(now);
        self.from = cur;
        self.to = to;
        if dur == 0 || (cur - to).abs() < f32::EPSILON {
            self.start = None;
            self.dur_ms = 0;
            self.from = to;
        } else {
            self.start = Some(now);
            self.dur_ms = dur;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const EASE_OUT: (f32, f32, f32, f32) = (0.0, 0.0, 0.2, 1.0);

    #[test]
    fn con_reducir_animaciones_toda_duracion_es_cero() {
        for ms in [0, 90, 150, 400] {
            assert_eq!(effective_ms(ms, true), 0);
        }
        let t0 = Instant::now();
        let mut m = Motion::new(0.0, EASE_OUT);
        m.retarget_with(1.0, t0, 150, true);
        assert_eq!(m.duration_ms(), 0);
        assert!(!m.active(t0));
        assert_eq!(m.value(t0), 1.0, "salta al destino sin pasos intermedios");
    }

    #[test]
    fn la_duracion_nunca_pasa_de_150_ms() {
        assert_eq!(effective_ms(90, false), 90);
        assert_eq!(effective_ms(150, false), 150);
        assert_eq!(effective_ms(1000, false), MAX_MS);
        let t0 = Instant::now();
        let mut m = Motion::new(0.0, EASE_OUT);
        m.retarget_with(1.0, t0, 5000, false);
        assert_eq!(m.duration_ms(), MAX_MS);
    }

    #[test]
    fn anima_y_termina_sin_pedir_mas_frames() {
        let t0 = Instant::now();
        let mut m = Motion::new(0.0, EASE_OUT);
        assert!(!m.active(t0), "en reposo no hay frames pedidos");
        m.retarget_with(1.0, t0, 90, false);
        assert!(m.active(t0));
        let mid = m.value(t0 + Duration::from_millis(30));
        assert!(mid > 0.0 && mid < 1.0);
        assert!(m.active(t0 + Duration::from_millis(89)));
        assert!(!m.active(t0 + Duration::from_millis(90)));
        assert_eq!(m.value(t0 + Duration::from_millis(500)), 1.0);
        assert!(!m.active(t0 + Duration::from_secs(60)));
    }

    #[test]
    fn ease_out_es_monotona_y_llega_a_los_extremos() {
        assert!(ease(EASE_OUT, 0.0).abs() < 1e-3);
        assert!((ease(EASE_OUT, 1.0) - 1.0).abs() < 1e-3);
        let mut prev = 0.0;
        for i in 1..=20 {
            let v = ease(EASE_OUT, i as f32 / 20.0);
            assert!(v >= prev - 1e-4);
            prev = v;
        }
        assert!(ease(EASE_OUT, 0.5) > 0.5, "ease-out arranca rápido");
    }

    #[test]
    fn cambiar_de_destino_a_mitad_parte_del_valor_actual() {
        let t0 = Instant::now();
        let mut m = Motion::new(0.0, EASE_OUT);
        m.retarget_with(1.0, t0, 150, false);
        let t1 = t0 + Duration::from_millis(40);
        let v = m.value(t1);
        m.retarget_with(0.0, t1, 150, false);
        assert!((m.value(t1) - v).abs() < 1e-4, "sin salto al invertir");
        assert!(m.active(t1));
    }

    #[test]
    fn retargetear_al_mismo_destino_en_reposo_no_anima() {
        let t0 = Instant::now();
        let mut m = Motion::new(1.0, EASE_OUT);
        m.retarget_with(1.0, t0, 150, false);
        assert!(!m.active(t0));
    }

    #[test]
    fn repetir_el_destino_no_reinicia_y_reducir_movimiento_lo_completa() {
        let t0 = Instant::now();
        let mut m = Motion::new(0.0, EASE_OUT);
        m.retarget_with(1.0, t0, 100, false);
        let t1 = t0 + Duration::from_millis(40);
        m.retarget_with(1.0, t1, 100, false);
        assert!(!m.active(t0 + Duration::from_millis(100)));
        m.retarget_with(1.0, t1, 100, true);
        assert_eq!(m.value(t1), 1.0);
        assert!(!m.active(t1));
    }
}
