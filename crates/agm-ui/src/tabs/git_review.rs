//! Story 179. La tarjeta del Panel identifica la pestaña por sesión, aunque sea
//! distinta de la activa. La paleta usa la del proyecto visible. Ninguna vía abre
//! archivos en el editor o depende de que haya un agente o un árbol en ejecución.
use super::*;
use crate::code_view::{DiffList, DiffRows};
use agm_core::gitmarks::Mark;
use agm_core::gitreview::{self, Change, Changes};

pub(super) struct Review {
    session: String,
    from_panel: bool,
    /// Una identidad nueva por consulta de la lista, también al pulsar F5 o
    /// volver a abrir la misma carpeta. Un resultado anterior no se reutiliza.
    root: Arc<Root>,
    list: Option<Result<Changes, String>>,
    selected: usize,
    scroll: UniformListScrollHandle,
    diff: Option<Result<DiffList, String>>,
    reading: bool,
    _guard: ModalGuard,
}

impl Review {
    fn new(session: String, from_panel: bool, root: Root, gate: &InputGate) -> Self {
        Self {
            session,
            from_panel,
            root: Arc::new(root),
            list: None,
            selected: 0,
            scroll: UniformListScrollHandle::new(),
            diff: None,
            reading: false,
            _guard: gate.block(),
        }
    }

    fn files(&self) -> &[Change] {
        match &self.list {
            Some(Ok(changes)) => &changes.files,
            _ => &[],
        }
    }

    fn adjacent(&self, back: bool) -> Option<usize> {
        let n = self.files().len();
        (n > 1).then(|| (self.selected + if back { n - 1 } else { 1 }) % n)
    }

    fn restore_file(&mut self, previous: &Change) {
        // Al retirar del índice un archivo que permanece en disco, Git puede
        // listar tanto la baja preparada como la copia sin seguimiento.
        let files = self.files();
        if let Some(i) = files
            .iter()
            .position(|f| f == previous)
            .or_else(|| files.iter().position(|f| f.path == previous.path))
        {
            self.select(i);
        }
    }

    fn select(&mut self, index: usize) -> bool {
        if index >= self.files().len() || index == self.selected {
            return false;
        }
        self.selected = index;
        self.diff = None;
        self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        true
    }
}

impl WorkspaceView {
    pub(crate) fn open_git_review(&mut self, project: Option<&str>, cx: &mut Context<Self>) {
        if self.gate.blocked() {
            return;
        }
        let tab = match project {
            Some(id) if self.panel_active && !self.overlay_view() => {
                self.ws.tabs.iter().find(|t| t.session == id)
            }
            None if !self.special() => self.ws.tabs.get(self.ws.active),
            _ => None,
        };
        let Some(tab) = tab else { return };
        let Some(root) = self.cfg.tree.as_ref().and_then(|tc| (tc.root_for)(tab)) else {
            self.notice = Some("Abre una carpeta para revisar sus cambios Git.".into());
            cx.notify();
            return;
        };
        self.git_review = Some(Review::new(
            tab.session.clone(),
            project.is_some(),
            root,
            &self.gate,
        ));
        self.read_git_list(None, cx);
    }

    fn git_tab(&self, review: &Review) -> Option<usize> {
        let i = if review.from_panel && self.panel_active && !self.overlay_view() {
            self.ws
                .tabs
                .iter()
                .position(|t| t.session == review.session)?
        } else if !review.from_panel && !self.special() {
            self.ws.active
        } else {
            return None;
        };
        let tab = self.ws.tabs.get(i)?;
        let root = (self.cfg.tree.as_ref()?.root_for)(tab)?;
        (tab.session == review.session && root == *review.root).then_some(i)
    }

    pub(super) fn check_git_project(&mut self) {
        // Un cambio externo de pestaña o una confirmación de cierre no deben
        // dejar un modal oculto reteniendo la entrada de la ventana.
        if self
            .git_review
            .as_ref()
            .is_some_and(|r| self.gate.holders() != 1 || self.git_tab(r).is_none())
        {
            self.git_review = None;
        }
    }

    fn git_request(&mut self, root: &Arc<Root>) -> Option<&mut Review> {
        self.check_git_project();
        self.git_review
            .as_mut()
            .filter(|r| Arc::ptr_eq(&r.root, root))
    }

    fn read_git_list(&mut self, keep: Option<Change>, cx: &mut Context<Self>) {
        let Some(r) = &self.git_review else { return };
        let root = r.root.clone();
        let source = root.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let list = cx
                .background_executor()
                .spawn(async move {
                    agm_core::diag::catch_task(|| gitreview::changes(&source)).and_then(|r| r)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(r) = this.git_request(&root) else {
                    return;
                };
                r.list = Some(list);
                if let Some(previous) = &keep {
                    r.restore_file(previous);
                }
                this.read_git_diff(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Solo una lectura de diff en vuelo por lista. Al mantener Tab pulsado se
    /// omiten los archivos intermedios y se pide el último al terminar la lectura.
    fn read_git_diff(&mut self, cx: &mut Context<Self>) {
        let Some(r) = &mut self.git_review else {
            return;
        };
        if r.reading {
            return;
        }
        let index = r.selected;
        let Some(change) = r.files().get(index).cloned() else {
            return;
        };
        let root = r.root.clone();
        let source = root.clone();
        r.reading = true;
        cx.spawn(async move |this, cx| {
            let diff = cx
                .background_executor()
                .spawn(async move {
                    agm_core::diag::catch_task(|| {
                        gitreview::diff(&source, &change).map(|text| DiffRows::parse(&text))
                    })
                    .and_then(|r| r)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(r) = this.git_request(&root) else {
                    return;
                };
                r.reading = false;
                if index == r.selected {
                    r.diff = Some(diff.map(DiffList::new));
                    cx.notify();
                } else {
                    this.read_git_diff(cx);
                }
            });
        })
        .detach();
    }

    fn select_git_file(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.git_review.as_mut().is_some_and(|r| r.select(index)) {
            self.read_git_diff(cx);
            cx.notify();
        }
    }

    pub(super) fn git_key(&mut self, key: &str, back: bool, cx: &mut Context<Self>) {
        let Some(r) = &mut self.git_review else {
            return;
        };
        match key {
            "escape" => self.git_review = None,
            "f5" if r.list.is_some() => {
                let keep = r.files().get(r.selected).cloned();
                *r = Review::new(
                    r.session.clone(),
                    r.from_panel,
                    (*r.root).clone(),
                    &self.gate,
                );
                return self.read_git_list(keep, cx);
            }
            "tab" => {
                if let Some(i) = r.adjacent(back) {
                    self.select_git_file(i, cx);
                }
                return;
            }
            _ => {
                if !matches!(&r.diff, Some(Ok(list)) if list.scroll_key(key)) {
                    return;
                }
            }
        }
        cx.notify();
    }

    #[cfg(feature = "test-hooks")]
    pub(super) fn git_state(&self) -> String {
        let Some((r, project)) = self
            .git_review
            .as_ref()
            .and_then(|r| self.git_tab(r).map(|i| (r, i)))
        else {
            return "cerrado".into();
        };
        let mut state = format!("proyecto={project}");
        let changes = match &r.list {
            None => return format!("{state} lista=cargando"),
            Some(Err(_)) => return format!("{state} lista=error"),
            Some(Ok(list)) => list,
        };
        state.push_str(&format!(
            " archivos={} parcial={}",
            changes.files.len(),
            changes.partial
        ));
        let Some(f) = r.files().get(r.selected) else {
            return state;
        };
        let diff = match &r.diff {
            None => "cargando".into(),
            Some(Err(_)) => "error".into(),
            Some(Ok(list)) => {
                let (lines, plus, minus) = list.counts();
                format!("listo líneas={lines} añadidas={plus} retiradas={minus}")
            }
        };
        format!(
            "{state} seleccionado={} preparado={} sin_preparar={} nuevo={} diff={diff}",
            r.selected,
            f.staged,
            f.unstaged,
            f.mark == Mark::Untracked
        )
    }
}

fn status(f: &Change) -> &'static str {
    match (f.mark, f.staged, f.unstaged) {
        (Mark::Conflict, _, _) => "Conflicto",
        (Mark::Untracked, _, _) => "Sin seguimiento",
        (_, true, true) => "Preparado y sin preparar",
        (_, true, false) => "Preparado",
        _ => "Sin preparar",
    }
}

impl WorkspaceView {
    fn git_rows(&self, range: std::ops::Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(r) = &self.git_review else {
            return vec![];
        };
        let t = cx.theme();
        let c = th::color;
        range
            .filter_map(|i| {
                let f = r.files().get(i)?;
                let tip = f.path.clone();
                let on = i == r.selected;
                let hover = c(t.bg.raised);
                let glyph = f.mark.glyph().unwrap_or(' ');
                Some(
                    th::text(div(), t.text.sm)
                        .id(("git-archivo", i))
                        .w_full()
                        .h(px(t.heights.tree_row * 2.))
                        .px(px(t.space.s3))
                        .flex()
                        .flex_col()
                        .justify_center()
                        .cursor_pointer()
                        .when(on, |d| d.bg(c(t.selection)))
                        .when(!on, |d| d.hover(move |s| s.bg(hover)))
                        .child(
                            div()
                                .truncate()
                                .text_color(c(t.fg.primary))
                                .child(f.path.clone()),
                        )
                        .child(
                            th::text(div(), t.text.xs)
                                .truncate()
                                .text_color(c(crate::git_deco::color(t, f.mark)))
                                .child(format!("{glyph} · {}", status(f))),
                        )
                        .tooltip(move |_, cx| cx.new(|_| DragGhost(tip.clone())).into())
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.select_git_file(i, cx)
                        }))
                        .into_any_element(),
                )
            })
            .collect()
    }

    fn git_body(&self, r: &Review, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.theme();
        let c = th::color;
        let message = |text: &str| {
            th::text(div(), t.text.base)
                .p(px(t.space.s4))
                .text_color(c(t.fg.secondary))
                .child(text.to_owned())
                .into_any_element()
        };
        let list = match &r.list {
            None => return message("Consultando Git…"),
            Some(Err(e)) => return message(e),
            Some(Ok(list)) if list.files.is_empty() => {
                return message(if list.partial {
                    "La lista está incompleta y no hay archivos que se puedan mostrar."
                } else {
                    "No hay cambios en este proyecto."
                })
            }
            Some(Ok(list)) => list,
        };
        let n = list.files.len();
        let files = uniform_list(
            "git-archivos",
            n,
            cx.processor(
                |this: &mut Self, range: std::ops::Range<usize>, _, cx: &mut Context<Self>| {
                    this.git_rows(range, cx)
                },
            ),
        )
        .track_scroll(&r.scroll)
        .size_full();
        let diff = match &r.diff {
            None => message("Leyendo diferencias…"),
            Some(Err(e)) => message(e),
            Some(Ok(diff)) => diff.render().into_any_element(),
        };
        let heading = |text: String| {
            th::text(div(), t.text.sm)
                .flex_none()
                .truncate()
                .px(px(t.space.s3))
                .py(px(t.space.s2))
                .bg(c(t.bg.raised))
                .text_color(c(t.fg.primary))
                .child(text)
        };
        div()
            .size_full()
            .flex()
            .flex_row()
            .gap(px(t.space.s2))
            .child(
                div()
                    .w_1_3()
                    .max_w(px(t.widths.card_max))
                    .flex_none()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .bg(c(t.bg.surface))
                    .child(heading(format!("Archivo {} de {n}", r.selected + 1)))
                    .when(list.partial, |d| {
                        d.child(
                            th::text(div(), t.text.sm)
                                .px(px(t.space.s3))
                                .text_color(c(t.status.warn.fg))
                                .child("Lista parcial"),
                        )
                    })
                    .child(div().min_h_0().flex_1().child(files)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .bg(c(t.bg.base))
                    .child(heading(list.files[r.selected].path.clone()))
                    .child(diff),
            )
            .into_any_element()
    }

    pub(super) fn render_git_review(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let r = self.git_review.as_ref()?;
        let tab = self.ws.tabs.get(self.git_tab(r)?)?;
        let t = cx.theme();
        let c = th::color;
        let nav = r.files().len() > 1;
        let button =
            |id: &'static str, label: &'static str, key: &'static str, back: bool, enabled| {
                th::text(th::control_button_if(id, t, enabled), t.text.sm)
                    .px(px(t.space.s3))
                    .child(label)
                    .when(enabled, |b| {
                        b.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.git_key(key, back, cx);
                        }))
                    })
            };
        let actions = div()
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap(px(t.space.s2))
            .child(button("git-prev", "Anterior · Mayús+Tab", "tab", true, nav))
            .child(button("git-next", "Siguiente · Tab", "tab", false, nav))
            .child(button(
                "git-refresh",
                "Actualizar · F5",
                "f5",
                false,
                r.list.is_some(),
            ))
            .child(button("git-close", "Cerrar · Esc", "escape", false, true));
        let card = div()
            .id("revision-git")
            .size_full()
            .flex()
            .flex_col()
            .gap(px(t.space.s3))
            .p(px(t.space.s4))
            .rounded(px(t.radii.lg))
            .bg(c(t.bg.overlay))
            .border(px(t.borders.hairline))
            .border_color(c(t.border.default))
            .shadow(vec![th::shadow(t.elevation.level2)])
            .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
            .child(
                th::text(div(), t.text.lg)
                    .flex_none()
                    .truncate()
                    .child(format!("Cambios Git · {} · {}", title(tab), r.root.path())),
            )
            .child(
                th::text(div(), t.text.sm)
                    .flex_none()
                    .text_color(c(t.fg.secondary))
                    .child(
                        "Solo lectura · Usa las flechas o la rueda para recorrer las diferencias.",
                    ),
            )
            .child(div().flex_1().min_h_0().child(self.git_body(r, cx)))
            .child(actions);
        Some(
            div()
                .id("git-velo")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .p(px(t.space.s5))
                .bg(th::alpha(t.scrim))
                .on_any_mouse_down(cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    this.git_key("escape", false, cx);
                    cx.stop_propagation();
                }))
                .child(card)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{status, Arc, Change, Changes, DiffList, DiffRows, InputGate, Mark, Review, Root};

    fn file(path: &str, mark: Mark, staged: bool, unstaged: bool) -> Change {
        Change {
            path: path.into(),
            mark,
            staged,
            unstaged,
        }
    }

    #[test]
    fn recorre_ambos_sentidos_y_no_muestra_el_diff_del_archivo_anterior() {
        let gate = InputGate::new();
        let root = Root::Local { path: "/a".into() };
        let mut r = Review::new("a".into(), false, root.clone(), &gate);
        let request = r.root.clone();
        assert!(gate.blocked());
        assert_eq!(r.adjacent(false), None);
        r.list = Some(Ok(Changes {
            files: vec![
                file("a", Mark::Added, true, false),
                file("b", Mark::Modified, false, true),
                file("c", Mark::Untracked, false, false),
            ],
            partial: false,
        }));
        r.diff = Some(Ok(DiffList::new(DiffRows::parse("+a"))));
        assert!(!r.select(3));
        assert!(!r.select(0));
        assert!(r.diff.is_some());
        assert_eq!(r.adjacent(false), Some(1));
        assert_eq!(r.adjacent(true), Some(2));
        assert!(r.select(2));
        assert!(r.diff.is_none());
        assert_eq!(r.adjacent(false), Some(0));
        assert_eq!(r.adjacent(true), Some(1));
        drop(r);
        assert!(!gate.blocked());
        let mut reopened = Review::new("a".into(), true, root, &gate);
        assert!(!Arc::ptr_eq(&request, &reopened.root));
        reopened.list = Some(Ok(Changes {
            files: vec![file("a", Mark::Added, true, false)],
            partial: false,
        }));
        assert_eq!(reopened.adjacent(false), None);
    }

    #[test]
    fn actualizar_distingue_una_baja_preparada_y_la_copia_sin_seguimiento() {
        let gate = InputGate::new();
        let mut r = Review::new("a".into(), false, Root::Local { path: "/a".into() }, &gate);
        let previous = file("x", Mark::Untracked, false, false);
        r.list = Some(Ok(Changes {
            files: vec![file("x", Mark::Deleted, true, false), previous.clone()],
            partial: false,
        }));
        r.restore_file(&previous);
        assert_eq!(r.selected, 1);
    }

    #[test]
    fn distingue_las_dos_versiones_del_archivo_y_los_estados_sin_indice() {
        assert_eq!(status(&file("a", Mark::Added, true, false)), "Preparado");
        assert_eq!(
            status(&file("b", Mark::Deleted, false, true)),
            "Sin preparar"
        );
        assert_eq!(
            status(&file("c", Mark::Modified, true, true)),
            "Preparado y sin preparar"
        );
        assert_eq!(
            status(&file("d", Mark::Untracked, false, false)),
            "Sin seguimiento"
        );
        assert_eq!(
            status(&file("e", Mark::Conflict, false, false)),
            "Conflicto"
        );
    }
}
