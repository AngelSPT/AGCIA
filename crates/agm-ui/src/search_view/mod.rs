//! Panel «Buscar» (story 140, FR-96; Ctrl+Shift+F): vista única como Ajustes/Manual. Texto, opciones (mayúsculas, palabra
//! completa, regex), filtros incluir/excluir y lista agrupada por archivo con línea y fragmento (los primeros resultados
//! llegan en streaming). Clic o Intro abre el resultado en `línea:col`; Esc cancela la búsqueda en curso (la lista conserva
//! lo recibido) y, sin búsqueda, cierra la vista. Sin reemplazo global (fuera de alcance).
//!
//! La búsqueda NUNCA corre en el hilo de UI: un hilo de trabajo lanza el motor (helper en WSL, proceso local en Windows),
//! reenvía los eventos a la vista y suelta el manejador al terminar o al parar (soltarlo cancela). Lanzar otra búsqueda,
//! cancelar o expirar el temporizador de seguridad invalidan la generación vigente (`SearchTracker`): lo que aún llegue
//! de la anterior se descarta. La lógica pura vive en `agm_core::searchmodel`.
use crate::theme::{self as th, ActiveTheme};
use crate::tree_view::name_input::LineEdit;
use agm_core::gsearch::{SearchError, SearchEvent, SearchQuery};
use agm_core::searchmodel::{self as sm, Row, SearchTracker};
use futures::StreamExt;
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::any::Any;
use std::cell::Cell;
use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::Duration;

/// Título de la vista (pestaña).
pub const TITLE: &str = "Buscar";

/// Cómo se lanza una búsqueda en la raíz activa: devuelve el manejador a mantener vivo (soltarlo cancela). Se llama en un
/// hilo de trabajo (conectar con el helper puede tardar).
pub type Launcher = Arc<
    dyn Fn(&SearchQuery, Sender<SearchEvent>) -> Result<Box<dyn Any + Send>, SearchError>
        + Send
        + Sync,
>;

/// Lo que la vista pide al área principal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SearchUiEvent {
    /// Esc sin búsqueda en curso: cerrar la vista.
    Close,
    /// Abrir un resultado: ruta relativa a la raíz, línea 1-based y columna 0-based (en caracteres).
    Open {
        rel: String,
        line: u32,
        col: u32,
        len: u32,
    },
}

const PAT: usize = 0;
const INC: usize = 1;
const EXC: usize = 2;

struct Fld {
    ed: LineEdit,
    preedit: String,
    focus: FocusHandle,
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

pub struct SearchView {
    f: [Fld; 3],
    list_focus: FocusHandle,
    case_sensitive: bool,
    whole_word: bool,
    regex: bool,
    tracker: SearchTracker,
    launcher: Option<Launcher>,
    /// Parada del hilo de trabajo de la búsqueda vigente.
    stop: Arc<AtomicBool>,
    pump: Option<Task<()>>,
    safety: Option<Task<()>>,
    collapsed: HashSet<String>,
    sel: Option<usize>,
    scroll: UniformListScrollHandle,
    bar: crate::scrollbar::ScrollbarState,
}

impl EventEmitter<SearchUiEvent> for SearchView {}

impl SearchView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let fld = |cx: &mut Context<Self>| Fld {
            ed: LineEdit::default(),
            preedit: String::new(),
            focus: cx.focus_handle(),
            bounds: Rc::new(Cell::new(Bounds::default())),
        };
        SearchView {
            f: [fld(cx), fld(cx), fld(cx)],
            list_focus: cx.focus_handle(),
            case_sensitive: false,
            whole_word: false,
            regex: false,
            tracker: SearchTracker::default(),
            launcher: None,
            stop: Arc::new(AtomicBool::new(false)),
            pump: None,
            safety: None,
            collapsed: HashSet::new(),
            sel: None,
            scroll: UniformListScrollHandle::new(),
            bar: crate::scrollbar::ScrollbarState::new(cx),
        }
    }

    /// Mantiene el foco dentro de la vista; si estaba fuera, lo lleva al campo de texto.
    pub fn ensure_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        let inside =
            self.f.iter().any(|f| f.focus.is_focused(window)) || self.list_focus.is_focused(window);
        if !inside {
            window.focus(&self.f[PAT].focus, cx);
        }
    }

    /// Cambia la raíz de búsqueda. `fresh` = es otra carpeta distinta de la anterior: se cancela y se vacía la lista.
    pub fn set_launcher(&mut self, l: Option<Launcher>, fresh: bool, cx: &mut Context<Self>) {
        self.launcher = l;
        if fresh {
            self.cancel(cx);
            self.tracker = SearchTracker::default();
            self.collapsed.clear();
            self.sel = None;
        }
        cx.notify();
    }

    /// Al abrir con Ctrl+Shift+F: foco al campo de texto con su contenido seleccionado.
    pub fn focus_query(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.f[PAT].ed.select_all();
        window.focus(&self.f[PAT].focus, cx);
        cx.notify();
    }

    /// Cancela la búsqueda en curso (la lista conserva lo recibido). No hace nada si no hay ninguna.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if !self.tracker.running() {
            return;
        }
        self.stop.store(true, Ordering::SeqCst);
        self.tracker.cancel();
        self.safety = None;
        cx.notify();
    }

    fn query(&self) -> SearchQuery {
        sm::build_query(
            &self.f[PAT].ed.text,
            self.regex,
            self.case_sensitive,
            self.whole_word,
            &self.f[INC].ed.text,
            &self.f[EXC].ed.text,
        )
    }

    /// Lanza la búsqueda (cancelando la anterior). Todo el trabajo va a un hilo; aquí solo se prepara el canal.
    pub fn run(&mut self, cx: &mut Context<Self>) {
        let q = self.query();
        // cancelar la anterior y descartar lo que aún llegue de ella
        self.stop.store(true, Ordering::SeqCst);
        self.sel = None;
        self.collapsed.clear();
        let gen = self.tracker.start();
        if q.pattern.is_empty() {
            self.tracker.apply(
                gen,
                SearchEvent::Error(SearchError::Invalid("escribe qué buscar".into())),
            );
            cx.notify();
            return;
        }
        let Some(launcher) = self.launcher.clone() else {
            self.tracker.apply(
                gen,
                SearchEvent::Error(SearchError::Failed("no hay una carpeta de proyecto".into())),
            );
            cx.notify();
            return;
        };
        let stop = Arc::new(AtomicBool::new(false));
        self.stop = stop.clone();
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<(u64, SearchEvent)>();
        std::thread::Builder::new()
            .name("agm-search-ui".into())
            .spawn(move || worker(launcher, q, gen, stop, tx))
            .ok();
        self.pump = Some(cx.spawn(async move |this, cx| {
            while let Some((g, ev)) = rx.next().await {
                let alive = this
                    .update(cx, |this, cx| {
                        this.tracker.apply(g, ev);
                        if !this.tracker.running() {
                            this.safety = None;
                        }
                        cx.notify();
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        }));
        // Temporizador de seguridad: solo existe mientras hay una búsqueda en curso.
        self.safety = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(sm::SAFETY_TIMEOUT).await;
            let _ = this.update(cx, |this, cx| {
                if this.tracker.generation() == gen && this.tracker.running() {
                    this.stop.store(true, Ordering::SeqCst);
                    this.tracker.expire();
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    fn rows(&self) -> Vec<Row> {
        sm::rows(&self.tracker.results.groups, &self.collapsed)
    }

    fn toggle_group(&mut self, group: usize) {
        if let Some(p) = self
            .tracker
            .results
            .groups
            .get(group)
            .map(|g| g.path.clone())
        {
            if !self.collapsed.remove(&p) {
                self.collapsed.insert(p);
            }
        }
    }

    /// Activa la fila `i`: cabecera = plegar/desplegar; coincidencia = abrir en `línea:col`.
    fn activate(&mut self, i: usize, cx: &mut Context<Self>) {
        let rows = self.rows();
        match rows.get(i).copied() {
            Some(Row::File { group }) => {
                self.sel = Some(i);
                self.toggle_group(group);
            }
            Some(Row::Hit { group, hit }) => {
                self.sel = Some(i);
                if let Some(h) = self
                    .tracker
                    .results
                    .groups
                    .get(group)
                    .and_then(|g| g.hits.get(hit))
                {
                    cx.emit(SearchUiEvent::Open {
                        rel: h.path.clone(),
                        line: h.line,
                        col: h.col,
                        len: h.len,
                    });
                }
            }
            None => {}
        }
        cx.notify();
    }

    fn move_sel(&mut self, d: isize, cx: &mut Context<Self>) {
        let n = self.rows().len();
        self.sel = sm::step_sel(self.sel, d, n);
        if let Some(i) = self.sel {
            self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    fn focused_field(&self, window: &Window) -> Option<usize> {
        self.f.iter().position(|f| f.focus.is_focused(window))
    }

    /// Tab / Mayús+Tab: texto → incluir → excluir → lista → texto.
    fn cycle(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let stops = [
            self.f[PAT].focus.clone(),
            self.f[INC].focus.clone(),
            self.f[EXC].focus.clone(),
            self.list_focus.clone(),
        ];
        let cur = stops.iter().position(|f| f.is_focused(window)).unwrap_or(0);
        let n = stops.len();
        let next = if back {
            (cur + n - 1) % n
        } else {
            (cur + 1) % n
        };
        if next == 3 && self.sel.is_none() {
            self.sel = sm::step_sel(None, 1, self.rows().len());
        }
        window.focus(&stops[next], cx);
    }

    /// Teclado de la vista. Las teclas de TEXTO de los campos llegan por WM_CHAR/IME a `EntityInputHandler`.
    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        let ctrl = ks.modifiers.control && !ks.modifiers.alt;
        let shift = ks.modifiers.shift;
        if ks.key == "tab" && !ctrl && !ks.modifiers.alt {
            self.cycle(shift, window, cx);
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if ks.key == "escape" {
            if self.tracker.running() {
                self.cancel(cx);
            } else {
                cx.emit(SearchUiEvent::Close);
            }
            cx.stop_propagation();
            return;
        }
        if let Some(fi) = self.focused_field(window) {
            let handled = self.field_key(fi, ks.key.as_str(), ctrl, shift, window, cx);
            if handled && !crate::keys::is_text_key(ks) {
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }
        if self.list_focus.is_focused(window) {
            let handled = match ks.key.as_str() {
                "down" => {
                    self.move_sel(1, cx);
                    true
                }
                "up" => {
                    self.move_sel(-1, cx);
                    true
                }
                "pagedown" => {
                    self.move_sel(10, cx);
                    true
                }
                "pageup" => {
                    self.move_sel(-10, cx);
                    true
                }
                "home" => {
                    self.sel = None;
                    self.move_sel(1, cx);
                    true
                }
                "end" => {
                    self.sel = None;
                    self.move_sel(-1, cx);
                    true
                }
                "enter" | "space" => {
                    if let Some(i) = self.sel {
                        self.activate(i, cx);
                    }
                    true
                }
                "left" | "right" => {
                    // plegar/desplegar el archivo de la fila marcada
                    if let Some(Row::File { group } | Row::Hit { group, .. }) =
                        self.sel.and_then(|i| self.rows().get(i).copied())
                    {
                        let path = self.tracker.results.groups[group].path.clone();
                        let folded = self.collapsed.contains(&path);
                        if (ks.key == "left") != folded {
                            self.toggle_group(group);
                        }
                        // al plegar, la marca pasa a la cabecera del archivo
                        if ks.key == "left" {
                            self.sel = self.rows().iter().position(|r| *r == Row::File { group });
                        }
                    }
                    true
                }
                _ => false,
            };
            if handled {
                cx.stop_propagation();
                cx.notify();
            }
        }
    }

    /// Teclas de edición de un campo. `true` = atendida.
    fn field_key(
        &mut self,
        fi: usize,
        key: &str,
        ctrl: bool,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let pre_empty = self.f[fi].preedit.is_empty();
        let ed = &mut self.f[fi].ed;
        match (key, ctrl) {
            ("enter", _) => {
                self.run(cx);
                return true;
            }
            ("down", false) => {
                if self.sel.is_none() {
                    self.sel = sm::step_sel(None, 1, self.rows().len());
                }
                let l = self.list_focus.clone();
                window.focus(&l, cx);
                return true;
            }
            ("left", _) => ed.left(shift),
            ("right", _) => ed.right(shift),
            ("home", _) => ed.home(shift),
            ("end", _) => ed.end(shift),
            ("backspace", _) if pre_empty => ed.backspace(),
            ("delete", _) if pre_empty => ed.delete(),
            ("a", true) => ed.select_all(),
            ("c", true) => {
                if !ed.selected().is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(ed.selected().to_string()));
                }
                return true;
            }
            ("x", true) => {
                if !ed.selected().is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(ed.selected().to_string()));
                    ed.insert("");
                }
            }
            ("v", true) => {
                if let Some(t) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    ed.insert(t.lines().next().unwrap_or(""));
                }
            }
            _ => return false,
        }
        true
    }

    /// Campo de texto con cursor y selección (texto por WM_CHAR/IME).
    fn field(
        &mut self,
        i: usize,
        id: &'static str,
        placeholder: &'static str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = cx.theme();
        let c = th::color;
        let focused = self.f[i].focus.is_focused(window);
        let f = &self.f[i];
        let s = f.ed.sel();
        let (before, mid, after) = (
            f.ed.text[..s.start].to_string(),
            f.ed.text[s.clone()].to_string(),
            f.ed.text[s.end..].to_string(),
        );
        let caret_at_end = f.ed.cursor == s.end;
        let caret = move || {
            div()
                .w(th::px(t.borders.marker))
                .h(th::px(t.text.base.size))
                .flex_none()
                .bg(c(t.accent.base))
        };
        let empty = f.ed.text.is_empty() && f.preedit.is_empty();
        let (ent, focus, bb) = (cx.entity(), f.focus.clone(), f.bounds.clone());
        let focus_click = f.focus.clone();
        let preedit = f.preedit.clone();
        th::text(div(), t.text.base)
            .id(id)
            .track_focus(&f.focus)
            .cursor_text()
            .on_mouse_down(MouseButton::Left, move |_e, window, cx| {
                window.focus(&focus_click, cx);
                cx.stop_propagation();
            })
            .relative()
            .flex_1()
            .min_w_0()
            .h(th::px(t.heights.button))
            .px(th::px(t.space.s3))
            .flex()
            .flex_row()
            .items_center()
            .overflow_hidden()
            .whitespace_nowrap()
            .font_family(crate::fonts::terminal_family())
            .bg(c(t.bg.base))
            .border(th::px(t.borders.hairline))
            .border_color(c(if focused {
                t.accent.base
            } else {
                t.border.strong
            }))
            .rounded(th::px(t.radii.sm))
            .text_color(c(t.fg.primary))
            .when(empty, |d| {
                d.child(div().text_color(c(t.fg.muted)).child(placeholder))
            })
            .child(div().flex_none().child(before))
            .when(focused && !caret_at_end, |d| d.child(caret()))
            .when(!mid.is_empty(), |d| {
                d.child(div().flex_none().bg(c(t.selection)).child(mid))
            })
            .when(focused && caret_at_end, |d| d.child(caret()))
            .when(!preedit.is_empty(), |d| {
                d.child(div().flex_none().underline().child(preedit))
            })
            .child(div().flex_none().child(after))
            .child(
                canvas(
                    {
                        let bb = bb.clone();
                        move |b, _w, _cx| {
                            bb.set(b);
                            b
                        }
                    },
                    move |b, _s, w, cx| {
                        w.handle_input(&focus, ElementInputHandler::new(b, ent.clone()), cx)
                    },
                )
                .absolute()
                .size_full(),
            )
    }

    /// Interruptor de opción (mayúsculas, palabra, regex).
    fn toggle(
        &mut self,
        id: &'static str,
        label: &'static str,
        tip: &'static str,
        on: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = cx.theme();
        let c = th::color;
        let b = th::control_button(id, t)
            .px(th::px(t.space.s2))
            .font_family(crate::fonts::terminal_family())
            .tooltip(move |_w, cx| cx.new(|_| crate::tabs::DragGhost(tip.to_string())).into())
            .child(label)
            .on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| {
                match id {
                    "buscar-mayus" => this.case_sensitive = !this.case_sensitive,
                    "buscar-palabra" => this.whole_word = !this.whole_word,
                    _ => this.regex = !this.regex,
                }
                cx.notify();
            }));
        if on {
            b.bg(c(t.selection))
                .border_color(c(t.accent.base))
                .text_color(c(t.accent.text))
        } else {
            b
        }
    }

    fn render_row(
        &self,
        i: usize,
        row: Row,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.theme();
        let c = th::color;
        let groups = &self.tracker.results.groups;
        let on = self.sel == Some(i);
        let focused = self.list_focus.is_focused(window);
        let base = th::text(div(), t.text.base)
            .id(ElementId::NamedInteger("buscar-fila".into(), i as u64))
            .w_full()
            .h(th::px(t.heights.tree_row))
            .px(th::px(t.space.s4))
            .flex()
            .flex_row()
            .items_center()
            .gap(th::px(t.space.s2))
            .overflow_hidden()
            .whitespace_nowrap()
            .cursor_pointer()
            .text_color(c(t.fg.primary))
            .when(on, |d| {
                d.bg(c(if focused {
                    t.selection
                } else {
                    t.selection_dim
                }))
            })
            .when(!on, |d| {
                let hover = c(t.bg.raised);
                d.hover(move |s| s.bg(hover))
            })
            .on_click(cx.listener(move |this, _e: &ClickEvent, window, cx| {
                this.activate(i, cx);
                let l = this.list_focus.clone();
                window.focus(&l, cx);
            }));
        match row {
            Row::File { group } => {
                let g = &groups[group];
                let folded = self.collapsed.contains(&g.path);
                let (dir, name) = match g.path.rsplit_once('/') {
                    Some((d, n)) => (format!("{d}/"), n.to_string()),
                    None => (String::new(), g.path.clone()),
                };
                base.child(
                    div()
                        .flex_none()
                        .w(th::px(t.text.base.size))
                        .child(if folded { "▸" } else { "▾" }),
                )
                .child(
                    div()
                        .flex_none()
                        .font_weight(th::weight(t.text.md.weight))
                        .child(name),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(c(t.fg.muted))
                        .child(dir),
                )
                .child(
                    div()
                        .flex_none()
                        .ml_auto()
                        .text_color(c(t.fg.secondary))
                        .child(g.hits.len().to_string()),
                )
                .into_any_element()
            }
            Row::Hit { group, hit } => {
                let h = &groups[group].hits[hit];
                let (s, r) = sm::snippet(h, 200);
                let ch: Vec<char> = s.chars().collect();
                let (a, m, z): (String, String, String) = (
                    ch[..r.start].iter().collect(),
                    ch[r.start..r.end].iter().collect(),
                    ch[r.end..].iter().collect(),
                );
                base.pl(th::px(t.space.s4 + t.text.base.size + t.space.s2))
                    .font_family(crate::fonts::terminal_family())
                    .child(
                        div()
                            .flex_none()
                            .min_w(th::px(t.text.base.size * 4.0))
                            .text_color(c(t.fg.muted))
                            .child(format!("{}:{}", h.line, h.col + 1)),
                    )
                    .child(div().flex_none().child(a))
                    .child(
                        div()
                            .flex_none()
                            .bg(c(t.accent.base))
                            .text_color(c(t.accent.on_accent))
                            .child(m),
                    )
                    .child(div().flex_none().child(z))
                    .into_any_element()
            }
        }
    }
}

/// Hilo de trabajo: lanza el motor (puede bloquear al conectar), reenvía los eventos a la UI y suelta el manejador al
/// terminar o al parar (soltarlo cancela la búsqueda). Siempre intenta cerrar con `Done` o `Error`.
fn worker(
    launcher: Launcher,
    q: SearchQuery,
    gen: u64,
    stop: Arc<AtomicBool>,
    tx: futures::channel::mpsc::UnboundedSender<(u64, SearchEvent)>,
) {
    let (etx, erx) = std::sync::mpsc::channel();
    let handle = match launcher(&q, etx) {
        Ok(h) => h,
        Err(e) => {
            let _ = tx.unbounded_send((gen, SearchEvent::Error(e)));
            return;
        }
    };
    loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        match erx.recv_timeout(Duration::from_millis(100)) {
            Ok(ev) => {
                let fin = matches!(ev, SearchEvent::Done(_) | SearchEvent::Error(_));
                if tx.unbounded_send((gen, ev)).is_err() || fin {
                    break;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                let _ = tx.unbounded_send((
                    gen,
                    SearchEvent::Error(SearchError::Failed(
                        "el motor terminó sin informar el cierre".into(),
                    )),
                ));
                break;
            }
        }
    }
    drop(handle);
}

#[cfg(feature = "test-hooks")]
impl SearchView {
    /// QA 140 (solo verificación): pasos del guion sobre la vista. `;` separa los globs (la coma separa los pasos).
    pub fn test_step(&mut self, op: &str, arg: &str, cx: &mut Context<Self>) -> Option<String> {
        let set = |f: &mut Fld, t: &str| {
            f.ed.select_all();
            f.ed.insert(t);
        };
        match op {
            "sq" => set(&mut self.f[PAT], arg),
            "sinc" => set(&mut self.f[INC], &arg.replace(';', ",")),
            "sexc" => set(&mut self.f[EXC], &arg.replace(';', ",")),
            "sopt" => match arg {
                "case" => self.case_sensitive = !self.case_sensitive,
                "word" => self.whole_word = !self.whole_word,
                _ => self.regex = !self.regex,
            },
            "srun" => self.run(cx),
            "scancel" => self.cancel(cx),
            "sclick" => {
                if let Ok(i) = arg.parse() {
                    self.activate(i, cx);
                }
            }
            "sstate" => {
                let r = &self.tracker.results;
                let first: Vec<String> = r
                    .groups
                    .iter()
                    .take(6)
                    .map(|g| format!("{}({})", g.path, g.hits.len()))
                    .collect();
                return Some(format!(
                    "buscar-estado: en_curso={} total={} archivos={} estado={:?} aviso={:?} gen={} opts=aa:{}/ab:{}/re:{} primeros={:?}",
                    self.tracker.running(),
                    r.total,
                    r.groups.len(),
                    self.tracker.status(),
                    self.tracker.notice,
                    self.tracker.generation(),
                    self.case_sensitive,
                    self.whole_word,
                    self.regex,
                    first
                ));
            }
            _ => {}
        }
        cx.notify();
        None
    }
}

impl Drop for SearchView {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Render for SearchView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let c = th::color;
        let running = self.tracker.running();
        let pat = self.field(PAT, "buscar-texto", "Buscar en el proyecto", window, cx);
        let inc = self.field(INC, "buscar-incluir", "Incluir: *.rs, src/**", window, cx);
        let exc = self.field(
            EXC,
            "buscar-excluir",
            "Excluir: *.lock, dist/**",
            window,
            cx,
        );
        let (cs, ww, rx) = (self.case_sensitive, self.whole_word, self.regex);
        let t_case = self.toggle("buscar-mayus", "Aa", "Distinguir mayúsculas", cs, cx);
        let t_word = self.toggle("buscar-palabra", "ab", "Palabra completa", ww, cx);
        let t_rx = self.toggle("buscar-regex", ".*", "Expresión regular", rx, cx);
        let go = if running {
            th::control_button("buscar-cancelar", t)
                .px(th::px(t.space.s3))
                .child("Cancelar")
                .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| this.cancel(cx)))
        } else {
            th::control_button("buscar-ir", t)
                .px(th::px(t.space.s3))
                .child("Buscar")
                .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| this.run(cx)))
        };
        let status = self.tracker.status();
        let warn = self.tracker.notice.is_some();
        let rows = self.rows();
        let n = rows.len();
        let list: AnyElement = if n == 0 {
            th::text(div(), t.text.base)
                .p(th::px(t.space.s4))
                .text_color(c(t.fg.muted))
                .child(if running {
                    "Buscando…"
                } else if self.tracker.results.finished() {
                    "Sin resultados"
                } else {
                    "Escribe y pulsa Intro. Se omiten .git, node_modules, target y lo ignorado por .gitignore."
                })
                .into_any_element()
        } else {
            let rows = Rc::new(rows);
            uniform_list(
                "buscar-filas",
                n,
                cx.processor(
                    move |this: &mut SearchView,
                          range: Range<usize>,
                          w: &mut Window,
                          cx: &mut Context<SearchView>| {
                        range
                            .filter_map(|i| rows.get(i).map(|r| (i, *r)))
                            .map(|(i, r)| this.render_row(i, r, w, cx))
                            .collect()
                    },
                ),
            )
            .track_scroll(&self.scroll)
            .size_full()
            .into_any_element()
        };
        let bar = (n > 0)
            .then(|| crate::scrollbar::scrollbar(&self.bar, self.scroll.clone(), Axis::Vertical));
        div()
            .id("search-view")
            .key_context("SearchView")
            .size_full()
            .flex()
            .flex_col()
            .bg(c(t.bg.base))
            .on_key_down(
                cx.listener(|this, ev: &KeyDownEvent, window, cx| this.key(ev, window, cx)),
            )
            .child(
                div()
                    .flex_none()
                    .w_full()
                    .px(th::px(t.space.s4))
                    .py(th::px(t.space.s3))
                    .flex()
                    .flex_col()
                    .gap(th::px(t.space.s2))
                    .bg(c(t.bg.surface))
                    .border_b(th::px(t.borders.hairline))
                    .border_color(c(t.border.default))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(th::px(t.space.s2))
                            .child(pat)
                            .child(t_case)
                            .child(t_word)
                            .child(t_rx)
                            .child(go),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(th::px(t.space.s2))
                            .child(inc)
                            .child(exc),
                    )
                    .child(
                        th::text(div(), t.text.sm)
                            .h(th::px(t.text.sm.line))
                            .truncate()
                            .text_color(c(if warn {
                                t.status.warn.fg
                            } else {
                                t.fg.secondary
                            }))
                            .child(status),
                    ),
            )
            .child(
                div()
                    .id("buscar-lista")
                    .track_focus(&self.list_focus)
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(list)
                    .children(bar),
            )
    }
}

impl EntityInputHandler for SearchView {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        adj: &mut Option<Range<usize>>,
        w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let f = &self.f[self.focused_field(w)?];
        let (a, b) = (f.ed.byte_at_utf16(r.start), f.ed.byte_at_utf16(r.end));
        *adj = Some(f.ed.to_utf16(a)..f.ed.to_utf16(b));
        Some(f.ed.text[a..b].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore: bool,
        w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let f = &self.f[self.focused_field(w)?];
        let s = f.ed.sel();
        Some(UTF16Selection {
            range: f.ed.to_utf16(s.start)..f.ed.to_utf16(s.end),
            reversed: f.ed.anchor > f.ed.cursor,
        })
    }

    fn marked_text_range(&self, w: &mut Window, _cx: &mut Context<Self>) -> Option<Range<usize>> {
        let f = &self.f[self.focused_field(w)?];
        if f.preedit.is_empty() {
            return None;
        }
        let a = f.ed.to_utf16(f.ed.cursor);
        Some(a..a + f.preedit.encode_utf16().count())
    }

    fn unmark_text(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(i) = self.focused_field(w) {
            self.f[i].preedit.clear();
        }
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(i) = self.focused_field(w) {
            self.f[i].preedit.clear();
            self.f[i].ed.replace_utf16(r, text);
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _r: Option<Range<usize>>,
        new_text: &str,
        _sel: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(i) = self.focused_field(w) {
            self.f[i].preedit = new_text.chars().filter(|c| !c.is_control()).collect();
        }
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _r: Range<usize>,
        _eb: Bounds<Pixels>,
        w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(self.f[self.focused_field(w)?].bounds.get())
    }

    fn character_index_for_point(
        &mut self,
        _p: Point<Pixels>,
        _w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}
