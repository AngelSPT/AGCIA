//! Story 68 (FR-50; architecture §10.5d): recarga del archivo abierto cuando otro programa lo cambia en disco.
//! Es un submódulo de `code_view` para compartir el estado privado de [`CodeView`]. La política, el eco, el debounce y
//! la conservación de línea son lógica pura de `agm_core::filewatch` (probada sin GPUI); aquí solo se cablea:
//! evento del hub -> debounce (un único temporizador por ráfaga) -> una comprobación en hilo de fondo -> decisión en
//! el hilo de la UI con el `dirty` de ESE instante (R33) -> recarga en el sitio, banda o aviso de borrado.
//! Visores inactivos: sin eventos no hay temporizadores, hilos ni watches.
use super::*;
use agm_core::filewatch::{self, Apply, DiskStamp, Due, ExtState, Obs, Observed};

/// Resultado de la comprobación de fondo: lo observado y, en edición, el documento ya construido si el disco cambió.
type Probe = Result<(Observed, Option<Document>), String>;

/// Reintentos seguidos ante un error transitorio (archivo bloqueado por un antivirus o por el otro programa).
const MAX_ERRS: u8 = 3;

/// Identificador único de visor para el hub.
pub(super) fn next_owner() -> u64 {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    N.fetch_add(1, Ordering::Relaxed)
}

impl CodeView {
    // ------------------------------------------------------------------ entrada de eventos
    /// El árbol de la pestaña avisa de que el sistema de ficheros tocó `paths` (rutas abiertas del hub).
    pub fn file_event(&mut self, paths: &[String], cx: &mut Context<Self>) {
        if !paths.contains(&self.path) {
            return;
        }
        self.hit(cx);
    }

    /// Anota un evento y arma (una sola vez por ráfaga) el temporizador del debounce.
    fn hit(&mut self, cx: &mut Context<Self>) {
        if self.deb.hit(Instant::now()) {
            self.arm_timer(cx);
        }
    }

    fn arm_timer(&mut self, cx: &mut Context<Self>) {
        if self.timer_armed {
            return;
        }
        self.timer_armed = true;
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(due) = this.update(cx, |v, _| v.deb.due(Instant::now())) else {
                    return;
                };
                match due {
                    Due::Idle => break,
                    Due::Wait(w) => cx.background_executor().timer(w).await,
                    Due::Fire => {
                        let _ = this.update(cx, |v, cx| {
                            v.timer_armed = false;
                            v.launch_probe(cx);
                        });
                        return;
                    }
                }
            }
            let _ = this.update(cx, |v, _| v.timer_armed = false);
        })
        .detach();
    }

    /// Comprobación única al enfocar el visor (S135): cubre los archivos sin cobertura del watch (carpetas ignoradas,
    /// fuera de raíz, modo degradado). Sin temporizador.
    pub(super) fn focus_check(&mut self, cx: &mut Context<Self>) {
        // QA 74 (R39): una imagen en WSL se releería entera (hasta 50 MB por el canal compartido del helper) en CADA
        // foco, porque el protocolo no tiene `stat`. Primero se pide solo el tamaño (`READ_FILE` con `max = 0`); la
        // comprobación completa solo si cambió o si no se pudo saber (borrado, error). Un cambio del mismo tamaño en un
        // archivo sin cobertura del watch se ve en el siguiente evento del hub, no al enfocar (asumido; ver docs/qa/74.md).
        if let (true, Root::Wsl { distro, .. }, Some(known)) =
            (self.is_image(), &self.root, self.disk.as_ref())
        {
            if self.probing {
                self.again = true;
                return;
            }
            let (distro, path, pool, size, gen) = (
                distro.clone(),
                self.path.clone(),
                self.pool.clone(),
                known.size,
                self.reload_gen,
            );
            let ep = self.epoch;
            cx.spawn(async move |this, cx| {
                let same = cx.background_executor().spawn(async move { matches!(pool.read_file(&distro, &path, 0), Ok((_, _, total)) if total == size) }).await;
                let _ = this.update(cx, |v, cx| {
                    if !same && gen == v.reload_gen && v.epoch == ep && v.is_image() {
                        v.launch_probe(cx);
                    }
                });
            })
            .detach();
            return;
        }
        self.launch_probe(cx);
    }

    /// Retoma una comprobación que hubo que aplazar (cargando, guardando, diálogo abierto).
    pub(super) fn ext_resume(&mut self, cx: &mut Context<Self>) {
        if self.again
            && !self.probing
            && self.busy == Busy::No
            && self.dialog.is_none()
            && self.staged.is_none()
            && matches!(self.status, Status::Ready)
        {
            self.again = false;
            self.launch_probe(cx);
        }
    }

    // ------------------------------------------------------------------ comprobación
    fn launch_probe(&mut self, cx: &mut Context<Self>) {
        if self.probing {
            self.again = true; // se repetirá al terminar (sin relecturas en cascada)
            return;
        }
        let Some(known) = self.disk.clone() else {
            return;
        };
        if self.busy != Busy::No
            || self.dialog.is_some()
            || self.staged.is_some()
            || !matches!(self.status, Status::Ready)
        {
            self.again = true;
            return;
        }
        self.probing = true;
        let (root, pool, path, cap, edit_mode, gen, dgen) = (
            self.root.clone(),
            self.pool.clone(),
            self.path.clone(),
            self.disk_cap,
            self.edit.is_some(),
            self.reload_gen,
            self.disk_gen,
        );
        let ep = self.epoch;
        cx.spawn(async move |this, cx| {
            let r: Probe = cx
                .background_executor()
                .spawn(async move {
                    filewatch::observe(&root, &path, &pool, Some(&known), cap).map(|o| {
                        // el documento se construye fuera del hilo de la UI y solo si el disco cambió de verdad
                        let doc = match &o {
                            Observed::Present {
                                stamp,
                                data: Some(d),
                                truncated,
                            } if edit_mode && stamp.sha256 != known.sha256 => {
                                Some(Document::from_bytes(d, *truncated, stamp.size))
                            }
                            _ => None,
                        };
                        (o, doc)
                    })
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.epoch == ep {
                    v.probed(r, gen, dgen, cap, cx)
                }
            });
        })
        .detach();
    }

    fn probed(&mut self, r: Probe, gen: u64, dgen: u64, cap: u64, cx: &mut Context<Self>) {
        self.probing = false;
        if gen != self.reload_gen {
            // el visor cambió de archivo mientras se leía: lectura obsoleta
            self.again = false;
            return;
        }
        if dgen != self.disk_gen {
            // QA 68: hubo un guardado (o una recarga) propio mientras se leía: lo leído puede ser anterior a él y
            // recargarlo revertiría lo recién guardado. Se descarta y se vuelve a comprobar.
            self.again = true;
            self.ext_resume(cx);
            return;
        }
        let again = std::mem::take(&mut self.again);
        let (obs, doc) = match r {
            Ok(v) => v,
            Err(e) => {
                (self.log)(format!(
                    "editor: no se pudo comprobar {} en disco: {e}",
                    self.path
                ));
                if self.ext_errs < MAX_ERRS {
                    self.ext_errs += 1;
                    self.hit(cx);
                }
                return;
            }
        };
        self.ext_errs = 0;
        // el modo (visor/edición) cambió mientras se leía: el hash ya no es comparable (tope distinto) o falta el documento
        let needs_doc = self.edit.is_some()
            && matches!(&obs, Observed::Present { stamp, .. } if self.disk.as_ref().is_some_and(|k| k.sha256 != stamp.sha256))
            && doc.is_none();
        let mode_ok = cap == self.disk_cap && !needs_doc;
        if self.busy != Busy::No
            || self.dialog.is_some()
            || self.staged.is_some()
            || self.disk.is_none()
            || !mode_ok
        {
            self.again = true; // cambió el estado mientras se leía (guardando, diálogo...): se vuelve a comprobar al terminar
            return;
        }
        self.apply_observed(obs, doc, cx);
        if again {
            self.hit(cx);
        }
    }

    /// Decide con el estado de la UI de ESTE instante (R33) y aplica.
    fn apply_observed(&mut self, obs: Observed, doc: Option<Document>, cx: &mut Context<Self>) {
        let Some(known) = self.disk.clone() else {
            return;
        };
        // QA 68 (R33): una composición IME en curso (preedit) aún no está en el documento pero es trabajo del usuario: se
        // trata como búfer con cambios (banda, nunca recarga) para que el texto confirmado no caiga en un documento nuevo.
        let dirty = self.is_dirty() || self.edit.as_ref().is_some_and(|e| !e.preedit.is_empty());
        let o = match &obs {
            Observed::Gone => Obs::Gone,
            Observed::Present { stamp, .. } => Obs::Present(stamp),
        };
        let (state, apply) =
            filewatch::decide(dirty, &known.sha256, self.ignored.as_deref(), &self.ext, o);
        let changed_state = state != self.ext;
        match (apply, obs) {
            (Apply::Nothing, Observed::Present { stamp, .. }) => {
                if stamp.sha256 == known.sha256 {
                    self.disk = Some(stamp); // mismo contenido (eco del guardado o `touch`): solo se aprende mtime/tamaño
                }
                self.ext = state;
            }
            (Apply::Nothing, Observed::Gone) => self.ext = state,
            (Apply::Reload, Observed::Present { stamp, .. }) => {
                (self.log)(format!(
                    "editor: {} cambió en disco: recarga en el sitio",
                    self.path
                ));
                self.reload_in_place(doc, stamp, cx);
                return;
            }
            (Apply::Banner, Observed::Present { stamp, .. }) => {
                // S139: un cambio externo con el MISMO contenido que el búfer no avisa; se adopta como base para no chocar al guardar
                let same = match (&doc, self.edit.as_ref()) {
                    (Some(n), Some(st)) => {
                        st.doc.text() == n.text()
                            && st.doc.eol == n.eol
                            && st.doc.encoding == n.encoding
                            && st.doc.final_newline == n.final_newline
                    }
                    _ => false,
                };
                if same {
                    if let Some(st) = self.edit.as_mut() {
                        st.doc.base_sha256 = Some(stamp.sha256.clone());
                    }
                    self.disk = Some(stamp);
                    self.ext = ExtState::Clean;
                } else {
                    (self.log)(format!(
                        "editor: {} cambió en disco con cambios sin guardar: banda",
                        self.path
                    ));
                    self.ext = state;
                }
            }
            (Apply::Gone, _) => {
                (self.log)(format!(
                    "editor: {} borrado o renombrado en disco: se conserva el texto",
                    self.path
                ));
                self.ext = state;
            }
            _ => self.ext = state,
        }
        if changed_state || self.ext != ExtState::Clean {
            cx.notify();
        }
    }

    // ------------------------------------------------------------------ recarga
    /// Línea lógica que se ve arriba (para devolver el desplazamiento tras recargar).
    pub(super) fn top_line_now(&self) -> usize {
        self.anchor_line(Some(self.line_at_row(self.top_row())))
    }

    /// Recarga silenciosa (búfer limpio): cursor por (línea, columna acotada), scroll por línea superior, selección solo
    /// si sigue siendo válida, historial de deshacer conservado (story 145: la recarga es una operación deshacible).
    fn reload_in_place(&mut self, doc: Option<Document>, stamp: DiskStamp, cx: &mut Context<Self>) {
        if self.is_image() {
            // Story 74: en modo imagen no hay cambios propios que proteger: se relee en segundo plano, sin banda, y se
            // conservan el modo de escala y el desplazamiento (acotado a la imagen nueva al pintar)
            self.ext = ExtState::Clean;
            self.ignored = None;
            let _ = stamp;
            self.image_reload(cx);
            return;
        }
        let top = self.top_line_now();
        self.notice = None; // un aviso viejo («solo lectura: supera 2 MiB»...) puede dejar de valer con el contenido nuevo
        if self.edit.is_some() {
            let Some(doc) = doc else {
                self.again = true; // sin documento (carrera de modo): se vuelve a leer
                return;
            };
            self.ext = ExtState::Clean;
            self.ignored = None;
            self.adopt_doc(doc, Some(stamp), top, true, cx);
        } else {
            // visor de solo lectura (> 2 MiB, no editable, binario...): se relee con el camino normal del visor
            self.ext = ExtState::Clean;
            self.ignored = None;
            self.keep_top = Some(top);
            self.restart_viewer(cx);
        }
        cx.notify();
    }

    /// Instala `doc` como documento de edición conservando posición (usado por la recarga automática y por «Recargar»).
    /// Si el contenido ya no se puede editar (binario, enorme, líneas gigantes) vuelve al visor de solo lectura, que
    /// muestra el estado correspondiente sin romperse.
    pub(super) fn adopt_doc(
        &mut self,
        mut doc: Document,
        stamp: Option<DiskStamp>,
        top: usize,
        keep_undo: bool,
        cx: &mut Context<Self>,
    ) {
        self.reviewed_sha = None;
        let old = self.edit.as_ref().map(|e| {
            (
                e.line_col(e.cursor),
                e.line_col(e.anchor),
                e.has_sel(),
                e.cursor,
            )
        });
        // Un escritor no atómico trunca y reescribe: una lectura a mitad acota la posición; se parte de la original (S136).
        let memo = self.reload_memo.take();
        let old = old.map(|((l, c), anchor, sel, cur)| {
            let (l, c, t) = filewatch::origin(memo, cur, top, l, c);
            (((l, c), anchor, sel, cur), t)
        });
        let top = old.map_or(top, |(_, t)| t);
        let old = old.map(|(o, _)| o);
        // Story 145 (FR-102): recarga silenciosa (búfer limpio) = una operación deshacible sobre el documento previo; si no
        // aplica (cambios locales, solo lectura, «Recargar» explícito) se instala `doc` tal cual con la pila vacía.
        if keep_undo {
            if let Some(st) = self.edit.as_mut() {
                if st.doc.adopt_reload(&doc) {
                    doc = std::mem::replace(&mut st.doc, Document::new_file());
                }
            }
        }
        match EditState::new(doc, &self.path) {
            Ok(mut st) => {
                let n = st.doc.len_lines();
                let ((l0, c0), (l1, c1), had_sel, _) =
                    old.unwrap_or(((self.cursor, 0), (self.cursor, 0), false, 0));
                let (l, c, _) = filewatch::keep_line_col(l0, c0, n, |i| st.doc.line_len(i));
                let at = st.doc.line_to_char(l) + c;
                st.set_cursor(at, false);
                if had_sel {
                    let (la, ca, exact) =
                        filewatch::keep_line_col(l1, c1, n, |i| st.doc.line_len(i));
                    if exact {
                        st.anchor = st.doc.line_to_char(la) + ca; // los dos extremos siguen siendo válidos
                    }
                }
                self.reload_memo = Some((l0, c0, top, at, top.min(n.saturating_sub(1))));
                self.disk = Some(stamp.unwrap_or_else(|| {
                    DiskStamp::of_sha(st.doc.base_sha256.as_deref().unwrap_or(""), 0)
                }));
                self.disk_cap = editor::EDIT_MAX + 1;
                self.confirm_eol = false;
                self.edit = Some(Box::new(st));
                self.ext = ExtState::Clean;
                self.ignored = None;
                // el ajuste de línea (FR-43) se rehace con el documento nuevo y la línea superior vuelve a lo alto
                let top = top.min(n.saturating_sub(1));
                self.top_anchor = Some(top);
                self.sync_edit_wrap();
                let row = self.vrow_of_line(top);
                self.pin_top(top, row);
                self.diff_refresh(cx); // story 142: el contenido cambió en disco
            }
            Err(e) => {
                (self.log)(format!(
                    "editor: {} ya no se puede editar tras recargar: {e}",
                    self.path
                ));
                self.stop_drag();
                self.edit = None;
                self.auto_edit = false;
                self.keep_top = Some(top);
                self.restart_viewer(cx);
                self.set_notice(format!("solo lectura: {e}"), false, cx);
            }
        }
        cx.notify();
    }

    /// Aplica la línea superior pendiente cuando el visor de solo lectura termina de releer.
    pub(super) fn restore_view_top(&mut self) {
        let Some(l) = self.keep_top.take() else {
            return;
        };
        let l = l.min(self.lines.len().saturating_sub(1));
        self.top_anchor = Some(l); // con ajuste, `sync_view_wrap` fija la fila desde esta ancla
        if !self.wrap_on {
            self.pin_top(l, l);
        }
        self.cursor = self.cursor.min(self.lines.len().saturating_sub(1));
    }

    // ------------------------------------------------------------------ banda
    /// «Mantener los míos»: oculta la banda y recuerda la versión de disco ignorada (un cambio posterior vuelve a avisar).
    fn keep_mine(&mut self, cx: &mut Context<Self>) {
        if let ExtState::Changed(s) = &self.ext {
            self.ignored = Some(s.sha256.clone());
            (self.log)(format!(
                "editor: {}: se mantienen los cambios propios",
                self.path
            ));
        }
        self.ext = ExtState::Clean;
        cx.notify();
    }

    /// El archivo se marcó borrado en disco (el guardado lo recreará).
    pub(super) fn is_gone(&self) -> bool {
        self.ext == ExtState::Deleted
    }

    /// Banda no modal bajo la cabecera: no toma el foco ni el teclado. Solo con tokens de `agm-theme`.
    pub(super) fn render_ext_band(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = cx.theme();
        let c = th::color;
        let (text, actions) = match &self.ext {
            ExtState::Clean => return None,
            ExtState::Changed(_) => ("El archivo cambió en disco", true),
            ExtState::Deleted if self.edit.is_some() => {
                ("Borrado en disco · Guardar lo recrea", false)
            }
            ExtState::Deleted => ("Borrado en disco", false),
        };
        Some(
            th::text(div(), t.text.sm)
                .flex_none()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(t.space.s2))
                .px(px(t.space.s4))
                .py(px(t.space.s1))
                .bg(c(t.status.warn.tint))
                .font_family(crate::fonts::ui_family())
                .text_color(c(t.status.warn.fg))
                // con botones el texto no cede (si no caben juntos, los botones bajan a otra línea); sin botones, elipsis
                .child(if actions {
                    div().flex_none().whitespace_nowrap().child(text)
                } else {
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(text)
                })
                .when(actions, |d| {
                    d.child(
                        th::control_button("ext-comparar", t)
                            .whitespace_nowrap()
                            .px(px(t.space.s2))
                            .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                                this.compare_disk(false, cx)
                            }))
                            .child("Comparar (F5)"),
                    )
                    .child(
                        th::control_button("ext-recargar", t)
                            .whitespace_nowrap()
                            .px(px(t.space.s2))
                            .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| this.reload(cx)))
                            .child("Recargar (descartar mis cambios)"),
                    )
                    .child(
                        th::control_button("ext-mantener", t)
                            .whitespace_nowrap()
                            .px(px(t.space.s2))
                            .on_click(
                                cx.listener(|this, _e: &ClickEvent, _w, cx| this.keep_mine(cx)),
                            )
                            .child("Mantener los míos"),
                    )
                })
                .into_any_element(),
        )
    }
}
