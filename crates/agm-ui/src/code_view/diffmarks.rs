//! Story 142 (FR-98, architecture §17.2 e): marcas de diff contra `HEAD` en el margen del editor, salto entre cambios
//! (Alt+F5 / Alt+Mayús+F5) y «Ver cambios» (diff unificado de solo lectura).
//!
//! La base (`HEAD:<archivo>`) y el diff se calculan SIEMPRE en el ejecutor de fondo (`agm_core::diffbase::head_base` y
//! `linediff::hunks` bloquean); el resultado llega con la época de la ranura y la generación de la petición, y se
//! descarta si ya es obsoleto. Se pide al instalar el editor, al guardar, al recargar desde disco y cuando cambia la
//! señal del árbol (`.git/HEAD|index` y cambios del árbol; ya existente): sin temporizador ni sondeo. Las marcas
//! reflejan el texto en el momento de la petición (no se recalculan al teclear).
use super::*;
use agm_core::diffbase;
use agm_core::linediff::{self, Hunk, HunkKind};

/// Estado de diff de la ranura (viaja con ella al aparcarla).
#[derive(Default)]
pub(super) struct DiffState {
    /// Cambios respecto a `HEAD` (vacío = sin marcas: fuera del repositorio, sin `git` o sin cambios).
    pub hunks: Arc<Vec<Hunk>>,
    /// Generación de la última petición: un resultado de otra generación se descarta.
    gen: u64,
    /// Época de la ranura con un cálculo en vuelo (`None` = ninguno) y petición pendiente al terminar.
    inflight: Option<u64>,
    again: bool,
    /// Última señal del árbol que se vio.
    git_gen: u64,
    /// «Ver cambios» abierto (sustituye el cuerpo del archivo).
    pub pane: Option<DiffPane>,
}

/// Vista de solo lectura del diff unificado.
pub(super) struct DiffPane {
    rel: String,
    list: DiffList,
}

/// La separación en filas y la búsqueda de la más ancha se hacen en el hilo de fondo.
pub(crate) struct DiffRows {
    lines: Vec<(Row, String)>,
    widest: Option<usize>,
}

impl DiffRows {
    pub(crate) fn parse(text: &str) -> Self {
        // Git puede devolver varias secciones (índice y disco), cada una con su
        // propio par ---/+++. Dentro de un bloque esas mismas líneas son contenido.
        let mut in_hunk = false;
        let lines: Vec<_> = text
            .lines()
            .map(|line| {
                let kind = classify(in_hunk, line);
                in_hunk = kind == Row::Hunk || (in_hunk && line.starts_with([' ', '+', '-', '\\']));
                (kind, line.to_owned())
            })
            .collect();
        let widest = (0..lines.len()).max_by_key(|&i| edit::display_col(&lines[i].1, usize::MAX));
        Self { lines, widest }
    }
}

/// Lista virtualizada independiente del cursor, la selección y el desplazamiento del editor.
/// La comparten la vista de Git y el diálogo de comparación con el disco.
pub(crate) struct DiffList {
    rows: Arc<DiffRows>,
    scroll: UniformListScrollHandle,
}

impl DiffList {
    pub(crate) fn new(rows: DiffRows) -> Self {
        Self {
            rows: Arc::new(rows),
            scroll: UniformListScrollHandle::new(),
        }
    }

    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn counts(&self) -> (usize, usize, usize) {
        let (mut plus, mut minus) = (0, 0);
        for (kind, _) in &self.rows.lines {
            plus += usize::from(*kind == Row::Add);
            minus += usize::from(*kind == Row::Del);
        }
        (self.rows.lines.len(), plus, minus)
    }

    pub(crate) fn scroll_key(&self, key: &str) -> bool {
        let state = self.scroll.0.borrow();
        let handle = &state.base_handle;
        let mut offset = handle.offset();
        let max = handle.max_offset();
        let line = px(body_line());
        let step = px(col_w() * H_STEP_COLS as f32);
        let page = (handle.bounds().size.height - line).max(line);
        match key {
            "up" => offset.y += line,
            "down" => offset.y -= line,
            "pageup" => offset.y += page,
            "pagedown" => offset.y -= page,
            "home" => offset = Point::default(),
            "end" => offset.y = -max.y,
            "left" => offset.x += step,
            "right" => offset.x -= step,
            _ => return false,
        }
        offset.x = offset.x.clamp(-max.x, Pixels::ZERO);
        offset.y = offset.y.clamp(-max.y, Pixels::ZERO);
        handle.set_offset(offset);
        true
    }

    pub(crate) fn render(&self) -> UniformList {
        let rows = self.rows.clone();
        let line_h = body_line();
        uniform_list("diff-lineas", rows.lines.len(), move |range, _w, cx| {
            let t = cx.theme();
            let c = th::color;
            range
                .map(|i| {
                    let (kind, l) = &rows.lines[i];
                    let (fg, bg) = match kind {
                        Row::Add => (t.git.new, Some(t.status.ok.tint)),
                        Row::Del => (t.git.deleted, Some(t.status.error.tint)),
                        Row::Hunk => (t.accent.text, None),
                        Row::Head => (t.fg.secondary, None),
                        Row::Ctx => (t.fg.primary, None),
                    };
                    div()
                        .id(("d", i))
                        .h(px(line_h))
                        .flex()
                        .items_center()
                        .px(px(t.space.s3))
                        .whitespace_nowrap()
                        .text_color(c(fg))
                        .when_some(bg, |d, b| d.bg(c(b)))
                        .child(SharedString::from(l.clone()))
                })
                .collect()
        })
        .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
        .with_width_from_item(self.rows.widest)
        .track_scroll(&self.scroll)
        .font_family(crate::fonts::terminal_family())
        .text_size(px(body_size()))
        .flex_1()
        .min_w_0()
        .min_h_0()
    }
}

/// Glifo del margen (forma distinta por tipo: no depende solo del color).
pub(super) fn glyph(k: HunkKind) -> &'static str {
    match k {
        HunkKind::Added => "▎",
        HunkKind::Modified => "▌",
        HunkKind::Deleted => "▾",
    }
}

/// Color del glifo: tokens `git.*` del tema.
pub(super) fn color(t: &agm_theme::Theme, k: HunkKind) -> u32 {
    match k {
        HunkKind::Added => t.git.new,
        HunkKind::Modified => t.git.modified,
        HunkKind::Deleted => t.git.deleted,
    }
}

/// Clase de una línea del diff unificado para colorearla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Row {
    Head,
    Hunk,
    Add,
    Del,
    Ctx,
}

fn classify(in_hunk: bool, l: &str) -> Row {
    if !in_hunk && (l.starts_with("+++") || l.starts_with("---")) {
        Row::Head
    } else if l.starts_with("@@") {
        Row::Hunk
    } else if l.starts_with('+') {
        Row::Add
    } else if l.starts_with('-') {
        Row::Del
    } else {
        Row::Ctx
    }
}

/// Texto del documento tal como quedaría en disco para compararlo con `HEAD`: `Document::text` no lleva el salto final
/// (se guarda aparte en `final_newline`), y sin él toda última línea saldría como «modificada» frente a la base.
pub(super) fn diff_text(doc: &agm_core::editor::Document) -> String {
    let mut t = doc.text();
    if doc.final_newline && !t.is_empty() {
        t.push('\n');
    }
    t
}

impl CodeView {
    /// Señal del árbol (se llama al componer; solo actúa si cambió).
    pub fn set_git_gen(&mut self, g: u64, cx: &mut Context<Self>) {
        if self.diff.git_gen != g {
            self.diff.git_gen = g;
            self.diff_refresh(cx);
        }
    }

    /// Recalcula las marcas en el ejecutor de fondo. Una sola petición a la vez por ranura: las que lleguen mientras
    /// tanto se funden en una pendiente.
    pub(super) fn diff_refresh(&mut self, cx: &mut Context<Self>) {
        if self.static_title.is_some() || self.is_image() {
            return;
        }
        let Some(st) = self.edit.as_ref() else {
            return;
        };
        if self.diff.inflight == Some(self.epoch) {
            self.diff.again = true;
            return;
        }
        let home = self.home_root();
        if !same_fs(&self.root, &home) {
            return; // archivo de otra raíz (enlace): sin marcas
        }
        self.diff.gen += 1;
        self.diff.again = false;
        self.diff.inflight = Some(self.epoch);
        let (gen, ep) = (self.diff.gen, self.epoch);
        let (pool, path, text) = (self.pool.clone(), self.path.clone(), diff_text(&st.doc));
        cx.spawn(async move |this, cx| {
            let hunks = cx
                .background_executor()
                .spawn(async move {
                    agm_core::diag::catch_task(|| {
                        diffbase::head_base(&home, &pool, &path)
                            .and_then(|base| linediff::hunks(&base, &text))
                            .unwrap_or_default()
                    })
                    .unwrap_or_default()
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.epoch != ep {
                    return; // otra ranura: este resultado ya no es suyo
                }
                v.diff.inflight = None;
                if v.diff.gen == gen {
                    v.diff.hunks = Arc::new(hunks);
                    cx.notify();
                }
                if std::mem::take(&mut v.diff.again) {
                    v.diff_refresh(cx);
                }
            });
        })
        .detach();
    }

    /// Alt+F5 / Alt+Mayús+F5: lleva el cursor al siguiente / anterior cambio (con vuelta).
    pub fn diff_jump(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.show_code_for_action(cx);
        let Some(st) = self.edit.as_ref() else {
            return;
        };
        let (line, n) = (st.line_col(st.cursor).0, st.doc.len_lines());
        let h = &self.diff.hunks;
        let to = if forward {
            linediff::next_change(h, line, n)
        } else {
            linediff::prev_change(h, line, n)
        };
        match to {
            Some(l) => self.goto(l as u32 + 1, 1, cx),
            None => self.set_notice("Sin cambios respecto a HEAD".into(), false, cx),
        }
    }

    /// «Ver cambios»: diff unificado del archivo contra `HEAD` en una vista de solo lectura.
    pub fn view_changes(&mut self, cx: &mut Context<Self>) {
        self.show_code_for_action(cx);
        if self.static_title.is_some() || self.is_image() || self.binary {
            return;
        }
        let text = match (&self.edit, self.truncated) {
            (Some(st), _) => diff_text(&st.doc),
            (None, false) if matches!(self.status, Status::Ready) => {
                let mut s = self.lines.join("\n");
                s.push('\n');
                s
            }
            _ => return,
        };
        let home = self.home_root();
        let ci = matches!(home, Root::Local { .. });
        let Some(rel) = diffbase::rel_in_root(home.path(), &self.path, ci)
            .filter(|_| same_fs(&self.root, &home))
        else {
            return self.set_notice(
                "El archivo no está en el repositorio del proyecto".into(),
                false,
                cx,
            );
        };
        let (pool, path, ep, rel2) = (
            self.pool.clone(),
            self.path.clone(),
            self.epoch,
            rel.clone(),
        );
        cx.spawn(async move |this, cx| {
            let out = cx
                .background_executor()
                .spawn(async move {
                    agm_core::diag::catch_task(|| {
                        diffbase::head_base(&home, &pool, &path).map(|base| {
                            linediff::unified(&rel2, &base, &text).map(|u| DiffRows::parse(&u))
                        })
                    })
                    .ok()
                    .flatten()
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.epoch != ep || v.dialog.is_some() {
                    return;
                }
                match out {
                    None => v.set_notice(
                        "Sin base en HEAD: el archivo está fuera de un repositorio o no tiene seguimiento"
                            .into(),
                        false,
                        cx,
                    ),
                    Some(None) => {
                        v.set_notice("El cálculo del diff tardó demasiado".into(), false, cx)
                    }
                    Some(Some(rows)) if rows.lines.is_empty() => {
                        v.set_notice("Sin cambios respecto a HEAD".into(), false, cx)
                    }
                    Some(Some(rows)) => {
                        v.notice = None;
                        v.diff.pane = Some(DiffPane {
                            rel,
                            list: DiffList::new(rows),
                        });
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn close_diff_pane(&mut self, cx: &mut Context<Self>) {
        if self.diff.pane.take().is_some() {
            cx.notify();
        }
    }

    /// Con «Ver cambios» abierto: Esc vuelve; el resto de teclas no llegan al editor de debajo (los atajos de archivo,
    /// como Ctrl+W, ya los atendió `slot_key`).
    pub(super) fn diff_pane_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let Some(p) = &self.diff.pane else {
            return false;
        };
        if ev.keystroke.key == "escape" {
            self.close_diff_pane(cx);
        } else if p.list.scroll_key(&ev.keystroke.key) {
            cx.notify();
        }
        true
    }

    /// Cuerpo de «Ver cambios»: cabecera con el nombre y lista virtualizada del diff unificado.
    pub(super) fn render_diff_pane(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let c = th::color;
        let Some(p) = self.diff.pane.as_ref() else {
            return div().into_any_element();
        };
        let list = p.list.render();
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                th::text(div(), t.text.sm)
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px(px(t.space.s4))
                    .py(px(t.space.s1))
                    .bg(c(t.bg.surface))
                    .font_family(crate::fonts::ui_family())
                    .text_color(c(t.fg.secondary))
                    .child(format!(
                        "Cambios de {} respecto a HEAD · solo lectura · Esc vuelve",
                        p.rel
                    ))
                    .child(
                        th::control_button("cerrar-diff", t)
                            .whitespace_nowrap()
                            .px(px(t.space.s2))
                            .on_click(
                                cx.listener(|this, _e: &ClickEvent, _w, cx| {
                                    this.close_diff_pane(cx)
                                }),
                            )
                            .child("Volver"),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .pt(px(t.space.s2))
                    .child(list),
            )
            .into_any_element()
    }

    /// Glifo del margen de la línea `line` del documento (si tiene marca), ya colocado en el borde izquierdo de la fila.
    pub(super) fn margin_mark(
        hunks: &[Hunk],
        line: usize,
        nlines: usize,
        t: &agm_theme::Theme,
        line_h: f32,
    ) -> Option<Div> {
        let k = linediff::mark_at(hunks, line, nlines)?;
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .w(px(t.space.s3))
                .h(px(line_h))
                .flex()
                .items_center()
                .justify_center()
                .text_color(th::color(color(t, k)))
                .child(glyph(k)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{classify, color, diff_text, glyph, Row};
    use agm_core::editor::Document;
    use agm_core::linediff::{self, HunkKind};

    #[test]
    fn el_texto_del_diff_conserva_el_salto_final() {
        // QA 142: sin esto, un archivo sin cambios marcaba su última línea como modificada frente a HEAD
        for base in ["a\r\nb\r\n", "a\nb\n", "a\nb"] {
            let d = Document::from_bytes(base.as_bytes(), false, base.len() as u64);
            assert!(
                linediff::hunks(base, &diff_text(&d)).unwrap().is_empty(),
                "{base:?}"
            );
        }
        let d = Document::from_bytes(b"", false, 0);
        assert_eq!(diff_text(&d), "");
    }

    #[test]
    fn glifos_distintos_y_colores_de_tema() {
        let g = [HunkKind::Added, HunkKind::Modified, HunkKind::Deleted].map(glyph);
        assert!(g[0] != g[1] && g[1] != g[2] && g[0] != g[2]);
        let t = agm_theme::active();
        assert_eq!(color(t, HunkKind::Added), t.git.new);
        assert_eq!(color(t, HunkKind::Modified), t.git.modified);
        assert_eq!(color(t, HunkKind::Deleted), t.git.deleted);
    }

    #[test]
    fn clasifica_el_diff_unificado() {
        assert_eq!(classify(false, "--- a/x"), Row::Head);
        assert_eq!(classify(false, "+++ b/x"), Row::Head);
        assert_eq!(classify(false, "@@ -1,2 +1,2 @@"), Row::Hunk);
        assert_eq!(classify(true, "+nuevo"), Row::Add);
        assert_eq!(classify(true, "-viejo"), Row::Del);
        assert_eq!(classify(true, " igual"), Row::Ctx);
        assert_eq!(classify(false, ""), Row::Ctx);
        assert_eq!(classify(true, "+++n"), Row::Add);
        assert_eq!(classify(true, "---n"), Row::Del);
    }

    #[test]
    fn revision_git_excluye_ambas_cabeceras_pero_cuenta_el_contenido_que_se_les_parece() {
        let section =
            "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n--- anterior\n+++ nuevo\n";
        let list = super::DiffList::new(super::DiffRows::parse(&format!(
            "Preparados\n{section}\nSin preparar\n{section}"
        )));
        assert_eq!(list.counts(), (15, 2, 2));
    }

    #[test]
    fn comparacion_cuenta_solo_los_cambios_y_acepta_teclado_sin_tocar_el_editor() {
        let list = super::DiffList::new(super::DiffRows::parse(
            "--- Disco\n+++ Editor\n@@ -1 +1 @@\n-a\n+b\n igual\n+++c\n",
        ));
        assert_eq!(list.counts(), (7, 2, 1));
        for key in [
            "home", "end", "left", "right", "pageup", "pagedown", "up", "down",
        ] {
            assert!(list.scroll_key(key));
        }
        assert!(!list.scroll_key("escape"));
    }
}
