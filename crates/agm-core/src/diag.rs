//! Diagnóstico (story 87, FR-76): hook de pánico que deja rastro en `agm.log` y `lock_ok`, que no se envenena.
//!
//! - `install_panic_hook(log)`: `std::panic::set_hook`; escribe mensaje, ubicación, hilo y `Backtrace::force_capture()` con el
//!   `log` recibido (una sola llamada, para que las líneas no se entremezclen), deja un aviso para la UI (`take_panic_notice`)
//!   y la despierta si se registró `set_panic_notify`. No aborta ni relanza: el pánico sigue su curso normal (R66).
//! - Reentrada: el hook no hace E/S que pueda entrar en pánico (un pánico dentro del hook aborta el proceso, riesgo 2) y, por si acaso, ignora
//!   una segunda entrada en el mismo hilo para no entrar en bucle.
//! - `LockOk::lock_ok()`: `lock()` que ignora el envenenamiento (`unwrap_or_else(PoisonError::into_inner)`).
use std::backtrace::Backtrace;
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{
    Arc, Mutex, MutexGuard, OnceLock, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard,
};

/// Candado que no se envenena: un hilo que murió con el cerrojo tomado no debe tumbar al siguiente.
pub trait LockOk<T> {
    fn lock_ok(&self) -> MutexGuard<'_, T>;
}
impl<T> LockOk<T> for Mutex<T> {
    fn lock_ok(&self) -> MutexGuard<'_, T> {
        self.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// `RwLock` sin envenenamiento.
pub trait RwLockOk<T> {
    fn read_ok(&self) -> RwLockReadGuard<'_, T>;
    fn write_ok(&self) -> RwLockWriteGuard<'_, T>;
}
impl<T> RwLockOk<T> for RwLock<T> {
    fn read_ok(&self) -> RwLockReadGuard<'_, T> {
        self.read().unwrap_or_else(PoisonError::into_inner)
    }
    fn write_ok(&self) -> RwLockWriteGuard<'_, T> {
        self.write().unwrap_or_else(PoisonError::into_inner)
    }
}

/// `lock_ok(&m)`: forma función (equivale a `m.lock_ok()`).
pub fn lock_ok<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock_ok()
}

type Notify = Arc<dyn Fn() + Send + Sync>;
static NOTICE: Mutex<Option<String>> = Mutex::new(None);
static NOTIFY: OnceLock<Mutex<Option<Notify>>> = OnceLock::new();
static PANICS: AtomicU64 = AtomicU64::new(0);

thread_local! { static IN_HOOK: Cell<bool> = const { Cell::new(false) }; }

/// Nº de pánicos vistos por el hook desde el arranque.
pub fn panic_count() -> u64 {
    PANICS.load(Ordering::Relaxed)
}

/// Aviso pendiente (una línea) para mostrar en la UI; lo consume quien lo pide.
pub fn take_panic_notice() -> Option<String> {
    lock_ok(&NOTICE).take()
}

/// La UI registra cómo despertarse cuando hay un aviso nuevo.
pub fn set_panic_notify(f: Notify) {
    *NOTIFY.get_or_init(|| Mutex::new(None)).lock_ok() = Some(f);
}

/// Texto que se escribe en el log para un pánico.
fn format_panic(info: &std::panic::PanicHookInfo<'_>, bt: &Backtrace) -> String {
    let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = info.payload().downcast_ref::<String>() {
        s.clone()
    } else {
        "(sin mensaje)".to_string()
    };
    let loc = info
        .location()
        .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
        .unwrap_or_else(|| "?".into());
    let th = std::thread::current();
    format!(
        "PÁNICO en hilo '{}': {msg} @ {loc}\n{bt}",
        th.name().unwrap_or("<sin nombre>")
    )
}

/// Instala el hook. `log` recibe el texto completo (mensaje, ubicación, hilo y traza). Llamar antes de crear la ventana.
pub fn install_panic_hook(log: impl Fn(&str) + Send + Sync + 'static) {
    std::panic::set_hook(Box::new(move |info| {
        if IN_HOOK.with(|c| c.replace(true)) {
            return; // pánico dentro del propio hook/logger: sin recursión
        }
        PANICS.fetch_add(1, Ordering::Relaxed);
        let text = format_panic(info, &Backtrace::force_capture());
        // Un pánico DENTRO del hook aborta el proceso (Rust no lo permite contener): `log` no debe entrar en pánico
        // (`logging::write` ignora todos sus errores de E/S).
        log(&text);
        let first = text.lines().next().unwrap_or("PÁNICO").to_string();
        *lock_ok(&NOTICE) = Some(first);
        let n = NOTIFY.get().and_then(|m| lock_ok(m).clone());
        if let Some(n) = n {
            n();
        }
        IN_HOOK.with(|c| c.set(false));
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_ok_usa_un_mutex_envenenado() {
        let m = Arc::new(Mutex::new(5));
        let m2 = m.clone();
        let _ = std::thread::spawn(move || {
            let _g = m2.lock().unwrap();
            panic!("envenenar");
        })
        .join();
        assert!(m.lock().is_err(), "debería estar envenenado");
        *m.lock_ok() += 1;
        assert_eq!(*lock_ok(&m), 6);
    }

    #[test]
    fn rwlock_ok_envenenado() {
        let m = Arc::new(RwLock::new(1));
        let m2 = m.clone();
        let _ = std::thread::spawn(move || {
            let _g = m2.write().unwrap();
            panic!("envenenar");
        })
        .join();
        *m.write_ok() += 1;
        assert_eq!(*m.read_ok(), 2);
    }
}
