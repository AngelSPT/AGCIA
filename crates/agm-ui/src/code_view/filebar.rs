//! Story 136 (FR-97; architecture §17.2 d, S313/S314): varios archivos en un mismo `CodeView`.
//!
//! Hay UN `Entity<CodeView>` por pestaña de proyecto. Los campos «por archivo» de `CodeView` son la ranura ACTIVA; las
//! demás viven en `parked`: **tibias** (`Parked::Warm`: el estado completo del archivo en edición, con su `EditState`:
//! rope, deshacer, cursor, selección y cursores extra) o **frías** (`Parked::Cold`: solo la raíz; el archivo se vuelve a
//! leer al activarse y vuelve a la posición guardada en `OpenFiles`). El cambio de ranura intercambia el estado entero
//! (`swap_state`) y devuelve a la ranura activa lo que es de la VISTA (foco, barra, medidas, diálogo, banda de búsqueda).
//! Las tareas de fondo lanzadas para el archivo anterior se descartan con `epoch` (y la lectura, con su `cancel`).
//! Lista, activo, historial de posiciones y pila de «cerrados» son `agm_core::openfiles::OpenFiles` (puro, probado).
use super::*;
use agm_core::openfiles::FilesState;

/// Raíz y hub de la pestaña de proyecto: los archivos de otra raíz (enlaces) ni se persisten ni se vigilan.
pub(super) struct Home {
    pub root: Root,
    pub hub: Option<FileWatchHub>,
}

/// Ranura inactiva.
pub(super) enum Parked {
    Warm(Box<CodeView>),
    Cold { root: Root, read_only: bool },
}

impl Parked {
    pub(super) fn is_dirty(&self) -> bool {
        matches!(self, Parked::Warm(b) if b.is_dirty())
    }
    fn root(&self) -> &Root {
        match self {
            Parked::Warm(b) => &b.root,
            Parked::Cold { root, .. } => root,
        }
    }
}

/// Qué hacer con el estado del archivo que deja la ranura activa.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Leave {
    /// Aparcarlo (tibio si está en edición, frío si no).
    Park,
    /// Descartarlo (se cierra la ranura).
    Drop,
}

impl CodeView {
    // ------------------------------------------------------------------ consulta
    /// Raíz y hub de la pestaña (los fija el espacio de trabajo al crear el visor).
    pub fn set_home(&mut self, root: Root, hub: Option<FileWatchHub>) {
        // QA 136: un visor restaurado al arrancar nace antes que el árbol (sin hub); al abrir el siguiente archivo el
        // espacio de trabajo vuelve a llamar aquí con el hub ya existente y las ranuras de la raíz pasan a vigilarse
        // (FR-50), como cuando cada apertura creaba un visor nuevo.
        if let Some(h) = &hub {
            if self.hub.is_none() && self.root == root {
                self.hub = Some(h.clone());
                h.set(self.owner, Some(&self.path));
            }
            for p in self.parked.values_mut() {
                if let Parked::Warm(b) = p {
                    if b.hub.is_none() && b.root == root {
                        b.hub = Some(h.clone()); // se registra al reactivarla (`wake`)
                    }
                }
            }
        }
        self.home = Some(Home { root, hub });
    }

    pub(super) fn home_root(&self) -> Root {
        self.home
            .as_ref()
            .map_or_else(|| self.root.clone(), |h| h.root.clone())
    }

    /// Alguna ranura (activa o aparcada) tiene cambios sin guardar.
    pub fn has_unsaved(&self) -> bool {
        self.is_dirty() || self.parked.values().any(Parked::is_dirty)
    }

    /// Rutas de las ranuras abiertas en orden (ganchos de prueba).
    #[cfg(feature = "test-hooks")]
    pub fn slot_paths(&self) -> Vec<String> {
        self.files.tabs().iter().map(|t| t.path.clone()).collect()
    }

    pub(super) fn slot_dirty(&self, path: &str) -> bool {
        if path == self.path {
            self.is_dirty()
        } else {
            self.parked.get(path).is_some_and(Parked::is_dirty)
        }
    }

    fn slot_root(&self, path: &str) -> Root {
        if path == self.path {
            self.root.clone()
        } else {
            self.parked
                .get(path)
                .map_or_else(|| self.home_root(), |p| p.root().clone())
        }
    }

    /// Persistido en `Tab.files`: solo ranuras de la raíz de la pestaña, con el cursor al día de la activa.
    pub fn files_state(&self) -> FilesState {
        let mut f = self.files.clone();
        let (line, col, top) = self.cur_pos();
        f.set_cursor(line, col, top);
        let home = self.home_root();
        let mut st = FilesState::default();
        for t in f.tabs() {
            if self.slot_root(&t.path) != home {
                continue;
            }
            if t.path == self.path {
                st.active = st.tabs.len();
            }
            st.tabs.push(t.clone());
        }
        st
    }

    /// Restaura las ranuras guardadas (al arrancar): la activa ya está cargada; las demás se leen al activarse.
    pub fn restore_files(&mut self, fs: &FilesState) {
        let mut f = OpenFiles::from_state(fs);
        // la activa guardada debe ser el archivo que ya se está abriendo
        if let Some(i) = f.index_of(&self.path) {
            f.activate(i);
        } else {
            f.open(&self.path);
        }
        if let Some(t) = f.active() {
            if (t.line, t.col) != (0, 0) && self.pending_goto.is_none() {
                self.pending_goto = Some((t.line as u32 + 1, t.col as u32 + 1));
            }
        }
        self.files = f;
    }

    /// (línea, columna, línea superior) del archivo activo, base 0.
    pub(super) fn cur_pos(&self) -> (usize, usize, usize) {
        match &self.edit {
            Some(st) => {
                let (l, c) = st.line_col(st.cursor);
                (l, c, self.top_line_now())
            }
            None => (self.cursor, self.goto_col.unwrap_or(0), self.top_hint),
        }
    }

    // ------------------------------------------------------------------ cambio de ranura
    /// Abre `path` en una ranura (la activa si ya existía) y la activa; `goto` (línea, columna; base 1) coloca el cursor.
    /// `record`: apunta la posición de partida y la de llegada en el historial (Atrás/Adelante).
    pub fn open_slot(
        &mut self,
        path: String,
        root: Root,
        read_only: bool,
        goto: Option<(u32, u32)>,
        announce: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let ok = self.switch(&path, Some((root, read_only)), goto, true, cx);
        if ok && announce && self.path == path && !self.parked.contains_key(&path) {
            self.announce_fail = true; // abierto desde un enlace: un fallo de lectura se avisa (FR-67 AC6)
        }
        ok
    }

    /// Salto dentro del archivo abierto (enlace de la terminal, «Ir a línea»): coloca el cursor y apunta partida y llegada
    /// en el historial Atrás/Adelante (QA 138: antes llamaban a `goto` directo y no entraban).
    pub fn jump_to(&mut self, line: u32, col: u32, cx: &mut Context<Self>) {
        if self.is_image() || self.static_title.is_some() {
            return;
        }
        let path = self.path.clone();
        self.switch(&path, None, Some((line, col)), true, cx);
    }

    /// Activa la ranura `i` de la barra.
    pub fn activate_slot(&mut self, i: usize, cx: &mut Context<Self>) -> bool {
        let Some(t) = self.files.tabs().get(i).cloned() else {
            return false;
        };
        self.switch(&t.path, None, None, true, cx)
    }

    /// Aparcar una ranura en recarga la convertiría en fría y se perdería
    /// el búfer si la lectura falla o la versión comparada ya no coincide.
    fn switch_blocked(&self) -> bool {
        self.static_title.is_some()
            || self.dialog.is_some()
            || (self.busy != Busy::No && self.edit.is_some())
    }

    /// Cambio de ranura. `fresh` = (raíz, solo lectura) para un archivo que no estaba abierto.
    /// `false` = no se pudo cambiar, el archivo actual sigue activo.
    fn switch(
        &mut self,
        path: &str,
        fresh: Option<(Root, bool)>,
        goto: Option<(u32, u32)>,
        record: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.switch_blocked() {
            (self.log)(format!(
                "editor: no se cambia a {path} durante una operación del editor"
            ));
            return false;
        }
        if path == self.path {
            if let Some((l, c)) = goto {
                // salto dentro del mismo archivo (enlace, `goto`): apunta partida y llegada en el historial
                if record {
                    let (pl, pc, _) = self.cur_pos();
                    self.files.push_pos(path, pl, pc);
                }
                self.goto(l, c, cx);
                if record {
                    let (nl, nc, _) = self.cur_pos();
                    let to = if matches!(self.status, Status::Ready) {
                        (nl, nc)
                    } else {
                        (l.saturating_sub(1) as usize, c.saturating_sub(1) as usize)
                    };
                    self.files.push_pos(path, to.0, to.1);
                    cx.emit(CodeEvent::FilesChanged); // persiste también el cursor (QA 136 H3)
                }
            }
            return true;
        }
        let (line, col, top) = self.cur_pos();
        let old_path = self.path.clone();
        if let Some(i) = self.files.index_of(&old_path) {
            self.files.activate(i); // el cursor se apunta en la ranura que sale
        }
        self.files.set_cursor(line, col, top);
        if record {
            self.files.push_pos(&old_path, line, col);
        }
        // lo que había guardado de la ranura que entra (antes de tocar la lista)
        let saved = self.files.tabs().iter().find(|t| t.path == path).cloned();
        let arrive = goto
            .map(|(l, c)| (l.saturating_sub(1) as usize, c.saturating_sub(1) as usize))
            .or_else(|| saved.as_ref().map(|t| (t.line, t.col)))
            .unwrap_or((0, 0));
        self.files.open(path);
        let incoming = match self.parked.remove(path) {
            Some(Parked::Warm(b)) => Incoming::Warm(b),
            Some(Parked::Cold { root, read_only }) => Incoming::Fresh(root, read_only),
            None => {
                let (root, ro) = fresh.unwrap_or_else(|| (self.home_root(), false));
                Incoming::Fresh(root, ro)
            }
        };
        let (new_state, warm) = match incoming {
            Incoming::Warm(b) => (*b, true),
            Incoming::Fresh(root, ro) => (self.fresh_state(path, root, ro, cx), false),
        };
        let old = self.swap_state(new_state);
        self.leave_old(old, Leave::Park, cx);
        if warm {
            self.wake(cx);
            // el cursor (y los cursores extra) de una ranura conservada no se mueven si ya está donde se pide
            if let Some((l, c)) = goto.filter(|_| {
                let (cl, cc, _) = self.cur_pos();
                (cl, cc) != arrive
            }) {
                self.goto(l, c, cx);
            }
        } else if let Some((l, c)) = goto {
            self.pending_goto = Some((l, c));
        } else if arrive != (0, 0) {
            self.pending_goto = Some((arrive.0 as u32 + 1, arrive.1 as u32 + 1));
        }
        if record {
            self.files.push_pos(path, arrive.0, arrive.1);
        }
        (self.log)(format!(
            "editor: ranura activa {} ({} abiertas)",
            self.path,
            self.files.len()
        ));
        cx.emit(CodeEvent::FilesChanged);
        cx.notify();
        true
    }

    /// Estado de un archivo recién abierto con las dependencias de este visor.
    fn fresh_state(
        &self,
        path: &str,
        root: Root,
        read_only: bool,
        cx: &mut Context<Self>,
    ) -> CodeView {
        let hub = match &self.home {
            Some(h) if h.root == root => h.hub.clone(),
            Some(_) => None,
            None => self.hub.clone(),
        };
        let mut v = CodeView::blank(
            path.to_string(),
            root,
            self.pool.clone(),
            self.log.clone(),
            self.gate.clone(),
            true,
            hub,
            cx,
        );
        if read_only {
            v.set_read_only();
        }
        v
    }

    /// Intercambia TODO el estado por `other` y devuelve el anterior; lo que pertenece a la vista (no al archivo) se queda.
    fn swap_state(&mut self, mut other: CodeView) -> CodeView {
        self.completion = None;
        self.completion_space = false;
        macro_rules! keep {
            ($($f:ident),* $(,)?) => { $( std::mem::swap(&mut self.$f, &mut other.$f); )* };
        }
        std::mem::swap(self, &mut other);
        // ahora `other` es el estado que salía: la vista conserva lo suyo
        keep!(
            files,
            parked,
            epoch,
            find,
            focus,
            scrollbar,
            bar_moved,
            hbar,
            hbar_to,
            body_bounds,
            last_input,
            lat_ms,
            frame_ms,
            render_t0,
            avail_w,
            cw,
            cw_family,
            cw_px,
            gate,
            log,
            pool,
            home,
            mark_len, // story 140: es de la vista (un salto pedido), no del archivo que entra o sale
            preview,
            maximized,
        );
        self.epoch += 1;
        self.find.reset_for_slot();
        self.focus_seen.set(false);
        self.stop_drag();
        self.dialog = None;
        other
    }

    /// Qué hacer con el archivo que deja la ranura activa.
    fn leave_old(&mut self, mut old: CodeView, leave: Leave, cx: &mut Context<Self>) {
        old.cancel.store(true, Ordering::SeqCst);
        if let Some(h) = &old.hub {
            h.set(old.owner, None);
        }
        let key = old.path.clone();
        let warm = leave == Leave::Park
            && old.edit.is_some()
            && matches!(old.status, Status::Ready)
            && old.staged.is_none()
            && old.busy == Busy::No;
        if warm {
            old.probing = false;
            old.again = false;
            old.timer_armed = false;
            old.after_save = None;
            // S313/R93: el resaltador de una ranura inactiva se descarta (se rehace al activarla y pintar)
            if let Some(st) = old.edit.as_mut() {
                st.hl.invalidate_from(0);
            }
            self.parked.insert(key, Parked::Warm(Box::new(old)));
        } else {
            let cold = Parked::Cold {
                root: old.root.clone(),
                read_only: old.read_only,
            };
            old.image_release(cx);
            if leave == Leave::Park {
                self.parked.insert(key, cold);
            }
        }
    }

    /// Reactiva una ranura tibia: relee el estado del disco (una comprobación) y vuelve a vigilar el archivo.
    fn wake(&mut self, cx: &mut Context<Self>) {
        self.cancel = Arc::new(AtomicBool::new(false));
        self.probing = false;
        self.again = false;
        self.timer_armed = false;
        self.busy = Busy::No;
        self.reload_gen += 1;
        if let Some(h) = &self.hub {
            h.set(self.owner, Some(&self.path));
        }
        self.sync_edit_wrap();
        self.focus_check(cx); // el archivo pudo cambiar en disco mientras estaba aparcado
    }

    // ------------------------------------------------------------------ cerrar
    /// Cierra la ranura `i` (pide confirmación si tiene cambios: se activa y se usa el diálogo de siempre).
    pub fn close_slot(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(t) = self.files.tabs().get(i).cloned() else {
            return;
        };
        if t.path == self.path {
            self.request(Next::Close, cx);
        } else if self.slot_dirty(&t.path) {
            if self.activate_slot(i, cx) {
                self.request(Next::Close, cx);
            }
        } else {
            // limpia y aparcada: se descarta sin activarla
            self.parked.remove(&t.path);
            self.files.close(i);
            cx.emit(CodeEvent::FilesChanged);
            cx.notify();
        }
    }

    /// Sin cambios pendientes: cierra la ranura ACTIVA. Con otras abiertas activa la vecina; si era la última, el visor
    /// se cierra (`CodeEvent::Close`, como el × de siempre).
    pub(super) fn close_active_now(&mut self, cx: &mut Context<Self>) {
        let (line, col, top) = self.cur_pos(); // QA 138: el cursor vivo viaja a «cerrados» (Alt+Mayús+T lo restaura)
        self.stop_drag();
        self.edit = None;
        if self.static_title.is_some() || self.files.len() <= 1 {
            cx.emit(CodeEvent::Close);
            return;
        }
        let Some(i) = self.files.index_of(&self.path) else {
            cx.emit(CodeEvent::Close);
            return;
        };
        self.files.activate(i);
        self.files.set_cursor(line, col, top);
        self.files.close(i);
        let Some(next) = self.files.active().cloned() else {
            cx.emit(CodeEvent::Close);
            return;
        };
        self.switch_after_close(&next.path, cx);
    }

    /// La ranura activa se borró del disco (sin cambios que perder) y hay otras: se quita sin apilarla en «cerrados».
    pub(super) fn close_active_deleted(&mut self, cx: &mut Context<Self>) {
        let Some(i) = self.files.index_of(&self.path) else {
            cx.emit(CodeEvent::Close);
            return;
        };
        self.files.discard(i);
        let Some(next) = self.files.active().cloned() else {
            cx.emit(CodeEvent::Close);
            return;
        };
        self.switch_after_close(&next.path, cx);
    }

    /// Activa `path` tras cerrar la ranura que estaba activa (su estado se descarta).
    fn switch_after_close(&mut self, path: &str, cx: &mut Context<Self>) {
        let saved = self.files.tabs().iter().find(|t| t.path == path).cloned();
        let incoming = self.parked.remove(path);
        let (state, warm) = match incoming {
            Some(Parked::Warm(b)) => (*b, true),
            Some(Parked::Cold { root, read_only }) => {
                (self.fresh_state(path, root, read_only, cx), false)
            }
            None => (self.fresh_state(path, self.home_root(), false, cx), false),
        };
        let old = self.swap_state(state);
        self.leave_old(old, Leave::Drop, cx);
        if warm {
            self.wake(cx);
        } else if let Some(t) = saved.filter(|t| (t.line, t.col) != (0, 0)) {
            self.pending_goto = Some((t.line as u32 + 1, t.col as u32 + 1));
        }
        cx.emit(CodeEvent::FilesChanged);
        cx.notify();
    }

    /// Reabre el último cerrado (con su cursor).
    pub fn reopen_closed(&mut self, cx: &mut Context<Self>) -> bool {
        if self.switch_blocked() {
            return false;
        }
        let mut files = self.files.clone();
        let Some(t) = files.reopen() else {
            return false;
        };
        // `reopen` la dejó en la lista y activa; aquí solo interesa la pila de cerrados ya sin ella: la apertura real la
        // hace `switch` (que apunta el cursor de la ranura que sale)
        files.discard(files.len() - 1);
        if let Some(i) = files.index_of(&self.path) {
            files.activate(i);
        }
        self.files = files;
        let goto = Some((t.line as u32 + 1, t.col as u32 + 1));
        self.switch(&t.path, Some((self.home_root(), false)), goto, true, cx)
    }

    /// Atrás/Adelante en el historial de posiciones. Si el archivo ya no está abierto, se reabre.
    pub fn navigate(&mut self, back: bool, cx: &mut Context<Self>) -> bool {
        if self.switch_blocked() {
            return false;
        }
        let (line, col, _) = self.cur_pos();
        // la posición actual cuenta como punto del historial antes de retroceder (para poder volver con Adelante)
        self.files.push_pos(&self.path.clone(), line, col);
        let pos = if back {
            self.files.back()
        } else {
            self.files.forward()
        };
        let Some(p) = pos else {
            return false;
        };
        let goto = Some((p.line as u32 + 1, p.col as u32 + 1));
        let root = self.slot_root(&p.path);
        self.switch(&p.path, Some((root, false)), goto, false, cx)
    }

    // ------------------------------------------------------------------ renombrar / borrar desde el árbol
    /// Las ranuras aparcadas siguen al archivo renombrado o movido (la activa la trata `retarget`). `true` si cambió algo.
    pub(super) fn retarget_parked(&mut self, from: &str, to: &str, cx: &mut Context<Self>) -> bool {
        let keys: Vec<String> = self.parked.keys().cloned().collect();
        let mut any = false;
        for k in keys {
            let Some(new) = agm_core::treeops::retarget(&k, from, to) else {
                continue;
            };
            if let Some(p) = self.parked.remove(&k) {
                let p = match p {
                    Parked::Warm(mut b) => {
                        b.retarget(from, to, cx);
                        Parked::Warm(b)
                    }
                    cold => cold,
                };
                self.parked.insert(new.clone(), p);
            }
            self.files.rename(&k, &new);
            any = true;
        }
        any
    }

    /// Ranuras aparcadas bajo `path` (borrado): las limpias se cierran; las sucias se conservan con el aviso «sin archivo».
    pub(super) fn delete_parked(&mut self, path: &str, cx: &mut Context<Self>) -> bool {
        let keys: Vec<String> = self
            .parked
            .keys()
            .filter(|k| agm_core::treeops::under(k, path).is_some())
            .cloned()
            .collect();
        let mut any = false;
        for k in keys {
            if self.parked.get(&k).is_some_and(Parked::is_dirty) {
                if let Some(Parked::Warm(b)) = self.parked.get_mut(&k) {
                    b.file_deleted(path, cx);
                }
                continue;
            }
            self.parked.remove(&k);
            if let Some(i) = self.files.index_of(&k) {
                self.files.discard(i);
            }
            any = true;
        }
        any
    }

    // ------------------------------------------------------------------ teclado
    /// `Ctrl+W` cierra el archivo, `Alt+Mayús+T` reabre el último cerrado y `Alt+←/→` recorren el historial (registro de
    /// atajos de la story 126; `Ctrl+Shift+W` sigue cerrando la pestaña de proyecto y no pasa por aquí).
    pub(super) fn slot_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if self.dialog.is_some() || self.static_title.is_some() {
            return false;
        }
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        if m.platform || m.function {
            return false;
        }
        let key = ks.key.as_str();
        if m.control && !m.alt && !m.shift && key == "w" {
            self.request(Next::Close, cx);
            return true;
        }
        if m.alt && m.shift && !m.control && key == "t" {
            self.reopen_closed(cx);
            return true;
        }
        if m.alt && !m.control && !m.shift && matches!(key, "left" | "right") {
            self.navigate(key == "left", cx);
            return true;
        }
        false
    }

    // ------------------------------------------------------------------ barra
    /// Barra de archivos: estado modificado, activa con clic y cierra con clic medio.
    pub(super) fn render_file_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        use crate::action_icon::{button, Icon};
        if self.static_title.is_some() || self.files.len() < 2 {
            return None;
        }
        let t = cx.theme();
        let c = th::color;
        let active = self.files.active_index();
        let tabs: Vec<AnyElement> = self
            .files
            .tabs()
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let name = f
                    .path
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or(&f.path)
                    .to_string();
                let dirty = self.slot_dirty(&f.path);
                let on = Some(i) == active;
                let close_tip = format!("Cerrar {name}");
                let path = f.path.clone();
                th::text(div(), t.text.sm)
                    .id(("archivo", i))
                    .flex_none()
                    .max_w(px(t.widths.tab_max))
                    .h_full()
                    .px(px(t.space.s3))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(t.space.s2))
                    .cursor_pointer()
                    .font_family(crate::fonts::ui_family())
                    .border_r(px(t.borders.hairline))
                    .border_color(c(t.border.subtle))
                    .when(on, |d| {
                        d.bg(c(t.bg.base))
                            .border_b(px(t.borders.marker))
                            .border_color(c(t.accent.base))
                            .text_color(c(t.fg.primary))
                    })
                    .when(!on, |d| {
                        d.text_color(c(t.fg.secondary))
                            .hover(|h| h.bg(c(t.bg.raised)))
                    })
                    .on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| {
                        this.activate_slot(i, cx);
                    }))
                    .tooltip(move |_, cx| cx.new(|_| crate::tabs::DragGhost(path.clone())).into())
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, _e: &MouseDownEvent, _w, cx| {
                            this.close_slot(i, cx);
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(name),
                    )
                    .when(dirty, |d| {
                        d.child(div().flex_none().text_color(c(t.accent.text)).child("●"))
                    })
                    .child(
                        button(("archivo-cerrar", i), Icon::Close, close_tip, t).on_click(
                            cx.listener(move |this, _e: &ClickEvent, _w, cx| {
                                this.close_slot(i, cx);
                                cx.stop_propagation();
                            }),
                        ),
                    )
                    .into_any_element()
            })
            .collect();
        Some(
            div()
                .id("barra-archivos")
                .flex_none()
                .h(px(t.heights.tab))
                .w_full()
                .flex()
                .flex_row()
                .overflow_x_scroll()
                .bg(c(t.bg.surface))
                .border_b(px(t.borders.hairline))
                .border_color(c(t.border.subtle))
                .children(tabs)
                .into_any_element(),
        )
    }
}

enum Incoming {
    Warm(Box<CodeView>),
    Fresh(Root, bool),
}

#[cfg(test)]
mod tests {
    use agm_core::openfiles::{FileTab, FilesState, OpenFiles};

    /// La política de persistencia (solo la raíz de la pestaña) y el historial viven en `OpenFiles`; aquí se fija el
    /// contrato que usa la UI: cerrar y reabrir devuelve la ranura con su cursor.
    #[test]
    fn cerrar_y_reabrir_conserva_el_cursor() {
        let mut o = OpenFiles::new();
        o.open("a.rs");
        o.open("b.rs");
        o.set_cursor(7, 3, 5);
        let i = o.index_of("b.rs").unwrap();
        o.close(i);
        let t = o.reopen().unwrap();
        assert_eq!((t.path.as_str(), t.line, t.col), ("b.rs", 7, 3));
        assert_eq!(o.active().unwrap().path, "b.rs");
    }

    #[test]
    fn el_estado_restaurado_acota_el_activo() {
        let s = FilesState {
            tabs: vec![FileTab::new("a.rs"), FileTab::new("a.rs")],
            active: 9,
        };
        let o = OpenFiles::from_state(&s);
        assert_eq!(o.len(), 1);
        assert_eq!(o.active_index(), Some(0));
    }
}
