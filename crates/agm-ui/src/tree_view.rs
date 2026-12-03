//! Panel de árbol de archivos de una pestaña (story 13, FR-5). El listado, el `.gitignore` y la vigilancia viven en
//! `agm_core::tree`; aquí solo se pinta (lista uniforme: solo se materializan las filas visibles) y se emite
//! [`TreeEvent::OpenFile`] para el visor (story 14).
//!
//! Ratón: clic en carpeta = expandir/colapsar; clic en fichero = seleccionar y emitir `OpenFile`.
//! Teclado (con el árbol enfocado): ↑/↓ mover, →/← expandir/colapsar, Enter abrir/alternar, Esc devuelve el foco al
//! terminal (un clic en el terminal también lo recupera).
//!
//! Story 47 (FR-35): operaciones de archivo (`ops`), menú contextual (`menu`) y entrada de nombre (`name_input`), cada
//! una en su módulo (R14). Los atajos solo actúan con el foco EN el árbol; el modelo nunca se muta a mano: tras cada
//! operación se espera el listado del vigilante y se selecciona la fila nueva (`pending_select`).
pub(crate) mod filter;
mod menu;
pub(crate) mod name_input;
mod ops;
use crate::icons;
use crate::input_gate::InputGate;
use crate::theme::{self as th, ActiveTheme};
use agm_core::agf::{AgfMonitor, AgfState};
use agm_core::claude::GitState;
use agm_core::filewatch::{self, FileWatchHub};
use agm_core::gitmarks::{Counts, Deco, GitMarks};
use agm_core::monitor::{Event, GitMonitor};
use agm_core::tree::{
    spawn_tree_ignored, HelperPool, Root, Row, TreeHandle, TreeModel, TreeMsg,
    IGNORED_NEEDS_HELPER_UPDATE,
};
use agm_core::treeops::{self, OpMsg, OpsRunner};
use agm_core::treesel::{self, Mods, SelKey, Selection};
use futures::StreamExt;
use gpui::*;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Evento hacia quien aloja el árbol.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeEvent {
    /// Ruta completa (en el sistema de la raíz: Linux o `C:\…`) del fichero que el usuario quiere abrir.
    OpenFile(String),
    /// QA 59 (S-QA59): clic simple en un archivo = vista previa estilo VS Code: se abre (modo edición, FR-38) pero el foco SE QUEDA
    /// en el árbol (así Ctrl+V sigue pegando en el árbol). Doble clic/Intro/Ctrl+P emiten `OpenFile` (foco al editor).
    PreviewFile(String),
    /// El usuario pulsó Esc en el árbol: quien lo aloja devuelve el foco al terminal.
    ReturnFocus,
    /// Cambió el estado de git o de `PROJECT-STATE.md` (story 32): quien aloja el árbol repinta la barra de estado.
    Info,
    /// Story 47: un archivo o carpeta cambió de ruta (renombrar/mover; rutas completas con el formato del visor): el visor y
    /// el editor abiertos pasan a la ruta nueva sin perder texto.
    Moved { from: String, to: String },
    /// Story 47: un archivo o carpeta dejó de existir (eliminar, o cortar a otro proyecto): el visor lo cierra si está
    /// limpio y, con cambios sin guardar, los conserva marcados «sin archivo».
    Deleted(String),
    /// Story 47: se abrió o cerró un diálogo del árbol (quien aloja restaura el foco al árbol).
    DialogChanged,
    /// Story 68 (FR-50): el sistema de ficheros tocó estos archivos abiertos en visores de la pestaña (o una carpeta que
    /// los contiene). Rutas tal como las registró el visor; quien aloja el árbol se lo reenvía al visor.
    FileChanged(Vec<String>),
    /// Story 114 (FR-89 b): el usuario conmutó «Mostrar/Ocultar ignorados» con el ojo de la cabecera (`true` = ocultar). Quien
    /// aloja lo guarda en `config.toml` (el valor ya rige: es global a todas las pestañas).
    HideIgnoredChanged(bool),
    /// Story 124: «Patrones ocultos de este proyecto…» del menú del vacío: quien aloja abre Ajustes con el proyecto de esta raíz.
    EditProjectPatterns(Root),
}

/// Filtro por nombre en curso (story 114): el texto (siempre con el cursor al final) y la composición IME.
struct Query {
    ed: name_input::LineEdit,
    preedit: String,
}

/// Fila arrastrada dentro del árbol (S75: mover; Ctrl al soltar = copiar). Story 78 (S179): el valor se crea en cada
/// render y NO lleva el lote; este se fija al empezar el arrastre en `TreeView::drag` y los receptores lo leen con
/// [`DragRow::items`]. `tree` es un handle (sin ciclos fuertes: `DragRow` es efímero).
pub(crate) struct DragRow {
    pub root: Root,
    pub rel: String,
    pub name: String,
    pub tree: Entity<TreeView>,
}

/// Lote arrastrado: raíces mínimas (orden visual) de la selección, o la fila sola si no estaba seleccionada.
pub(crate) struct DragSet {
    pub rels: Vec<String>,
}

impl DragRow {
    /// Rutas relativas del lote arrastrado (válido porque un solo arrastre está activo, R47). Sin lote fijado: la propia fila.
    pub(crate) fn rels(&self, cx: &App) -> Vec<String> {
        match &self.tree.read(cx).drag {
            Some(s) if !s.rels.is_empty() => s.rels.clone(),
            _ => vec![self.rel.clone()],
        }
    }

    /// Un `ClipItem` por elemento arrastrado (rutas completas del sistema de la raíz).
    pub(crate) fn items(&self, cx: &App) -> Vec<agm_core::treeops::ClipItem> {
        self.rels(cx)
            .iter()
            .map(|r| agm_core::treeops::ClipItem {
                root: self.root.clone(),
                full: self.root.join(r),
            })
            .collect()
    }
}

/// Texto de la fantasma del arrastre: el nombre, o «N elementos» con más de uno.
pub(crate) fn ghost_label(n: usize, name: &str) -> String {
    if n > 1 {
        format!("{n} elementos")
    } else {
        name.to_string()
    }
}

/// ¿Admite soltar el lote `rels` en la carpeta `dst` (relativa)? Mismas reglas que `treeops::plan_drop_many` sin construir el
/// trabajo (se consulta en cada fotograma con el puntero encima): no sobre uno de los elementos ni sobre un descendiente de
/// ellos; al mover, que algún elemento no esté ya en `dst`.
pub(crate) fn drop_admits(rels: &[String], dst: &str, copy: bool) -> bool {
    if rels.is_empty()
        || rels
            .iter()
            .any(|r| dst == r || treeops::under(&format!("/{dst}"), &format!("/{r}")).is_some())
    {
        return false;
    }
    copy || rels.iter().any(|r| treeops::split_rel(r).0 != dst)
}

pub struct TreeView {
    root: Root,
    model: TreeModel,
    handle: Option<TreeHandle>,
    /// Story 76 (FR-58): selección múltiple de ESTA pestaña (una entidad `TreeView` por pestaña: el ámbito sale solo).
    sel: Selection,
    scroll: UniformListScrollHandle,
    /// Story 69 (FR-52): barra de desplazamiento sobre `scroll` (aparece solo si la lista desborda).
    scrollbar: crate::scrollbar::ScrollbarState,
    focus: FocusHandle,
    error: Option<String>,
    loaded: bool,
    created: Instant,
    log: Arc<dyn Fn(String)>,
    /// Story 32: git (rama, recuentos, marcas) y `PROJECT-STATE.md` de la raíz. Los monitores viven con el árbol.
    info_rx: std::sync::mpsc::Receiver<Event>,
    _git: GitMonitor,
    _agf: AgfMonitor,
    git: Option<GitState>,
    /// Story 142: sube con cada estado nuevo de la señal de cambios del repositorio (el visor refresca sus marcas de diff).
    git_gen: u64,
    marks: GitMarks,
    counts: Counts,
    agf: Option<AgfState>,
    /// Story 47: puerta de entrada de la ventana (la fija quien aloja el árbol) para los modales del árbol.
    gate: Option<InputGate>,
    pool: Arc<HelperPool>,
    notify: Arc<dyn Fn() + Send + Sync>,
    /// Entrada de nombre en curso (renombrar / nuevo), menú contextual, diálogo de confirmación y trabajos.
    editing: Option<ops::Editing>,
    menu: Option<menu::CtxMenu>,
    /// Story 98: contador de enumeraciones de «Abrir con» (descarta resultados obsoletos).
    ow_gen: u64,
    dialog: Option<ops::TreeDialog>,
    runner: Option<OpsRunner>,
    ops_tx: std::sync::mpsc::Sender<OpMsg>,
    ops_rx: std::sync::mpsc::Receiver<OpMsg>,
    active: Option<ops::Active>,
    /// Trabajos enviados y aún sin resultado (el activo y los de la cola).
    inflight: usize,
    notice: Option<(String, bool)>,
    /// Story 120: instante en que se pidió «Recargar» y aún no ha terminado (impide listados simultáneos).
    reload_since: Option<Instant>,
    /// Fila a seleccionar cuando llegue el listado con ella (tope 3 s) y su generación (el temporizador de un solo uso).
    /// Story 78: ahora son varias (los destinos de `produced`).
    pending_select: Vec<String>,
    pending_gen: u64,
    /// Story 78 (FR-60 AC4): tras borrar, posición (índice, ruta) de la fila del primer borrado: el foco pasa a la que ocupa
    /// ese índice cuando llega el listado (o a la anterior si era la última). `delete_pos` se anota al enviar el borrado.
    pending_focus: Option<(usize, String)>,
    delete_pos: Option<(usize, String)>,
    /// Story 78 (S179): lote del arrastre en curso (se sobrescribe en cada `begin_drag`; solo se lee mientras dura).
    drag: Option<Arc<DragSet>>,
    /// Posición de la entrada de nombre de un elemento nuevo entre las filas (se recalcula en cada pintado).
    new_slot: Option<usize>,
    /// Story 79 (solo `test-hooks`): instante de la última acción de selección del arnés; el siguiente pintado anota el tiempo.
    #[cfg(feature = "test-hooks")]
    bench_t: Option<Instant>,
    /// Número del portapapeles que este árbol está pegando con «cortar» (al terminar bien se vacía si sigue igual).
    last_cut_seq: Option<u64>,
    /// Story 68: rutas abiertas en visores de la pestaña; filtra los eventos de ruta del vigilante (sin watches nuevos).
    files: FileWatchHub,
    /// Story 114: filtro por nombre abierto (escribir con el foco en el árbol) y generación de las preferencias globales
    /// (ocultar ignorados, patrones) que el modelo ya aplicó.
    query: Option<Query>,
    filter_gen: u64,
    /// Story 124: clave del proyecto de esta vista en los patrones por proyecto (`settings::project_fold`).
    project: String,
    /// Caja del árbol, para el cuadro de composición del IME.
    bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
}

impl EventEmitter<TreeEvent> for TreeView {}

impl TreeView {
    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub fn new(
        root: Root,
        pool: Arc<HelperPool>,
        log: Arc<dyn Fn(String)>,
        cx: &mut Context<Self>,
    ) -> Self {
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
        let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let _ = tx.unbounded_send(());
        });
        // Story 48: el portapapeles de archivos es el de Windows (CF_HDROP); y las rutas UNC de otra distro se rechazan.
        #[cfg(windows)]
        crate::winclip::install();
        if let Root::Wsl { distro, .. } = &root {
            treeops::note_distro(distro);
        }
        let (info_tx, info_rx) = std::sync::mpsc::channel::<Event>();
        let git = GitMonitor::spawn(&root, pool.clone(), info_tx.clone(), notify.clone());
        let agf = AgfMonitor::spawn(&root, pool.clone(), info_tx, notify.clone());
        let notify2 = notify.clone();
        let pool2 = pool.clone();
        // Story 68 (S114): segundo receptor de rutas del mismo vigilante: el hub de archivos abiertos (despierta a la UI
        // solo si un evento toca un visor abierto).
        let files = FileWatchHub::for_root(&root);
        let wake = notify.clone();
        files.set_wake(Arc::new(move || wake()));
        let filter_gen = filter::generation();
        let project = agm_core::settings::project_fold(&root);
        let handle = spawn_tree_ignored(
            root.clone(),
            pool,
            notify,
            Some(git.toucher()),
            Some(filewatch::both(agf.on_paths(), files.on_paths())),
            !filter::hide_ignored(),
        );
        let mut model = TreeModel::default();
        model.set_filter(filter::current("", &project));
        let (ops_tx, ops_rx) = std::sync::mpsc::channel();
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
            model,
            handle: Some(handle),
            sel: Selection::default(),
            scroll: UniformListScrollHandle::new(),
            scrollbar: crate::scrollbar::ScrollbarState::new(cx),
            focus: cx.focus_handle(),
            error: None,
            loaded: false,
            created: Instant::now(),
            log,
            info_rx,
            _git: git,
            _agf: agf,
            git: None,
            git_gen: 0,
            marks: GitMarks::default(),
            counts: Counts::default(),
            agf: None,
            gate: None,
            pool: pool2,
            notify: notify2,
            editing: None,
            menu: None,
            ow_gen: 0,
            dialog: None,
            runner: None,
            ops_tx,
            ops_rx,
            active: None,
            inflight: 0,
            notice: None,
            reload_since: None,
            pending_select: Vec::new(),
            pending_focus: None,
            delete_pos: None,
            drag: None,
            pending_gen: 0,
            new_slot: None,
            #[cfg(feature = "test-hooks")]
            bench_t: None,
            last_cut_seq: None,
            files,
            query: None,
            filter_gen,
            project,
            bounds: Default::default(),
        }
    }

    /// Story 68: hub de rutas abiertas de la pestaña (el visor registra su archivo y recibe `FileChanged`).
    pub fn file_hub(&self) -> FileWatchHub {
        self.files.clone()
    }

    /// Story 47: puerta de entrada de la ventana; los modales del árbol (menú, diálogos) la cierran mientras existen.
    pub fn set_gate(&mut self, gate: InputGate) {
        self.gate = Some(gate);
    }

    pub fn root(&self) -> &Root {
        &self.root
    }

    /// Estado de git de la raíz; `None` mientras no hay primera respuesta.
    pub fn git(&self) -> Option<&GitState> {
        self.git.as_ref()
    }

    /// Story 142: generación de la señal de cambios del repositorio.
    pub fn git_gen(&self) -> u64 {
        self.git_gen
    }

    pub fn git_counts(&self) -> Counts {
        self.counts
    }

    /// Fase/feature de `PROJECT-STATE.md`; `None` = sin archivo o formato no reconocido (sin insignia).
    pub fn agf(&self) -> Option<&AgfState> {
        self.agf.as_ref()
    }

    /// Decoración git de una ruta relativa del árbol.
    pub fn mark(&self, rel: &str) -> Option<Deco> {
        self.marks.get(rel)
    }

    /// Decoración git de un archivo por su ruta COMPLETA (cabecera del visor, FR-48); `None` si cae fuera de la raíz,
    /// está limpio o el proyecto no es un repositorio.
    pub fn deco_of(&self, full: &str) -> Option<Deco> {
        let rel = rel_of(
            self.root.path(),
            full,
            matches!(self.root, Root::Local { .. }),
        )?;
        self.marks.get(&rel)
    }

    fn drain_info(&mut self, cx: &mut Context<Self>) {
        let mut changed = false;
        for ev in self.info_rx.try_iter().collect::<Vec<_>>() {
            match ev {
                Event::Git { state, .. } => {
                    match &state {
                        GitState::Repo(i) => {
                            let t = Instant::now();
                            self.marks = GitMarks::from_info(i);
                            self.counts = Counts::from_info(i);
                            (self.log)(format!(
                                "git: {} M{} A{} ?{}; {} marcas en {:.2} ms",
                                i.branch,
                                self.counts.modified,
                                self.counts.added,
                                self.counts.untracked,
                                self.marks.len(),
                                t.elapsed().as_secs_f64() * 1000.
                            ));
                        }
                        other => {
                            self.marks = GitMarks::default();
                            self.counts = Counts::default();
                            (self.log)(format!("git: {other:?}"));
                        }
                    }
                    self.git = Some(state);
                    self.git_gen += 1;
                    changed = true;
                }
                Event::Agf { state, .. } => {
                    (self.log)(match &state {
                        Some(s) => format!("agf: {}", s.label()),
                        None => "agf: sin insignia".to_string(),
                    });
                    self.agf = state;
                    changed = true;
                }
                _ => {}
            }
        }
        if changed {
            cx.emit(TreeEvent::Info);
            cx.notify();
        }
    }

    fn drain(&mut self, cx: &mut Context<Self>) {
        let touched = self.files.take();
        if !touched.is_empty() {
            cx.emit(TreeEvent::FileChanged(touched));
        }
        self.drain_info(cx);
        self.drain_ops(cx);
        let Some(h) = &self.handle else { return };
        let msgs: Vec<TreeMsg> = h.rx.try_iter().collect();
        // Con varios snapshots en cola basta el último: solo ese reconstruye el modelo (backlog 13).
        let last_snap = msgs
            .iter()
            .rposition(|m| matches!(m, TreeMsg::Snapshot { .. }));
        for (i, m) in msgs.into_iter().enumerate() {
            match m {
                TreeMsg::Snapshot {
                    entries,
                    ms,
                    refresh,
                    since_event_ms,
                } => {
                    let n = entries.len();
                    if Some(i) == last_snap {
                        self.model.set_entries(entries);
                        // FR-62: borrados externos y reglas de ignorado quitan lo seleccionado que ya no existe (solo con selección).
                        if !self.sel.is_empty() {
                            let present = self.model.paths_present(&self.sel.query_set());
                            self.sel.prune(&present);
                        }
                        self.resolve_pending(cx);
                    }
                    self.error = None;
                    if refresh {
                        (self.log)(format!("arbol: refresco {n} entradas; listado {ms:.1} ms; desde el evento de cambio {since_event_ms:.1} ms"));
                    } else {
                        self.loaded = true;
                        (self.log)(format!("arbol: {n} entradas; listado {ms:.1} ms; {:.1} ms desde que se abrio el panel", self.created.elapsed().as_secs_f64() * 1000.));
                    }
                }
                TreeMsg::Warn(w) => {
                    (self.log)(format!("arbol: aviso: {w}"));
                    // Story 114: helper antiguo sin `tree_ignored`: el interruptor no hace nada y el usuario debe saber por qué.
                    if w == IGNORED_NEEDS_HELPER_UPDATE {
                        self.notice(
                            format!("{w}: de momento el árbol sigue sin mostrar lo ignorado"),
                            true,
                            cx,
                        );
                    }
                }
                TreeMsg::Reloaded => {
                    if let Some(t) = self.reload_since.take() {
                        (self.log)(format!(
                            "arbol: recarga completa en {:.0} ms",
                            t.elapsed().as_secs_f64() * 1000.
                        ));
                    }
                }
                TreeMsg::Error(e) => {
                    (self.log)(format!("arbol: error: {e}"));
                    if self.reload_since.take().is_some() {
                        self.notice(format!("No se pudo recargar el árbol: {e}"), true, cx);
                    }
                    self.error = Some(e);
                }
            }
        }
        cx.notify();
    }

    /// Story 120 (S297-S299): relistado completo desde disco; conserva expandidas, selección y scroll (el modelo y
    /// la selección se reconcilian en `drain`). Con una recarga en curso no lanza otra.
    pub(super) fn reload(&mut self, cx: &mut Context<Self>) {
        if self.reloading() {
            return;
        }
        let Some(h) = &self.handle else { return };
        h.reload();
        self.reload_since = Some(Instant::now());
        (self.log)("arbol: recargar".into());
        cx.notify();
    }

    /// ¿Hay una recarga en curso? Caduca a los 35 s (el listado por carpeta espera 30 s) por si la señal se perdió.
    fn reloading(&self) -> bool {
        self.reload_since
            .is_some_and(|t| t.elapsed() < Duration::from_secs(35))
    }

    /// Expande o colapsa la carpeta `rel` (ruta relativa con `/`); lo usa también el gancho de pruebas.
    pub fn toggle(&mut self, rel: &str, cx: &mut Context<Self>) {
        if self.model.toggle(rel) {
            self.after_toggle(rel);
            cx.notify();
        }
    }

    /// Foco de la selección (la fila sobre la que actúan F2, Intro, las flechas y las operaciones).
    fn selected(&self) -> Option<String> {
        self.sel.focus.clone()
    }

    /// Tras colapsar `rel` (FR-62): se quitan de la selección los ocultos sin ancestro seleccionado y, si el foco quedó
    /// oculto, pasa a la carpeta (que se selecciona si la selección se quedó vacía).
    fn after_toggle(&mut self, rel: &str) {
        if self.model.is_expanded(rel) || (self.sel.is_empty() && self.sel.focus.is_none()) {
            return;
        }
        let had = !self.sel.is_empty();
        if self.sel.prune_hidden(self.model.rows()) {
            self.sel.focus = Some(rel.to_string());
            self.sel.anchor = Some(rel.to_string());
            if had && self.sel.is_empty() {
                self.sel.set.insert(rel.to_string());
            }
        }
    }

    // ------------------------------------------------------------------ filtro por nombre y ocultos (story 114)

    /// Reaplica al modelo el filtro vigente (texto de esta vista + preferencias globales) y avisa al hilo del árbol de
    /// «mostrar ignorados». Lo que el filtro deja fuera se quita de la selección (FR-62 AC5). `true` si algo cambió.
    fn apply_filter(&mut self) -> bool {
        self.filter_gen = filter::generation();
        if let Some(h) = &self.handle {
            h.set_show_ignored(!filter::hide_ignored());
        }
        let text = self.query.as_ref().map_or("", |q| q.ed.text.as_str());
        let before = self.model.filter().query().to_string();
        let changed = self.model.set_filter(filter::current(text, &self.project));
        if changed {
            if !self.sel.is_empty() || self.sel.focus.is_some() {
                let present = self.model.paths_present(&self.sel.query_set());
                self.sel.prune(&present);
            }
            if before != self.model.filter().query() {
                self.scroll.scroll_to_item(0, ScrollStrategy::Top);
            }
        }
        changed
    }

    /// Cierra el filtro (Esc, ×): vuelve todo el árbol y la fila seleccionada sigue a la vista.
    fn close_filter(&mut self, cx: &mut Context<Self>) {
        if self.drop_query() {
            if let Some(f) = self.sel.focus.clone() {
                self.expand_ancestors(&f);
                self.scroll_focus();
            }
        }
        cx.notify();
    }

    /// Gancho del arnés (story 124): abre el menú contextual del vacío del árbol.
    pub fn script_menu(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let t = cx.theme();
        let at = point(th::px(t.space.s5), th::px(t.widths.card_min));
        self.open_menu(None, at, w, cx);
    }

    /// Gancho del arnés de verificación (story 114): `treefilter` (texto; vacío = cerrar) y `treeignored` (`show`/`hide`).
    pub fn script_filter(&mut self, op: &str, arg: &str, cx: &mut Context<Self>) {
        if op == "treeignored" {
            let want_hide = arg != "show";
            if filter::hide_ignored() != want_hide {
                self.toggle_ignored(cx);
            }
        } else if arg.is_empty() {
            self.close_filter(cx);
        } else {
            let q = self.query.get_or_insert_with(|| Query {
                ed: Default::default(),
                preedit: String::new(),
            });
            q.ed.end(false);
            q.ed.insert(arg);
            self.apply_filter();
            cx.notify();
        }
    }

    /// Quita el texto del filtro sin tocar el foco. `true` si había uno.
    fn drop_query(&mut self) -> bool {
        let had = self.query.take().is_some();
        if had {
            self.apply_filter();
        }
        had
    }

    /// Conmuta «Ocultar ignorados» (ojo de la cabecera): rige en todas las pestañas y se guarda en `config.toml`.
    fn toggle_ignored(&mut self, cx: &mut Context<Self>) {
        let hide = !filter::hide_ignored();
        filter::set_hide_ignored(hide);
        (self.log)(format!(
            "arbol: {} ignorados",
            if hide { "ocultar" } else { "mostrar" }
        ));
        self.apply_filter();
        cx.emit(TreeEvent::HideIgnoredChanged(hide));
        cx.notify();
    }

    fn expand_ancestors(&mut self, rel: &str) {
        let mut dir = String::new();
        let n = rel.split('/').count().saturating_sub(1);
        for part in rel.split('/').take(n) {
            if !dir.is_empty() {
                dir.push('/');
            }
            dir.push_str(part);
            self.model.set_expanded(&dir, true);
        }
    }

    /// Hace visible la fila de foco (flechas y Mayús+flechas).
    fn scroll_focus(&mut self) {
        if let Some(i) = self
            .sel
            .focus
            .as_deref()
            .and_then(|f| self.model.rows().iter().position(|r| &*r.path == f))
        {
            self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        }
    }

    /// Selecciona `rel`; si es un fichero, emite `OpenFile`. Si `rel` está en una carpeta sin expandir (no hay fila
    /// visible) se despliegan sus carpetas, como en la paleta (`treeopen:` del arnés, backlog 14).
    pub fn open(&mut self, rel: &str, cx: &mut Context<Self>) {
        match self.model.rows().iter().find(|r| &*r.path == rel).cloned() {
            Some(r) => self.activate(&r, false, cx),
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
        self.select_rel(rel);
        let full = self.root.join(rel);
        (self.log)(format!("arbol: abrir {full}"));
        cx.emit(TreeEvent::OpenFile(full));
        cx.notify();
    }

    /// Story 74: «Mostrar en el árbol» (imagen demasiado grande): despliega sus carpetas y selecciona `full` SIN abrirlo.
    pub fn reveal(&mut self, full: &str, cx: &mut Context<Self>) -> bool {
        let Some(rel) = rel_of(
            self.root.path(),
            full,
            matches!(self.root, Root::Local { .. }),
        ) else {
            return false;
        };
        self.select_rel(&rel);
        cx.notify();
        true
    }

    fn select_rel(&mut self, rel: &str) {
        self.expand_ancestors(rel);
        let mut pos = self.model.rows().iter().position(|r| &*r.path == rel);
        // Story 114 (FR-62): con un filtro de texto la fila puede no verse: se cierra el filtro para mostrarla. Si aun así
        // queda oculta (patrón, ignorado) no se selecciona: nada oculto se opera.
        if pos.is_none() && self.drop_query() {
            self.expand_ancestors(rel);
            pos = self.model.rows().iter().position(|r| &*r.path == rel);
        }
        let Some(i) = pos else {
            if !self.model.filter().is_identity() {
                self.sel.clear_all();
                return;
            }
            self.sel.select_only(rel);
            return;
        };
        self.sel.select_only(rel);
        self.scroll.scroll_to_item(i, ScrollStrategy::Center);
    }

    pub fn row_count(&self) -> usize {
        self.model.rows().len()
    }

    /// Clic en una fila (story 76, FR-58). Con Ctrl o Mayús solo cambia la selección: ni abre ni expande, y el doble clic con
    /// modificador se ignora (no deshace el primer clic). Sin modificadores, el camino de siempre (a una sola fila).
    fn click_row(&mut self, r: &Row, m: Mods, click_count: usize, cx: &mut Context<Self>) {
        if m.ctrl || m.shift {
            if click_count < 2 {
                self.sel.click(self.model.rows(), &r.path, m);
                cx.notify();
            }
            return;
        }
        // Clic simple en archivo = vista previa sin robar el foco; doble clic (o más) = abre y da el foco al editor.
        self.activate(r, click_count < 2, cx);
    }

    fn activate(&mut self, r: &Row, preview: bool, cx: &mut Context<Self>) {
        self.sel.select_only(&r.path);
        if r.is_dir {
            if self.model.toggle(&r.path) {
                self.after_toggle(&r.path);
            }
        } else {
            let full = self.root.join(&r.path);
            (self.log)(format!(
                "arbol: abrir {full}{}",
                if preview { " (vista previa)" } else { "" }
            ));
            cx.emit(if preview {
                TreeEvent::PreviewFile(full)
            } else {
                TreeEvent::OpenFile(full)
            });
        }
        cx.notify();
    }

    /// Empieza un arrastre desde la fila `rel` (S169): con la fila seleccionada arrastra las raíces mínimas de la selección;
    /// si no, la selección pasa a esa fila. Devuelve el texto de la fantasma.
    fn begin_drag(&mut self, rel: &str, name: &str, cx: &mut Context<Self>) -> String {
        let rels = if self.sel.contains(rel) {
            let r = self.sel.minimal_roots(self.model.rows());
            if r.is_empty() {
                vec![rel.to_string()]
            } else {
                r
            }
        } else {
            self.sel.select_only(rel);
            vec![rel.to_string()]
        };
        let label = ghost_label(
            rels.len(),
            if rels.len() == 1 {
                treeops::base_name(&rels[0])
            } else {
                name
            },
        );
        (self.log)(format!("arbol-ops: arrastre de {} elemento(s)", rels.len()));
        self.drag = Some(Arc::new(DragSet { rels }));
        cx.notify();
        label
    }

    fn move_sel(&mut self, delta: isize, cx: &mut Context<Self>) {
        self.sel.move_to(self.model.rows(), delta);
        self.scroll_focus();
        cx.notify();
    }

    fn on_key(&mut self, ev: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let m = &ev.keystroke.modifiers;
        let key = ev.keystroke.key.as_str();
        // Menú contextual abierto: recibe todas las teclas del árbol.
        if self.menu.is_some() {
            self.menu_key(key, w, cx);
            cx.stop_propagation();
            return;
        }
        // Diálogo abierto: lo atiende quien aloja (`dialog_key`); aquí no se hace nada.
        // Entrada de nombre activa: consume sus propias teclas (tiene su propio foco).
        if self.dialog.is_some() || self.editing.is_some() {
            return;
        }
        // Story 114: con el filtro abierto, Esc lo cierra y Retroceso borra (el texto llega por `EntityInputHandler`).
        match filter::key_action(
            key,
            m.control,
            m.shift,
            m.alt,
            m.platform,
            self.query.is_some(),
        ) {
            filter::FilterKey::Close => {
                self.close_filter(cx);
                cx.stop_propagation();
                return;
            }
            filter::FilterKey::Backspace => {
                if let Some(q) = &mut self.query {
                    q.preedit.clear();
                    q.ed.end(false);
                    q.ed.backspace();
                }
                self.apply_filter();
                cx.notify();
                cx.stop_propagation();
                return;
            }
            filter::FilterKey::None => {}
        }
        // Story 47: atajos de archivo, SOLO con el foco en el árbol (función pura con test); el terminal y el editor
        // tienen su propio foco y jamás pasan por aquí.
        // Story 76 (FR-58): Ctrl+A, Mayús+↑/↓ y Esc con varios seleccionados (misma guarda de foco que las operaciones).
        match treesel::key_action(
            key,
            m.control,
            m.shift,
            m.alt,
            m.platform,
            self.focus.is_focused(w),
            false,
        ) {
            Some(SelKey::SelectAll) => {
                self.sel.select_all(self.model.rows());
                cx.notify();
                cx.stop_propagation();
                return;
            }
            Some(SelKey::Extend(d)) => {
                self.sel.extend(self.model.rows(), d);
                self.scroll_focus();
                cx.notify();
                cx.stop_propagation();
                return;
            }
            // Con ≤ 1 seleccionado, Esc sigue siendo «devolver el foco» (FR-35, S177): cae al manejo de abajo.
            Some(SelKey::Clear) if self.sel.len() >= 2 => {
                self.sel.clear();
                cx.notify();
                cx.stop_propagation();
                return;
            }
            _ => {}
        }
        if let Some(op) = treeops::tree_key_action(
            key,
            m.control,
            m.shift,
            m.alt,
            m.platform,
            self.focus.is_focused(w),
            false,
        ) {
            // Con varios seleccionados F2 no hace nada (FR-61 AC4); el resto actúa sobre el lote (story 78).
            if op == treeops::Op::Rename && self.sel.len() >= 2 {
                cx.stop_propagation();
                return;
            }
            self.do_op(op, self.selected(), w, cx);
            cx.stop_propagation();
            return;
        }
        if m.control || m.alt || m.platform {
            return;
        }
        let cur = self
            .selected()
            .and_then(|s| self.model.rows().iter().find(|r| *r.path == s).cloned());
        match key {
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
                        self.sel.select_only(parent);
                        self.scroll_focus();
                        cx.notify();
                    }
                }
            }
            "enter" => {
                if let Some(r) = cur {
                    self.activate(&r, false, cx);
                }
            }
            "escape" => {
                if self.notice.take().is_none() {
                    cx.emit(TreeEvent::ReturnFocus);
                }
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Barra del filtro por nombre (story 114), bajo la cabecera: lupa, texto con cursor, composición IME y ×.
    fn render_filter_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let q = self.query.as_ref()?;
        let t = cx.theme();
        let c = th::color;
        let nerd = crate::fonts::nerd_active();
        let none = self.model.rows().is_empty();
        let caret = || {
            div()
                .flex_none()
                .w(px(t.borders.marker))
                .h(px(t.text.sm.line))
                .bg(c(t.accent.base))
        };
        let tip = "Cerrar filtro (Esc)".to_string();
        Some(
            th::text(div().id("arbol-filtro"), t.text.sm)
                .h(px(t.heights.tree_row))
                .flex_none()
                .px(px(t.space.s2))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(t.space.s2))
                .bg(c(t.bg.base))
                .border_b(px(t.borders.hairline))
                .border_color(c(t.border.default))
                .text_color(c(t.fg.primary))
                .child(
                    div()
                        .flex_none()
                        .text_color(c(t.fg.muted))
                        .when(nerd, |d| {
                            d.font_family(crate::fonts::terminal_family())
                                .child(icons::SEARCH.to_string())
                        })
                        .when(!nerd, |d| d.child("Filtro")),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .items_center()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(div().flex_none().child(q.ed.text.clone()))
                        .when(!q.preedit.is_empty(), |d| {
                            d.child(div().flex_none().underline().child(q.preedit.clone()))
                        })
                        .child(caret()),
                )
                .when(none, |d| {
                    d.child(
                        div()
                            .flex_none()
                            .text_color(c(t.fg.muted))
                            .child("sin coincidencias"),
                    )
                })
                .child(
                    th::control_icon_if("arbol-filtro-cerrar", t, true)
                        .on_click(cx.listener(|this, _e: &ClickEvent, w, cx| {
                            this.focus.focus(w, cx);
                            this.close_filter(cx);
                        }))
                        .tooltip(move |_w, cx| {
                            cx.new(|_| crate::tabs::DragGhost(tip.clone())).into()
                        })
                        .child("×"),
                )
                .into_any_element(),
        )
    }

    /// Índice de fila → qué se pinta (fila real o la entrada de nombre de un elemento nuevo).
    fn vrow(&self, i: usize) -> VRow {
        match self.new_slot {
            Some(k) if i == k => VRow::Input,
            Some(k) if i > k => VRow::Real(self.model.rows().get(i - 1).cloned()),
            _ => VRow::Real(self.model.rows().get(i).cloned()),
        }
    }

    /// Una fila real del árbol.
    fn render_row(
        &self,
        i: usize,
        r: &Row,
        has_focus: bool,
        cut: bool,
        cx: &mut Context<TreeView>,
    ) -> AnyElement {
        let t = cx.theme();
        let c = th::color;
        let sel = self.sel.contains(&r.path);
        let is_focus = self.sel.focus() == Some(&*r.path);
        let rr = r.clone();
        let git_mark: Option<Deco> = self.marks.get(&r.path);
        // Fondo `selection` en cada fila seleccionada; la barra de acento solo en la fila de foco (aunque Esc haya quitado el resaltado).
        let marked = sel && has_focus;
        let bar = is_focus && has_focus;
        let nerd = crate::fonts::nerd_active();
        let kind = icons::kind(r.name(), r.is_dir, r.expanded);
        // FR-40: el icono lleva el color de su familia (tokens `icon.*`); una fila «cortada» lo atenúa a `fg.muted`.
        // Story 114: un ignorado mostrado se pinta atenuado con el token `git.ignored`.
        let dim = r.ignored && !cut;
        let glyph_color = c(if cut {
            t.fg.muted
        } else if dim {
            t.git.ignored
        } else {
            icons::color(kind, t)
        });
        // Sangría: una columna de `s3` por nivel, sin guías (la maqueta aprobada no las dibuja, S46).
        let guides = (0..r.depth).map(|_| div().w(px(t.space.s3)).h_full().flex_none());
        // Caja del chevron (solo carpetas; en ficheros queda vacía para alinear los iconos) y del icono de tipo.
        let chevron = div()
            .w(px(t.space.s3))
            .flex_none()
            .flex()
            .justify_center()
            .font_family(crate::fonts::terminal_family())
            .text_size(px(t.text.xs.size))
            .text_color(c(t.fg.muted))
            .when(r.is_dir, |d| {
                d.child(icons::chevron(r.expanded, nerd).to_string())
            });
        let icon = div()
            .w(px(t.widths.icon))
            .flex_none()
            .flex()
            .justify_center()
            .font_family(crate::fonts::terminal_family())
            .text_size(px(t.widths.icon_glyph))
            .text_color(glyph_color)
            .when(nerd, |d| d.child(icons::glyph(kind).to_string()));
        let renaming = match &self.editing {
            Some(ops::Editing::Rename { rel, input, .. }) if *rel == *r.path => Some(input.clone()),
            _ => None,
        };
        let name_el: AnyElement = match renaming {
            Some(input) => div()
                .ml(px(t.space.s2))
                .flex_1()
                .min_w_0()
                .h_full()
                .child(input)
                .into_any_element(),
            None => {
                // FR-48: el nombre lleva el color git (carpetas: el heredado); el icono conserva el de FR-40.
                let el = div()
                    .ml(px(t.space.s2))
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(r.name().to_string());
                match git_mark {
                    // Story 124: además del tono, cursiva: en Claro el gris por sí solo se confundía con el texto normal.
                    _ if dim => el.italic().text_color(c(t.git.ignored)),
                    Some(d) if !cut => el.text_color(c(crate::git_deco::color(t, d.mark))),
                    _ => el,
                }
                .into_any_element()
            }
        };
        let (drag_rel, drag_root, drag_name, tree) = (
            r.path.to_string(),
            self.root.clone(),
            r.name().to_string(),
            cx.entity(),
        );
        let (over_root, over_rel) = (self.root.clone(), r.path.to_string());
        let (drop_rel, drop_ext_rel, ctx_rel, over_dir) = (
            r.path.to_string(),
            r.path.to_string(),
            r.path.to_string(),
            r.is_dir,
        );
        // Seleccionada con foco: `selection` + barra de 2 px de acento (el relleno izquierdo la compensa para que
        // el contenido no se mueva); sin foco: `bg.raised` sin barra (UX §5). Una fila «cortada» se atenúa (`fg.muted`).
        th::text(div().id(("fila", i)), t.text.base)
            .h(px(t.heights.tree_row))
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .pl(px(if bar {
                t.space.s2 - t.borders.marker
            } else {
                t.space.s2
            }))
            .whitespace_nowrap()
            .overflow_hidden()
            .text_color(c(if cut {
                t.fg.muted
            } else if sel || r.is_dir {
                t.fg.primary
            } else {
                t.fg.secondary
            }))
            .when(marked, |d| d.bg(c(t.selection)))
            .when(bar, |d| {
                d.border_l(px(t.borders.marker))
                    .border_color(c(t.accent.base))
            })
            .when(sel && !has_focus, |d| d.bg(c(t.selection_dim)))
            // QA 76: una fila seleccionada bajo el puntero sigue viéndose seleccionada (como VS Code); el hover solo en las demás.
            .when(!sel, |d| d.hover(|s| s.bg(c(t.bg.raised))))
            .cursor_pointer()
            .on_click(cx.listener(move |this, e: &ClickEvent, w, cx| {
                this.focus.focus(w, cx);
                let m = e.modifiers();
                this.click_row(
                    &rr,
                    Mods {
                        ctrl: m.control,
                        shift: m.shift,
                    },
                    e.click_count(),
                    cx,
                )
            }))
            // Story 118: el clic izquierdo en una fila no llega a la zona (que deselecciona al pulsar en el vacío).
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _: &MouseDownEvent, _, cx| cx.stop_propagation()),
            )
            // Clic derecho: selecciona la fila y abre el menú contextual en el cursor.
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, w, cx| {
                    this.open_menu(Some(ctx_rel.clone()), e.position, w, cx);
                    cx.stop_propagation();
                }),
            )
            // Arrastrar y soltar dentro del árbol (S75): mover; Ctrl al soltar = copiar.
            .on_drag(
                DragRow {
                    root: drag_root,
                    rel: drag_rel,
                    name: drag_name,
                    tree,
                },
                |d, _off, _w, cx| {
                    let (tree, rel, name) = (d.tree.clone(), d.rel.clone(), d.name.clone());
                    let label = tree.update(cx, |t, cx| t.begin_drag(&rel, &name, cx));
                    cx.new(|_| crate::tabs::DragGhost(label))
                },
            )
            // Story 49 (FR-35, S79): al salir el arrastre de la ventana se ofrece a Windows como CF_HDROP (copiar; el origen no se
            // toca). Dentro de la ventana sigue siendo el arrastre interno de la 47. WSL viaja como `\\wsl.localhost\<distro>\…`.
            // Story 78 (S182): el lote entero (N rutas CF_HDROP; solo copia).
            .external_drag_payload(|d: &DragRow, _w, cx| {
                let paths = d
                    .items(cx)
                    .iter()
                    .map(|it| {
                        (
                            std::path::PathBuf::from(agm_core::treeops::to_windows_path(it)),
                            false,
                        )
                    })
                    .collect::<Vec<_>>();
                Some(ExternalDragPayload::Files(FileDragPaths::new(paths)))
            })
            // La carpeta solo se pinta como destino si el lote la admite (no sobre un elemento del lote ni sobre su contenedor al mover).
            .when(over_dir, |d| {
                d.drag_over::<DragRow>(move |s, dr, w, cx| {
                    if dr.root == over_root
                        && drop_admits(&dr.rels(cx), &over_rel, w.modifiers().control)
                    {
                        s.bg(th::color(cx.theme().selection))
                    } else {
                        s
                    }
                })
            })
            .on_drop(cx.listener(move |this, d: &DragRow, w, cx| {
                this.drop_on(d, Some(drop_rel.clone()), w, cx);
                cx.stop_propagation();
            }))
            // Story 48: soltar desde el Explorador (copia) en la carpeta bajo el cursor (en un archivo, su carpeta).
            .when(over_dir, |d| {
                d.drag_over::<ExternalPaths>(move |s, _d, _w, cx| {
                    s.bg(th::color(cx.theme().selection))
                })
            })
            .on_drop(cx.listener(move |this, d: &ExternalPaths, w, cx| {
                this.drop_external(d, Some(drop_ext_rel.clone()), w, cx);
                cx.stop_propagation();
            }))
            .children(guides)
            .child(chevron)
            .child(icon)
            .child(name_el)
            .when_some(
                git_mark.and_then(|d| crate::git_deco::letter(t, d)),
                |d, (col, g)| {
                    // FR-48: letra git (U/A/M/D/R/C) a la derecha en el color del estado; carpeta con cambios: punto atenuado.
                    d.child(
                        div()
                            .flex_none()
                            .px(px(t.space.s2))
                            .font_family(crate::fonts::terminal_family())
                            .text_size(px(t.text.xs.size))
                            .text_color(c(col))
                            .child(g.to_string()),
                    )
                },
            )
            .into_any_element()
    }

    /// Fila de la entrada de nombre de un elemento nuevo (archivo o carpeta), con la sangría de su carpeta.
    fn render_input_row(&self, i: usize, cx: &mut Context<TreeView>) -> AnyElement {
        let t = cx.theme();
        let c = th::color;
        let Some(ops::Editing::New {
            parent, dir, input, ..
        }) = &self.editing
        else {
            return div().into_any_element();
        };
        let depth = if parent.is_empty() {
            0
        } else {
            parent.split('/').count()
        };
        let nerd = crate::fonts::nerd_active();
        let kind = icons::kind("", *dir, false);
        th::text(div().id(("fila-nueva", i)), t.text.base)
            .h(px(t.heights.tree_row))
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .pl(px(t.space.s2))
            .children((0..depth).map(|_| div().w(px(t.space.s3)).h_full().flex_none()))
            .child(div().w(px(t.space.s3)).flex_none())
            .child(
                div()
                    .w(px(t.widths.icon))
                    .flex_none()
                    .flex()
                    .justify_center()
                    .font_family(crate::fonts::terminal_family())
                    .text_size(px(t.widths.icon_glyph))
                    .text_color(c(icons::color(kind, t)))
                    .when(nerd, |d| d.child(icons::glyph(kind).to_string())),
            )
            .child(
                div()
                    .ml(px(t.space.s2))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(input.clone()),
            )
            .into_any_element()
    }
}

/// Ruta de `full` relativa a `root` con `/` (sin distinguir `\`/`/`; en Windows tampoco mayúsculas). `None` si cae
/// fuera de la raíz o es la propia raíz.
fn rel_of(root: &str, full: &str, ci: bool) -> Option<String> {
    let norm = |s: &str| s.replace('\\', "/");
    let (r, f) = (norm(root), norm(full));
    let r = r.trim_end_matches('/');
    let head = f.get(..r.len())?;
    let same = if ci {
        head.eq_ignore_ascii_case(r)
    } else {
        head == r
    };
    let rest = f[r.len()..].strip_prefix('/')?;
    (same && !rest.is_empty()).then(|| rest.to_string())
}

enum VRow {
    Real(Option<Row>),
    Input,
}

impl Render for TreeView {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Story 114: una preferencia global (Ajustes, ojo de otra pestaña, config.toml) cambió desde el último pintado.
        if self.filter_gen != filter::generation() {
            self.apply_filter();
        }
        let name = self
            .root
            .path()
            .rsplit(['/', '\\'])
            .find(|c| !c.is_empty())
            .unwrap_or("/")
            .to_string();
        let status = match (&self.error, self.loaded) {
            (Some(_), _) => "sin acceso".to_string(),
            (None, false) => "cargando…".to_string(),
            // Story 124: con texto de filtro, «M de N» (lo que pasa el filtro de lo cargado).
            (None, true) if self.model.filter().has_query() => {
                format!("{} de {} entradas", self.model.kept_len(), self.model.len())
            }
            (None, true) => format!("{} entradas", self.model.len()),
        };
        self.new_slot = self.new_slot_now();
        let n = self.model.rows().len() + self.new_slot.is_some() as usize;
        let list = uniform_list(
            "arbol-filas",
            n,
            cx.processor(|this: &mut TreeView, range: std::ops::Range<usize>, w: &mut Window, cx: &mut Context<TreeView>| {
                let has_focus = this.focus.is_focused(w);
                #[cfg(feature = "test-hooks")]
                let pt = Instant::now();
                let cut = this.cut_rels();
                #[cfg(feature = "test-hooks")]
                let timed = this.bench_t.take();
                #[cfg(feature = "test-hooks")]
                if let Some(t0) = timed {
                    (this.log)(format!("arbol: sel-bench pintado: {:.2} ms desde la accion hasta el pintado de filas (rango {}..{}, {} seleccionadas)", t0.elapsed().as_secs_f64() * 1000., range.start, range.end, this.sel.len()));
                }
                let rendered: Vec<AnyElement> = range
                    .map(|i| match this.vrow(i) {
                        VRow::Input => this.render_input_row(i, cx),
                        VRow::Real(Some(r)) => {
                            let is_cut = cut.contains(&*r.path);
                            this.render_row(i, &r, has_focus, is_cut, cx)
                        }
                        VRow::Real(None) => div().into_any_element(),
                    })
                    .collect();
                #[cfg(feature = "test-hooks")]
                if timed.is_some() {
                    (this.log)(format!("arbol: sel-bench filas: {:.2} ms construyendo {} filas", pt.elapsed().as_secs_f64() * 1000., rendered.len()));
                }
                rendered
            }),
        )
        .track_scroll(&self.scroll)
        .flex_1()
        .min_h_0();
        // Story 24: árbol vacío, ilegible o sin helper -> estado vacío en lugar de la lista.
        // Story 69 (FR-52): con lista, la barra va superpuesta como último hijo de la zona (sin hueco reservado).
        let (list, bar): (AnyElement, _) =
            match agm_core::empty::tree_state(self.error.as_deref(), self.loaded, self.model.len())
            {
                Some(s) => (
                    crate::empty_state::render(&s.into(), "arbol-vacio", None, w, cx),
                    None,
                ),
                None => (
                    list.into_any_element(),
                    Some(crate::scrollbar::scrollbar(
                        &self.scrollbar,
                        self.scroll.clone(),
                        Axis::Vertical,
                    )),
                ),
            };
        let footer = self.render_footer(cx);
        let menu = self.render_menu(cx);
        let t = cx.theme();
        let c = th::color;
        // Story 120: mini botón «Recargar» (solo tokens del tema); atenuado mientras recarga.
        let busy = self.reloading();
        let nerd = crate::fonts::nerd_active();
        // Story 114: ojo «Mostrar/Ocultar ignorados» junto a ↻ (mismo estilo); acento mientras se muestran los ignorados.
        let hide = filter::hide_ignored();
        let eye_tip = if hide {
            "Mostrar ignorados"
        } else {
            "Ocultar ignorados"
        };
        let eye_btn = th::control_icon_if("arbol-ignorados", t, true)
            .on_click(cx.listener(|this, _e: &ClickEvent, w, cx| {
                this.focus.focus(w, cx);
                this.toggle_ignored(cx);
            }))
            .tooltip(move |_w, cx| {
                cx.new(|_| crate::tabs::DragGhost(eye_tip.to_string()))
                    .into()
            })
            .when(!hide, |b| b.text_color(c(t.accent.text)))
            .when(nerd, |b| {
                b.font_family(crate::fonts::terminal_family())
                    .child(if hide { icons::EYE_CLOSED } else { icons::EYE }.to_string())
            })
            .when(!nerd, |b| b.child(if hide { "Ig" } else { "IG" }));
        let filter_bar = self.render_filter_bar(cx);
        let (ent, focus_in, bounds_cell) = (cx.entity(), self.focus.clone(), self.bounds.clone());
        let tip = "Recargar árbol (F5)".to_string();
        let reload_btn = th::control_icon_if("arbol-recargar", t, !busy)
            .on_click(cx.listener(|this, _e: &ClickEvent, w, cx| {
                this.focus.focus(w, cx);
                this.reload(cx);
            }))
            .tooltip(move |_w, cx| cx.new(|_| crate::tabs::DragGhost(tip.clone())).into())
            // U+21BB no existe en SpaceGrotesk ni en la Nerd Font: con la Nerd Font activa se usa nf-cod refresh.
            .when(nerd, |b| {
                b.font_family(crate::fonts::terminal_family())
                    .child(icons::REFRESH.to_string())
            })
            .when(!nerd, |b| b.child("↻"));
        // Story 57: el ancho lo da el contenedor de `tabs.rs` (divisor arrastrable); el borde derecho lo pinta el asa.
        div()
            .w_full()
            .h_full()
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .relative()
            .bg(c(t.bg.surface))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, w, cx| this.on_key(ev, w, cx)))
            // Story 114: el texto tecleado con el foco en el árbol llega por WM_CHAR/IME (teclas muertas y AltGr sin
            // duplicados): este lienzo registra el `EntityInputHandler` mientras el árbol tiene el foco.
            .child(
                canvas(
                    move |b, _w, _cx| {
                        bounds_cell.set(b);
                        b
                    },
                    move |b, _s, w, cx| {
                        w.handle_input(&focus_in, ElementInputHandler::new(b, ent.clone()), cx)
                    },
                )
                .absolute()
                .size_full(),
            )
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
                    .child(
                        div()
                            .flex_none()
                            .ml(px(t.space.s2))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(t.space.s2))
                            .child(status)
                            .child(eye_btn)
                            .child(reload_btn),
                    ),
            )
            .when_some(filter_bar, |d, f| d.child(f))
            // Zona de la lista: el clic derecho en el vacío abre el menú de la raíz y soltar aquí mueve a la raíz.
            .child(
                div()
                    .id("arbol-zona")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    // Story 118: clic izquierdo en el vacío = sin selección ni foco de fila; el árbol conserva el foco de teclado.
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseDownEvent, w, cx| {
                            if this.editing.is_some() || this.dialog.is_some() {
                                return;
                            }
                            this.focus.focus(w, cx);
                            this.sel.clear_all();
                            cx.notify();
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|this, e: &MouseDownEvent, w, cx| {
                            this.open_menu(None, e.position, w, cx);
                        }),
                    )
                    .on_drop(cx.listener(|this, d: &DragRow, w, cx| this.drop_on(d, None, w, cx)))
                    .on_drop(cx.listener(|this, d: &ExternalPaths, w, cx| {
                        this.drop_external(d, None, w, cx)
                    }))
                    .child(list)
                    .children(bar),
            )
            .when_some(footer, |d, f| d.child(f))
            .when_some(menu, |d, m| d.child(m))
    }
}

/// Story 114: el texto tecleado con el foco en el árbol (WM_CHAR/IME: teclas muertas, AltGr, composición) abre y edita el
/// filtro. No actúa con menú, diálogo o entrada de nombre abiertos (la entrada de nombre tiene su propio foco).
impl EntityInputHandler for TreeView {
    fn text_for_range(
        &mut self,
        r: std::ops::Range<usize>,
        adj: &mut Option<std::ops::Range<usize>>,
        _w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let q = self.query.as_ref()?;
        let (a, b) = (q.ed.byte_at_utf16(r.start), q.ed.byte_at_utf16(r.end));
        *adj = Some(q.ed.to_utf16(a)..q.ed.to_utf16(b));
        Some(q.ed.text[a..b].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore: bool,
        _w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let n = self
            .query
            .as_ref()
            .map_or(0, |q| q.ed.to_utf16(q.ed.text.len()));
        Some(UTF16Selection {
            range: n..n,
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<std::ops::Range<usize>> {
        let q = self.query.as_ref().filter(|q| !q.preedit.is_empty())?;
        let a = q.ed.to_utf16(q.ed.text.len());
        Some(a..a + q.preedit.encode_utf16().count())
    }

    fn unmark_text(&mut self, _w: &mut Window, cx: &mut Context<Self>) {
        if let Some(q) = &mut self.query {
            q.preedit.clear();
        }
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        r: Option<std::ops::Range<usize>>,
        text: &str,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.menu.is_some() || self.dialog.is_some() || self.editing.is_some() {
            return;
        }
        let Some(t) = filter::accept_text(text, self.query.is_some()) else {
            return;
        };
        let q = self.query.get_or_insert_with(|| Query {
            ed: Default::default(),
            preedit: String::new(),
        });
        q.preedit.clear();
        match r {
            Some(r) if !q.ed.text.is_empty() => q.ed.replace_utf16(Some(r), &t),
            _ => {
                q.ed.end(false);
                q.ed.insert(&t);
            }
        }
        q.ed.end(false);
        self.apply_filter();
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _r: Option<std::ops::Range<usize>>,
        new_text: &str,
        _sel: Option<std::ops::Range<usize>>,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.menu.is_some() || self.dialog.is_some() || self.editing.is_some() {
            return;
        }
        let pre: String = new_text.chars().filter(|c| !c.is_control()).collect();
        if pre.is_empty() && self.query.is_none() {
            return;
        }
        let q = self.query.get_or_insert_with(|| Query {
            ed: Default::default(),
            preedit: String::new(),
        });
        q.preedit = pre;
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _r: std::ops::Range<usize>,
        _eb: Bounds<Pixels>,
        _w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(self.bounds.get())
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

use gpui::prelude::FluentBuilder;

#[cfg(test)]
mod tests {
    use super::{drop_admits, ghost_label, rel_of};

    fn v(x: &[&str]) -> Vec<String> {
        x.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn la_fantasma_dice_el_nombre_o_n_elementos() {
        assert_eq!(ghost_label(1, "a.txt"), "a.txt");
        assert_eq!(ghost_label(4, "a.txt"), "4 elementos");
    }

    #[test]
    fn el_destino_se_admite_solo_si_el_lote_lo_permite() {
        let lote = v(&["src/a.rs", "src/b.rs", "docs"]);
        assert!(drop_admits(&lote, "otra", false), "carpeta ajena");
        assert!(
            drop_admits(&lote, "", false),
            "raíz: src/a.rs no está en ella"
        );
        assert!(
            !drop_admits(&lote, "docs", false),
            "sobre un elemento del lote"
        );
        assert!(
            !drop_admits(&lote, "docs/sub", true),
            "descendiente de una carpeta del lote (también al copiar)"
        );
        assert!(
            !drop_admits(&v(&["src/a.rs", "src/b.rs"]), "src", false),
            "mover donde ya están todos: nada"
        );
        assert!(
            drop_admits(&v(&["src/a.rs", "src/b.rs"]), "src", true),
            "copiar en la misma carpeta sí (sufijo «copia»)"
        );
        assert!(
            drop_admits(&v(&["src/a.rs", "x.rs"]), "src", false),
            "basta que uno no esté ya"
        );
        assert!(!drop_admits(&[], "src", false));
        assert!(
            drop_admits(&v(&["docs2"]), "docs", false),
            "prefijo de nombre no es contención"
        );
    }

    #[test]
    fn ruta_relativa_a_la_raiz() {
        assert_eq!(
            rel_of("/home/a/p", "/home/a/p/src/x.rs", false).as_deref(),
            Some("src/x.rs")
        );
        assert_eq!(
            rel_of("/home/a/p/", "/home/a/p/x.rs", false).as_deref(),
            Some("x.rs")
        );
        assert_eq!(
            rel_of("C:\\dev\\p", "C:\\dev\\p\\src\\x.rs", true).as_deref(),
            Some("src/x.rs")
        );
        assert_eq!(
            rel_of("C:\\dev\\p", "c:\\DEV\\p\\x.rs", true).as_deref(),
            Some("x.rs"),
            "Windows no distingue mayúsculas"
        );
        assert_eq!(
            rel_of("/home/a/p", "/home/a/P/x.rs", false),
            None,
            "Linux sí"
        );
        assert_eq!(
            rel_of("/home/a/p", "/home/a/pp/x.rs", false),
            None,
            "prefijo de nombre no es carpeta"
        );
        assert_eq!(rel_of("/home/a/p", "/otro/x.rs", false), None);
        assert_eq!(rel_of("/home/a/p", "/home/a/p", false), None);
    }
}
