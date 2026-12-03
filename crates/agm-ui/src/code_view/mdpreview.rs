//! Story 144 (FR-99, architecture §17.2 f, S232/S317): vista previa de Markdown en un panel derecho del `CodeView`.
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

/// Estado del panel (vive en la vista, no en la ranura: al cambiar de archivo se queda y se recarga).
pub(super) struct Preview {
    md: Entity<MdView>,
    /// Ruta para la que se fijó el contexto de enlaces.
    path: String,
    sig: Option<Sig>,
    gen: u64,
    /// La fuente mostrada es un recorte del archivo.
    clipped: bool,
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
        if !agm_core::shortcuts::is_active_chord("editor.md_preview", &chord) {
            return false;
        }
        self.toggle_md_preview(cx);
        true
    }

    /// Muestra u oculta el panel. En un archivo que no es Markdown solo avisa.
    pub fn toggle_md_preview(&mut self, cx: &mut Context<Self>) {
        if self.preview.take().is_some() {
            cx.notify();
            return;
        }
        if !is_md_path(&self.path) {
            return self.set_notice(
                "La vista previa solo está disponible para archivos Markdown (.md, .markdown)"
                    .into(),
                false,
                cx,
            );
        }
        if !self.can_preview() {
            return;
        }
        let weak = cx.weak_entity();
        let ctx = self.preview_ctx(weak);
        let md = cx.new(|cx| MdView::new(Arc::from(""), ctx, cx));
        self.preview = Some(Preview {
            md,
            path: self.path.clone(),
            sig: None,
            gen: 0,
            clipped: false,
            synced: None,
        });
        self.preview_refresh(true, cx);
        cx.notify();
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
        if !matches!(self.status, Status::Ready) || self.binary {
            return; // cargando otra ranura: se queda lo último hasta tener texto
        }
        let sig = self.preview_sig();
        let ctx = (self.preview.as_ref().is_some_and(|p| p.path != self.path))
            .then(|| self.preview_ctx(cx.weak_entity()));
        let Some(p) = self.preview.as_mut() else {
            return;
        };
        if let Some(ctx) = ctx {
            p.path = self.path.clone();
            p.md.update(cx, |m, cx| m.set_context(ctx, cx));
        }
        if p.sig != Some(sig) {
            self.preview_refresh(false, cx);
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
                p.synced = None; // el editor manda: se vuelve a sincronizar en el siguiente pintado
                p.md.update(cx, |m, cx| m.set_parsed(text, doc, cx));
                cx.notify();
            });
        })
        .detach();
    }

    /// En cada `render`, tras fijar `top_hint`: si cambió el bloque de la línea superior del editor, sube ese bloque en el panel.
    pub(super) fn preview_sync(&mut self, cx: &mut Context<Self>) {
        let line = self.top_hint;
        let Some(p) = self.preview.as_mut() else {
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

    /// Panel de la derecha (cabecera con el nombre, aviso de recorte y «×»; debajo el `MdView`). `None` si está cerrado.
    pub(super) fn render_preview_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.preview.as_ref()?;
        let t = cx.theme();
        let c = th::color;
        Some(
            div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .flex()
                .flex_col()
                .border_l(px(t.borders.hairline))
                .border_color(c(t.border.subtle))
                .child(
                    th::text(div(), t.text.sm)
                        .flex_none()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(t.space.s2))
                        .px(px(t.space.s3))
                        .py(px(t.space.s1))
                        .font_family(crate::fonts::ui_family())
                        .text_color(c(t.fg.secondary))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .child(if p.clipped {
                                    "Vista previa · se muestra solo el primer MiB del archivo"
                                } else {
                                    "Vista previa"
                                }),
                        )
                        .child(
                            div()
                                .id("md-preview-cerrar")
                                .flex_none()
                                .cursor_pointer()
                                .px(px(t.space.s2))
                                .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                                    this.toggle_md_preview(cx)
                                }))
                                .child("×"),
                        ),
                )
                .child(div().flex_1().min_h_0().child(p.md.clone()))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{base_dir_of, is_md_path};
    use std::path::PathBuf;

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
