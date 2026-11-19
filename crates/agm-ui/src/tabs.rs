//! Espacio de trabajo con pestañas de proyecto (story 08): barra de pestañas + un `TermView` por pestaña.
//! El modelo (orden, sesiones, rutas) vive en `agm_core::model`; aquí solo se pinta y se cablean los atajos.
//!
//! Atajos (se interceptan en fase de captura, antes de que el terminal los reciba):
//! `Ctrl+Shift+T` abrir carpeta · `Ctrl+Shift+W` cerrar pestaña (la sesión tmux sigue viva) ·
//! `Ctrl+Shift+K` cerrar y matar la sesión tmux · `Ctrl+Shift+←/→` reordenar · `Ctrl+PgUp/PgDn` o
//! `Ctrl+(Shift+)Tab` cambiar. También: clic, `×`, `+` y arrastrar una pestaña sobre otra.
use crate::term_view::{TermConfig, TermView};
use agm_core::model::{self, LiveSession, Tab, Workspace};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::sync::Arc;

const BAR_BG: u32 = 0x141414;
const TAB_BG: u32 = 0x1d1d1d;
const TAB_ACTIVE: u32 = 0x303030;
const FG: u32 = 0xd0d0d0;
const FG_DIM: u32 = 0x8a8a8a;
const ACCENT: u32 = 0x4f8cff;

/// Lo que aporta la app (el crate de UI no conoce wsl/tmux ni el disco).
pub struct WorkspaceConfig {
    pub ws: Workspace,
    /// Comando por defecto de las pestañas nuevas.
    pub cmd: String,
    /// Cómo abrir el terminal de una pestaña.
    pub make_term: Box<dyn Fn(&Tab) -> TermConfig>,
    /// Se llama tras cada cambio de pestañas/orden/activa (la app persiste `state.json`).
    pub persist: Arc<dyn Fn(&Workspace)>,
    /// Mata la sesión tmux de una pestaña (solo a petición explícita).
    pub kill: Arc<dyn Fn(&Tab)>,
    /// Valida una carpeta elegida (p.ej. que exista); `Err` = mensaje para la barra.
    pub check: Arc<dyn Fn(&str) -> Result<(), String>>,
    /// Sesiones vivas del servidor tmux (nombre + carpeta), para no reenganchar la de otra carpeta homónima.
    pub live: Arc<dyn Fn() -> Vec<LiveSession>>,
    pub log: Arc<dyn Fn(String)>,
}

struct Entry {
    view: Entity<TermView>,
    started: bool,
}

pub struct WorkspaceView {
    ws: Workspace,
    views: Vec<Entry>,
    cfg: WorkspaceConfig,
    /// Enfocar el terminal activo en el siguiente render (hace falta `Window`).
    focus_pending: bool,
    /// Si el primer frame ya se presentó (antes de eso no se crea ninguna ConPTY, architecture §5).
    live: bool,
    notice: Option<String>,
    /// Foco del contenedor raíz: lo toma cuando no hay pestañas, para que `Ctrl+Shift+T` siga funcionando.
    focus: FocusHandle,
    /// Desplazamiento horizontal de la barra (muchas pestañas) y última pestaña activa mostrada.
    bar_scroll: ScrollHandle,
    /// Fotogramas restantes en que se reclama el desplazamiento a la pestaña activa.
    scroll_retry: u8,
    shown_active: Option<usize>,
    /// Gancho de pruebas (`AGM_TEST_SCRIPT`): acciones separadas por `,` que se ejecutan una vez tras el primer
    /// frame, p.ej. `activate:1,move:1:0,close:2,kill:0,open:/tmp/x`. Permite verificar sin teclado sintético.
    script: Option<String>,
}

#[derive(Clone)]
struct DragTab(usize, String);
struct DragGhost(String);
impl Render for DragGhost {
    fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().px_3().py_1().bg(rgb(TAB_ACTIVE)).text_color(rgb(FG)).text_size(px(13.)).rounded_sm().child(self.0.clone())
    }
}

fn title(t: &Tab) -> String {
    match model::parse_session(&t.session) {
        Some((_, n)) if n > 0 => format!("{} #{n}", t.project),
        _ => t.project.clone(),
    }
}

impl WorkspaceView {
    pub fn new(mut cfg: WorkspaceConfig, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ws = std::mem::take(&mut cfg.ws);
        let views = ws.tabs.iter().map(|t| Entry { view: cx.new(|cx| TermView::new((cfg.make_term)(t), window, cx)), started: false }).collect();
        WorkspaceView { ws, views, cfg, focus_pending: true, live: false, notice: None, focus: cx.focus_handle(), bar_scroll: ScrollHandle::new(), scroll_retry: 0, shown_active: None, script: std::env::var("AGM_TEST_SCRIPT").ok().filter(|s| !s.is_empty()) }
    }

    /// Tras el primer frame: arranca solo la pestaña activa (las demás, al activarse: arranque y reposo baratos).
    pub fn go_live(&mut self, cx: &mut Context<Self>) {
        self.live = true;
        self.ensure_started(cx);
    }

    fn ensure_started(&mut self, cx: &mut Context<Self>) {
        if !self.live {
            return;
        }
        if let Some(e) = self.views.get_mut(self.ws.active) {
            if !e.started {
                e.started = true;
                e.view.update(cx, |t, cx| t.start(cx));
            }
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        (self.cfg.persist)(&self.ws);
        self.ensure_started(cx);
        self.focus_pending = true;
        cx.notify();
    }

    /// Abre una pestaña por carpeta (ruta Windows o Linux).
    pub fn open_folder(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(e) = (self.cfg.check)(path) {
            self.notice = Some(e);
            cx.notify();
            return;
        }
        let live = (self.cfg.live)();
        match self.ws.open_folder(path, &self.cfg.cmd, &live) {
            Ok(i) => {
                (self.cfg.log)(format!("pestaña abierta: {} cwd={} sesion={}", path, self.ws.tabs[i].cwd, self.ws.tabs[i].session));
                let tc = (self.cfg.make_term)(&self.ws.tabs[i]);
                self.views.push(Entry { view: cx.new(|cx| TermView::new(tc, window, cx)), started: false });
                self.notice = None;
                self.changed(cx);
            }
            Err(e) => {
                self.notice = Some(e);
                cx.notify();
            }
        }
    }

    /// Selector nativo de carpeta (admite varias a la vez); cada una abre una pestaña.
    fn pick_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: true, prompt: Some("Abrir carpeta de proyecto".into()) });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                let _ = this.update_in(cx, |this, window, cx| {
                    for p in paths {
                        this.open_folder(&p.to_string_lossy(), window, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn close_active(&mut self, kill: bool, cx: &mut Context<Self>) {
        self.close_at(self.ws.active, kill, cx);
    }

    fn close_at(&mut self, i: usize, kill: bool, cx: &mut Context<Self>) {
        let Some(t) = self.ws.close(i) else { return };
        self.views.remove(i); // al soltar la vista se cierra la ConPTY; la sesión tmux sigue viva
        (self.cfg.log)(format!("pestaña cerrada: sesion={} kill={kill}", t.session));
        if kill {
            (self.cfg.kill)(&t);
        }
        self.changed(cx);
    }

    fn move_tab(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if from >= self.views.len() || to >= self.views.len() || from == to {
            return;
        }
        self.ws.move_tab(from, to);
        let e = self.views.remove(from);
        self.views.insert(to, e);
        self.changed(cx);
    }

    fn activate(&mut self, i: usize, cx: &mut Context<Self>) {
        if i < self.views.len() {
            self.ws.activate(i);
            self.changed(cx);
        }
    }

    fn run_script(&mut self, sc: &str, window: &mut Window, cx: &mut Context<Self>) {
        let steps: Vec<String> = sc.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        cx.spawn_in(window, async move |this, cx| {
            for step in steps {
                cx.background_executor().timer(std::time::Duration::from_millis(2500)).await; // deja arrancar cada sesión
                if this.update_in(cx, |this, window, cx| this.run_step(&step, window, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn run_step(&mut self, step: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (op, arg) = step.split_once(':').unwrap_or((step, ""));
        let idx = |a: &str| a.parse::<usize>().unwrap_or(usize::MAX);
        (self.cfg.log)(format!("script: {step}"));
        match op {
            "activate" => self.activate(idx(arg), cx),
            "move" => {
                let (f, t) = arg.split_once(':').unwrap_or(("", ""));
                self.move_tab(idx(f), idx(t), cx)
            }
            "close" => self.close_at(idx(arg), false, cx),
            "kill" => self.close_at(idx(arg), true, cx),
            "open" => self.open_folder(arg, window, cx),
            _ => (self.cfg.log)(format!("script: paso desconocido {step}")),
        }
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        if !m.control || m.alt || m.platform {
            return;
        }
        let n = self.ws.tabs.len();
        let a = self.ws.active;
        let handled = match (ks.key.as_str(), m.shift) {
            ("t", true) => {
                self.pick_folder(window, cx);
                true
            }
            ("w", true) => {
                self.close_active(false, cx);
                true
            }
            ("k", true) => {
                self.close_active(true, cx);
                true
            }
            ("left", true) if n > 1 => {
                self.move_tab(a, if a == 0 { n - 1 } else { a - 1 }, cx);
                true
            }
            ("right", true) if n > 1 => {
                self.move_tab(a, (a + 1) % n, cx);
                true
            }
            ("pageup", false) | ("tab", true) if n > 1 => {
                self.activate(if a == 0 { n - 1 } else { a - 1 }, cx);
                true
            }
            ("pagedown", false) | ("tab", false) if n > 1 => {
                self.activate((a + 1) % n, cx);
                true
            }
            _ => false,
        };
        if handled {
            cx.stop_propagation();
        }
    }
}

impl Render for WorkspaceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.focus_pending {
            self.focus_pending = false;
            match self.views.get(self.ws.active) {
                Some(e) => e.view.read(cx).focus_handle().focus(window, cx),
                None => self.focus.focus(window, cx),
            }
        }
        if self.live {
            if let Some(sc) = self.script.take() {
                self.run_script(&sc, window, cx);
            }
        }
        let active = self.ws.active;
        if self.shown_active != Some(active) && !self.ws.tabs.is_empty() {
            self.shown_active = Some(active);
            self.scroll_retry = 4;
        }
        // En las primeras pasadas la barra aún no tiene medidas (al restaurar muchas pestañas el desplazamiento
        // se perdía): se reclama la pestaña activa unos fotogramas seguidos.
        if self.scroll_retry > 0 && !self.ws.tabs.is_empty() {
            self.scroll_retry -= 1;
            self.bar_scroll.scroll_to_item(active);
            cx.notify();
        }
        // Las pestañas se desplazan dentro de su propio contenedor; el `+` y el aviso quedan siempre visibles.
        let mut tabs_bar = div().id("barra").overflow_x_scroll().track_scroll(&self.bar_scroll).flex().flex_row().items_center().flex_1().min_w_0().h_full().gap_px();
        for (i, t) in self.ws.tabs.iter().enumerate() {
            let label = title(t);
            let on = i == active;
            let tip = format!("{}  ·  {}", t.origin_or_cwd(), t.session);
            tabs_bar = tabs_bar.child(
                div()
                    .id(("tab", i))
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .h(px(26.))
                    .pl_3()
                    .pr_1()
                    .rounded_sm()
                    .bg(rgb(if on { TAB_ACTIVE } else { TAB_BG }))
                    .text_size(px(13.))
                    .text_color(rgb(if on { FG } else { FG_DIM }))
                    .cursor_pointer()
                    .when(on, |d| d.border_b_2().border_color(rgb(ACCENT)))
                    .tooltip(move |_w, cx| cx.new(|_| DragGhost(tip.clone())).into())
                    .on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| this.activate(i, cx)))
                    .on_drag(DragTab(i, label.clone()), |d, _pos, _w, cx| cx.new(|_| DragGhost(d.1.clone())))
                    .drag_over::<DragTab>(|s, _, _, _| s.bg(rgb(0x3a4a66)))
                    .on_drop(cx.listener(move |this, d: &DragTab, _w, cx| this.move_tab(d.0, i, cx)))
                    .child(label)
                    .child(
                        div()
                            .id(("close", i))
                            .px_1()
                            .rounded_sm()
                            .text_color(rgb(FG_DIM))
                            .hover(|s| s.bg(rgb(0x4a2a2a)).text_color(rgb(0xffffff)))
                            .on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| {
                                cx.stop_propagation();
                                this.close_at(i, false, cx)
                            }))
                            .child("×"),
                    ),
            );
        }
        let mut bar = div().flex().flex_row().items_center().h(px(32.)).w_full().flex_none().bg(rgb(BAR_BG)).px_1().child(tabs_bar).child(
            div()
                .id("nueva")
                .flex_none()
                .px_2()
                .h(px(26.))
                .flex()
                .items_center()
                .rounded_sm()
                .text_size(px(15.))
                .text_color(rgb(FG_DIM))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(TAB_ACTIVE)).text_color(rgb(FG)))
                .on_click(cx.listener(|this, _e: &ClickEvent, w, cx| this.pick_folder(w, cx)))
                .child("+"),
        );
        if let Some(n) = &self.notice {
            bar = bar.child(div().ml_3().text_size(px(12.)).text_color(rgb(0xe0a050)).child(n.clone()));
        }
        let body = match self.views.get(active) {
            Some(e) => div().flex_1().min_h_0().w_full().child(e.view.clone()),
            None => div().flex_1().w_full().flex().items_center().justify_center().text_color(rgb(FG_DIM)).child("Ctrl+Shift+T: abrir una carpeta de proyecto"),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x0c0c0c))
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, w, cx| this.on_key(ev, w, cx)))
            .child(bar)
            .child(body)
    }
}

trait TabExt {
    fn origin_or_cwd(&self) -> &str;
}
impl TabExt for Tab {
    fn origin_or_cwd(&self) -> &str {
        if self.origin.is_empty() { &self.cwd } else { &self.origin }
    }
}
