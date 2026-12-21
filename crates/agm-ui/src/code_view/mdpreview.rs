//! Lectura Markdown de ancho completo y vista dividida del editor (FR-99 y FR-122).
//!
//! - **Una sola implementación de render**: el panel es un `MdView` (el del manual) alimentado con `agm_md`; aquí solo hay
//!   pegamento (apertura, debounce, sincronía del desplazamiento, enlaces).
//! - **Debounce 150 ms y fuera del hilo de UI**: `preview_tick` (en cada `render`, sin temporizadores en reposo) compara la
//!   revisión del documento con la última vista; si cambió, lanza UNA tarea por cambio que espera 150 ms, toma una copia
//!   del texto (acotada a 1 MiB, con aviso) y la analiza en el ejecutor de fondo; el `Doc` listo se instala con
//!   `MdView::set_parsed`. Las tareas obsoletas (otra generación, otra ranura) descartan su resultado.
//! - **Sincronía**: el editor es el maestro; cuando cambia el bloque de primer nivel de su línea superior
//!   (`Doc::block_at_line`), el panel sube ese bloque. Tras reanalizar se vuelve a sincronizar con el editor.
//! - **Enlaces**: relativos contra la carpeta del archivo; un archivo se abre como ranura de este mismo visor (FR-67), una
//!   URL `http(s)` en el navegador (FR-69); las anclas las resuelve `MdView`.
use super::*;
use crate::md_view::{LinkTarget, MdContext, MdView};
use std::time::Duration;

/// Espera tras el último cambio antes de volver a analizar.
const DEBOUNCE: Duration = Duration::from_millis(150);
/// Tope de fuente que se previsualiza (los archivos mayores se recortan con aviso).
pub(super) const PREVIEW_MAX: usize = 1 << 20;

/// Extensiones que admiten vista previa (sin distinguir mayúsculas).
pub(super) fn is_md_path(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match name.rsplit_once('.') {
        Some((stem, ext)) => {
            !stem.is_empty()
                && (ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown"))
        }
        None => false,
    }
}

/// Carpeta del archivo (base de enlaces e imágenes), con la barra de la propia ruta; `None` si no tiene carpeta.
pub(super) fn base_dir_of(path: &str) -> Option<std::path::PathBuf> {
    let i = path.rfind(['/', '\\'])?;
    let dir = if i == 0 { &path[..1] } else { &path[..i] };
    Some(std::path::PathBuf::from(dir))
}

/// Firma de lo que la vista previa ya muestra: ranura (época), revisión del documento en edición (o `None` en el visor de
/// solo lectura) y número de líneas (solo cuenta en el visor).
type Sig = (u64, Option<u64>, usize);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Mode {
    Source,
    Reading,
    Split,
}

impl Mode {
    fn toggle_reading(self) -> Self {
        match self {
            Self::Source => Self::Reading,
            Self::Reading | Self::Split => Self::Source,
        }
    }

    fn toggle_split(self) -> Self {
        match self {
            Self::Source | Self::Reading => Self::Split,
            Self::Split => Self::Reading,
        }
    }
}

/// Estado del panel (vive en la vista, no en la ranura: al cambiar de archivo se queda y se recarga).
pub(super) struct Preview {
    md: Entity<MdView>,
    focus: FocusHandle,
    pub(super) mode: Mode,
    motion: crate::motion::Motion,
    /// Ruta para la que se fijó el contexto de enlaces.
    path: String,
    sig: Option<Sig>,
    gen: u64,
    /// La fuente mostrada es un recorte del archivo.
    clipped: bool,
    ready: bool,
    /// Bloque del editor con el que está sincronizado el panel (`None` = falta sincronizar).
    synced: Option<usize>,
}

#[cfg(feature = "test-hooks")]
impl Preview {
    pub(super) fn gen(&self) -> u64 {
        self.gen
    }
    pub(super) fn clipped(&self) -> bool {
        self.clipped
    }
    pub(super) fn md(&self) -> &Entity<MdView> {
        &self.md
    }
    pub(super) fn synced(&self) -> Option<usize> {
        self.synced
    }
}

impl CodeView {
    #[cfg(feature = "test-hooks")]
    pub(crate) fn preview_focus(&self) -> Option<FocusHandle> {
        self.preview
            .as_ref()
            .filter(|p| p.mode != Mode::Source)
            .map(|p| p.focus.clone())
    }

    pub(super) fn preview_mode(&self) -> Mode {
        self.preview.as_ref().map_or(Mode::Source, |p| p.mode)
    }

    pub(super) fn show_code_for_action(&mut self, cx: &mut Context<Self>) {
        if self.preview_mode() == Mode::Reading {
            self.set_preview_mode(Mode::Source, cx);
        }
    }

    /// ¿Admite vista previa el archivo activo?
    pub(super) fn can_preview(&self) -> bool {
        is_md_path(&self.path)
            && self.static_title.is_none()
            && !self.is_image()
            && !self.binary
            && matches!(self.status, Status::Ready)
    }

    /// Ctrl+Shift+V (atajo `editor.md_preview`, reasignable) con el foco en el visor/editor de un `.md`.
    pub(super) fn preview_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if self.dialog.is_some() || self.static_title.is_some() || !is_md_path(&self.path) {
            return false;
        }
        let Some(chord) = crate::keys::chord_of(&ev.keystroke) else {
            return false;
        };
        if agm_core::shortcuts::is_active_chord("editor.md_split", &chord) {
            self.toggle_md_split(cx);
            return true;
        }
        if !agm_core::shortcuts::is_active_chord("editor.md_preview", &chord) {
            return false;
        }
        if self.diff.pane.is_none() {
            self.toggle_md_preview(cx);
        }
        true
    }

    /// Alterna entre el código y la lectura. Mantiene el documento renderizado y su posición.
    pub fn toggle_md_preview(&mut self, cx: &mut Context<Self>) {
        if !is_md_path(&self.path) {
            return self.set_notice(
                "La vista previa solo está disponible para archivos Markdown (.md, .markdown)"
                    .into(),
                false,
                cx,
            );
        }
        self.set_preview_mode(self.preview_mode().toggle_reading(), cx);
    }

    pub(super) fn toggle_md_split(&mut self, cx: &mut Context<Self>) {
        self.set_preview_mode(self.preview_mode().toggle_split(), cx);
    }

    fn set_preview_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if self.dialog.is_some() || (mode != Mode::Source && !self.can_preview()) {
            return;
        }
        if mode == Mode::Reading {
            self.stop_drag();
            if let Some(st) = &mut self.edit {
                st.preedit.clear();
            }
            self.close_find(cx);
        }
        if mode != Mode::Source {
            self.close_diff_pane(cx);
        }
        let motion = crate::motion::entrance_motion(cx.theme());
        let sig = self.preview_sig();
        if let Some(p) = &mut self.preview {
            if mode == Mode::Split {
                p.synced = None;
            }
            if p.mode == Mode::Source && p.sig != Some(sig) {
                // Al volver a leer tras editar, no mostrar el documento anterior durante el debounce.
                p.ready = false;
            }
            p.mode = mode;
            p.motion = motion;
        } else {
            let ctx = self.preview_ctx(cx.weak_entity());
            let md = cx.new(|cx| MdView::new(Arc::from(""), ctx, cx));
            let focus = md.read(cx).focus_handle();
            self.preview = Some(Preview {
                md,
                focus,
                mode,
                motion,
                path: self.path.clone(),
                sig: None,
                gen: 0,
                clipped: false,
                ready: false,
                synced: None,
            });
            self.preview_refresh(true, cx);
        }
        cx.notify();
    }

    pub(super) fn reading_has_keyboard(&self, window: &Window) -> bool {
        self.preview.as_ref().is_some_and(|p| match p.mode {
            Mode::Reading => true,
            Mode::Split => p.focus.is_focused(window),
            Mode::Source => false,
        })
    }

    /// Atiende las teclas de lectura que no consumió el propio documento.
    pub(super) fn reading_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.reading_has_keyboard(window) || self.dialog.is_some() {
            return false;
        }
        let k = &ev.keystroke;
        if k.key == "escape" {
            self.show_code_for_action(cx);
            self.focus.focus(window, cx);
        } else if k.key == "s"
            && k.modifiers.control
            && !k.modifiers.shift
            && !k.modifiers.alt
            && !k.modifiers.platform
            && self.edit.is_some()
        {
            self.save(SaveOpts::default(), None, cx);
        } else if k.modifiers.alt
            || k.modifiers.platform
            || (k.modifiers.control && !matches!(k.key.as_str(), "home" | "end"))
        {
            return false;
        } else if let Some(p) = &self.preview {
            p.md.update(cx, |m, cx| m.key(ev, cx));
        }
        true
    }

    fn preview_ctx(&self, weak: WeakEntity<CodeView>) -> MdContext {
        let mut ctx = MdContext::new(move |t, cx| {
            let _ = weak.update(cx, |v, cx| v.preview_link(t, cx));
        });
        if let Some(d) = base_dir_of(&self.path) {
            ctx = ctx.with_base_dir(d);
        }
        ctx
    }

    /// Clic en un enlace del panel (las anclas no llegan aquí): archivo → ranura de este visor; web → navegador.
    fn preview_link(&mut self, t: LinkTarget, cx: &mut Context<Self>) {
        match t {
            LinkTarget::Anchor(_) => {}
            LinkTarget::Path { path, .. } => {
                let mut full = path.to_string_lossy().into_owned();
                if matches!(self.root, Root::Wsl { .. }) {
                    full = full.replace('\\', "/"); // `join` de Windows mete `\` en rutas de WSL
                }
                let root = self.root.clone();
                if !self.open_slot(full.clone(), root, false, None, true, cx) {
                    (self.log)(format!(
                        "vista previa: no se pudo abrir {full} (diálogo o guardado en curso)"
                    ));
                }
            }
            LinkTarget::Web(u) => {
                #[cfg(feature = "test-hooks")]
                if std::env::var("AGM_TEST_URL_LOG").is_ok_and(|v| v == "1") {
                    (self.log)(format!(
                        "enlace: open_url({u:?}) interceptada (AGM_TEST_URL_LOG), no se abre"
                    ));
                    return;
                }
                if let Err(e) = agm_core::shellopen::open_url(&u) {
                    self.set_notice(format!("No se puede abrir el enlace: {e}"), true, cx);
                }
            }
        }
    }

    fn preview_sig(&self) -> Sig {
        match &self.edit {
            Some(st) => (self.epoch, Some(st.doc.revision()), 0),
            None => (self.epoch, None, self.lines.len()),
        }
    }

    /// En cada `render`: cierra el panel si el archivo dejó de ser Markdown, rehace el contexto si cambió la ruta y pide
    /// una actualización si el contenido cambió. No arma nada si no hay cambios.
    pub(super) fn preview_tick(&mut self, cx: &mut Context<Self>) {
        if self.preview.is_none() {
            return;
        }
        if !is_md_path(&self.path) || self.static_title.is_some() || self.is_image() {
            self.preview = None;
            return;
        }
        if self.binary || matches!(self.status, Status::Error(_)) {
            self.preview = None;
            return;
        }
        if self.preview_mode() == Mode::Source || !matches!(self.status, Status::Ready) {
            return;
        }
        let sig = self.preview_sig();
        let ctx = (self.preview.as_ref().is_some_and(|p| p.path != self.path))
            .then(|| self.preview_ctx(cx.weak_entity()));
        let Some(p) = self.preview.as_mut() else {
            return;
        };
        if let Some(ctx) = ctx {
            p.path = self.path.clone();
            p.ready = false;
            p.md.update(cx, |m, cx| {
                m.set_context(ctx, cx);
                m.scroll_to_block(0);
            });
        }
        let immediate = !p.ready;
        if p.sig != Some(sig) {
            self.preview_refresh(immediate, cx);
        }
    }

    /// Copia (acotada) del texto que se previsualiza y si hubo recorte.
    fn preview_snapshot(&self) -> (Arc<str>, bool) {
        let full: String = match &self.edit {
            Some(st) => st.doc.text(),
            None => self.lines.join("\n"),
        };
        let (s, cut) = agm_md::clip_source(&full, PREVIEW_MAX);
        (Arc::from(s), cut)
    }

    /// Lanza la actualización: espera el debounce (salvo la primera), copia el texto y lo analiza fuera del hilo de UI.
    fn preview_refresh(&mut self, immediate: bool, cx: &mut Context<Self>) {
        let sig = self.preview_sig();
        let ep = self.epoch;
        let Some(p) = self.preview.as_mut() else {
            return;
        };
        p.sig = Some(sig);
        p.gen += 1;
        let gen = p.gen;
        cx.spawn(async move |this, cx| {
            if !immediate {
                cx.background_executor().timer(DEBOUNCE).await;
            }
            let snap = this
                .update(cx, |v, _| {
                    let ok = v.epoch == ep && v.preview.as_ref().is_some_and(|p| p.gen == gen);
                    ok.then(|| v.preview_snapshot())
                })
                .ok()
                .flatten();
            let Some((text, clipped)) = snap else { return };
            let t2 = text.clone();
            let doc = cx
                .background_executor()
                .spawn(async move { agm_core::diag::catch_task(|| agm_md::parse(&t2)).ok() })
                .await;
            let Some(doc) = doc else { return };
            let doc = Arc::new(doc);
            let _ = this.update(cx, |v, cx| {
                if v.epoch != ep {
                    return;
                }
                let Some(p) = v.preview.as_mut().filter(|p| p.gen == gen) else {
                    return;
                };
                p.clipped = clipped;
                p.ready = true;
                p.synced = None;
                p.md.update(cx, |m, cx| m.set_parsed(text, doc, cx));
                cx.notify();
            });
        })
        .detach();
    }

    /// En cada `render`, tras fijar `top_hint`: si cambió el bloque de la línea superior del editor, sube ese bloque en el panel.
    pub(super) fn preview_sync(&mut self, cx: &mut Context<Self>) {
        let line = self.top_hint;
        let Some(p) = self
            .preview
            .as_mut()
            .filter(|p| p.mode == Mode::Split && p.ready)
        else {
            return;
        };
        let b = p.md.read(cx).doc().block_at_line(line);
        if p.synced != Some(b) {
            p.synced = Some(b);
            p.md.update(cx, |m, cx| {
                m.scroll_to_block(b);
                cx.notify();
            });
        }
    }

    pub(super) fn render_preview_panel(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.preview.as_ref().expect("modo Markdown activo");
        let t = cx.theme();
        let c = th::color;
        let ready = p.ready && p.path == self.path && matches!(self.status, Status::Ready);
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .when(p.mode == Mode::Split, |d| {
                d.border_l(px(t.borders.hairline))
                    .border_color(c(t.border.subtle))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_scroll(|_, _, cx| cx.stop_propagation())
            })
            .when(p.mode == Mode::Reading, |d| d.pt(th::px(t.space.s4)))
            .when(!ready || p.clipped, |d| {
                d.child(
                    th::text(div(), t.text.sm)
                        .flex_none()
                        .px(px(t.space.s4))
                        .py(px(t.space.s2))
                        .font_family(crate::fonts::ui_family())
                        .text_color(c(t.fg.secondary))
                        .child(if ready {
                            "Vista previa limitada al primer MiB"
                        } else {
                            "Preparando Markdown…"
                        }),
                )
            })
            .when(ready, |d| {
                d.child(div().flex_1().min_h_0().child(p.md.clone()))
            })
            .into_any_element()
    }

    pub(super) fn preview_opacity(&mut self, window: &Window) -> f32 {
        self.preview.as_mut().map_or(1.0, |p| {
            crate::motion::reveal_opacity(crate::motion::step(&mut p.motion, window), 0.85)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{base_dir_of, is_md_path, Mode};
    use std::path::PathBuf;

    #[test]
    fn la_lectura_ocupa_el_editor_hasta_pedir_la_division() {
        use Mode::*;
        assert_eq!(Source.toggle_reading(), Reading);
        assert_eq!(Reading.toggle_reading(), Source);
        assert_eq!(Source.toggle_split(), Split);
        assert_eq!(Reading.toggle_split(), Split);
        assert_eq!(Split.toggle_split(), Reading);
        assert_eq!(Split.toggle_reading(), Source);
    }

    #[test]
    fn solo_md_y_markdown_sin_distinguir_mayusculas() {
        for p in ["a.md", "/x/y/README.MD", r"C:\d\n.Markdown", "dir.v1/a.md"] {
            assert!(is_md_path(p), "{p}");
        }
        for p in [
            "a.mdx", "md", ".md", "a.txt", "a.md/b", "a.md.bak", "", "/x/.md",
        ] {
            assert!(!is_md_path(p), "{p}");
        }
    }

    #[test]
    fn la_carpeta_base_es_la_del_archivo() {
        assert_eq!(base_dir_of("/h/u/a.md"), Some(PathBuf::from("/h/u")));
        assert_eq!(base_dir_of(r"C:\p\a.md"), Some(PathBuf::from(r"C:\p")));
        assert_eq!(base_dir_of("/a.md"), Some(PathBuf::from("/")));
        assert_eq!(base_dir_of("a.md"), None);
    }
}
