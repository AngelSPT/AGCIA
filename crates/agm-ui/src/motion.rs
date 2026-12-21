//! Movimiento bajo demanda en la UI (story 24, FR-22, architecture §8.1). La lógica pura (`Motion`: inicio, duración,
//! curva; tope de 150 ms; 0 con «reducir animaciones»; contador de wakeups) está en `agm_core::motion`; aquí van el
//! pegamento con GPUI y la lectura de `SPI_GETCLIENTAREAANIMATION` de Windows (releída en `WM_SETTINGCHANGE`).
//!
//! Regla de uso: una vista con un `Motion` activo llama a [`next_frame`] al pintar y, al terminar, no llama a nada:
//! no hay temporizadores periódicos, spinners ni pulsos, y en reposo el número de wakeups no crece.
use gpui::{Hsla, Window};
use std::time::Instant;

pub use agm_core::motion::Motion;

/// Pide el siguiente frame para seguir animando (y lo cuenta: el diagnóstico de reposo exige ~0 wakeups).
pub fn next_frame(window: &Window) {
    if agm_core::motion::reduce() {
        return;
    }
    agm_core::motion::count_wakeup();
    window.request_animation_frame();
}

/// Crea un [`Motion`] de entrada (`0.0 -> 1.0`) con la duración rápida y curva `ease_out` del tema.
pub fn entrance_motion(t: &agm_theme::Theme) -> Motion {
    let mut m = Motion::new(0.0, t.motion.ease_out);
    m.retarget(1.0, Instant::now(), t.motion.fast_ms);
    m
}

/// Muestrea `m` en `now` y devuelve `(valor_acotado, sigue_activo)`.
pub fn sample_at(m: &Motion, now: Instant) -> (f32, bool) {
    (m.value(now).clamp(0.0, 1.0), m.active(now))
}

/// Muestrea `m` en el instante actual, pide el siguiente frame solo mientras siga activo y devuelve `0.0..=1.0`.
pub fn step(m: &mut Motion, window: &Window) -> f32 {
    let now = Instant::now();
    if agm_core::motion::reduce() {
        m.retarget_with(m.target(), now, 0, true);
    }
    let (v, active) = sample_at(m, now);
    if active {
        next_frame(window);
    }
    v
}

/// Conserva las selecciones que todavía están saliendo. Una inversión retoma el valor visible de la misma clave.
pub(crate) struct Selection<K> {
    entries: Vec<(K, Motion, f32)>,
    initialized: bool,
}

impl<K: Clone + PartialEq> Selection<K> {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            initialized: false,
        }
    }

    pub fn update(&mut self, selected: Option<&K>, t: &agm_theme::Theme, window: &Window) {
        if self.advance(
            selected,
            &t.motion,
            Instant::now(),
            agm_core::motion::reduce(),
        ) {
            next_frame(window);
        }
    }

    fn advance(
        &mut self,
        selected: Option<&K>,
        timing: &agm_theme::Motion,
        now: Instant,
        reduce: bool,
    ) -> bool {
        let mut found = false;
        let mut active = false;
        let duration = if self.initialized { timing.fast_ms } else { 0 };
        self.entries.retain_mut(|(key, motion, level)| {
            let on = Some(&*key) == selected;
            found |= on;
            motion.retarget_with(f32::from(on), now, duration, reduce);
            *level = motion.value(now);
            active |= motion.active(now);
            on || *level > 0.0
        });
        if let Some(key) = selected.filter(|_| !found) {
            let mut motion = Motion::new(0.0, timing.ease_out);
            motion.retarget_with(1.0, now, duration, reduce);
            active |= motion.active(now);
            self.entries.push((key.clone(), motion, motion.value(now)));
        }
        self.initialized = true;
        active
    }

    pub fn level(&self, matches: impl Fn(&K) -> bool) -> f32 {
        self.entries
            .iter()
            .find(|(key, _, _)| matches(key))
            .map_or(0.0, |(_, _, level)| *level)
    }
}

/// Opacidad de entrada desde `floor` hasta `1.0` según `v` (`0.0..=1.0`).
pub fn reveal_opacity(v: f32, floor: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    let floor = floor.clamp(0.0, 1.0);
    (floor + (1.0 - floor) * v).clamp(0.0, 1.0)
}

/// Desplazamiento sutil de entrada desde `-dist` hasta `0.0` según `v` (`0.0..=1.0`).
pub fn slide_offset(v: f32, dist: f32) -> f32 {
    -dist * (1.0 - v.clamp(0.0, 1.0))
}

/// `a` hacia `b` en la proporción `v` (0..1), para animar fondos y bordes.
pub fn mix(a: Hsla, b: Hsla, v: f32) -> Hsla {
    a.blend(b.opacity(v.clamp(0.0, 1.0)))
}

/// Lee el ajuste del sistema y, en Windows, engancha la ventana para releerlo en `WM_SETTINGCHANGE`. Se llama una vez
/// que existe la ventana.
pub(crate) fn watch_system_setting() {
    #[cfg(windows)]
    sys::hook_windows();
}

/// Lee `SPI_GETCLIENTAREAANIMATION` antes de abrir la ventana (la primera animación ya respeta el ajuste).
pub(crate) fn read_system_setting() {
    #[cfg(windows)]
    agm_core::motion::set_reduce(sys::reduce_requested());
}

#[cfg(windows)]
mod sys {
    use std::sync::atomic::{AtomicIsize, Ordering};
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, EnumThreadWindows, IsWindowVisible, SetWindowLongPtrW,
        SystemParametersInfoW, GWLP_WNDPROC, SPI_GETCLIENTAREAANIMATION,
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WM_SETTINGCHANGE, WNDPROC,
    };

    static OLD: AtomicIsize = AtomicIsize::new(0);

    /// «Mostrar animaciones en Windows» desactivado = el usuario pide reducir animaciones.
    pub fn reduce_requested() -> bool {
        let mut on = BOOL(1);
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some(&mut on as *mut BOOL as *mut _),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        };
        ok.is_ok() && !on.as_bool()
    }

    unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if msg == WM_SETTINGCHANGE {
            agm_core::motion::set_reduce(reduce_requested());
        }
        let old: WNDPROC =
            unsafe { std::mem::transmute::<isize, WNDPROC>(OLD.load(Ordering::Relaxed)) };
        unsafe { CallWindowProcW(old, hwnd, msg, wp, lp) }
    }

    unsafe extern "system" fn each(hwnd: HWND, _: LPARAM) -> BOOL {
        if OLD.load(Ordering::Relaxed) == 0 && unsafe { IsWindowVisible(hwnd) }.as_bool() {
            let prev = unsafe {
                SetWindowLongPtrW(hwnd, GWLP_WNDPROC, proc as *const () as usize as isize)
            };
            OLD.store(prev, Ordering::Relaxed);
        }
        BOOL(1)
    }

    /// Subclasa la ventana principal del hilo de UI (una sola vez) para ver `WM_SETTINGCHANGE`.
    pub fn hook_windows() {
        unsafe {
            let _ = EnumThreadWindows(GetCurrentThreadId(), Some(each), LPARAM(0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn entrance_motion_inicia_y_termina_sin_wakeups_en_reposo() {
        let t = &agm_theme::DARK;
        agm_core::motion::set_reduce(false);
        let t0 = Instant::now();
        let mut m = Motion::new(0.0, t.motion.ease_out);
        m.retarget_with(1.0, t0, t.motion.fast_ms, false);

        let (v0, a0) = sample_at(&m, t0);
        assert!((0.0..0.1).contains(&v0));
        assert!(a0);

        let (vmid, amid) = sample_at(
            &m,
            t0 + Duration::from_millis(u64::from(t.motion.fast_ms / 2)),
        );
        assert!(vmid > 0.0 && vmid < 1.0);
        assert!(amid);

        let (v1, a1) = sample_at(&m, t0 + Duration::from_millis(u64::from(t.motion.fast_ms)));
        assert_eq!(v1, 1.0);
        assert!(!a1, "al terminar la duración no pide más frames");

        let (v_idle, a_idle) = sample_at(&m, t0 + Duration::from_secs(10));
        assert_eq!(v_idle, 1.0);
        assert!(!a_idle);
    }

    #[test]
    fn reduce_motion_salta_a_uno_inmediato_con_cero_wakeups() {
        struct Restore;
        impl Drop for Restore {
            fn drop(&mut self) {
                agm_core::motion::set_reduce(false);
            }
        }
        let t = &agm_theme::DARK;
        let w0 = agm_core::motion::wakeups();
        let (m, v, active) = {
            let _restore = Restore;
            agm_core::motion::set_reduce(true);
            let m = entrance_motion(t);
            let (v, active) = sample_at(&m, Instant::now());
            (m, v, active)
        };
        let w1 = agm_core::motion::wakeups();
        assert_eq!(m.duration_ms(), 0);
        assert_eq!(v, 1.0);
        assert!(!active);
        assert_eq!(w0, w1, "0 wakeups cuando reducir animaciones está activo");
    }

    #[test]
    fn reveal_opacity_y_slide_offset_interpolan_y_acotan() {
        assert!((reveal_opacity(0.0, 0.78) - 0.78).abs() < 1e-6);
        assert!((reveal_opacity(0.5, 0.78) - 0.89).abs() < 1e-6);
        assert!((reveal_opacity(1.0, 0.78) - 1.0).abs() < 1e-6);
        assert!((reveal_opacity(-0.5, 0.78) - 0.78).abs() < 1e-6);
        assert!((reveal_opacity(1.5, 0.78) - 1.0).abs() < 1e-6);

        assert!((slide_offset(0.0, 8.0) + 8.0).abs() < 1e-6);
        assert!((slide_offset(0.5, 8.0) + 4.0).abs() < 1e-6);
        assert!(slide_offset(1.0, 8.0).abs() < 1e-6);
        assert!((slide_offset(-1.0, 4.0) + 4.0).abs() < 1e-6);
        assert!(slide_offset(2.0, 4.0).abs() < 1e-6);
    }

    #[test]
    fn cambiar_la_seleccion_durante_la_transicion_conserva_el_valor_visible() {
        let mut selection = Selection::new();
        let t0 = Instant::now();
        let timing = &agm_theme::DARK.motion;
        assert!(!selection.advance(Some(&"A"), timing, t0, false));
        assert!(selection.advance(Some(&"B"), timing, t0, false));

        let mid = t0 + Duration::from_millis(u64::from(timing.fast_ms / 2));
        assert!(selection.advance(Some(&"B"), timing, mid, false));
        let a = selection.level(|key| *key == "A");
        let b = selection.level(|key| *key == "B");
        assert!(a > 0.0 && b > 0.0);
        assert!(selection.advance(Some(&"A"), timing, mid, false));
        assert_eq!(selection.level(|key| *key == "A"), a);
        assert_eq!(selection.level(|key| *key == "B"), b);

        let end = mid + Duration::from_millis(u64::from(timing.fast_ms));
        assert!(!selection.advance(Some(&"A"), timing, end, false));
        assert_eq!(selection.level(|key| *key == "A"), 1.0);
        assert_eq!(selection.entries.len(), 1);
    }

    #[test]
    fn reducir_movimiento_completa_la_seleccion_en_curso() {
        let mut selection = Selection::new();
        let now = Instant::now();
        let timing = &agm_theme::DARK.motion;
        assert!(!selection.advance(Some(&1), timing, now, false));
        assert!(selection.advance(Some(&2), timing, now, false));
        assert!(!selection.advance(Some(&2), timing, now, true));
        assert_eq!(selection.level(|id| *id == 2), 1.0);
        assert_eq!(selection.entries.len(), 1);
        assert!(!selection.advance(Some(&2), timing, now, false));
    }
}
