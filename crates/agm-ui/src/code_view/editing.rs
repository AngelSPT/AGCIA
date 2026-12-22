//! Modo edición del visor (story 34): entrada y salida, teclado, ratón, `EntityInputHandler`, guardado y diálogos.
//! Es un submódulo de `code_view` para compartir el estado privado de [`CodeView`]. La lógica de texto (cursor,
//! selección, columnas) vive en `crate::edit` y es comprobable sin GPUI.
use super::*;
use agm_core::assist;
use agm_core::editor::{Warning, WriteOk};

/// Líneas de salto de AvPág/RePág en edición.
const PAGE: isize = 30;

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

fn eol_label(e: Eol) -> &'static str {
    match e {
        Eol::Lf => "LF",
        Eol::CrLf => "CRLF",
        Eol::Cr => "CR",
    }
}

impl CodeView {
    // ------------------------------------------------------------------ estado consultable
    /// Hay cambios sin guardar (el documento solo queda limpio tras un `WriteOk` válido).
    pub fn is_dirty(&self) -> bool {
        self.edit.as_ref().is_some_and(|e| e.doc.dirty)
    }
    pub fn has_dialog(&self) -> bool {
        self.dialog.is_some()
    }
    /// Vista del diálogo abierto, para que el espacio de trabajo la pinte sobre toda la ventana.
    pub fn dialog_view(&self) -> Option<Entity<DialogView>> {
        self.dialog.as_ref().map(|d| d.view.clone())
    }
    /// Story 52 (FR-37, §10.1 hipótesis 3a): cancela el diálogo abierto SIN ejecutar ninguna de sus opciones (equivale a «Cancelar»:
    /// el texto editado se conserva) y suelta su `ModalGuard`. Se usa al dejar de verse el visor (otra pestaña) y en «Recuperar
    /// terminal»: su diálogo se pinta y recibe teclas solo en la pestaña activa, pero cierra el `InputGate` de toda la ventana.
    pub fn dismiss_dialog(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(d) = self.dialog.take() else {
            return false;
        };
        (self.log)(format!(
            "editor: diálogo {:?} cancelado ({} dejó de verse o se recuperó el teclado)",
            d.kind, self.path
        ));
        self.staged = None;
        self.after_save = None;
        cx.emit(CodeEvent::DialogChanged);
        cx.notify();
        true
    }
    /// Entrega una tecla al diálogo abierto. `true` si lo había.
    pub fn dialog_key(&mut self, key: &str, shift: bool, cx: &mut Context<Self>) -> bool {
        let Some(d) = &self.dialog else { return false };
        d.view.update(cx, |v, cx| v.key(key, shift, cx));
        true
    }

    /// Story 47: el archivo (o una carpeta que lo contiene) se renombró o movió desde el árbol: la ruta de guardado pasa
    /// a la nueva sin tocar el documento ni sus cambios. Devuelve `true` si era el archivo de este visor.
    pub fn retarget(&mut self, from: &str, to: &str, cx: &mut Context<Self>) -> bool {
        let parked = self.retarget_parked(from, to, cx);
        let Some(new) = agm_core::treeops::retarget(&self.path, from, to) else {
            if parked {
                cx.emit(CodeEvent::FilesChanged);
                cx.notify();
            }
            return parked;
        };
        let old = self.path.clone();
        (self.log)(format!(
            "editor: {} -> {new} (renombrado o movido desde el arbol)",
            self.path
        ));
        self.dir = header_dir(&new, self.root.path().to_string());
        if let Some(h) = &self.hub {
            h.set(self.owner, Some(&new)); // Story 68: los eventos pasan a seguir la ruta nueva
        }
        self.reload_gen += 1; // las lecturas en vuelo de la ruta vieja ya no valen
        self.reviewed_sha = None;
        if self
            .dialog
            .as_ref()
            .is_some_and(|d| matches!(d.kind, DialogKind::Compare { .. } | DialogKind::Conflict))
        {
            self.dismiss_dialog(cx);
        }
        self.path = new.clone();
        self.completion = None;
        if let Some(st) = self.edit.as_mut() {
            st.hl = viewer::IncHighlighter::new(&new, &st.doc.line(0).unwrap_or_default());
        }
        self.files.rename(&old, &new); // story 136: la ranura sigue al archivo
        cx.emit(CodeEvent::FilesChanged);
        cx.notify();
        true
    }

    /// Story 47: el archivo se eliminó desde el árbol. Limpio: se cierra. Con cambios sin guardar (o un diálogo abierto):
    /// se conserva el texto, marcado «sin archivo»; guardar lo recrea (el flujo de conflicto ofrece «Sobrescribir»).
    pub fn file_deleted(&mut self, path: &str, cx: &mut Context<Self>) -> Gone {
        let parked = self.delete_parked(path, cx);
        if agm_core::treeops::under(&self.path, path).is_none() {
            if parked {
                cx.emit(CodeEvent::FilesChanged);
                cx.notify();
            }
            return Gone::No;
        }
        if !self.is_dirty() && self.dialog.is_none() {
            // story 136: con otros archivos abiertos solo se cierra la ranura; el visor se cierra al quedarse sin ninguno
            if self.files.len() > 1 {
                self.close_active_deleted(cx);
                return Gone::No;
            }
            return Gone::Close;
        }
        let name = self.name();
        self.set_notice(format!("Sin archivo: «{name}» se eliminó del disco. Tus cambios siguen aquí: guarda con Ctrl+S (Sobrescribir lo recrea) para no perderlos"), true, cx);
        Gone::Kept
    }

    pub(super) fn name(&self) -> String {
        self.path
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(&self.path)
            .to_string()
    }

    pub(super) fn set_notice(&mut self, text: String, error: bool, cx: &mut Context<Self>) {
        (self.log)(format!(
            "editor: {}{text}",
            if error { "error: " } else { "" }
        ));
        self.notice = Some(Notice { text, error });
        cx.notify();
    }

    // ------------------------------------------------------------------ entrar y salir
    /// Pasa al modo edición: relee el fichero con el núcleo del editor (hilo de fondo).
    pub fn begin_edit(&mut self, cx: &mut Context<Self>) {
        if self.read_only {
            self.set_notice("solo lectura: este archivo no se edita".into(), false, cx);
            return;
        }
        // Story 74 (S147): una imagen nunca entra en edición (ni `Ctrl+E`, ni la edición automática, ni el gancho de pruebas)
        if self.edit.is_some()
            || self.busy != Busy::No
            || !matches!(self.status, Status::Ready)
            || self.binary
            || self.static_title.is_some()
            || self.is_image()
        {
            return;
        }
        self.busy = Busy::Loading;
        self.notice = None;
        let (root, pool, path) = (self.root.clone(), self.pool.clone(), self.path.clone());
        let t0 = Instant::now();
        let ep = self.epoch;
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    agm_core::diag::catch_task(|| Document::load(&root, &path, &pool))
                        .and_then(|r| r)
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.epoch == ep {
                    v.edit_loaded(r, t0, cx)
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn edit_loaded(&mut self, r: Result<Document, String>, t0: Instant, cx: &mut Context<Self>) {
        self.edit_loaded_inner(r, t0, cx);
        self.ext_resume(cx);
    }

    fn edit_loaded_inner(
        &mut self,
        r: Result<Document, String>,
        t0: Instant,
        cx: &mut Context<Self>,
    ) {
        self.busy = Busy::No;
        let doc = match r {
            Ok(d) => d,
            Err(e) => {
                self.auto_edit = false;
                return self.set_notice(format!("no se pudo abrir para editar: {e}"), true, cx);
            }
        };
        let ms = t0.elapsed().as_secs_f64() * 1000.;
        let win1252 = doc
            .warnings
            .iter()
            .any(|w| matches!(w, Warning::AssumedWindows1252));
        let mut st = match EditState::new(doc, &self.path) {
            Ok(s) => Box::new(s),
            Err(m) => {
                self.auto_edit = false;
                return self.set_notice(format!("solo lectura: {m}"), true, cx);
            }
        };
        // el cursor parte de la línea que el visor tenía como referencia
        let line = self.cursor.min(st.doc.len_lines().saturating_sub(1));
        // Story 80: columna pedida por `goto` (una sola vez), acotada a la línea
        let col = self
            .goto_col
            .take()
            .map_or(0, |c| c.min(st.doc.line_len(line)));
        let at = st.doc.line_to_char(line) + col;
        st.set_cursor(at, false);
        if let Some(n) = self.mark_len.take() {
            st.set_cursor(at + n.min(st.doc.line_len(line).saturating_sub(col)), false);
            st.set_cursor(at, true); // cursor al inicio, ancla al final (ver `goto`)
        }
        (self.log)(format!("editor: {} listo para editar en {ms:.1} ms (lectura+decodificación; {} líneas, {}, {})", self.path, st.doc.len_lines(), st.doc.encoding.label(), eol_label(st.doc.eol)));
        if win1252 && self.auto_edit && !self.focus_on_open {
            // S87: al restaurar el layout no se abre un diálogo (robaría el foco): queda en solo lectura hasta «Editar».
            self.auto_edit = false;
            return self.set_notice(
                "solo lectura: el archivo no es UTF-8 (Windows-1252); pulsa «Editar» para editarlo"
                    .into(),
                false,
                cx,
            );
        }
        if win1252 {
            self.staged = Some(st);
            let body = format!(
                "«{}» no es UTF-8 válido. Se abrirá como Windows-1252 y se guardará con la misma codificación y los mismos finales de línea. Los caracteres que Windows-1252 no tiene no se podrán guardar sin convertir el archivo a UTF-8.",
                self.name()
            );
            return self.open_dialog(
                DialogKind::Windows1252,
                "Codificación Windows-1252".into(),
                body,
                vec![
                    Choice::new("Volver al visor", Tone::Normal),
                    Choice::new("Editar como Windows-1252", Tone::Normal),
                ],
                1,
                0,
                cx,
            );
        }
        self.install(st, cx);
    }

    fn install(&mut self, st: Box<EditState>, cx: &mut Context<Self>) {
        self.completion = None;
        // Story 68: lo que se acaba de leer es lo que se sabe del disco (hash del documento y su tope de lectura)
        self.disk = Some(DiskStamp::of_sha(
            st.doc.base_sha256.as_deref().unwrap_or(""),
            0,
        ));
        self.disk_cap = editor::EDIT_MAX + 1;
        self.ext = ExtState::Clean;
        self.reviewed_sha = None;
        self.ignored = None;
        self.edit = Some(st);
        self.hscroll = 0.;
        self.diff_refresh(cx); // story 142: marcas contra HEAD (hilo de fondo)
        self.reveal_cursor(cx);
        if self.pending_center {
            self.pending_center = false;
            self.center_cursor();
        }
        cx.notify();
    }

    /// Sale del modo edición (sin cambios pendientes) y relee el visor de solo lectura.
    fn leave_edit(&mut self, cx: &mut Context<Self>) {
        self.completion = None;
        self.stop_drag();
        self.edit = None;
        self.staged = None;
        self.notice = None;
        self.after_save = None;
        self.auto_edit = false; // elegido a propósito: no vuelve a editar solo
        self.restart_viewer(cx);
        cx.notify();
    }

    /// Continúa con `next` ahora que no quedan cambios pendientes.
    fn proceed(&mut self, next: Next, cx: &mut Context<Self>) {
        match next {
            Next::ExitEdit => self.leave_edit(cx),
            Next::Close => self.close_active_now(cx),
            // La vista sigue viva hasta resolver todos los archivos y, si
            // corresponde, la confirmación de procesos de la pestaña.
            Next::Batch(plan) => cx.emit(CodeEvent::Proceed(plan)),
        }
    }

    /// Antes de cerrar/sustituir el visor o salir del modo edición: si hay cambios, abre «¿Guardar?» y devuelve `true`
    /// (quien llama NO continúa; el visor emite `Proceed(next)` al resolverse). Sin cambios, `false`: continúa.
    pub fn guard(&mut self, next: Next, cx: &mut Context<Self>) -> bool {
        if self.dialog.is_some() {
            return true;
        }
        if !self.is_dirty() {
            return false;
        }
        if self.busy != Busy::No {
            return true;
        }
        (self.log)(format!(
            "editor: cambios sin guardar en {}: se pide confirmación ({next:?})",
            self.path
        ));
        let body = "Si no los guardas, se perderán.".to_string();
        let title = format!("¿Guardar los cambios de «{}»?", self.name());
        self.open_dialog(
            DialogKind::Discard(next),
            title,
            body,
            vec![
                Choice::new("Cancelar", Tone::Normal),
                Choice::new("Descartar", Tone::Danger),
                Choice::new("Guardar", Tone::Normal),
            ],
            2,
            0,
            cx,
        );
        true
    }

    /// × del visor y salida del modo edición: piden confirmación si hay cambios.
    pub(super) fn request(&mut self, next: Next, cx: &mut Context<Self>) {
        if self.guard(next.clone(), cx) {
            return;
        }
        self.proceed(next, cx);
    }

    // ------------------------------------------------------------------ diálogos
    pub(super) fn open_dialog(
        &mut self,
        kind: DialogKind,
        title: String,
        body: String,
        choices: Vec<Choice>,
        focus: usize,
        cancel: usize,
        cx: &mut Context<Self>,
    ) {
        (self.log)(format!("editor: diálogo {kind:?}"));
        let guard: ModalGuard = self.gate.block();
        let view = cx.new(|_| DialogView::new(title, body, choices, focus, cancel, Some(guard)));
        let sub = cx.subscribe(&view, |this, view, ev: &DialogEvent, cx| {
            if this.dialog.as_ref().is_none_or(|d| d.view != view) {
                return;
            }
            let DialogEvent::Choose(i) = ev;
            this.dialog_chosen(*i, cx);
        });
        self.dialog = Some(ActiveDialog {
            view,
            kind,
            _sub: sub,
        });
        cx.emit(CodeEvent::DialogChanged);
        cx.notify();
    }

    fn dialog_chosen(&mut self, i: usize, cx: &mut Context<Self>) {
        self.dialog_chosen_inner(i, cx);
        self.ext_resume(cx);
    }

    fn dialog_chosen_inner(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(d) = self.dialog.take() else { return };
        cx.emit(CodeEvent::DialogChanged);
        (self.log)(format!("editor: diálogo {:?} -> botón {i}", d.kind));
        match d.kind {
            DialogKind::Windows1252 => {
                let st = self.staged.take();
                if i == 1 {
                    if let Some(st) = st {
                        self.install(st, cx);
                    }
                } else {
                    self.auto_edit = false; // «Volver al visor»: solo lectura elegida
                }
            }
            DialogKind::Conflict => match i {
                1 => self.reload(cx),
                2 => {
                    let then = self.after_save.take();
                    self.save(
                        SaveOpts {
                            overwrite: true,
                            ..Default::default()
                        },
                        then,
                        cx,
                    );
                }
                3 => self.compare_disk(true, cx),
                _ => self.after_save = None,
            },
            DialogKind::Compare { conflict } => {
                if conflict {
                    self.show_conflict(false, cx);
                }
            }
            DialogKind::MixedEol => {
                if i == 1 {
                    self.confirm_eol = true;
                    let then = self.after_save.take();
                    self.save(SaveOpts::default(), then, cx);
                } else {
                    self.after_save = None;
                }
            }
            DialogKind::Unmappable(_) => {
                if i == 1 {
                    let mut then = self.after_save.take();
                    if let Some(st) = self.edit.as_mut() {
                        if let Err(e) = closing::convert_utf8(&mut st.doc, &mut then) {
                            return self.set_notice(format!("no se guardó: {e}"), true, cx);
                        }
                    }
                    self.save(SaveOpts::default(), then, cx);
                } else {
                    self.after_save = None;
                }
            }
            DialogKind::Multiple(plan) => {
                if let Some(plan) = plan.choose(i) {
                    cx.emit(CodeEvent::Proceed(plan));
                }
            }
            DialogKind::Discard(Next::Batch(plan)) if i == 1 => {
                if self.current_matches(&plan) {
                    cx.emit(CodeEvent::Proceed(plan.discard()));
                }
            }
            DialogKind::Discard(next) => match i {
                1 => {
                    (self.log)(format!("editor: cambios descartados en {}", self.path));
                    if let Some(st) = self.edit.as_mut() {
                        st.doc.dirty = false;
                    }
                    self.proceed(next, cx);
                }
                2 => self.save(SaveOpts::default(), Some(next), cx),
                _ => {}
            },
        }
        cx.notify();
    }

    // ------------------------------------------------------------------ guardar y recargar
    /// `Ctrl+S`: serializa en el hilo de la UI (con la codificación y los finales de línea del original) y escribe por
    /// el camino atómico del núcleo en un hilo de fondo. `then` = acción a continuar si el guardado termina bien.
    pub fn save(&mut self, opts: SaveOpts, then: Option<Next>, cx: &mut Context<Self>) {
        if self.busy != Busy::No || self.dialog.is_some() {
            return;
        }
        let mut opts = opts;
        opts.normalize_eol |= self.confirm_eol;
        let name = self.name();
        let batch = matches!(&then, Some(Next::Batch(_)));
        if let Some(Next::Batch(plan)) = &then {
            if !self.current_matches(plan) {
                return;
            }
        }
        // El guardado colectivo también debe detectar un borrado externo.
        let deleted = !batch && self.ext == ExtState::Deleted;
        let Some(st) = self.edit.as_mut() else { return };
        // Story 68: tras un borrado externo Guardar recrea el archivo (no debe existir: `create`); si reapareció, conflicto
        let base = if deleted { None } else { st.doc.base() };
        match st.doc.prepare_save(opts) {
            Err(SaveError::MixedEol) => {
                self.after_save = then;
                let (crlf, lf, cr) = st
                    .doc
                    .warnings
                    .iter()
                    .find_map(|w| {
                        if let Warning::MixedEol { crlf, lf, cr } = w {
                            Some((*crlf, *lf, *cr))
                        } else {
                            None
                        }
                    })
                    .unwrap_or((0, 0, 0));
                let body = format!("«{}» mezcla finales de línea ({crlf} CRLF, {lf} LF, {cr} CR). Guardar los normaliza todos a {}; el resto del contenido no cambia.", name, eol_label(st.doc.eol));
                self.open_dialog(
                    DialogKind::MixedEol,
                    "Finales de línea mezclados".into(),
                    body,
                    vec![
                        Choice::new("Cancelar", Tone::Normal),
                        Choice::new("Normalizar y guardar", Tone::Normal),
                    ],
                    0,
                    0,
                    cx,
                );
            }
            Err(SaveError::Unmappable(c)) => {
                self.after_save = then;
                let body = format!("El carácter «{c}» (U+{:04X}) no existe en Windows-1252. Puedes convertir el archivo a UTF-8 (cambia sus bytes) o cancelar y quitar ese carácter.", c as u32);
                self.open_dialog(
                    DialogKind::Unmappable(c),
                    "No cabe en Windows-1252".into(),
                    body,
                    vec![
                        Choice::new("Cancelar", Tone::Normal),
                        Choice::new("Convertir a UTF-8 y guardar", Tone::Normal),
                    ],
                    0,
                    0,
                    cx,
                );
            }
            Err(e) => self.set_notice(format!("no se guardó: {e}"), true, cx),
            Ok(p) => {
                self.busy = Busy::Saving;
                self.disk_gen += 1;
                self.after_save = then;
                let (root, pool, path) = (self.root.clone(), self.pool.clone(), self.path.clone());
                let (p2, t0, ep) = (p.clone(), Instant::now(), self.epoch);
                let reviewed = self.reviewed_sha.clone();
                let checked_overwrite = opts.overwrite && reviewed.is_some();
                let destination = path.clone();
                (self.log)(format!(
                    "editor: guardando {} ({} B{})",
                    self.path,
                    p.bytes.len(),
                    if opts.overwrite {
                        ", sobrescribiendo"
                    } else {
                        ""
                    }
                ));
                cx.spawn(async move |this, cx| {
                    let r = cx
                        .background_executor()
                        .spawn(async move {
                            // un pánico en el guardado no debe dejar «guardando…» para siempre (async_task no lo propaga)
                            agm_core::diag::catch_task(|| {
                                comparison::commit(
                                    &root,
                                    &path,
                                    &pool,
                                    &p2,
                                    base.as_deref(),
                                    opts.overwrite,
                                    reviewed.as_deref(),
                                )
                            })
                            .map_err(SaveError::Io)
                            .and_then(|r| r)
                        })
                        .await;
                    let _ = this.update(cx, |v, cx| {
                        if v.epoch == ep {
                            let r = if v.path == destination {
                                r
                            } else {
                                Err(SaveError::Io("la ruta cambió durante el guardado".into()))
                            };
                            v.save_done(p, r, t0, checked_overwrite, cx)
                        }
                    });
                })
                .detach();
                cx.notify();
            }
        }
    }

    fn save_done(
        &mut self,
        p: Prepared,
        r: Result<WriteOk, SaveError>,
        t0: Instant,
        reviewed: bool,
        cx: &mut Context<Self>,
    ) {
        self.save_done_inner(p, r, t0, reviewed, cx);
        self.ext_resume(cx);
    }

    fn save_done_inner(
        &mut self,
        p: Prepared,
        r: Result<WriteOk, SaveError>,
        t0: Instant,
        reviewed: bool,
        cx: &mut Context<Self>,
    ) {
        self.disk_gen += 1;
        self.busy = Busy::No;
        let mut then = self.after_save.take();
        let batch = matches!(&then, Some(Next::Batch(_)));
        let Some(st) = self.edit.as_mut() else { return };
        match closing::finish_write(&mut st.doc, &p, r, &mut then) {
            Ok(ok) => {
                let dirty = st.doc.dirty;
                // Story 68: el guardado propio es lo último que se sabe del disco: su eco no recarga ni avisa
                self.disk = Some(DiskStamp::of_sha(&ok.sha256, ok.size));
                self.disk_cap = editor::EDIT_MAX + 1;
                self.ext = ExtState::Clean;
                self.reviewed_sha = None;
                self.ignored = None;
                (self.log)(format!(
                    "editor: guardado {} WriteOk {} B sha256={} en {:.1} ms; limpio={}",
                    self.path,
                    ok.size,
                    ok.sha256,
                    t0.elapsed().as_secs_f64() * 1000.,
                    !st.doc.dirty
                ));
                self.confirm_eol = false;
                self.notice = None;
                self.diff_refresh(cx); // story 142: el guardado cambia el diff
                cx.emit(CodeEvent::Saved(self.path.clone()));
                if let Some(n) = then {
                    if dirty {
                        self.guard(n, cx);
                    } else {
                        self.proceed(n, cx);
                    }
                } else if batch && dirty {
                    self.set_notice(
                        "Cierre cancelado. Hay cambios nuevos sin guardar.".into(),
                        false,
                        cx,
                    );
                }
            }
            Err(SaveError::Conflict(m)) => {
                self.after_save = then;
                (self.log)(format!("editor: conflicto al guardar {}: {m}", self.path));
                if reviewed {
                    self.reviewed_sha = None;
                }
                self.show_conflict(reviewed, cx);
            }
            Err(e) => {
                // O8: un fallo de E/S (p. ej. el helper cayó a mitad) deja el documento SUCIO; el siguiente guardado
                // comprueba el disco (si ya tiene nuestros bytes, lo da por guardado; si no, ofrece sobrescribir/recargar).
                self.after_save = None;
                self.set_notice(format!("no se guardó: {e}. Los cambios siguen sin guardar; vuelve a intentarlo con Ctrl+S"), true, cx);
            }
        }
    }

    /// «Recargar»: descarta los cambios y abre la versión del disco (hilo de fondo), conservando línea de cursor y scroll.
    pub(super) fn reload(&mut self, cx: &mut Context<Self>) {
        if self.busy != Busy::No || self.dialog.is_some() {
            return;
        }
        self.busy = Busy::Loading;
        self.after_save = None;
        let (root, pool, path) = (self.root.clone(), self.pool.clone(), self.path.clone());
        let top = self.top_line_now();
        let (ep, gen) = (self.epoch, self.reload_gen);
        let rev = self.edit.as_ref().map(|st| st.doc.revision());
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    agm_core::diag::catch_task(|| Document::load(&root, &path, &pool))
                        .and_then(|r| r)
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.epoch != ep {
                    return;
                }
                v.busy = Busy::No;
                if v.reload_gen != gen || v.edit.as_ref().map(|st| st.doc.revision()) != rev {
                    v.set_notice(
                        "Se canceló la recarga porque cambió el documento.".into(),
                        true,
                        cx,
                    );
                } else {
                    match r {
                        Ok(d) if v.reviewed_sha.is_some() && d.base_sha256 != v.reviewed_sha => {
                            v.reviewed_sha = None;
                            v.show_conflict(true, cx);
                        }
                        Ok(d) => {
                            v.adopt_doc(d, None, top, false, cx);
                            v.set_notice("recargado desde disco".into(), false, cx);
                        }
                        Err(e) => v.set_notice(format!("no se pudo recargar: {e}"), true, cx),
                    }
                }
                v.ext_resume(cx);
            });
        })
        .detach();
        cx.notify();
    }

    // ------------------------------------------------------------------ cursor visible
    pub(super) fn metrics(&self) -> (f32, f32) {
        let t = agm_theme::active();
        let digits = self
            .edit
            .as_ref()
            .map_or(self.lines.len(), |e| e.doc.len_lines())
            .max(1)
            .to_string()
            .len()
            .max(3);
        (
            digits as f32 * super::gutter_style().size * t.fonts.mono_advance + t.space.s4,
            super::body_line(),
        )
    }

    /// Desplaza lo justo para que el cursor se vea (vertical por la lista; horizontal por `hscroll`).
    pub(super) fn reveal_cursor(&mut self, cx: &mut Context<Self>) {
        self.sync_edit_wrap();
        let Some(st) = self.edit.as_ref() else { return };
        if let Some((row, _)) = st.cursor_visual() {
            // con ajuste no hay desplazamiento horizontal: solo se baja/sube hasta la fila del cursor
            self.top_anchor = None;
            self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
            self.hscroll = 0.;
            return cx.notify();
        }
        let (line, col) = st.line_col(st.cursor);
        self.top_anchor = None;
        self.scroll.scroll_to_item(line, ScrollStrategy::Nearest);
        let raw = st.doc.line(line).unwrap_or_default();
        let (cw, (gutter, _)) = (if self.cw > 0. { self.cw } else { col_w() }, self.metrics());
        let x = edit::display_col(&raw, col) as f32 * cw;
        let t = agm_theme::active();
        let view_w = f32::from(self.body_bounds.get().size.width) - t.space.s3 - gutter;
        if view_w > cw * 4. {
            if x < self.hscroll {
                self.hscroll = (x - cw * 2.).max(0.);
            } else if x + cw * 2. > self.hscroll + view_w {
                self.hscroll = x + cw * 3. - view_w;
            }
        }
        cx.notify();
    }

    /// Deja al día el ajuste de línea del editor con el ancho actual; si cambió el ancho (divisor, ventana) o se conmutó,
    /// conserva la línea lógica que se veía arriba (story 58).
    pub(super) fn sync_edit_wrap(&mut self) {
        let cols = self.wrap_cols();
        let top = self.top_row();
        let (pending, hint) = (self.top_anchor, self.top_hint);
        let Some(st) = self.edit.as_mut() else { return };
        let before = st.wrap.as_ref().map(|w| (w.cols(), w.locate(top).0));
        st.sync_wrap(cols);
        let after = st.wrap.as_ref().map(|w| w.cols());
        if before.map(|b| b.0) != after {
            let line = pending.or(before.map(|b| b.1)).unwrap_or(hint);
            let row = st.wrap.as_ref().map_or(line, |w| w.first_row(line));
            self.pin_top(line, row);
        }
    }

    pub(super) fn touched(&mut self, cx: &mut Context<Self>) {
        self.completion = None;
        self.notice = self
            .notice
            .take()
            .filter(|n| !n.error || self.busy == Busy::Saving);
        self.reveal_cursor(cx);
    }

    // ------------------------------------------------------------------ teclado
    /// Teclado del modo edición. Las teclas de TEXTO no se atienden aquí: llegan por `EntityInputHandler`
    /// (`replace_text_in_range`; teclas muertas, AltGr, IME) para que no salgan duplicadas ni lleguen a tmux.
    /// `true` = tecla atendida (el visor detiene la propagación).
    pub(super) fn edit_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if self.dialog.is_some() {
            return true; // con un diálogo abierto, el espacio de trabajo reparte las teclas; aquí nada
        }
        if self.completion_key(&ev.keystroke, cx) {
            return true;
        }
        if ev.keystroke.key == "f5"
            && ev.keystroke.modifiers == Modifiers::default()
            && matches!(self.ext, ExtState::Changed(_))
        {
            self.compare_disk(false, cx);
            return true;
        }
        // Story 130 (FR-95): Ctrl+F/H/G, F3 y el teclado de la banda de buscar (solo con el foco en el editor)
        if self.edit.is_some() {
            if let Some(done) = self.find_key(ev, cx) {
                return done;
            }
        }
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        if self.edit.is_none() {
            return false;
        }
        if crate::keys::is_wrap_chord(ks) {
            // Alt+Z (o Alt+Mayús+Z): ajuste de línea (story 58). La variante con Mayús existe porque el overlay de NVIDIA
            // (GeForce Experience) captura Alt+Z a nivel de sistema y la tecla nunca llega a la app.
            self.toggle_wrap(cx);
            return true;
        }
        // Story 132 (FR-100): Alt+↑/↓ mueve y Ctrl+Alt+Shift+↑/↓ duplica las líneas. Son flechas (sin texto), así que no
        // chocan con AltGr, que produce carácter por WM_CHAR.
        if !m.platform && !m.function && m.alt && matches!(ks.key.as_str(), "up" | "down") {
            let dir = if ks.key == "up" {
                assist::Dir::Up
            } else {
                assist::Dir::Down
            };
            let dup = m.control && m.shift;
            if dup || (!m.control && !m.shift) {
                self.last_input.set(Some(Instant::now()));
                self.assist(
                    |d, sels, _| {
                        Some(if dup {
                            assist::dup_lines(d, sels, dir)
                        } else {
                            assist::move_lines(d, sels, dir)
                        })
                    },
                    cx,
                );
                return true;
            }
        }
        // Story 142 (FR-98): Alt+F5 / Alt+Mayús+F5 saltan al siguiente / anterior cambio de git
        if m.alt && !m.control && !m.platform && ks.key == "f5" {
            self.diff_jump(!m.shift, cx);
            return true;
        }
        // Story 134 (FR-101): Ctrl+D añade la siguiente coincidencia; Alt+Mayús+L selecciona todas (S306/S322)
        if !m.platform && !m.function {
            if m.control && !m.alt && !m.shift && ks.key == "d" {
                self.select_next(cx);
                return true;
            }
            if m.alt && m.shift && !m.control && ks.key == "l" {
                self.select_all_matches(cx);
                return true;
            }
        }
        // Ctrl+/ comenta o descomenta (en teclado español `/` es Mayús+7)
        if m.control && !m.alt && !m.platform && !m.function {
            let slash = (ks.key == "/" && !m.shift) || (ks.key == "7" && m.shift);
            if slash {
                self.toggle_comment(cx);
                return true;
            }
        }
        let Some(st) = self.edit.as_mut() else {
            return false;
        };
        if m.platform || m.alt || m.function {
            return false; // AltGr (Ctrl+Alt) y Alt: texto por WM_CHAR / WM_SYSCHAR
        }
        self.last_input.set(Some(Instant::now()));
        let (ctrl, shift) = (m.control, m.shift);
        let key = ks.key.as_str();
        let mut changed = false; // cambió el texto
                                 // movimiento: con varios cursores se aplica a cada uno (story 134)
        let moving = match key {
            "left" | "right" | "home" | "end" => true,
            "up" | "down" | "pageup" | "pagedown" => !ctrl,
            _ => false,
        };
        if moving {
            if st.multi() {
                st.each_sel(|s| move_key(s, key, ctrl, shift));
            } else {
                move_key(st, key, ctrl, shift);
            }
            self.touched(cx);
            return true;
        }
        match (key, ctrl) {
            ("backspace", _) => {
                // Story 132: Retroceso dentro de un par vacío borra ambos
                let plan = if ctrl || st.preedit_active() {
                    None
                } else {
                    assist::backspace_pair(&st.doc, &st.assist_sels().0)
                };
                changed = match plan {
                    Some(p) => st.apply_plan(&p).is_ok(),
                    None if st.multi() => st.delete_all(ctrl, false).is_ok(),
                    None => st.backspace(ctrl).is_ok(),
                };
            }
            ("delete", _) if st.multi() => changed = st.delete_all(ctrl, true).is_ok(),
            ("delete", _) => changed = st.delete(ctrl).is_ok(),
            ("enter", false) => {
                // Story 132: Intro con autoindentado (hereda la sangría y la sube tras `{`, `(`, `[`, `:`)
                let lang = assist::Lang::from_path(&self.path);
                let p = assist::enter(&st.doc, &st.assist_sels().0, lang);
                changed = st.apply_plan(&p).is_ok();
            }
            ("tab", false) if !shift && st.multi() => changed = st.insert_all("\t").is_ok(),
            ("tab", false) if !shift => changed = st.insert("\t").is_ok(),
            ("escape", false) => {
                if st.multi() {
                    // Story 134: Esc con varios cursores deja solo el principal (antes de quitar la selección)
                    st.collapse_cursors();
                } else if st.has_sel() {
                    let c = st.cursor;
                    st.set_cursor(c, false);
                } else {
                    cx.emit(CodeEvent::ReturnFocus);
                }
            }
            ("a", true) => st.select_all(),
            ("z", true) if !shift => changed = st.undo(),
            ("y", true) => changed = st.redo(),
            ("z", true) => changed = st.redo(),
            ("c", true) | ("x", true) => {
                if st.has_any_sel() {
                    cx.write_to_clipboard(ClipboardItem::new_string(st.selected_texts()));
                    if key == "x" {
                        changed = if st.multi() {
                            st.delete_all(false, true).is_ok()
                        } else {
                            st.insert("").is_ok()
                        };
                    }
                }
            }
            // Story 60 (FR-41 c): con una imagen (y sin texto) el editor no pega nada y lo avisa.
            ("v", true)
                if !agm_core::treeops::clipboard().has_text()
                    && agm_core::treeops::clipboard().has_image() =>
            {
                self.set_notice("El editor no puede pegar imágenes: pégala en el árbol de archivos o en una terminal".into(), false, cx);
            }
            ("v", true) => {
                if let Some(t) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    changed = if st.multi() {
                        st.insert_all(&t).is_ok()
                    } else {
                        st.insert(&t).is_ok()
                    };
                }
            }
            ("s", true) => {
                self.save(SaveOpts::default(), None, cx);
                return true;
            }
            ("e", true) => {
                self.request(Next::ExitEdit, cx);
                return true;
            }
            // texto (WM_CHAR/IME) y Ctrl+<otra> (p. ej. Ctrl+P de la paleta): no son nuestras
            _ => return false,
        }
        if changed {
            self.after_input(cx);
        }
        self.touched(cx);
        true
    }

    /// Story 132: aplica un comando asistido de `assist` (un único paso de deshacer). `f` devuelve `None` si el comando no
    /// aplica. `true` = se cambió el texto.
    fn assist(
        &mut self,
        f: impl FnOnce(&Document, &[assist::Sel], Option<assist::Lang>) -> Option<assist::Plan>,
        cx: &mut Context<Self>,
    ) -> bool {
        let lang = assist::Lang::from_path(&self.path);
        let Some(st) = self.edit.as_mut() else {
            return false;
        };
        let sels = st.assist_sels().0;
        let changed = match f(&st.doc, &sels, lang) {
            Some(p) => st.apply_plan(&p).is_ok() && !p.edits.is_empty(),
            None => false,
        };
        if changed {
            self.after_input(cx);
        }
        self.touched(cx);
        changed
    }

    /// Story 132 (FR-100): Ctrl+/ y el comando «Comentar o descomentar las líneas». Sin lenguaje de comentarios conocido
    /// (o JSON) avisa y no toca el texto.
    pub fn toggle_comment(&mut self, cx: &mut Context<Self>) {
        self.show_code_for_action(cx);
        if self.edit.is_none() {
            self.set_notice(
                "Activa el modo edición (Ctrl+E) para comentar líneas".into(),
                false,
                cx,
            );
            return;
        }
        self.last_input.set(Some(Instant::now()));
        let known = assist::Lang::from_path(&self.path)
            .and_then(|l| l.comment())
            .is_some();
        if !known {
            self.set_notice(
                "Este tipo de archivo no tiene sintaxis de comentarios conocida".into(),
                false,
                cx,
            );
            return;
        }
        self.assist(|d, sels, lang| assist::toggle_comment(d, sels, lang), cx);
    }

    /// Story 134 (FR-101): Ctrl+D y el comando «Seleccionar siguiente coincidencia». Con un cursor vacío selecciona la
    /// palabra; después añade la siguiente aparición. Avisa si no hay más.
    pub fn select_next(&mut self, cx: &mut Context<Self>) {
        self.show_code_for_action(cx);
        let Some(st) = self.edit.as_mut() else {
            return self.set_notice(
                "Activa el modo edición (Ctrl+E) para usar varios cursores".into(),
                false,
                cx,
            );
        };
        let had_sel = st.has_any_sel();
        if !st.select_next() {
            let msg = if had_sel {
                "No hay más coincidencias que seleccionar"
            } else {
                "No hay ninguna palabra bajo el cursor"
            };
            return self.set_notice(msg.into(), false, cx);
        }
        self.find.on = false;
        self.reveal_cursor(cx);
    }

    /// Story 134 (S306/S322): Alt+Mayús+L, selecciona todas las apariciones del texto seleccionado (o de la palabra).
    pub fn select_all_matches(&mut self, cx: &mut Context<Self>) {
        let Some(st) = self.edit.as_mut() else {
            return;
        };
        let n = st.select_all_occurrences();
        self.find.on = false;
        if n > 1 {
            self.set_notice(format!("{n} cursores"), false, cx);
        }
        self.reveal_cursor(cx);
    }

    /// Alt+Intro en la banda de buscar (S322, §17.5): un cursor por cada coincidencia vigente.
    pub(super) fn select_find_matches(&mut self, cx: &mut Context<Self>) {
        let Some(st) = self.edit.as_mut() else {
            return;
        };
        if !self.find.fresh(st.doc.revision()) || self.find.error.is_some() {
            return self.set_notice("Espera: la búsqueda no ha terminado".into(), false, cx);
        }
        let m = self.find.matches.clone();
        if m.is_empty() {
            return;
        }
        let n = st.select_ranges(&m);
        self.find.on = false;
        self.set_notice(format!("{n} cursores"), false, cx);
        self.reveal_cursor(cx);
    }

    /// Anota que hubo una edición de texto (marca de latencia y notificación al IME).
    fn after_input(&mut self, _cx: &mut Context<Self>) {
        self.last_input.set(Some(Instant::now()));
    }

    /// Texto confirmado por el sistema (WM_CHAR, tecla muerta ya compuesta, AltGr, IME, pegado del IME).
    fn commit_text(
        &mut self,
        range: Option<std::ops::Range<usize>>,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        // Un modal de la ventana puede dejar el foco en el editor. También
        // WM_CHAR/IME debe respetar su guard, aunque no pase por los atajos.
        if std::mem::take(&mut self.completion_space) && text == " " {
            return;
        }
        if self.gate.blocked() || self.dialog.is_some() || text.is_empty() {
            return;
        }
        if self.find.open && self.find.on {
            return self.find_text(text, cx); // la banda de buscar tiene el teclado
        }
        let Some(st) = self.edit.as_mut() else { return };
        // Las teclas de control (Enter, Tab, Retroceso) las atiende `edit_key`: aquí no deben duplicarse.
        if text.chars().all(|c| c.is_control()) {
            return;
        }
        let r = match range {
            Some(r) if st.preedit.is_empty() => {
                st.doc.utf16_to_char(r.start)..st.doc.utf16_to_char(r.end)
            }
            _ => st.sel(),
        };
        self.last_input.set(Some(Instant::now()));
        // Story 134: con varios cursores se escribe en todos (un paso de deshacer); un rango ajeno (IME) los descarta
        if st.multi() {
            if r == st.sel() && st.preedit.is_empty() {
                let mut ch = text.chars();
                let single = match (ch.next(), ch.next()) {
                    (Some(c), None) => Some(c),
                    _ => None,
                };
                let plan = single.and_then(|c| {
                    let lang = assist::Lang::from_path(&self.path);
                    assist::type_char(&st.doc, &st.assist_sels().0, c, lang)
                });
                let _ = match plan {
                    Some(p) => st.apply_plan(&p),
                    None => st.insert_typed(text),
                };
                self.touched(cx);
                return;
            }
            st.collapse_cursors();
        }
        // Story 132: pares de cierre al escribir un único carácter sobre la selección actual (no en IME ni al pegar)
        let mut ch = text.chars();
        if let (Some(c), None) = (ch.next(), ch.next()) {
            if r == st.sel() {
                let lang = assist::Lang::from_path(&self.path);
                if let Some(p) = assist::type_char(&st.doc, &st.assist_sels().0, c, lang) {
                    let _ = st.apply_plan(&p);
                    self.touched(cx);
                    return;
                }
            }
        }
        let trigger = text.chars().count() == 1 && st.preedit.is_empty() && r.is_empty();
        let changed = st.replace(r, text).is_ok();
        self.touched(cx);
        if changed && trigger {
            self.complete(false, cx);
        }
    }

    // ------------------------------------------------------------------ ratón
    /// Posición del texto bajo el puntero (fila `line` de la lista: visual con ajuste, lógica sin él).
    fn pos_at(&self, line: usize, x: Pixels) -> Option<usize> {
        let st = self.edit.as_ref()?;
        if let Some(w) = &st.wrap {
            let (gutter, _) = self.metrics();
            let cw = if self.cw > 0. { self.cw } else { col_w() };
            let dx = f32::from(x - self.body_bounds.get().origin.x)
                - agm_theme::active().space.s3
                - gutter;
            let (l, _) = w.locate(line);
            let (l, col) = w.to_logical(line, dx / cw, &st.doc.line(l)?);
            return Some(st.doc.line_to_char(l) + col);
        }
        let (gutter, _) = self.metrics();
        let t = agm_theme::active();
        let cw = if self.cw > 0. { self.cw } else { col_w() };
        let dx =
            f32::from(x - self.body_bounds.get().origin.x) - t.space.s3 - gutter + self.hscroll;
        let raw = st.doc.line(line)?;
        Some(st.doc.line_to_char(line) + edit::char_at_col(&raw, dx / cw))
    }

    /// Detiene el arrastre de selección y cancela al instante cualquier temporizador de auto-scroll.
    pub(super) fn stop_drag(&mut self) {
        self.dragging = false;
        self.drag_pos = None;
        if self.autoscroll_active {
            self.autoscroll_active = false;
            self.autoscroll_gen = self.autoscroll_gen.wrapping_add(1);
        }
    }

    fn click(&mut self, line: usize, e: &MouseDownEvent, cx: &mut Context<Self>) {
        if self.dialog.is_some() {
            return;
        }
        let Some(at) = self.pos_at(line, e.position.x) else {
            return;
        };
        self.find.on = false; // el teclado vuelve al texto (la banda sigue abierta)
        let Some(st) = self.edit.as_mut() else { return };
        let m = &e.modifiers;
        if m.control && !m.alt && !m.shift && !m.platform {
            st.add_cursor_at(at); // Story 134 (FR-101): Ctrl+clic añade un cursor
        } else if m.alt && m.shift && !m.control && !m.platform {
            st.begin_column(at); // Alt+Mayús+clic/arrastre: selección en columna
        } else {
            match e.click_count {
                2 => st.select_word_at(at),
                3.. => st.select_line_at(at),
                _ => st.set_cursor(at, m.shift),
            }
        }
        self.dragging = true;
        self.drag_pos = Some(e.position);
        if self.autoscroll_active {
            self.autoscroll_active = false;
            self.autoscroll_gen = self.autoscroll_gen.wrapping_add(1);
        }
        cx.notify();
    }

    fn drag(&mut self, line: usize, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !self.dragging || e.pressed_button != Some(MouseButton::Left) {
            if self.dragging {
                self.stop_drag();
            }
            return;
        }
        self.drag_pos = Some(e.position);
        self.sync_autoscroll(e.position.y, cx);
        let Some(at) = self.pos_at(line, e.position.x) else {
            return;
        };
        if let Some(st) = self.edit.as_mut() {
            let prev_cur = st.cursor;
            let prev_extra = st.extra.clone();
            if st.column_to(at) {
                if st.cursor != prev_cur || st.extra != prev_extra {
                    cx.notify();
                }
            } else if st.cursor != at {
                st.drag_to(at);
                cx.notify();
            }
        }
        cx.stop_propagation();
    }

    /// Arrastre sobre el cuerpo o fuera de `body_bounds` (en `Capture`): actualiza selección y arma/para el auto-scroll.
    pub(super) fn drag_move(
        &mut self,
        pos: Point<Pixels>,
        pressed: Option<MouseButton>,
        cx: &mut Context<Self>,
    ) {
        if !self.dragging || pressed != Some(MouseButton::Left) || self.dialog.is_some() {
            if self.dragging {
                self.stop_drag();
            }
            return;
        }
        self.drag_pos = Some(pos);
        self.sync_autoscroll(pos.y, cx);
        self.extend_drag_at_pos(pos, cx);
    }

    fn row_at_y(&self, y: Pixels) -> Option<usize> {
        let st = self.edit.as_ref()?;
        let n_rows = st.wrap.as_ref().map_or(st.doc.len_lines(), |w| w.rows());
        if n_rows == 0 {
            return None;
        }
        let b = self.body_bounds.get();
        let top_pad = agm_theme::active().space.s3;
        let list_top = f32::from(b.origin.y) + top_pad;
        let list_bottom = f32::from(b.origin.y + b.size.height);
        let (_, line_h) = self.metrics();
        let scroll_y = -f32::from(self.scroll.0.borrow().base_handle.offset().y);
        let clamped_y = clamp_drag_y(f32::from(y), list_top, list_bottom);
        Some(row_at_offset(clamped_y, list_top, scroll_y, line_h, n_rows))
    }

    /// Extiende la selección (normal o columna) hacia la posición `pos` en coordenadas de ventana.
    pub(super) fn extend_drag_at_pos(
        &mut self,
        pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(row) = self.row_at_y(pos.y) else {
            return false;
        };
        let Some(at) = self.pos_at(row, pos.x) else {
            return false;
        };
        let Some(st) = self.edit.as_mut() else {
            return false;
        };
        let prev_cur = st.cursor;
        let prev_extra = st.extra.clone();
        if st.column_to(at) {
            if st.cursor != prev_cur || st.extra != prev_extra {
                cx.notify();
                return true;
            }
            return false;
        }
        if st.cursor != at {
            st.drag_to(at);
            cx.notify();
            return true;
        }
        false
    }

    fn autoscroll_delta(&self, y: Pixels) -> i32 {
        if !self.dragging || self.dialog.is_some() || self.edit.is_none() {
            return 0;
        }
        let b = self.body_bounds.get();
        let top = f32::from(b.origin.y);
        let bottom = f32::from(b.origin.y + b.size.height);
        let (_, line_h) = self.metrics();
        drag_autoscroll_lines(f32::from(y), top, bottom, line_h)
    }

    fn scroll_drag_lines(&mut self, lines: i32) -> bool {
        use crate::scrollbar::ScrollSource;
        if lines == 0 {
            return false;
        }
        let (_, line_h) = self.metrics();
        let Some(m) = ScrollSource::metrics(&self.scroll, Axis::Vertical) else {
            return false;
        };
        let next = (m.offset + lines as f32 * line_h).clamp(0.0, m.max_offset());
        if (next - m.offset).abs() <= f32::EPSILON {
            return false;
        }
        self.scroll.0.borrow_mut().deferred_scroll_to_item = None;
        ScrollSource::scroll_to(&self.scroll, Axis::Vertical, next);
        self.top_anchor = None;
        true
    }

    fn sync_autoscroll(&mut self, y: Pixels, cx: &mut Context<Self>) {
        if self.autoscroll_delta(y) == 0 {
            if self.autoscroll_active {
                self.autoscroll_active = false;
                self.autoscroll_gen = self.autoscroll_gen.wrapping_add(1);
            }
            return;
        }
        if self.autoscroll_active {
            return;
        }
        self.autoscroll_active = true;
        self.autoscroll_gen = self.autoscroll_gen.wrapping_add(1);
        let gen = self.autoscroll_gen;
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(40))
                .await;
            let keep = this
                .update(cx, |v, cx| v.step_autoscroll(gen, cx))
                .unwrap_or(false);
            if !keep {
                break;
            }
        })
        .detach();
    }

    fn step_autoscroll(&mut self, gen: u64, cx: &mut Context<Self>) -> bool {
        if !self.dragging
            || !self.autoscroll_active
            || self.autoscroll_gen != gen
            || self.dialog.is_some()
            || self.edit.is_none()
        {
            return false;
        }
        let Some(pos) = self.drag_pos else {
            self.autoscroll_active = false;
            return false;
        };
        let lines = self.autoscroll_delta(pos.y);
        if lines == 0 {
            self.autoscroll_active = false;
            return false;
        }
        let scrolled = self.scroll_drag_lines(lines);
        let sel_changed = self.extend_drag_at_pos(pos, cx);
        if scrolled && !sel_changed {
            cx.notify();
        }
        true
    }

    // ------------------------------------------------------------------ pintado
    /// Mide el avance de una columna del tipo de letra del visor (solo cuando cambia la familia o el zoom).
    pub(super) fn measure(&mut self, window: &mut Window) {
        let fam = crate::fonts::terminal_family();
        if self.cw > 0. && fam == self.cw_family && self.cw_px == crate::zoom::size() {
            return;
        }
        let ts = window.text_system();
        let fid = ts.resolve_font(&font(fam));
        if let Ok(s) = ts.advance(fid, px(super::body_size()), 'M') {
            self.cw = f32::from(s.width);
            self.cw_family = fam;
            self.cw_px = crate::zoom::size();
        }
    }

    /// Fila visual `i` con el ajuste de línea activo: texto del tramo, selección y cursor en celdas del tramo, y número
    /// de línea solo en el primer tramo. Clic y arrastre llegan con el índice de FILA (`pos_at` lo traduce).
    fn wrapped_row(
        st: &edit::EditState,
        i: usize,
        (sel, preedit, cur_vis): (&std::ops::Range<usize>, &String, Option<(usize, usize)>),
        (gutter, line_h, cw): (f32, f32, f32),
        (marks, hunks): (
            Option<&[std::ops::Range<usize>]>,
            &[agm_core::linediff::Hunk],
        ),
        t: &agm_theme::Theme,
        cx: &mut Context<CodeView>,
    ) -> Stateful<Div> {
        let c = th::color;
        let rv = st.display_row(i);
        let (number, text, spans) = match &rv {
            Some(r) => (
                if r.first {
                    (r.line + 1).to_string()
                } else {
                    String::new()
                },
                r.text.clone(),
                r.spans.clone(),
            ),
            None => (String::new(), String::new(), Vec::new()),
        };
        let hl: Vec<(std::ops::Range<usize>, HighlightStyle)> = spans
            .iter()
            .map(|(r, col)| {
                (
                    r.clone(),
                    HighlightStyle {
                        color: Some(rgb(*col).into()),
                        ..Default::default()
                    },
                )
            })
            .collect();
        let mut content = div().relative().h(px(line_h)).w_full();
        if let Some(r) = &rv {
            let (ls, ll) = (st.doc.line_to_char(r.line), st.doc.line_len(r.line));
            let (rs, re) = (ls + r.seg.start, ls + r.seg.end);
            // coincidencias de la banda de buscar (detrás de la selección y del texto)
            for m in findbar::overlapping(marks.unwrap_or(&[]), rs, re) {
                let a = wrap::cells_of(&r.chars[..m.start.clamp(rs, re) - rs]);
                let b = wrap::cells_of(&r.chars[..m.end.clamp(rs, re) - rs]);
                if b > a {
                    content = content.child(
                        div()
                            .absolute()
                            .top_0()
                            .left(px(a as f32 * cw))
                            .w(px((b - a) as f32 * cw))
                            .h(px(line_h))
                            .bg(c(t.status.warn.fg).opacity(0.4)),
                    );
                }
            }
            // selección (detrás del texto): la parte que cae en este tramo, y el salto de línea como una celda más en el último
            if sel.start != sel.end {
                let a = wrap::cells_of(&r.chars[..sel.start.clamp(rs, re) - rs]);
                let mut b = wrap::cells_of(&r.chars[..sel.end.clamp(rs, re) - rs]);
                if r.last && sel.end > ls + ll && sel.start <= ls + ll {
                    b += 1;
                }
                if b > a {
                    content = content.child(
                        div()
                            .absolute()
                            .top_0()
                            .left(px(a as f32 * cw))
                            .w(px((b - a) as f32 * cw))
                            .h(px(line_h))
                            .bg(c(t.terminal.selection)),
                    );
                }
            }
            // Story 134: selecciones y cursores extra de esta fila (solo los visibles)
            let extras = st.extra_in(rs, re);
            for x in extras.iter().filter(|x| !x.is_empty()) {
                let a = wrap::cells_of(&r.chars[..x.start().clamp(rs, re) - rs]);
                let mut b = wrap::cells_of(&r.chars[..x.end().clamp(rs, re) - rs]);
                if r.last && x.end() > ls + ll && x.start() <= ls + ll {
                    b += 1;
                }
                if b > a {
                    content = content.child(
                        div()
                            .absolute()
                            .top_0()
                            .left(px(a as f32 * cw))
                            .w(px((b - a) as f32 * cw))
                            .h(px(line_h))
                            .bg(c(t.terminal.selection)),
                    );
                }
            }
            content = content.child(StyledText::new(SharedString::from(text)).with_highlights(hl));
            for x in extras {
                if x.head >= rs && (x.head < re || (x.head == re && r.last)) {
                    let xx = wrap::cells_of(&r.chars[..x.head - rs]) as f32 * cw;
                    content = content.child(
                        div()
                            .absolute()
                            .top_0()
                            .left(px(xx))
                            .w(px(t.borders.marker))
                            .h(px(line_h))
                            .bg(c(t.terminal.cursor)),
                    );
                }
            }
            if let Some((row, x)) = cur_vis.filter(|(row, _)| *row == i) {
                let x = x as f32 * cw;
                let _ = row;
                if !preedit.is_empty() {
                    content = content.child(
                        div()
                            .absolute()
                            .top_0()
                            .left(px(x))
                            .h(px(line_h))
                            .whitespace_nowrap()
                            .bg(c(t.bg.raised))
                            .text_color(c(t.fg.primary))
                            .child(preedit.clone()),
                    );
                } else {
                    content = content.child(
                        div()
                            .absolute()
                            .top_0()
                            .left(px(x))
                            .w(px(t.borders.marker))
                            .h(px(line_h))
                            .bg(c(t.terminal.cursor)),
                    );
                }
            }
        }
        let mark = rv
            .as_ref()
            .filter(|r| r.first)
            .and_then(|r| Self::margin_mark(hunks, r.line, st.doc.len_lines(), t, line_h));
        div()
            .id(("l", i))
            .relative()
            .h(px(line_h))
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .pl(px(t.space.s3))
            .children(mark)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _w, cx| this.click(i, e, cx)),
            )
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _w, cx| this.drag(i, e, cx)))
            .child(
                th::text(div(), super::gutter_style())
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
                    .child(content),
            )
    }

    /// Cuerpo del modo edición: lista de líneas con selección, cursor y texto resaltado, más el registro del
    /// `EntityInputHandler` en cada pintado.
    pub(super) fn render_edit_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let c = th::color;
        let (gutter, line_h) = self.metrics();
        self.sync_edit_wrap();
        let hscroll = self.hscroll;
        let cw = if self.cw > 0. { self.cw } else { col_w() };
        // con ajuste de línea la lista tiene una fila por tramo visual; sin él, una por línea
        let n = self.edit.as_ref().map_or(0, |e| {
            e.wrap.as_ref().map_or(e.doc.len_lines(), |w| w.rows())
        });
        let ent = cx.entity();
        let (focus, bb) = (self.focus.clone(), self.body_bounds.clone());
        let marks = self.find_marks();
        let hunks = self.diff.hunks.clone();
        let (li, lat) = (self.last_input.clone(), self.lat_ms.clone());
        let (r0, frames) = (self.render_t0.clone(), self.frame_ms.clone());
        r0.set(Some(Instant::now()));
        let dragging = self.dragging;
        let list = uniform_list(
            "editor-lineas",
            n,
            cx.processor(
                move |this: &mut CodeView,
                      range: std::ops::Range<usize>,
                      _w: &mut Window,
                      cx: &mut Context<CodeView>| {
                    let Some(st) = this.edit.as_mut() else {
                        return Vec::new();
                    };
                    // resaltado incremental: hasta la última línea visible + margen, con presupuesto de tiempo por fotograma
                    let last_line = st
                        .wrap
                        .as_ref()
                        .map_or(range.end, |w| w.locate(range.end).0 + 1);
                    if !st.highlight(last_line + edit::HL_MARGIN, edit::HL_BUDGET) {
                        cx.notify(); // sigue pendiente: otro fotograma
                    }
                    let sel = st.sel();
                    let preedit = st.preedit.clone();
                    let cur = st.cursor;
                    let cur_vis = st.cursor_visual();
                    range
                        .map(|i| {
                            if st.wrap.is_some() {
                                return Self::wrapped_row(
                                    st,
                                    i,
                                    (&sel, &preedit, cur_vis),
                                    (gutter, line_h, cw),
                                    (marks.as_ref().map(|m| m.as_slice()), hunks.as_slice()),
                                    t,
                                    cx,
                                );
                            }
                            let (text, spans) = st.display_line(i);
                            let raw = st.doc.line(i).unwrap_or_default();
                            let ls = st.doc.line_to_char(i);
                            let ll = st.doc.line_len(i);
                            let hl: Vec<(std::ops::Range<usize>, HighlightStyle)> = spans
                                .iter()
                                .map(|(r, col)| {
                                    (
                                        r.clone(),
                                        HighlightStyle {
                                            color: Some(rgb(*col).into()),
                                            ..Default::default()
                                        },
                                    )
                                })
                                .collect();
                            let mut content =
                                div().relative().left(px(-hscroll)).h(px(line_h)).w_full();
                            // coincidencias de la banda de buscar (detrás de la selección y del texto)
                            for m in findbar::overlapping(
                                marks.as_ref().map_or(&[][..], |m| m.as_slice()),
                                ls,
                                ls + ll,
                            ) {
                                let a = edit::display_col(&raw, m.start.saturating_sub(ls).min(ll));
                                let b = edit::display_col(&raw, m.end.saturating_sub(ls).min(ll));
                                if b > a {
                                    content = content.child(
                                        div()
                                            .absolute()
                                            .top_0()
                                            .left(px(a as f32 * cw))
                                            .w(px((b - a) as f32 * cw))
                                            .h(px(line_h))
                                            .bg(c(t.status.warn.fg).opacity(0.4)),
                                    );
                                }
                            }
                            // selección (detrás del texto)
                            if sel.start < ls + ll + 1 && sel.end > ls && sel.start != sel.end {
                                let a =
                                    edit::display_col(&raw, sel.start.saturating_sub(ls).min(ll));
                                let mut b =
                                    edit::display_col(&raw, sel.end.saturating_sub(ls).min(ll));
                                if sel.end > ls + ll {
                                    b += 1; // el salto de línea seleccionado se ve como una celda más
                                }
                                content = content.child(
                                    div()
                                        .absolute()
                                        .top_0()
                                        .left(px(a as f32 * cw))
                                        .w(px((b - a) as f32 * cw))
                                        .h(px(line_h))
                                        .bg(c(t.terminal.selection)),
                                );
                            }
                            // Story 134: selecciones y cursores extra de esta línea (solo los visibles)
                            let extras = st.extra_in(ls, ls + ll + 1);
                            for x in extras.iter().filter(|x| !x.is_empty()) {
                                if x.start() < ls + ll + 1 && x.end() > ls {
                                    let a = edit::display_col(
                                        &raw,
                                        x.start().saturating_sub(ls).min(ll),
                                    );
                                    let mut b =
                                        edit::display_col(&raw, x.end().saturating_sub(ls).min(ll));
                                    if x.end() > ls + ll {
                                        b += 1;
                                    }
                                    content = content.child(
                                        div()
                                            .absolute()
                                            .top_0()
                                            .left(px(a as f32 * cw))
                                            .w(px((b - a) as f32 * cw))
                                            .h(px(line_h))
                                            .bg(c(t.terminal.selection)),
                                    );
                                }
                            }
                            content = content.child(
                                StyledText::new(SharedString::from(text)).with_highlights(hl),
                            );
                            for x in extras {
                                if x.head >= ls && x.head <= ls + ll {
                                    let xx = edit::display_col(&raw, x.head - ls) as f32 * cw;
                                    content = content.child(
                                        div()
                                            .absolute()
                                            .top_0()
                                            .left(px(xx))
                                            .w(px(t.borders.marker))
                                            .h(px(line_h))
                                            .bg(c(t.terminal.cursor)),
                                    );
                                }
                            }
                            if cur >= ls && cur <= ls + ll {
                                let x = edit::display_col(&raw, cur - ls) as f32 * cw;
                                if !preedit.is_empty() {
                                    content = content.child(
                                        div()
                                            .absolute()
                                            .top_0()
                                            .left(px(x))
                                            .h(px(line_h))
                                            .whitespace_nowrap()
                                            .bg(c(t.bg.raised))
                                            .text_color(c(t.fg.primary))
                                            .child(preedit.clone()),
                                    );
                                } else {
                                    content = content.child(
                                        div()
                                            .absolute()
                                            .top_0()
                                            .left(px(x))
                                            .w(px(t.borders.marker))
                                            .h(px(line_h))
                                            .bg(c(t.terminal.cursor)),
                                    );
                                }
                            }
                            let mark = Self::margin_mark(&hunks, i, st.doc.len_lines(), t, line_h);
                            div()
                                .id(("l", i))
                                .relative()
                                .h(px(line_h))
                                .w_full()
                                .flex()
                                .flex_row()
                                .items_center()
                                .pl(px(t.space.s3))
                                .children(mark)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, e: &MouseDownEvent, _w, cx| {
                                        this.click(i, e, cx)
                                    }),
                                )
                                .on_mouse_move(cx.listener(
                                    move |this, e: &MouseMoveEvent, _w, cx| this.drag(i, e, cx),
                                ))
                                .child(
                                    th::text(div(), super::gutter_style())
                                        .w(px(gutter))
                                        .flex_none()
                                        .pr(px(t.space.s4))
                                        .flex()
                                        .justify_end()
                                        .text_color(c(t.fg.muted))
                                        .child((i + 1).to_string()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .cursor_text()
                                        .child(content),
                                )
                        })
                        .collect()
                },
            ),
        )
        .track_scroll(&self.scroll)
        .flex_1()
        .min_h_0();
        div()
            .flex_1()
            .min_h_0()
            .relative()
            .flex()
            .flex_col()
            .pt(px(t.space.s3))
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _w, cx| {
                this.drag_move(e.position, e.pressed_button, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _e: &MouseUpEvent, _w, _cx| this.stop_drag()),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _e: &MouseUpEvent, _w, _cx| this.stop_drag()),
            )
            // Story 70: barra superpuesta solo sobre la lista; arrastrarla no toca cursor, selección ni foco.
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
            .child(
                // registra la caja y el `EntityInputHandler` en cada pintado; mide la latencia tecla→pintado
                canvas(
                    {
                        let bb = bb.clone();
                        move |b, _w, _cx| {
                            bb.set(b);
                            b
                        }
                    },
                    move |b, _s, w, cx| {
                        w.handle_input(&focus, ElementInputHandler::new(b, ent.clone()), cx);
                        if dragging {
                            let e_move = ent.clone();
                            w.on_mouse_event(move |ev: &MouseMoveEvent, phase, _w, cx| {
                                if phase != DispatchPhase::Capture {
                                    return;
                                }
                                e_move.update(cx, |this, cx| {
                                    this.drag_move(ev.position, ev.pressed_button, cx);
                                });
                            });
                            let e_up = ent.clone();
                            w.on_mouse_event(move |ev: &MouseUpEvent, phase, _w, cx| {
                                if phase == DispatchPhase::Capture && ev.button == MouseButton::Left
                                {
                                    e_up.update(cx, |this, _cx| this.stop_drag());
                                }
                            });
                        }
                        if let Some(t0) = li.take() {
                            lat.borrow_mut().push(t0.elapsed().as_secs_f64() * 1000.);
                            if let Some(r) = r0.take() {
                                frames.borrow_mut().push(r.elapsed().as_secs_f64() * 1000.);
                            }
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            .children(self.completion_view(cx))
            .into_any_element()
    }

    /// Texto de estado de la cabecera en modo edición.
    pub(super) fn edit_info(&self) -> Option<String> {
        let st = self.edit.as_ref()?;
        Some(format!(
            "{} · {} · {} · {} líneas{}",
            st.hl.language,
            st.doc.encoding.label(),
            eol_label(st.doc.eol),
            st.doc.len_lines(),
            if st.wrap.is_some() { " · ajuste" } else { "" }
        ))
    }

    // ------------------------------------------------------------------ ganchos de prueba
    /// Pasos de `AGM_TEST_SCRIPT` que el espacio de trabajo reenvía al visor activo (feature `test-hooks`).
    #[cfg(feature = "test-hooks")]
    pub fn test_step(&mut self, op: &str, arg: &str, cx: &mut Context<Self>) {
        let log = self.log.clone();
        match op {
            "edit" => self.begin_edit(cx),
            "eexit" => self.request(Next::ExitEdit, cx),
            "eclose" => self.request(Next::Close, cx),
            // texto por el camino de WM_CHAR/IME (teclas muertas, AltGr): `etype:texto` (sin escapes)
            "etype" => self.commit_text(None, &arg.replace("\\n", "\n"), cx),
            // composición del IME: `epreedit:texto` (vacío = limpiar)
            "epreedit" => {
                if let Some(st) = self.edit.as_mut() {
                    st.preedit = arg.to_string();
                }
                cx.notify();
            }
            // tecla especial/atajo: `ekey:ctrl+s`, `ekey:shift+left`, `ekey:enter`
            "ekey" => {
                let mut m = Modifiers::default();
                let mut key = "";
                for p in arg.split('+') {
                    match p {
                        "ctrl" => m.control = true,
                        "shift" => m.shift = true,
                        "alt" => m.alt = true,
                        k => key = k,
                    }
                }
                let ev = KeyDownEvent {
                    keystroke: Keystroke {
                        modifiers: m,
                        key: key.to_string(),
                        key_char: None,
                    },
                    is_held: false,
                    prefer_character_input: false,
                };
                self.edit_key(&ev, cx);
            }
            // `ecursor:<línea>:<columna>` (base 1 como en pantalla)
            "ecursor" => {
                let (l, col) = arg.split_once(':').unwrap_or(("1", "1"));
                if let Some(st) = self.edit.as_mut() {
                    let l = l
                        .parse::<usize>()
                        .unwrap_or(1)
                        .saturating_sub(1)
                        .min(st.doc.len_lines().saturating_sub(1));
                    let at = st.doc.line_to_char(l)
                        + col
                            .parse::<usize>()
                            .unwrap_or(1)
                            .saturating_sub(1)
                            .min(st.doc.line_len(l));
                    st.set_cursor(at, false);
                }
                self.reveal_cursor(cx);
            }
            "esave" => self.save(SaveOpts::default(), None, cx),
            // story 136: `fslot:<n>` activa la ranura n (base 1), `fclose:<n>` la cierra (0 = la activa), `freopen`,
            // `fback`/`fforward` (historial) y `fstate` (ranuras, activa, cambios y cursor al log)
            "fslot" => {
                if let Some(i) = arg.parse::<usize>().ok().and_then(|n| n.checked_sub(1)) {
                    self.activate_slot(i, cx);
                }
            }
            "fclose" => {
                let n = arg.parse::<usize>().unwrap_or(0);
                match n.checked_sub(1) {
                    Some(i) => self.close_slot(i, cx),
                    None => self.request(Next::Close, cx),
                }
            }
            "freopen" => {
                self.reopen_closed(cx);
            }
            "fback" | "fforward" => {
                self.navigate(op == "fback", cx);
            }
            // QA 144: `mdstate` registra el estado de la vista previa de Markdown y el contador de repintados del panel
            "mdstate" => {
                let msg = match self.preview.as_ref().filter(|p| p.mode != mdpreview::Mode::Source) {
                    Some(p) => format!(
                        "vista previa: abierta modo={:?} gen={} recortada={} bloques={} bloque_superior={} sincronizado={:?} top_hint={} renders_md={}",
                        p.mode,
                        p.gen(),
                        p.clipped(),
                        p.md().read(cx).doc().blocks.len(),
                        p.md().read(cx).top_block(),
                        p.synced(),
                        self.top_hint,
                        crate::md_view::RENDERS.load(std::sync::atomic::Ordering::Relaxed)
                    ),
                    None => "vista previa: cerrada".to_string(),
                };
                (log)(msg);
            }
            "mdtoggle" => self.toggle_md_preview(cx),
            "mdsplit" => self.toggle_md_split(cx),
            "fstate" => {
                let (l, c, _) = self.cur_pos();
                let slots: Vec<String> = self
                    .slot_paths()
                    .iter()
                    .map(|p| {
                        format!(
                            "{}{}",
                            p.rsplit(['/', '\\']).next().unwrap_or(p),
                            if self.slot_dirty(p) { "*" } else { "" }
                        )
                    })
                    .collect();
                (log)(format!(
                    "archivos: activa={} ranuras={:?} cursor={}:{} editando={} puede_deshacer={} cursores={} sucio_en_alguna={}",
                    self.path.rsplit(['/', '\\']).next().unwrap_or(&self.path),
                    slots,
                    l + 1,
                    c + 1,
                    self.edit.is_some(),
                    self.edit.as_ref().is_some_and(|e| e.doc.can_undo()),
                    self.edit.as_ref().map_or(0, |e| e.cursor_set().len()),
                    self.has_unsaved()
                ));
            }
            // story 134: `ecursoradd:<línea>:<col>` (como Ctrl+clic, base 1), `ecolumn:<l1>:<c1>:<l2>:<c2>` (como
            // Alt+Mayús+arrastre) y `etext` (texto y cursores al log)
            "ecursoradd" | "ecolumn" => {
                let n: Vec<usize> = arg.split(':').filter_map(|v| v.parse().ok()).collect();
                if let Some(st) = self.edit.as_mut() {
                    let at = |st: &edit::EditState, l: usize, c: usize| {
                        let l = l
                            .saturating_sub(1)
                            .min(st.doc.len_lines().saturating_sub(1));
                        st.doc.line_to_char(l) + c.saturating_sub(1).min(st.doc.line_len(l))
                    };
                    if op == "ecursoradd" && n.len() >= 2 {
                        let a = at(st, n[0], n[1]);
                        st.add_cursor_at(a);
                    } else if n.len() >= 4 {
                        let (a, b) = (at(st, n[0], n[1]), at(st, n[2], n[3]));
                        st.begin_column(a);
                        st.column_to(b);
                    }
                }
                cx.notify();
            }
            "etext" => {
                if let Some(st) = &self.edit {
                    let cs = st.cursor_set();
                    (log)(format!(
                        "texto={:?} cursores={} sels={:?} rev={}",
                        st.doc.text(),
                        cs.len(),
                        cs.sels()
                            .iter()
                            .map(|s| (s.anchor, s.head))
                            .collect::<Vec<_>>(),
                        st.doc.revision()
                    ));
                }
            }
            // story 130: `efind:<consulta>` abre la banda con esa consulta; `efindopt:case|word|regex` conmuta una opción;
            // `ereplace:<texto>` abre «reemplazar» con ese texto; `ereplall` y `erepl1` reemplazan; `efindstat` al log
            "efind" | "ereplace" => {
                self.open_find(op == "ereplace", cx);
                if op == "efind" {
                    self.find.query = arg.to_string();
                } else {
                    self.find.repl = arg.to_string();
                }
                self.find.follow = op == "efind";
                cx.notify();
            }
            "eqry" => {
                self.find.query = arg.to_string();
                self.find.follow = true;
                cx.notify();
            }
            "efindopt" => {
                match arg {
                    "case" => self.find.case = !self.find.case,
                    "word" => self.find.word = !self.find.word,
                    _ => self.find.regex = !self.find.regex,
                }
                self.find.follow = true;
                cx.notify();
            }
            "ereplall" => self.replace_now(true, cx),
            "erepl1" => self.replace_now(false, cx),
            "efindstat" => {
                let rev = self.edit.as_ref().map_or(0, |e| e.doc.revision());
                let sel = self.edit.as_ref().map(|e| e.sel()).unwrap_or(0..0);
                (log)(format!(
                    "buscar-estado: abierta={} teclado={} consulta={:?} reemplazo={:?} n={} vigente={} contador={:?} sel={:?}",
                    self.find.open,
                    self.find.on,
                    self.find.query,
                    self.find.repl,
                    self.find.matches.len(),
                    self.find.fresh(rev),
                    self.find.status(rev, &sel),
                    self.edit.as_ref().map(|e| e.line_col(e.cursor)),
                ));
            }
            // ajuste de línea: `ewrap` conmuta; `ewrap:on` / `ewrap:off` lo fija
            "ewrap" => {
                if arg.is_empty() || (arg == "on") != self.wrap_on {
                    self.toggle_wrap(cx);
                }
            }
            // elige un botón del diálogo abierto por su índice
            "edlg" => {
                let i = arg.parse().unwrap_or(0);
                if let Some(d) = &self.dialog {
                    d.view.update(cx, |v, cx| v.choose(i, cx));
                }
            }
            "edlgkey" => {
                self.dialog_key(arg, false, cx);
            }
            "ecomparestate" => {
                let state = self
                    .dialog
                    .as_ref()
                    .filter(|d| matches!(d.kind, DialogKind::Compare { .. }))
                    .map_or_else(|| "cerrada".into(), |d| d.view.read(cx).comparison_state());
                (log)(format!("comparación: estado={state}"));
            }
            // estado del editor al log
            "estate" => {
                let s = match &self.edit {
                    Some(st) => format!(
                        "edicion=si sucio={} cursor={:?} lineas={} enc={} eol={} diálogo={} ocupado={} ajuste={} filas={:?} cursor_visual={:?} sel={:?} fila_superior={}",
                        st.doc.dirty,
                        st.line_col(st.cursor),
                        st.doc.len_lines(),
                        st.doc.encoding.label(),
                        eol_label(st.doc.eol),
                        self.dialog.is_some(),
                        self.busy != Busy::No,
                        st.wrap.as_ref().map_or(0, |w| w.cols()),
                        st.wrap.as_ref().map(|w| w.rows()),
                        st.cursor_visual(),
                        st.sel(),
                        self.top_row()
                    ),
                    None => format!(
                        "edicion=no diálogo={} ocupado={} zoom={} cw={:.2} filas_visor={:?}",
                        self.dialog.is_some(),
                        self.busy != Busy::No,
                        crate::zoom::size(),
                        self.cw,
                        self.vwrap.as_ref().map(|w| w.rows())
                    ),
                };
                (log)(format!("editor-estado: {s}"));
            }
            // latencias tecla→pintado acumuladas (ms): n, p50, p99, max
            "elat" => {
                for (name, cell) in [
                    ("tecla-a-pintado", &self.lat_ms),
                    ("fotograma-editor", &self.frame_ms),
                ] {
                    let mut v = cell.borrow().clone();
                    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                    let q = |p: f64| {
                        v.get(((v.len() as f64 - 1.) * p).round().max(0.) as usize)
                            .copied()
                            .unwrap_or(0.)
                    };
                    (log)(format!(
                        "editor-latencia {name}: n={} p50={:.2} p99={:.2} max={:.2} ms",
                        v.len(),
                        q(0.5),
                        q(0.99),
                        v.last().copied().unwrap_or(0.)
                    ));
                    cell.borrow_mut().clear();
                }
            }
            // Story 74: zoom del modo imagen (`iz:in|out|fit|actual`), «Abrir como texto» y estado al log
            "iz" => {
                let cmd = match arg {
                    "in" => super::image::ImgCmd::In,
                    "out" => super::image::ImgCmd::Out,
                    "actual" => super::image::ImgCmd::Actual,
                    _ => super::image::ImgCmd::Fit,
                };
                self.image_cmd(cmd, None, cx);
            }
            "itext" => self.force_text(cx),
            "istate" => (log)(format!("imagen-estado: {}", self.image_state_line())),
            _ => (log)(format!("script: paso del editor desconocido {op}")),
        }
    }
}

// ---------------------------------------------------------------------- entrada de texto (WM_CHAR / IME)
impl EntityInputHandler for CodeView {
    fn text_for_range(
        &mut self,
        r: std::ops::Range<usize>,
        adj: &mut Option<std::ops::Range<usize>>,
        _w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let st = self.edit.as_ref()?;
        let (a, b) = (st.doc.utf16_to_char(r.start), st.doc.utf16_to_char(r.end));
        *adj = Some(st.doc.char_to_utf16(a)..st.doc.char_to_utf16(b));
        Some(st.doc.slice(a..b))
    }

    fn selected_text_range(
        &mut self,
        _ignore: bool,
        _w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let st = self.edit.as_ref()?;
        let s = st.sel();
        Some(UTF16Selection {
            range: st.doc.char_to_utf16(s.start)..st.doc.char_to_utf16(s.end),
            reversed: st.anchor > st.cursor,
        })
    }

    fn marked_text_range(
        &self,
        _w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<std::ops::Range<usize>> {
        let st = self.edit.as_ref()?;
        if st.preedit.is_empty() {
            return None;
        }
        let a = st.doc.char_to_utf16(st.cursor);
        Some(a..a + utf16_len(&st.preedit))
    }

    fn unmark_text(&mut self, _w: &mut Window, cx: &mut Context<Self>) {
        if let Some(st) = self.edit.as_mut() {
            st.preedit.clear();
        }
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        r: Option<std::ops::Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.reading_has_keyboard(window) {
            self.commit_text(r, text, cx);
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _r: Option<std::ops::Range<usize>>,
        new_text: &str,
        _sel: Option<std::ops::Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.reading_has_keyboard(window)
            || self.gate.blocked()
            || self.dialog.is_some()
            || (self.find.open && self.find.on)
        {
            return;
        }
        if let Some(st) = self.edit.as_mut() {
            st.preedit = new_text.to_string();
            self.completion = None;
        }
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _r: std::ops::Range<usize>,
        _eb: Bounds<Pixels>,
        _w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let st = self.edit.as_ref()?;
        let (line, col) = st.line_col(st.cursor);
        let raw = st.doc.line(line).unwrap_or_default();
        let (gutter, line_h) = self.metrics();
        let t = agm_theme::active();
        let cw = if self.cw > 0. { self.cw } else { col_w() };
        let b = self.body_bounds.get();
        let top =
            (-f32::from(self.scroll.0.borrow().base_handle.offset().y) / line_h).max(0.) as usize;
        // con ajuste: fila y celda visuales del cursor
        let (line, cells) = match st.cursor_visual() {
            Some((row, x)) => (row, x),
            None => (line, edit::display_col(&raw, col)),
        };
        let x = f32::from(b.origin.x) + t.space.s3 + gutter + cells as f32 * cw - self.hscroll;
        let y = f32::from(b.origin.y) + t.space.s3 + line.saturating_sub(top) as f32 * line_h;
        Some(Bounds::new(point(px(x), px(y)), size(px(cw), px(line_h))))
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

/// Movimiento de teclado de UN cursor (flechas, RePág, Inicio, Fin); con ajuste de línea va por filas visuales.
fn move_key(st: &mut edit::EditState, key: &str, ctrl: bool, shift: bool) {
    match key {
        "left" => st.left(ctrl, shift),
        "right" => st.right(ctrl, shift),
        "up" | "down" | "pageup" | "pagedown" => {
            let n = match key {
                "up" => -1,
                "down" => 1,
                "pageup" => -PAGE,
                _ => PAGE,
            };
            if !st.vertical_visual(n, shift) {
                st.vertical(n, shift)
            }
        }
        "home" => {
            if ctrl || !st.home_visual(shift) {
                st.home(ctrl, shift)
            }
        }
        _ => {
            if ctrl || !st.end_visual(shift) {
                st.end(ctrl, shift)
            }
        }
    }
}

/// Líneas de auto-scroll (negativo = arriba, positivo = abajo, 0 = dentro) según la distancia fuera de `top..=bottom`.
pub(super) fn drag_autoscroll_lines(y: f32, top: f32, bottom: f32, line_h: f32) -> i32 {
    if bottom <= top || line_h <= 0.0 {
        return 0;
    }
    let step = line_h * 1.5;
    if y < top {
        let dist = top - y;
        -((1 + (dist / step).floor() as i32).clamp(1, 4))
    } else if y > bottom {
        let dist = y - bottom;
        (1 + (dist / step).floor() as i32).clamp(1, 4)
    } else {
        0
    }
}

pub(super) fn clamp_drag_y(y: f32, list_top: f32, list_bottom: f32) -> f32 {
    if list_bottom <= list_top {
        list_top
    } else {
        y.clamp(list_top, (list_bottom - 1.0).max(list_top))
    }
}

pub(super) fn row_at_offset(
    clamped_y: f32,
    list_top: f32,
    scroll_y: f32,
    line_h: f32,
    n_rows: usize,
) -> usize {
    if n_rows == 0 || line_h <= 0.0 {
        return 0;
    }
    let rel = (clamped_y - list_top + scroll_y).max(0.0);
    ((rel / line_h).floor() as usize).min(n_rows - 1)
}

#[cfg(test)]
mod tests {
    use super::{clamp_drag_y, drag_autoscroll_lines, row_at_offset};

    #[test]
    fn autoscroll_dentro_de_limites_es_cero() {
        assert_eq!(drag_autoscroll_lines(100.0, 100.0, 500.0, 20.0), 0);
        assert_eq!(drag_autoscroll_lines(300.0, 100.0, 500.0, 20.0), 0);
        assert_eq!(drag_autoscroll_lines(500.0, 100.0, 500.0, 20.0), 0);
        assert_eq!(drag_autoscroll_lines(50.0, 100.0, 100.0, 20.0), 0);
        assert_eq!(drag_autoscroll_lines(50.0, 100.0, 500.0, 0.0), 0);
    }

    #[test]
    fn autoscroll_arriba_y_abajo_escala_de_1_a_4_lineas() {
        // Arriba (< top): negativo, -1..-4 según distancia
        assert_eq!(drag_autoscroll_lines(95.0, 100.0, 500.0, 20.0), -1);
        assert_eq!(drag_autoscroll_lines(65.0, 100.0, 500.0, 20.0), -2);
        assert_eq!(drag_autoscroll_lines(35.0, 100.0, 500.0, 20.0), -3);
        assert_eq!(drag_autoscroll_lines(5.0, 100.0, 500.0, 20.0), -4);
        assert_eq!(drag_autoscroll_lines(-500.0, 100.0, 500.0, 20.0), -4);
        // Abajo (> bottom): positivo, 1..4 según distancia
        assert_eq!(drag_autoscroll_lines(505.0, 100.0, 500.0, 20.0), 1);
        assert_eq!(drag_autoscroll_lines(535.0, 100.0, 500.0, 20.0), 2);
        assert_eq!(drag_autoscroll_lines(565.0, 100.0, 500.0, 20.0), 3);
        assert_eq!(drag_autoscroll_lines(595.0, 100.0, 500.0, 20.0), 4);
        assert_eq!(drag_autoscroll_lines(1500.0, 100.0, 500.0, 20.0), 4);
    }

    #[test]
    fn fila_bajo_puntero_respeta_scroll_y_acota_limites() {
        let top = 100.0;
        let bottom = 500.0;
        let cy_top = clamp_drag_y(40.0, top, bottom);
        let cy_bot = clamp_drag_y(700.0, top, bottom);
        assert_eq!(row_at_offset(cy_top, top, 0.0, 20.0, 100), 0);
        assert_eq!(row_at_offset(cy_bot, top, 0.0, 20.0, 100), 19);
        // Al hacer scroll de 5 líneas (100 px), el borde superior e inferior avanzan 5 filas
        assert_eq!(row_at_offset(cy_top, top, 100.0, 20.0, 100), 5);
        assert_eq!(row_at_offset(cy_bot, top, 100.0, 20.0, 100), 24);
        // Archivo corto acota a última fila
        assert_eq!(row_at_offset(cy_bot, top, 0.0, 20.0, 8), 7);
    }
}
