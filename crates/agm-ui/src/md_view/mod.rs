//! `md_view`: componente GPUI que pinta un `agm_md::Doc` con los tokens del tema activo (story 102, FR-92 (b),
//! architecture §16.2 (b), S223/S279/S280, R80). Lo usarán el manual (109) y la vista previa del editor (v1.8).
//!
//! - **Tema**: todo color y medida sale del tema escalado por el zoom (`scale::ZoomTheme`, story 123); no suscribe nada: un cambio de tema (`set_theme` →
//!   `refresh_windows`) lo repinta, y al ver otra `agm_theme::generation()` caducan alturas, resaltado y anchos de columna.
//! - **Virtualización**: lista de elementos de altura variable (`gpui::list`); solo se forman los visibles ± una pantalla.
//!   El desplazamiento se ancla a `(elemento, desfase)`, no a píxeles: medir no mueve lo visible y saltar a una ancla es
//!   exacto (R80, ver `layout`). Los bloques gigantes se trocean (`layout::flatten`).
//! - **Reposo**: sin temporizadores ni animaciones propios (la barra de desplazamiento reutiliza el desvanecimiento de un
//!   disparo de `scrollbar`, y solo tras actividad).
//! - **Enlaces**: `links::resolve_link`; `#ancla` salta aquí, el resto se entrega a `MdContext::on_link`.
mod blocks;
mod code;
mod layout;
mod links;
pub(crate) mod scale;
mod search;
mod table;

pub use links::{resolve_link, LinkTarget};

use crate::scrollbar::{self, ScrollSource, ScrollbarState};
use crate::theme::{self as th, ActiveTheme};
use agm_core::viewer::Span;
use agm_md::{Doc, HeadingRef};
use gpui::*;
use layout::{Change, Item, LayoutKey, Tracker};
pub(crate) use scale::ZoomTheme;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

/// Claves de estado de bloques anidados (en citas/listas) arrancan aquí para no chocar con los índices de bloque de primer
/// nivel.
pub(crate) const NESTED_KEY_BASE: usize = 1 << 40;

/// Qué hace la vista hacia fuera.
#[derive(Clone)]
pub struct MdContext {
    /// Carpeta del documento: contra ella se resuelven (y se acotan) los enlaces relativos, `file:` e imágenes locales.
    pub base_dir: Option<PathBuf>,
    /// Se llama con enlaces a archivos (dentro de `base_dir`) y `http(s)` ya validados. Las anclas no llegan aquí.
    pub on_link: Arc<dyn Fn(LinkTarget, &mut App)>,
    /// Texto a copiar desde un bloque de código; por defecto, el portapapeles de GPUI.
    pub on_copy: Option<Arc<dyn Fn(&str, &mut App)>>,
}

impl MdContext {
    pub fn new(on_link: impl Fn(LinkTarget, &mut App) + 'static) -> Self {
        MdContext {
            base_dir: None,
            on_link: Arc::new(on_link),
            on_copy: None,
        }
    }

    pub fn with_base_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.base_dir = Some(dir.into());
        self
    }

    pub fn with_on_copy(mut self, f: impl Fn(&str, &mut App) + 'static) -> Self {
        self.on_copy = Some(Arc::new(f));
        self
    }
}

/// Contexto compartido por los manejadores de clic de un documento (se recrea con cada `set_source`).
pub(crate) struct LinkCtx {
    state: ListState,
    anchors: HashMap<String, usize>,
    ctx: MdContext,
}

impl LinkCtx {
    /// Salta al encabezado `id`; `false` si no existe.
    fn jump(&self, id: &str) -> bool {
        match self.anchors.get(id) {
            Some(&ix) => {
                self.state.scroll_to(ListOffset {
                    item_ix: ix,
                    offset_in_item: Pixels::ZERO,
                });
                true
            }
            None => false,
        }
    }

    /// Clic en un enlace: ancla → salto interno; archivo/web permitidos → `on_link`; lo demás, nada.
    pub(crate) fn activate(&self, url: &str, cx: &mut App) {
        match resolve_link(url, self.ctx.base_dir.as_deref()) {
            Some(LinkTarget::Anchor(id)) => {
                if self.jump(&id) {
                    cx.refresh_windows();
                }
            }
            Some(t) => (self.ctx.on_link)(t, cx),
            None => {}
        }
    }
}

/// Desplazamiento horizontal propio de una tabla o bloque de código.
#[derive(Clone)]
pub(crate) struct HScroll {
    pub handle: ScrollHandle,
    pub bar: ScrollbarState,
}

/// Opciones heredadas al pintar un bloque (y los anidados): elemento de lista, colores base y profundidad.
pub(crate) struct Opts {
    pub ix: usize,
    pub fg: Hsla,
    pub code_bg: Hsla,
    pub depth: usize,
    seq: Rc<Cell<usize>>,
    /// Coincidencias de búsqueda ya marcadas en este elemento (en orden de pintado) y la que es la «actual» (story 109).
    pub hit: Rc<Cell<usize>>,
    pub cur_hit: Option<usize>,
}

impl Opts {
    pub fn root(ix: usize, t: &agm_theme::Theme) -> Self {
        Opts {
            ix,
            fg: th::color(t.fg.primary),
            code_bg: th::color(t.bg.raised),
            depth: 0,
            seq: Rc::new(Cell::new(0)),
            hit: Rc::new(Cell::new(0)),
            cur_hit: None,
        }
    }

    /// Opciones de un bloque hijo: una profundidad más, mismos colores y contador de ids.
    pub fn child(&self) -> Self {
        Opts {
            ix: self.ix,
            fg: self.fg,
            code_bg: self.code_bg,
            depth: self.depth + 1,
            seq: self.seq.clone(),
            hit: self.hit.clone(),
            cur_hit: self.cur_hit,
        }
    }

    fn bump(&self) -> usize {
        let n = self.seq.get();
        self.seq.set(n + 1);
        n
    }

    /// Id de elemento único dentro del fotograma (elemento de lista + contador).
    pub fn next_id(&self, name: &'static str) -> ElementId {
        ElementId::NamedInteger(name.into(), ((self.ix as u64) << 16) | self.bump() as u64)
    }

    /// Clave de estado (resaltado, anchos, desplazamiento) de un bloque anidado.
    pub fn next_key(&self) -> usize {
        NESTED_KEY_BASE + (self.ix << 12) + self.bump()
    }
}

/// Rueda sobre una tabla o bloque de código desbordados: la vertical es del documento; solo con Mayús (o con rueda
/// horizontal, que gpui ya atiende por `restrict_scroll_to_axis`) se desplaza en horizontal.
pub(crate) fn shift_wheel(h: &HScroll) -> impl Fn(&ScrollEvent, &mut Window, &mut App) + 'static {
    let handle = h.handle.clone();
    move |ev, window, cx| {
        if !ev.modifiers.shift {
            return;
        }
        let d = ev.delta.pixel_delta(window.line_height());
        if d.x.is_zero() && !d.y.is_zero() {
            let max = handle.max_offset().x;
            let mut o = handle.offset();
            o.x = (o.x + d.y).clamp(-max, Pixels::ZERO);
            handle.set_offset(o);
            cx.stop_propagation();
            cx.notify(window.current_view());
        }
    }
}

/// Reintentos máximos (un fotograma cada uno) del salto a una coincidencia dentro de un elemento muy alto.
const MAX_REVEAL_TRIES: u32 = 40;

/// Posición real (ventana) de la coincidencia actual y, si está en una tabla/código, su desplazamiento horizontal.
pub(crate) struct Hit {
    x: f32,
    y: f32,
    hs: Option<ScrollHandle>,
}

/// Desplazamiento vertical que deja en el cuarto superior una coincidencia en `y` si cae fuera de [top, top+70 % del alto].
pub(crate) fn reveal_dy(y: f32, top: f32, h: f32) -> Option<f32> {
    (y < top || y > top + h * 0.7).then_some(y - top - h * 0.25)
}

/// Nuevo desfase horizontal (≤ 0, dentro de `-max..=0`) de una tabla/código para mostrar una coincidencia en `x`
/// (ventana) si queda fuera del 85 % izquierdo del área visible; la deja al cuarto izquierdo. `None` si ya se ve.
pub(crate) fn reveal_dx(x: f32, left: f32, w: f32, off_x: f32, max: f32) -> Option<f32> {
    if w <= 0.0 || (x >= left && x <= left + w * 0.85) {
        return None;
    }
    let nx = (off_x - (x - left - w * 0.25)).clamp(-max.max(0.0), 0.0);
    ((nx - off_x).abs() >= 0.5).then_some(nx)
}

/// Barra vertical sobre la lista virtualizada.
struct ListScroll(ListState);

impl ScrollSource for ListScroll {
    fn metrics(&self, axis: Axis) -> Option<agm_core::scrollbar::Metrics> {
        if axis != Axis::Vertical {
            return None;
        }
        let vp = f32::from(self.0.viewport_bounds().size.height);
        if vp <= f32::default() {
            return None;
        }
        let max = f32::from(self.0.max_offset_for_scrollbar().y);
        let off = -f32::from(self.0.scroll_px_offset_for_scrollbar().y);
        Some(agm_core::scrollbar::Metrics {
            content: vp + max,
            viewport: vp,
            offset: off,
        })
    }

    fn scroll_to(&self, axis: Axis, offset: f32) {
        if axis == Axis::Vertical {
            self.0
                .set_offset_from_scrollbar(point(Pixels::ZERO, th::px(-offset)));
        }
    }

    fn drag_start(&self, _axis: Axis) {
        self.0.scrollbar_drag_started();
    }

    fn drag_end(&self, _axis: Axis) {
        self.0.scrollbar_drag_ended();
    }
}

/// Resultado de buscar la información de una imagen local: ruta y tamaño natural.
type ImgInfo = Option<(PathBuf, u32, u32)>;

/// Búsqueda activa (story 109): consulta plegada, coincidencias por elemento y la actual (0-based, global).
struct Search {
    needle: Vec<char>,
    hits: Vec<(usize, usize)>,
    total: usize,
    cur: usize,
}

impl Search {
    /// `(elemento, n.º de coincidencia dentro del elemento)` de la coincidencia global `g`.
    fn locate(&self, g: usize) -> Option<(usize, usize)> {
        let mut rest = g;
        for &(ix, n) in &self.hits {
            if rest < n {
                return Some((ix, rest));
            }
            rest -= n;
        }
        None
    }
}

/// La vista.
pub struct MdView {
    pub(crate) source: Arc<str>,
    pub(crate) doc: Arc<Doc>,
    pub(crate) items: Rc<Vec<Item>>,
    pub(crate) ctx: MdContext,
    pub(crate) links: Rc<LinkCtx>,
    pub(crate) state: ListState,
    scrollbar: ScrollbarState,
    tracker: Tracker,
    focus: FocusHandle,
    pub(crate) hl: HashMap<usize, (u64, Option<Rc<Vec<Vec<Span>>>>)>,
    pub(crate) cols: HashMap<usize, (u64, Rc<Vec<f32>>)>,
    pub(crate) hscroll: HashMap<usize, HScroll>,
    pub(crate) copied: Option<usize>,
    pub(crate) syntax_ready: bool,
    images: HashMap<String, ImgInfo>,
    /// Ancho de lista para el que se aplicó la altura inicial estimada (la lista la descarta al cambiar de ancho).
    hinted_w: f32,
    /// Ancho de la lista (el del último pintado; en el primer fotograma, aún sin medir, el de la ventana). Se fija en `render`:
    /// dentro de `render_item` no se puede consultar la lista (tiene su estado prestado en ese momento).
    pub(crate) view_w: f32,
    /// Ya se pidió el segundo fotograma (aplica la estimación en cuanto se conoce el ancho de la lista).
    second_frame: bool,
    search: Option<Search>,
    /// Salto pendiente a una coincidencia: (elemento, reintentos). `hit_y` la posición real que anota el pintor.
    reveal: Option<(usize, u32)>,
    reveal_armed: bool,
    hit_y: Rc<RefCell<Option<Hit>>>,
    /// Desplazamiento horizontal de la tabla/código que se está pintando (lo lee `hit_probe`).
    pub(crate) cur_hs: Rc<RefCell<Option<ScrollHandle>>>,
    /// Tema escalado por el zoom (story 123): lo único que leen los pintores en lugar de `cx.theme()`.
    zt: ZoomTheme,
    /// Zoom del último pintado (para escalar el desfase del ancla al cambiarlo).
    last_zoom: u32,
}

impl MdView {
    /// Tema escalado vigente (el manual lo usa para su índice y barra de búsqueda).
    pub(crate) fn zoomed(&mut self) -> Rc<agm_theme::Theme> {
        self.zt.get()
    }

    pub fn new(source: Arc<str>, ctx: MdContext, cx: &mut Context<Self>) -> Self {
        let t = cx.theme();
        let state = ListState::new(0, ListAlignment::Top, th::px(t.heights.menu_max));
        let mut v = MdView {
            source: Arc::from(""),
            doc: Arc::new(Doc::default()),
            items: Rc::new(Vec::new()),
            links: Rc::new(LinkCtx {
                state: state.clone(),
                anchors: HashMap::new(),
                ctx: ctx.clone(),
            }),
            ctx,
            state,
            scrollbar: ScrollbarState::new(cx),
            tracker: Tracker::default(),
            focus: cx.focus_handle(),
            hl: HashMap::new(),
            cols: HashMap::new(),
            hscroll: HashMap::new(),
            copied: None,
            syntax_ready: false,
            images: HashMap::new(),
            hinted_w: f32::default(),
            view_w: f32::default(),
            second_frame: false,
            search: None,
            reveal: None,
            reveal_armed: false,
            hit_y: Rc::new(RefCell::new(None)),
            cur_hs: Rc::new(RefCell::new(None)),
            zt: ZoomTheme::new(),
            last_zoom: crate::zoom::size(),
        };
        v.load(source, cx);
        v.ensure_syntax(cx);
        v
    }

    /// Cambia el texto (vista previa del editor, v1.8). Si es idéntico no hace nada; si no, reparsea y vuelve arriba.
    pub fn set_source(&mut self, source: Arc<str>, cx: &mut Context<Self>) {
        if *source == *self.source {
            return;
        }
        self.load(source, cx);
        cx.notify();
    }

    /// Story 144: como `set_source` pero con el `Doc` ya analizado fuera del hilo de UI (vista previa del editor), y
    /// conservando el bloque de primer nivel que se veía arriba (no vuelve al inicio al teclear).
    pub fn set_parsed(&mut self, source: Arc<str>, doc: Arc<Doc>, cx: &mut Context<Self>) {
        if *source == *self.source {
            return;
        }
        let keep = self.top_block();
        self.install(source, doc);
        self.scroll_to_block(keep);
        cx.notify();
    }

    /// Bloque de primer nivel del elemento que está en lo alto de la vista (story 144).
    pub fn top_block(&self) -> usize {
        self.items
            .get(self.top_item())
            .map_or(0, |i| layout::block_of(*i))
    }

    /// Sube el bloque de primer nivel `block` (acotado al último) a lo alto de la vista (story 144). No repinta por sí
    /// solo: quien llama ya está notificando.
    pub fn scroll_to_block(&mut self, block: usize) {
        if let Some(ix) = layout::first_item_of_block(&self.items, block) {
            self.state.scroll_to(ListOffset {
                item_ix: ix,
                offset_in_item: Pixels::ZERO,
            });
        }
    }

    fn load(&mut self, source: Arc<str>, _cx: &mut Context<Self>) {
        let doc = Arc::new(agm_md::parse(&source));
        self.install(source, doc);
    }

    fn install(&mut self, source: Arc<str>, doc: Arc<Doc>) {
        let zt = self.zt.get();
        let t = &*zt;
        let items = layout::flatten(&doc);
        let anchors = layout::anchors(&doc, &items);
        // Con la lista ya medida se siembra la altura estimada; en la primera carga (ancho aún desconocido) la lista la
        // descartaría al formarse, así que se aplica en el segundo fotograma (`render`), fuera del camino del primero.
        let vp = f32::from(self.state.viewport_bounds().size.width);
        let est = (vp > f32::default())
            .then(|| layout::mean_estimate(&doc, &items, vp, t))
            .flatten();
        match est {
            Some(h) => self.state.reset_with_uniform_height(items.len(), th::px(h)),
            None => self.state.reset(items.len()),
        }
        self.hinted_w = f32::default();
        self.links = Rc::new(LinkCtx {
            state: self.state.clone(),
            anchors,
            ctx: self.ctx.clone(),
        });
        self.source = source;
        self.doc = doc;
        self.items = Rc::new(items);
        self.hl.clear();
        self.cols.clear();
        self.hscroll.clear();
        self.images.clear();
        self.copied = None;
        self.search = None;
        self.reveal = None;
    }

    /// Documento actual (el manual construye su índice con `doc().headings()`).
    pub fn doc(&self) -> &Doc {
        &self.doc
    }

    /// Encabezados en orden de documento.
    pub fn headings(&self) -> Vec<HeadingRef<'_>> {
        self.doc.headings()
    }

    /// Desplaza hasta el encabezado `id` (ancla). `false` si no existe.
    pub fn scroll_to_heading(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let ok = self.links.jump(id);
        if ok {
            cx.notify();
        }
        ok
    }

    /// Índice del elemento de lista que contiene el encabezado `id` (para saber en qué sección se está).
    pub fn anchor_item(&self, id: &str) -> Option<usize> {
        self.links.anchors.get(id).copied()
    }

    /// Elemento de lista en lo alto de la vista.
    pub fn top_item(&self) -> usize {
        self.state.logical_scroll_top().item_ix
    }

    /// Busca `query` (sin distinguir mayúsculas ni diacríticos) y salta a la primera coincidencia desde lo que se ve.
    /// Devuelve cuántas hay. Consulta vacía = quita la búsqueda. Trabaja sobre el `Doc`, no instancia bloques.
    pub fn set_search(&mut self, query: &str, cx: &mut Context<Self>) -> usize {
        let needle = search::needle(query);
        if needle.is_empty() {
            return self.clear_search(cx);
        }
        let hits = search::scan(&self.doc, &self.items, &needle);
        let total: usize = hits.iter().map(|h| h.1).sum();
        let top = self.top_item();
        let mut cur = 0;
        let mut acc = 0;
        for &(ix, n) in &hits {
            if ix >= top {
                cur = acc;
                break;
            }
            acc += n;
        }
        self.search = Some(Search {
            needle,
            hits,
            total,
            cur,
        });
        self.reveal_hit();
        cx.notify();
        total
    }

    /// Quita la búsqueda y sus marcas.
    pub fn clear_search(&mut self, cx: &mut Context<Self>) -> usize {
        if self.search.take().is_some() {
            cx.notify();
        }
        0
    }

    /// Coincidencia siguiente (`forward`) o anterior, con vuelta al otro extremo. Devuelve `(actual 1-based, total)`.
    pub fn search_step(&mut self, forward: bool, cx: &mut Context<Self>) -> (usize, usize) {
        if let Some(s) = self.search.as_mut().filter(|s| s.total > 0) {
            s.cur = if forward {
                (s.cur + 1) % s.total
            } else {
                (s.cur + s.total - 1) % s.total
            };
            self.reveal_hit();
            cx.notify();
        }
        self.search_status()
    }

    /// `(actual 1-based, total)`; `(0, 0)` sin búsqueda o sin coincidencias.
    pub fn search_status(&self) -> (usize, usize) {
        match &self.search {
            Some(s) if s.total > 0 => (s.cur + 1, s.total),
            _ => (0, 0),
        }
    }

    /// Desplaza hasta la coincidencia actual (con un poco de contexto por encima en código y tablas).
    fn reveal_hit(&mut self) {
        let Some(s) = &self.search else { return };
        let Some((ix, _)) = s.locate(s.cur) else {
            return;
        };
        // Primero al principio del elemento (siempre pintable, aunque sea más alto que la ventana); el ajuste fino lo hace
        // `adjust_reveal` con la posición REAL de la coincidencia (la reporta el pintor), no con estimaciones.
        self.state.scroll_to(ListOffset {
            item_ix: ix,
            offset_in_item: Pixels::ZERO,
        });
        *self.hit_y.borrow_mut() = None;
        self.reveal = Some((ix, 0));
    }

    /// Segundo paso del salto: con la `y` real de la coincidencia (ventana) desplaza para dejarla visible, en el cuarto
    /// superior. Si no se pintó (elemento más alto que la zona pintada) avanza media ventana y reintenta.
    fn adjust_reveal(&mut self, cx: &mut Context<Self>) {
        self.reveal_armed = false;
        let Some((ix, tries)) = self.reveal else {
            return;
        };
        if self.search.is_none() {
            self.reveal = None;
            return;
        }
        let vb = self.state.viewport_bounds();
        let (top, h) = (f32::from(vb.origin.y), f32::from(vb.size.height));
        let hit = self.hit_y.borrow_mut().take();
        match hit {
            Some(hit) => {
                self.reveal = None;
                if let Some(dy) = reveal_dy(hit.y, top, h) {
                    self.state.scroll_by(th::px(dy));
                }
                // Coincidencia en una tabla o código desbordados en horizontal: mostrar también la columna.
                if let Some(hs) = hit.hs {
                    let b = hs.bounds();
                    let (left, w) = (f32::from(b.origin.x), f32::from(b.size.width));
                    let off = hs.offset();
                    let max = f32::from(hs.max_offset().x);
                    if let Some(nx) = reveal_dx(hit.x, left, w, f32::from(off.x), max) {
                        hs.set_offset(point(th::px(nx), off.y));
                    }
                }
            }
            None if tries < MAX_REVEAL_TRIES
                && h > 0.0
                && self.state.logical_scroll_top().item_ix == ix =>
            {
                self.reveal = Some((ix, tries + 1));
                self.state.scroll_by(th::px(h * 0.5));
            }
            None => self.reveal = None,
        }
        cx.notify();
    }

    /// Hijo invisible que, al pintarse tras el texto `layout`, anota la `y` de la coincidencia actual (byte `start`).
    pub(crate) fn hit_probe(&self, layout: TextLayout, start: usize) -> AnyElement {
        let y = self.hit_y.clone();
        let hs = self.cur_hs.borrow().clone();
        canvas(
            |_, _, _| (),
            move |_, _, _, _| {
                if let Some(p) = layout.position_for_index(start) {
                    *y.borrow_mut() = Some(Hit {
                        x: f32::from(p.x),
                        y: f32::from(p.y),
                        hs: hs.clone(),
                    });
                }
            },
        )
        .absolute()
        .size_0()
        .into_any_element()
    }

    /// Marcas de búsqueda de un texto que se está pintando: `(rango, es la actual)`. Avanza el contador de `o`.
    pub(crate) fn marks(&self, text: &str, o: &Opts) -> Vec<(Range<usize>, bool)> {
        let Some(s) = &self.search else {
            return Vec::new();
        };
        search::find_all(text, &s.needle)
            .into_iter()
            .map(|r| {
                let i = o.hit.get();
                o.hit.set(i + 1);
                (r, o.cur_hit == Some(i))
            })
            .collect()
    }

    /// ¿Hay búsqueda activa? (los pintores la consultan antes de trabajar de más).
    pub(crate) fn searching(&self) -> bool {
        self.search.is_some()
    }

    /// Cambia el destino de los enlaces y la carpeta base sin tocar el texto (p. ej. al guardar el archivo en otra carpeta).
    pub fn set_context(&mut self, ctx: MdContext, cx: &mut Context<Self>) {
        self.ctx = ctx;
        self.links = Rc::new(LinkCtx {
            state: self.state.clone(),
            anchors: self.links.anchors.clone(),
            ctx: self.ctx.clone(),
        });
        self.images.clear();
        cx.notify();
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub(crate) fn key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let m = ev.keystroke.modifiers;
        let key = ev.keystroke.key.as_str();
        if m.alt || m.platform || (m.control && !matches!(key, "home" | "end")) {
            return;
        }
        let zt = self.zt.get();
        let t = &*zt;
        let vh = self.state.viewport_bounds().size.height;
        let line = th::px(layout::body_text(t).line);
        match key {
            "pagedown" | "space" if !m.shift => self.state.scroll_by(vh - line),
            "pageup" => self.state.scroll_by(-(vh - line)),
            "space" => self.state.scroll_by(-(vh - line)),
            "down" => self.state.scroll_by(line * 3.0),
            "up" => self.state.scroll_by(-(line * 3.0)),
            "home" => self.state.scroll_to(ListOffset::default()),
            "end" => self.state.scroll_to_end(),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
}

/// Lectura acotada de una imagen local (S146): ruta dentro de `base_dir`, formato de mapa de bits con dimensiones en la
/// cabecera y dentro de los límites de `imgview`. Cualquier otra cosa = sin imagen (se pinta el texto alternativo).
pub(crate) fn probe_image(url: &str, base: Option<&std::path::Path>) -> ImgInfo {
    use agm_core::imgview::{self, ImgKind};
    use std::io::Read;
    let LinkTarget::Path { path, .. } = resolve_link(url, base)? else {
        return None;
    };
    let kind = imgview::kind_of(path.to_str()?)?;
    if matches!(kind, ImgKind::Svg | ImgKind::Ico) {
        return None;
    }
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let total = meta.len();
    let mut head = Vec::new();
    std::fs::File::open(&path)
        .ok()?
        .take(imgview::HEAD_BYTES as u64)
        .read_to_end(&mut head)
        .ok()?;
    let hd = imgview::header(kind, &head, total).ok()?;
    let (w, h) = hd.dims?;
    imgview::check_limits(total, w, h).ok()?;
    (w > 0 && h > 0).then_some((path, w, h))
}

impl MdView {
    pub(crate) fn render_image(
        &mut self,
        url: &str,
        _title: &str,
        alt: &str,
        _o: &Opts,
        t: &agm_theme::Theme,
    ) -> AnyElement {
        let info = match self.images.get(url) {
            Some(i) => i.clone(),
            None => {
                let i = probe_image(url, self.ctx.base_dir.as_deref());
                self.images.insert(url.to_string(), i.clone());
                i
            }
        };
        match info {
            Some((path, w, h)) => div()
                .w(th::px(w as f32))
                .max_w_full()
                .aspect_ratio(w as f32 / h as f32)
                .rounded(th::px(t.radii.md))
                .overflow_hidden()
                .border(th::px(t.borders.hairline))
                .border_color(th::color(t.border.default))
                .child(img(path).size_full().object_fit(ObjectFit::Contain))
                .into_any_element(),
            None => {
                let label = if alt.is_empty() { "imagen" } else { alt };
                th::text(div(), t.text.sm)
                    .px(th::px(t.space.s3))
                    .py(th::px(t.space.s2))
                    .rounded(th::px(t.radii.md))
                    .border(th::px(t.borders.hairline))
                    .border_color(th::color(t.border.default))
                    .text_color(th::color(t.fg.muted))
                    .font_family(crate::fonts::ui_family())
                    .child(format!("[{label}]"))
                    .into_any_element()
            }
        }
    }
}

/// Repintados de la vista (medición de reposo de la story 102: debe quedar quieto sin actividad).
#[cfg(feature = "test-hooks")]
pub static RENDERS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

impl Render for MdView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(feature = "test-hooks")]
        RENDERS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let zt = self.zt.get();
        let t = &*zt;
        let vp = f32::from(self.state.viewport_bounds().size.width);
        self.view_w = if vp > f32::default() {
            vp
        } else {
            f32::from(window.viewport_size().width)
        };
        if !self.second_frame {
            // La lista descarta la altura inicial al formarse por primera vez; un segundo fotograma (una sola vez, ya
            // pintado el primero) la restituye con el ancho real y deja el pulgar de la barra con su tamaño.
            self.second_frame = true;
            let me = cx.entity();
            window.on_next_frame(move |_w, cx| me.update(cx, |_, cx| cx.notify()));
        }
        if self.reveal.is_some() && !self.reveal_armed {
            self.reveal_armed = true;
            let me = cx.entity();
            window.on_next_frame(move |_w, cx| me.update(cx, |v, cx| v.adjust_reveal(cx)));
        }
        let key = LayoutKey::new(vp, agm_theme::generation(), t);
        if self.tracker.observe(key) == Change::Restyled {
            // Tema o zoom nuevos: caducan alturas medidas, resaltado y anchos de columna (el ancho solo lo reajusta la lista).
            // El ancla (elemento, desfase) se conserva: el desfase en px se reescala con el zoom, así se queda en la misma
            // sección y a la misma fracción de ella.
            let zoom = crate::zoom::size();
            let top = self.state.logical_scroll_top();
            self.hl.clear();
            self.cols.clear();
            self.state.remeasure();
            if zoom != self.last_zoom {
                let k = scale::factor(zoom) / scale::factor(self.last_zoom);
                self.last_zoom = zoom;
                self.hinted_w = f32::default();
                self.state.scroll_to(ListOffset {
                    item_ix: top.item_ix,
                    offset_in_item: top.offset_in_item * k,
                });
            }
        }
        if vp > f32::default() && (vp - self.hinted_w).abs() >= 1.0 {
            self.hinted_w = vp;
            if let Some(h) = layout::mean_estimate(&self.doc, &self.items, vp, t) {
                self.state.clone().with_uniform_item_height(th::px(h));
            }
        }
        let list = list(
            self.state.clone(),
            cx.processor(|this, ix, window, cx| this.render_item(ix, window, cx)),
        )
        .size_full();
        div()
            .id("md-view")
            .key_context("MdView")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _w, cx| this.key(ev, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _e, window, cx| window.focus(&this.focus, cx)),
            )
            .size_full()
            .relative()
            .bg(th::color(t.bg.base))
            .text_color(th::color(t.fg.primary))
            .child(list)
            .child(scrollbar::scrollbar(
                &self.scrollbar,
                ListScroll(self.state.clone()),
                Axis::Vertical,
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui::*` trae un atributo `test` propio que taparía al de la librería estándar.
    use std::prelude::v1::test;

    #[test]
    fn opts_da_ids_y_claves_unicos_por_elemento() {
        let t = agm_theme::active();
        let o = Opts::root(7, t);
        let c = o.child();
        let ids = [o.next_id("a"), c.next_id("a"), o.next_id("a")];
        assert_ne!(ids[0], ids[1]);
        assert_ne!(ids[1], ids[2]);
        let k1 = o.next_key();
        let k2 = c.next_key();
        assert_ne!(k1, k2);
        assert!(k1 >= NESTED_KEY_BASE);
        // dos elementos distintos de la lista no comparten claves
        let p = Opts::root(8, t);
        assert_ne!(p.next_key(), Opts::root(7, t).next_key());
        assert_eq!(c.depth, 1);
    }

    #[test]
    fn probe_image_acota_formato_ruta_y_limites() {
        let dir = std::env::temp_dir().join(format!("agm-md102-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // PNG 1×1 mínimo
        let png: [u8; 67] = [
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9C, 0x63, 0xF8, 0xFF, 0xFF, 0x3F, 0x00, 0x05, 0xFE, 0x02, 0xFE, 0xA7, 0x35, 0x81,
            0x84, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42,
        ];
        std::fs::write(dir.join("a.png"), png).unwrap();
        std::fs::write(dir.join("b.svg"), "<svg/>").unwrap();
        std::fs::write(dir.join("c.png"), b"no es png").unwrap();
        let ok = probe_image("a.png", Some(&dir));
        assert!(matches!(ok, Some((_, 1, 1))), "{ok:?}");
        assert!(probe_image("b.svg", Some(&dir)).is_none(), "svg no");
        assert!(
            probe_image("c.png", Some(&dir)).is_none(),
            "contenido inválido"
        );
        assert!(probe_image("nada.png", Some(&dir)).is_none());
        assert!(
            probe_image("../a.png", Some(&dir)).is_none(),
            "fuera de base"
        );
        assert!(probe_image("https://x.io/a.png", Some(&dir)).is_none());
        assert!(probe_image("a.png", None).is_none(), "sin base no hay ruta");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn el_contexto_se_construye_con_ayudantes() {
        let c = MdContext::new(|_, _| {})
            .with_base_dir("/x")
            .with_on_copy(|_, _| {});
        assert_eq!(c.base_dir.as_deref(), Some(std::path::Path::new("/x")));
        assert!(c.on_copy.is_some());
    }
}

#[cfg(test)]
mod reveal_tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn dy_no_mueve_si_ya_se_ve_y_deja_en_el_cuarto_superior_si_no() {
        // ventana y 100..900 (h 800): visible hasta 100 + 560
        assert_eq!(reveal_dy(300.0, 100.0, 800.0), None);
        assert_eq!(reveal_dy(660.0, 100.0, 800.0), None);
        // por debajo: la coincidencia pasa a 100 + 200
        assert_eq!(reveal_dy(1500.0, 100.0, 800.0), Some(1200.0));
        // por encima (negativo = sube)
        assert_eq!(reveal_dy(40.0, 100.0, 800.0), Some(-260.0));
    }

    #[test]
    fn dx_muestra_la_celda_oculta_sin_pasarse_del_desborde() {
        // área 50..450 (w 400), desfase 0, desborde máximo 1000
        assert_eq!(reveal_dx(200.0, 50.0, 400.0, 0.0, 1000.0), None);
        // celda a 800: queda a 50 + 100 → desfase -(800-50-100) = -650
        assert_eq!(reveal_dx(800.0, 50.0, 400.0, 0.0, 1000.0), Some(-650.0));
        // no pasa del máximo
        assert_eq!(reveal_dx(2000.0, 50.0, 400.0, 0.0, 300.0), Some(-300.0));
        // celda oculta a la izquierda con la tabla ya desplazada: vuelve
        assert_eq!(reveal_dx(0.0, 50.0, 400.0, -500.0, 1000.0), Some(-350.0));
        // sin desborde o ya en el tope: nada
        assert_eq!(reveal_dx(800.0, 50.0, 400.0, 0.0, 0.0), None);
        assert_eq!(reveal_dx(800.0, 50.0, 400.0, -300.0, 300.0), None);
    }
}
