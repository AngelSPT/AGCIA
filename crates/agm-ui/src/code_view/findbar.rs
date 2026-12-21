//! Banda de buscar/reemplazar e ir a línea del editor (story 130, FR-95, architecture §17.2 b).
//!
//! La parte pura (estado de la banda, atajos, cálculo de coincidencias y de reemplazos, rangos visibles) no usa GPUI y
//! se prueba aparte. La búsqueda corre en un hilo de fondo sobre un `Arc<str>` instantáneo del documento, con generación
//! (se descarta lo obsoleto) y debounce de 60 ms; solo se pintan las coincidencias visibles. «Reemplazar todo» es un
//! `Document::batch` (un único Ctrl+Z). Los atajos solo llegan aquí con el foco en el editor (FR-35 AC5).
use super::*;
use agm_core::search::{self, Query};
use std::ops::Range;
use std::time::Duration;

/// Tope de coincidencias que se calculan y cuentan (el contador muestra «N+» si se alcanza).
pub const LIMIT: usize = 100_000;
/// Tope de reemplazos en «Reemplazar todo».
pub const REPLACE_LIMIT: usize = 1_000_000;
/// Espera tras la última tecla/edición antes de lanzar la búsqueda.
const DEBOUNCE: Duration = Duration::from_millis(60);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Find,
    Replace,
    Goto,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Field {
    Find,
    Repl,
}

/// Comando de teclado de la banda.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FindCmd {
    Find,
    Replace,
    Goto,
    Next,
    Prev,
}

/// Atajos del editor (registro `editor.find/replace/goto/find_next/find_prev`, story 126). AltGr (`alt`) no cuenta.
pub fn chord_cmd(key: &str, ctrl: bool, shift: bool, alt: bool, platform: bool) -> Option<FindCmd> {
    if alt || platform {
        return None;
    }
    match (key, ctrl, shift) {
        ("f", true, false) => Some(FindCmd::Find),
        ("h", true, false) => Some(FindCmd::Replace),
        ("g", true, false) => Some(FindCmd::Goto),
        ("f3", false, false) => Some(FindCmd::Next),
        ("f3", false, true) => Some(FindCmd::Prev),
        _ => None,
    }
}

/// Estado de la banda y de la última búsqueda.
pub struct Find {
    pub open: bool,
    /// La banda tiene el teclado (si no, el foco está en el texto del editor aunque la banda siga abierta).
    pub on: bool,
    pub mode: Mode,
    pub field: Field,
    pub query: String,
    pub repl: String,
    pub goto: String,
    pub goto_err: bool,
    pub case: bool,
    pub word: bool,
    pub regex: bool,
    /// Coincidencias (en caracteres) y la consulta+revisión para las que valen.
    pub matches: Arc<Vec<Range<usize>>>,
    pub for_sig: Option<(Query, u64)>,
    pub error: Option<String>,
    pub capped: bool,
    /// Última búsqueda lanzada (consulta, revisión) y generación vigente.
    sig: Option<(Query, u64)>,
    gen: u64,
    /// Salto pendiente hasta que lleguen los resultados (`true` = adelante).
    pub pending: Option<bool>,
    /// Tras teclear en la consulta, al llegar los resultados se selecciona la más cercana al cursor.
    pub follow: bool,
    pub appear: crate::motion::Motion,
}

impl Find {
    /// La búsqueda puede repintar coincidencias, pero un salto o un reemplazo
    /// solicitado antes de comparar ya no debe alterar el documento revisado.
    pub(super) fn cancel_pending(&mut self) {
        self.gen += 1;
        self.sig = None;
        self.pending = None;
        self.follow = false;
    }

    /// Story 136: la ranura activa cambió de archivo. Se conservan consulta y opciones (la banda es de la vista), pero las
    /// coincidencias eran de otro documento: se descartan y se invalidan las búsquedas en vuelo (`gen`).
    pub(super) fn reset_for_slot(&mut self) {
        self.cancel_pending();
        self.for_sig = None;
        self.matches = Arc::new(Vec::new());
        self.error = None;
        self.capped = false;
        self.on = false;
    }
}

impl Default for Find {
    fn default() -> Self {
        Find {
            open: false,
            on: false,
            mode: Mode::Find,
            field: Field::Find,
            query: String::new(),
            repl: String::new(),
            goto: String::new(),
            goto_err: false,
            case: false,
            word: false,
            regex: false,
            matches: Arc::new(Vec::new()),
            for_sig: None,
            error: None,
            capped: false,
            sig: None,
            gen: 0,
            pending: None,
            follow: false,
            appear: crate::motion::Motion::new(1.0, agm_theme::active().motion.ease_out),
        }
    }
}

impl Find {
    pub fn to_query(&self) -> Query {
        Query {
            text: self.query.clone(),
            case: self.case,
            word: self.word,
            regex: self.regex,
        }
    }
    /// ¿Los resultados guardados valen para la consulta actual y la revisión `rev`?
    pub fn fresh(&self, rev: u64) -> bool {
        self.for_sig.as_ref() == Some(&(self.to_query(), rev))
    }
    /// Campo de texto que recibe el teclado.
    pub fn text_mut(&mut self) -> &mut String {
        match (self.mode, self.field) {
            (Mode::Goto, _) => &mut self.goto,
            (_, Field::Repl) => &mut self.repl,
            _ => &mut self.query,
        }
    }
    /// Escribe `text` (solo la primera línea) en el campo activo.
    pub fn type_text(&mut self, text: &str) {
        let line: String = text
            .split(['\n', '\r'])
            .next()
            .unwrap_or("")
            .chars()
            .filter(|c| !c.is_control())
            .collect();
        if line.is_empty() {
            return;
        }
        let goto = self.mode == Mode::Goto;
        let on_query = !goto && self.field == Field::Find;
        self.text_mut().push_str(&line);
        if goto {
            self.goto_err = false;
        }
        if on_query {
            self.follow = true;
        }
    }
    /// Borra el último carácter (o la última palabra) del campo activo.
    pub fn backspace(&mut self, word: bool) {
        let goto = self.mode == Mode::Goto;
        let on_query = !goto && self.field == Field::Find;
        let s = self.text_mut();
        if word {
            while s.ends_with(char::is_whitespace) {
                s.pop();
            }
            let is_w = |c: char| c.is_alphanumeric() || c == '_';
            let w = s.chars().next_back().is_some_and(is_w);
            while s
                .chars()
                .next_back()
                .is_some_and(|c| !c.is_whitespace() && is_w(c) == w)
            {
                s.pop();
            }
        } else {
            s.pop();
        }
        if goto {
            self.goto_err = false;
        }
        if on_query {
            self.follow = true;
        }
    }
    /// Texto del contador: «n de N», «N resultados», «Sin resultados», «Buscando…» o el error de la expresión.
    pub fn status(&self, rev: u64, sel: &Range<usize>) -> String {
        if let Some(e) = &self.error {
            return format!("Expresión no válida: {e}");
        }
        if self.query.is_empty() {
            return String::new();
        }
        if !self.fresh(rev) {
            return "Buscando…".into();
        }
        let n = self.matches.len();
        let plus = if self.capped { "+" } else { "" };
        if n == 0 {
            return "Sin resultados".into();
        }
        match self.matches.iter().position(|r| r == sel) {
            Some(i) => format!("{} de {n}{plus}", i + 1),
            None => format!("{n}{plus} resultados"),
        }
    }
}

/// Coincidencias de `matches` (ordenadas, sin solaparse) que tocan `lo..hi` (caracteres).
pub fn overlapping(matches: &[Range<usize>], lo: usize, hi: usize) -> &[Range<usize>] {
    let a = matches.partition_point(|r| r.end <= lo);
    let b = matches.partition_point(|r| r.start < hi);
    &matches[a..b.max(a)]
}

/// Resultado de una búsqueda completa.
#[derive(Debug, PartialEq, Eq)]
pub struct Outcome {
    pub matches: Vec<Range<usize>>,
    pub capped: bool,
    pub error: Option<String>,
}

/// Compila y busca (hilo de fondo). Nunca entra en pánico por una consulta inválida.
pub fn compute(text: &str, q: &Query) -> Outcome {
    match search::compile(q) {
        Err(e) => Outcome {
            matches: Vec::new(),
            capped: false,
            error: Some(e.0),
        },
        Ok(m) => {
            let matches = search::find_all(text, &m, LIMIT);
            Outcome {
                capped: matches.len() >= LIMIT,
                matches,
                error: None,
            }
        }
    }
}

/// Ediciones de «Reemplazar»: la coincidencia `only` (la n-ésima, con `idx`) o todas. Rangos sobre el texto original.
pub fn replace_edits(
    text: &str,
    q: &Query,
    repl: &str,
    only: Option<(usize, Range<usize>)>,
) -> Result<Vec<(Range<usize>, String)>, String> {
    let m = search::compile(q).map_err(|e| e.0)?;
    match only {
        Some((idx, range)) => {
            let plan = search::replace_plan(text, &m, repl, idx + 1);
            match plan.into_iter().nth(idx) {
                Some(e) if e.0 == range => Ok(vec![e]),
                _ => Err("la coincidencia ya no existe".into()),
            }
        }
        None => Ok(search::replace_plan(text, &m, repl, REPLACE_LIMIT)),
    }
}

/// Posición tras aplicar `edits` (sobre el texto original, ordenadas): el final de la última sustitución, ya desplazado.
pub fn caret_after(edits: &[(Range<usize>, String)]) -> usize {
    let mut shift: isize = 0;
    let mut end = 0usize;
    for (r, t) in edits {
        let n = t.chars().count();
        end = (r.start as isize + shift) as usize + n;
        shift += n as isize - (r.end - r.start) as isize;
    }
    end
}

impl CodeView {
    // ------------------------------------------------------------------ apertura y cierre
    /// Ctrl+F / Ctrl+H: abre la banda (con la selección de una línea como consulta, si hay) y le da el teclado.
    pub fn open_find(&mut self, replace: bool, cx: &mut Context<Self>) {
        self.show_code_for_action(cx);
        let Some(st) = self.edit.as_ref() else {
            return self.set_notice(
                "Buscar funciona en el editor: pulsa Ctrl+E para editar".into(),
                false,
                cx,
            );
        };
        if st.has_sel() {
            let s = st.selected_text();
            if !s.contains('\n') && s.chars().count() <= 200 {
                self.find.query = s;
                self.find.follow = false;
            }
        }
        if !self.find.open {
            self.find.appear = crate::motion::entrance_motion(cx.theme());
        }
        self.find.open = true;
        self.find.on = true;
        self.find.mode = if replace { Mode::Replace } else { Mode::Find };
        self.find.field = Field::Find;
        self.schedule_find(cx);
        cx.notify();
    }

    /// Ctrl+G: «Ir a línea» (`n` o `n:col`).
    pub fn open_goto(&mut self, cx: &mut Context<Self>) {
        self.show_code_for_action(cx);
        if self.edit.is_none() {
            return self.set_notice(
                "Ir a línea funciona en el editor: pulsa Ctrl+E para editar".into(),
                false,
                cx,
            );
        }
        if !self.find.open {
            self.find.appear = crate::motion::entrance_motion(cx.theme());
        }
        self.find.open = true;
        self.find.on = true;
        self.find.mode = Mode::Goto;
        self.find.goto.clear();
        self.find.goto_err = false;
        cx.notify();
    }

    /// Esc: cierra la banda; el teclado vuelve al texto del editor.
    pub(super) fn close_find(&mut self, cx: &mut Context<Self>) {
        self.find.open = false;
        self.find.on = false;
        self.find.pending = None;
        self.find.gen += 1; // lo que esté en vuelo se descarta
        self.find.sig = None;
        cx.notify();
    }

    // ------------------------------------------------------------------ teclado
    /// Atajos de búsqueda y teclado de la banda. `None` = no es cosa de la banda (sigue `edit_key`).
    pub(super) fn find_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> Option<bool> {
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        let key = ks.key.as_str();
        if let Some(cmd) = chord_cmd(key, m.control, m.shift, m.alt, m.platform) {
            match cmd {
                FindCmd::Find => self.open_find(false, cx),
                FindCmd::Replace => self.open_find(true, cx),
                FindCmd::Goto => self.open_goto(cx),
                FindCmd::Next => self.find_step(true, cx),
                FindCmd::Prev => self.find_step(false, cx),
            }
            return Some(true);
        }
        if !self.find.open {
            return None;
        }
        // Story 134: con varios cursores y el foco en el texto, Esc deja primero uno solo (lo atiende `edit_key`)
        let multi = self.edit.as_ref().is_some_and(|e| e.multi());
        if key == "escape" && !m.control && !m.alt && !m.platform && !(multi && !self.find.on) {
            self.close_find(cx);
            return Some(true);
        }
        if !self.find.on {
            return None;
        }
        let (ctrl, shift) = (m.control, m.shift);
        // Alt+C / Alt+W / Alt+R: opciones (AltGr no: llega como Ctrl+Alt)
        if m.alt && !ctrl && !m.platform && self.find.mode != Mode::Goto {
            if key == "enter" {
                self.select_find_matches(cx); // Alt+Intro: seleccionar todas las coincidencias (S322)
                return Some(true);
            }
            match key {
                "c" => self.find.case = !self.find.case,
                "w" => self.find.word = !self.find.word,
                "r" => self.find.regex = !self.find.regex,
                _ => return Some(false),
            }
            self.find.follow = true;
            cx.notify();
            return Some(true);
        }
        if m.alt || m.platform {
            return Some(false);
        }
        match (key, ctrl) {
            ("enter", _) => {
                self.find_enter(ctrl, shift, cx);
            }
            ("tab", false) => {
                if self.find.mode == Mode::Replace {
                    self.find.field = match self.find.field {
                        Field::Find => Field::Repl,
                        Field::Repl => Field::Find,
                    };
                }
            }
            ("backspace", _) => {
                self.find.backspace(ctrl);
            }
            ("up", false) if self.find.mode != Mode::Goto => self.find_step(false, cx),
            ("down", false) if self.find.mode != Mode::Goto => self.find_step(true, cx),
            ("v", true) if !shift => {
                if let Some(t) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    self.find.type_text(&t);
                }
            }
            ("s", true) => {
                self.save(SaveOpts::default(), None, cx);
                return Some(true);
            }
            ("e", true) => {
                self.request(Next::ExitEdit, cx);
                return Some(true);
            }
            // movimiento de cursor, edición del documento y demás Ctrl+…: nada con el teclado en la banda
            ("left" | "right" | "home" | "end" | "pageup" | "pagedown" | "delete", _)
            | ("a" | "z" | "y" | "x" | "c", true) => {}
            _ => return Some(false), // texto (WM_CHAR/IME) y Ctrl+<otra>: no son nuestras
        }
        cx.notify();
        Some(true)
    }

    fn find_enter(&mut self, ctrl: bool, shift: bool, cx: &mut Context<Self>) {
        match self.find.mode {
            Mode::Goto => self.submit_goto(cx),
            Mode::Replace if self.find.field == Field::Repl => self.replace_now(ctrl, cx),
            _ => self.find_step(!shift, cx),
        }
    }

    /// Texto confirmado por el sistema mientras la banda tiene el teclado.
    pub(super) fn find_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.find.type_text(text);
        cx.notify();
    }

    // ------------------------------------------------------------------ ir a línea
    fn submit_goto(&mut self, cx: &mut Context<Self>) {
        let Some(st) = self.edit.as_ref() else { return };
        match search::parse_goto(&self.find.goto, st.doc.len_lines()) {
            Some(g) => {
                self.close_find(cx);
                self.goto(
                    g.line as u32 + 1,
                    g.col.min(u32::MAX as usize - 1) as u32 + 1,
                    cx,
                );
            }
            None => self.find.goto_err = true,
        }
    }

    // ------------------------------------------------------------------ búsqueda
    /// Cada fotograma: si cambió la consulta, las opciones o el documento, relanza la búsqueda (con debounce).
    pub(super) fn find_tick(&mut self, cx: &mut Context<Self>) {
        if !self.find.open || self.find.mode == Mode::Goto {
            return;
        }
        let Some(st) = self.edit.as_ref() else { return };
        let sig = (self.find.to_query(), st.doc.revision());
        if self.find.sig.as_ref() != Some(&sig) {
            self.schedule_find(cx);
        }
    }

    /// Lanza la búsqueda: espera el debounce, toma un `Arc<str>` del documento y busca en un hilo de fondo.
    fn schedule_find(&mut self, cx: &mut Context<Self>) {
        let Some(st) = self.edit.as_ref() else { return };
        let rev = st.doc.revision();
        let q = self.find.to_query();
        self.find.gen += 1;
        let gen = self.find.gen;
        self.find.sig = Some((q.clone(), rev));
        if q.text.is_empty() {
            self.find.matches = Arc::new(Vec::new());
            self.find.error = None;
            self.find.capped = false;
            self.find.for_sig = Some((q, rev));
            self.find.pending = None;
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DEBOUNCE).await;
            let snap = this
                .update(cx, |v, _| {
                    let st = v.edit.as_ref().filter(|_| v.find.gen == gen)?;
                    (st.doc.revision() == rev).then(|| Arc::<str>::from(st.doc.text()))
                })
                .ok()
                .flatten();
            let Some(text) = snap else { return };
            let q2 = q.clone();
            let out = cx
                .background_executor()
                .spawn(async move { agm_core::diag::catch_task(|| compute(&text, &q2)) })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.find.gen != gen {
                    return;
                }
                match out {
                    Ok(o) => {
                        v.find.matches = Arc::new(o.matches);
                        v.find.error = o.error;
                        v.find.capped = o.capped;
                        v.find.for_sig = Some((q, rev));
                    }
                    Err(e) => {
                        v.find.matches = Arc::new(Vec::new());
                        v.find.error = Some(e);
                        v.find.for_sig = Some((q, rev));
                    }
                }
                v.find_arrived(cx);
            });
        })
        .detach();
    }

    /// Llegaron resultados: atiende el salto pendiente o selecciona la coincidencia más cercana (mientras se teclea).
    fn find_arrived(&mut self, cx: &mut Context<Self>) {
        if let Some(fwd) = self.find.pending.take() {
            self.find.follow = false;
            self.apply_step(fwd, false, cx);
        } else if std::mem::take(&mut self.find.follow) && self.find.open {
            self.apply_step(true, true, cx);
        }
        cx.notify();
    }

    /// Siguiente/anterior coincidencia (Intro, Mayús+Intro, F3, flechas), con vuelta al principio/final.
    pub(super) fn find_step(&mut self, fwd: bool, cx: &mut Context<Self>) {
        let Some(st) = self.edit.as_ref() else { return };
        if !self.find.open {
            // F3 sin banda: la abre con la última consulta
            self.find.appear = crate::motion::entrance_motion(cx.theme());
            self.find.open = true;
            self.find.on = false;
            self.find.mode = Mode::Find;
        }
        if self.find.mode == Mode::Goto {
            self.find.mode = Mode::Find;
        }
        if self.find.query.is_empty() {
            self.find.on = true;
            self.find.field = Field::Find;
            return cx.notify();
        }
        if self.find.fresh(st.doc.revision()) {
            self.find.follow = false;
            self.apply_step(fwd, false, cx);
        } else {
            self.find.pending = Some(fwd);
            self.schedule_find(cx);
        }
        cx.notify();
    }

    /// Salta a la coincidencia siguiente/anterior respecto de la selección; `keep` = la que empieza en la selección vale.
    fn apply_step(&mut self, fwd: bool, keep: bool, cx: &mut Context<Self>) {
        let Some(st) = self.edit.as_mut() else { return };
        let m = self.find.matches.clone();
        let sel = st.sel();
        let i = if fwd {
            search::next(&m, if keep { sel.start } else { sel.end })
        } else {
            search::prev(&m, sel.start)
        };
        if let Some(r) = i.and_then(|i| m.get(i)) {
            st.set_cursor(r.start, false);
            st.set_cursor(r.end, true);
            self.top_anchor = None;
            self.reveal_cursor(cx);
            self.center_cursor();
        }
    }

    // ------------------------------------------------------------------ reemplazar
    /// «Reemplazar» (la coincidencia actual; si no hay ninguna seleccionada, salta a la siguiente) o «Reemplazar todo».
    pub(super) fn replace_now(&mut self, all: bool, cx: &mut Context<Self>) {
        let Some(st) = self.edit.as_ref() else { return };
        if self.dialog.is_some() || self.find.query.is_empty() || self.busy != Busy::No {
            return;
        }
        let rev = st.doc.revision();
        if !self.find.fresh(rev) {
            return self.set_notice("Espera: la búsqueda no ha terminado".into(), false, cx);
        }
        if self.find.error.is_some() {
            return;
        }
        let only = if all {
            None
        } else {
            let sel = st.sel();
            match self.find.matches.iter().position(|r| *r == sel) {
                Some(i) => Some((i, sel)),
                None => return self.find_step(true, cx),
            }
        };
        let (text, q, repl) = (
            Arc::<str>::from(st.doc.text()),
            self.find.to_query(),
            self.find.repl.clone(),
        );
        self.find.gen += 1; // la búsqueda previa se descarta; se relanza al cambiar la revisión
        let gen = self.find.gen;
        let one = only.is_some();
        cx.spawn(async move |this, cx| {
            let out = cx
                .background_executor()
                .spawn(async move {
                    agm_core::diag::catch_task(|| replace_edits(&text, &q, &repl, only))
                        .and_then(|r| r)
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.find.gen == gen && v.dialog.is_none() {
                    v.replace_done(out, rev, one, cx);
                }
            });
        })
        .detach();
    }

    fn replace_done(
        &mut self,
        out: Result<Vec<(Range<usize>, String)>, String>,
        rev: u64,
        one: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(st) = self.edit.as_mut() else { return };
        let edits = match out {
            Ok(e) => e,
            Err(e) => return self.set_notice(format!("No se pudo reemplazar: {e}"), true, cx),
        };
        if st.doc.revision() != rev {
            return self.set_notice(
                "El documento cambió mientras se calculaba: vuelve a reemplazar".into(),
                false,
                cx,
            );
        }
        if edits.is_empty() {
            return self.set_notice("Sin coincidencias que reemplazar".into(), false, cx);
        }
        let at = caret_after(&edits);
        let n = edits.len();
        match st.batch(&edits, (at, at)) {
            Ok(()) => {
                self.last_input.set(Some(Instant::now()));
                self.find.sig = None; // el tick relanza la búsqueda con la revisión nueva
                self.find.follow = false;
                if one {
                    self.find.pending = Some(true); // pasa a la siguiente coincidencia
                }
                self.touched(cx);
                if !one {
                    let capped = if n >= REPLACE_LIMIT {
                        " (tope alcanzado)"
                    } else {
                        ""
                    };
                    self.set_notice(
                        format!(
                            "{n} {}{capped}",
                            if n == 1 { "reemplazo" } else { "reemplazos" }
                        ),
                        false,
                        cx,
                    );
                }
            }
            Err(e) => self.set_notice(format!("No se pudo reemplazar: {e:?}"), true, cx),
        }
    }

    // ------------------------------------------------------------------ pintado
    /// Coincidencias para pintar (solo si valen para el documento actual).
    pub(super) fn find_marks(&self) -> Option<Arc<Vec<Range<usize>>>> {
        let st = self.edit.as_ref()?;
        (self.find.open
            && self.find.mode != Mode::Goto
            && !self.find.matches.is_empty()
            && self.find.fresh(st.doc.revision()))
        .then(|| self.find.matches.clone())
    }

    /// Banda sobre el cuerpo del editor.
    pub(super) fn render_find_band(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        use crate::action_icon::{button as icon, button_if, Icon};
        if !self.find.open || self.edit.is_none() {
            return None;
        }
        let v = crate::motion::step(&mut self.find.appear, window);
        let t = cx.theme();
        let c = th::color;
        let f = &self.find;
        let st = self.edit.as_ref()?;
        let status = f.status(st.doc.revision(), &st.sel());
        let bad = f.error.is_some() || f.goto_err;
        let can_step = f.fresh(st.doc.revision()) && !f.matches.is_empty();
        let field = |id: &'static str, text: &str, ph: &str, focused: bool, which: Field| {
            let empty = text.is_empty();
            th::text(div(), t.text.sm)
                .id(id)
                .flex_1()
                .min_w(px(t.heights.hit_min * 5.))
                .h(px(t.heights.hit_min))
                .px(px(t.space.s2))
                .flex()
                .items_center()
                .overflow_hidden()
                .whitespace_nowrap()
                .rounded(px(t.radii.sm))
                .border(px(t.borders.hairline))
                .border_color(c(if focused {
                    if bad && which == Field::Find {
                        t.status.error.fg
                    } else {
                        t.accent.base
                    }
                } else {
                    t.border.subtle
                }))
                .bg(c(t.bg.raised))
                .font_family(crate::fonts::terminal_family())
                .text_color(c(if empty { t.fg.muted } else { t.fg.primary }))
                .cursor_text()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _e: &MouseDownEvent, _w, cx| {
                        this.find.on = true;
                        this.find.field = which;
                        cx.notify();
                        cx.stop_propagation();
                    }),
                )
                .child(if empty {
                    ph.to_string()
                } else {
                    text.to_string()
                })
                .when(focused, |d| {
                    d.child(
                        div()
                            .flex_none()
                            .w(px(t.borders.marker))
                            .h(px(t.text.sm.line))
                            .bg(c(t.terminal.cursor)),
                    )
                })
        };
        let toggle = |id: &'static str, label: &'static str, on: bool, which: u8| {
            let (bg, fg) = if on {
                (t.accent.base, t.accent.on_accent)
            } else {
                (t.control.bg, t.control.fg)
            };
            div()
                .id(id)
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .min_w(px(t.heights.hit_min))
                .h(px(t.heights.hit_min))
                .px(px(t.space.s1))
                .rounded(px(t.radii.sm))
                .border(px(t.borders.hairline))
                .border_color(c(t.control.border))
                .bg(c(bg))
                .text_color(c(fg))
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _e: &MouseDownEvent, _w, cx| {
                        match which {
                            0 => this.find.case = !this.find.case,
                            1 => this.find.word = !this.find.word,
                            _ => this.find.regex = !this.find.regex,
                        }
                        this.find.follow = true;
                        cx.notify();
                        cx.stop_propagation();
                    }),
                )
                .child(label)
        };
        let button = |id: &'static str, label: &'static str| {
            th::control_button(id, t)
                .whitespace_nowrap()
                .px(px(t.space.s2))
                .child(label)
        };
        let row = || {
            th::text(div(), t.text.sm)
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(t.space.s2))
                .px(px(t.space.s4))
                .py(px(t.space.s1))
                .font_family(crate::fonts::ui_family())
                .text_color(c(t.fg.muted))
        };
        let status_el = div()
            .flex_none()
            .min_w(px(t.heights.hit_min * 3.))
            .whitespace_nowrap()
            .text_color(c(if bad { t.status.error.fg } else { t.fg.muted }))
            .child(status);
        let mut band = div()
            .flex_none()
            .flex()
            .flex_col()
            .bg(c(t.bg.surface))
            .border_b(px(t.borders.hairline))
            .border_color(c(t.border.subtle))
            .when(v < 1.0, |d| {
                d.opacity(v)
                    .mt(px(crate::motion::slide_offset(v, t.space.s1)))
            });
        if f.mode == Mode::Goto {
            let msg = if f.goto_err {
                "Escribe un número de línea (o línea:columna)"
            } else {
                "Ir a línea (Intro) · Esc cierra"
            };
            band = band.child(
                row()
                    .child(field(
                        "goto-campo",
                        &f.goto,
                        "línea o línea:columna",
                        f.on,
                        Field::Find,
                    ))
                    .child(
                        div()
                            .text_color(c(if f.goto_err {
                                t.status.error.fg
                            } else {
                                t.fg.muted
                            }))
                            .child(msg),
                    )
                    .child(
                        icon("goto-cerrar", Icon::Close, "Cerrar (Esc)", t).on_click(
                            cx.listener(|this, _e: &ClickEvent, _w, cx| this.close_find(cx)),
                        ),
                    ),
            );
        } else {
            band = band.child(
                row()
                    .child(field(
                        "find-campo",
                        &f.query,
                        "Buscar",
                        f.on && f.field == Field::Find,
                        Field::Find,
                    ))
                    .child(toggle("find-case", "Aa", f.case, 0))
                    .child(toggle("find-word", "ab", f.word, 1))
                    .child(toggle("find-re", ".*", f.regex, 2))
                    .child(status_el)
                    .child(
                        button_if(
                            "find-prev",
                            Icon::Up,
                            "Coincidencia anterior (Mayús+F3)",
                            t,
                            can_step,
                        )
                        .on_click(
                            cx.listener(|this, _e: &ClickEvent, _w, cx| this.find_step(false, cx)),
                        ),
                    )
                    .child(
                        button_if(
                            "find-next",
                            Icon::Down,
                            "Siguiente coincidencia (F3)",
                            t,
                            can_step,
                        )
                        .on_click(
                            cx.listener(|this, _e: &ClickEvent, _w, cx| this.find_step(true, cx)),
                        ),
                    )
                    .child(
                        icon("find-cerrar", Icon::Close, "Cerrar búsqueda (Esc)", t).on_click(
                            cx.listener(|this, _e: &ClickEvent, _w, cx| this.close_find(cx)),
                        ),
                    ),
            );
            if f.mode == Mode::Replace {
                band =
                    band.child(
                        row()
                            .child(field(
                                "repl-campo",
                                &f.repl,
                                "Reemplazar con",
                                f.on && f.field == Field::Repl,
                                Field::Repl,
                            ))
                            .child(button("repl-uno", "Reemplazar").on_click(cx.listener(
                                |this, _e: &ClickEvent, _w, cx| this.replace_now(false, cx),
                            )))
                            .child(button("repl-todo", "Reemplazar todo").on_click(cx.listener(
                                |this, _e: &ClickEvent, _w, cx| this.replace_now(true, cx),
                            ))),
                    );
            }
        }
        Some(band.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    // imports explícitos: `super::*` trae `gpui::test` y pisa `#[test]`
    use super::{
        caret_after, chord_cmd, compute, overlapping, replace_edits, Field, Find, FindCmd, Mode,
    };
    use agm_core::search::{self, Query};
    use std::ops::Range;
    use std::sync::Arc;

    fn q(t: &str) -> Query {
        Query {
            text: t.into(),
            ..Default::default()
        }
    }

    #[test]
    fn comparar_invalida_respuestas_pendientes_y_conserva_los_campos_de_busqueda() {
        let mut find = Find {
            open: true,
            on: true,
            query: "local".into(),
            repl: "reemplazo".into(),
            pending: Some(true),
            follow: true,
            sig: Some((q("local"), 1)),
            ..Find::default()
        };
        let gen = find.gen;
        find.cancel_pending();
        assert_ne!(find.gen, gen);
        assert!(find.sig.is_none() && find.pending.is_none() && !find.follow);
        assert!(find.open && find.on);
        assert_eq!(find.query, "local");
        assert_eq!(find.repl, "reemplazo");
    }

    #[test]
    fn los_atajos_del_registro_se_reconocen_y_altgr_no() {
        assert_eq!(
            chord_cmd("f", true, false, false, false),
            Some(FindCmd::Find)
        );
        assert_eq!(
            chord_cmd("h", true, false, false, false),
            Some(FindCmd::Replace)
        );
        assert_eq!(
            chord_cmd("g", true, false, false, false),
            Some(FindCmd::Goto)
        );
        assert_eq!(
            chord_cmd("f3", false, false, false, false),
            Some(FindCmd::Next)
        );
        assert_eq!(
            chord_cmd("f3", false, true, false, false),
            Some(FindCmd::Prev)
        );
        assert_eq!(chord_cmd("f", true, false, true, false), None); // AltGr+F es texto
        assert_eq!(chord_cmd("f", true, true, false, false), None); // Ctrl+Shift+F es búsqueda global (v1.8, otra story)
        assert_eq!(chord_cmd("f", false, false, false, false), None);
    }

    #[test]
    fn escribir_y_borrar_en_el_campo_activo() {
        let mut f = Find::default();
        f.type_text("foo bar\nbaz");
        assert_eq!(f.query, "foo bar"); // solo la primera línea
        f.backspace(false);
        assert_eq!(f.query, "foo ba");
        f.backspace(true);
        assert_eq!(f.query, "foo ");
        f.backspace(true);
        assert_eq!(f.query, "");
        f.mode = Mode::Replace;
        f.field = Field::Repl;
        f.type_text("x");
        assert_eq!((f.query.as_str(), f.repl.as_str()), ("", "x"));
        f.mode = Mode::Goto;
        f.goto_err = true;
        f.type_text("4");
        assert_eq!(f.goto, "4");
        assert!(!f.goto_err);
    }

    #[test]
    fn el_contador_y_los_estados() {
        let mut f = Find {
            query: "a".into(),
            ..Default::default()
        };
        assert_eq!(f.status(1, &(0..0)), "Buscando…");
        let text = "a b a b a";
        let o = compute(text, &f.to_query());
        f.matches = Arc::new(o.matches);
        f.for_sig = Some((f.to_query(), 1));
        assert_eq!(f.status(1, &(0..0)), "3 resultados");
        assert_eq!(f.status(1, &(4..5)), "2 de 3");
        assert_eq!(f.status(1, &(8..9)), "3 de 3");
        assert_eq!(f.status(2, &(8..9)), "Buscando…"); // el documento cambió
        let o = compute(text, &q("zzz"));
        f.query = "zzz".into();
        f.matches = Arc::new(o.matches);
        f.for_sig = Some((f.to_query(), 1));
        assert_eq!(f.status(1, &(0..0)), "Sin resultados");
    }

    #[test]
    fn la_regex_invalida_da_un_error_sin_panico() {
        let o = compute(
            "abc",
            &Query {
                text: "(".into(),
                regex: true,
                ..Default::default()
            },
        );
        assert!(o.error.is_some());
        assert!(o.matches.is_empty());
        let f = Find {
            query: "(".into(),
            error: o.error,
            ..Default::default()
        };
        assert!(f.status(1, &(0..0)).starts_with("Expresión no válida"));
    }

    #[test]
    fn los_rangos_visibles_se_acotan_por_bisccion() {
        let m: Vec<Range<usize>> = vec![0..2, 5..7, 10..12, 20..22];
        assert_eq!(overlapping(&m, 6, 11), &m[1..3]);
        assert_eq!(overlapping(&m, 2, 5), &m[0..0]);
        assert_eq!(overlapping(&m, 0, 100), &m[..]);
        assert!(overlapping(&m, 30, 40).is_empty());
        assert!(overlapping(&[], 0, 10).is_empty());
    }

    #[test]
    fn reemplazar_todo_y_uno_calculan_ediciones_y_el_cursor() {
        let text = "foo x foo y foo";
        let e = replace_edits(text, &q("foo"), "ba", None).unwrap();
        assert_eq!(e.len(), 3);
        assert_eq!(e[1], (6..9, "ba".to_string()));
        // tras aplicarlas el texto es «ba x ba y ba»; el cursor queda al final de la última sustitución
        assert_eq!(caret_after(&e), 12);
        let one = replace_edits(text, &q("foo"), "ba", Some((1, 6..9))).unwrap();
        assert_eq!(one, vec![(6..9, "ba".to_string())]);
        assert!(replace_edits(text, &q("foo"), "ba", Some((1, 0..3))).is_err());
        assert!(replace_edits(
            text,
            &Query {
                text: "(".into(),
                regex: true,
                ..Default::default()
            },
            "",
            None
        )
        .is_err());
        // con regex y grupos
        let e = replace_edits(
            "a1 b2",
            &Query {
                text: r"([a-z])(\d)".into(),
                regex: true,
                ..Default::default()
            },
            "$2$1",
            None,
        )
        .unwrap();
        assert_eq!(e, vec![(0..2, "1a".to_string()), (3..5, "2b".to_string())]);
    }

    #[test]
    fn trescientas_coincidencias_son_un_solo_paso_de_deshacer() {
        use agm_core::editor::Document;
        let src = "foo\n".repeat(300);
        let mut doc = Document::from_bytes(src.as_bytes(), false, src.len() as u64);
        let text = doc.text();
        let (orig, want) = (text.clone(), text.replace("foo", "x"));
        let e = replace_edits(&text, &q("foo"), "x", None).unwrap();
        assert_eq!(e.len(), 300);
        let at = caret_after(&e);
        doc.batch(&e, (at, at)).unwrap();
        assert_eq!(doc.text(), want);
        assert!(doc.undo().is_some());
        assert_eq!(doc.text(), orig); // un solo Ctrl+Z las deshace todas
        assert!(!doc.can_undo() || doc.undo_step_edits() != 300);
        assert!(doc.redo().is_some());
        assert_eq!(doc.text(), want);
    }

    #[test]
    fn intro_da_la_vuelta_al_principio_y_mayus_intro_al_final() {
        let o = compute("foo foo foo", &q("foo"));
        assert_eq!(search::next(&o.matches, 5), Some(2));
        assert_eq!(search::next(&o.matches, 9), Some(0)); // da la vuelta
        assert_eq!(search::prev(&o.matches, 0), Some(2)); // da la vuelta
    }

    #[test]
    fn ir_a_linea_acota_a_la_ultima_linea() {
        let g = search::parse_goto("42:7", 100).unwrap();
        assert_eq!((g.line, g.col), (41, 6));
        let g = search::parse_goto("9999", 50).unwrap();
        assert_eq!(g.line, 49);
        assert!(search::parse_goto("abc", 50).is_none());
    }
}
