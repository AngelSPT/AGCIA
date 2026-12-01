//! Operaciones de archivo del árbol (story 47, FR-35): atajos, menú, arrastrar y soltar, confirmaciones, cola con
//! progreso y sincronía con el visor. La lógica decidible vive en `agm_core::treeops` (con tests); aquí solo se conecta
//! con GPUI. El modelo del árbol NO se muta a mano: tras cada operación se espera el listado del vigilante (el orden
//! FR-33 sale del listado) y se selecciona la fila nueva.
use super::name_input::{NameEvent, NameInput, Validator};
use super::{rel_of, DragRow, TreeEvent, TreeView};
use crate::dialog::{Choice, DialogEvent, DialogView, Tone};
use crate::theme::{self as th, ActiveTheme};
use agm_core::fsops::{FsOpKind, FsProgress};
use agm_core::treeops::{self, Job, JobKind, JobResult, Op, OpMsg, OpsRunner};
use gpui::*;
use std::collections::HashSet;
use std::time::Duration;

/// Tope de espera de la fila nueva (el listado llega por el vigilante; si no llega, se deja de esperar).
const PENDING_MAX: Duration = Duration::from_secs(3);

pub(super) enum Editing {
    Rename {
        rel: String,
        input: Entity<NameInput>,
        _sub: Subscription,
    },
    New {
        parent: String,
        dir: bool,
        input: Entity<NameInput>,
        _sub: Subscription,
    },
}

pub(super) enum DialogKind {
    Delete(Job),
    Replace(Job),
    NoRecycle(Job),
}

pub(super) struct TreeDialog {
    view: Entity<DialogView>,
    kind: DialogKind,
    _sub: Subscription,
}

/// Trabajo en curso (el de la cabeza de la cola) y su último progreso.
pub(super) struct Active {
    pub id: u32,
    pub label: String,
    pub step: usize,
    pub steps: usize,
    pub p: FsProgress,
}

/// « · 1,5 GB» con lo copiado hasta ahora (vacío si aún no se ha copiado nada).
fn size_text(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * KB;
    const GB: u64 = MB * KB;
    match bytes {
        0 => String::new(),
        b if b < MB => format!(" · {} KB", (b / KB).max(1)),
        b if b < GB => format!(" · {} MB", b / MB),
        b => format!(" · {},{} GB", b / GB, (b % GB) * 10 / GB),
    }
}

impl TreeView {
    // ------------------------------------------------------------------ diálogos (los aloja el espacio de trabajo)
    pub fn has_dialog(&self) -> bool {
        self.dialog.is_some()
    }
    /// Story 115: hay una entrada de nombre abierta en una fila (renombrar / nuevo): `F2` de la pestaña no debe actuar.
    pub fn is_editing(&self) -> bool {
        self.editing.is_some()
    }
    pub fn dialog_view(&self) -> Option<Entity<DialogView>> {
        self.dialog.as_ref().map(|d| d.view.clone())
    }
    /// Entrega una tecla al diálogo abierto. `true` si lo había.
    pub fn dialog_key(&mut self, key: &str, shift: bool, cx: &mut Context<Self>) -> bool {
        let Some(d) = &self.dialog else { return false };
        d.view.update(cx, |v, cx| v.key(key, shift, cx));
        true
    }
    /// `true` si hay una entrada de nombre, un menú o un diálogo del árbol abiertos.
    pub fn modal_open(&self) -> bool {
        self.dialog.is_some() || self.menu.is_some() || self.editing.is_some()
    }

    /// QA 47 D1: el diálogo y el menú solo se dibujan en la pestaña activa pero su `ModalGuard` cierra el `InputGate` de toda
    /// la ventana: al dejar de ser visible el árbol se cancelan (nada se ejecuta sin confirmar) para no dejar el teclado
    /// descartado con un modal invisible.
    pub fn dismiss_modals(&mut self, cx: &mut Context<Self>) {
        let had_dialog = self.dialog.take().is_some();
        self.close_menu(cx);
        if had_dialog {
            (self.log)("arbol-ops: dialogo cancelado (el árbol dejó de ser visible)".into());
            cx.emit(TreeEvent::DialogChanged);
            cx.notify();
        }
    }

    /// ¿Hay un diálogo o un menú (no la entrada de nombre) abiertos?
    pub fn overlay_open(&self) -> bool {
        self.dialog.is_some() || self.menu.is_some()
    }

    fn open_dialog(
        &mut self,
        kind: DialogKind,
        title: String,
        body: String,
        choices: Vec<Choice>,
        cx: &mut Context<Self>,
    ) {
        (self.log)(format!("arbol-ops: dialogo: {title} | {body}"));
        let guard = self.gate.as_ref().map(|g| g.block());
        let view = cx.new(|_| DialogView::new(title, body, choices, 0, 0, guard));
        let sub = cx.subscribe(&view, |this, _v, ev: &DialogEvent, cx| {
            let DialogEvent::Choose(i) = ev;
            this.dialog_chosen(*i, cx);
        });
        self.dialog = Some(TreeDialog {
            view,
            kind,
            _sub: sub,
        });
        cx.emit(TreeEvent::DialogChanged);
        cx.notify();
    }

    fn dialog_chosen(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(d) = self.dialog.take() else { return };
        (self.log)(format!("arbol-ops: dialogo: elegido {i}"));
        // Soltar `d` suelta su `ModalGuard`: el terminal vuelve a recibir texto.
        if i == 1 {
            match d.kind {
                DialogKind::Delete(j) => self.submit(j, cx),
                DialogKind::Replace(j) => self.submit(j.replacing(), cx),
                DialogKind::NoRecycle(j) => self.submit(j.permanent(), cx),
            }
        }
        cx.emit(TreeEvent::DialogChanged);
        cx.notify();
    }

    /// Elige un botón del diálogo abierto (ganchos de prueba).
    #[cfg(feature = "test-hooks")]
    pub fn dialog_choose(&mut self, i: usize, cx: &mut Context<Self>) {
        self.dialog_chosen(i, cx);
    }

    // ------------------------------------------------------------------ consultas
    fn row(&self, rel: &str) -> Option<agm_core::tree::Row> {
        self.model.rows().iter().find(|r| &*r.path == rel).cloned()
    }

    /// Carpeta (ruta relativa) donde actúan pegar y «nuevo»: la carpeta seleccionada, la del archivo seleccionado o la raíz.
    fn dir_for(&self, target: &Option<String>) -> String {
        match target {
            None => String::new(),
            Some(rel) => match self.row(rel) {
                Some(r) if r.is_dir => r.path.to_string(),
                _ => treeops::split_rel(rel).0.to_string(),
            },
        }
    }

    /// Lote sobre el que actúan Copiar, Cortar y Eliminar (FR-59/60): las raíces mínimas de la selección (regla del ancestro,
    /// S170). Sin nada resaltado (Esc dejó solo el foco) actúa sobre `target`.
    fn batch_rels(&self, target: &Option<String>) -> Vec<String> {
        let r = self.sel.minimal_roots(self.model.rows());
        if r.is_empty() {
            target.iter().cloned().collect()
        } else {
            r
        }
    }

    /// Filas (rutas relativas) de este proyecto que están «cortadas» en el portapapeles (se atenúan mientras siga igual).
    pub(super) fn cut_rels(&self) -> HashSet<String> {
        let mut out = HashSet::new();
        if let Some(c) = treeops::clipboard().cut_pending() {
            for it in &c.items {
                if let Some(rel) = treeops::item_rel_in(it, &self.root) {
                    out.insert(rel);
                }
            }
        }
        out
    }

    /// Posición de la entrada de un elemento nuevo entre las filas (orden de carpetas primero, FR-33).
    pub(super) fn new_slot_now(&self) -> Option<usize> {
        match &self.editing {
            Some(Editing::New { parent, dir, .. }) => Some(treeops::insertion_index(
                self.model.rows(),
                parent,
                "",
                *dir,
            )),
            _ => None,
        }
    }

    pub(super) fn notice(&mut self, text: impl Into<String>, error: bool, cx: &mut Context<Self>) {
        let t = text.into();
        (self.log)(format!(
            "arbol-ops: {}{t}",
            if error { "error: " } else { "" }
        ));
        self.notice = Some((t, error));
        cx.notify();
    }

    // ------------------------------------------------------------------ acciones
    /// Ejecuta una acción sobre `target` (ruta relativa de la fila; `None` = la raíz).
    pub(super) fn do_op(
        &mut self,
        op: Op,
        target: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.notice = None;
        // Con varios seleccionados no hay renombrar ni «nuevo» sobre una fila (FR-61); el vacío del árbol sí admite «nuevo».
        if target.is_some()
            && self.sel.len() >= 2
            && matches!(op, Op::Rename | Op::NewFile | Op::NewDir)
        {
            return;
        }
        match op {
            Op::Copy | Op::Cut => {
                let rels = self.batch_rels(&target);
                if rels.is_empty() {
                    return self.notice("Selecciona un archivo o una carpeta", false, cx);
                }
                let items: Vec<treeops::ClipItem> = rels
                    .iter()
                    .map(|r| treeops::ClipItem {
                        root: self.root.clone(),
                        full: self.root.join(r),
                    })
                    .collect();
                let seq = treeops::clipboard().set(items, op == Op::Cut);
                if seq == 0 {
                    return self.notice("No se pudo acceder al portapapeles de Windows (otra aplicación lo tiene abierto)", true, cx);
                }
                (self.log)(format!(
                    "arbol-ops: {} {} elemento(s) (portapapeles {seq})",
                    if op == Op::Cut { "cortar" } else { "copiar" },
                    rels.len()
                ));
                cx.notify();
            }
            Op::Paste => {
                let dir = self.dir_for(&target);
                // `CF_HDROP` (archivos) va primero; si no hay, una imagen (recorte de pantalla) se guarda como PNG (story 59).
                let Some(clip) = treeops::clipboard().get() else {
                    return self.paste_image(dir, cx);
                };
                match treeops::plan_paste(&self.root, &dir, &clip) {
                    Ok(job) => {
                        if clip.cut {
                            self.last_cut_seq = Some(clip.seq);
                        }
                        self.submit(job, cx)
                    }
                    Err(m) => self.notice(m, true, cx),
                }
            }
            Op::Delete => {
                let rels = self.batch_rels(&target);
                if rels.is_empty() {
                    return self.notice("Selecciona un archivo o una carpeta", false, cx);
                }
                self.ask_delete(&rels, cx)
            }
            Op::Rename => match target {
                Some(rel) => self.start_rename(&rel, w, cx),
                None => self.notice("Selecciona un archivo o una carpeta", false, cx),
            },
            // Story 98: lo despacha el menú (submenú), nunca llega aquí con efecto.
            Op::OpenWith => {}
            Op::Reload => self.reload(cx),
            Op::ProjectPatterns => cx.emit(TreeEvent::EditProjectPatterns(self.root.clone())),
            Op::NewFile | Op::NewDir => {
                let dir = self.dir_for(&target);
                self.start_new(&dir, op == Op::NewDir, w, cx);
            }
        }
    }

    /// Story 59 (FR-41 a): pega la IMAGEN del portapapeles como `captura-YYYY-MM-DD-HHMMSS.png` en `dir`. El hilo de UI solo
    /// copia el bloque; convertir a PNG y escribir (fsops en Windows, `write_file` del helper en WSL) va en segundo plano.
    fn paste_image(&mut self, dir: String, cx: &mut Context<Self>) {
        let raw = match treeops::clipboard().image() {
            Ok(Some(raw)) => raw,
            Ok(None) => return self.notice("No hay archivos ni imágenes copiados: el portapapeles está vacío o tiene un formato que no se puede pegar aquí", false, cx),
            Err(m) => return self.notice(m, true, cx),
        };
        (self.log)(format!(
            "arbol-ops: pegar imagen ({:?}, {} B) en «{dir}»",
            raw.kind,
            raw.bytes.len()
        ));
        let (root, pool) = (self.root.clone(), self.pool.clone());
        let dir2 = dir.clone();
        let task = cx.background_executor().spawn(async move {
            let png = agm_core::clipimg::to_png(&raw)?;
            drop(raw);
            treeops::save_capture(&root, &dir2, &png, &pool)
        });
        self.notice("Guardando imagen…", false, cx);
        cx.spawn(async move |this, cx| {
            let r = task.await;
            let _ = this.update(cx, |v, cx| {
                match r {
                    Ok(name) => {
                        (v.log)(format!("arbol-ops: imagen guardada «{name}»"));
                        v.notice = None;
                        v.select_when_listed(vec![treeops::join_rel(&dir, &name)], cx);
                    }
                    Err(m) => v.notice(m, true, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Story 48: soltar desde el Explorador u otra aplicación (siempre COPIA: el vendor no expone el efecto, así que
    /// Mayús no mueve; para mover desde fuera: Cortar en el Explorador y Ctrl+V). Destino: carpeta bajo el cursor o la raíz.
    pub(super) fn drop_external(
        &mut self,
        d: &ExternalPaths,
        target: Option<String>,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths: Vec<String> = d
            .paths()
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        let dir = self.dir_for(&target);
        (self.log)(format!(
            "arbol-ops: soltar desde fuera {} elemento(s) en «{dir}»",
            paths.len()
        ));
        self.notice = None;
        match treeops::plan_paste(
            &self.root,
            &dir,
            &treeops::clip_from_paths(&paths, false, 0),
        ) {
            Ok(job) => self.submit(job, cx),
            Err(m) => self.notice(m, true, cx),
        }
    }

    /// Confirmación ÚNICA de eliminar el lote `rels` (ya reducido a raíces mínimas): recuento y primeros nombres (FR-60).
    fn ask_delete(&mut self, rels: &[String], cx: &mut Context<Self>) {
        // Story 79 (FR-64): un índice por ruta en vez de una búsqueda lineal por elemento (O(k·n) con miles de filas).
        let idx: std::collections::HashMap<&str, &agm_core::tree::Row> =
            self.model.rows().iter().map(|r| (&*r.path, r)).collect();
        let rows: Vec<agm_core::tree::Row> = rels
            .iter()
            .filter_map(|r| idx.get(r.as_str()).map(|r| (*r).clone()))
            .collect();
        if rows.is_empty() {
            return;
        }
        let names: Vec<&str> = rows.iter().map(|r| r.name()).collect();
        let (title, mut body, label, _definitive) =
            treeops::delete_prompt_many(&self.root, &names, rows.iter().any(|r| r.is_dir));
        // Story 124: una carpeta con contenido que el filtro oculta se elimina entera: el aviso lo dice.
        if rows
            .iter()
            .any(|r| r.is_dir && self.model.filtered_under(&r.path))
        {
            body.push_str("\n(incluye elementos ocultos por el filtro)");
        }
        let refs: Vec<&str> = rows.iter().map(|r| &*r.path).collect();
        self.open_dialog(
            DialogKind::Delete(treeops::plan_delete_many(&self.root, &refs)),
            title,
            body,
            vec![
                Choice::new("Cancelar", Tone::Normal),
                Choice::new(&label, Tone::Danger),
            ],
            cx,
        );
    }

    /// Nombres de los hermanos de la carpeta `parent` (filas visibles: la carpeta está expandida).
    fn sibling_names(&self, parent: &str) -> Vec<String> {
        self.model
            .rows()
            .iter()
            .filter(|r| treeops::split_rel(&r.path).0 == parent)
            .map(|r| r.name().to_string())
            .collect()
    }

    fn validator(&self, parent: &str, renaming: Option<String>) -> Validator {
        let sib = self.sibling_names(parent);
        let windows = matches!(self.root, agm_core::tree::Root::Local { .. });
        Box::new(move |n| {
            let refs: Vec<&str> = sib.iter().map(String::as_str).collect();
            treeops::check_name(n, &refs, windows, renaming.as_deref())
        })
    }

    fn start_rename(&mut self, rel: &str, w: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.row(rel) else { return };
        let parent = treeops::split_rel(rel).0.to_string();
        let validate = self.validator(&parent, Some(r.name().to_string()));
        // Como VS Code: se selecciona el nombre sin la extensión (en carpetas, todo).
        let end = if r.is_dir {
            r.name().len()
        } else {
            r.name()
                .rfind('.')
                .filter(|i| *i > 0)
                .unwrap_or(r.name().len())
        };
        let name = r.name().to_string();
        let input = cx.new(|cx| NameInput::new(&name, 0..end, validate, w, cx));
        let sub = cx.subscribe_in(&input, w, |this, _i, ev: &NameEvent, w, cx| {
            this.name_done(ev, w, cx)
        });
        self.sel.select_only(rel);
        self.editing = Some(Editing::Rename {
            rel: rel.to_string(),
            input,
            _sub: sub,
        });
        cx.notify();
    }

    fn start_new(&mut self, parent: &str, dir: bool, w: &mut Window, cx: &mut Context<Self>) {
        // La carpeta destino se despliega para que la entrada aparezca dentro de ella.
        let mut acc = String::new();
        for part in parent.split('/').filter(|p| !p.is_empty()) {
            acc = treeops::join_rel(&acc, part);
            self.model.set_expanded(&acc, true);
        }
        let validate = self.validator(parent, None);
        let input = cx.new(|cx| NameInput::new("", 0..0, validate, w, cx));
        let sub = cx.subscribe_in(&input, w, |this, _i, ev: &NameEvent, w, cx| {
            this.name_done(ev, w, cx)
        });
        self.editing = Some(Editing::New {
            parent: parent.to_string(),
            dir,
            input,
            _sub: sub,
        });
        if let Some(i) = self.new_slot_now() {
            self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    fn name_done(&mut self, ev: &NameEvent, w: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = self.editing.take() else {
            return;
        };
        // Enter o Esc devuelven el foco al árbol; perderlo por un clic en otra parte (`Dismiss`) no lo roba.
        if !matches!(ev, NameEvent::Dismiss) {
            self.focus.focus(w, cx);
        }
        if let NameEvent::Submit(name) = ev {
            match ed {
                Editing::Rename { rel, .. } => {
                    if self.row(&rel).is_some_and(|r| r.name() != *name) {
                        self.submit(treeops::plan_rename(&self.root, &rel, name), cx);
                    }
                }
                Editing::New { parent, dir, .. } => {
                    self.submit(treeops::plan_create(&self.root, &parent, name, dir), cx)
                }
            }
        }
        cx.notify();
    }

    /// Soltar el lote arrastrado (o, de `None`, en el vacío = la raíz). Ctrl = copiar. Raíces distintas se rechazan.
    pub(super) fn drop_on(
        &mut self,
        d: &DragRow,
        target: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if d.root != self.root {
            return; // solo se mueve dentro del mismo árbol (S75)
        }
        let dir = self.dir_for(&target);
        let copy = w.modifiers().control;
        // Si el arrastre salió de ESTE árbol el lote ya está en `self` (leer la propia entidad desde su actualización entraría en pánico).
        let rels = if d.tree.entity_id() == cx.entity_id() {
            self.drag
                .as_ref()
                .map(|s| s.rels.clone())
                .filter(|r| !r.is_empty())
                .unwrap_or_else(|| vec![d.rel.clone()])
        } else {
            d.rels(cx)
        };
        let refs: Vec<&str> = rels.iter().map(String::as_str).collect();
        (self.log)(format!(
            "arbol-ops: soltar {} elemento(s) en «{dir}»{}",
            refs.len(),
            if copy { " (copiar)" } else { "" }
        ));
        match treeops::plan_drop_many(&self.root, &refs, &dir, copy) {
            Ok(Some(job)) => self.submit(job, cx),
            Ok(None) => {}
            Err(m) => self.notice(m, true, cx),
        }
    }

    /// Story 79 (solo `test-hooks`, `AGM_TEST_SCRIPT`): pasos de selección y lotes sin entrada sintética. Cada uno anota el
    /// tiempo de la operación y deja `bench_t` para que el siguiente pintado anote el tiempo hasta las filas.
    /// `selall` | `selclear` | `selclick:<rel>[:ctrl|shift|ctrlshift]` | `selstate` | `seldelete` (abre el diálogo de borrar el lote)
    /// | `seldrop:<dir rel>[:copy]` (suelta el lote en una carpeta, sin portapapeles) | `treedlg:<n>` (elige el botón n del diálogo).
    #[cfg(feature = "test-hooks")]
    pub fn script_sel(&mut self, op: &str, arg: &str, w: &mut Window, cx: &mut Context<Self>) {
        let t0 = std::time::Instant::now();
        let n = self.model.rows().len();
        match op {
            "selall" => self.sel.select_all(self.model.rows()),
            "selclear" => self.sel.clear(),
            "selclick" => {
                let (rel, m) = arg
                    .rsplit_once(':')
                    .filter(|(_, m)| matches!(*m, "ctrl" | "shift" | "ctrlshift"))
                    .unwrap_or((arg, ""));
                let mods = agm_core::treesel::Mods {
                    ctrl: m.contains("ctrl"),
                    shift: m.contains("shift"),
                };
                self.sel.click(self.model.rows(), rel, mods);
            }
            "selstate" => {}
            "seldelete" => return self.do_op(Op::Delete, self.sel.focus.clone(), w, cx),
            "seldrop" => {
                let (dir, copy) = arg
                    .strip_suffix(":copy")
                    .map(|d| (d, true))
                    .unwrap_or((arg, false));
                let rels = self.sel.minimal_roots(self.model.rows());
                let refs: Vec<&str> = rels.iter().map(String::as_str).collect();
                (self.log)(format!(
                    "arbol-ops: soltar {} elemento(s) en «{dir}»{}",
                    refs.len(),
                    if copy { " (copiar)" } else { "" }
                ));
                match treeops::plan_drop_many(&self.root, &refs, dir, copy) {
                    Ok(Some(job)) => self.submit(job, cx),
                    Ok(None) => {}
                    Err(m) => self.notice(m, true, cx),
                }
                return;
            }
            "treedlg" => {
                self.dialog_choose(arg.parse().unwrap_or(0), cx);
                return;
            }
            _ => return,
        }
        let ms = t0.elapsed().as_secs_f64() * 1000.;
        (self.log)(format!(
            "arbol: sel-bench {op}: {ms:.3} ms; filas={n} seleccionadas={}",
            self.sel.len()
        ));
        self.bench_t = Some(std::time::Instant::now());
        cx.notify();
    }

    // ------------------------------------------------------------------ cola
    pub(super) fn submit(&mut self, job: Job, cx: &mut Context<Self>) {
        if self.runner.is_none() {
            self.runner = Some(OpsRunner::new(
                self.pool.clone(),
                self.ops_tx.clone(),
                self.notify.clone(),
            ));
        }
        let label = job.label.clone();
        (self.log)(format!(
            "arbol-ops: {label} ({} paso(s)): {}",
            job.steps.len(),
            job.steps
                .iter()
                .map(|s| format!("{:?} {:?} -> {}", s.req.op, s.req.src, s.req.dst))
                .collect::<Vec<_>>()
                .join("; ")
        ));
        let steps = job.steps.len();
        if job.kind == JobKind::Delete {
            // FR-60 AC4: posición de la fila del primer borrado, para llevar el foco cuando llegue el listado.
            let ci = matches!(self.root, agm_core::tree::Root::Local { .. });
            let first = job
                .deletes
                .first()
                .and_then(|f| rel_of(self.root.path(), f, ci));
            self.delete_pos = first
                .as_ref()
                .and_then(|rel| {
                    self.model
                        .rows()
                        .iter()
                        .position(|r| &*r.path == rel.as_str())
                })
                .zip(first);
        }
        let id = self.runner.as_ref().expect("runner").submit(job);
        self.inflight += 1;
        if self.active.is_none() {
            self.active = Some(Active {
                id,
                label,
                step: 1,
                steps,
                p: FsProgress::default(),
            });
        }
        self.notice = None;
        cx.notify();
    }

    fn cancel_active(&mut self, cx: &mut Context<Self>) {
        if let (Some(a), Some(r)) = (&self.active, &self.runner) {
            r.cancel(a.id);
            (self.log)(format!("arbol-ops: cancelar {}", a.label));
        }
        cx.notify();
    }

    pub(super) fn drain_ops(&mut self, cx: &mut Context<Self>) {
        let msgs: Vec<OpMsg> = self.ops_rx.try_iter().collect();
        for m in msgs {
            match m {
                OpMsg::Progress { id, step, steps, p } => {
                    let label = self
                        .active
                        .as_ref()
                        .filter(|a| a.id == id)
                        .map(|a| a.label.clone())
                        .unwrap_or_default();
                    self.active = Some(Active {
                        id,
                        label,
                        step,
                        steps,
                        p,
                    });
                }
                OpMsg::Done { id, job, result } => {
                    self.inflight = self.inflight.saturating_sub(1);
                    if self.active.as_ref().is_some_and(|a| a.id == id) {
                        self.active = None;
                    }
                    self.on_done(&job, &result, cx);
                }
            }
        }
        cx.notify();
    }

    fn on_done(&mut self, job: &Job, r: &JobResult, cx: &mut Context<Self>) {
        match &r.error {
            None => self.done_ok(job, r, cx),
            Some(e) if e.code == treeops::PARTIAL => self.done_partial(job, r, cx),
            Some(e) => self.done_err(job, r, e, cx),
        }
    }

    /// Emite `Moved`/`Deleted` de lo completado (visores y editores abiertos, FR-35 AC6): todo si `failed` está vacío; en un
    /// lote parcial, todo menos lo que falló (QA 77).
    fn emit_done(
        &mut self,
        job: &Job,
        r: &JobResult,
        failed: &HashSet<&str>,
        cx: &mut Context<Self>,
    ) {
        // QA 48 D1: cortar degradado a copiar (`kept_origin`): no hay movimientos ni borrados que anunciar.
        if r.kept_origin {
            return;
        }
        for (from, to) in job
            .moves
            .iter()
            .filter(|(f, _)| !failed.contains(f.as_str()))
        {
            cx.emit(TreeEvent::Moved {
                from: from.clone(),
                to: to.clone(),
            });
        }
        for d in job.deletes.iter().filter(|d| !failed.contains(d.as_str())) {
            cx.emit(TreeEvent::Deleted(d.clone()));
        }
    }

    /// Cortar y pegar vacía el portapapeles (como VS Code), si sigue siendo el mismo.
    fn clear_cut_clipboard(&mut self, job: &Job, r: &JobResult) {
        if let (Some(seq), true) = (
            self.last_cut_seq,
            !r.kept_origin
                && (matches!(job.kind, JobKind::CutPaste)
                    || !job.deletes.is_empty() && job.kind == JobKind::Paste),
        ) {
            if treeops::clipboard().get().is_some_and(|c| c.seq == seq) {
                treeops::clipboard().clear();
            }
            self.last_cut_seq = None;
        }
    }

    fn done_ok(&mut self, job: &Job, r: &JobResult, cx: &mut Context<Self>) {
        (self.log)(format!(
            "arbol-ops: {} OK ({} elemento(s))",
            job.label,
            r.produced.len().max(job.deletes.len())
        ));
        if !r.skipped.is_empty() {
            // WSL→Windows: los enlaces simbólicos no se copian (Windows no los admite en esa unidad); se avisa.
            let n = r.skipped.len();
            let keep = if r.kept_origin {
                "; el origen se conserva"
            } else {
                ""
            };
            self.notice(
                format!(
                    "Se omitió{} {n} enlace{} simbólico{} (Windows no {}){keep}",
                    if n == 1 { "" } else { "ron" },
                    if n == 1 { "" } else { "s" },
                    if n == 1 { "" } else { "s" },
                    if n == 1 { "lo admite" } else { "los admite" }
                ),
                false,
                cx,
            );
        }
        self.emit_done(job, r, &HashSet::new(), cx);
        self.clear_cut_clipboard(job, r);
        if job.kind == JobKind::Delete {
            // FR-60 AC4: el foco pasa a la fila que ocupaba el primer borrado (o a la anterior) y la selección queda de 1.
            if let Some(pos) = self.delete_pos.take() {
                self.pending_focus = Some(pos);
                self.wait_listing(cx);
            }
        } else {
            // FR-59 AC6: la selección pasa a los elementos resultantes en destino.
            let rels = self.produced_rels(job, r);
            if !rels.is_empty() {
                self.select_when_listed(rels, cx);
            }
        }
    }

    /// Rutas relativas (a este árbol) de lo producido en la carpeta de destino del trabajo, sin repetir y en orden.
    fn produced_rels(&self, job: &Job, r: &JobResult) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for it in r.produced.iter().filter(|it| !it.dst.is_empty()) {
            let rel = treeops::join_rel(&job.target_dir, treeops::base_name(&it.dst));
            if !out.contains(&rel) {
                out.push(rel);
            }
        }
        out
    }

    /// Lote parcial (QA 77): el resto se hizo y no se revierte. Se anuncian los completados (`Moved`/`Deleted`), se vacía el
    /// portapapeles tras cortar, se muestra el informe agregado UNA vez y quedan seleccionados los fallidos (FR-62).
    fn done_partial(&mut self, job: &Job, r: &JobResult, cx: &mut Context<Self>) {
        let failed: HashSet<&str> = r.failures.iter().map(|f| f.src.as_str()).collect();
        (self.log)(format!(
            "arbol-ops: {} PARCIAL: {} de {} completados, {} fallo(s)",
            job.label,
            r.completed,
            r.total,
            r.failures.len()
        ));
        for l in &r.log_extra {
            (self.log)(format!("arbol-ops: fallo: {l}"));
        }
        self.emit_done(job, r, &failed, cx);
        if r.completed > 0 {
            self.clear_cut_clipboard(job, r);
        }
        self.delete_pos = None;
        let ci = matches!(self.root, agm_core::tree::Root::Local { .. });
        let rels: Vec<String> = r
            .failures
            .iter()
            .filter_map(|f| rel_of(self.root.path(), &f.src, ci))
            .collect();
        if !rels.is_empty() {
            self.select_many(&rels);
            self.scroll_focus();
        }
        let text = r
            .summary
            .clone()
            .or_else(|| r.error.as_ref().map(|e| e.message.clone()))
            .unwrap_or_default();
        self.notice(text, true, cx);
    }

    fn done_err(
        &mut self,
        job: &Job,
        r: &JobResult,
        e: &agm_core::fsops::FsError,
        cx: &mut Context<Self>,
    ) {
        self.delete_pos = None;
        let step = job.steps.get(r.failed_step);
        let name = step
            .and_then(|s| s.req.src.first().map(|p| treeops::base_name(p).to_string()))
            .unwrap_or_default();
        let names: Vec<String> = step
            .map(|s| {
                s.req
                    .src
                    .iter()
                    .map(|p| treeops::base_name(p).to_string())
                    .collect()
            })
            .unwrap_or_default();
        let is_move = step.is_some_and(|s| matches!(s.req.op, FsOpKind::Move));
        if r.conflict() && is_move {
            // Mover sobre un nombre existente (S72): UNA pregunta con todos los conflictos y reenvía con `replace`.
            let nombres = if e.conflicts.is_empty() {
                format!("«{name}»")
            } else {
                e.conflicts
                    .iter()
                    .map(|c| format!("«{c}»"))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let body = format!("Ya existe {nombres} en la carpeta de destino. Reemplazar sustituye el elemento existente por el que mueves.");
            self.open_dialog(
                DialogKind::Replace(job.clone()),
                "Reemplazar".into(),
                body,
                vec![
                    Choice::new("Cancelar", Tone::Normal),
                    Choice::new("Reemplazar", Tone::Danger),
                ],
                cx,
            );
        } else if r.norecycle() {
            // D1 (QA 46): Windows no tiene papelera para esa ubicación; se avisa antes de borrar de forma definitiva.
            let (title, body, label) = if names.len() > 1 {
                treeops::norecycle_prompt_many(&names)
            } else {
                treeops::norecycle_prompt(&name)
            };
            self.open_dialog(
                DialogKind::NoRecycle(job.clone()),
                title,
                body,
                vec![
                    Choice::new("Cancelar", Tone::Normal),
                    Choice::new(&label, Tone::Danger),
                ],
                cx,
            );
        } else if r.cancelled() {
            let text = r.summary.clone().unwrap_or_else(|| {
                "Operación cancelada: lo ya copiado se queda en el destino".into()
            });
            self.notice(text, false, cx);
        } else if let Some(sum) = &r.summary {
            // Helper antiguo (se detuvo en el primero): «K de N completados; se detuvo: …».
            self.notice(sum.clone(), true, cx);
        } else {
            self.notice(treeops::describe_error(e), true, cx);
        }
    }

    // ------------------------------------------------------------------ selección de lo nuevo
    /// Deja `rels` como selección (foco y ancla en la primera).
    pub(super) fn select_many(&mut self, rels: &[String]) {
        let Some(first) = rels.first() else { return };
        self.sel.set = rels.iter().cloned().collect();
        self.sel.anchor = Some(first.clone());
        self.sel.focus = Some(first.clone());
    }

    fn select_when_listed(&mut self, rels: Vec<String>, cx: &mut Context<Self>) {
        self.pending_select = rels.clone();
        self.wait_listing(cx);
        self.check_hidden(rels, cx);
    }

    /// Story 119 (S294/S295): en segundo plano, ¿lo recién creado/movido queda oculto por una regla de ignore? Si sí, aviso
    /// con la regla y su archivo; si no hay regla identificable, nada. Una sola lectura puntual por operación (cero en reposo).
    fn check_hidden(&mut self, rels: Vec<String>, cx: &mut Context<Self>) {
        let (root, gen) = (self.root.clone(), self.pending_gen);
        // Story 114: con «Mostrar ignorados» las reglas de ignore no avisan (se ve, atenuado); los patrones del usuario sí.
        let (hide, pats) = (
            super::filter::hide_ignored(),
            super::filter::patterns_for(&self.project),
        );
        let task = cx
            .background_executor()
            .spawn(async move { treeops::hidden_notice(&root, &rels, hide, &pats) });
        cx.spawn(async move |this, cx| {
            if let Some(text) = task.await {
                let _ = this.update(cx, |v, cx| {
                    // Si ya empezó otra operación, su propio aviso manda.
                    if v.pending_gen == gen {
                        v.notice(text, false, cx);
                    }
                });
            }
        })
        .detach();
    }

    /// Resuelve lo pendiente con el listado actual y, si algo sigue esperando, arma el tope de 3 s.
    fn wait_listing(&mut self, cx: &mut Context<Self>) {
        self.pending_gen += 1;
        let gen = self.pending_gen;
        self.resolve_pending(cx);
        if !self.pending_select.is_empty() || self.pending_focus.is_some() {
            // Un solo temporizador, de un solo uso: solo existe mientras se espera el listado (nada en reposo).
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(PENDING_MAX).await;
                let _ = this.update(cx, |v, cx| {
                    if v.pending_gen == gen
                        && (!v.pending_select.is_empty() || v.pending_focus.is_some())
                    {
                        (v.log)("arbol-ops: lo nuevo no llegó al listado en 3 s".into());
                        v.apply_pending(true, cx);
                    }
                });
            })
            .detach();
        }
    }

    /// Si lo esperado ya está en el listado, lo selecciona y lo muestra.
    pub(super) fn resolve_pending(&mut self, cx: &mut Context<Self>) {
        self.apply_pending(false, cx);
    }

    /// `force` (tope de 3 s): se selecciona lo que haya llegado aunque falte algo.
    fn apply_pending(&mut self, force: bool, cx: &mut Context<Self>) {
        if !self.pending_select.is_empty() {
            let mut dirs: HashSet<String> = HashSet::new();
            for rel in &self.pending_select {
                let mut acc = String::new();
                for part in treeops::split_rel(rel)
                    .0
                    .split('/')
                    .filter(|p| !p.is_empty())
                {
                    acc = treeops::join_rel(&acc, part);
                    dirs.insert(acc.clone());
                }
            }
            for d in &dirs {
                self.model.set_expanded(d, true);
            }
            let present: HashSet<&str> = self.model.rows().iter().map(|r| &*r.path).collect();
            let found: Vec<String> = self
                .pending_select
                .iter()
                .filter(|r| present.contains(r.as_str()))
                .cloned()
                .collect();
            if found.len() == self.pending_select.len() || (force && !found.is_empty()) {
                self.select_many(&found);
                self.pending_select.clear();
                self.scroll_focus();
                cx.notify();
            } else if force {
                self.pending_select.clear();
            }
        }
        if let Some((idx, rel)) = self.pending_focus.clone() {
            let rows = self.model.rows();
            // El borrado llegó al listado cuando la fila ya no está.
            if force || !rows.iter().any(|r| *r.path == rel) {
                let target = rows
                    .get(idx)
                    .or_else(|| rows.last())
                    .map(|r| r.path.to_string());
                match target {
                    Some(p) => self.sel.select_only(&p),
                    None => self.sel.clear(),
                }
                self.pending_focus = None;
                self.scroll_focus();
                cx.notify();
            }
        }
    }

    // ------------------------------------------------------------------ pie: progreso y avisos
    pub(super) fn render_footer(&self, cx: &mut Context<TreeView>) -> Option<AnyElement> {
        let t = cx.theme();
        let c = th::color;
        let progress = (self.inflight > 0).then(|| {
            let txt = match &self.active {
                Some(a) if a.p.total > 0 => {
                    let steps = if a.steps > 1 {
                        format!(" ({}/{})", a.step, a.steps)
                    } else {
                        String::new()
                    };
                    format!(
                        "{} {}/{}{steps}{}",
                        a.label,
                        a.p.n,
                        a.p.total,
                        size_text(a.p.bytes)
                    )
                }
                Some(a) => format!("{}…", a.label),
                None => "En cola…".to_string(),
            };
            let queued = if self.inflight > 1 {
                format!(" · {} en cola", self.inflight - 1)
            } else {
                String::new()
            };
            th::text(div().id("arbol-progreso"), t.text.sm)
                .h(px(t.heights.tree_row))
                .flex_none()
                .px(px(t.space.s2))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .border_t(px(t.borders.hairline))
                .border_color(c(t.border.default))
                .text_color(c(t.fg.secondary))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(format!("{txt}{queued}")),
                )
                .child(
                    th::text(div().id("arbol-cancelar"), t.text.sm)
                        .flex_none()
                        .ml(px(t.space.s2))
                        .cursor_pointer()
                        .text_color(c(t.accent.text))
                        .hover(move |s| s.text_color(c(t.fg.primary)))
                        .child("Cancelar")
                        .on_click(
                            cx.listener(|this, _e: &ClickEvent, _w, cx| this.cancel_active(cx)),
                        ),
                )
                .into_any_element()
        });
        let notice = self.notice.as_ref().map(|(m, err)| {
            th::text(div().id("arbol-aviso"), t.text.sm)
                .flex_none()
                .px(px(t.space.s2))
                .py(px(t.space.s1))
                .border_t(px(t.borders.hairline))
                .border_color(c(t.border.default))
                .text_color(c(if *err {
                    t.status.error.fg
                } else {
                    t.fg.secondary
                }))
                .cursor_pointer()
                .child(m.clone())
                .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                    this.notice = None;
                    cx.notify();
                }))
                .into_any_element()
        });
        if progress.is_none() && notice.is_none() {
            return None;
        }
        Some(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .children(progress)
                .children(notice)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::size_text;

    #[test]
    fn el_tamano_copiado_se_muestra_legible() {
        assert_eq!(size_text(0), "");
        assert_eq!(size_text(10), " · 1 KB");
        assert_eq!(size_text(300 * 1024), " · 300 KB");
        assert_eq!(size_text(5 * 1024 * 1024), " · 5 MB");
        assert_eq!(size_text(1536 * 1024 * 1024), " · 1,5 GB");
    }
}
