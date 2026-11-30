//! Demo y medición de `md_view` (story 102). Sin proyecto, helper ni sesiones: pinta un archivo Markdown en una ventana.
//!
//!   md_demo --file docs/manual-usuario.md [--repeat N] [--lines N] [--scroll-to <id>] [--size WxH] [--stats-secs S]
//!
//! Imprime en stdout `PRIMER_FRAME_MS=<ms>` (desde justo antes de crear la vista hasta su primer frame presentado: parseo +
//! aplanado + formado de lo visible) y, con `--stats-secs S`, una línea `renders=<n>` cada segundo durante S segundos
//! (en reposo debe quedar fija: cero repintados). Compilar con `--features test-hooks`.
use agm_ui::md_view::{LinkTarget, MdContext, MdView, RENDERS};
use gpui::*;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

macro_rules! font {
    ($n:literal) => {
        include_bytes!(concat!("../../agm-app/assets/fonts/", $n)) as &'static [u8]
    };
}

struct Root {
    view: Entity<MdView>,
    t_view: Instant,
    reported: bool,
    scroll_to: Option<String>,
    stats_secs: u64,
    /// QA 102: cambio de tema en caliente (`--theme2 <id>` tras `--theme2-ms` ms, 2500 por defecto).
    theme2: Option<(agm_theme::ThemeId, u64)>,
}

fn theme_id(s: &str) -> agm_theme::ThemeId {
    match s {
        "light" => agm_theme::ThemeId::Light,
        "vscode" => agm_theme::ThemeId::VsCode,
        _ => agm_theme::ThemeId::Dark,
    }
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        if !self.reported {
            self.reported = true;
            let t0 = self.t_view;
            let view = self.view.clone();
            let id = self.scroll_to.take();
            let stats = self.stats_secs;
            if let Some((id, ms)) = self.theme2.take() {
                window.on_next_frame(move |_w, cx| {
                    cx.spawn(async move |cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(ms))
                            .await;
                        cx.update(|cx| {
                            agm_ui::theme::set_theme(id, cx);
                            println!("THEME2 aplicado");
                        });
                    })
                    .detach();
                });
            }
            window.on_next_frame(move |_w, cx| {
                println!("PRIMER_FRAME_MS={:.1}", t0.elapsed().as_secs_f64() * 1000.0);
                if let Some(id) = id {
                    let ok = view.update(cx, |v, cx| v.scroll_to_heading(&id, cx));
                    println!("SCROLL_TO {id} -> {ok}");
                }
                if stats > 0 {
                    cx.spawn(async move |cx| {
                        // dejar que el salto y la barra se asienten antes de contar
                        cx.background_executor().timer(Duration::from_secs(3)).await;
                        for _ in 0..stats {
                            println!("renders={}", RENDERS.load(Ordering::Relaxed));
                            cx.background_executor().timer(Duration::from_secs(1)).await;
                        }
                        println!("renders={}", RENDERS.load(Ordering::Relaxed));
                        println!("STATS_FIN");
                    })
                    .detach();
                }
            });
        }
        div().size_full().child(self.view.clone())
    }
}

fn arg(name: &str) -> Option<String> {
    let a: Vec<String> = std::env::args().collect();
    a.iter()
        .position(|x| x == name)
        .and_then(|i| a.get(i + 1).cloned())
}

fn main() {
    let file = arg("--file").unwrap_or_else(|| "docs/manual-usuario.md".into());
    let mut text = std::fs::read_to_string(&file).expect("no se pudo leer --file");
    let base = std::path::Path::new(&file)
        .parent()
        .map(|p| p.to_path_buf());
    if let Some(n) = arg("--repeat").and_then(|n| n.parse::<usize>().ok()) {
        text = text.repeat(n);
    }
    if let Some(n) = arg("--lines").and_then(|n| n.parse::<usize>().ok()) {
        let one = text.clone();
        while text.lines().count() < n {
            text.push_str(&one);
        }
        text = text.lines().take(n).collect::<Vec<_>>().join("\n");
    }
    let (w, h) = arg("--size")
        .and_then(|s| {
            let (a, b) = s.split_once('x')?;
            Some((a.parse::<f32>().ok()?, b.parse::<f32>().ok()?))
        })
        .unwrap_or((1000.0, 800.0));
    let scroll_to = arg("--scroll-to");
    let stats_secs = arg("--stats-secs")
        .and_then(|n| n.parse::<u64>().ok())
        .unwrap_or(0);
    let src: Arc<str> = Arc::from(text);
    let theme1 = arg("--theme").map(|t| theme_id(&t));
    let theme2 = arg("--theme2").map(|t| {
        (
            theme_id(&t),
            arg("--theme2-ms")
                .and_then(|n| n.parse().ok())
                .unwrap_or(2500u64),
        )
    });
    gpui_platform::application().run(move |cx: &mut App| {
        if let Some(id) = theme1 {
            agm_ui::theme::set_theme(id, cx);
        }
        let ts = cx.text_system().clone();
        let adder =
            |b: Vec<std::borrow::Cow<'static, [u8]>>| ts.add_fonts(b).map_err(|e| e.to_string());
        let probe = |n: &str| ts.all_font_names().iter().any(|x| x == n);
        let bytes = agm_ui::fonts::FontBytes {
            ui_first: vec![
                font!("SpaceGrotesk-Regular.ttf"),
                font!("SpaceGrotesk-Medium.ttf"),
            ],
            ui_late: vec![font!("SpaceGrotesk-Bold.ttf")],
            mono: vec![
                font!("JetBrainsMonoNLNerdFontMono-Regular.ttf"),
                font!("JetBrainsMonoNLNerdFontMono-Bold.ttf"),
            ],
        };
        let log = |s: String| eprintln!("{s}");
        agm_ui::fonts::register_ui(&adder, &bytes, false, &log);
        agm_ui::fonts::register_mono(&adder, &probe, &bytes, true, false, &log);
        let bounds = Bounds::centered(None, size(px(w), px(h)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("md_demo (AGCIA story 102)".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |_window, cx| {
                let t_view = Instant::now();
                let mut ctx = MdContext::new(|t: LinkTarget, _cx| println!("ON_LINK {t:?}"));
                if let Some(b) = base {
                    ctx = ctx.with_base_dir(b);
                }
                let view = cx.new(|cx| MdView::new(src, ctx, cx));
                println!(
                    "NEW_MS={:.1} (parseo + aplanado + estimación)",
                    t_view.elapsed().as_secs_f64() * 1000.0
                );
                cx.new(|_| Root {
                    view,
                    t_view,
                    reported: false,
                    scroll_to,
                    stats_secs,
                    theme2,
                })
            },
        )
        .expect("open_window");
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}
