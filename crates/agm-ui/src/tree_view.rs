//! Panel de árbol de archivos de una pestaña (story 13, FR-5). El listado, el `.gitignore` y la vigilancia viven en
//! `agm_core::tree`; aquí solo se pinta (lista uniforme: solo se materializan las filas visibles) y se emite
//! [`TreeEvent::OpenFile`] para el visor (story 14).
//!
//! Ratón: clic en carpeta = expandir/colapsar; clic en fichero = seleccionar y emitir `OpenFile`.
//! Teclado (con el árbol enfocado): ↑/↓ mover, →/← expandir/colapsar, Enter abrir/alternar, Esc devuelve el foco al
//! terminal (un clic en el terminal también lo recupera).
use agm_core::tree::{spawn_tree, HelperPool, Root, Row, TreeHandle, TreeMsg, TreeModel};
use futures::StreamExt;
use crate::icons;
use crate::theme::{self as th, ActiveTheme};
use gpui::*;
use std::sync::Arc;
use std::time::Instant;


/// Evento hacia quien aloja el árbol.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeEvent {
    /// Ruta completa (en el sistema de la raíz: Linux o `C:\…`) del fichero que el usuario quiere abrir.
    OpenFile(String),
    /// El usuario pulsó Esc en el árbol: quien lo aloja devuelve el foco al terminal.
    ReturnFocus,
}

pub struct TreeView {
    root: Root,
    model: TreeModel,
    handle: Option<TreeHandle>,
    selected: Option<String>,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
    error: Option<String>,
    loaded: bool,
    created: Instant,
    log: Arc<dyn Fn(String)>,
}

impl EventEmitter<TreeEvent> for TreeView {}

impl TreeView {
    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub fn new(root: Root, pool: Arc<HelperPool>, log: Arc<dyn Fn(String)>, cx: &mut Context<Self>) -> Self {
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
        let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let _ = tx.unbounded_send(());
        });
        let handle = spawn_tree(root.clone(), pool, notify);
        cx.spawn(async move |this, cx| {
            while rx.next().await.is_some() {
                if this.update(cx, |v, cx| v.drain(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        log(format!("arbol: abierto {root:?}"));
        TreeView {
            root,
            model: TreeModel::default(),
            handle: Some(handle),
            selected: None,
            scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
            error: None,
            loaded: false,
            created: Instant::now(),
            log,
        }
    }

    pub fn root(&self) -> &Root {
        &self.root
    }

    fn drain(&mut self, cx: &mut Context<Self>) {
        let Some(h) = &self.handle else { return };
        let msgs: Vec<TreeMsg> = h.rx.try_iter().collect();
        // Con varios snapshots en cola basta el último: solo ese reconstruye el modelo (backlog 13).
        let last_snap = msgs.iter().rposition(|m| matches!(m, TreeMsg::Snapshot { .. }));
        for (i, m) in msgs.into_iter().enumerate() {
            match m {
                TreeMsg::Snapshot { entries, ms, refresh, since_event_ms } => {
                    let n = entries.len();
                    if Some(i) == last_snap {
                        self.model.set_entries(entries);
                    }
                    self.error = None;
                    if refresh {
                        (self.log)(format!("arbol: refresco {n} entradas; listado {ms:.1} ms; desde el evento de cambio {since_event_ms:.1} ms"));
                    } else {
                        self.loaded = true;
                        (self.log)(format!("arbol: {n} entradas; listado {ms:.1} ms; {:.1} ms desde que se abrio el panel", self.created.elapsed().as_secs_f64() * 1000.));
                    }
                }
                TreeMsg::Warn(w) => (self.log)(format!("arbol: aviso: {w}")),
                TreeMsg::Error(e) => {
                    (self.log)(format!("arbol: error: {e}"));
                    self.error = Some(e);
                }
            }
        }
        cx.notify();
    }

    /// Expande o colapsa la carpeta `rel` (ruta relativa con `/`); lo usa también el gancho de pruebas.
    pub fn toggle(&mut self, rel: &str, cx: &mut Context<Self>) {
        if self.model.toggle(rel) {
            cx.notify();
        }
    }

    /// Selecciona `rel`; si es un fichero, emite `OpenFile`. Si `rel` está en una carpeta sin expandir (no hay fila
    /// visible) se despliegan sus carpetas, como en la paleta (`treeopen:` del arnés, backlog 14).
    pub fn open(&mut self, rel: &str, cx: &mut Context<Self>) {
        match self.model.rows().iter().find(|r| r.path == rel).cloned() {
            Some(r) => self.activate(&r, cx),
            None if self.model.file_paths().iter().any(|f| f == rel) => self.open_path(rel, cx),
            None => {}
        }
    }

    /// Rutas relativas de todos los ficheros del árbol (para Ctrl+P, story 14).
    pub fn files(&self) -> Vec<String> {
        self.model.file_paths()
    }

    /// Abre un fichero por ruta relativa (Ctrl+P): despliega sus carpetas, lo selecciona y emite `OpenFile`.
    pub fn open_path(&mut self, rel: &str, cx: &mut Context<Self>) {
        let mut dir = String::new();
        for part in rel.split('/').take(rel.split('/').count().saturating_sub(1)) {
            if !dir.is_empty() {
                dir.push('/');
            }
            dir.push_str(part);
            self.model.set_expanded(&dir, true);
        }
        self.selected = Some(rel.to_string());
        if let Some(i) = self.model.rows().iter().position(|r| r.path == rel) {
            self.scroll.scroll_to_item(i, ScrollStrategy::Center);
        }
        let full = self.root.join(rel);
        (self.log)(format!("arbol: abrir {full}"));
        cx.emit(TreeEvent::OpenFile(full));
        cx.notify();
    }

    pub fn row_count(&self) -> usize {
        self.model.rows().len()
    }

    fn activate(&mut self, r: &Row, cx: &mut Context<Self>) {
        self.selected = Some(r.path.clone());
        if r.is_dir {
            self.model.toggle(&r.path);
        } else {
            let full = self.root.join(&r.path);
            (self.log)(format!("arbol: abrir {full}"));
            cx.emit(TreeEvent::OpenFile(full));
        }
        cx.notify();
    }

    fn move_sel(&mut self, delta: isize, cx: &mut Context<Self>) {
        let rows = self.model.rows();
        if rows.is_empty() {
            return;
        }
        let cur = self.selected.as_ref().and_then(|s| rows.iter().position(|r| &r.path == s));
        let next = match cur {
            None => 0,
            Some(i) => (i as isize + delta).clamp(0, rows.len() as isize - 1) as usize,
        };
        self.selected = Some(rows[next].path.clone());
        self.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn on_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let m = &ev.keystroke.modifiers;
        if m.control || m.alt || m.platform {
            return;
        }
        let cur = self.selected.as_ref().and_then(|s| self.model.rows().iter().find(|r| &r.path == s).cloned());
        match ev.keystroke.key.as_str() {
            "down" => self.move_sel(1, cx),
            "up" => self.move_sel(-1, cx),
            "right" => {
                if let Some(r) = cur.filter(|r| r.is_dir && !r.expanded) {
                    self.toggle(&r.path, cx);
                }
            }
            "left" => {
                if let Some(r) = cur {
                    if r.is_dir && r.expanded {
                        self.toggle(&r.path, cx);
                    } else if let Some((parent, _)) = r.path.rsplit_once('/') {
                        self.selected = Some(parent.to_string());
                        cx.notify();
                    }
                }
            }
            "enter" => {
                if let Some(r) = cur {
                    self.activate(&r, cx);
                }
            }
            "escape" => cx.emit(TreeEvent::ReturnFocus),
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Render for TreeView {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = self.root.path().rsplit(['/', '\\']).find(|c| !c.is_empty()).unwrap_or("/").to_string();
        let status = match (&self.error, self.loaded) {
            (Some(_), _) => "sin acceso".to_string(),
            (None, false) => "cargando…".to_string(),
            (None, true) => format!("{} entradas", self.model.len()),
        };
        let n = self.model.rows().len();
        let list = uniform_list(
            "arbol-filas",
            n,
            cx.processor(|this: &mut TreeView, range: std::ops::Range<usize>, w: &mut Window, cx: &mut Context<TreeView>| {
                let t = cx.theme();
                let c = th::color;
                let has_focus = this.focus.is_focused(w);
                let rows = this.model.rows();
                range
                    .filter_map(|i| rows.get(i).cloned().map(|r| (i, r)))
                    .map(|(i, r)| {
                        let sel = this.selected.as_deref() == Some(r.path.as_str());
                        let rr = r.clone();
                        let marked = sel && has_focus;
                        let nerd = crate::fonts::nerd_active();
                        let glyph_color = c(if sel { t.fg.secondary } else { t.fg.muted });
                        // Sangría: una columna de `s3` por nivel, sin guías (la maqueta aprobada no las dibuja, S46).
                        let guides = (0..r.depth).map(|_| div().w(px(t.space.s3)).h_full().flex_none());
                        // Caja del chevron (solo carpetas; en ficheros queda vacía para alinear los iconos) y del icono de tipo.
                        let chevron = div().w(px(t.space.s3)).flex_none().flex().justify_center().font_family(crate::fonts::terminal_family()).text_size(px(t.text.xs.size)).text_color(c(t.fg.muted)).when(r.is_dir, |d| d.child(icons::chevron(r.expanded, nerd).to_string()));
                        let icon = div()
                            .w(px(t.widths.icon))
                            .flex_none()
                            .flex()
                            .justify_center()
                            .font_family(crate::fonts::terminal_family())
                            .text_size(px(t.widths.icon_glyph))
                            .text_color(glyph_color)
                            .when(nerd, |d| d.child(icons::glyph(icons::kind(&r.name, r.is_dir, r.expanded)).to_string()));
                        // Seleccionada con foco: `selection` + barra de 2 px de acento (el relleno izquierdo la compensa para que
                        // el contenido no se mueva); sin foco: `bg.raised` sin barra (UX §5).
                        th::text(div().id(("fila", i)), t.text.base)
                            .h(px(t.heights.tree_row))
                            .w_full()
                            .flex()
                            .flex_row()
                            .items_center()
                            .pl(px(if marked { t.space.s2 - t.borders.marker } else { t.space.s2 }))
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_color(c(if sel || r.is_dir { t.fg.primary } else { t.fg.secondary }))
                            .when(marked, |d| d.bg(c(t.selection)).border_l(px(t.borders.marker)).border_color(c(t.accent.base)))
                            .when(sel && !has_focus, |d| d.bg(c(t.bg.raised)))
                            .hover(|s| s.bg(c(t.bg.raised)))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _e: &ClickEvent, w, cx| {
                                this.focus.focus(w, cx);
                                this.activate(&rr, cx)
                            }))
                            .children(guides)
                            .child(chevron)
                            .child(icon)
                            .child(div().ml(px(t.space.s2)).min_w_0().overflow_hidden().child(r.name.clone()))
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.scroll)
        .flex_1()
        .min_h_0();
        // Story 24: árbol vacío, ilegible o sin helper -> estado vacío en lugar de la lista.
        let list: AnyElement = match agm_core::empty::tree_state(self.error.as_deref(), self.loaded, self.model.len()) {
            Some(s) => crate::empty_state::render(&s.into(), "arbol-vacio", None, w, cx),
            None => list.into_any_element(),
        };
        let t = cx.theme();
        let c = th::color;
        div()
            .w(px(t.widths.tree))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(c(t.bg.surface))
            .border_r(px(t.borders.hairline))
            .border_color(c(t.border.default))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _w, cx| this.on_key(ev, cx)))
            .child(
                th::text(div(), t.text.sm)
                    .h(px(t.heights.tree_row))
                    .flex_none()
                    .px(px(t.space.s2))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .text_color(c(t.fg.muted))
                    .child(div().overflow_hidden().whitespace_nowrap().child(name))
                    .child(div().flex_none().ml(px(t.space.s2)).child(status)),
            )
            .child(list)
    }
}

use gpui::prelude::FluentBuilder;
