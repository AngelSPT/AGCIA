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
use std::time::{Duration, Instant};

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

/// Cabecera (primera línea) de un pánico: hilo, mensaje y ubicación. Barata: sin traza.
fn panic_head(info: &std::panic::PanicHookInfo<'_>) -> String {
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
        "PÁNICO en hilo '{}': {msg} @ {loc}",
        th.name().unwrap_or("<sin nombre>")
    )
}

/// Ventana en la que un pánico idéntico (misma cabecera) se resume en vez de repetirse.
const SAME_WINDOW: Duration = Duration::from_secs(10);
/// Tope de trazas completas por `CAP_WINDOW` (pánicos distintos en tormenta).
const CAP_MAX: u32 = 20;
const CAP_WINDOW: Duration = Duration::from_secs(60);
/// Un aviso (toast) como máximo cada `TOAST_EVERY`.
const TOAST_EVERY: Duration = Duration::from_secs(30);

/// Qué hacer con un pánico (story 87b, R66): una tormenta (un pánico que se repite en cada frame/evento) no debe llenar el log
/// ni lanzar un toast por pánico.
#[derive(Debug, PartialEq, Eq)]
pub struct Decision {
    /// Escribir la traza completa.
    pub log: bool,
    /// Pánicos suprimidos desde la última traza (se anotan junto a la siguiente).
    pub suppressed: u64,
    /// Publicar aviso para la UI.
    pub toast: bool,
}

/// Limitador de pánicos (puro: el tiempo entra como argumento, probable sin dormir).
#[derive(Default)]
pub struct Throttle {
    last_key: Option<String>,
    last_at: Option<Instant>,
    suppressed: u64,
    win_start: Option<Instant>,
    win_count: u32,
    last_toast: Option<Instant>,
}

impl Throttle {
    pub fn decide(&mut self, key: &str, now: Instant) -> Decision {
        let since = |t: Option<Instant>| t.map(|t| now.saturating_duration_since(t));
        let skip = Decision {
            log: false,
            suppressed: 0,
            toast: false,
        };
        if self.last_key.as_deref() == Some(key)
            && since(self.last_at).is_some_and(|d| d < SAME_WINDOW)
        {
            self.suppressed += 1;
            return skip;
        }
        if since(self.win_start).is_none_or(|d| d >= CAP_WINDOW) {
            self.win_start = Some(now);
            self.win_count = 0;
        }
        if self.win_count >= CAP_MAX {
            self.suppressed += 1;
            return skip;
        }
        self.win_count += 1;
        self.last_key = Some(key.to_string());
        self.last_at = Some(now);
        let toast = since(self.last_toast).is_none_or(|d| d >= TOAST_EVERY);
        if toast {
            self.last_toast = Some(now);
        }
        Decision {
            log: true,
            suppressed: std::mem::take(&mut self.suppressed),
            toast,
        }
    }
}

static THROTTLE: Mutex<Option<Throttle>> = Mutex::new(None);

/// Ejecuta `f` capturando un pánico (el hook ya dejó traza y aviso): `Err` con un texto para la UI en vez de dejar morir a quien
/// espera el resultado. `async_task` no propaga el pánico de un `Task` de fondo: quien lo espera (`.await`) también entra en
/// pánico y su continuación no corre (un estado «cargando…» quedaría para siempre). Úsese dentro de `background_executor().spawn`.
pub fn catch_task<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        .map_err(|_| "error interno (pánico; ver agm.log)".to_string())
}

/// Instala el hook. `log` recibe el texto completo (mensaje, ubicación, hilo y traza). Llamar antes de crear la ventana.
pub fn install_panic_hook(log: impl Fn(&str) + Send + Sync + 'static) {
    std::panic::set_hook(Box::new(move |info| {
        if IN_HOOK.with(|c| c.replace(true)) {
            return; // pánico dentro del propio hook/logger: sin recursión
        }
        PANICS.fetch_add(1, Ordering::Relaxed);
        let head = panic_head(info);
        let d = lock_ok(&THROTTLE)
            .get_or_insert_with(Throttle::default)
            .decide(&head, Instant::now());
        if !d.log {
            IN_HOOK.with(|c| c.set(false));
            return; // repetido o fuera de tope: ni traza (ni su coste) ni aviso
        }
        let mut text = format!("{head}\n{}", Backtrace::force_capture());
        if d.suppressed > 0 {
            text.push_str(&format!(
                "\n(+{} pánicos repetidos/limitados suprimidos desde la traza anterior)",
                d.suppressed
            ));
        }
        // Un pánico DENTRO del hook aborta el proceso (Rust no lo permite contener): `log` no debe entrar en pánico
        // (`logging::write` ignora todos sus errores de E/S).
        log(&text);
        let first = text.lines().next().unwrap_or("PÁNICO").to_string();
        if !d.toast {
            IN_HOOK.with(|c| c.set(false));
            return;
        }
        *lock_ok(&NOTICE) = Some(first);
        let n = NOTIFY.get().and_then(|m| lock_ok(m).clone());
        if let Some(n) = n {
            n();
        }
        IN_HOOK.with(|c| c.set(false));
    }));
}

/// Story 122: registra en `agm.log` las excepciones nativas graves (accesos inválidos, desbordes de pila, etc.) en el
/// momento de lanzarse, con su traza. Sin esto, una excepción dentro de un callback de Win32 (WndProc) solo deja
/// `0xc000041d` al salir y no hay rastro de la causa.
#[cfg(windows)]
pub fn install_seh_logger(log: fn(String)) {
    use windows::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, EXCEPTION_POINTERS,
    };
    static LOG: OnceLock<fn(String)> = OnceLock::new();
    let _ = LOG.set(log);
    unsafe extern "system" fn handler(info: *mut EXCEPTION_POINTERS) -> i32 {
        thread_local! { static BUSY: Cell<bool> = const { Cell::new(false) }; }
        if info.is_null() || BUSY.with(|b| b.replace(true)) {
            return 0;
        }
        // SAFETY: Windows pasa un puntero válido durante la llamada.
        let (code, addr) = unsafe {
            let rec = (*info).ExceptionRecord;
            if rec.is_null() {
                (0u32, 0usize)
            } else {
                (
                    (*rec).ExceptionCode.0 as u32,
                    (*rec).ExceptionAddress as usize,
                )
            }
        };
        // Solo graves (0xC...); se ignoran las de C++ (0xE06D7363) y las informativas (nombre de hilo, depurador...).
        if code >> 28 == 0xC {
            if let Some(f) = LOG.get() {
                let bt = Backtrace::force_capture();
                f(format!(
                    "EXCEPCION nativa {code:#010x} en {addr:#x} hilo={:?}\n{bt}",
                    std::thread::current().id()
                ));
            }
        }
        BUSY.with(|b| b.set(false));
        0 // EXCEPTION_CONTINUE_SEARCH
    }
    // SAFETY: el manejador no se libera nunca y solo registra.
    unsafe {
        AddVectoredExceptionHandler(1, Some(handler));
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Story 111 (FR-86): «Diagnóstico» del menú Ayuda — versiones y entorno para pegar en un informe de error.
// ---------------------------------------------------------------------------------------------------------------------

/// Texto de lo que no se pudo averiguar.
pub const ND: &str = "n/d";
/// Tiempo máximo de la consulta a WSL (tmux y distro) y del helper (S273).
pub const INFO_TIMEOUT: Duration = Duration::from_secs(3);

/// Versiones y entorno recogidos para «Copiar información». `None` = no disponible (se escribe «n/d»).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Versions {
    pub agcia: Option<String>,
    pub helper: Option<crate::helper_install::HelperReport>,
    pub tmux: Option<String>,
    pub distro: Option<String>,
    pub os: Option<String>,
    pub theme: Option<String>,
}

/// Huella de la aplicación en ejecución, calculada bajo demanda en un hilo de fondo.
pub fn app_build() -> Option<&'static str> {
    use sha2::{Digest, Sha256};
    static BUILD: OnceLock<Option<String>> = OnceLock::new();
    BUILD
        .get_or_init(|| {
            let mut exe = std::fs::File::open(std::env::current_exe().ok()?).ok()?;
            let mut hash = Sha256::new();
            std::io::copy(&mut exe, &mut hash).ok()?;
            Some(format!("{:x}", hash.finalize())[..12].to_string())
        })
        .as_deref()
}

/// El saludo proviene de otro proceso. Solo se presentan números de versión y huellas hexadecimales.
pub fn build_label(version: &str, sha: Option<&str>) -> String {
    let v = version.trim();
    let v = if v.len() <= 32
        && v.split('.')
            .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    {
        v
    } else {
        ND
    };
    let hash = sha
        .map(str::trim)
        .filter(|s| matches!(s.len(), 12 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(|s| &s[..12])
        .unwrap_or(ND);
    format!("{v} · SHA-256 {hash}")
}

impl Versions {
    pub fn helper_label(&self) -> String {
        self.helper.as_ref().map_or_else(
            || ND.to_string(),
            |h| build_label(&h.version, h.build.as_deref()),
        )
    }
}

/// Un valor en una sola línea, sin caracteres de control y acotado: nada que rompa el formato ni arrastre texto ajeno.
fn clean(v: &Option<String>) -> String {
    let s: String = v
        .as_deref()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .take(120)
        .collect();
    let s = s.trim();
    if s.is_empty() {
        ND.to_string()
    } else {
        s.to_string()
    }
}

/// Texto que «Copiar información» pone en el portapapeles: puro, una línea por dato, «n/d» donde falte. Solo versiones y
/// nombres de producto: ninguna ruta, usuario ni carpeta de proyecto (riesgo 2).
pub fn info_text(v: &Versions) -> String {
    format!(
        "AGCIA: {}\nHelper de WSL: {}\ntmux: {}\nDistro: {}\nSistema: {}\nTema: {}\n",
        clean(&v.agcia),
        v.helper_label(),
        clean(&v.tmux),
        clean(&v.distro),
        clean(&v.os),
        clean(&v.theme),
    )
}

/// Guion fijo de UNA invocación a WSL: versión de tmux, marca y nombre de la distro (`PRETTY_NAME` de `/etc/os-release`).
pub const WSL_INFO_SCRIPT: &str = r#"tmux -V 2>/dev/null; echo '@@'; (. /etc/os-release 2>/dev/null && printf '%s' "$PRETTY_NAME"); exit 0"#;

/// Interpreta la salida de [`WSL_INFO_SCRIPT`]: `(tmux, distro)`.
pub fn parse_wsl_info(out: &str) -> (Option<String>, Option<String>) {
    let (a, b) = out.split_once("@@").unwrap_or((out, ""));
    let non_empty = |s: &str| {
        let s = s.trim();
        (!s.is_empty()).then(|| s.to_string())
    };
    (non_empty(a), non_empty(b))
}

/// Ejecuta `f` en un hilo y espera como máximo `limit`: si vence, devuelve `None` y el hilo se abandona (no bloquea a
/// quien llama aunque el ejecutor ignore su propio plazo).
pub fn with_timeout<T: Send + 'static>(
    limit: Duration,
    f: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(limit).ok()
}

/// tmux y distro con UNA invocación de `WslRun` y un plazo duro de `limit`. Sin WSL (error, plazo, salida vacía): `None`s.
pub fn wsl_info(
    runner: Arc<dyn crate::wslprobe::WslRun>,
    limit: Duration,
) -> (Option<String>, Option<String>) {
    let argv: Vec<String> = vec!["sh".into(), "-c".into(), WSL_INFO_SCRIPT.into()];
    with_timeout(limit, move || runner.run(&argv, limit))
        .and_then(Result::ok)
        .filter(|o| o.status.success())
        .map(|o| parse_wsl_info(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or((None, None))
}

/// Destino de «Copiar información»: el portapapeles real en la app; un doble en las pruebas (nunca el del usuario).
pub trait TextSink {
    fn put(&self, text: &str);
}

/// Genera el texto y lo entrega al `sink`; devuelve el texto (para registrarlo o mostrarlo).
pub fn copy_info(v: &Versions, sink: &dyn TextSink) -> String {
    let t = info_text(v);
    sink.put(&t);
    t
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
    fn throttle_resume_repetidos_y_limita_avisos() {
        let mut t = Throttle::default();
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let a = t.decide("A", at(0));
        assert_eq!(
            a,
            Decision {
                log: true,
                suppressed: 0,
                toast: true
            }
        );
        // tormenta del mismo pánico: nada
        for i in 1..1000 {
            assert!(!t.decide("A", at(0) + Duration::from_millis(i)).log);
        }
        // pasada la ventana: traza con el resumen, sin toast (< 30 s desde el anterior)
        let b = t.decide("A", at(11));
        assert_eq!(
            b,
            Decision {
                log: true,
                suppressed: 999,
                toast: false
            }
        );
        // otro pánico distinto: traza; toast solo tras 30 s
        assert!(!t.decide("B", at(12)).toast);
        assert!(t.decide("C", at(31)).toast);
    }

    #[test]
    fn throttle_topa_trazas_distintas() {
        let mut t = Throttle::default();
        let t0 = Instant::now();
        let n = (0..100)
            .filter(|i| t.decide(&format!("k{i}"), t0).log)
            .count();
        assert_eq!(n as u32, CAP_MAX);
        // nueva ventana: vuelve a registrar y resume lo descartado
        let d = t.decide("nuevo", t0 + CAP_WINDOW);
        assert!(d.log && d.suppressed == 80);
    }

    #[test]
    fn catch_task_devuelve_err_en_panico() {
        assert_eq!(catch_task(|| 3), Ok(3));
        assert!(catch_task(|| -> u8 { panic!("x") }).is_err());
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

#[cfg(test)]
mod info_tests {
    use super::*;
    use crate::wslprobe::WslRun;
    use std::io;
    use std::process::Output;

    fn ok(stdout: &str) -> Output {
        #[cfg(unix)]
        let status = std::os::unix::process::ExitStatusExt::from_raw(0);
        #[cfg(windows)]
        let status = std::os::windows::process::ExitStatusExt::from_raw(0);
        Output {
            status,
            stdout: stdout.as_bytes().to_vec(),
            stderr: vec![],
        }
    }

    struct Fake {
        delay: Duration,
        out: io::Result<String>,
        calls: Mutex<u32>,
    }
    impl WslRun for Fake {
        fn run(&self, _a: &[String], _t: Duration) -> io::Result<Output> {
            *self.calls.lock().unwrap() += 1;
            std::thread::sleep(self.delay);
            match &self.out {
                Ok(s) => Ok(ok(s)),
                Err(e) => Err(io::Error::new(e.kind(), "x")),
            }
        }
    }
    fn fake(delay_ms: u64, out: io::Result<String>) -> Arc<Fake> {
        Arc::new(Fake {
            delay: Duration::from_millis(delay_ms),
            out,
            calls: Mutex::new(0),
        })
    }

    #[test]
    fn info_text_completo_y_con_nd() {
        let v = Versions {
            agcia: Some("1.7.0".into()),
            helper: Some(crate::helper_install::HelperReport {
                version: "0.9.1".into(),
                build: Some("fedcba987654".into()),
                ..Default::default()
            }),
            tmux: Some("tmux 3.4".into()),
            distro: Some("Ubuntu 24.04 LTS".into()),
            os: Some("Windows 11".into()),
            theme: Some("Oscuro".into()),
        };
        let t = info_text(&v);
        for s in [
            "AGCIA: 1.7.0",
            "Helper de WSL: 0.9.1 · SHA-256 fedcba987654",
            "tmux: tmux 3.4",
            "Distro: Ubuntu 24.04 LTS",
            "Tema: Oscuro",
        ] {
            assert!(t.contains(s), "{t}");
        }
        assert!(!t.contains(ND));
        let vacio = info_text(&Versions::default());
        assert_eq!(vacio.matches("n/d").count(), 6, "{vacio}");
        let v2 = Versions {
            agcia: Some("1.7.0".into()),
            helper: Some(crate::helper_install::HelperReport {
                version: "  ".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(info_text(&v2).contains("Helper de WSL: n/d"));
    }

    #[test]
    fn solo_las_huellas_y_versiones_validas_llegan_al_informe() {
        assert_eq!(
            build_label("0.1.0", Some(&"fe".repeat(32))),
            "0.1.0 · SHA-256 fefefefefefe"
        );
        assert_eq!(
            build_label("1.0\nprompt privado", Some("123456789abc\nsecreto")),
            "n/d · SHA-256 n/d"
        );
    }

    #[test]
    fn info_text_una_linea_por_dato_sin_control() {
        let v = Versions {
            agcia: Some("1\n2\x1b[31m".into()),
            ..Default::default()
        };
        let t = info_text(&v);
        assert_eq!(t.lines().count(), 6);
        assert!(!t.contains('\x1b'));
    }

    #[test]
    fn parsea_la_salida_del_guion() {
        let (t, d) = parse_wsl_info("tmux 3.4\n@@Ubuntu 24.04.1 LTS");
        assert_eq!(t.as_deref(), Some("tmux 3.4"));
        assert_eq!(d.as_deref(), Some("Ubuntu 24.04.1 LTS"));
        assert_eq!(parse_wsl_info("@@"), (None, None));
        assert_eq!(parse_wsl_info("").0, None);
        assert_eq!(parse_wsl_info("tmux 3.2a\n@@").1, None);
    }

    #[test]
    fn una_sola_invocacion_a_wsl() {
        let f = fake(0, Ok("tmux 3.4\n@@Debian".into()));
        let (t, d) = wsl_info(f.clone(), INFO_TIMEOUT);
        assert_eq!(
            (t.as_deref(), d.as_deref()),
            (Some("tmux 3.4"), Some("Debian"))
        );
        assert_eq!(*f.calls.lock().unwrap(), 1);
    }

    #[test]
    fn sin_wsl_da_nd() {
        let f = fake(0, Err(io::Error::from(io::ErrorKind::NotFound)));
        assert_eq!(wsl_info(f, INFO_TIMEOUT), (None, None));
    }

    #[test]
    fn un_wslrun_lento_no_bloquea_mas_del_plazo() {
        // El doble tarda 3 s e ignora el plazo; el llamador vuelve en ~200 ms con «n/d» (la UI no se congela).
        let f = fake(3000, Ok("tmux 3.4\n@@X".into()));
        let t0 = Instant::now();
        let r = wsl_info(f, Duration::from_millis(200));
        assert!(
            t0.elapsed() < Duration::from_millis(1500),
            "{:?}",
            t0.elapsed()
        );
        assert_eq!(r, (None, None));
    }

    struct Dummy(Mutex<Vec<String>>);
    impl TextSink for Dummy {
        fn put(&self, t: &str) {
            self.0.lock().unwrap().push(t.to_string());
        }
    }

    #[test]
    fn copiar_entrega_el_texto_al_sink_inyectado() {
        let d = Dummy(Mutex::new(vec![]));
        let v = Versions {
            agcia: Some("1.7.0".into()),
            ..Default::default()
        };
        let t = copy_info(&v, &d);
        assert_eq!(d.0.lock().unwrap().as_slice(), &[t]);
    }
}
