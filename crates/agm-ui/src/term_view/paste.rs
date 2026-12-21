use super::{CtxMenu, MenuAct, PendingPaste, TermView};
use crate::theme::{self as th, ActiveTheme};
use agm_core::termpaste::PasteContext;
use alacritty_terminal::term::TermMode;
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::time::{Duration, Instant};

/// Story 158: espera máxima del cwd del panel al soltar archivos; después, raíz del proyecto (S337).
const DROP_CWD_WAIT: Duration = Duration::from_millis(600);
const PREVIEW_LINES: usize = 6;
const PREVIEW_COLS: usize = 80;

impl TermView {
    /// Texto confirmado por el sistema (tecla muerta compuesta, AltGr, carácter normal, resultado de IME).
    pub(super) fn input_text(&mut self, text: &str) {
        self.preedit.clear();
        if self.gate.blocked() {
            return;
        }
        if text.is_empty() {
            return;
        }
        if std::mem::take(&mut self.swallow_menu_char) {
            return;
        }
        if text == " " && std::mem::take(&mut self.swallow_space) {
            return;
        }
        self.swallow_space = false;
        self.clear_selection();
        self.scroll_bottom();
        self.write(text.as_bytes());
    }

    /// Pegado entre corchetes (DEC 2004) si la app lo pidió; si no, texto plano con CR (`agm_core::termpaste::text_bytes`).
    pub(super) fn paste_text(&self, text: &str) {
        let v =
            agm_core::termpaste::text_bytes(text, self.mode().contains(TermMode::BRACKETED_PASTE));
        self.write_paste(&v);
    }

    /// ¿La aplicación del terminal activó el bracketed paste? (story 156: decide si un texto multilínea pide confirmación.)
    pub fn bracketed_paste(&self) -> bool {
        // QA 156 (solo verificación): fuerza «sin bracketed» para ejercitar el diálogo de confirmación (bajo tmux el modo
        // del emulador exterior no refleja el de la aplicación interna, ver docs/qa/156.md).
        #[cfg(feature = "test-hooks")]
        if std::env::var_os("AGM_TEST_NO_BRACKETED").is_some() {
            return false;
        }
        self.mode().contains(TermMode::BRACKETED_PASTE)
    }

    /// Texto seleccionado en el terminal (story 156: `{seleccion}` cuando el editor no tiene selección).
    pub fn selection_text(&self) -> Option<String> {
        self.selected_text()
    }

    /// Story 156 (FR-106, S329): inserta una plantilla de prompt YA saneada (`agm_core::promptins`) por la ruta de pegado
    /// (bracketed si la app lo activó), sin Intro final y sin tocar el portapapeles. `false` = sin sesión viva (aviso, nada escrito).
    pub fn insert_template(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        if !self.session_alive() {
            self.paste_notice("No hay sesión viva en este panel: no se insertó nada", cx);
            return false;
        }
        if text.is_empty() {
            return false;
        }
        self.clear_selection();
        self.scroll_bottom();
        self.paste_text(text);
        self.log(format!(
            "plantilla: insertados {} caracteres",
            text.chars().count()
        ));
        true
    }

    /// `false` garantiza que no se encoló nada. Tras un `true`, la escritura se resuelve por el recibo.
    pub fn send_prompt_bytes(&mut self, bytes: &[u8], ack: Box<dyn FnOnce(bool) + Send>) -> bool {
        self.write_verified(bytes, Some(ack))
    }

    /// Un respawn de tmux conserva la vista pero cambia la marca del lanzamiento.
    pub(crate) fn launch_nonce(&self) -> &str {
        &self.nonce
    }

    /// El modo copia puede retener la entrada hasta que cambie el proceso o el directorio.
    pub(crate) fn ready_for_dispatch(&self) -> bool {
        self.tmux.is_some()
            && self.session_alive() // incluye !dead_in_tmux()
            && !self.recovering
            // Un Intro de la cola podría autorizar el comando en el diálogo de Codex.
            && !self.codex_approval_pending()
            && !self.copy_mode
            && !self.leaving_copy.get()
            && self.held.borrow().is_empty()
            && !self.bar.borrow().holding(Instant::now())
    }

    /// FR-117. Encola todo o nada en la propia sesión, sin reintentos en segundo plano.
    fn write_verified(&mut self, bytes: &[u8], ack: Option<Box<dyn FnOnce(bool) + Send>>) -> bool {
        if bytes.is_empty()
            || !self.ready_for_dispatch()
            // ConPTY conoce la salida del cliente antes de que la UI procese Event::Exit.
            || self.with_session(|s| {
                s.pty.exit_code().is_none()
                    && match ack {
                        Some(ack) => s.try_write_prompt(bytes, ack),
                        None => s.try_write_paste(bytes),
                    }
            }) != Some(true)
        {
            return false;
        }
        if let Some(tx) = &self.input_tx {
            let _ = tx.unbounded_send(super::Msg::Input);
        }
        self.clear_selection();
        self.scroll_bottom();
        true
    }

    pub(crate) fn run_verified_task(&mut self, task: &agm_core::tasks::Task) -> bool {
        let bytes = agm_core::tasks::run_bytes(task, self.bracketed_paste());
        if !self.write_verified(&bytes, None) {
            return false;
        }
        self.log(format!("tarea: ejecutada ({} bytes)", bytes.len()));
        true
    }

    /// Story 162 (FR-110): ejecuta una tarea escribiendo [`agm_core::tasks::run_bytes`] tal cual (bracketed si la app
    /// lo activó; nunca interpola el nombre). `false` = sin sesión viva (aviso y nada escrito).
    pub fn run_task(&mut self, task: &agm_core::tasks::Task, cx: &mut Context<Self>) -> bool {
        if !self.session_alive() {
            self.paste_notice(
                "No hay sesión viva en este panel: no se ejecutó la tarea",
                cx,
            );
            return false;
        }
        if self.copy_mode {
            self.leave_copy_mode(cx);
        }
        let bytes = agm_core::tasks::run_bytes(task, self.bracketed_paste());
        self.clear_selection();
        self.scroll_bottom();
        self.write_paste(&bytes);
        self.log(format!("tarea: ejecutada ({} bytes)", bytes.len()));
        true
    }

    // ------------------------------------------------------------ pegar (story 60, FR-41 b/c)
    /// Aviso discreto (se retira solo a los 4 s; un único temporizador de una sola vez por aviso).
    pub(super) fn paste_notice(&mut self, msg: impl Into<String>, cx: &mut Context<Self>) {
        self.note("pegar", msg, cx);
    }

    /// Aviso discreto al pie (pegado, story 60; modo degradado de la barra, story 72).
    pub(super) fn note(&mut self, tag: &str, msg: impl Into<String>, cx: &mut Context<Self>) {
        let msg = msg.into();
        self.log(format!("{tag}: {msg}"));
        self.show_note(msg, cx);
    }

    fn show_note(&mut self, msg: String, cx: &mut Context<Self>) {
        self.paste_note = Some(msg);
        self.paste_note_seq += 1;
        let seq = self.paste_note_seq;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(4)).await;
            let _ = this.update(cx, |v, cx| {
                if v.paste_note_seq == seq && v.paste_note.take().is_some() {
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Inserta rutas POSIX entrecomilladas (sin Intro; por bracketed paste si está activo). Avisa de las omitidas.
    /// `trailing`: un espacio final (soltar, story 61), para que otra ruta soltada a continuación no quede pegada a la anterior.
    pub(super) fn insert_paths(
        &mut self,
        paths: &[String],
        skipped: usize,
        trailing: bool,
        cx: &mut Context<Self>,
    ) {
        let (mut txt, bad) = agm_core::termpaste::paths_text(paths);
        if !txt.is_empty() {
            if trailing {
                txt.push(' ');
            }
            self.clear_selection();
            self.scroll_bottom();
            self.paste_text(&txt);
        }
        let omitted = skipped + bad;
        if omitted > 0 {
            self.paste_notice(format!("{omitted} ruta(s) omitida(s): nombre con caracteres no admitidos o ruta no accesible desde WSL"), cx);
        }
    }

    // ------------------------------------------------------------ pegado seguro (story 158, FR-112)
    /// Pega `text`: con ≥ 2 líneas y `paste_confirm` activo abre «Pegar N líneas» (S336). `bracketed` no exime con tmux de por
    /// medio (QA 156 H2); solo sin tmux el modo del emulador es el de la aplicación (`needs_confirm_trusting`).
    pub(super) fn paste_or_confirm(&mut self, text: &str, cx: &mut Context<Self>) {
        let enabled = crate::settings_view::paste_confirm();
        let bracketed = self.mode().contains(TermMode::BRACKETED_PASTE);
        let n = agm_core::termpaste::needs_confirm_trusting(
            text,
            bracketed,
            self.tmux.is_none(),
            enabled,
        );
        match n {
            Some(lines) => {
                self.log(format!("pegar: {lines} lineas, pide confirmacion"));
                self.pending_paste = Some(PendingPaste {
                    text: text.to_string(),
                    lines,
                    _guard: self.gate.block(),
                });
                cx.notify();
            }
            None => {
                self.clear_selection();
                self.scroll_bottom();
                self.paste_text(text);
            }
        }
    }

    /// Resuelve la confirmación: `true` pega (sin Intro), `false` descarta sin escribir nada.
    pub(super) fn confirm_paste(&mut self, ok: bool, cx: &mut Context<Self>) {
        let Some(p) = self.pending_paste.take() else {
            return;
        };
        let PendingPaste {
            text,
            lines,
            _guard,
        } = p;
        drop(_guard);
        if ok {
            self.log(format!("pegar: {lines} lineas confirmadas"));
            self.clear_selection();
            self.scroll_bottom();
            self.paste_text(&text);
        } else {
            self.log(format!("pegar: {lines} lineas canceladas"));
        }
        cx.notify();
    }

    fn clip_has_data(&self) -> bool {
        #[cfg(feature = "test-hooks")]
        if let Some(t) = &self.fake_clip {
            return !t.is_empty();
        }
        let c = agm_core::treeops::clipboard();
        c.has_items() || c.has_text() || c.has_image()
    }

    /// Ctrl+V consulta el programa activo y la pantalla alterna en segundo plano (FR-123).
    /// Sin tmux se usa el agente de lanzamiento y el modo local del emulador.
    pub(super) fn ctrl_v(&mut self, cx: &mut Context<Self>) {
        if self.gate.blocked() {
            return;
        }
        let Some(ops) = &self.tmux else {
            self.ctrl_v_decide(None, cx);
            return;
        };
        if self.ctrl_v_busy {
            return; // consulta en vuelo: la pulsación se consume
        }
        self.ctrl_v_busy = true;
        let query = ops.paste_context.clone();
        let nonce = self.nonce.clone();
        let task = cx.background_executor().spawn(async move { query() });
        cx.spawn(async move |this, cx| {
            let context = task.await;
            let _ = this.update(cx, |v, cx| {
                v.ctrl_v_busy = false;
                if v.nonce == nonce {
                    v.ctrl_v_decide(context.as_ref(), cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn ctrl_v_decide(&mut self, context: Option<&PasteContext>, cx: &mut Context<Self>) {
        use agm_core::termpaste::{ctrl_v_action, paste_for_agent, CtrlV};
        if self.gate.blocked() {
            return;
        }
        let alt = context.map(|c| c.alt).or_else(|| {
            self.tmux
                .is_none()
                .then(|| self.mode().contains(TermMode::ALT_SCREEN))
        });
        // Si tmux no respondió, el lanzamiento por sí solo no identifica al proceso actual.
        let agent = alt.is_some() && paste_for_agent(context, self.launch_agent);
        self.log(format!("ctrl+v: alternate_on={alt:?} agente={agent}"));
        if agent {
            self.paste_clipboard(true, cx);
            return;
        }
        match ctrl_v_action(alt, self.clip_has_data()) {
            CtrlV::SendCtrlV => self.write(&[0x16]),
            CtrlV::Paste => {
                if !self.paste_clipboard(false, cx) {
                    self.write(&[0x16]);
                }
            }
        }
    }

    /// Solo verificación: portapapeles simulado (`None` = usar el del sistema).
    #[cfg(feature = "test-hooks")]
    pub fn test_fake_clip(&mut self, t: Option<String>) {
        self.fake_clip = t;
    }

    /// Solo verificación: suelta rutas POSIX sintéticas (como `drop_rows`).
    #[cfg(feature = "test-hooks")]
    pub fn test_drop(
        &mut self,
        paths: Vec<String>,
        shift: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.drop_insert(paths, 0, shift, w, cx);
    }

    /// Solo verificación: Ctrl+Shift+V.
    #[cfg(feature = "test-hooks")]
    pub fn test_paste(&mut self, cx: &mut Context<Self>) {
        self.paste_clipboard(true, cx);
    }

    /// Solo verificación: Ctrl+V.
    #[cfg(feature = "test-hooks")]
    pub fn test_ctrl_v(&mut self, cx: &mut Context<Self>) {
        self.ctrl_v(cx);
    }

    /// Solo verificación: líneas de la confirmación abierta.
    #[cfg(feature = "test-hooks")]
    pub fn test_pending_lines(&self) -> Option<usize> {
        self.pending_paste.as_ref().map(|p| p.lines)
    }

    /// Diálogo «Pegar N líneas» (superpuesto al terminal, con velo): vista previa acotada; Intro pega, Esc cancela.
    pub(super) fn render_paste_confirm(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.pending_paste.as_ref()?;
        let t = cx.theme();
        let c = th::color;
        let mut prev: Vec<String> = p
            .text
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .lines()
            .take(PREVIEW_LINES)
            .map(|l| {
                let mut o: String = l.chars().take(PREVIEW_COLS).collect();
                if l.chars().count() > PREVIEW_COLS {
                    o.push('…');
                }
                o
            })
            .collect();
        if p.lines > PREVIEW_LINES {
            prev.push(format!("… (+{} líneas)", p.lines - PREVIEW_LINES));
        }
        let btn = |id: &'static str, label: &str, on: bool, ok: bool, cx: &mut Context<Self>| {
            let b = th::text(th::control_button(id, t), t.text.sm)
                .font_weight(th::weight(t.text.md.weight))
                .h(px(t.heights.button))
                .px(px(t.space.s3))
                .border_color(c(t.control.border))
                .child(label.to_string());
            th::control_focus(b, t, on).on_click(
                cx.listener(move |this, _e: &ClickEvent, _w, cx| this.confirm_paste(ok, cx)),
            )
        };
        let card = div()
            .id("term-paste-confirm")
            .w(px(t.widths.dialog))
            .flex()
            .flex_col()
            .gap(px(t.space.s4))
            .p(px(t.space.s5))
            .bg(c(t.bg.overlay))
            .border(px(t.borders.hairline))
            .border_color(c(t.border.default))
            .rounded(px(t.radii.lg))
            .shadow(vec![th::shadow(t.elevation.level2)])
            .on_any_mouse_down(|_e, _w, cx| cx.stop_propagation())
            .child(
                th::text(div(), t.text.lg)
                    .text_color(c(t.fg.primary))
                    .child(format!("Pegar {} líneas", p.lines)),
            )
            .child(
                th::text(div(), t.text.sm)
                    .text_color(c(t.fg.secondary))
                    .child("Se pegará el texto sin ejecutarlo (no se añade Intro)."),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .p(px(t.space.s2))
                    .bg(c(t.bg.raised))
                    .border(px(t.borders.hairline))
                    .border_color(c(t.border.default))
                    .rounded(px(t.radii.md))
                    .children(prev.into_iter().map(|l| {
                        th::text(div(), t.text.xs)
                            .text_color(c(t.fg.secondary))
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .child(if l.is_empty() { " ".to_string() } else { l })
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap(px(t.space.s2))
                    .child(btn("term-paste-cancel", "Cancelar", false, false, cx))
                    .child(btn("term-paste-ok", "Pegar", true, true, cx)),
            );
        Some(
            div()
                .id("term-paste-velo")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(th::alpha(t.scrim))
                .occlude()
                .on_any_mouse_down(cx.listener(|this, _e: &MouseDownEvent, _w, cx| {
                    this.confirm_paste(false, cx);
                    cx.stop_propagation();
                }))
                .child(card)
                .into_any_element(),
        )
    }

    // ------------------------------------------------------------ soltar archivos (story 61, FR-47)
    /// Hay una sesión viva donde escribir (ni terminada, ni panel muerto en tmux, ni cliente salido).
    pub(crate) fn session_alive(&self) -> bool {
        self.ended.is_none()
            && !self.dead_in_tmux()
            && !self.client_exited
            && self.with_session(|_| ()).is_some()
    }

    /// Inserta las rutas soltadas (POSIX absolutas): relativas al proyecto si están dentro, absolutas si están fuera o con Mayús;
    /// entrecomilladas, sin Intro, por bracketed paste si la app lo activó (`insert_paths`). Sin sesión viva: aviso y nada se escribe.
    pub(super) fn drop_insert(
        &mut self,
        mut paths: Vec<String>,
        skipped: usize,
        shift: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let total = paths.len();
        let over = agm_core::termpaste::cap_drop(&mut paths);
        self.log(format!(
            "soltar: {total} ruta(s), {skipped} descartada(s), mayus={shift}"
        ));
        if !self.session_alive() {
            self.paste_notice("No hay sesión viva en este panel: no se insertó nada", cx);
            return;
        }
        self.focus.focus(w, cx);
        // Story 158 (S337): relativas al cwd VIVO del panel (consulta puntual en segundo plano, solo al soltar); sin respuesta a
        // tiempo, o sin tmux, a la raíz del proyecto.
        let Some(cwd_fn) = self.tmux.as_ref().map(|o| o.cwd.clone()) else {
            self.finish_drop(None, &paths, skipped, shift, over, total, cx);
            return;
        };
        let task = cx.background_executor().spawn(async move { cwd_fn() });
        let timer = cx.background_executor().timer(DROP_CWD_WAIT);
        cx.spawn(async move |this, cx| {
            let cwd = match futures::future::select(task, timer).await {
                futures::future::Either::Left((r, _)) => r.map(|(p, _home)| p),
                futures::future::Either::Right(_) => None,
            };
            let _ = this.update(cx, |v, cx| {
                v.finish_drop(cwd, &paths, skipped, shift, over, total, cx)
            });
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_drop(
        &mut self,
        cwd: Option<String>,
        paths: &[String],
        skipped: usize,
        shift: bool,
        over: usize,
        total: usize,
        cx: &mut Context<Self>,
    ) {
        if !self.session_alive() {
            self.paste_notice("No hay sesión viva en este panel: no se insertó nada", cx);
            return;
        }
        let rel = agm_core::termpaste::drop_paths_cwd(cwd.as_deref(), &self.drop_dir, paths, shift);
        self.insert_paths(&rel, skipped, true, cx);
        if over > 0 {
            // S180: tope de 256 rutas por inserción; el aviso sustituye al de omitidas (que ya habría salido).
            self.paste_notice(
                format!(
                    "{} de {total} rutas insertadas (tope por soltar)",
                    agm_core::termpaste::MAX_DROP_PATHS
                ),
                cx,
            );
        }
    }

    /// ¿Mayús pulsada al soltar? Durante un arrastre OLE del Explorador la ventana no recibe las teclas (el bucle modal del origen
    /// las retiene) y el `MouseUp` sintético de GPUI no lleva modificadores: `Window::modifiers` no ve Mayús. Se consulta el estado
    /// físico del teclado (QA 61, D2).
    pub(super) fn shift_down(w: &Window) -> bool {
        #[cfg(windows)]
        // SAFETY: llamada sin punteros; solo lee el estado del teclado.
        let key =
            unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(0x10) } < 0;
        #[cfg(not(windows))]
        let key = false;
        w.modifiers().shift || key
    }

    /// Fila(s) arrastrada(s) desde el árbol de archivos (`DragRow`).
    pub(super) fn drop_rows(
        &mut self,
        d: &crate::tree_view::DragRow,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Story 78 (FR-63): todo el lote arrastrado (raíces mínimas, orden visual), una ruta por elemento, en una sola línea.
        let items = d.items(cx);
        let (paths, bad) = agm_core::termpaste::posix_paths(&items);
        self.drop_insert(paths, bad, Self::shift_down(w), w, cx);
    }

    /// Archivos soltados desde el Explorador de Windows (`ExternalPaths`): `C:\x` -> `/mnt/c/x`; UNC de otra distro o de red, rechazadas.
    pub(super) fn drop_external(
        &mut self,
        d: &ExternalPaths,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let raw: Vec<String> = d
            .paths()
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        let clip = agm_core::treeops::clip_from_paths(&raw, false, 0);
        let (paths, bad) = agm_core::termpaste::posix_paths(&clip.items);
        self.drop_insert(paths, bad + clip.rejected.len(), Self::shift_down(w), w, cx);
    }

    /// Pega el portapapeles: archivos (`CF_HDROP`) > texto > imagen (S88). `true` = había algo que pegar (y se atendió, aunque la
    /// imagen termine en segundo plano). `false` = nada pegable. `notify` pide un aviso, también con Ctrl+V de un agente.
    pub(super) fn paste_clipboard(&mut self, notify: bool, cx: &mut Context<Self>) -> bool {
        use agm_core::termpaste::{pick, Source};
        if self.gate.blocked() {
            return true;
        }
        #[cfg(feature = "test-hooks")]
        if let Some(t) = self.fake_clip.clone() {
            // Solo verificación: portapapeles simulado, nunca el del sistema.
            if t.is_empty() {
                if notify {
                    self.paste_notice(
                        "El portapapeles está vacío o tiene un formato que no se puede pegar",
                        cx,
                    );
                }
                return false;
            }
            self.paste_or_confirm(&t, cx);
            return true;
        }
        let clip = agm_core::treeops::clipboard();
        let (files, text, image) = (clip.has_items(), clip.has_text(), clip.has_image());
        match pick(files, text, image) {
            Source::Files => {
                match clip.get() {
                    Some(fc) if !fc.items.is_empty() => {
                        let (paths, bad) = agm_core::termpaste::posix_paths(&fc.items);
                        self.insert_paths(&paths, bad + fc.rejected.len(), false, cx);
                    }
                    Some(fc) => {
                        let why = fc
                            .rejected
                            .first()
                            .cloned()
                            .unwrap_or_else(|| "No hay archivos en el portapapeles".into());
                        // El detalle de rechazo puede contener una ruta privada del portapapeles.
                        self.log("pegar: lista de archivos sin rutas admitidas".into());
                        self.show_note(why, cx);
                    }
                    None => self
                        .paste_notice("No se pudo leer la lista de archivos del portapapeles", cx),
                }
                true
            }
            Source::Text | Source::Image => {
                if text {
                    if let Some(t) = cx
                        .read_from_clipboard()
                        .and_then(|c| c.text())
                        .filter(|t| !t.is_empty())
                    {
                        self.paste_or_confirm(&t, cx);
                        return true;
                    }
                }
                if image {
                    self.paste_image(cx);
                    return true;
                }
                if notify {
                    self.paste_notice(
                        "El portapapeles está vacío o tiene un formato que no se puede pegar",
                        cx,
                    );
                }
                false
            }
            Source::Nothing => {
                if notify {
                    self.paste_notice(
                        "El portapapeles está vacío o tiene un formato que no se puede pegar",
                        cx,
                    );
                }
                false
            }
        }
    }

    /// Imagen del portapapeles: el hilo de UI solo copia el bloque; PNG + `%TEMP%\agm-paste` en segundo plano y luego se inserta la
    /// ruta (traducida a `/mnt/c/…`) entrecomillada.
    pub(super) fn paste_image(&mut self, cx: &mut Context<Self>) {
        if self.pasting_image {
            return;
        }
        let raw = match agm_core::treeops::clipboard().image() {
            Ok(Some(r)) => r,
            Ok(None) => {
                return self
                    .paste_notice("El portapapeles no tiene una imagen que se pueda pegar", cx)
            }
            Err(m) => return self.paste_notice(m, cx),
        };
        self.log(format!(
            "pegar imagen ({:?}, {} B)",
            raw.kind,
            raw.bytes.len()
        ));
        self.pasting_image = true;
        self.paste_notice("Guardando imagen…", cx);
        let task = cx.background_executor().spawn(async move {
            let png = agm_core::clipimg::to_png(&raw)?;
            drop(raw);
            let p = agm_core::pastedir::save_png(&png)?;
            let canon = agm_core::pastedir::canonical(&p);
            agm_core::model::to_wsl("", &canon.to_string_lossy()).ok_or_else(|| {
                format!(
                    "La ruta temporal «{}» no es accesible desde WSL",
                    canon.display()
                )
            })
        });
        cx.spawn(async move |this, cx| {
            let r: Result<String, String> = task.await;
            let _ = this.update(cx, |v, cx| {
                v.pasting_image = false;
                match r {
                    Ok(path) => {
                        v.paste_note = None;
                        v.insert_paths(&[path], 0, false, cx);
                    }
                    Err(m) => v.paste_notice(m, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ menú contextual (story 60)
    pub(super) fn open_menu(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        if self.gate.blocked() || self.ctx_menu.is_some() {
            return;
        }
        let clip = agm_core::treeops::clipboard();
        let can_paste = clip.has_items() || clip.has_text() || clip.has_image();
        let items = vec![
            (
                "Copiar",
                agm_core::shortcuts::keys("terminal.copy"),
                MenuAct::Copy,
                self.selected_text().is_some(),
            ),
            (
                "Pegar",
                agm_core::shortcuts::keys("terminal.paste"),
                MenuAct::Paste,
                can_paste,
            ),
        ];
        let sel = items.iter().position(|i| i.3).unwrap_or(0);
        self.ctx_menu = Some(CtxMenu {
            pos,
            items,
            sel,
            _guard: self.gate.block(),
        });
        cx.notify();
    }

    pub(super) fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.ctx_menu.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn run_menu(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(item) = self.ctx_menu.as_ref().and_then(|m| m.items.get(i).copied()) else {
            return;
        };
        if !item.3 {
            return;
        }
        self.ctx_menu = None; // suelta el guard antes de actuar
        match item.2 {
            MenuAct::Copy => self.copy_selection(cx),
            MenuAct::Paste => {
                self.paste_clipboard(true, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn menu_key(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(m) = &mut self.ctx_menu else { return };
        match key {
            "up" | "down" => {
                let dir: isize = if key == "down" { 1 } else { -1 };
                let mut i = m.sel as isize + dir;
                while i >= 0 && (i as usize) < m.items.len() {
                    if m.items[i as usize].3 {
                        m.sel = i as usize;
                        break;
                    }
                    i += dir;
                }
                cx.notify();
            }
            "enter" | "space" => {
                let i = m.sel;
                self.run_menu(i, cx);
            }
            _ => self.close_menu(cx), // Esc o cualquier otra tecla: cierra
        }
    }

    pub(super) fn render_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.pending_paste.is_some() {
            return self.render_paste_confirm(cx); // story 158: el diálogo de pegado ocupa el lugar del menú
        }
        let m = self.ctx_menu.as_ref()?;
        let t = cx.theme();
        let c = th::color;
        let rows: Vec<AnyElement> = m
            .items
            .iter()
            .enumerate()
            .map(|(i, it)| {
                let (label, hint, _, enabled) = *it;
                let on = i == m.sel && enabled;
                th::text(div().id(("term-ctx-fila", i)), t.text.base)
                    .h(px(t.heights.palette_row))
                    .flex_none()
                    .pl(px(if on {
                        t.space.s3 - t.borders.marker
                    } else {
                        t.space.s3
                    }))
                    .pr(px(t.space.s3))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(t.space.s3))
                    .when(enabled, |d| d.cursor_pointer())
                    .when(on, |d| {
                        d.bg(c(t.selection))
                            .border_l(px(t.borders.marker))
                            .border_color(c(t.accent.base))
                    })
                    .text_color(c(if !enabled {
                        t.fg.muted
                    } else if on {
                        t.fg.primary
                    } else {
                        t.fg.secondary
                    }))
                    .on_hover(cx.listener(move |this, h: &bool, _w, cx| {
                        if *h {
                            if let Some(m) = &mut this.ctx_menu {
                                if m.items.get(i).is_some_and(|x| x.3) {
                                    m.sel = i;
                                    cx.notify();
                                }
                            }
                        }
                    }))
                    .on_click(
                        cx.listener(move |this, _e: &ClickEvent, _w, cx| this.run_menu(i, cx)),
                    )
                    .child(div().flex_1().child(label))
                    .child(
                        th::text(div(), t.text.xs)
                            .flex_none()
                            .text_color(c(t.fg.muted))
                            .child(hint),
                    )
                    .into_any_element()
            })
            .collect();
        let card = div()
            .id("term-ctx-menu")
            .w(px(t.widths.ctx_menu))
            .occlude()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(c(t.bg.overlay))
            .border(px(t.borders.hairline))
            .border_color(c(t.border.default))
            .rounded(px(t.radii.lg))
            .shadow(vec![th::shadow(t.elevation.level2)])
            .on_any_mouse_down(|_e, _w, cx| cx.stop_propagation())
            // Clic fuera: cierra (el clic sigue a lo que haya debajo y decide el foco).
            .on_mouse_down_out(cx.listener(|this, _e: &MouseDownEvent, _w, cx| this.close_menu(cx)))
            .children(rows);
        Some(
            deferred(anchored().position(m.pos).snap_to_window().child(card))
                .with_priority(3)
                .into_any_element(),
        )
    }

    /// Aviso discreto de pegado: franja al pie (misma familia visual que la banda de modo copia), sin capturar el ratón.
    pub(super) fn render_paste_note(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let msg = self.paste_note.clone()?;
        let t = cx.theme();
        let c = th::color;
        Some(
            th::text(div(), t.text.xs)
                .id("aviso-pegar")
                .absolute()
                .bottom_0()
                .right_0()
                .max_w_full()
                .px(px(t.space.s3))
                .py(px(t.space.s1))
                .bg(c(t.bg.raised))
                .border_t(px(t.borders.hairline))
                .border_l(px(t.borders.hairline))
                .border_color(c(t.border.default))
                .text_color(c(t.fg.primary))
                .child(msg)
                .into_any_element(),
        )
    }
}
