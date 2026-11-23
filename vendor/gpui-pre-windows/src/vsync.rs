use std::{
    sync::{Condvar, LazyLock, Mutex},
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use gpui::FrameRequestSource;
use gpui_util::ResultExt;
use windows::Win32::{
    Foundation::HWND,
    Graphics::Dwm::{DWM_TIMING_INFO, DwmFlush, DwmGetCompositionTimingInfo},
    System::Performance::QueryPerformanceFrequency,
};

static QPC_TICKS_PER_SECOND: LazyLock<u64> = LazyLock::new(|| {
    let mut frequency = 0;
    // On systems that run Windows XP or later, the function will always succeed and
    // will thus never return zero.
    unsafe { QueryPerformanceFrequency(&mut frequency).unwrap() };
    frequency as u64
});

const VSYNC_INTERVAL_THRESHOLD: Duration = Duration::from_millis(1);
const DEFAULT_VSYNC_INTERVAL: Duration = Duration::from_micros(16_666); // ~60Hz

/// AGM PATCH (S21): puerta de demanda de frames para el hilo `VSyncProvider`.
///
/// Upstream el hilo hace `DwmFlush` + `RedrawWindow(RDW_INVALIDATE)` a cada vsync (~165 Hz)
/// aunque GPUI no tenga nada que dibujar, lo que cuesta ~1 % de un nucleo en reposo.
/// Ahora el hilo se bloquea aqui hasta que GPUI avisa de demanda (`frame_waker` /
/// `schedule_frame` de `PlatformWindow`, o un draw reentrante diferido).
pub(crate) struct VsyncGate {
    demand: Mutex<bool>,
    cv: Condvar,
}

impl VsyncGate {
    /// Hay demanda de frame: despierta al hilo vsync (barato; se llama desde el hilo de UI).
    pub(crate) fn wake(&self) {
        let mut d = self.demand.lock().unwrap_or_else(|e| e.into_inner());
        if !*d {
            *d = true;
            self.cv.notify_one();
        }
    }

    /// Espera demanda hasta `timeout`. Devuelve true si la hay (y la consume).
    /// El timeout permite al hilo seguir comprobando `stop` y la perdida de dispositivo.
    pub(crate) fn wait_for_demand(&self, timeout: Duration) -> bool {
        let mut d = self.demand.lock().unwrap_or_else(|e| e.into_inner());
        if !*d {
            d = self
                .cv
                .wait_timeout(d, timeout)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        std::mem::take(&mut *d)
    }
}

/// Un unico proceso/plataforma: la puerta es global para no tocar el cableado de ventanas.
/// Arranca con demanda para que el primer frame no dependa de ningun aviso.
pub(crate) static VSYNC_GATE: VsyncGate = VsyncGate {
    demand: Mutex::new(true),
    cv: Condvar::new(),
};

/// AGM PATCH (story 36): objeto de espera de latencia de fotograma 1 de la cadena de intercambio
/// (0 = no hay; `AGM_FLWAIT=0` lo desactiva). Con el, el hilo vsync no espera al siguiente vblank con
/// `DwmFlush` (media = medio intervalo de latencia antes de empezar a pintar), sino a que el fotograma
/// anterior haya salido: en reposo se pinta de inmediato y nunca hay mas de un fotograma en cola.
pub(crate) static FRAME_WAITABLE: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// AGM PATCH (story 36): hay un `Present` cuyo permiso de la espera de latencia aun no se ha consumido.
/// El objeto de espera es un semaforo: cada espera consume una cuenta y solo un `Present` la repone, asi que
/// esperar sin haber presentado lo agota y todas las esperas siguientes agotan el tiempo (medido: 55 ms).
pub(crate) static PRESENT_PENDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// AGM PATCH (story 36): instante en que el hilo vsync libero el ultimo frame (detecta carga continua).
static LAST_RELEASE: Mutex<(Option<Instant>, u32)> = Mutex::new((None, 0));

pub(crate) struct VSyncProvider {
    interval: Duration,
    f: Box<dyn Fn() -> bool>,
}

impl VSyncProvider {
    pub(crate) fn new() -> Self {
        let interval = get_dwm_interval()
            .context("Failed to get DWM interval")
            .log_err()
            .unwrap_or(DEFAULT_VSYNC_INTERVAL);
        let f = Box::new(|| unsafe { DwmFlush().is_ok() });
        Self { interval, f }
    }

    pub(crate) fn wait_for_vsync(&self) -> FrameRequestSource {
        let h = FRAME_WAITABLE.load(std::sync::atomic::Ordering::Acquire);
        // AGM PATCH (story 36, D1 de QA): con carga continua (>= 3 liberaciones seguidas separadas < 2 intervalos)
        // el ritmo lo marca `DwmFlush`: un fotograma por vblank, no mas (sin esto la espera del objeto de la
        // cadena dejaba pintar a ~2x el refresco). Una tecla aislada (y los 1-2 fotogramas de repinte que la
        // siguen) y el primer frame tras reposo no esperan: salen de inmediato.
        let now = Instant::now();
        let continuous = {
            let mut st = LAST_RELEASE.lock().unwrap_or_else(|e| e.into_inner());
            let close = st.0.is_some_and(|t| now.saturating_duration_since(t) < self.interval * 2);
            st.1 = if close { st.1 + 1 } else { 0 };
            st.0 = Some(now);
            st.1 >= 3
        };
        if h != 0 && !continuous {
            if !PRESENT_PENDING.swap(false, std::sync::atomic::Ordering::AcqRel) {
                return FrameRequestSource::NativeCallback;
            }
            // AGM PATCH (story 36): espera acotada (50 ms: ventana oculta/minimizada = nadie consume
            // fotogramas); en cualquier caso se pinta, como haria el sondeo por tiempo de upstream.
            unsafe {
                windows::Win32::System::Threading::WaitForSingleObjectEx(
                    windows::Win32::Foundation::HANDLE(h as *mut core::ffi::c_void),
                    50,
                    false,
                );
            }
            return FrameRequestSource::NativeCallback;
        }
        let vsync_start = Instant::now();
        let wait_succeeded = (self.f)();
        let elapsed = vsync_start.elapsed();
        LAST_RELEASE.lock().unwrap_or_else(|e| e.into_inner()).0 = Some(Instant::now());
        // DwmFlush and DCompositionWaitForCompositorClock returns very early
        // instead of waiting until vblank when the monitor goes to sleep or is
        // unplugged (nothing to present due to desktop occlusion). We use 1ms as
        // a threshold for the duration of the wait functions and fallback to
        // Sleep() if it returns before that. This could happen during normal
        // operation for the first call after the vsync thread becomes non-idle,
        // but it shouldn't happen often.
        if !wait_succeeded || elapsed < VSYNC_INTERVAL_THRESHOLD {
            log::trace!("VSyncProvider::wait_for_vsync() took less time than expected");
            std::thread::sleep(self.interval);
            FrameRequestSource::LocalSchedule
        } else {
            FrameRequestSource::NativeCallback
        }
    }
}

fn get_dwm_interval() -> Result<Duration> {
    let mut timing_info = DWM_TIMING_INFO {
        cbSize: std::mem::size_of::<DWM_TIMING_INFO>() as u32,
        ..Default::default()
    };
    unsafe { DwmGetCompositionTimingInfo(HWND::default(), &mut timing_info) }?;
    let interval = retrieve_duration(timing_info.qpcRefreshPeriod, *QPC_TICKS_PER_SECOND);
    // Check for interval values that are impossibly low. A 29 microsecond
    // interval was seen (from a qpcRefreshPeriod of 60).
    if interval < VSYNC_INTERVAL_THRESHOLD {
        Ok(retrieve_duration(
            timing_info.rateRefresh.uiDenominator as u64,
            timing_info.rateRefresh.uiNumerator as u64,
        ))
    } else {
        Ok(interval)
    }
}

#[inline]
fn retrieve_duration(counts: u64, ticks_per_second: u64) -> Duration {
    let ticks_per_microsecond = ticks_per_second / 1_000_000;
    Duration::from_micros(counts / ticks_per_microsecond)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn successful_compositor_wait_reports_native_callback() {
        let provider = VSyncProvider {
            interval: Duration::ZERO,
            f: Box::new(|| {
                std::thread::sleep(VSYNC_INTERVAL_THRESHOLD * 2);
                true
            }),
        };

        assert_eq!(
            provider.wait_for_vsync(),
            FrameRequestSource::NativeCallback
        );
    }

    #[test]
    fn failed_compositor_wait_reports_local_schedule_even_after_threshold() {
        let provider = VSyncProvider {
            interval: Duration::ZERO,
            f: Box::new(|| {
                std::thread::sleep(VSYNC_INTERVAL_THRESHOLD * 2);
                false
            }),
        };

        assert_eq!(provider.wait_for_vsync(), FrameRequestSource::LocalSchedule);
    }
}
