//! Operaciones de archivo del árbol (story 47, FR-35): atajos, menú, arrastrar y soltar, confirmaciones, cola con
//! progreso y sincronía con el visor. La lógica decidible vive en `agm_core::treeops` (con tests); aquí solo se conecta
//! con GPUI. El modelo del árbol NO se muta a mano: tras cada operación se espera el listado del vigilante (el orden
//! FR-33 sale del listado) y se selecciona la fila nueva.
use super::name_input::{NameEvent, NameInput, Validator};
use super::{DragRow, TreeEvent, TreeView};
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
    Rename { rel: String, input: Entity<NameInput>, _sub: Subscription },
    New { parent: String, dir: bool, input: Entity<NameInput>, _sub: Subscription },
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

    fn open_dialog(&mut self, kind: DialogKind, title: String, body: String, choices: Vec<Choice>, cx: &mut Context<Self>) {
        (self.log)(format!("arbol-ops: dialogo: {title} | {body}"));
        let guard = self.gate.as_ref().map(|g| g.block());
        let view = cx.new(|_| DialogView::new(title, body, choices, 0, 0, guard));
        let sub = cx.subscribe(&view, |this, _v, ev: &DialogEvent, cx| {
            let DialogEvent::Choose(i) = ev;
            this.dialog_chosen(*i, cx);
        });
        self.dialog = Some(TreeDialog { view, kind, _sub: sub });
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
        self.model.rows().iter().find(|r| r.path == rel).cloned()
    }

    /// Carpeta (ruta relativa) donde actúan pegar y «nuevo»: la carpeta seleccionada, la del archivo seleccionado o la raíz.
    fn dir_for(&self, target: &Option<String>) -> String {
        match target {
            None => String::new(),
            Some(rel) => match self.row(rel) {
                Some(r) if r.is_dir => r.path,
                _ => treeops::split_rel(rel).0.to_string(),
            },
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
            Some(Editing::New { parent, dir, .. }) => Some(treeops::insertion_index(self.model.rows(), parent, "", *dir)),
            _ => None,
        }
    }

    pub(super) fn notice(&mut self, text: impl Into<String>, error: bool, cx: &mut Context<Self>) {
        let t = text.into();
        (self.log)(format!("arbol-ops: {}{t}", if error { "error: " } else { "" }));
        self.notice = Some((t, error));
        cx.notify();
    }

    // ------------------------------------------------------------------ acciones
    /// Ejecuta una acción sobre `target` (ruta relativa de la fila; `None` = la raíz).
    pub(super) fn do_op(&mut self, op: Op, target: Option<String>, w: &mut Window, cx: &mut Context<Self>) {
        self.notice = None;
        match op {
            Op::Copy | Op::Cut => {
                let Some(rel) = target else { return self.notice("Selecciona un archivo o una carpeta", false, cx) };
                let item = treeops::ClipItem { root: self.root.clone(), full: self.root.join(&rel) };
                let seq = treeops::clipboard().set(vec![item], op == Op::Cut);
                if seq == 0 {
                    return self.notice("No se pudo acceder al portapapeles de Windows (otra aplicación lo tiene abierto)", true, cx);
                }
                (self.log)(format!("arbol-ops: {} {} (portapapeles {seq})", if op == Op::Cut { "cortar" } else { "copiar" }, rel));
                cx.notify();
            }
            Op::Paste => {
                let dir = self.dir_for(&target);
                // `CF_HDROP` (archivos) va primero; si no hay, una imagen (recorte de pantalla) se guarda como PNG (story 59).
                let Some(clip) = treeops::clipboard().get() else { return self.paste_image(dir, cx) };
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
            Op::Delete => match target {
                Some(rel) => self.ask_delete(&rel, cx),
                None => self.notice("Selecciona un archivo o una carpeta", false, cx),
            },
            Op::Rename => match target {
                Some(rel) => self.start_rename(&rel, w, cx),
                None => self.notice("Selecciona un archivo o una carpeta", false, cx),
            },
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
        (self.log)(format!("arbol-ops: pegar imagen ({:?}, {} B) en «{dir}»", raw.kind, raw.bytes.len()));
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
                        v.select_when_listed(treeops::join_rel(&dir, &name), cx);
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
    pub(super) fn drop_external(&mut self, d: &ExternalPaths, target: Option<String>, _w: &mut Window, cx: &mut Context<Self>) {
        let paths: Vec<String> = d.paths().iter().map(|p| p.to_string_lossy().into_owned()).collect();
        let dir = self.dir_for(&target);
        (self.log)(format!("arbol-ops: soltar desde fuera {} elemento(s) en «{dir}»", paths.len()));
        self.notice = None;
        match treeops::plan_paste(&self.root, &dir, &treeops::clip_from_paths(&paths, false, 0)) {
            Ok(job) => self.submit(job, cx),
            Err(m) => self.notice(m, true, cx),
        }
    }

    fn ask_delete(&mut self, rel: &str, cx: &mut Context<Self>) {
        let Some(r) = self.row(rel) else { return };
        let (title, body, label, _definitive) = treeops::delete_prompt(&self.root, &r.name, r.is_dir);
        self.open_dialog(DialogKind::Delete(treeops::plan_delete(&self.root, rel)), title, body, vec![Choice::new("Cancelar", Tone::Normal), Choice::new(&label, Tone::Danger)], cx);
    }

    /// Nombres de los hermanos de la carpeta `parent` (filas visibles: la carpeta está expandida).
    fn sibling_names(&self, parent: &str) -> Vec<String> {
        self.model.rows().iter().filter(|r| treeops::split_rel(&r.path).0 == parent).map(|r| r.name.clone()).collect()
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
        let validate = self.validator(&parent, Some(r.name.clone()));
        // Como VS Code: se selecciona el nombre sin la extensión (en carpetas, todo).
        let end = if r.is_dir { r.name.len() } else { r.name.rfind('.').filter(|i| *i > 0).unwrap_or(r.name.len()) };
        let name = r.name.clone();
        let input = cx.new(|cx| NameInput::new(&name, 0..end, validate, w, cx));
        let sub = cx.subscribe_in(&input, w, |this, _i, ev: &NameEvent, w, cx| this.name_done(ev, w, cx));
        self.selected = Some(rel.to_string());
        self.editing = Some(Editing::Rename { rel: rel.to_string(), input, _sub: sub });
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
        let sub = cx.subscribe_in(&input, w, |this, _i, ev: &NameEvent, w, cx| this.name_done(ev, w, cx));
        self.editing = Some(Editing::New { parent: parent.to_string(), dir, input, _sub: sub });
        if let Some(i) = self.new_slot_now() {
            self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    fn name_done(&mut self, ev: &NameEvent, w: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = self.editing.take() else { return };
        // Enter o Esc devuelven el foco al árbol; perderlo por un clic en otra parte (`Dismiss`) no lo roba.
        if !matches!(ev, NameEvent::Dismiss) {
            self.focus.focus(w, cx);
        }
        if let NameEvent::Submit(name) = ev {
            match ed {
                Editing::Rename { rel, .. } => {
                    if self.row(&rel).is_some_and(|r| r.name != *name) {
                        self.submit(treeops::plan_rename(&self.root, &rel, name), cx);
                    }
                }
                Editing::New { parent, dir, .. } => self.submit(treeops::plan_create(&self.root, &parent, name, dir), cx),
            }
        }
        cx.notify();
    }

    /// Soltar una fila arrastrada (o, de `None`, en el vacío = la raíz). Ctrl = copiar.
    pub(super) fn drop_on(&mut self, d: &DragRow, target: Option<String>, w: &mut Window, cx: &mut Context<Self>) {
        if d.root != self.root {
            return; // solo se mueve dentro del mismo árbol (S75)
        }
        let dir = self.dir_for(&target);
        let copy = w.modifiers().control;
        match treeops::plan_drop(&self.root, &d.rel, &dir, copy) {
            Ok(Some(job)) => self.submit(job, cx),
            Ok(None) => {}
            Err(m) => self.notice(m, true, cx),
        }
    }

    // ------------------------------------------------------------------ cola
    pub(super) fn submit(&mut self, job: Job, cx: &mut Context<Self>) {
        if self.runner.is_none() {
            self.runner = Some(OpsRunner::new(self.pool.clone(), self.ops_tx.clone(), self.notify.clone()));
        }
        let label = job.label.clone();
        (self.log)(format!("arbol-ops: {label} ({} paso(s)): {}", job.steps.len(), job.steps.iter().map(|s| format!("{:?} {:?} -> {}", s.req.op, s.req.src, s.req.dst)).collect::<Vec<_>>().join("; ")));
        let steps = job.steps.len();
        let id = self.runner.as_ref().expect("runner").submit(job);
        self.inflight += 1;
        if self.active.is_none() {
            self.active = Some(Active { id, label, step: 1, steps, p: FsProgress::default() });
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
                    let label = self.active.as_ref().filter(|a| a.id == id).map(|a| a.label.clone()).unwrap_or_default();
                    self.active = Some(Active { id, label, step, steps, p });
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
        let Some(e) = &r.error else {
            (self.log)(format!("arbol-ops: {} OK ({} elemento(s))", job.label, r.produced.len().max(job.deletes.len())));
            if !r.skipped.is_empty() {
                // WSL→Windows: los enlaces simbólicos no se copian (Windows no los admite en esa unidad); se avisa.
                let n = r.skipped.len();
                let keep = if r.kept_origin { "; el origen se conserva" } else { "" };
                self.notice(format!("Se omitió{} {n} enlace{} simbólico{} (Windows no {}){keep}", if n == 1 { "" } else { "ron" }, if n == 1 { "" } else { "s" }, if n == 1 { "" } else { "s" }, if n == 1 { "lo admite" } else { "los admite" }), false, cx);
            }
            // QA 48 D1: cortar degradado a copiar (`kept_origin`): no hay movimientos ni borrados que anunciar y el
            // portapapeles se conserva.
            let (moves, deletes): (&[(String, String)], &[String]) = if r.kept_origin { (&[], &[]) } else { (&job.moves, &job.deletes) };
            for (from, to) in moves {
                cx.emit(TreeEvent::Moved { from: from.clone(), to: to.clone() });
            }
            for d in deletes {
                cx.emit(TreeEvent::Deleted(d.clone()));
            }
            // Cortar y pegar vacía el portapapeles (como VS Code), si sigue siendo el mismo.
            if let (Some(seq), true) = (self.last_cut_seq, !r.kept_origin && (matches!(job.kind, JobKind::CutPaste) || !job.deletes.is_empty() && job.kind == JobKind::Paste)) {
                if treeops::clipboard().get().is_some_and(|c| c.seq == seq) {
                    treeops::clipboard().clear();
                }
                self.last_cut_seq = None;
            }
            if job.kind != JobKind::Delete {
                if let Some(it) = r.produced.first() {
                    let rel = treeops::join_rel(&job.target_dir, treeops::base_name(&it.dst));
                    self.select_when_listed(rel, cx);
                }
            }
            return;
        };
        let step = job.steps.get(r.failed_step);
        let name = step.and_then(|s| s.req.src.first().map(|p| treeops::base_name(p).to_string())).unwrap_or_default();
        let is_move = step.is_some_and(|s| matches!(s.req.op, FsOpKind::Move));
        if r.conflict() && is_move {
            // Mover sobre un nombre existente (S72): pregunta antes de reemplazar y reenvía con `replace`.
            let nombres = if e.conflicts.is_empty() { format!("«{name}»") } else { e.conflicts.iter().map(|c| format!("«{c}»")).collect::<Vec<_>>().join(", ") };
            let body = format!("Ya existe {nombres} en la carpeta de destino. Reemplazar sustituye el elemento existente por el que mueves.");
            self.open_dialog(DialogKind::Replace(job.clone()), "Reemplazar".into(), body, vec![Choice::new("Cancelar", Tone::Normal), Choice::new("Reemplazar", Tone::Danger)], cx);
        } else if r.norecycle() {
            // D1 (QA 46): Windows no tiene papelera para esa ubicación; se avisa antes de borrar de forma definitiva.
            let (title, body, label) = treeops::norecycle_prompt(&name);
            self.open_dialog(DialogKind::NoRecycle(job.clone()), title, body, vec![Choice::new("Cancelar", Tone::Normal), Choice::new(&label, Tone::Danger)], cx);
        } else if r.cancelled() {
            self.notice("Operación cancelada: lo ya copiado se queda en el destino", false, cx);
        } else {
            self.notice(treeops::describe_error(e), true, cx);
        }
    }

    // ------------------------------------------------------------------ selección de la fila nueva
    fn select_when_listed(&mut self, rel: String, cx: &mut Context<Self>) {
        self.pending_select = Some(rel);
        self.pending_gen += 1;
        let gen = self.pending_gen;
        self.resolve_pending(cx);
        if self.pending_select.is_some() {
            // Un solo temporizador, de un solo uso: solo existe mientras se espera el listado (nada en reposo).
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(PENDING_MAX).await;
                let _ = this.update(cx, |v, cx| {
                    if v.pending_gen == gen && v.pending_select.take().is_some() {
                        (v.log)("arbol-ops: la fila nueva no llegó al listado en 3 s".into());
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    /// Si la fila esperada ya está en el listado, la selecciona y la muestra.
    pub(super) fn resolve_pending(&mut self, cx: &mut Context<Self>) {
        let Some(rel) = self.pending_select.clone() else { return };
        let mut acc = String::new();
        for part in treeops::split_rel(&rel).0.split('/').filter(|p| !p.is_empty()) {
            acc = treeops::join_rel(&acc, part);
            self.model.set_expanded(&acc, true);
        }
        if let Some(i) = self.model.rows().iter().position(|r| r.path == rel) {
            self.selected = Some(rel);
            self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
            self.pending_select = None;
            cx.notify();
        }
    }

    // ------------------------------------------------------------------ pie: progreso y avisos
    pub(super) fn render_footer(&self, cx: &mut Context<TreeView>) -> Option<AnyElement> {
        let t = cx.theme();
        let c = th::color;
        let progress = (self.inflight > 0).then(|| {
            let txt = match &self.active {
                Some(a) if a.p.total > 0 => {
                    let steps = if a.steps > 1 { format!(" ({}/{})", a.step, a.steps) } else { String::new() };
                    format!("{} {}/{}{steps}{}", a.label, a.p.n, a.p.total, size_text(a.p.bytes))
                }
                Some(a) => format!("{}…", a.label),
                None => "En cola…".to_string(),
            };
            let queued = if self.inflight > 1 { format!(" · {} en cola", self.inflight - 1) } else { String::new() };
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
                .child(div().min_w_0().overflow_hidden().whitespace_nowrap().child(format!("{txt}{queued}")))
                .child(
                    th::text(div().id("arbol-cancelar"), t.text.sm)
                        .flex_none()
                        .ml(px(t.space.s2))
                        .cursor_pointer()
                        .text_color(c(t.accent.text))
                        .hover(move |s| s.text_color(c(t.fg.primary)))
                        .child("Cancelar")
                        .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| this.cancel_active(cx))),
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
                .text_color(c(if *err { t.status.error.fg } else { t.fg.secondary }))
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
        Some(div().flex().flex_col().flex_none().children(progress).children(notice).into_any_element())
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
