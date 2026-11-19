//! Ventana principal: fondo oscuro inmediato y marcas de arranque (story 03).
//! Marcas con `Instant` (QPC en Windows), como en el spike.
use gpui::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Fondo oscuro de la ventana (se pinta desde el primer frame).
const BG: u32 = 0x1e1e2e;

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
}

struct Shared {
    t_main: Instant,
    marks: Mutex<Marks>,
    done: Box<dyn Fn(Marks) + Send + Sync>,
    /// Nº de `render` de la vista raíz (diagnóstico de reposo, `on_stats`).
    renders: AtomicU64,
}

impl Shared {
    fn ms(&self) -> f64 {
        self.t_main.elapsed().as_secs_f64() * 1000.
    }
}

struct Root {
    shared: Arc<Shared>,
    rendered: bool,
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.shared.renders.fetch_add(1, Ordering::Relaxed);
        if !self.rendered {
            self.rendered = true;
            self.shared.marks.lock().unwrap().first_render_ms = self.shared.ms();
            let sh = self.shared.clone();
            // El callback del siguiente frame corre cuando el primero ya se ha presentado.
            window.on_next_frame(move |_w, _cx| {
                let m = {
                    let mut m = sh.marks.lock().unwrap();
                    m.first_frame_ms = sh.ms();
                    *m
                };
                (sh.done)(m);
            });
        }
        div().size_full().bg(rgb(BG))
    }
}

/// Abre la ventana y ejecuta el bucle de GPUI (no vuelve hasta cerrar la última ventana).
pub fn run(opts: UiOptions) {
    let shared = Arc::new(Shared {
        t_main: opts.t_main,
        marks: Mutex::new(Marks::default()),
        done: opts.on_first_frame,
        renders: AtomicU64::new(0),
    });
    if let Some(f) = opts.on_stats {
        let sh = shared.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_secs(10));
            f(sh.renders.load(Ordering::Relaxed));
        });
    }
    let title = opts.title;
    gpui_platform::application().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1200.), px(800.)), cx);
        let sh = shared.clone();
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions { title: Some(title.into()), ..Default::default() }),
                ..Default::default()
            },
            move |_window, cx| cx.new(|_| Root { shared: sh, rendered: false }),
        )
        .expect("open_window");
        shared.marks.lock().unwrap().window_created_ms = shared.ms();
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
