//! Movimiento bajo demanda en la UI (story 24, FR-22, architecture §8.1). La lógica pura (`Motion`: inicio, duración,
//! curva; tope de 150 ms; 0 con «reducir animaciones»; contador de wakeups) está en `agm_core::motion`; aquí van el
//! pegamento con GPUI y la lectura de `SPI_GETCLIENTAREAANIMATION` de Windows (releída en `WM_SETTINGCHANGE`).
//!
//! Regla de uso: una vista con un `Motion` activo llama a [`next_frame`] al pintar y, al terminar, no llama a nada:
//! no hay temporizadores periódicos, spinners ni pulsos, y en reposo el número de wakeups no crece.
use gpui::{Hsla, Window};

pub use agm_core::motion::Motion;

/// Pide el siguiente frame para seguir animando (y lo cuenta: el diagnóstico de reposo exige ~0 wakeups).
pub fn next_frame(window: &Window) {
    agm_core::motion::count_wakeup();
    window.request_animation_frame();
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
