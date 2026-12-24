//! Visor de código (story 14, FR-6) con modo edición ligera (story 34, FR-17). La lectura, el troceado y el resaltado
//! viven en `agm_core::viewer`; aquí solo se pinta (lista uniforme: solo se materializan las líneas visibles).
//! El visor es de SOLO LECTURA por defecto; «Editar» (botón o `Ctrl+E`) lee el fichero con el núcleo del editor
//! (`agm_core::editor::Document`) y pasa al modo edición: cursor, selección, `EntityInputHandler` propio (teclas muertas,
//! AltGr, IME), deshacer/rehacer, `Ctrl+S` por el camino atómico del núcleo y diálogos de conflicto, finales de línea
//! mezclados, codificación y salir sin guardar. El estado «limpio» solo cambia tras un `WriteOk` válido (`mark_saved`).
//!
//! Apertura: un hilo lee el fichero (helper de WSL o disco), lo trocea y resalta las primeras líneas, y publica
//! `Loaded` (el visor ya se puede pintar); el resto se resalta en segundo plano por tandas y se va incorporando
//! (mientras tanto esas líneas se ven sin color). Ratón: rueda para desplazar; `Esc` devuelve el foco al terminal.
use crate::dialog::{Choice, DialogEvent, DialogView, Tone};
use crate::edit::{self, EditState};
use crate::input_gate::{InputGate, ModalGuard};
use crate::theme::{self as th, ActiveTheme};
use agm_core::diag::LockOk;
use agm_core::editor::{self, Document, Encoding, Eol, Prepared, SaveError, SaveOpts};
use agm_core::filewatch::{Debounce, DiskStamp, ExtState, FileWatchHub};
use agm_core::openfiles::OpenFiles;
use agm_core::tree::{HelperPool, Root};
use agm_core::viewer::{self, Span};
use agm_core::wrap::{self, WrapMap};
use futures::StreamExt;
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Instant;

mod closing;
pub use closing::{ClosePlan, CloseTarget, PendingFile};
mod comparison;
mod completion;
mod diffmarks;
pub(crate) use diffmarks::{DiffList, DiffRows};
mod editing;
mod extwatch;
mod filebar;
mod findbar;
mod image;
mod mdpreview;

/// Líneas resaltadas antes de publicar el primer pintado (una pantalla larga) y tamaño de las tandas siguientes.
const FIRST_CHUNK: usize = 120;
const CHUNK: usize = 1500;

/// Qué hacer cuando el documento ya no tiene cambios pendientes (guardados o descartados).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    /// Cerrar el visor (×).
    Close,
    /// Salir del modo edición y volver al visor de solo lectura.
    ExitEdit,
    /// Continuar el cierre de la ventana o de un proyecto.
    Batch(ClosePlan),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodeEvent {
    /// El usuario cerró el visor (×), ya sin cambios pendientes.
    Close,
    /// Esc: devolver el foco al terminal.
    ReturnFocus,
    /// El espacio de trabajo revalida los archivos antes del siguiente paso.
    Proceed(ClosePlan),
    /// Se abrió o cerró un diálogo del editor (el espacio de trabajo lo pinta sobre toda la ventana).
    DialogChanged,
    /// Story 74: «Mostrar en el árbol» (imagen que no se muestra por su tamaño): seleccionar el archivo sin abrirlo.
    Reveal(String),
    /// Story 80 (FR-67 AC6): un archivo abierto por un enlace de la terminal no se pudo leer (borrado entre el hover y el clic):
    /// el espacio de trabajo avisa «No se puede abrir <ruta>».
    LoadFailed(String),
    /// Story 136: cambió la lista de archivos abiertos o la activa (el espacio de trabajo la persiste en `Tab.files`).
    FilesChanged,
    /// Story 162: el archivo `path` se guardó en disco correctamente (refresca `.agcia/tasks.toml`).
    Saved(String),
    /// El usuario pulsó el botón de maximizar/restaurar en la cabecera del visor.
    ToggleMaximize,
}

/// Story 47: qué le pasa al visor cuando el archivo que muestra se elimina desde el árbol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gone {
    /// No era su archivo.
    No,
    /// Era su archivo y no hay nada que perder: el espacio de trabajo lo cierra.
    Close,
    /// Era su archivo con cambios sin guardar: sigue abierto, marcado «sin archivo»; no se pierde texto.
    Kept,
}

/// Qué diálogo del editor está abierto.
#[derive(Clone, Debug, PartialEq, Eq)]
enum DialogKind {
    /// El fichero cambió en disco: sobrescribir o recargar.
    Conflict,
    /// Solo lectura. Esc restaura el conflicto o vuelve al editor con la banda.
    Compare {
        conflict: bool,
    },
    /// Finales de línea mezclados: guardar normaliza al dominante.
    MixedEol,
    /// Un carácter no cabe en Windows-1252.
    Unmappable(char),
    /// El fichero no era UTF-8: se editará como Windows-1252.
    Windows1252,
    /// Cambios sin guardar al salir/cerrar.
    Discard(Next),
    Multiple(ClosePlan),
}

struct ActiveDialog {
    view: Entity<DialogView>,
    kind: DialogKind,
    _sub: Subscription,
}

/// Operación de fondo del editor en curso.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Busy {
    No,
    Loading,
    Saving,
}

/// Aviso bajo la cabecera.
struct Notice {
    text: String,
    error: bool,
}

enum CodeMsg {
    Loaded {
        lines: Arc<Vec<String>>,
        spans: Vec<Vec<Span>>,
        language: String,
        truncated: bool,
        total: u64,
        binary: bool,
        read_ms: f64,
        first_ms: f64,
        sha256: String,
    },
    Chunk(Vec<Vec<Span>>),
    Done {
        ms: f64,
    },
    Error(String),
}

enum Status {
    Loading,
    Error(String),
    Ready,
}

pub struct CodeView {
    path: String,
    /// Story 62 (FR-48): decoración git del archivo (la fija `tabs.rs` al componer, desde el árbol de la pestaña).
    git: Option<agm_core::gitmarks::Deco>,
    /// Carpeta del fichero relativa a la raíz del árbol (cabecera, UX §5); la ruta completa si cae fuera de la raíz.
    dir: String,
    status: Status,
    lines: Arc<Vec<String>>,
    /// Spans por línea; solo las `spans.len()` primeras líneas están resaltadas.
    spans: Vec<Vec<Span>>,
    language: String,
    truncated: bool,
    total: u64,
    binary: bool,
    scroll: UniformListScrollHandle,
    /// Story 70 (FR-53): barra de desplazamiento vertical (lectura y edición; el manual la hereda) y aviso de que la
    /// arrastró el usuario (suelta `top_anchor` en el siguiente `render`, igual que la rueda).
    scrollbar: crate::scrollbar::ScrollbarState,
    bar_moved: Rc<Cell<bool>>,
    /// Story 146 (FR-102): barra horizontal (sin ajuste de línea) y el desplazamiento que pide al arrastrarla (se aplica al
    /// pintar: solo cambia `hscroll`).
    hbar: crate::scrollbar::ScrollbarState,
    hbar_to: Rc<Cell<Option<f32>>>,
    /// Línea de referencia del teclado (flechas/AvPág/Inicio/Fin) y desplazamiento horizontal en píxeles.
    cursor: usize,
    hscroll: f32,
    /// Columna más larga (en caracteres): acota el desplazamiento horizontal.
    max_cols: usize,
    focus: FocusHandle,
    cancel: Arc<AtomicBool>,
    opened: Instant,
    log: Arc<dyn Fn(String)>,
    // ----- edición (story 34) -----
    root: Root,
    pool: Arc<HelperPool>,
    gate: InputGate,
    /// Modo edición: el documento vivo (`None` = visor de solo lectura).
    edit: Option<Box<EditState>>,
    completion: Option<completion::Menu>,
    /// Descartar el WM_CHAR de Ctrl+Espacio en Windows.
    completion_space: bool,
    /// Documento leído que espera la confirmación de Windows-1252 antes de entrar en edición.
    staged: Option<Box<EditState>>,
    busy: Busy,
    notice: Option<Notice>,
    dialog: Option<ActiveDialog>,
    /// Acción a continuar cuando un guardado termine bien (diálogo «¿Guardar cambios?»).
    after_save: Option<Next>,
    /// Caja del cuerpo (la fija un `canvas` en cada pintado) y ancho de columna medido (0 = sin medir).
    body_bounds: Rc<Cell<Bounds<Pixels>>>,
    /// Ancho (px) que le da `tabs.rs` al visor (story 57); 0 = sin dato. Decide cómo se compacta la cabecera (D2 de QA 55).
    avail_w: f32,
    cw: f32,
    cw_family: &'static str,
    /// Zoom (px) con el que se midió `cw` (story 105).
    cw_px: u32,
    dragging: bool,
    /// Última posición del puntero durante un arrastre de selección (incluye fuera de `body_bounds`).
    drag_pos: Option<Point<Pixels>>,
    /// Temporizador de auto-scroll mientras se arrastra por encima o por debajo del cuerpo (0 wakeups en reposo).
    autoscroll_active: bool,
    autoscroll_gen: u64,
    /// Si el visor está maximizado sobre el área principal (lo fija `tabs/render.rs`).
    maximized: bool,
    /// Instante de la última entrada de teclado/texto y latencias hasta el pintado (medida de NFR, `ebench`).
    last_input: Rc<Cell<Option<Instant>>>,
    lat_ms: Rc<RefCell<Vec<f64>>>,
    /// Coste de CPU del fotograma del editor (de `render` al final del pintado del lienzo) en los fotogramas causados por una tecla.
    frame_ms: Rc<RefCell<Vec<f64>>>,
    render_t0: Rc<Cell<Option<Instant>>>,
    /// El usuario ya confirmó normalizar los finales de línea mezclados (vale hasta guardar).
    confirm_eol: bool,
    /// FR-38: al terminar de leer, el visor pasa solo a edición (se apaga si el usuario elige «Solo lectura» o si no es editable).
    auto_edit: bool,
    /// Story 111: solo lectura de por vida (el log de diagnóstico): nunca entra en edición.
    read_only: bool,
    /// Story 58 (FR-43 b): ajuste de línea de este archivo (`Alt+Z` lo conmuta) y, en el visor de solo lectura, sus filas
    /// visuales (en edición viven en `EditState::wrap`).
    wrap_on: bool,
    vwrap: Option<WrapMap>,
    /// Línea lógica que se veía arriba en el último fotograma coherente y la «clave» (editando, columnas) de ese
    /// fotograma: al cambiar de modo (visor <-> edición) o conmutar el ajuste no hay mapa anterior con el que traducir
    /// el desplazamiento en píxeles, y se usa esta pista para conservar la línea superior.
    top_hint: usize,
    hint_key: (bool, Option<usize>),
    /// Línea lógica que el usuario ve arriba, fijada por la última subida a lo alto (`pin_top`). GPUI aplica el
    /// `scroll_to_item` pedido varios renders después, así que leer el `offset` de la lista en mitad de un arrastre del
    /// divisor da una posición atrasada y acumula deriva: mientras haya ancla manda ella. Se suelta (`None`) cuando el
    /// usuario desplaza (rueda, teclado, cursor) y el `offset` vuelve a ser la verdad.
    top_anchor: Option<usize>,
    /// Se acaba de pedir una subida a lo alto: un fotograma más para que GPUI la aplique al pintar.
    pin_dirty: bool,
    /// S87: apertura hecha a propósito por el usuario (clic/Intro/paleta). Al restaurar el layout es `false`: nada roba el foco.
    focus_on_open: bool,
    /// Story 67 (FR-49): vista de documento embebido de solo lectura (el manual de usuario): no es un archivo del disco, no se
    /// edita ni se relee; el valor es el título que se pinta en la cabecera.
    static_title: Option<&'static str>,
    /// Story 99 (S278): generación del tema con la que se calcularon `spans`; si cambia, se rehacen al pintar.
    theme_gen: u64,
    // ----- story 68 (FR-50): recarga cuando otro programa cambia el archivo -----
    /// Identificador en el hub de archivos abiertos de la pestaña y el hub (`None` en pruebas sin árbol).
    owner: u64,
    hub: Option<FileWatchHub>,
    /// Último contenido de disco que el visor leyó o guardó y el tope con el que se leyó (el hash solo es comparable con él).
    disk: Option<DiskStamp>,
    disk_cap: u64,
    ext: ExtState,
    /// Versión vista en «Comparar». Viaja con la ranura aunque se cancele el diálogo.
    reviewed_sha: Option<String>,
    /// Hash de la versión de disco que el usuario descartó con «Mantener los míos».
    ignored: Option<String>,
    deb: Debounce,
    timer_armed: bool,
    /// Hay una comprobación de fondo en curso (una sola a la vez) y otra pendiente al terminar.
    probing: bool,
    again: bool,
    ext_errs: u8,
    /// Se descartan las lecturas de otra ruta (renombrado).
    reload_gen: u64,
    /// QA 68: se incrementa con cada guardado propio; invalida las comprobaciones de fondo en vuelo.
    disk_gen: u64,
    /// Línea superior a recuperar cuando el visor de solo lectura termine de releer.
    keep_top: Option<usize>,
    /// Posición ANTES de la última recarga automática: (línea, columna, línea superior, cursor y línea superior resultantes).
    reload_memo: Option<(usize, usize, usize, usize, usize)>,
    /// El visor tenía el foco (con la ventana activa) en el último pintado: la comprobación única va al ganarlo.
    focus_seen: Cell<bool>,
    /// Story 74 (FR-55/56): modo imagen (`Some`) o texto (`None`): el cuerpo es la imagen y nunca hay edición.
    img: Option<image::ImagePane>,
    /// Story 130 (FR-95): banda de buscar/reemplazar/ir a línea y última búsqueda.
    find: findbar::Find,
    // ----- story 80 (FR-67, S200): abrir en una posición -----
    /// Posición (línea, columna; 1-based) a aplicar UNA vez cuando llegue `Loaded` (apertura desde un enlace).
    pending_goto: Option<(u32, u32)>,
    /// Story 140: longitud (en caracteres) de la coincidencia que el próximo `goto` debe dejar seleccionada.
    mark_len: Option<usize>,
    /// Columna (0-based) pedida por `goto`: la usa el editor al instalarse (el visor solo conoce la línea).
    goto_col: Option<usize>,
    /// Centrar el cursor cuando el editor se instale (el `goto` se pidió en el visor de solo lectura).
    pending_center: bool,
    /// Abierto desde un enlace: un fallo de lectura se avisa con `CodeEvent::LoadFailed`.
    announce_fail: bool,
    // ----- story 136 (FR-97, S313): varios archivos en un mismo `CodeView` -----
    /// Ranuras de archivo (lista, activo, historial de posiciones y cerrados); la activa es el estado de arriba.
    files: OpenFiles,
    /// Ranuras inactivas: con `EditState` conservado (cursores, selección, deshacer) o «frías» (se vuelven a leer).
    parked: HashMap<String, filebar::Parked>,
    /// Sube en cada cambio de ranura: las tareas de fondo lanzadas para otro archivo descartan su resultado.
    epoch: u64,
    /// Raíz y hub de la pestaña de proyecto (los archivos de otra raíz no se persisten ni se vigilan).
    home: Option<filebar::Home>,
    /// Story 142 (FR-98): marcas de diff contra `HEAD` y «Ver cambios» (por ranura).
    diff: diffmarks::DiffState,
    /// Story 144 (FR-99): panel de vista previa de Markdown (de la vista, no de la ranura).
    preview: Option<mdpreview::Preview>,
}

impl EventEmitter<CodeEvent> for CodeView {}

impl CodeView {
    /// FR-38: abre en edición en cuanto el visor terminó de leer; si no es editable queda en solo lectura con su motivo.
    fn auto_edit_on_ready(&mut self, cx: &mut Context<Self>) {
        if !self.auto_edit || self.edit.is_some() || self.binary {
            return; // binario: el cuerpo ya explica el motivo
        }
        if self.truncated {
            self.auto_edit = false;
            self.set_notice(
                format!(
                    "solo lectura: el archivo supera {} MiB",
                    viewer::MAX_BYTES / (1024 * 1024)
                ),
                false,
                cx,
            );
            return;
        }
        self.begin_edit(cx);
    }

    /// Story 111: fija el visor en solo lectura (sin edición automática ni `Ctrl+E`).
    pub fn set_read_only(&mut self) {
        self.read_only = true;
        self.auto_edit = false;
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        path: String,
        root: Root,
        pool: Arc<HelperPool>,
        log: Arc<dyn Fn(String)>,
        gate: InputGate,
        focus_on_open: bool,
        hub: Option<FileWatchHub>,
        cx: &mut Context<Self>,
    ) -> Self {
        // La textura de la imagen sale del atlas al soltarse el visor (cerrar, vista previa sustituida).
        cx.on_release(|this: &mut CodeView, cx: &mut App| this.image_release(cx))
            .detach();
        Self::blank(path, root, pool, log, gate, focus_on_open, hub, cx)
    }

    /// Estado de un archivo recién abierto (arranca su lectura). También lo usa el cambio de ranura (`filebar`).
    #[allow(clippy::too_many_arguments)]
    fn blank(
        path: String,
        root: Root,
        pool: Arc<HelperPool>,
        log: Arc<dyn Fn(String)>,
        gate: InputGate,
        focus_on_open: bool,
        hub: Option<FileWatchHub>,
        cx: &mut Context<Self>,
    ) -> Self {
        let root_path = root.path().to_string();
        let cancel = Arc::new(AtomicBool::new(false));
        // Story 74: png/jpg/gif/webp/bmp/ico/svg ⇒ modo imagen (la carga arranca en el primer pintado); el resto, texto.
        let img = agm_core::imgview::kind_of(&path).map(|k| image::ImagePane::new(k, cx));
        if img.is_none() {
            Self::start_worker(&path, &root, &pool, &cancel, cx);
        }
        (log)(format!("visor: abriendo {path}"));
        let dir = header_dir(&path, root_path);
        let path_for_wrap = path.clone();
        let path_for_files = path.clone();
        let owner = extwatch::next_owner();
        if let Some(h) = &hub {
            h.set(owner, Some(&path)); // Story 68: el hub deja pasar los eventos de este archivo
        }
        CodeView {
            path,
            git: None,
            dir,
            status: Status::Loading,
            lines: Arc::new(Vec::new()),
            spans: Vec::new(),
            language: String::new(),
            truncated: false,
            total: 0,
            binary: false,
            scroll: UniformListScrollHandle::new(),
            scrollbar: crate::scrollbar::ScrollbarState::new(cx),
            bar_moved: Rc::new(Cell::new(false)),
            hbar: crate::scrollbar::ScrollbarState::new(cx),
            hbar_to: Rc::new(Cell::new(None)),
            cursor: 0,
            hscroll: 0.,
            max_cols: 0,
            focus: cx.focus_handle(),
            cancel,
            opened: Instant::now(),
            log,
            root,
            pool,
            gate,
            edit: None,
            completion: None,
            completion_space: false,
            staged: None,
            busy: Busy::No,
            notice: None,
            dialog: None,
            after_save: None,
            body_bounds: Rc::new(Cell::new(Bounds::default())),
            avail_w: 0.,
            cw: 0.,
            cw_family: "",
            cw_px: 0,
            dragging: false,
            drag_pos: None,
            autoscroll_active: false,
            autoscroll_gen: 0,
            maximized: false,
            last_input: Rc::new(Cell::new(None)),
            lat_ms: Rc::new(RefCell::new(Vec::new())),
            frame_ms: Rc::new(RefCell::new(Vec::new())),
            render_t0: Rc::new(Cell::new(None)),
            confirm_eol: false,
            read_only: false,
            auto_edit: img.is_none(), // una imagen nunca entra en edición (story 55, S147)
            focus_on_open,
            wrap_on: wrap::wraps_by_default(&path_for_wrap, wrap_code_pref()),
            vwrap: None,
            top_hint: 0,
            hint_key: (false, None),
            top_anchor: None,
            pin_dirty: false,
            static_title: None,
            theme_gen: agm_theme::generation(),
            owner,
            hub,
            disk: None,
            disk_cap: viewer::MAX_BYTES,
            ext: ExtState::Clean,
            reviewed_sha: None,
            ignored: None,
            deb: Debounce::default(),
            timer_armed: false,
            probing: false,
            again: false,
            ext_errs: 0,
            reload_gen: 0,
            disk_gen: 0,
            keep_top: None,
            reload_memo: None,
            focus_seen: Cell::new(false),
            img,
            find: findbar::Find::default(),
            pending_goto: None,
            mark_len: None,
            goto_col: None,
            pending_center: false,
            announce_fail: false,
            files: {
                let mut f = OpenFiles::new();
                f.open(&path_for_files);
                f
            },
            parked: HashMap::new(),
            epoch: 0,
            home: None,
            diff: Default::default(),
            preview: None,
        }
    }

    /// Lanza el hilo de lectura/resaltado del visor y la tarea que recoge sus mensajes.
    fn start_worker(
        path: &str,
        root: &Root,
        pool: &Arc<HelperPool>,
        cancel: &Arc<AtomicBool>,
        cx: &mut Context<Self>,
    ) {
        let (ntx, mut nrx) = futures::channel::mpsc::unbounded::<()>();
        let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let _ = ntx.unbounded_send(());
        });
        let (tx, rx) = channel::<CodeMsg>();
        let (p2, c2, root, pool) = (path.to_string(), cancel.clone(), root.clone(), pool.clone());
        let c3 = cancel.clone();
        std::thread::spawn(move || worker(&root, &p2, &pool, &tx, &notify, &c2));
        let rx = Arc::new(std::sync::Mutex::new(rx));
        cx.spawn(async move |this, cx| {
            while nrx.next().await.is_some() {
                let rx = rx.clone();
                let c3 = c3.clone();
                let r = this.update(cx, |v, cx| {
                    if c3.load(Ordering::SeqCst) {
                        // lectura cancelada (otro archivo ocupa la ranura, o se relee): sus mensajes ya no valen
                        for _ in rx.lock_ok().try_iter() {}
                    } else {
                        v.drain(&rx.lock_ok(), cx)
                    }
                });
                if r.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Story 99 (S278): tras un cambio de tema, los colores de resaltado ya calculados están obsoletos. Edición: el
    /// resaltador incremental se rehace y recalcula perezosamente al pintar. Documento embebido: se resalta de nuevo (es
    /// pequeño). Archivo en disco: se relanza el worker de lectura/resaltado (la vista actual sigue hasta que llega).
    fn sync_theme(&mut self, cx: &mut Context<Self>) {
        let g = agm_theme::generation();
        if g == self.theme_gen {
            return;
        }
        self.theme_gen = g;
        if let Some(st) = self.edit.as_mut() {
            st.hl.sync_theme();
        } else if self.static_title.is_some() {
            let mut hl =
                viewer::Highlighter::new(&self.path, self.lines.first().map_or("", |l| l.as_str()));
            self.spans = self.lines.iter().map(|l| hl.line(l)).collect();
        } else if matches!(self.status, Status::Ready) && !self.is_image() {
            self.restart_viewer(cx);
        }
    }

    /// Relee el visor de solo lectura (tras salir de edición o recargar): el texto en pantalla debe ser el del disco.
    fn restart_viewer(&mut self, cx: &mut Context<Self>) {
        self.cancel.store(true, Ordering::SeqCst);
        self.cancel = Arc::new(AtomicBool::new(false));
        self.opened = Instant::now();
        Self::start_worker(&self.path, &self.root, &self.pool, &self.cancel, cx);
    }

    fn drain(&mut self, rx: &Receiver<CodeMsg>, cx: &mut Context<Self>) {
        for m in rx.try_iter() {
            match m {
                CodeMsg::Loaded {
                    lines,
                    spans,
                    language,
                    truncated,
                    total,
                    binary,
                    read_ms,
                    first_ms,
                    sha256,
                } => {
                    (self.log)(format!(
                        "visor: {} {} ({} lineas, {} KB{}{}); lectura {read_ms:.1} ms, primer resaltado {first_ms:.1} ms; listo para pintar a los {:.1} ms de abrir",
                        self.path,
                        language,
                        lines.len(),
                        total / 1024,
                        if truncated { ", truncado" } else { "" },
                        if binary { ", binario" } else { "" },
                        self.opened.elapsed().as_secs_f64() * 1000.
                    ));
                    self.max_cols = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
                    self.lines = lines;
                    self.vwrap = None;
                    self.spans = spans;
                    self.language = language;
                    self.truncated = truncated;
                    self.total = total;
                    self.binary = binary;
                    self.status = Status::Ready;
                    if self.edit.is_none() {
                        // Story 68: sello de lo que se ve (visor de solo lectura); en edición lo fija el documento
                        self.disk = Some(DiskStamp::of_sha(&sha256, total));
                        self.disk_cap = viewer::MAX_BYTES;
                    }
                    self.restore_view_top();
                    // Story 80 (S200): la posición pedida por un enlace se aplica una sola vez, a esta carga (no a otra posterior)
                    if let Some((l, c)) = self.pending_goto.take() {
                        self.goto(l, c, cx);
                    }
                    self.auto_edit_on_ready(cx);
                    self.ext_resume(cx);
                }
                CodeMsg::Chunk(c) => self.spans.extend(c),
                CodeMsg::Done { ms } => (self.log)(format!(
                    "visor: resaltado completo en {ms:.0} ms ({} lineas)",
                    self.lines.len()
                )),
                CodeMsg::Error(e) => {
                    // Rutas enormes: se recorta el mensaje (cabecera y log).
                    let e = if e.chars().count() > 300 {
                        format!("{}…", e.chars().take(300).collect::<String>())
                    } else {
                        e
                    };
                    (self.log)(format!("visor: error: {e}"));
                    if self.announce_fail {
                        cx.emit(CodeEvent::LoadFailed(self.path.clone()));
                    }
                    self.status = Status::Error(e);
                }
            }
        }
        cx.notify();
    }
}

/// Carpeta del fichero para la cabecera: relativa a la raíz del árbol si el fichero cuelga de ella; si no, la carpeta
/// completa. Vacía si el fichero está en la propia raíz.
/// Story 80: (línea, columna) 0-based a partir de la pedida (1-based; 0 cuenta como 1), acotada al final del archivo
/// (`n_lines` líneas) y al final de la línea (`line_len`).
pub(crate) fn clamp_goto(
    n_lines: usize,
    line_len: impl Fn(usize) -> usize,
    line: u32,
    col: u32,
) -> (usize, usize) {
    let l = (line.max(1) as usize - 1).min(n_lines.saturating_sub(1));
    let c = (col.max(1) as usize - 1).min(line_len(l));
    (l, c)
}

/// ¿Mismo sistema de archivos? (`Wsl` de la misma distro, o `Local`): la ruta de la raíz solo sirve para la cabecera.
fn same_fs(a: &Root, b: &Root) -> bool {
    match (a, b) {
        (Root::Wsl { distro: x, .. }, Root::Wsl { distro: y, .. }) => x == y,
        (Root::Local { .. }, Root::Local { .. }) => true,
        _ => false,
    }
}

fn header_dir(path: &str, root: String) -> String {
    let norm = |s: &str| s.replace('\\', "/");
    let (p, r) = (norm(path), norm(&root));
    let parent = p.rsplit_once('/').map_or("", |(d, _)| d).to_string();
    let r = r.trim_end_matches('/');
    match parent.strip_prefix(r) {
        Some(rest) if !r.is_empty() && (rest.is_empty() || rest.starts_with('/')) => {
            rest.trim_start_matches('/').to_string()
        }
        _ => parent,
    }
}

/// Salto de las flechas/AvPág (líneas) y del desplazamiento horizontal (columnas).
const PAGE_LINES: usize = 30;
const H_STEP_COLS: usize = 5;
/// Mínimo de columnas del ajuste (con ventanas minúsculas no se parte carácter a carácter).
const MIN_WRAP_COLS: usize = 8;
/// Tolerancia del cociente desplazamiento/alto de fila (evita que 311,0 salga 310,999 y se lea la fila de arriba).
const TOP_EPS: f32 = 0.01;

/// Tamaño del texto del visor/editor: el zoom (story 105; 13 px por defecto = `text.base.size`).
pub(super) fn body_size() -> f32 {
    crate::zoom::size() as f32
}

/// Alto de línea del visor/editor: `text.base.line` (20 a 13 px) escalado con el zoom.
pub(super) fn body_line() -> f32 {
    crate::zoom::line(agm_theme::active().text.base.line)
}

/// Estilo del número de línea: `text.sm` (12/18 a 13 px de cuerpo) escalado con el zoom.
pub(super) fn gutter_style() -> agm_theme::TextStyle {
    let sm = agm_theme::active().text.sm;
    agm_theme::TextStyle {
        size: crate::zoom::scaled(sm.size),
        line: crate::zoom::line(sm.line),
        ..sm
    }
}

/// Ancho aproximado de una columna del texto del visor: avance de la familia mono por el tamaño del cuerpo.
fn col_w() -> f32 {
    body_size() * agm_theme::active().fonts.mono_advance
}

impl CodeView {
    /// Desplazamiento horizontal máximo (0 con ajuste de línea o si todo cabe). Es el mismo que usa la barra (story 146).
    fn max_hscroll(&self) -> f32 {
        if self.wrap_on {
            return 0.; // con ajuste de línea no hay desplazamiento horizontal
        }
        hscroll_metrics(self.longest_line(), self.cell_w(), self.text_view_w(), 0.)
            .map_or(0., |m| m.max_offset())
    }

    /// Columnas de la línea más larga (editor: la del documento vivo; visor: la leída).
    fn longest_line(&self) -> usize {
        self.edit.as_ref().map_or(self.max_cols, |e| e.max_cols)
    }

    fn cell_w(&self) -> f32 {
        if self.cw > 0. {
            self.cw
        } else {
            col_w()
        }
    }

    /// Ancho (px) de la zona de texto: caja del cuerpo del editor (ya sin el panel de vista previa) o, sin pintar aún,
    /// el ancho que da `tabs.rs` (la mitad con la vista previa abierta), menos el aire izquierdo y el margen de números.
    fn text_view_w(&self) -> f32 {
        let t = agm_theme::active();
        let mut w = f32::from(self.body_bounds.get().size.width);
        if w <= 0. {
            w = if self.preview_mode() == mdpreview::Mode::Split {
                self.avail_w / 2.
            } else {
                self.avail_w
            };
        }
        w - t.space.s3 - self.metrics().0
    }

    /// Aplica lo que pidió la barra horizontal y acota el desplazamiento (el ancho o el texto pueden haber cambiado).
    fn settle_hscroll(&mut self) {
        if let Some(o) = self.hbar_to.take() {
            self.hscroll = o;
        }
        self.hscroll = self.hscroll.clamp(0., self.max_hscroll());
    }

    /// Teclado básico del visor: flechas, AvPág/RePág, Inicio/Fin (Ctrl+Inicio/Fin = principio/final del archivo).
    /// Devuelve `true` si la tecla se atendió.
    fn nav_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let m = &ev.keystroke.modifiers;
        if m.alt
            || m.platform
            || (m.control && !matches!(ev.keystroke.key.as_str(), "home" | "end"))
        {
            return false;
        }
        let n = self.lines.len();
        if n == 0 {
            return false;
        }
        let last = n - 1;
        let cur = self.cursor.min(last);
        match ev.keystroke.key.as_str() {
            "down" => self.cursor = (cur + 1).min(last),
            "up" => self.cursor = cur.saturating_sub(1),
            "pagedown" => self.cursor = (cur + PAGE_LINES).min(last),
            "pageup" => self.cursor = cur.saturating_sub(PAGE_LINES),
            "home" if m.control => {
                self.cursor = 0;
                self.hscroll = 0.;
            }
            "end" if m.control => self.cursor = last,
            "home" => self.hscroll = 0.,
            "end" => self.hscroll = self.max_hscroll(),
            "left" => self.hscroll = (self.hscroll - H_STEP_COLS as f32 * col_w()).max(0.),
            "right" => {
                self.hscroll = (self.hscroll + H_STEP_COLS as f32 * col_w()).min(self.max_hscroll())
            }
            _ => return false,
        }
        self.top_anchor = None;
        self.scroll
            .scroll_to_item(self.vrow_of_line(self.cursor), ScrollStrategy::Nearest);
        cx.notify();
        true
    }
}

/// Preferencia global `wrap_default_code` de `config.toml`: ajuste por defecto también en código. Se lee del disco la primera
/// vez y «Ajustes» (story 104) la cambia en caliente: rige para los archivos que se abran después.
static WRAP_PREF: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(WRAP_UNSET);
const WRAP_UNSET: u8 = 2;

fn wrap_code_pref() -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    match WRAP_PREF.load(Relaxed) {
        WRAP_UNSET => {
            let v = agm_core::state::state_dir()
                .map(|d| agm_core::state::load_config(&d))
                .and_then(|c| c.wrap_default_code)
                .unwrap_or(false);
            // si «Ajustes» fijó el valor entre medias, gana el suyo
            let _ = WRAP_PREF.compare_exchange(WRAP_UNSET, u8::from(v), Relaxed, Relaxed);
            WRAP_PREF.load(Relaxed) == 1
        }
        v => v == 1,
    }
}

/// Fija la preferencia en caliente (story 104).
pub(crate) fn set_wrap_code_pref(on: bool) {
    WRAP_PREF.store(u8::from(on), std::sync::atomic::Ordering::Relaxed);
}

impl CodeView {
    /// Columnas útiles del texto con el ajuste activo (`None` = sin ajuste o aún sin ancho). Se deriva del ancho que
    /// `tabs.rs` le da al visor (`avail_w`, exacto y anterior al pintado: se reajusta en el mismo fotograma que el
    /// divisor) y, sin él, de la caja medida en el último pintado.
    pub(super) fn wrap_cols(&self) -> Option<usize> {
        if !self.wrap_on {
            return None;
        }
        let t = agm_theme::active();
        let w = if self.avail_w > 0. {
            self.avail_w
        } else {
            f32::from(self.body_bounds.get().size.width)
        };
        if w <= 0. {
            return None;
        }
        let w = if self.preview_mode() == mdpreview::Mode::Split && self.avail_w > 0. {
            w / 2.
        } else {
            w
        };
        let (gutter, _) = self.metrics();
        let cw = if self.cw > 0. { self.cw } else { col_w() };
        let view_w = w - t.space.s3 - gutter - t.borders.marker;
        Some(((view_w / cw).floor().max(0.) as usize).max(MIN_WRAP_COLS))
    }

    /// Fila visual que ocupa el inicio de la línea lógica `line` (la propia línea sin ajuste).
    fn vrow_of_line(&self, line: usize) -> usize {
        match (&self.edit, &self.vwrap) {
            (Some(st), _) => st.wrap.as_ref().map_or(line, |w| w.first_row(line)),
            (None, Some(w)) => w.first_row(line),
            _ => line,
        }
    }

    fn active_wrap(&self) -> Option<&WrapMap> {
        self.edit
            .as_ref()
            .map_or(self.vwrap.as_ref(), |st| st.wrap.as_ref())
    }

    fn wrap_key(&self) -> (bool, Option<usize>) {
        (self.edit.is_some(), self.active_wrap().map(|w| w.cols()))
    }

    /// Línea lógica de la fila `row` con el mapa activo (la propia fila sin ajuste).
    pub(super) fn line_at_row(&self, row: usize) -> usize {
        self.active_wrap().map_or(row, |w| w.locate(row).0)
    }

    /// Fila visual de la primera fila (entera o parcial) que se ve arriba.
    fn top_row(&self) -> usize {
        let (_, line_h) = self.metrics();
        (-f32::from(self.scroll.0.borrow().base_handle.offset().y) / line_h + TOP_EPS).max(0.)
            as usize
    }

    /// Línea lógica que debe quedar arriba al reajustar: la pedida y aún pendiente, o la que dé el mapa anterior, o la pista.
    pub(super) fn anchor_line(&self, from_map: Option<usize>) -> usize {
        self.top_anchor.or(from_map).unwrap_or(self.top_hint)
    }

    /// Sube la línea `line` a lo alto de la lista (fila `row`) y la recuerda hasta que el desplazamiento se aplique.
    pub(super) fn pin_top(&mut self, line: usize, row: usize) {
        self.scroll.scroll_to_item(row, ScrollStrategy::Top);
        self.top_anchor = Some(line);
        self.pin_dirty = true;
    }

    /// Deja el ajuste del visor de solo lectura al día; si cambió el ancho (divisor, ventana) o se conmutó, conserva
    /// la línea lógica que se veía arriba.
    fn sync_view_wrap(&mut self) {
        let cols = self.wrap_cols();
        let n = self.lines.len();
        let old = self.vwrap.as_ref().map(|w| w.cols());
        let ok = match (&self.vwrap, cols) {
            (Some(w), Some(c)) => w.cols() == c.max(1) && w.lines() == n,
            (None, None) => true,
            _ => false,
        };
        if ok {
            return;
        }
        let top_line = self.anchor_line(self.vwrap.as_ref().map(|w| w.locate(self.top_row()).0));
        let lines = self.lines.clone();
        self.vwrap =
            cols.map(|c| WrapMap::new(c, n, &|i| lines[i].chars().count(), &|i| lines[i].clone()));
        if old != self.vwrap.as_ref().map(|w| w.cols()) {
            self.pin_top(top_line, self.vrow_of_line(top_line));
        }
    }

    /// `Alt+Z`: conmuta el ajuste de línea de este archivo. Cursor, selección y línea superior se conservan.
    pub(super) fn toggle_wrap(&mut self, cx: &mut Context<Self>) {
        self.wrap_on = !self.wrap_on;
        self.hscroll = 0.;
        (self.log)(format!(
            "editor: ajuste de línea {} en {}",
            if self.wrap_on {
                "activado"
            } else {
                "desactivado"
            },
            self.path
        ));
        if self.edit.is_some() {
            self.sync_edit_wrap(); // conserva la línea lógica de arriba; cursor y selección son posiciones del documento
        }
        cx.notify();
    }
}

impl Drop for CodeView {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
        if let Some(h) = &self.hub {
            h.set(self.owner, None);
        }
    }
}

/// Hilo de apertura: lee, trocea, resalta las primeras líneas, publica `Loaded` y sigue con el resto por tandas.
fn worker(
    root: &Root,
    path: &str,
    pool: &HelperPool,
    tx: &std::sync::mpsc::Sender<CodeMsg>,
    notify: &Arc<dyn Fn() + Send + Sync>,
    cancel: &AtomicBool,
) {
    let send = |m: CodeMsg| {
        let ok = tx.send(m).is_ok();
        if ok {
            notify();
        }
        ok
    };
    let t0 = Instant::now();
    let loaded = match viewer::load(root, path, pool) {
        Ok(l) => l,
        Err(e) => {
            send(CodeMsg::Error(e));
            return;
        }
    };
    let read_ms = t0.elapsed().as_secs_f64() * 1000.;
    if loaded.binary {
        send(CodeMsg::Loaded {
            lines: Arc::new(Vec::new()),
            spans: Vec::new(),
            language: String::new(),
            truncated: loaded.truncated,
            total: loaded.total,
            binary: true,
            read_ms,
            first_ms: 0.,
            sha256: loaded.sha256.clone(),
        });
        return;
    }
    let lines = Arc::new(viewer::split_lines(&loaded.text));
    drop(loaded.text);
    let t1 = Instant::now();
    let mut hl = viewer::Highlighter::new(path, lines.first().map_or("", |s| s.as_str()));
    let first: Vec<Vec<Span>> = lines.iter().take(FIRST_CHUNK).map(|l| hl.line(l)).collect();
    let first_ms = t1.elapsed().as_secs_f64() * 1000.;
    let mut done = first.len();
    if !send(CodeMsg::Loaded {
        lines: lines.clone(),
        spans: first,
        language: hl.language.clone(),
        truncated: loaded.truncated,
        total: loaded.total,
        binary: false,
        read_ms,
        first_ms,
        sha256: loaded.sha256.clone(),
    }) {
        return;
    }
    while done < lines.len() {
        if cancel.load(Ordering::SeqCst) {
            return;
        }
        let end = (done + CHUNK).min(lines.len());
        let c: Vec<Vec<Span>> = lines[done..end].iter().map(|l| hl.line(l)).collect();
        done = end;
        if !send(CodeMsg::Chunk(c)) {
            return;
        }
    }
    send(CodeMsg::Done {
        ms: t1.elapsed().as_secs_f64() * 1000.,
    });
}

impl CodeView {
    /// Ancho que ocupa el visor (lo fija `tabs.rs` al componer el cuerpo, antes de pintar).
    pub fn set_avail_w(&mut self, w: f32) {
        self.avail_w = w;
    }

    /// Si el visor ocupa el 100 % del área principal (oculta terminales; lo fija `tabs.rs`).
    pub(crate) fn set_maximized(&mut self, on: bool) {
        self.maximized = on;
    }

    pub(crate) fn android_location(&self) -> Result<agm_mobile::source::Location, String> {
        let row = self
            .edit
            .as_ref()
            .map_or(self.cursor, |e| e.line_col(e.cursor).0);
        let header = (0..=row).map(|i| {
            let line = if let Some(edit) = &self.edit {
                edit.doc.line(i)
            } else {
                self.lines.get(i).cloned()
            };
            line.unwrap_or_default()
        });
        agm_mobile::source::location(&self.path, (row + 1) as u32, self.is_dirty(), header)
    }

    /// Ruta completa del archivo abierto.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Story 156: texto seleccionado en el editor (varias selecciones unidas por saltos de línea); `None` sin selección.
    pub fn selection_text(&self) -> Option<String> {
        self.edit
            .as_ref()
            .filter(|e| e.has_any_sel())
            .map(|e| e.selected_texts())
            .filter(|t| !t.is_empty())
    }

    /// Story 80: ¿este visor muestra `full` leído desde `root`? (la raíz de un destino fuera del proyecto no lleva ruta).
    pub fn shows(&self, root: &Root, full: &str) -> bool {
        self.static_title.is_none() && self.path == full && same_fs(&self.root, root)
    }

    /// Story 80: marca el visor como abierto desde un enlace de la terminal: aplica `goto` al cargar y avisa si no se puede leer.
    pub fn open_from_link(&mut self, goto: Option<(u32, u32)>) {
        self.pending_goto = goto;
        self.announce_fail = true;
    }

    /// Story 140 (FR-96): el próximo `goto` (también el diferido hasta que cargue el archivo o entre en edición) deja
    /// seleccionados `len` caracteres desde la posición pedida (la coincidencia de un resultado de búsqueda).
    pub fn mark_next_goto(&mut self, len: u32) {
        self.mark_len = (len > 0).then_some(len as usize);
    }

    /// Story 80 (FR-67, S200): lleva el cursor a (`line`, `col`), 1-based, acotado al final del archivo y de la línea, y lo
    /// centra. Antes de que el archivo cargue, queda como `pending_goto`. Con el editor activo mueve su cursor (el búfer
    /// sin guardar no se toca); en el visor de solo lectura fija la línea de referencia y la columna para cuando entre en edición.
    pub fn goto(&mut self, line: u32, col: u32, cx: &mut Context<Self>) {
        if self.is_image() || self.static_title.is_some() {
            return;
        }
        if !matches!(self.status, Status::Ready) {
            self.pending_goto = Some((line, col));
            return;
        }
        let (l, c) = match &self.edit {
            Some(st) => clamp_goto(st.doc.len_lines(), |i| st.doc.line_len(i), line, col),
            None => clamp_goto(
                self.lines.len(),
                |i| self.lines.get(i).map_or(0, |s| s.chars().count()),
                line,
                col,
            ),
        };
        self.top_anchor = None;
        if let Some(st) = self.edit.as_mut() {
            let at = st.doc.line_to_char(l) + c;
            st.set_cursor(at, false);
            if let Some(n) = self.mark_len.take() {
                let end = st.doc.line_to_char(l) + (c + n).min(st.doc.line_len(l));
                // coincidencia marcada con el cursor al INICIO (ancla al final): el cursor queda en `línea:col` como pide
                // FR-67 y Atrás vuelve a la partida sin un paso extra (el historial apunta la llegada en `línea:col`)
                st.set_cursor(end, false);
                st.set_cursor(at, true);
            }
            self.reveal_cursor(cx);
            self.center_cursor();
        } else {
            self.cursor = l;
            self.goto_col = Some(c);
            self.pending_center = true;
            self.scroll
                .scroll_to_item(self.vrow_of_line(l), ScrollStrategy::Center);
        }
        cx.notify();
    }

    /// Centra verticalmente la fila del cursor del editor (tras `reveal_cursor`, que solo la hace visible).
    fn center_cursor(&mut self) {
        let Some(st) = self.edit.as_ref() else { return };
        let row = st
            .cursor_visual()
            .map_or_else(|| st.line_col(st.cursor).0, |(r, _)| r);
        self.scroll.scroll_to_item(row, ScrollStrategy::Center);
    }

    /// Story 62: decoración git del archivo abierto (se llama al componer; sin notificar: es parte del mismo render).
    pub fn set_git(&mut self, d: Option<agm_core::gitmarks::Deco>) {
        self.git = d;
    }
}

/// Fuente de la barra del visor/editor (story 70, FR-53): la `uniform_list` ya itera filas VISUALES del `WrapMap`, así
/// que el contenido cuenta las líneas envueltas sin cálculo extra. Arrastrar solo mueve el `offset` de la lista (ni
/// cursor, ni selección, ni foco), descarta una subida a lo alto aún pendiente y avisa para soltar `top_anchor`.
struct CodeScroll {
    list: UniformListScrollHandle,
    moved: Rc<Cell<bool>>,
}

/// Columnas de aire tras la línea más larga: el cursor al final de ella cabe (`reveal_cursor` deja 3).
const H_MARGIN_COLS: usize = 3;

/// Story 146 (FR-102): métricas de la barra horizontal. Contenido = línea más larga (más el margen) en píxeles; ventana =
/// zona de texto; `None` si no hay ancho que medir. `offset` se acota a `0..=max`.
pub(crate) fn hscroll_metrics(
    max_cols: usize,
    cw: f32,
    view_w: f32,
    offset: f32,
) -> Option<agm_core::scrollbar::Metrics> {
    if !(cw > 0. && view_w > 0.) {
        return None;
    }
    let content = (max_cols + H_MARGIN_COLS) as f32 * cw;
    let m = agm_core::scrollbar::Metrics {
        content,
        viewport: view_w,
        offset: 0.,
    };
    Some(agm_core::scrollbar::Metrics {
        offset: offset.clamp(0., m.max_offset()),
        ..m
    })
}

/// Fuente de la barra horizontal: métricas instantáneas del fotograma; arrastrar o pulsar el carril solo deja anotado el
/// nuevo `hscroll` (ni cursor, ni selección, ni desplazamiento vertical).
struct HScroll {
    m: Option<agm_core::scrollbar::Metrics>,
    to: Rc<Cell<Option<f32>>>,
}

impl crate::scrollbar::ScrollSource for HScroll {
    fn metrics(&self, axis: Axis) -> Option<agm_core::scrollbar::Metrics> {
        if axis == Axis::Horizontal {
            self.m
        } else {
            None
        }
    }
    fn scroll_to(&self, axis: Axis, offset: f32) {
        if axis == Axis::Horizontal {
            self.to.set(Some(offset));
        }
    }
}

impl crate::scrollbar::ScrollSource for CodeScroll {
    fn metrics(&self, axis: Axis) -> Option<agm_core::scrollbar::Metrics> {
        crate::scrollbar::ScrollSource::metrics(&self.list, axis)
    }
    fn scroll_to(&self, axis: Axis, offset: f32) {
        self.list.0.borrow_mut().deferred_scroll_to_item = None;
        crate::scrollbar::ScrollSource::scroll_to(&self.list, axis, offset);
        self.moved.set(true);
    }
}

impl CodeView {
    /// Barra de la lista de líneas (último hijo de un contenedor `relative()` que envuelve solo la lista).
    pub(super) fn scrollbar(&self) -> crate::scrollbar::ScrollbarElement {
        crate::scrollbar::scrollbar(
            &self.scrollbar,
            CodeScroll {
                list: self.scroll.clone(),
                moved: self.bar_moved.clone(),
            },
            Axis::Vertical,
        )
    }

    /// Story 146: barra horizontal (mismo contenedor que la vertical). Sin pintar, o con ajuste de línea, no hay métricas
    /// y el elemento no pinta ni captura nada.
    pub(super) fn hscrollbar(&self) -> crate::scrollbar::ScrollbarElement {
        let m = if self.wrap_on {
            None
        } else {
            hscroll_metrics(
                self.longest_line(),
                self.cell_w(),
                self.text_view_w(),
                self.hscroll,
            )
        };
        crate::scrollbar::scrollbar(
            &self.hbar,
            HScroll {
                m,
                to: self.hbar_to.clone(),
            },
            Axis::Horizontal,
        )
    }
}

/// Qué cabe en la cabecera según el ancho del visor (story 57, D2 de QA 55): al ancho mínimo (240 px, S90) «Guardar» y
/// «×» siguen visibles y clicables. Se abrevia «● modificado» a «●», se oculta «Solo lectura» y, por debajo de 360 px,
/// el resumen de metadatos; el nombre y la carpeta ceden antes que los botones. `(info, modificado largo, solo lectura)`.
fn header_fit(width: f32, dirty: bool) -> (bool, bool, bool) {
    if width <= 0. {
        return (true, true, true);
    }
    (
        width >= 360.,
        width >= 640.,
        width >= 520. || (!dirty && width >= 440.),
    )
}

impl Render for CodeView {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use crate::action_icon::{button, Icon};
        // (el visor de solo lectura sigue intacto; el modo edición pinta su propio cuerpo)
        self.sync_theme(cx);
        self.find_tick(cx); // story 130: relanza la búsqueda si cambió la consulta o el documento
        self.preview_tick(cx); // story 144: vista previa de Markdown (debounce 150 ms)
        let preview_mode = self.preview_mode();
        let reading = preview_mode == mdpreview::Mode::Reading;
        // Story 68 (S135): una sola comprobación del disco al ganar el foco (sin temporizador).
        if _w.is_window_active() && self.focus.contains_focused(_w, cx) {
            if !self.focus_seen.replace(true) {
                self.focus_check(cx);
            }
        } else {
            self.focus_seen.set(false);
            self.completion = None;
            self.completion_space = false;
        }
        if self.completion.is_some()
            && (!self.may_complete() || self.bar_moved.get() || self.hbar_to.get().is_some())
        {
            self.completion = None;
        }
        if !reading {
            self.settle_hscroll(); // story 146: barra horizontal y acotado del desplazamiento
        }
        if self.bar_moved.take() {
            self.top_anchor = None; // arrastre de la barra: el `offset` de la lista vuelve a ser la verdad (como la rueda)
        }
        let ext_band = self.render_ext_band(cx);
        let find_band = if reading {
            None
        } else {
            self.render_find_band(_w, cx)
        };
        let file_bar = self.render_file_bar(cx);
        let t = cx.theme();
        let c = th::color;
        let line_h = body_line();
        let name = self.static_title.map_or_else(
            || {
                self.path
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or(&self.path)
                    .to_string()
            },
            str::to_string,
        );
        let nerd = crate::fonts::nerd_active();
        let kind = crate::icons::kind(&name, false, false);
        let editing = self.edit.is_some();
        let dirty = self.is_dirty();
        let gone = self.is_gone();
        let image = self.is_image();
        let can_edit = matches!(self.status, Status::Ready)
            && !self.binary
            && !image
            && !editing
            && !reading
            && !self.read_only
            && self.busy == Busy::No
            && self.static_title.is_none();
        let mut info = String::new();
        if reading {
            info = "Markdown".into();
        } else if let Some(e) = self.edit_info() {
            info = e;
        } else if let Some(i) = self.image_info() {
            info = i;
        } else if matches!(self.status, Status::Ready) && !self.binary && !image {
            info = format!(
                "{} · {} líneas · solo lectura{}",
                if self.static_title.is_some() {
                    "Markdown"
                } else {
                    &self.language
                },
                self.lines.len(),
                if self.wrap_on { " · ajuste" } else { "" }
            );
        }
        self.measure(_w);
        if !reading && self.wrap_key() == self.hint_key {
            // el desplazamiento se midió con el mapa actual: la pista vale (salvo si hay ancla)
            self.top_hint = self
                .top_anchor
                .unwrap_or_else(|| self.line_at_row(self.top_row()));
        }
        self.preview_sync(cx); // story 144: el editor manda el desplazamiento del panel
        let viewing =
            matches!(self.status, Status::Ready) && !self.binary && !editing && !image && !reading;
        if viewing {
            self.sync_view_wrap();
        }
        let n = if viewing {
            self.vwrap.as_ref().map_or(self.lines.len(), |w| w.rows())
        } else {
            0
        };
        let width_digits = self.lines.len().max(1).to_string().len().max(3);
        // Ancho del número de línea = dígitos (a `mono 12`) + `s4` (UX §5); sin línea de separación.
        let gutter = width_digits as f32 * gutter_style().size * t.fonts.mono_advance + t.space.s4;
        let hscroll = self.hscroll;
        let (show_info, long_dirty, show_ro) = header_fit(self.avail_w, dirty || gone);
        // Story 74: botones de zoom de la imagen con sitio para ellos (al ancho mínimo, «×» sigue visible)
        let can_preview = self.can_preview() || preview_mode != mdpreview::Mode::Source;
        let (preview_icon, preview_label) = if preview_mode == mdpreview::Mode::Source {
            (Icon::Eye, "Leer Markdown")
        } else {
            (Icon::Code, "Volver al código")
        };
        let (split_icon, split_label) = if preview_mode == mdpreview::Mode::Split {
            (Icon::Eye, "Leer Markdown a todo el ancho")
        } else {
            (Icon::Split, "Dividir código y lectura Markdown")
        };
        let img_buttons = self.image_shown() && (self.avail_w <= 0. || self.avail_w >= 440.);
        let max_tip = if self.maximized {
            "Restaurar editor (Ctrl+Shift+M)"
        } else {
            "Maximizar editor (Ctrl+Shift+M)"
        };
        let list = uniform_list(
            "codigo-lineas",
            n,
            cx.processor(
                move |this: &mut CodeView,
                      range: std::ops::Range<usize>,
                      _w: &mut Window,
                      _cx: &mut Context<CodeView>| {
                    range
                        .map(|i| {
                            // con ajuste, `i` es una fila visual: línea lógica, tramo (en caracteres) y número solo en el primer tramo
                            let (line, seg) = match &this.vwrap {
                                Some(w) => {
                                    let (l, k) = w.locate(i);
                                    (l, Some((k, w.segment(l, k, this.lines[l].chars().count()))))
                                }
                                None => (i, None),
                            };
                            let spans = this.spans.get(line);
                            let (text, hl): (
                                SharedString,
                                Vec<(std::ops::Range<usize>, HighlightStyle)>,
                            ) = match &seg {
                                Some((_, r)) => {
                                    let (t, sp) = crate::edit::row_display(
                                        &this.lines[line],
                                        spans.map_or(&[][..], |v| v.as_slice()),
                                        r.clone(),
                                    );
                                    (
                                        t.into(),
                                        sp.iter()
                                            .map(|(r, c)| {
                                                (
                                                    r.clone(),
                                                    HighlightStyle {
                                                        color: Some(rgb(*c).into()),
                                                        ..Default::default()
                                                    },
                                                )
                                            })
                                            .collect(),
                                    )
                                }
                                None => (
                                    this.lines[line].clone().into(),
                                    spans
                                        .map(|v| {
                                            v.iter()
                                                .map(|(r, c)| {
                                                    (
                                                        r.clone(),
                                                        HighlightStyle {
                                                            color: Some(rgb(*c).into()),
                                                            ..Default::default()
                                                        },
                                                    )
                                                })
                                                .collect()
                                        })
                                        .unwrap_or_default(),
                                ),
                            };
                            let number = if seg.as_ref().is_none_or(|(k, _)| *k == 0) {
                                (line + 1).to_string()
                            } else {
                                String::new()
                            };
                            div()
                                .h(px(line_h))
                                .w_full()
                                .flex()
                                .flex_row()
                                .items_center()
                                .pl(px(t.space.s3))
                                .child(
                                    th::text(div(), gutter_style())
                                        .w(px(gutter))
                                        .flex_none()
                                        .pr(px(t.space.s4))
                                        .flex()
                                        .justify_end()
                                        .text_color(c(t.fg.muted))
                                        .child(number),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .cursor_text()
                                        .child(
                                            div()
                                                .relative()
                                                .left(px(-hscroll))
                                                .child(StyledText::new(text).with_highlights(hl)),
                                        ),
                                )
                        })
                        .collect()
                },
            ),
        )
        .track_scroll(&self.scroll)
        .flex_1()
        .min_h_0();
        // Cuerpo: `s3` de aire sobre la primera línea (maqueta); los avisos de estado van en `fg.muted/secondary` o `status.error`.
        let body = match &self.status {
            _ if reading => self.render_preview_panel(cx),
            _ if image => self.render_image_body(_w, cx),
            Status::Loading => div()
                .p(px(t.space.s3))
                .text_color(c(t.fg.muted))
                .child("Abriendo…")
                .into_any_element(),
            Status::Error(e) => div()
                .p(px(t.space.s3))
                .text_color(c(t.status.error.fg))
                .child(e.clone())
                .into_any_element(),
            Status::Ready if self.binary => div()
                .p(px(t.space.s3))
                .text_color(c(t.fg.secondary))
                .child(format!(
                    "Archivo binario ({} KB): no se muestra",
                    self.total / 1024
                ))
                .into_any_element(),
            Status::Ready if self.diff.pane.is_some() => self.render_diff_pane(cx),
            Status::Ready if editing => self.render_edit_body(cx),
            // Story 70: la barra va superpuesta sobre la zona de la lista (bajo el `s3` de aire, fuera de cabecera y bandas).
            Status::Ready => div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .pt(px(t.space.s3))
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(list)
                        .child(self.scrollbar())
                        .child(self.hscrollbar()),
                )
                .into_any_element(),
        };
        let body = if preview_mode == mdpreview::Mode::Split {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_row()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(body),
                )
                .child(self.render_preview_panel(cx))
                .into_any_element()
        } else {
            body
        };
        let opacity = self.preview_opacity(_w);
        if !reading {
            self.hint_key = self.wrap_key();
        }
        if std::mem::take(&mut self.pin_dirty) {
            cx.notify();
        }
        // Story 146: desplazamiento vertical de la lista al empezar cada evento de rueda (fase de captura, antes de que
        // la lista lo mueva); el `on_scroll` de abajo lo restituye si la rueda se usó en horizontal.
        let y0: Rc<Cell<Option<Pixels>>> = Rc::new(Cell::new(None));
        let wheel_guard = canvas(|_, _, _| (), {
            let (list, y0) = (self.scroll.clone(), y0.clone());
            move |_, _, w, _| {
                let (list, y0) = (list.clone(), y0.clone());
                w.on_mouse_event(move |_: &ScrollEvent, phase, _w, _cx| {
                    if phase == DispatchPhase::Capture {
                        y0.set(Some(list.0.borrow().base_handle.offset().y));
                    }
                });
            }
        })
        .absolute()
        .size_0();
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(c(t.bg.base))
            .child(wheel_guard)
            .overflow_hidden() // el borde derecho lo pinta el asa del divisor (story 57)
            .font_family(crate::fonts::terminal_family())
            .text_size(px(body_size()))
            .text_color(c(t.fg.primary))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                // Story 136: Ctrl+W, Alt+Mayús+T y Alt+←/→ (archivos abiertos), con el visor, el editor o una imagen
                if this.slot_key(ev, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.preview_key(ev, cx) {
                    this.focus.focus(window, cx);
                    cx.stop_propagation();
                    return;
                }
                if this.dialog.is_none() && this.reading_has_keyboard(window) {
                    // Las teclas de lectura se consumen aquí. Los demás atajos siguen hacia
                    // WorkspaceView sin pasar por el código que está oculto.
                    if this.reading_key(ev, window, cx) {
                        cx.stop_propagation();
                    }
                    return;
                }
                // Story 142: con «Ver cambios» abierto, Esc vuelve y nada llega al editor de debajo
                if this.diff_pane_key(ev, cx) {
                    cx.stop_propagation();
                    return;
                }
                if this.is_image() {
                    // Story 74: `+ - 0 1` y Esc; nada de edición (Ctrl+E), ajuste (Alt+Z) ni guardado
                    if this.image_key(ev, cx) {
                        cx.stop_propagation();
                    }
                    return;
                }
                if this.edit.is_some() {
                    if this.edit_key(ev, cx) {
                        cx.stop_propagation();
                    }
                    return;
                }
                let m = &ev.keystroke.modifiers;
                if crate::keys::is_wrap_chord(&ev.keystroke) {
                    this.toggle_wrap(cx); // ajuste de línea (story 58; atajo reasignable, story 107)
                    cx.stop_propagation();
                } else if ev.keystroke.key == "e" && m.control && !m.shift && !m.alt && !m.platform
                {
                    this.begin_edit(cx); // modo edición explícito (Ctrl+E con el foco en el visor)
                    cx.stop_propagation();
                } else if ev.keystroke.key == "escape" {
                    cx.emit(CodeEvent::ReturnFocus);
                    cx.stop_propagation();
                } else if this.nav_key(ev, cx) {
                    cx.stop_propagation();
                }
            }))
            // rueda horizontal / Shift+rueda: desplazamiento lateral. La lista (hija, atiende antes) también mueve la
            // vertical con esa misma rueda; si aquí se consume en horizontal se devuelve la vertical a donde estaba al
            // empezar el evento (story 146, FR-102 AC3: Mayús+rueda desplaza solo en horizontal).
            .on_scroll({
                let (list, y0) = (self.scroll.clone(), y0.clone());
                cx.listener(move |this, ev: &ScrollEvent, _w, cx| {
                    if this.completion.take().is_some() {
                        cx.notify();
                    }
                    if this.is_image() || this.preview_mode() == mdpreview::Mode::Reading {
                        return; // la rueda de la imagen la atiende su lienzo
                    }
                    this.top_anchor = None; // el usuario desplaza: el `offset` de la lista vuelve a ser la verdad
                    let d = ev.delta.pixel_delta(px(body_line()));
                    let dx = if f32::from(d.x) != 0. {
                        f32::from(d.x)
                    } else if ev.modifiers.shift {
                        f32::from(d.y)
                    } else {
                        0.
                    };
                    if dx != 0. && this.max_hscroll() > 0. {
                        this.hscroll = (this.hscroll - dx).clamp(0., this.max_hscroll());
                        if let Some(y) = y0.take() {
                            let st = list.0.borrow();
                            let o = st.base_handle.offset();
                            st.base_handle.set_offset(point(o.x, y));
                        }
                        cx.notify();
                    }
                    if this.dragging && this.edit.is_some() {
                        this.drag_pos = Some(ev.position);
                        this.extend_drag_at_pos(ev.position, cx);
                    }
                })
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _e: &MouseDownEvent, w, cx| this.focus.focus(w, cx)),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _e: &MouseUpEvent, _w, _cx| this.stop_drag()),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _e: &MouseUpEvent, _w, _cx| this.stop_drag()),
            )
            .child(
                // Cabecera (UX §5, maqueta): `bg.surface`, borde inferior `subtle`; nombre `primary` 500 (ui), carpeta en mono `xs`
                // `muted`, y a la derecha lenguaje · líneas · solo lectura (`xs muted`) y «×».
                th::text(div(), t.text.xs)
                    .h(px(t.heights.viewer_header))
                    .flex_none()
                    .px(px(t.space.s4))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .bg(c(t.bg.surface))
                    .border_b(px(t.borders.hairline))
                    .border_color(c(t.border.subtle))
                    .font_family(crate::fonts::ui_family())
                    .text_color(c(t.fg.muted))
                    // D2 (QA 34): el nombre nunca se recorta; la carpeta (flex_1) y los metadatos (con elipsis) ceden.
                    // FR-40: icono del archivo con el color de su familia (solo con Nerd Font; sin ella no se pinta).
                    .when(nerd, |d| {
                        d.child(
                            div()
                                .w(px(t.widths.icon))
                                .flex_none()
                                .mr(px(t.space.s2))
                                .flex()
                                .justify_center()
                                .font_family(crate::fonts::terminal_family())
                                .text_size(px(t.widths.icon_glyph))
                                .text_color(c(crate::icons::color(kind, t)))
                                .child(crate::icons::glyph(kind).to_string()),
                        )
                    })
                    .child(
                        th::text(div(), t.text.base)
                            .flex_shrink(1.)
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .font_weight(th::weight(t.text.md.weight))
                            .text_color(c(self
                                .git
                                .map_or(t.fg.primary, |d| crate::git_deco::color(t, d.mark))))
                            .child(name),
                    )
                    .when_some(
                        self.git.and_then(|d| crate::git_deco::letter(t, d)),
                        |d, (col, g)| {
                            d.child(
                                div()
                                    .flex_none()
                                    .ml(px(t.space.s2))
                                    .font_family(crate::fonts::terminal_family())
                                    .text_color(c(col))
                                    .child(g.to_string()),
                            )
                        },
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .ml(px(t.space.s3))
                            .font_family(crate::fonts::terminal_family())
                            .child(self.dir.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(t.space.s1))
                            .flex_none() // O2 (QA 51): los metadatos no ceden; la carpeta (flex_1) es la que se recorta
                            .ml(px(t.space.s3))
                            .when(show_info && (!can_preview || self.avail_w >= 600.), |d| {
                                d.child(div().flex_none().whitespace_nowrap().child(info))
                            })
                            .when(dirty, |d| {
                                d.child(
                                    div()
                                        .flex_none()
                                        .whitespace_nowrap()
                                        .text_color(c(t.accent.text))
                                        .child(if long_dirty { "● modificado" } else { "●" }),
                                )
                            })
                            .when(self.busy == Busy::Saving, |d| {
                                d.child(
                                    div()
                                        .flex_none()
                                        .whitespace_nowrap()
                                        .text_color(c(t.fg.secondary))
                                        .child("guardando…"),
                                )
                            })
                            .when(img_buttons, |d| d.child(self.image_buttons(cx)))
                            .when(can_preview, |d| {
                                let tip = |label, id| {
                                    let keys = agm_core::shortcuts::effective(id);
                                    if keys.is_empty() {
                                        String::from(label)
                                    } else {
                                        format!("{label} ({keys})")
                                    }
                                };
                                d.child(
                                    button(
                                        "vista-previa-md",
                                        preview_icon,
                                        tip(preview_label, "editor.md_preview"),
                                        t,
                                    )
                                    .on_click(cx.listener(
                                        |this, _e: &ClickEvent, w, cx| {
                                            this.toggle_md_preview(cx);
                                            this.focus.focus(w, cx);
                                        },
                                    )),
                                )
                                .child(
                                    button(
                                        "md-dividir",
                                        split_icon,
                                        tip(split_label, "editor.md_split"),
                                        t,
                                    )
                                    .on_click(cx.listener(
                                        |this, _e: &ClickEvent, w, cx| {
                                            this.toggle_md_split(cx);
                                            this.focus.focus(w, cx);
                                        },
                                    )),
                                )
                            })
                            .when(can_edit, |d| {
                                d.child(
                                    button("editar", Icon::Edit, "Editar (Ctrl+E)", t).on_click(
                                        cx.listener(|this, _e: &ClickEvent, _w, cx| {
                                            this.begin_edit(cx)
                                        }),
                                    ),
                                )
                            })
                            .when(editing && (dirty || gone), |d| {
                                d.child(
                                    button("guardar", Icon::Save, "Guardar (Ctrl+S)", t).on_click(
                                        cx.listener(|this, _e: &ClickEvent, _w, cx| {
                                            this.save(SaveOpts::default(), None, cx)
                                        }),
                                    ),
                                )
                            })
                            .when(editing && show_ro && !reading, |d| {
                                d.child(
                                    button("solo-lectura", Icon::Check, "Terminar edición", t)
                                        .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                                            this.request(Next::ExitEdit, cx)
                                        })),
                                )
                            })
                            .child(
                                button(
                                    "maximizar-visor",
                                    if self.maximized {
                                        Icon::Collapse
                                    } else {
                                        Icon::Expand
                                    },
                                    max_tip,
                                    t,
                                )
                                .on_click(cx.listener(
                                    |_this, _e: &ClickEvent, _w, cx| {
                                        cx.emit(CodeEvent::ToggleMaximize);
                                    },
                                )),
                            )
                            .child(
                                button("cerrar-visor", Icon::Close, "Cerrar editor", t).on_click(
                                    cx.listener(|this, _e: &ClickEvent, _w, cx| {
                                        this.request(Next::Close, cx)
                                    }),
                                ),
                            ),
                    ),
            )
            // Aviso de truncado: franja bajo la cabecera, `status.warn.tint`, texto `sm` `status.warn.fg`, sin icono ni borde.
            .when(self.truncated, |d| {
                d.child(
                    th::text(div(), t.text.sm)
                        .flex_none()
                        .px(px(t.space.s4))
                        .py(px(t.space.s1))
                        .bg(c(t.status.warn.tint))
                        .font_family(crate::fonts::ui_family())
                        .text_color(c(t.status.warn.fg))
                        .child(format!(
                            "Archivo truncado: se muestran {} de {} KB",
                            viewer::MAX_BYTES / 1024,
                            self.total / 1024
                        )),
                )
            })
            .children(file_bar)
            .children(ext_band)
            .when_some(self.notice.as_ref(), |d, n| {
                let (bg, fg) = if n.error {
                    (t.status.error.tint, t.status.error.fg)
                } else {
                    (t.status.info.tint, t.status.info.fg)
                };
                d.child(
                    th::text(div(), t.text.sm)
                        .flex_none()
                        .px(px(t.space.s4))
                        .py(px(t.space.s1))
                        .bg(c(bg))
                        .font_family(crate::fonts::ui_family())
                        .text_color(c(fg))
                        .child(n.text.clone()),
                )
            })
            .children(find_band)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .opacity(opacity)
                    .child(body),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{clamp_goto, header_dir};

    /// Story 80 (FR-67 AC1, S200): `goto` es 1-based y se acota al final del archivo y de la línea.
    #[test]
    fn goto_se_acota_al_archivo_y_a_la_linea() {
        let lens = [5usize, 0, 12];
        let len = |i: usize| lens[i];
        assert_eq!(clamp_goto(3, len, 1, 1), (0, 0));
        assert_eq!(clamp_goto(3, len, 3, 4), (2, 3));
        assert_eq!(
            clamp_goto(3, len, 3, 99),
            (2, 12),
            "columna pasada del final: fin de línea"
        );
        assert_eq!(
            clamp_goto(3, len, 99, 5),
            (2, 4),
            "línea pasada del final: última línea"
        );
        assert_eq!(clamp_goto(3, len, 2, 7), (1, 0), "línea vacía");
        assert_eq!(clamp_goto(3, len, 0, 0), (0, 0), "0 cuenta como 1");
        assert_eq!(clamp_goto(3, len, u32::MAX, u32::MAX), (2, 12));
        assert_eq!(clamp_goto(0, |_| 0, 5, 5), (0, 0), "archivo vacío");
    }

    /// Story 70 (FR-53 AC1/AC3): la fuente del editor mide filas visuales de la lista; arrastrar solo cambia el
    /// `offset`, descarta una subida a lo alto pendiente y avisa (para soltar `top_anchor`).
    #[test]
    fn la_barra_del_editor_solo_mueve_el_desplazamiento() {
        use super::CodeScroll;
        use crate::scrollbar::ScrollSource;
        use gpui::{px, size, Axis, ItemSize, ScrollStrategy, UniformListScrollHandle};
        use std::cell::Cell;
        use std::rc::Rc;
        let list = UniformListScrollHandle::new();
        let src = CodeScroll {
            list: list.clone(),
            moved: Rc::new(Cell::new(false)),
        };
        assert!(
            src.metrics(Axis::Vertical).is_none(),
            "sin pintar no hay barra"
        );
        // 300 filas visuales (líneas envueltas incluidas) de 20 px en 400 px visibles
        list.0.borrow_mut().last_item_size = Some(ItemSize {
            item: size(px(800.), px(400.)),
            contents: size(px(800.), px(6000.)),
        });
        let m = src.metrics(Axis::Vertical).unwrap();
        assert_eq!((m.content, m.viewport, m.offset), (6000., 400., 0.));
        assert!(m.overflows());
        list.scroll_to_item(10, ScrollStrategy::Top);
        assert!(list.0.borrow().deferred_scroll_to_item.is_some());
        src.scroll_to(Axis::Vertical, 1200.);
        assert!(
            list.0.borrow().deferred_scroll_to_item.is_none(),
            "el arrastre gana a la subida pendiente"
        );
        assert!(src.moved.get());
        assert_eq!(src.metrics(Axis::Vertical).unwrap().offset, 1200.);
        // archivo corto: sin desbordamiento, sin barra
        list.0.borrow_mut().last_item_size = Some(ItemSize {
            item: size(px(800.), px(400.)),
            contents: size(px(800.), px(200.)),
        });
        assert!(!src.metrics(Axis::Vertical).unwrap().overflows());
    }

    /// Story 146 (FR-102 AC1/AC4): métricas de la barra horizontal y fuente que solo anota `hscroll`.
    #[test]
    fn la_barra_horizontal_mide_la_linea_mas_larga_y_solo_mueve_hscroll() {
        use super::{hscroll_metrics, HScroll, H_MARGIN_COLS};
        use crate::scrollbar::ScrollSource;
        use gpui::Axis;
        use std::cell::Cell;
        use std::rc::Rc;
        // línea de 500 columnas de 8 px en 800 px: desborda, pulgar proporcional
        let m = hscroll_metrics(500, 8., 800., 0.).unwrap();
        assert_eq!(m.content, (500 + H_MARGIN_COLS) as f32 * 8.);
        assert!(m.overflows());
        let th = agm_core::scrollbar::thumb(&m, 800., 20.).unwrap();
        assert!((th.len - 800. * 800. / m.content).abs() < 0.5);
        // el desplazamiento se acota a 0..=max y el máximo deja ver el final de la línea
        assert_eq!(hscroll_metrics(500, 8., 800., -5.).unwrap().offset, 0.);
        assert_eq!(
            hscroll_metrics(500, 8., 800., 1e9).unwrap().offset,
            m.max_offset()
        );
        // todo cabe: sin barra; sin ancho medible: sin métricas
        assert!(!hscroll_metrics(40, 8., 800., 0.).unwrap().overflows());
        assert!(hscroll_metrics(500, 8., 0., 0.).is_none());
        assert!(hscroll_metrics(500, 0., 800., 0.).is_none());
        // la fuente solo responde en horizontal y solo anota el nuevo desplazamiento
        let to = Rc::new(Cell::new(None));
        let src = HScroll {
            m: Some(m),
            to: to.clone(),
        };
        assert!(src.metrics(Axis::Vertical).is_none());
        src.scroll_to(Axis::Vertical, 50.);
        assert_eq!(to.get(), None, "el eje vertical no se toca");
        src.scroll_to(Axis::Horizontal, 123.);
        assert_eq!(to.get(), Some(123.));
        assert_eq!(src.metrics(Axis::Horizontal).unwrap().offset, 0.);
    }

    #[test]
    fn la_carpeta_de_la_cabecera_es_relativa_a_la_raiz() {
        assert_eq!(
            header_dir("/home/a/p/crates/x/lib.rs", "/home/a/p".into()),
            "crates/x"
        );
        assert_eq!(header_dir("/home/a/p/lib.rs", "/home/a/p/".into()), "");
        assert_eq!(header_dir("C:\\w\\p\\src\\a.rs", "C:\\w\\p".into()), "src");
        // fuera de la raíz (o prefijo que no es carpeta): la carpeta completa
        assert_eq!(
            header_dir("/home/a/pp/lib.rs", "/home/a/p".into()),
            "/home/a/pp"
        );
        assert_eq!(header_dir("/etc/x.conf", "/home/a/p".into()), "/etc");
    }
}
