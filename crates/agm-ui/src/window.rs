//! Ventana principal: fondo oscuro inmediato y marcas de arranque (story 03).
//! Marcas con `Instant` (QPC en Windows), como en el spike.
use crate::fonts::{self, FontConfig};
use crate::tabs::{WorkspaceConfig, WorkspaceView};
use agm_core::cli_open::OpenPath;
use agm_core::diag::LockOk;
use futures::{channel::mpsc::Receiver, StreamExt};
use gpui::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Instantes relevantes del arranque, en ms desde `t_main`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Marks {
    /// `open_window` ha vuelto (ventana creada).
    pub window_created_ms: f64,
    /// Primer `render` de la vista raíz.
    pub first_render_ms: f64,
    /// Primer frame presentado (callback del siguiente frame tras el primer render).
    pub first_frame_ms: f64,
}

pub struct UiOptions {
    pub title: String,
    /// Instante de `main()`, origen de las marcas.
    pub t_main: Instant,
    /// Se invoca una vez, cuando hay primer frame.
    pub on_first_frame: Box<dyn Fn(Marks) + Send + Sync + 'static>,
    /// Si es `Some`, cada 10 s se llama con el total de renders (diagnóstico de reposo; `AGM_STATS=1`).
    pub on_stats: Option<Box<dyn Fn(u64) + Send + 'static>>,
    /// Pestañas de proyecto, cada una con su terminal. La sesión de la activa se abre en un hilo DESPUÉS del
    /// primer frame (architecture §5).
    pub term: Option<WorkspaceConfig>,
    /// Solicitudes de la CLI. Se consumen en el hilo de UI después de arrancar el workspace.
    pub open_requests: Option<Receiver<Vec<OpenPath>>>,
    /// Fuentes embebidas (story 22). `None` = solo las del sistema (Cascadia Mono).
    pub fonts: Option<FontConfig>,
}

struct Shared {
    t_main: Instant,
    marks: Mutex<Marks>,
    done: Box<dyn Fn(Marks) + Send + Sync>,
    /// Nº de `render` de la vista raíz (diagnóstico de reposo, `on_stats`).
    renders: AtomicU64,
    /// Fuentes pendientes de registrar tras el primer frame (se consumen una vez).
    fonts: Mutex<Option<FontConfig>>,
}

impl Shared {
    fn ms(&self) -> f64 {
        self.t_main.elapsed().as_secs_f64() * 1000.
    }
}

struct Root {
    shared: Arc<Shared>,
    rendered: bool,
    term: Option<Entity<WorkspaceView>>,
    open_requests: Option<Receiver<Vec<OpenPath>>>,
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.shared.renders.fetch_add(1, Ordering::Relaxed);
        if !self.rendered {
            self.rendered = true;
            let term = self.term.clone();
            let open_requests = self.open_requests.take();
            self.shared.marks.lock_ok().first_render_ms = self.shared.ms();
            let sh = self.shared.clone();
            // El callback del siguiente frame corre cuando el primero ya se ha presentado.
            window.on_next_frame(move |window, _cx| {
                let m = {
                    let mut m = sh.marks.lock_ok();
                    m.first_frame_ms = sh.ms();
                    *m
                };
                (sh.done)(m);
                // Story 24: con la ventana ya visible se engancha `WM_SETTINGCHANGE` (antes de mostrarse no se ve).
                crate::motion::watch_system_setting();
                // El primer frame ya está presentado: la Nerd Font se registra en un hilo de fondo y, solo cuando
                // termina (éxito o fallo => Cascadia), se crea la ConPTY: la fuente queda lista antes del primer byte.
                let fonts_cfg = sh.fonts.lock_ok().take();
                let ts = _cx.text_system().clone();
                window.spawn(_cx, async move |cx| {
                    if let Some(f) = fonts_cfg {
                        let (ts2, t0) = (ts.clone(), Instant::now());
                        cx
                            .background_executor()
                            .spawn(async move {
                                let adder = |b: Vec<std::borrow::Cow<'static, [u8]>>| ts2.add_fonts(b).map_err(|e| e.to_string());
                                let probe = |n: &str| ts2.all_font_names().iter().any(|x| x == n);
                                let fam = fonts::register_mono(&adder, &probe, &f.bytes, fonts::want_nerd(f.terminal_nerd), fonts::force_fail(), &*f.log);
                                (f.log)(format!("fuentes: registro tras el primer frame en {:.1} ms (terminal: {fam})", t0.elapsed().as_secs_f64() * 1000.));
                            })
                            .await;
                    }
                    if let Some(t) = term {
                        t.update(cx, |t, cx| t.go_live(cx));
                        if let Some(mut requests) = open_requests {
                            while let Some(paths) = requests.next().await {
                                if cx.update(|window, cx| {
                                    raise_main_window();
                                    t.update(cx, |t, cx| t.open_cli_paths(paths, window, cx));
                                }).is_err() {
                                    break;
                                }
                            }
                        }
                    }
                })
                .detach();
            });
        }
        // Fondo de ventana = `bg.base` = fondo del terminal (`terminal.bg`): sin destello al aparecer la vista.
        let mut root = div()
            .size_full()
            .bg(crate::theme::color(agm_theme::active().bg.base));
        if let Some(t) = &self.term {
            root = root.child(t.clone());
        }
        root
    }
}

/// Abre la ventana y ejecuta el bucle de GPUI (no vuelve hasta cerrar la última ventana).
pub fn run(opts: UiOptions) {
    let shared = Arc::new(Shared {
        t_main: opts.t_main,
        marks: Mutex::new(Marks::default()),
        done: opts.on_first_frame,
        renders: AtomicU64::new(0),
        fonts: Mutex::new(opts.fonts.clone()),
    });
    let fonts_cfg = opts.fonts;
    if let Some(f) = opts.on_stats {
        let sh = shared.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_secs(10));
            f(sh.renders.load(Ordering::Relaxed));
        });
    }
    let title = opts.title;
    // Story 24: «reducir animaciones» de Windows, leído antes de la primera animación.
    crate::motion::read_system_setting();
    let saved_win = opts.term.as_ref().and_then(|t| t.ws.window);
    let term_cfg = Mutex::new(opts.term);
    let open_requests = opts.open_requests;
    // Story 60 (FR-41 c): capturas pegadas de más de 24 h en `%TEMP%\agm-paste`, borradas en un hilo de fondo al arrancar.
    std::thread::spawn(|| {
        agm_core::pastedir::remove_older();
    });
    gpui_platform::application().run(move |cx: &mut App| {
        // …y al salir, las de esta instancia.
        cx.on_app_quit(|_| async {
            agm_core::pastedir::remove_mine();
        })
        .detach();
        // Story 10: tamaño y posición guardados (píxeles físicos). Se abre en el monitor que contiene la barra de título
        // y se convierte con la escala de ESE monitor; si ya no existe, ventana centrada en el principal.
        let restored = saved_win.and_then(|w| agm_core::winplace::place(&w, &monitors()));
        let (bounds, display_id) = match restored {
            Some(p) => (
                Bounds {
                    origin: point(px(p.x), px(p.y)),
                    size: size(px(p.w), px(p.h)),
                },
                Some(DisplayId::new(p.display)),
            ),
            None => (Bounds::centered(None, size(px(1200.), px(800.)), cx), None),
        };
        let wb = if restored.is_some_and(|r| r.maximized) {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        };
        // Space Grotesk 400/500 ANTES del primer frame (NFR-1: presupuesto +5 ms; se anota el coste).
        if let Some(f) = &fonts_cfg {
            let t0 = Instant::now();
            let ts = cx.text_system().clone();
            let adder = |b: Vec<std::borrow::Cow<'static, [u8]>>| {
                ts.add_fonts(b).map_err(|e| e.to_string())
            };
            let ok = fonts::register_ui(&adder, &f.bytes, fonts::force_fail(), &*f.log);
            (f.log)(format!(
                "fuentes: Space Grotesk 400/500 {} en {:.2} ms (antes del primer frame)",
                if ok { "registradas" } else { "NO registradas" },
                t0.elapsed().as_secs_f64() * 1000.
            ));
        }
        let sh = shared.clone();
        cx.open_window(
            WindowOptions {
                window_bounds: Some(wb),
                // Tamaño mínimo (story 56, QA 57 D2): por debajo no caben las cabeceras de visor y terminal.
                window_min_size: Some(size(
                    px(crate::divider::WINDOW_MIN.0),
                    px(crate::divider::WINDOW_MIN.1),
                )),
                display_id,
                titlebar: Some(crate::window_frame::titlebar_options(title)),
                ..Default::default()
            },
            move |window, cx| {
                let term = term_cfg
                    .lock_ok()
                    .take()
                    .map(|cfg| cx.new(|cx| WorkspaceView::new(cfg, window, cx)));
                cx.new(|_| Root {
                    shared: sh,
                    rendered: false,
                    term,
                    open_requests,
                })
            },
        )
        .expect("open_window");
        shared.marks.lock_ok().window_created_ms = shared.ms();
        #[cfg(windows)]
        set_window_icons();
        // Story 38 (S54): esquinas y borde DWM de la ventana sin marco nativo.
        crate::window_frame::configure_window();
        // Salir al cerrar la última ventana (sin procesos huérfanos).
        cx.on_window_closed(|cx, _id| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}

/// Story 17: icono AGCIA (recurso ID 1 del exe) en ventana y barra de tareas. GPUI ya lo pone en la clase de ventana,
/// pero a tamaño grande y dejando que Windows derive el pequeño (borroso a 16 px): aquí se carga cada tamaño de
/// sistema (ICON_BIG = SM_CXICON, ICON_SMALL = SM_CXSMICON, al DPI de la ventana) con `WM_SETICON`. Sin recurso, no hace nada.
#[cfg(windows)]
fn set_window_icons() {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumThreadWindows, LoadImageW, SendMessageW, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_SHARED,
        SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON, WM_SETICON,
    };
    unsafe extern "system" fn cb(hwnd: HWND, _: LPARAM) -> BOOL {
        unsafe {
            let Ok(module) = GetModuleHandleW(None) else {
                return BOOL(1);
            };
            let dpi = GetDpiForWindow(hwnd).max(96);
            for (kind, cx, cy) in [
                (ICON_BIG, SM_CXICON, SM_CYICON),
                (ICON_SMALL, SM_CXSMICON, SM_CYSMICON),
            ] {
                let (w, h) = (
                    GetSystemMetricsForDpi(cx, dpi),
                    GetSystemMetricsForDpi(cy, dpi),
                );
                if let Ok(icon) = LoadImageW(
                    Some(module.into()),
                    windows::core::PCWSTR(1 as _),
                    IMAGE_ICON,
                    w,
                    h,
                    LR_SHARED,
                ) {
                    SendMessageW(
                        hwnd,
                        WM_SETICON,
                        Some(WPARAM(kind as usize)),
                        Some(LPARAM(icon.0 as isize)),
                    );
                }
            }
        }
        BOOL(1)
    }
    unsafe {
        let _ = EnumThreadWindows(GetCurrentThreadId(), Some(cb), LPARAM(0));
    }
}

/// Recarga los iconos de ventana y barra de tareas al DPI actual (`WM_DPICHANGED`/cambio de escala, QA 17 obs. 3).
pub(crate) fn refresh_window_icons() {
    #[cfg(windows)]
    set_window_icons();
}

/// Monitores con rectángulo físico, área de trabajo y escala (el id es el `HMONITOR`, el mismo que usa GPUI).
#[cfg(windows)]
fn monitors() -> Vec<agm_core::winplace::Monitor> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
    };
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    unsafe extern "system" fn cb(h: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        let out = unsafe { &mut *(data.0 as *mut Vec<agm_core::winplace::Monitor>) };
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(h, &mut info) }.as_bool() {
            let (mut dx, mut dy) = (96u32, 96u32);
            let _ = unsafe { GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) };
            let r = |r: RECT| [r.left, r.top, r.right, r.bottom];
            out.push(agm_core::winplace::Monitor {
                id: h.0 as u64,
                rect: r(info.rcMonitor),
                work: r(info.rcWork),
                scale: dx.max(48) as f32 / 96.,
                primary: info.dwFlags & 1 != 0,
            });
        }
        true.into()
    }
    let mut v: Vec<agm_core::winplace::Monitor> = vec![];
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut v as *mut _ as isize)) };
    v
}

#[cfg(not(windows))]
fn monitors() -> Vec<agm_core::winplace::Monitor> {
    vec![]
}

/// Trae la ventana principal al frente (clic en un toast, story 31): la restaura si está minimizada y le da el foco.
/// Debe llamarse desde el hilo de UI. Fuera de Windows no hace nada.
pub(crate) fn raise_main_window() {
    #[cfg(windows)]
    {
        use windows::core::BOOL;
        use windows::Win32::Foundation::{HWND, LPARAM};
        use windows::Win32::System::Threading::GetCurrentThreadId;
        use windows::Win32::UI::WindowsAndMessaging::{
            EnumThreadWindows, IsIconic, IsWindowVisible, SetForegroundWindow, ShowWindow,
            SW_RESTORE,
        };
        unsafe extern "system" fn cb(hwnd: HWND, found: LPARAM) -> BOOL {
            unsafe {
                if IsWindowVisible(hwnd).as_bool() {
                    *(found.0 as *mut HWND) = hwnd;
                    return BOOL(0);
                }
            }
            BOOL(1)
        }
        unsafe {
            let mut h = HWND::default();
            let _ = EnumThreadWindows(
                GetCurrentThreadId(),
                Some(cb),
                LPARAM(&mut h as *mut HWND as isize),
            );
            if !h.0.is_null() {
                if IsIconic(h).as_bool() {
                    let _ = ShowWindow(h, SW_RESTORE);
                }
                let _ = SetForegroundWindow(h);
            }
        }
    }
}
