//! Espacio de trabajo con pestañas de proyecto (story 08): barra de pestañas + un `TermView` por pestaña.
//! El modelo (orden, sesiones, rutas) vive en `agm_core::model`; aquí solo se pinta y se cablean los atajos.
//!
//! Atajos (se interceptan en fase de captura, antes de que el terminal los reciba):
//! `Ctrl+Shift+T` abrir carpeta · `Ctrl+Shift+W` cerrar pestaña (mata las sesiones tmux de TODOS sus paneles; cerrar la
//! ventana no mata nada) ·
//! `Ctrl+Shift+F` mostrar/ocultar el árbol de archivos (story 13) · `Ctrl+Shift+P` paleta de archivos (`Ctrl+P` solo con el foco
//! fuera del terminal; en el terminal sigue a readline/claude, story 20) · `Ctrl+Shift+K` igual que `Ctrl+Shift+W` · `Ctrl+Shift+←/→` reordenar · `Ctrl+PgUp/PgDn` o
//! `Ctrl+(Shift+)Tab` cambiar. También: clic, `×`, `+` y arrastrar una pestaña sobre otra.
//!
//! Paneles (story 09, `panes.rs`): `Ctrl+Shift+D` dividir a la derecha · `Ctrl+Shift+E` dividir abajo (ambos con el
//! comando de la pestaña, `claude`) · `Ctrl+Shift+B` / `Ctrl+Shift+N` lo mismo con bash · `Ctrl+Shift+X` cerrar el panel
//! (mata su sesión tmux) · `Alt+Shift+flechas` mover el foco · arrastrar un separador redimensiona.
use crate::code_view::{CodeEvent, CodeView};
use crate::input_gate::{InputGate, ModalGuard, ModalSink, ModalText};
use crate::palette::{PaletteEvent, PaletteView};
use crate::panes::{self, TabPanes};
use crate::term_view::{TermConfig, TermView};
use crate::tree_view::{TreeEvent, TreeView};
use agm_core::layout::{Axis, Dir, PaneKind};
use agm_core::model::{self, LiveSession, Tab, Workspace};
use agm_core::tree::{HelperPool, Root};
use agm_core::sessions::{self, Killer, KillTracker};
use agm_core::state::WindowState;
use std::collections::HashMap;
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::sync::Arc;

const BAR_BG: u32 = 0x141414;
const TAB_BG: u32 = 0x1d1d1d;
const TAB_ACTIVE: u32 = 0x303030;
const FG: u32 = 0xd0d0d0;
const FG_DIM: u32 = 0x8a8a8a;
const ACCENT: u32 = 0x4f8cff;

/// Árbol de archivos (story 13): qué carpeta muestra cada pestaña y el helper compartido por distro.
pub struct TreeConfig {
    pub pool: Arc<HelperPool>,
    /// Raíz del árbol de una pestaña (`None` = sin carpeta, sin árbol).
    pub root_for: Arc<dyn Fn(&Tab) -> Option<Root>>,
}

/// Lo que aporta la app (el crate de UI no conoce wsl/tmux ni el disco).
pub struct WorkspaceConfig {
    pub ws: Workspace,
    /// Comando por defecto de las pestañas nuevas.
    pub cmd: String,
    /// Cómo abrir el terminal de una pestaña.
    pub make_term: Box<dyn Fn(&Tab) -> TermConfig>,
    /// Se llama tras cada cambio de pestañas/orden/activa (la app persiste `state.json`).
    pub persist: Arc<dyn Fn(&Workspace)>,
    /// Mata una sesión tmux por nombre (`true` = ya no existe). Se llama en hilos de fondo al cerrar una pestaña o un panel.
    pub kill: Killer,
    /// Conjunto de sesiones con el kill en vuelo (no se reutiliza su nombre) y anotación de los fallidos (story 19).
    pub tracker: Arc<KillTracker>,
    /// Valida una carpeta elegida (p.ej. que exista); `Err` = mensaje para la barra.
    pub check: Arc<dyn Fn(&str) -> Result<(), String>>,
    /// Sesiones vivas del servidor tmux (nombre + carpeta), para no reenganchar la de otra carpeta homónima.
    pub live: Arc<dyn Fn() -> Vec<LiveSession> + Send + Sync>,
    pub log: Arc<dyn Fn(String)>,
    pub tree: Option<TreeConfig>,
}

pub struct WorkspaceView {
    ws: Workspace,
    views: Vec<TabPanes>,
    cfg: WorkspaceConfig,
    /// Enfocar el terminal activo en el siguiente render (hace falta `Window`).
    focus_pending: bool,
    /// Dónde devolver el foco al cerrar la paleta (el que tenía al abrirla; tras Enter con resultado, el visor).
    restore: Restore,
    /// Foco que tenía al abrir la paleta (se copia a `restore` al cerrarla con Esc/Enter).
    prev_focus: Restore,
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
    #[cfg(feature = "test-hooks")]
    script: Option<String>,
    /// Árboles de archivos por sesión (clave única por pestaña); se crean al mostrar la pestaña y se podan al cerrarla.
    trees: HashMap<String, Entity<TreeView>>,
    tree_visible: bool,
    /// Visores de código por sesión de pestaña (story 14): se crean al abrir un archivo o al restaurar `Tab::file`.
    viewers: HashMap<String, Entity<CodeView>>,
    /// Búsqueda rápida de archivos por nombre (Ctrl+Shift+P, story 14/20).
    palette: Option<PaletteSlot>,
    /// Tamaño y posición de la ventana (story 10), actualizados al moverla/redimensionarla.
    win: Option<WindowState>,
    /// Generación del guardado con retardo: solo el último temporizador pendiente guarda (debounce).
    save_gen: u64,
    /// Puerta de entrada de ESTA ventana (story 19): la comparten sus terminales y la cierra el modal abierto.
    gate: InputGate,
}

/// Paleta abierta: la vista (consulta, índice, resultados), la pestaña a la que pertenece y lo que la mantiene viva.
/// Soltar el slot (Esc, Enter, cambio/cierre de pestaña, destrucción de la vista) suelta su `ModalGuard`: el terminal
/// vuelve a recibir texto y se retira el receptor del texto desviado.
#[derive(Clone, Copy, PartialEq)]
enum Restore {
    Terminal,
    Tree,
    Viewer,
}

struct PaletteSlot {
    view: Entity<PaletteView>,
    session: String,
    _guard: ModalGuard,
    _sub: Subscription,
}

#[derive(Clone)]
struct DragTab(usize, String);
struct DragGhost(String);
impl Render for DragGhost {
    fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().px_3().py_1().bg(rgb(TAB_ACTIVE)).text_color(rgb(FG)).text_size(px(13.)).rounded_sm().child(self.0.clone())
    }
}

/// Título de la pestaña: el nombre del proyecto (nunca el sufijo de la sesión: al cerrar el panel 0 la sesión de la
/// pestaña pasa a ser la de otro panel y el título no debe cambiar; QA 09 obs. 2).
fn title(t: &Tab) -> String {
    t.project.clone()
}

impl WorkspaceView {
    pub fn new(mut cfg: WorkspaceConfig, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut ws = std::mem::take(&mut cfg.ws);
        let gate = InputGate::new();
        // Story 10: cada pestaña recupera sus paneles y divisiones (las vistas se crean ya, pero ninguna PTY hasta `go_live`).
        let views = ws.tabs.iter().map(|t| TabPanes::restore(t, |pt| cx.new(|cx| TermView::new((cfg.make_term)(pt), gate.clone(), window, cx)))).collect();
        for t in ws.tabs.iter_mut() {
            t.layout = None; // el layout vivo es el de `views`
        }
        let tree_visible = !ws.tree_hidden;
        let win = Some(win_state(window));
        // Al cerrar la ventana se guarda el estado (además del guardado en cada cambio).
        let me = cx.weak_entity();
        window.on_window_should_close(cx, move |_w, cx| {
            let _ = me.update(cx, |this, _| this.save_now());
            true
        });
        // Mover/redimensionar la ventana: guardado con retardo.
        cx.observe_window_bounds(window, |this, window, cx| {
            let w = win_state(window);
            if this.win != Some(w) {
                this.win = Some(w);
                this.save_soon(cx);
            }
        })
        .detach();
        WorkspaceView { ws, views, cfg, focus_pending: true, restore: Restore::Terminal, prev_focus: Restore::Terminal, live: false, notice: None, focus: cx.focus_handle(), bar_scroll: ScrollHandle::new(), scroll_retry: 0, shown_active: None, #[cfg(feature = "test-hooks")] script: std::env::var("AGM_TEST_SCRIPT").ok().filter(|s| !s.is_empty()), trees: HashMap::new(), tree_visible, viewers: HashMap::new(), palette: None, win, save_gen: 0, gate }
    }

    /// Foto del estado a guardar: pestañas con su layout vivo, árbol visible y ventana.
    fn snapshot(&self) -> Workspace {
        let mut ws = self.ws.clone();
        for (t, tp) in ws.tabs.iter_mut().zip(&self.views) {
            t.layout = Some(tp.export());
        }
        ws.tree_hidden = !self.tree_visible;
        ws.window = self.win;
        ws
    }

    /// Guarda ya (cambio estructural o cierre de la ventana). Invalida cualquier guardado con retardo pendiente.
    fn save_now(&mut self) {
        self.save_gen += 1;
        (self.cfg.persist)(&self.snapshot());
    }

    /// Guarda dentro de unos instantes (debounce): arrastres de separador, foco, mover/redimensionar la ventana.
    fn save_soon(&mut self, cx: &mut Context<Self>) {
        self.save_gen += 1;
        let gen = self.save_gen;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
            let _ = this.update(cx, |this, _| {
                if this.save_gen == gen {
                    this.save_now();
                }
            });
        })
        .detach();
    }

    /// Tras el primer frame: arranca los paneles, primero los de la pestaña activa (story 10: restauración).
    pub fn go_live(&mut self, cx: &mut Context<Self>) {
        self.live = true;
        // Carga de syntaxes/temas fuera del primer frame y del hilo de UI (NFR-1).
        std::thread::spawn(agm_core::viewer::preload);
        // Story 19: kills fallidos de una ejecución anterior (solo lo anotado por la app; nunca las sesiones de las
        // pestañas y paneles restaurados).
        let protected = self.live_sessions();
        let n = sessions::retry_pending(&self.cfg.tracker, &protected, self.cfg.kill.clone()).len();
        if n > 0 {
            (self.cfg.log)(format!("kill-session: reintentando {n} sesión(es) huérfana(s) de una ejecución anterior"));
        }
        self.ensure_started(cx);
        self.ensure_tree(cx);
        cx.notify();
    }

    fn ensure_started(&mut self, cx: &mut Context<Self>) {
        if !self.live {
            return;
        }
        // Los paneles de la pestaña activa primero y luego los de las demás: así los 10 paneles de una restauración
        // tienen contenido sin esperar a activar cada pestaña (NFR-7). Un panel de una pestaña nueva arranca al crearse.
        let order = std::iter::once(self.ws.active).chain((0..self.views.len()).filter(|i| *i != self.ws.active));
        for i in order {
            let Some(tp) = self.views.get_mut(i) else { continue };
            let mut ids = tp.layout.panes();
            ids.sort_unstable();
            for id in ids {
                if let Some(p) = tp.panes.get_mut(&id).filter(|p| !p.started) {
                    p.started = true;
                    p.view.update(cx, |t, cx| t.start(cx));
                }
            }
        }
    }

    /// Crea (una vez) el árbol de la pestaña activa y poda los de pestañas cerradas.
    fn ensure_tree(&mut self, cx: &mut Context<Self>) {
        // Nada antes del primer frame (architecture §5): el árbol se crea desde `go_live`.
        if self.cfg.tree.is_none() || !self.live {
            return;
        }
        let sessions: Vec<&str> = self.ws.tabs.iter().map(|t| t.session.as_str()).collect();
        self.trees.retain(|k, _| sessions.contains(&k.as_str()));
        self.viewers.retain(|k, _| sessions.contains(&k.as_str()));
        self.ensure_viewer(cx);
        if !self.tree_visible {
            return;
        }
        let Some(tab) = self.ws.tabs.get(self.ws.active) else { return };
        if self.trees.contains_key(&tab.session) {
            return;
        }
        let Some(tc) = &self.cfg.tree else { return };
        let Some(root) = (tc.root_for)(tab) else { return };
        let (pool, log, session) = (tc.pool.clone(), self.cfg.log.clone(), tab.session.clone());
        let tree = cx.new(|cx| TreeView::new(root, pool, log, cx));
        let log = self.cfg.log.clone();
        cx.subscribe(&tree, move |this, _t, ev: &TreeEvent, cx| match ev {
            TreeEvent::OpenFile(p) => {
                log(format!("arbol: OpenFile {p}"));
                this.open_file(p.clone(), cx);
            }
            TreeEvent::ReturnFocus => {
                this.focus_pending = true;
                cx.notify();
            }
        })
        .detach();
        self.trees.insert(session, tree);
    }

    /// Crea el visor de `full` para la pestaña activa (sin tocar `Tab::file`).
    fn make_viewer(&mut self, full: String, cx: &mut Context<Self>) {
        let Some(tc) = &self.cfg.tree else { return };
        let Some(tab) = self.ws.tabs.get(self.ws.active) else { return };
        let Some(root) = (tc.root_for)(tab) else { return };
        let (pool, log, session) = (tc.pool.clone(), self.cfg.log.clone(), tab.session.clone());
        let v = cx.new(|cx| CodeView::new(full, root, pool, log, cx));
        cx.subscribe(&v, |this, _v, ev: &CodeEvent, cx| match ev {
            CodeEvent::Close => this.close_file(cx),
            CodeEvent::ReturnFocus => {
                this.focus_pending = true;
                cx.notify();
            }
        })
        .detach();
        self.viewers.insert(session, v);
    }

    /// Abre `full` en el visor de la pestaña activa y lo persiste (FR-9).
    fn open_file(&mut self, full: String, cx: &mut Context<Self>) {
        let a = self.ws.active;
        if self.ws.tabs.get(a).is_none() {
            return;
        }
        self.ws.tabs[a].file = Some(full.clone());
        self.make_viewer(full, cx);
        self.save_now();
        cx.notify();
    }

    fn close_file(&mut self, cx: &mut Context<Self>) {
        let a = self.ws.active;
        let Some(t) = self.ws.tabs.get_mut(a) else { return };
        t.file = None;
        let s = t.session.clone();
        self.viewers.remove(&s);
        self.focus_pending = true;
        self.save_now();
        cx.notify();
    }

    /// Restaura el archivo abierto de la pestaña activa (al arrancar o al activarla).
    fn ensure_viewer(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.ws.tabs.get(self.ws.active) else { return };
        let Some(f) = tab.file.clone().filter(|f| !f.is_empty()) else { return };
        if !self.viewers.contains_key(&tab.session) {
            self.make_viewer(f, cx);
        }
    }

    /// Abre la paleta de la pestaña activa. El foco pasa al terminal (si estaba en el árbol/visor): es el que tiene el
    /// `EntityInputHandler` registrado y desvía a la paleta el texto WM_CHAR/IME mientras el gate esté cerrado.
    fn open_palette(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            return;
        }
        let Some(t) = self.ws.tabs.get(self.ws.active) else { return };
        self.prev_focus = if self.trees.get(&t.session).is_some_and(|v| v.read(cx).focus_handle().is_focused(window)) {
            Restore::Tree
        } else if self.viewers.get(&t.session).is_some_and(|v| v.read(cx).focus_handle().is_focused(window)) {
            Restore::Viewer
        } else {
            Restore::Terminal
        };

        let Some(tree) = self.trees.get(&t.session) else { return };
        let files = tree.read(cx).files();
        let session = t.session.clone();
        let log = self.cfg.log.clone();
        (log)(format!("paleta: abierta ({} rutas)", files.len()));
        let view = cx.new(|cx| PaletteView::new(files, log, cx));
        let weak = view.downgrade();
        let sink: ModalSink = std::rc::Rc::new(move |t: ModalText<'_>, cx: &mut App| {
            let _ = weak.update(cx, |p, cx| match t {
                ModalText::Commit(s) => p.commit(s, cx),
                ModalText::Preedit(s) => p.preedit(s, cx),
            });
        });
        let _guard = self.gate.block_with(sink);
        let _sub = cx.subscribe(&view, |this, _v, ev: &PaletteEvent, cx| {
            let session = this.palette.as_ref().map(|p| p.session.clone());
            (this.cfg.log)(match ev {
                PaletteEvent::Close => "paleta: cerrada".to_string(),
                PaletteEvent::Pick(r) => format!("paleta: elegida {r}"),
            });
            this.palette = None; // soltar la paleta suelta su ModalGuard: el terminal vuelve a recibir texto
            this.restore = this.prev_focus;
            this.focus_pending = true;
            if let (PaletteEvent::Pick(rel), Some(s)) = (ev, session) {
                if let Some(tree) = this.trees.get(&s).cloned() {
                    tree.update(cx, |t, cx| t.open_path(rel, cx));
                    this.restore = Restore::Viewer;
                }
            }
            cx.notify();
        });
        self.palette = Some(PaletteSlot { view, session, _guard, _sub });
        self.focus_pending = true;
        cx.notify();
    }

    /// Cierra la paleta por un clic fuera de su caja (D1): el clic sigue su curso y el foco lo decide él.
    fn dismiss_palette(&mut self, cx: &mut Context<Self>) {
        if self.palette.take().is_some() {
            (self.cfg.log)("paleta: cerrada".to_string());
            cx.notify();
        }
    }

    /// ¿Algún terminal de la pestaña activa tiene el foco? (Ctrl+P solo abre la paleta si NO lo tiene.)
    fn terminal_focused(&self, window: &Window, cx: &App) -> bool {
        self.views.get(self.ws.active).is_some_and(|tp| tp.panes.values().any(|p| p.view.read(cx).focus_handle().is_focused(window)))
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        // La paleta es de una pestaña: si esa pestaña ya no es la activa (cerrada, otra activada), la paleta se descarta
        // y con ella su ModalGuard (otro camino de cierre distinto de Esc/Enter).
        if self.palette.as_ref().is_some_and(|p| self.ws.tabs.get(self.ws.active).map(|t| &t.session) != Some(&p.session)) {
            self.palette = None;
        }
        self.save_now();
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
        // sin reutilizar sesiones de paneles de otras pestañas ni nombres con el kill en vuelo (story 19)
        let extra = self.used_sessions();
        match self.ws.open_folder_excluding(path, &self.cfg.cmd, &live, &extra) {
            Ok(i) => {
                (self.cfg.log)(format!("pestaña abierta: {} cwd={} sesion={} reservadas={:?}", path, self.ws.tabs[i].cwd, self.ws.tabs[i].session, self.cfg.tracker.reserved()));
                let tc = (self.cfg.make_term)(&self.ws.tabs[i]);
                let t = &self.ws.tabs[i];
                self.views.push(TabPanes::new(cx.new(|cx| TermView::new(tc, self.gate.clone(), window, cx)), &t.session, &t.cmd));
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

    fn close_active(&mut self, cx: &mut Context<Self>) {
        self.close_at(self.ws.active, cx);
    }

    /// Cierra la pestaña `i` y mata las sesiones tmux de TODOS sus paneles (FR-25 b). Los nombres quedan reservados
    /// (conjunto "en vuelo") hasta que cada `kill-session` confirme; los `wsl.exe` corren en hilos de fondo. Cerrar la
    /// VENTANA no pasa por aquí: no mata nada.
    fn close_at(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(t) = self.ws.close(i) else { return };
        let tp = self.views.remove(i); // al soltar las vistas se cierran las ConPTY
        let mut sessions = tp.sessions();
        drop(tp);
        if !sessions.contains(&t.session) {
            sessions.push(t.session.clone());
        }
        (self.cfg.log)(format!("pestaña cerrada: sesion={} paneles={} kill={sessions:?}", t.session, sessions.len()));
        let c = sessions::close_sessions(&self.cfg.tracker, sessions, self.cfg.kill.clone());
        for r in c.rejected {
            (self.cfg.log)(format!("kill-session: nombre no válido {r:?}; no se mata nada con él"));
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

    // ------------------------------------------------------------ paneles (story 09)
    /// Sesiones de las pestañas y paneles abiertos.
    fn live_sessions(&self) -> Vec<String> {
        self.views.iter().flat_map(|tp| tp.sessions()).chain(self.ws.tabs.iter().map(|t| t.session.clone())).collect()
    }

    /// Todas las sesiones en uso (pestañas y paneles) más las que tienen el kill en vuelo: una pestaña o panel nuevo no
    /// puede reutilizar ninguna.
    fn used_sessions(&self) -> Vec<String> {
        let mut v = self.live_sessions();
        v.extend(self.cfg.tracker.reserved());
        v
    }

    /// Divide el panel con foco: el nuevo es una sesión tmux propia `<proyecto>-<n>` en la misma carpeta, toma el foco.
    /// La consulta de sesiones vivas (`wsl.exe`, ~100-200 ms) corre en segundo plano; el hilo de UI no se bloquea.
    fn split_pane(&mut self, axis: Axis, kind: PaneKind, window: &mut Window, cx: &mut Context<Self>) {
        let a = self.ws.active;
        let Some(tab) = self.ws.tabs.get(a).cloned() else { return };
        if !self.views[a].layout.can_split() {
            self.notice = Some(format!("límite de paneles: máximo {} por pestaña y {} niveles de división", agm_core::layout::MAX_PANES, agm_core::layout::MAX_DEPTH));
            cx.notify();
            return;
        }
        let live_fn = self.cfg.live.clone();
        cx.spawn_in(window, async move |this, cx| {
            let live = cx.background_executor().spawn(async move { live_fn() }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                // la pestaña activa pudo cambiar o cerrarse mientras tanto: entonces no se divide nada
                if this.ws.tabs.get(a).map(|t| &t.session) != Some(&tab.session) {
                    return;
                }
                if !this.views[a].layout.can_split() {
                    return;
                }
                let used = this.used_sessions();
                let used: Vec<&str> = used.iter().map(String::as_str).collect();
                let session = model::pick_free_session(&model::session_slug(&tab.project), &tab.cwd, &used, &live);
                let pane_tab = Tab { session: session.clone(), cmd: panes::cmd_for(kind, &tab.cmd), ..tab.clone() };
                let view = cx.new(|cx| TermView::new((this.cfg.make_term)(&pane_tab), this.gate.clone(), window, cx));
                let tp = &mut this.views[a];
                let id = tp.layout.split(axis);
                tp.panes.insert(id, panes::Pane { view, started: false, session: session.clone(), kind });
                (this.cfg.log)(format!("panel {id} abierto: sesion={session} tipo={kind:?} paneles={}", tp.layout.len()));
                this.notice = None;
                this.changed(cx);
            });
        })
        .detach();
    }

    /// Cierra un panel y mata su sesión tmux (un panel cerrado no deja procesos): el hermano ocupa su espacio y el
    /// foco pasa al vecino. El único panel de una pestaña no se cierra aquí (para eso está `Ctrl+Shift+W`).
    /// El `kill-session` (`wsl.exe`) corre en segundo plano.
    fn close_pane(&mut self, id: agm_core::layout::PaneId, cx: &mut Context<Self>) {
        let a = self.ws.active;
        let Some(tab) = self.ws.tabs.get(a).cloned() else { return };
        let tp = &mut self.views[a];
        let Some(focus) = tp.layout.close(id) else {
            self.notice = Some("es el único panel: Ctrl+Shift+W cierra la pestaña".into());
            cx.notify();
            return;
        };
        let Some(p) = tp.panes.remove(&id) else { return };
        let session = p.session.clone();
        drop(p); // suelta la vista: se cierra la ConPTY
        // La sesión de la pestaña ya no existe si se cerró su panel: pasa a la del panel que recibe el foco,
        // para que `state.json` no apunte a una sesión muerta.
        if session == tab.session {
            if let Some(np) = self.views[a].panes.get(&focus) {
                self.ws.tabs[a].session = np.session.clone();
            }
        }
        (self.cfg.log)(format!("panel {id} cerrado: sesion={session} foco={focus} paneles={}", self.views[a].layout.len()));
        // El nombre queda reservado hasta que el `kill-session` termine: una división inmediata no lo reutiliza.
        let c = sessions::close_sessions(&self.cfg.tracker, vec![session], self.cfg.kill.clone());
        for r in c.rejected {
            (self.cfg.log)(format!("kill-session: nombre no válido {r:?}; no se mata nada con él"));
        }
        self.notice = None;
        self.changed(cx);
    }

    pub(crate) fn focus_pane(&mut self, id: agm_core::layout::PaneId, cx: &mut Context<Self>) {
        if let Some(tp) = self.views.get_mut(self.ws.active) {
            if tp.layout.focus() != id && tp.layout.set_focus(id) {
                self.save_soon(cx);
                cx.notify();
            }
        }
        // Un clic en el terminal recupera siempre el foco (p. ej. tras haber clicado el árbol).
        self.focus_pending = true;
        cx.notify();
    }

    fn focus_dir(&mut self, dir: Dir, cx: &mut Context<Self>) -> bool {
        let Some(tp) = self.views.get_mut(self.ws.active) else { return false };
        let ok = tp.layout.focus_dir(dir, 1000., 1000.);
        if ok {
            self.save_soon(cx);
            self.focus_pending = true;
            cx.notify();
        }
        ok
    }

    /// Arrastre de un separador: `pos` y `size` en píxeles dentro del contenedor de la división.
    pub(crate) fn drag_sep(&mut self, path: &[bool], pos: f32, size: f32, cx: &mut Context<Self>) {
        if let Some(tp) = self.views.get_mut(self.ws.active) {
            if tp.layout.drag_in(path, pos, size) {
                self.save_soon(cx);
                cx.notify();
            }
        }
    }

    #[cfg(feature = "test-hooks")]
    fn run_script(&mut self, sc: &str, window: &mut Window, cx: &mut Context<Self>) {
        let step_ms = std::env::var("AGM_TEST_STEP_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(2500u64);
        let steps: Vec<String> = sc.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        cx.spawn_in(window, async move |this, cx| {
            for step in steps {
                cx.background_executor().timer(std::time::Duration::from_millis(step_ms)).await; // deja arrancar cada sesión
                if this.update_in(cx, |this, window, cx| this.run_step(&step, window, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    #[cfg(feature = "test-hooks")]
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
            "close" | "kill" => self.close_at(idx(arg), cx),
            "open" => self.open_folder(arg, window, cx),
            // Paneles: split:h|v[:bash] · closepane[:id] · focus:<id>|left|right|up|down · ratio:<ruta 0/1 o ->:<0..1>
            // · type:<texto con \r> (al panel con foco) · sizes (log de columnas x filas de cada panel)
            "split" => {
                let (ax, kind) = arg.split_once(':').unwrap_or((arg, ""));
                let axis = if ax == "v" { Axis::Vertical } else { Axis::Horizontal };
                self.split_pane(axis, if kind == "bash" { PaneKind::Bash } else { PaneKind::Claude }, window, cx)
            }
            "closepane" => {
                let id = arg.parse().ok().or_else(|| self.views.get(self.ws.active).map(|tp| tp.layout.focus()));
                if let Some(id) = id {
                    self.close_pane(id, cx)
                }
            }
            "focus" => match arg {
                "left" | "right" | "up" | "down" => {
                    let d = match arg { "left" => Dir::Left, "right" => Dir::Right, "up" => Dir::Up, _ => Dir::Down };
                    self.focus_dir(d, cx);
                }
                _ => {
                    if let Ok(id) = arg.parse() {
                        self.focus_pane(id, cx);
                        self.focus_pending = true;
                        cx.notify();
                    }
                }
            },
            "ratio" => {
                let (p, r) = arg.split_once(':').unwrap_or(("-", "0.5"));
                let path: Vec<bool> = p.chars().filter(|c| *c == '0' || *c == '1').map(|c| c == '1').collect();
                if let Some(tp) = self.views.get_mut(self.ws.active) {
                    tp.layout.set_ratio(&path, r.parse().unwrap_or(0.5), 1000., 1000.);
                    self.save_soon(cx);
                    cx.notify();
                }
            }
            "type" => {
                if let Some(p) = self.views.get(self.ws.active).and_then(|tp| tp.focused()) {
                    p.view.read(cx).send_text(&arg.replace("\\r", "\r"));
                }
            }
            "sizes" => {
                if let Some(tp) = self.views.get(self.ws.active) {
                    let mut ids = tp.layout.panes();
                    ids.sort();
                    for id in ids {
                        if let Some(p) = tp.panes.get(&id) {
                            let (c, r) = p.view.read(cx).grid_size();
                            (self.cfg.log)(format!("panel {id}: sesion={} tipo={:?} {c}x{r}{}", p.session, p.kind, if tp.layout.focus() == id { " (foco)" } else { "" }));
                        }
                    }
                }
            }
            "tree" => self.toggle_tree(cx),
            "palette" => {
                self.open_palette(window, cx);
                if let Some(p) = self.palette.as_ref() {
                    p.view.update(cx, |v, cx| v.set_query(arg, cx));
                }
            }
            "palettepick" => {
                if let (Some(p), Ok(k)) = (self.palette.as_ref(), Keystroke::parse("enter")) {
                    p.view.update(cx, |v, cx| v.key(&KeyDownEvent { keystroke: k, is_held: false, prefer_character_input: false }, cx));
                }
            }
            // Story 19: `ime:<texto>` entrega texto por el camino de WM_CHAR/IME (pasa por el InputGate);
            // `palettedrop` destruye la paleta sin pasar por Esc/Enter; `gate` anota el estado del gate en el log.
            "ime" => {
                if let Some(p) = self.views.get(self.ws.active).and_then(|tp| tp.focused()) {
                    p.view.update(cx, |t, cx| t.ime_text(&arg.replace("\\r", "\r"), cx));
                }
            }
            "palettedrop" => {
                self.palette = None;
                cx.notify();
            }
            "gate" => {
                let q = self.palette.as_ref().map(|p| p.view.read(cx).query().to_string());
                (self.cfg.log)(format!("gate: bloqueado={} paleta={} consulta={:?} receptor={}", self.gate.blocked(), self.palette.is_some(), q.unwrap_or_default(), self.gate.has_sink()))
            }
            "closefile" => self.close_file(cx),
            "expand" | "treeopen" => {
                let Some(t) = self.ws.tabs.get(self.ws.active).and_then(|t| self.trees.get(&t.session)).cloned() else { return };
                t.update(cx, |t, cx| if op == "expand" { t.toggle(arg, cx) } else { t.open(arg, cx) });
            }
            _ => (self.cfg.log)(format!("script: paso desconocido {step}")),
        }
    }

    fn toggle_tree(&mut self, cx: &mut Context<Self>) {
        self.tree_visible = !self.tree_visible;
        self.save_now();
        cx.notify();
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = &self.palette {
            // Con la paleta abierta nada llega al terminal ni a los atajos: la paleta consume todo salvo las teclas de
            // TEXTO, cuyo texto llega por WM_CHAR/IME (y el terminal lo desvía a la paleta, ver `input_gate`).
            let v = p.view.clone();
            if v.update(cx, |v, cx| v.key(ev, cx)) {
                cx.stop_propagation();
            }
            return;
        }
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        // Alt+Shift+flechas: foco entre paneles (sin Ctrl: AltGr llega como Ctrl+Alt y no debe interceptarse).
        if m.alt && m.shift && !m.control && !m.platform {
            let d = match ks.key.as_str() {
                "left" => Some(Dir::Left),
                "right" => Some(Dir::Right),
                "up" => Some(Dir::Up),
                "down" => Some(Dir::Down),
                _ => None,
            };
            // con un solo panel no hay a dónde mover el foco: la combinación sigue a la PTY
            let multi = self.views.get(self.ws.active).is_some_and(|tp| tp.layout.len() > 1);
            if let (Some(d), true) = (d, multi) {
                self.focus_dir(d, cx);
                cx.stop_propagation();
            }
            return;
        }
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
            ("f", true) => {
                self.toggle_tree(cx);
                true
            }
            // Ctrl+Shift+P (S38): buscar archivo por nombre, desde cualquier foco. Ctrl+P a secas solo abre la paleta si el
            // foco está FUERA del terminal (árbol/visor); con el foco en el terminal sigue a readline/claude (historial).
            // Sin modelo de árbol (arranque con `tree_hidden` y aún no mostrado) no hay índice de archivos: la tecla
            // NO se consume y sigue al terminal; tras mostrar el árbol una vez, la paleta funciona.
            ("p", shift)
                if n > 0
                    && self.cfg.tree.is_some()
                    && self.ws.tabs.get(a).is_some_and(|t| self.trees.contains_key(&t.session))
                    && (shift || !self.terminal_focused(window, cx)) =>
            {
                self.open_palette(window, cx);
                true
            }
            ("w", true) => {
                self.close_active(cx);
                true
            }
            ("d", true) | ("e", true) | ("b", true) | ("n", true) if n > 0 => {
                let axis = if matches!(ks.key.as_str(), "d" | "b") { Axis::Horizontal } else { Axis::Vertical };
                let kind = if matches!(ks.key.as_str(), "d" | "e") { PaneKind::Claude } else { PaneKind::Bash };
                self.split_pane(axis, kind, window, cx);
                true
            }
            ("x", true) if n > 0 => {
                if let Some(id) = self.views.get(a).map(|tp| tp.layout.focus()) {
                    self.close_pane(id, cx);
                }
                true
            }
            ("k", true) => {
                self.close_active(cx);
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
            let sess = self.ws.tabs.get(self.ws.active).map(|t| t.session.clone());
            let want = std::mem::replace(&mut self.restore, Restore::Terminal);
            let mut done = false;
            if let Some(s) = &sess {
                match want {
                    Restore::Tree => {
                        if let Some(v) = self.trees.get(s) {
                            v.read(cx).focus_handle().focus(window, cx);
                            done = true;
                        }
                    }
                    Restore::Viewer => {
                        if let Some(v) = self.viewers.get(s) {
                            v.read(cx).focus_handle().focus(window, cx);
                            done = true;
                        }
                    }
                    Restore::Terminal => {}
                }
            }
            match self.views.get(self.ws.active).filter(|_| !done) {
                Some(tp) => {
                if let Some(p) = tp.focused() {
                    p.view.read(cx).focus_handle().focus(window, cx)
                }
            }
                None => self.focus.focus(window, cx),
            }
        }
        #[cfg(feature = "test-hooks")]
        if self.live {
            if let Some(sc) = self.script.take() {
                self.run_script(&sc, window, cx);
            }
        }
        self.ensure_tree(cx);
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
                                this.close_at(i, cx)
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
            Some(tp) => {
                let viewer = self.ws.tabs.get(active).and_then(|t| self.viewers.get(&t.session)).cloned();
                let tree = if self.tree_visible { self.ws.tabs.get(active).and_then(|t| self.trees.get(&t.session)).cloned() } else { None };
                div().flex_1().min_h_0().w_full().flex().flex_row().when_some(tree, |d, t| d.child(t)).when_some(viewer, |d, v| d.child(v)).child(div().flex_1().min_w_0().h_full().child(panes::render_panes(tp, cx)))
            }
            None => div().flex_1().w_full().flex().items_center().justify_center().text_color(rgb(FG_DIM)).child("Ctrl+Shift+T: abrir una carpeta de proyecto"),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x0c0c0c))
            .track_focus(&self.focus)
            .on_any_mouse_down(cx.listener(|this, _e: &MouseDownEvent, _w, cx| this.dismiss_palette(cx)))
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, w, cx| this.on_key(ev, w, cx)))
            .child(bar)
            .child(body)
            .when_some(self.palette.as_ref().map(|p| p.view.clone()), |d, v| d.child(v))
    }
}

/// Tamaño y posición actuales de la ventana en píxeles físicos (GPUI da lógicos con la escala de la ventana);
/// maximizada guarda los de restauración.
fn win_state(w: &Window) -> WindowState {
    let (b, maximized) = match w.window_bounds() {
        WindowBounds::Windowed(b) => (b, false),
        WindowBounds::Maximized(b) => (b, true),
        WindowBounds::Fullscreen(b) => (b, false),
    };
    let f = |p: Pixels| f32::from(p);
    agm_core::winplace::to_state([f(b.origin.x), f(b.origin.y), f(b.size.width), f(b.size.height)], w.scale_factor(), maximized)
}

trait TabExt {
    fn origin_or_cwd(&self) -> &str;
}
impl TabExt for Tab {
    fn origin_or_cwd(&self) -> &str {
        if self.origin.is_empty() { &self.cwd } else { &self.origin }
    }
}

#[cfg(test)]
mod tests {
    use super::title;
    use agm_core::model::Tab;

    /// QA 09 obs. 2 (story 19): el título no se deriva del sufijo de `session`: al cerrar el panel 0 la sesión de la
    /// pestaña pasa a ser otra (`p3-0` -> `p3-2`) y el título no cambia (`p3`, nunca `p3 #2`).
    #[test]
    fn el_titulo_no_depende_de_la_sesion() {
        let mut t = Tab { project: "p3".into(), session: "p3-0".into(), ..Default::default() };
        assert_eq!(title(&t), "p3");
        t.session = "p3-2".into();
        assert_eq!(title(&t), "p3");
    }
}
