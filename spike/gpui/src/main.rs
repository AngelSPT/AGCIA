#![cfg_attr(windows, windows_subsystem = "windows")]
/// Log a fichero (AGM_LOG) porque el exe es de subsistema Windows (sin consola).
#[macro_export]
macro_rules! logln {
    ($($a:tt)*) => {{
        if let Ok(p) = std::env::var("AGM_LOG") {
            use std::io::Write as _;
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
                let _ = writeln!(f, $($a)*);
            }
        }
    }};
}
mod bench;
pub static T_WINDOW: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
pub static T_RENDER: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
mod pty;
mod term;
mod tree;

use futures::StreamExt;
use gpui::*;
use pty::Route;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use term::{SpawnCfg, TermShared, TermView};

pub struct Args {
    pub terminals: usize,
    pub route: Route,
    pub cmd: String,
    pub no_tmux: bool,
    pub bench: Option<String>,
    pub append: bool,
    pub reps: usize,
    pub conpty_flags: u32,
    pub out_dir: Option<String>,
    pub tree_path: String,
    pub tree_wsl: String,
    pub remote_file: Option<String>,
    pub cwd: String,
    pub no_tree: bool,
    pub variant: Option<String>,
    pub n: usize,
}

fn parse_args() -> Args {
    let mut a = Args {
        terminals: 6,
        route: Route::A,
        cmd: "bash".into(),
        no_tmux: false,
        bench: None,
        append: false,
        reps: 10,
        conpty_flags: 0,
        out_dir: None,
        tree_path: r"\\wsl.localhost\Ubuntu\home\angel\PROYECTOS\gestor-multiproyecto\spike\fixtures\big".into(),
        remote_file: None,
        tree_wsl: "/home/angel/PROYECTOS/gestor-multiproyecto/spike/fixtures/big".into(),
        cwd: pty::WSL_CWD.into(),
        no_tree: false,
        variant: None,
        n: 200,
    };
    let v: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < v.len() {
        let nx = |i: &mut usize| {
            *i += 1;
            v.get(*i).cloned().unwrap_or_default()
        };
        match v[i].as_str() {
            "--terminals" => a.terminals = nx(&mut i).parse().unwrap_or(6),
            "--route" => a.route = if nx(&mut i) == "b" { Route::B } else { Route::A },
            "--cmd" => a.cmd = nx(&mut i),
            "--no-tmux" => a.no_tmux = true,
            "--bench" => a.bench = Some(nx(&mut i)),
            "--append" => a.append = true,
            "--reps" => a.reps = nx(&mut i).parse().unwrap_or(10),
            "--conpty-flags" => a.conpty_flags = nx(&mut i).parse().unwrap_or(0),
            "--out-dir" => a.out_dir = Some(nx(&mut i)),
            "--remote-file" => a.remote_file = Some(nx(&mut i)),
            "--tree-wsl" => a.tree_wsl = nx(&mut i),
            "--tree-path" => a.tree_path = nx(&mut i),
            "--cwd" => a.cwd = nx(&mut i),
            "--no-tree" => a.no_tree = true,
            "--n" => a.n = nx(&mut i).parse().unwrap_or(200),
            "--variant" => a.variant = Some(nx(&mut i)),
            _ => {}
        }
        i += 1;
    }
    a
}

struct AppView {
    tree: Arc<Mutex<tree::TreeState>>,
    terms: Vec<Entity<TermView>>,
    cols: usize,
    focused: usize,
    scroll: UniformListScrollHandle,
}

impl AppView {
    fn set_focus(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if i != self.focused {
            self.terms[self.focused].read(cx).shared.send_focus(false);
        }
        self.focused = i;
        let (f, sh) = {
            let t = self.terms[i].read(cx);
            (t.focus.clone(), t.shared.clone())
        };
        f.focus(window, cx);
        sh.send_focus(window.is_window_active());
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // el foco real puede cambiar por clic dentro de un terminal
        for (i, t) in self.terms.iter().enumerate() {
            let t = t.read(cx);
            if t.focus.is_focused(window) && i != self.focused {
                let old = self.focused;
                self.focused = i;
                self.terms[old].read(cx).shared.send_focus(false);
            }
        }
        T_RENDER.get_or_init(Instant::now);
        let act = window.is_window_active();
        for (i, t) in self.terms.iter().enumerate() {
            t.read(cx).shared.send_focus(act && i == self.focused);
        }

        let (count, status) = {
            let t = self.tree.lock().unwrap();
            (t.visible.len(), t.status())
        };
        let tree_panel = div()
            .w(px(280.))
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(0x1b1b1b))
            .border_r_1()
            .border_color(rgb(0x333333))
            .child(div().px_2().py_1().text_size(px(12.)).text_color(rgb(0x9a9a9a)).child(status))
            .child(
                uniform_list(
                    "tree",
                    count,
                    cx.processor(|this: &mut AppView, range: std::ops::Range<usize>, _w, cx| {
                        let t = this.tree.lock().unwrap();
                        range
                            .filter_map(|vi| {
                                let ei = *t.visible.get(vi)?;
                                let e = &t.entries[ei];
                                let label = format!("{}{}{}", " ".repeat(e.depth * 2), if e.is_dir { if t.collapsed.contains(&ei) { "▸ " } else { "▾ " } } else { "  " }, e.name);
                                Some(
                                    div()
                                        .id(("e", ei))
                                        .px_2()
                                        .h(px(18.))
                                        .text_size(px(12.))
                                        .font_family("Cascadia Mono")
                                        .text_color(if e.is_dir { rgb(0xdcdcaa) } else { rgb(0xcccccc) })
                                        .hover(|s| s.bg(rgb(0x2a2a2a)))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.tree.lock().unwrap().toggle(ei);
                                            cx.notify();
                                        }))
                                        .child(label),
                                )
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.scroll)
                .flex_1(),
            );

        let n = self.terms.len();
        let cols = self.cols;
        let mut grid = div().flex_1().h_full().flex().flex_col().bg(rgb(0x000000));
        let mut idx = 0;
        while idx < n {
            let mut row = div().flex_1().flex().flex_row();
            for _ in 0..cols {
                if idx < n {
                    let focused = idx == self.focused;
                    row = row.child(
                        div()
                            .flex_1()
                            .h_full()
                            .overflow_hidden()
                            .border_1()
                            .border_color(if focused { rgb(0x3b78ff) } else { rgb(0x222222) })
                            .child(self.terms[idx].clone()),
                    );
                    idx += 1;
                } else {
                    row = row.child(div().flex_1());
                }
            }
            grid = grid.child(row);
        }
        div().size_full().flex().flex_row().bg(rgb(0x000000)).child(tree_panel).child(grid)
    }
}

fn main() {
    let t_main = Instant::now();
    let args = Arc::new(parse_args());
    let helper = if args.route == Route::B { Some(pty::Helper::start()) } else { None };
    let conpty = if args.route == Route::A { Some(pty::ConptyApi::load()) } else { None };
    if let Some(c) = &conpty {
        crate::logln!("conpty.dll cargado: {}", c.dll_path);
    }
    let args2 = args.clone();
    gpui_platform::application().run(move |cx: &mut App| {
        let args = args2;
        let (wtx, mut wrx) = futures::channel::mpsc::unbounded::<usize>();
        let shareds: Vec<Arc<TermShared>> = (0..args.terminals)
            .map(|i| {
                TermShared::new(
                    i,
                    wtx.clone(),
                    SpawnCfg {
                        route: args.route,
                        cmd: args.cmd.clone(),
                        no_tmux: args.no_tmux,
                        cwd: args.cwd.clone(),
                        helper: helper.clone(),
                        conpty: conpty.clone(),
                        conpty_flags: args.conpty_flags,
                    },
                )
            })
            .collect();
        let tree = Arc::new(Mutex::new(tree::TreeState::default()));
        if !args.no_tree {
            tree::spawn_listing(tree.clone(), args.tree_path.clone(), wtx.clone());
        }
        let cols = ((args.terminals as f32).sqrt().ceil() as usize).max(1);
        let bounds = Bounds::centered(None, size(px(1600.), px(900.)), cx);
        let sh = shareds.clone();
        let tree2 = tree.clone();
        let win = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions { title: Some("spike-gpui".into()), ..Default::default() }),
                    ..Default::default()
                },
                move |window, cx| {
                    let terms: Vec<Entity<TermView>> = sh.iter().map(|s| cx.new(|cx| TermView::new(s.clone(), cx))).collect();
                    let view = cx.new(|cx| {
                        cx.observe_window_activation(window, |this: &mut AppView, window, cx| {
                            let i = this.focused;
                            this.set_focus(i, window, cx);
                        })
                        .detach();
                        AppView { tree: tree2, terms, cols, focused: 0, scroll: UniformListScrollHandle::new() }
                    });
                    view.update(cx, |v, cx| v.set_focus(0, window, cx));
                    view
                },
            )
            .expect("open_window");
        T_WINDOW.get_or_init(Instant::now);
        // wake-ups desde hilos lectores → notify del terminal correspondiente
        let win2 = win.clone();
        let sh3 = shareds.clone();
        cx.spawn(async move |cx| {
            while let Some(id) = wrx.next().await {
                let _ = win2.update(cx, |v, _w, cx| {
                    if id == usize::MAX {
                        cx.notify();
                    } else if let Some(t) = v.terms.get(id) {
                        t.update(cx, |_, cx| cx.notify());
                    }
                });
            }
            let _ = &sh3;
        })
        .detach();
        if args.bench.is_some() {
            // vigilante: ningún benchmark debe colgar la sesión
            std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_secs(420));
                logln!("watchdog: tiempo agotado");
                std::process::exit(3);
            });
        }
        if std::env::var("AGM_STATS").is_ok() {
            // contadores de reposo: cada 10 s, lecturas de PTY, bytes y paints por terminal (log AGM_LOG)
            let sh = shareds.clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_secs(10));
                let r: Vec<String> = sh.iter().map(|s| format!("t{}: reads={} bytes={} paints={}", s.id, s.reads.load(std::sync::atomic::Ordering::Relaxed), s.bytes_total.load(std::sync::atomic::Ordering::Relaxed), s.paints.load(std::sync::atomic::Ordering::Relaxed))).collect();
                logln!("stats {}", r.join(" | "));
            });
        }
        cx.activate(true);
        if let Some(scn) = args.bench.clone() {
            let a = args.clone();
            let tr = tree.clone();
            std::thread::spawn(move || {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| bench::run(scn, a, shareds, tr, t_main)));
                if r.is_err() {
                    logln!("panic en el hilo de bench");
                    std::process::exit(4);
                }
            });
        }
    });
}
