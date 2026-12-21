//! Vista especial «Uso de IA y trabajo» (story 64, FR-46; S107, S108, S120–S123; architecture §10.5b): ocupa el área principal
//! (como «Panel»), con tabs internos: «Uso de IA» (story 64) y «Trabajo» (story 65).
//!
//! - Datos: `HelperPool::usage` (helper de la distro; story 63) en un hilo de fondo con progreso y cancelación. Una segunda
//!   petición con la ventana anterior da el delta (S121); «Todo» no tiene delta.
//! - Cerrada no existe NADA programado: [`UsageView::close`] cancela la petición en vuelo y suelta el temporizador. Abierta
//!   y visible refresca cada [`agm_core::usage::POLL_SECS`] s (S108), solo con la ventana activa.
//! - Tab «Trabajo»: [`agm_core::work::fetch`] en un hilo de fondo (sesiones + rama y commits del día + stories por proyecto
//!   abierto). SIN sondeo: la rama, los commits y las sesiones cambian despacio y consultarlos cuesta un `git` por proyecto;
//!   se cargan al abrir el tab, al volver a él con los datos viejos (> `POLL_SECS`), al recuperar el foco de la ventana con
//!   datos viejos y con el botón «Actualizar». Cerrar la vista cancela la petición (0 wakeups, 0 lecturas).
//! - El cálculo (día local, mapa de calor, filtro por agente, delta, formato) es puro y vive en `agm_core::usage`.
pub(crate) mod charts;
mod hover;
mod work;

use crate::motion::mix;
use hover::Hover;

use crate::action_icon::{button, Icon};
use crate::theme::{self as th, ActiveTheme};
use agm_core::clock;
use agm_core::state::UsagePrefs;
use agm_core::tree::{HelperPool, UsageFail};
use agm_core::usage::{self as um, Deltas, Range, Span, Summary, Tab};
use agm_core::work::{self as wk, Work, WorkProject};
use agm_proto::{UsageData, UsageProgress};
use futures::StreamExt;
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Lo que la vista le pide a quien la aloja.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UsageEvent {
    /// «esc» o clic en el chip: volver a donde estaba el usuario.
    Close,
    /// Cambió el tab o el rango (persistir `State.usage`).
    Prefs,
}

/// Por qué no hay datos.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Problem {
    /// El helper instalado no declara `usage`: hay que reinstalarlo.
    OldHelper(String),
    Failed(String),
}

/// Mensajes del hilo de carga a la UI.
enum Fetch {
    Progress(UsageProgress),
    Cur(Box<UsageData>),
    Prev(Box<UsageData>),
    /// La petición anterior no llegó (sin delta, el resto sigue válido).
    PrevFailed,
    Err(UsageFail),
}

/// Datos cargados y su resumen (se recalcula al filtrar por agente, sin pedir nada).
struct Loaded {
    cur: Arc<UsageData>,
    prev: Option<Arc<UsageData>>,
    range: Range,
    now_ms: u64,
    off_min: i64,
    summary: Summary,
    deltas: Deltas,
}

impl Loaded {
    fn compute(&mut self, agent: Option<&str>) {
        let today = um::local_day(self.now_ms as i64, self.off_min);
        self.summary = um::summarize(
            &self.cur,
            agent,
            Span::current(self.range, today),
            self.off_min,
        );
        self.deltas = match (&self.prev, Span::previous(self.range, today)) {
            (Some(p), Some(span)) => {
                let prev = um::summarize(p, agent, span, self.off_min);
                um::deltas_for(&self.summary.totals, &prev)
            }
            _ => Deltas::default(),
        };
    }
}

/// Mensajes del hilo de carga del tab «Trabajo».
enum WorkFetch {
    Progress(UsageProgress),
    Done(Box<Work>),
    Err(UsageFail),
}

/// Estado del tab «Trabajo» (independiente del de «Uso de IA»: cada tab carga lo suyo).
struct WorkState {
    data: Option<Arc<Work>>,
    load: Load,
    stale_err: Option<String>,
    gen: u64,
    cancel: Arc<AtomicBool>,
    last_ok: Option<Instant>,
}

impl WorkState {
    fn new() -> Self {
        WorkState {
            data: None,
            load: Load::Idle,
            stale_err: None,
            gen: 0,
            cancel: Arc::new(AtomicBool::new(false)),
            last_ok: None,
        }
    }
    fn stale(&self) -> bool {
        self.last_ok
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(um::POLL_SECS))
    }
}

enum Load {
    Idle,
    /// Hay una petición en vuelo; con progreso si el helper está indexando archivos nuevos.
    Busy(Option<UsageProgress>),
    Failed(Problem),
}

pub struct UsageView {
    pool: Arc<HelperPool>,
    distro: String,
    log: Arc<dyn Fn(String) + Send + Sync>,
    tab: Tab,
    range: Range,
    /// Agente elegido en la tabla (filtra KPIs, gráficos y modelos; segundo clic o Esc lo limpia).
    agent: Option<String>,
    loaded: Option<Loaded>,
    load: Load,
    /// Último error al refrescar con datos ya cargados (se muestran los datos y un aviso).
    stale_err: Option<String>,
    /// Generación de la petición vigente: las respuestas de otras se ignoran.
    gen: u64,
    cancel: Arc<AtomicBool>,
    open: bool,
    /// Ventana activa (S108): sin ella no se refresca.
    visible: bool,
    last_ok: Option<Instant>,
    poll: Option<Task<()>>,
    scroll: ScrollHandle,
    /// Story 70 (S141/S153): barra superpuesta sobre `scroll`; se crea en el primer `render` (necesita el tema).
    scrollbar: Option<crate::scrollbar::ScrollbarState>,
    /// Proyectos abiertos en AGCIA al abrir la vista (cambiar de pestaña la cierra).
    projects: Vec<WorkProject>,
    work: WorkState,
    hover: Hover,
}

impl EventEmitter<UsageEvent> for UsageView {}

impl UsageView {
    pub fn new(
        pool: Arc<HelperPool>,
        distro: String,
        log: Arc<dyn Fn(String) + Send + Sync>,
        prefs: Option<&UsagePrefs>,
    ) -> Self {
        let (tab, range) = prefs.map_or((Tab::default(), Range::default()), |p| {
            (
                Tab::parse(&p.tab).unwrap_or_default(),
                Range::parse(&p.range).unwrap_or_default(),
            )
        });
        UsageView {
            pool,
            distro,
            log,
            tab,
            range,
            agent: None,
            loaded: None,
            load: Load::Idle,
            stale_err: None,
            gen: 0,
            cancel: Arc::new(AtomicBool::new(false)),
            open: false,
            visible: true,
            last_ok: None,
            poll: None,
            scroll: ScrollHandle::new(),
            scrollbar: None,
            projects: vec![],
            work: WorkState::new(),
            hover: Hover::new(),
        }
    }

    pub fn prefs(&self) -> UsagePrefs {
        UsagePrefs {
            tab: self.tab.id().into(),
            range: self.range.id().into(),
        }
    }

    /// Abre la vista con los proyectos abiertos en AGCIA: pide los datos del tab visible y arranca el refresco de 30 s (solo
    /// «Uso de IA»; «Trabajo» no tiene sondeo).
    pub fn open(&mut self, visible: bool, projects: Vec<WorkProject>, cx: &mut Context<Self>) {
        self.open = true;
        self.visible = visible;
        self.agent = None;
        self.projects = projects;
        self.fetch_tab(cx);
        self.start_poll(cx);
        cx.notify();
    }

    /// Cierra: cancela la petición, suelta el temporizador y no deja nada programado (0 wakeups, S108).
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self.hover = Hover::new();
        self.cancel.store(true, Ordering::SeqCst);
        self.gen += 1;
        self.poll = None;
        self.load = Load::Idle;
        self.work.cancel.store(true, Ordering::SeqCst);
        self.work.gen += 1;
        self.work.load = Load::Idle;
        cx.notify();
    }

    /// Carga el tab visible.
    fn fetch_tab(&mut self, cx: &mut Context<Self>) {
        match self.tab {
            Tab::Usage => self.fetch(cx),
            Tab::Work => self.fetch_work(cx),
        }
    }

    /// La ventana gana o pierde el foco: sin ella no hay refresco; al volver se recarga si los datos ya son viejos.
    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.visible = visible;
        if !(visible && self.open) {
            return;
        }
        match self.tab {
            Tab::Usage if self.stale() && !matches!(self.load, Load::Busy(_)) => self.fetch(cx),
            Tab::Work if self.work.stale() && !matches!(self.work.load, Load::Busy(_)) => {
                self.fetch_work(cx)
            }
            _ => {}
        }
    }

    fn stale(&self) -> bool {
        self.last_ok
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(um::POLL_SECS))
    }

    fn start_poll(&mut self, cx: &mut Context<Self>) {
        self.poll = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_secs(um::POLL_SECS))
                .await;
            let alive = this.update(cx, |v, cx| {
                if v.open && v.visible && v.tab == Tab::Usage && !matches!(v.load, Load::Busy(_)) {
                    v.fetch(cx);
                }
            });
            if alive.is_err() {
                break;
            }
        }));
    }

    pub fn set_range(&mut self, r: Range, cx: &mut Context<Self>) {
        if self.range != r {
            self.range = r;
            cx.emit(UsageEvent::Prefs);
            self.fetch(cx);
        }
        cx.notify();
    }

    pub fn set_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.tab = tab;
            cx.emit(UsageEvent::Prefs);
            // el tab al que se llega carga lo suyo si aún no lo tiene (o está viejo) y no hay ya una carga en vuelo
            match tab {
                Tab::Usage if self.open && self.stale() && !matches!(self.load, Load::Busy(_)) => {
                    self.fetch(cx)
                }
                Tab::Work
                    if self.open
                        && self.work.stale()
                        && !matches!(self.work.load, Load::Busy(_)) =>
                {
                    self.fetch_work(cx)
                }
                _ => {}
            }
            cx.notify();
        }
    }

    /// Flechas izquierda/derecha entre tabs.
    pub fn step_tab(&mut self, delta: i32, cx: &mut Context<Self>) {
        let i = Tab::ALL.iter().position(|t| *t == self.tab).unwrap_or(0) as i32;
        let n = Tab::ALL.len() as i32;
        self.set_tab(Tab::ALL[(i + delta).rem_euclid(n) as usize], cx);
    }

    /// Clic en un agente: lo elige; un segundo clic sobre el mismo lo limpia.
    pub fn toggle_agent(&mut self, id: &str, cx: &mut Context<Self>) {
        self.agent = um::toggle_filter(self.agent.as_deref(), id);
        self.recompute();
        cx.notify();
    }

    /// Esc: con un filtro de agente lo limpia y devuelve `true`; si no hay filtro, `false` (quien llama cierra la vista).
    pub fn escape(&mut self, cx: &mut Context<Self>) -> bool {
        if self.agent.take().is_some() {
            self.recompute();
            cx.notify();
            true
        } else {
            false
        }
    }

    fn recompute(&mut self) {
        let agent = self.agent.clone();
        if let Some(l) = &mut self.loaded {
            l.compute(agent.as_deref());
        }
    }

    /// Pide los datos del rango actual (y el anterior para el delta) en un hilo de fondo; cancela la petición previa.
    fn fetch(&mut self, cx: &mut Context<Self>) {
        self.cancel.store(true, Ordering::SeqCst);
        self.cancel = Arc::new(AtomicBool::new(false));
        self.gen += 1;
        let gen = self.gen;
        self.load = Load::Busy(None);
        let (now_ms, range) = (clock::now_ms(), self.range);
        let off_min = clock::local_offset_min(now_ms);
        let (req, prev_req) = um::requests(range, now_ms, off_min);
        let (pool, distro, cancel, log) = (
            self.pool.clone(),
            self.distro.clone(),
            self.cancel.clone(),
            self.log.clone(),
        );
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<Fetch>();
        std::thread::spawn(move || {
            let t0 = Instant::now();
            let txp = tx.clone();
            match pool.usage(&distro, &req, &cancel, |p| {
                let _ = txp.unbounded_send(Fetch::Progress(p.clone()));
            }) {
                Ok(cur) => {
                    log(format!("uso: {} · {} turnos, {} tareas; {} archivos, leídos {} B en {} ms (total {} ms)", req.range, cur.turns, cur.tasks, cur.files, cur.bytes_read, cur.index_ms, t0.elapsed().as_millis()));
                    let _ = tx.unbounded_send(Fetch::Cur(Box::new(cur)));
                    if let Some(pr) = prev_req {
                        let _ =
                            tx.unbounded_send(match pool.usage(&distro, &pr, &cancel, |_| {}) {
                                Ok(p) => Fetch::Prev(Box::new(p)),
                                Err(_) => Fetch::PrevFailed,
                            });
                    }
                }
                Err(e) => {
                    let _ = tx.unbounded_send(Fetch::Err(e));
                }
            }
        });
        cx.spawn(async move |this, cx| {
            while let Some(m) = rx.next().await {
                if this
                    .update(cx, |v, cx| v.on_fetch(gen, range, now_ms, off_min, m, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    /// Pide el tab «Trabajo» en un hilo de fondo; cancela la petición previa. Solo lectura.
    fn fetch_work(&mut self, cx: &mut Context<Self>) {
        self.work.cancel.store(true, Ordering::SeqCst);
        self.work.cancel = Arc::new(AtomicBool::new(false));
        self.work.gen += 1;
        let gen = self.work.gen;
        self.work.load = Load::Busy(None);
        let now_ms = clock::now_ms();
        let (pool, distro, cancel, log, projects) = (
            self.pool.clone(),
            self.distro.clone(),
            self.work.cancel.clone(),
            self.log.clone(),
            self.projects.clone(),
        );
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<WorkFetch>();
        std::thread::spawn(move || {
            let t0 = Instant::now();
            let txp = tx.clone();
            match wk::fetch(&pool, &distro, &projects, now_ms, &cancel, |p| {
                let _ = txp.unbounded_send(WorkFetch::Progress(p.clone()));
            }) {
                Ok(w) => {
                    log(format!(
                        "trabajo: {} proyectos en {} ms",
                        w.rows.len(),
                        t0.elapsed().as_millis()
                    ));
                    let _ = tx.unbounded_send(WorkFetch::Done(Box::new(w)));
                }
                Err(e) => {
                    let _ = tx.unbounded_send(WorkFetch::Err(e));
                }
            }
        });
        cx.spawn(async move |this, cx| {
            while let Some(m) = rx.next().await {
                if this
                    .update(cx, |v, cx| v.on_work_fetch(gen, m, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn on_work_fetch(&mut self, gen: u64, m: WorkFetch, cx: &mut Context<Self>) {
        if gen != self.work.gen || !self.open {
            return;
        }
        match m {
            WorkFetch::Progress(p) => self.work.load = Load::Busy(Some(p)),
            WorkFetch::Done(w) => {
                self.work.data = Some(Arc::new(*w));
                self.work.stale_err = None;
                self.work.last_ok = Some(Instant::now());
                self.work.load = Load::Idle;
            }
            WorkFetch::Err(UsageFail::Cancelled) => {}
            WorkFetch::Err(e) => {
                let p = match e {
                    UsageFail::Old(m) => Problem::OldHelper(m),
                    UsageFail::Failed(m) => Problem::Failed(m),
                    UsageFail::Cancelled => unreachable!(),
                };
                (self.log)(format!("trabajo: {p:?}"));
                if self.work.data.is_some() {
                    self.work.stale_err = Some(match p {
                        Problem::OldHelper(m) | Problem::Failed(m) => m,
                    });
                    self.work.load = Load::Idle;
                } else {
                    self.work.load = Load::Failed(p);
                }
            }
        }
        cx.notify();
    }

    fn on_fetch(
        &mut self,
        gen: u64,
        range: Range,
        now_ms: u64,
        off_min: i64,
        m: Fetch,
        cx: &mut Context<Self>,
    ) {
        if gen != self.gen || !self.open {
            return; // respuesta de una petición ya sustituida o de una vista cerrada
        }
        match m {
            Fetch::Progress(p) => self.load = Load::Busy(Some(p)),
            Fetch::Cur(d) => {
                let mut l = Loaded {
                    cur: Arc::new(*d),
                    prev: None,
                    range,
                    now_ms,
                    off_min,
                    summary: Summary::default(),
                    deltas: Deltas::default(),
                };
                l.compute(self.agent.as_deref());
                self.loaded = Some(l);
                self.stale_err = None;
                self.last_ok = Some(Instant::now());
                // con «Todo» no hay segunda petición: se acabó; con delta se espera a `Prev`
                self.load = if range.days().is_none() {
                    Load::Idle
                } else {
                    Load::Busy(None)
                };
            }
            Fetch::Prev(d) => {
                let agent = self.agent.clone();
                if let Some(l) = self.loaded.as_mut().filter(|l| l.range == range) {
                    l.prev = Some(Arc::new(*d));
                    l.compute(agent.as_deref());
                }
                self.load = Load::Idle;
            }
            Fetch::PrevFailed => self.load = Load::Idle,
            Fetch::Err(UsageFail::Cancelled) => {} // cierre o cambio de rango: no es un error
            Fetch::Err(e) => {
                let p = match e {
                    UsageFail::Old(m) => Problem::OldHelper(m),
                    UsageFail::Failed(m) => Problem::Failed(m),
                    UsageFail::Cancelled => unreachable!(),
                };
                (self.log)(format!("uso: {p:?}"));
                if self.loaded.is_some() {
                    self.stale_err = Some(match p {
                        Problem::OldHelper(m) | Problem::Failed(m) => m,
                    });
                    self.load = Load::Idle;
                } else {
                    self.load = Load::Failed(p);
                }
            }
        }
        cx.notify();
    }

    // ---- pintado -------------------------------------------------------------------------------------------------

    fn header(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let c = th::color;
        let tabs = Tab::ALL.iter().map(|tb| {
            let on = *tb == self.tab;
            let tb = *tb;
            let (el, level) = self.hover.item(cx, ("uso-tab", tb as usize), div());
            let bg = if on { t.bg.raised } else { t.bg.base };
            let fg = if on { t.fg.primary } else { t.fg.secondary };
            el.flex_none()
                .flex()
                .items_center()
                .h(px(t.heights.tab))
                .px(px(t.space.s3))
                .rounded_t(px(t.radii.sm))
                .cursor_pointer()
                .text_color(mix(c(fg), c(t.accent.text), level))
                .bg(mix(c(bg), c(t.bg.raised), level))
                .font_weight(th::weight(if on {
                    t.text.md.weight
                } else {
                    t.text.base.weight
                }))
                .border_b(px(t.borders.marker))
                .border_color(c(t.accent.base).opacity(if on { 1.0 } else { level * 0.55 }))
                .on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| this.set_tab(tb, cx)))
                .child(tb.label())
        });
        let ranges = div()
            .flex()
            .flex_row()
            .p(px(t.borders.hairline))
            .gap(px(t.borders.hairline))
            .bg(c(t.bg.surface))
            .border(px(t.borders.hairline))
            .border_color(c(t.border.subtle))
            .rounded(px(t.radii.md))
            .children(Range::ALL.iter().map(|r| {
                let on = *r == self.range;
                let r = *r;
                let (button, level) =
                    self.hover
                        .item(cx, ("uso-rango", r as usize), th::text(div(), t.text.sm));
                let bg = if on { t.bg.overlay } else { t.bg.surface };
                let fg = if on { t.fg.primary } else { t.fg.secondary };
                button
                    .flex()
                    .items_center()
                    .h(px(t.heights.hit_min))
                    .px(px(t.space.s3))
                    .rounded(px(t.radii.sm))
                    .cursor_pointer()
                    .text_color(mix(c(fg), c(t.accent.text), level))
                    .bg(mix(c(bg), c(t.bg.raised), level))
                    .on_click(
                        cx.listener(move |this, _e: &ClickEvent, _w, cx| this.set_range(r, cx)),
                    )
                    .child(r.label())
            }));
        let esc = button("uso-esc", Icon::Close, "Cerrar Uso de IA (Esc)", t)
            .on_click(cx.listener(|_this, _e: &ClickEvent, _w, cx| cx.emit(UsageEvent::Close)));
        let busy = matches!(self.work.load, Load::Busy(_));
        let refresh = crate::action_icon::button_if(
            "trabajo-actualizar",
            Icon::Refresh,
            if busy {
                "Actualizando…"
            } else {
                "Actualizar"
            },
            t,
            !busy,
        )
        .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
            if !matches!(this.work.load, Load::Busy(_)) {
                this.fetch_work(cx);
            }
        }));
        div()
            .flex()
            .flex_row()
            .items_end()
            .justify_between()
            .gap(px(t.space.s3))
            .flex_none()
            .px(px(t.space.s4))
            .border_b(px(t.borders.hairline))
            .border_color(c(t.border.subtle))
            .child(div().flex().flex_row().gap(px(t.space.s1)).children(tabs))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(t.space.s3))
                    .h(px(t.heights.tab_bar))
                    .when(self.tab == Tab::Usage, |d| d.child(ranges))
                    .when(self.tab == Tab::Work, |d| d.child(refresh))
                    .child(esc),
            )
            .into_any_element()
    }

    /// Título, periodo y estado de la carga (progreso de la primera indexación, aviso de error o filtro activo).
    fn subhead(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let c = th::color;
        let period = self
            .loaded
            .as_ref()
            .map(|l| um::range_label(l.summary.first_day, l.summary.today))
            .unwrap_or_default();
        let note: Option<(String, u32)> = match (&self.load, &self.stale_err, &self.agent) {
            (_, Some(e), _) => Some((format!("No se pudo actualizar: {e}"), t.status.warn.fg)),
            (Load::Busy(None), _, _) if self.loaded.is_some() => {
                Some(("Actualizando…".into(), t.fg.muted))
            }
            (_, _, Some(a)) => Some((
                format!("Solo {} · Esc para ver todos", um::agent_name(a)),
                t.accent.text,
            )),
            _ => None,
        };
        div()
            .flex()
            .flex_row()
            .items_end()
            .justify_between()
            .gap(px(t.space.s3))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        th::text(div(), t.text.lg)
                            .text_color(c(t.fg.primary))
                            .child(self.tab.label()),
                    )
                    .child(
                        th::text(div(), t.text.sm)
                            .text_color(c(t.fg.muted))
                            .child(period),
                    ),
            )
            .children(note.map(|(txt, col)| {
                th::text(div(), t.text.sm)
                    .min_w(Pixels::ZERO)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_color(c(col))
                    .child(txt)
            }))
            .into_any_element()
    }

    /// Barra de progreso de la primera indexación (con helper recién instalado o muchos transcripts nuevos).
    fn progress(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = cx.theme();
        let c = th::color;
        let (load, has_data) = if self.tab == Tab::Work {
            (&self.work.load, self.work.data.is_some())
        } else {
            (&self.load, self.loaded.is_some())
        };
        let Load::Busy(p) = load else { return None };
        if has_data {
            return None;
        }
        let (txt, frac) = match p {
            Some(p) if p.files_total > 0 => {
                let f = if p.bytes_total > 0 {
                    p.bytes_done as f32 / p.bytes_total as f32
                } else {
                    p.files_done as f32 / p.files_total as f32
                };
                (
                    format!(
                        "Indexando transcripts · {} de {} archivos · {} de {}",
                        um::fmt_int(u64::from(p.files_done)),
                        um::fmt_int(u64::from(p.files_total)),
                        um::fmt_bytes(p.bytes_done),
                        um::fmt_bytes(p.bytes_total)
                    ),
                    f.clamp(0., 1.),
                )
            }
            _ => ("Calculando el uso…".to_string(), 0.),
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(t.space.s2))
                .child(
                    th::text(div(), t.text.sm)
                        .text_color(c(t.fg.secondary))
                        .child(txt),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(t.usage.bar_h))
                        .rounded(px(t.radii.sm))
                        .bg(c(t.bg.raised))
                        .overflow_hidden()
                        .child(div().w(relative(frac)).h_full().bg(c(t.accent.base))),
                )
                .into_any_element(),
        )
    }

    fn message(
        &self,
        title: &str,
        sentence: &str,
        mono: Option<&str>,
        retry: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.theme();
        let c = th::color;
        div()
            .flex()
            .flex_col()
            .items_center()
            .text_center()
            .gap(px(t.space.s3))
            .py(px(t.space.s6))
            .child(
                th::text(div(), t.text.lg)
                    .text_color(c(t.fg.primary))
                    .child(title.to_string()),
            )
            .child(
                th::text(div(), t.text.sm)
                    .max_w(px(t.empty.column))
                    .text_color(c(t.fg.secondary))
                    .child(sentence.to_string()),
            )
            .children(mono.map(|m| {
                th::text(div(), t.text.sm)
                    .font_family(crate::fonts::terminal_family())
                    .text_color(c(t.fg.muted))
                    .child(m.to_string())
            }))
            .when(retry, |d| {
                d.child(
                    th::control_button("uso-reintentar", t)
                        .px(px(t.space.s3))
                        .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| this.fetch(cx)))
                        .child(th::text(div(), t.text.sm).child("Reintentar")),
                )
            })
            .into_any_element()
    }

    /// Tabla de agentes (clicable): el elegido filtra todo el tab; segundo clic o Esc lo limpia.
    fn agents(&self, s: &Summary, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let c = th::color;
        let max = s.agents.iter().map(|a| a.input).max().unwrap_or(0);
        let rows = s.agents.iter().enumerate().map(|(i, a)| {
            let on = self.agent.as_deref() == Some(a.id.as_str());
            let id = a.id.clone();
            let (row, level) = self.hover.item(cx, ("uso-agente", i), div());
            let color = charts::agent_color(t, &a.id);
            let dim = a.detected_only;
            let dash = || "—".to_string();
            let row = row
                .flex()
                .flex_row()
                .items_center()
                .gap(px(t.space.s3))
                .h(px(t.heights.session_row))
                .pl(px(if on {
                    t.space.s2 - t.borders.marker
                } else {
                    t.space.s2
                }))
                .pr(px(t.space.s2))
                .rounded(px(t.radii.sm))
                .cursor_pointer();
            let row = if on {
                row.bg(mix(c(t.selection), c(t.bg.raised), level * 0.4))
                    .border_l(px(t.borders.marker))
                    .border_color(c(t.accent.base))
            } else {
                row.bg(mix(c(t.bg.base), c(t.bg.raised), level))
            };
            row.on_click(
                cx.listener(move |this, _e: &ClickEvent, _w, cx| this.toggle_agent(&id, cx)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(Pixels::ZERO)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(t.space.s2))
                    .child(charts::dot(t, color))
                    .child(
                        th::text(div(), t.text.base)
                            .min_w(Pixels::ZERO)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_color(c(if dim { t.fg.muted } else { t.fg.primary }))
                            .child(a.name.clone()),
                    ),
            )
            .child(charts::row_bar(t, a.input, max, color))
            .child(charts::num_cell(
                t,
                if dim { dash() } else { um::fmt_tokens(a.input) },
                dim,
            ))
            .child(charts::num_cell(
                t,
                if dim {
                    dash()
                } else {
                    um::fmt_tokens(a.output)
                },
                dim,
            ))
            .child(charts::num_cell(
                t,
                a.active_ms.map_or_else(dash, um::fmt_dur),
                dim,
            ))
        });
        charts::section(t)
            .child(charts::section_title(
                t,
                "AGENTES",
                Some("clic en uno para ver solo su uso".into()),
            ))
            .child(charts::num_head(t, &["entrada", "salida", "tiempo"]))
            .children(rows)
            .when(s.agents.is_empty(), |d| {
                d.child(
                    th::text(div(), t.text.sm)
                        .text_color(c(t.fg.muted))
                        .child("Sin agentes con actividad en este periodo"),
                )
            })
            .into_any_element()
    }

    fn usage_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let Some(l) = &self.loaded else {
            return match &self.load {
                Load::Failed(Problem::OldHelper(m)) => {
                    self.message("Helper antiguo", m, None, true, cx)
                }
                Load::Failed(Problem::Failed(m)) => {
                    self.message("No se pudo leer el uso de IA", m, None, true, cx)
                }
                _ => div().into_any_element(), // la barra de progreso va arriba
            };
        };
        let s = &l.summary;
        let empty = s.is_empty().then(|| {
            th::text(div(), t.text.sm)
                .text_color(th::color(t.fg.muted))
                .child("Sin actividad de IA en este periodo.")
        });
        div()
            .flex()
            .flex_col()
            .gap(px(t.space.s5))
            .child(charts::kpi_cards(t, s, &l.deltas, &self.hover, cx))
            .children(empty)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(t.space.s5))
                    .child(charts::tokens_by_day(t, s, &self.hover, cx))
                    .child(charts::heatmap(t, s, &self.hover, cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(t.space.s5))
                    .child(charts::models(t, s, &self.hover, cx))
                    .child(self.agents(s, cx)),
            )
            .into_any_element()
    }

    fn work_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let Some(w) = &self.work.data else {
            return match &self.work.load {
                Load::Failed(Problem::OldHelper(m)) => {
                    self.message("Helper antiguo", m, None, true, cx)
                }
                Load::Failed(Problem::Failed(m)) => {
                    self.message("No se pudo leer el trabajo por proyecto", m, None, true, cx)
                }
                _ => div().into_any_element(), // la barra de progreso va arriba
            };
        };
        work::list(t, w, &self.hover, cx)
    }

    /// Título del tab «Trabajo»: día, hora de la última carga y estado (actualizando o error al refrescar).
    fn work_subhead(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let c = th::color;
        let sub = self
            .work
            .data
            .as_ref()
            .map(|w| {
                format!(
                    "Hoy, {} · actualizado {}",
                    um::fmt_day(um::local_day(w.generated_ms as i64, w.off_min)),
                    wk::fmt_time(w.generated_ms, w.off_min)
                        .rsplit(' ')
                        .next()
                        .unwrap_or_default()
                )
            })
            .unwrap_or_default();
        let note: Option<(String, u32)> = match (&self.work.load, &self.work.stale_err) {
            (_, Some(e)) => Some((format!("No se pudo actualizar: {e}"), t.status.warn.fg)),
            (Load::Busy(None), _) if self.work.data.is_some() => {
                Some(("Actualizando…".into(), t.fg.muted))
            }
            _ => None,
        };
        div()
            .flex()
            .flex_row()
            .items_end()
            .justify_between()
            .gap(px(t.space.s3))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        th::text(div(), t.text.lg)
                            .text_color(c(t.fg.primary))
                            .child(self.tab.label()),
                    )
                    .child(
                        th::text(div(), t.text.sm)
                            .text_color(c(t.fg.muted))
                            .child(sub),
                    ),
            )
            .children(note.map(|(txt, col)| {
                th::text(div(), t.text.sm)
                    .min_w(Pixels::ZERO)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_color(c(col))
                    .child(txt)
            }))
            .into_any_element()
    }
}

impl Render for UsageView {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        self.hover.update(t, w);
        let c = th::color;
        let progress = self.progress(cx);
        let bar = self
            .scrollbar
            .get_or_insert_with(|| crate::scrollbar::ScrollbarState::new(cx))
            .clone();
        let body = match self.tab {
            Tab::Usage => self.usage_tab(cx),
            Tab::Work => self.work_tab(cx),
        };
        let scroll = div()
            .id("uso-scroll")
            .flex_1()
            .min_h(Pixels::ZERO)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(
                div()
                    .w_full()
                    .max_w(px(t.usage.max_w))
                    .mx_auto()
                    .flex()
                    .flex_col()
                    .gap(px(t.space.s4))
                    .p(px(t.space.s4))
                    .when(self.tab == Tab::Usage, |d| d.child(self.subhead(cx)))
                    .when(self.tab == Tab::Work, |d| d.child(self.work_subhead(cx)))
                    .children(progress)
                    .child(body),
            );
        div()
            .id("uso-vista")
            .size_full()
            .flex()
            .flex_col()
            .bg(c(t.bg.base))
            .text_color(c(t.fg.primary))
            .font_family(crate::fonts::ui_family())
            .child(self.header(cx))
            .child(
                // Story 70 (S141): barra superpuesta como último hijo de la zona desplazable (sin reservar ancho).
                div()
                    .relative()
                    .flex_1()
                    .min_h(Pixels::ZERO)
                    .flex()
                    .flex_col()
                    .child(scroll)
                    .child(crate::scrollbar::scrollbar(
                        &bar,
                        self.scroll.clone(),
                        Axis::Vertical,
                    )),
            )
    }
}
