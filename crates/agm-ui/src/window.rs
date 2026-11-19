//! Ventana principal: fondo oscuro inmediato y marcas de arranque (story 03).
//! Marcas con `Instant` (QPC en Windows), como en el spike.
use crate::tabs::{WorkspaceConfig, WorkspaceView};
use gpui::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Fondo oscuro de la ventana (se pinta desde el primer frame).
const BG: u32 = 0x0c0c0c; // = fondo del terminal (DEF_BG), sin parpadeo al aparecer la vista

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
    term: Option<Entity<WorkspaceView>>,
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.shared.renders.fetch_add(1, Ordering::Relaxed);
        if !self.rendered {
            self.rendered = true;
            let term = self.term.clone();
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
                // El primer frame ya está presentado: ahora sí se crea la ConPTY (en un hilo de fondo).
                if let Some(t) = term {
                    t.update(_cx, |t, cx| t.go_live(cx));
                }
            });
        }
        let mut root = div().size_full().bg(rgb(BG));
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
    });
    if let Some(f) = opts.on_stats {
        let sh = shared.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_secs(10));
            f(sh.renders.load(Ordering::Relaxed));
        });
    }
    let title = opts.title;
    let saved_win = opts.term.as_ref().and_then(|t| t.ws.window);
    let term_cfg = Mutex::new(opts.term);
    gpui_platform::application().run(move |cx: &mut App| {
        // Story 10: tamaño y posición guardados, si la barra de título cae dentro de alguna pantalla (si la pantalla
        // ya no existe, ventana centrada por defecto).
        let restored = saved_win.and_then(|w| {
            let b = Bounds { origin: point(px(w.x as f32), px(w.y as f32)), size: size(px(w.w as f32), px(w.h as f32)) };
            let grip = point(px(w.x as f32 + (w.w as f32 / 2.).min(200.)), px(w.y as f32 + 12.));
            cx.displays().iter().any(|d| d.bounds().contains(&grip)).then_some((b, w.maximized))
        });
        let bounds = restored.map(|r| r.0).unwrap_or_else(|| Bounds::centered(None, size(px(1200.), px(800.)), cx));
        let wb = if restored.is_some_and(|r| r.1) { WindowBounds::Maximized(bounds) } else { WindowBounds::Windowed(bounds) };
        let sh = shared.clone();
        cx.open_window(
            WindowOptions {
                window_bounds: Some(wb),
                titlebar: Some(TitlebarOptions { title: Some(title.into()), ..Default::default() }),
                ..Default::default()
            },
            move |window, cx| {
                let term = term_cfg.lock().unwrap().take().map(|cfg| {
                    cx.new(|cx| WorkspaceView::new(cfg, window, cx))
                });
                cx.new(|_| Root { shared: sh, rendered: false, term })
            },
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
