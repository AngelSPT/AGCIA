//! Menú contextual del árbol (story 47, FR-35): clic derecho sobre una fila o sobre el vacío. Overlay propio (mismo patrón
//! que el desplegable «Archivo»): se pinta en `deferred` + `anchored` sobre todo lo demás, cierra el `InputGate` mientras
//! existe (`ModalGuard`), se maneja con el teclado (↑/↓, Enter, Esc) y se cierra con un clic fuera.
use super::TreeView;
use crate::input_gate::ModalGuard;
use crate::theme::{self as th, ActiveTheme};
use agm_core::openwith::{self, Choose, Handler, OpenTarget};
use agm_core::treeops::{self, ClipItem, Op};
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::borrow::Cow;

/// Una entrada del menú: acción, etiqueta, atajo y si está disponible.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Item {
    pub op: Op,
    pub label: Cow<'static, str>,
    pub hint: &'static str,
    pub enabled: bool,
    /// Línea separadora antes de la entrada.
    pub sep: bool,
    /// Story 98: la entrada despliega un submenú («Abrir con ▸»).
    pub sub: bool,
}

/// Estado de la enumeración del submenú «Abrir con» (story 98, S262).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum SubState {
    Loading,
    Ready(Vec<Handler>),
}

/// Submenú «Abrir con»: `gen` identifica la enumeración en vuelo (un resultado con otra `gen` se descarta, AC9).
pub(super) struct Sub {
    pub gen: u64,
    pub target: OpenTarget,
    pub state: SubState,
    /// Entrada resaltada de [`sub_items`].
    pub sel: usize,
    /// Fila del menú principal que lo despliega (alinea el submenú con ella).
    pub row: usize,
    /// El teclado actúa sobre el submenú (→ entra, ← sale).
    pub focus: bool,
}

/// Entrada del submenú.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SubItem {
    /// `None` = «Elegir otra aplicación…».
    pub id: Option<String>,
    pub label: String,
    pub hint: &'static str,
    pub enabled: bool,
    pub sep: bool,
}

/// Entradas del submenú según el estado: «Cargando…» deshabilitada; con la enumeración lista, predeterminada +
/// recomendadas y siempre «Elegir otra aplicación…» al final (sin asociación, S265, es la única).
pub(super) fn sub_items(state: &SubState) -> Vec<SubItem> {
    match state {
        SubState::Loading => vec![SubItem {
            id: None,
            label: "Cargando…".into(),
            hint: "",
            enabled: false,
            sep: false,
        }],
        SubState::Ready(hs) => {
            let mut v: Vec<SubItem> = hs
                .iter()
                .map(|h| SubItem {
                    id: Some(h.id.clone()),
                    label: h.name.clone(),
                    hint: if h.is_default { "Predeterminada" } else { "" },
                    enabled: true,
                    sep: false,
                })
                .collect();
            v.push(SubItem {
                id: None,
                label: "Elegir otra aplicación…".into(),
                hint: "",
                enabled: true,
                sep: !hs.is_empty(),
            });
            v
        }
    }
}

fn first_enabled(v: &[SubItem]) -> usize {
    v.iter().position(|i| i.enabled).unwrap_or(0)
}

/// Siguiente entrada habilitada del submenú (sin dar la vuelta).
fn sub_step(v: &[SubItem], from: usize, dir: isize) -> usize {
    let mut i = from as isize + dir;
    while i >= 0 && (i as usize) < v.len() {
        if v[i as usize].enabled {
            return i as usize;
        }
        i += dir;
    }
    from
}

/// Resultado de aplicar una enumeración terminada al menú.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Applied {
    /// El menú se cerró o cambió de archivo: sin efecto (AC9).
    Discarded,
    Ready,
    Failed(String),
}

/// Aplica el resultado de la enumeración `gen` al menú, si sigue vigente.
pub(super) fn apply_handlers(
    menu: &mut Option<CtxMenu>,
    gen: u64,
    r: Result<Vec<Handler>, openwith::OpenWithError>,
) -> Applied {
    let Some(m) = menu.as_mut() else {
        return Applied::Discarded;
    };
    let Some(sub) = m.sub.as_mut().filter(|s| s.gen == gen) else {
        return Applied::Discarded;
    };
    match r {
        Ok(hs) => {
            sub.state = SubState::Ready(hs);
            sub.sel = first_enabled(&sub_items(&sub.state));
            Applied::Ready
        }
        Err(e) => {
            m.sub = None;
            Applied::Failed(e.to_string())
        }
    }
}

pub(super) struct CtxMenu {
    pub pos: Point<Pixels>,
    /// Fila sobre la que se abrió (`None` = el vacío: acciones sobre la raíz).
    pub target: Option<String>,
    pub items: Vec<Item>,
    pub sel: usize,
    /// Story 98: submenú «Abrir con» desplegado.
    pub sub: Option<Sub>,
    _guard: Option<ModalGuard>,
}

/// Contexto del menú (story 78, FR-61): dónde se abrió y sobre cuántos elementos actúa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MenuCtx {
    pub on_row: bool,
    /// Elementos seleccionados (1 si no hay selección múltiple); con ≥ 2 Renombrar y Nuevo se deshabilitan.
    pub n: usize,
    /// Elementos que procesa el lote (raíces mínimas): el número de «Eliminar N elementos».
    pub roots: usize,
    pub can_paste: bool,
    /// Story 98: la fila es un archivo (no carpeta); solo ellos ofrecen «Abrir con».
    pub is_file: bool,
}

/// Entradas del menú. Sobre una fila: Copiar, Cortar, Pegar, Renombrar, Eliminar, Nuevo archivo, Nueva carpeta; sobre el
/// vacío solo lo que actúa sobre la raíz (Pegar, Nuevo archivo, Nueva carpeta). Pegar se desactiva sin nada copiado.
pub(super) fn items(ctx: MenuCtx) -> Vec<Item> {
    let MenuCtx {
        on_row,
        n,
        roots,
        can_paste,
        is_file,
    } = ctx;
    let multi = on_row && n >= 2;
    let it = |op, label: &'static str, hint, enabled, sep| Item {
        op,
        label: Cow::Borrowed(label),
        hint,
        enabled,
        sep,
        sub: false,
    };
    let mut v = Vec::new();
    if on_row {
        v.push(it(Op::Copy, "Copiar", "Ctrl+C", true, false));
        v.push(it(Op::Cut, "Cortar", "Ctrl+X", true, false));
    }
    v.push(it(Op::Paste, "Pegar", "Ctrl+V", can_paste, false));
    if on_row {
        v.push(it(Op::Rename, "Renombrar", "F2", !multi, true));
        let mut del = it(Op::Delete, "Eliminar", "Supr", true, false);
        if roots >= 2 {
            del.label = Cow::Owned(format!("Eliminar {roots} elementos"));
        }
        v.push(del);
    }
    v.push(it(Op::NewFile, "Nuevo archivo", "Ctrl+N", !multi, on_row));
    v.push(it(Op::NewDir, "Nueva carpeta", "", !multi, false));
    if !on_row {
        v.push(it(Op::Reload, "Recargar", "F5", true, true));
        v.push(it(
            Op::ProjectPatterns,
            "Patrones ocultos de este proyecto…",
            "",
            true,
            false,
        ));
    }
    if on_row && is_file {
        let mut ow = it(Op::OpenWith, "Abrir con", "›", !multi, true);
        ow.sub = true;
        v.push(ow);
    }
    v
}

/// Siguiente entrada habilitada desde `from` en la dirección `dir` (sin dar la vuelta).
pub(super) fn step(items: &[Item], from: usize, dir: isize) -> usize {
    let mut i = from as isize + dir;
    while i >= 0 && (i as usize) < items.len() {
        if items[i as usize].enabled {
            return i as usize;
        }
        i += dir;
    }
    from
}

impl TreeView {
    pub(super) fn open_menu(
        &mut self,
        target: Option<String>,
        pos: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editing.is_some() || self.dialog.is_some() {
            return;
        }
        self.focus.focus(w, cx);
        if let Some(rel) = &target {
            // Clic derecho sobre una fila ya seleccionada conserva la selección (solo mueve el foco); sobre otra la reemplaza.
            if self.sel.contains(rel) {
                self.sel.focus = Some(rel.clone());
            } else {
                self.sel.select_only(rel);
            }
        }
        let can_paste = treeops::clipboard().has_items() || treeops::clipboard().has_image();
        let roots = self.sel.minimal_roots(self.model.rows()).len();
        let is_file = target.as_ref().is_some_and(|rel| {
            self.model
                .rows()
                .iter()
                .any(|r| &*r.path == rel.as_str() && !r.is_dir)
        });
        let items = items(MenuCtx {
            on_row: target.is_some(),
            n: self.sel.len().max(1),
            roots: roots.max(1),
            can_paste,
            is_file,
        });
        let sel = items.iter().position(|i| i.enabled).unwrap_or(0);
        (self.log)(format!("arbol-ops: menu abierto sobre {:?}", target));
        self.menu = Some(CtxMenu {
            pos,
            target,
            items,
            sel,
            sub: None,
            _guard: self.gate.as_ref().map(|g| g.block()),
        });
        self.notice = None;
        cx.notify();
    }

    pub(super) fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            (self.log)("arbol-ops: menu cerrado".into());
            cx.notify();
        }
    }

    /// Story 98: despliega «Abrir con ▸» sobre la fila `row` del menú y lanza la enumeración en un hilo de fondo
    /// (el submenú sale al instante con «Cargando…», S262). Hasta aquí no se ha enumerado nada (S266).
    fn open_sub(&mut self, row: usize, focus: bool, cx: &mut Context<Self>) {
        let Some(m) = &mut self.menu else { return };
        let Some(rel) = m.target.clone() else { return };
        if m.sub.as_ref().is_some_and(|s| s.row == row) {
            if let Some(s) = &mut m.sub {
                s.focus = focus || s.focus;
            }
            cx.notify();
            return;
        }
        let item = ClipItem {
            root: self.root.clone(),
            full: self.root.join(&rel),
        };
        let target = match OpenTarget::from_item(&item) {
            Ok(t) => t,
            Err(e) => {
                self.close_menu(cx);
                return self.notice(e.to_string(), true, cx);
            }
        };
        self.ow_gen += 1;
        let gen = self.ow_gen;
        (self.log)(format!("abrir-con: enumerar {} (gen {gen})", target.path));
        let t2 = target.clone();
        let m = self.menu.as_mut().expect("menu");
        m.sub = Some(Sub {
            gen,
            target,
            state: SubState::Loading,
            sel: 0,
            row,
            focus,
        });
        let task = cx
            .background_executor()
            .spawn(async move { openwith::list_handlers(&t2) });
        cx.spawn(async move |this, cx| {
            let r = task.await;
            let _ = this.update(cx, |v, cx| {
                let res = apply_handlers(&mut v.menu, gen, r);
                match res {
                    Applied::Discarded => {
                        (v.log)(format!("abrir-con: resultado descartado (gen {gen})"))
                    }
                    Applied::Ready => {
                        if let Some(Sub {
                            state: SubState::Ready(hs),
                            ..
                        }) = v.menu.as_ref().and_then(|m| m.sub.as_ref())
                        {
                            let l: Vec<String> = hs.iter().map(|h| h.name.clone()).collect();
                            (v.log)(format!("abrir-con: lista = {l:?}"));
                        }
                    }
                    Applied::Failed(m) => {
                        v.close_menu(cx);
                        v.notice(m, true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Story 98 (solo `test-hooks`, `AGM_TEST_SCRIPT`): `owmenu:<rel>` abre el menú sobre una fila, `owsub` despliega «Abrir con»,
    /// `owkey:<tecla>` envía una tecla al menú, `owpick:<n>` ejecuta la entrada n del submenú, `owstate` anota el estado.
    #[cfg(feature = "test-hooks")]
    pub fn script_ow(&mut self, op: &str, arg: &str, w: &mut Window, cx: &mut Context<Self>) {
        match op {
            "owmenu" => {
                let s = cx.theme().space.s3;
                let p = point(px(s * 20.), px(s * 40.));
                self.open_menu(Some(arg.to_string()), p, w, cx)
            }
            "owsub" => {
                let i = self
                    .menu
                    .as_ref()
                    .and_then(|m| m.items.iter().position(|i| i.op == Op::OpenWith));
                if let Some(i) = i {
                    self.open_sub(i, true, cx);
                } else {
                    (self.log)("abrir-con: sin entrada «Abrir con»".into());
                }
            }
            "owkey" => self.menu_key(arg, w, cx),
            "owpick" => self.run_sub(arg.parse().unwrap_or(usize::MAX), cx),
            "owclose" => self.close_menu(cx),
            "owstate" => {
                let s = match &self.menu {
                    None => "menu cerrado".to_string(),
                    Some(m) => format!(
                        "items={:?} sub={:?}",
                        m.items
                            .iter()
                            .map(|i| (&*i.label, i.enabled))
                            .collect::<Vec<_>>(),
                        m.sub.as_ref().map(|s| sub_items(&s.state)
                            .iter()
                            .map(|i| i.label.clone())
                            .collect::<Vec<_>>())
                    ),
                };
                (self.log)(format!("abrir-con: estado {s}"));
            }
            _ => {}
        }
    }

    /// Cierra solo el submenú (← / Esc dentro de él).
    fn close_sub(&mut self, cx: &mut Context<Self>) {
        if let Some(m) = &mut self.menu {
            m.sub = None;
        }
        cx.notify();
    }

    /// Ejecuta la entrada `i` del submenú: lanza con la aplicación elegida o abre el diálogo nativo. Ambas cosas en un hilo
    /// de fondo; el menú se cierra antes (suelta el `ModalGuard`).
    fn run_sub(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(m) = &self.menu else { return };
        let Some(sub) = &m.sub else { return };
        let Some(it) = sub_items(&sub.state)
            .into_iter()
            .nth(i)
            .filter(|it| it.enabled)
        else {
            return;
        };
        let target = sub.target.clone();
        self.close_menu(cx);
        (self.log)(format!("abrir-con: {} -> {}", target.path, it.label));
        let task = match it.id {
            Some(id) => cx
                .background_executor()
                .spawn(async move { openwith::invoke(&target, &id).map(|()| Choose::Launched) }),
            None => {
                let hwnd = crate::window_frame::main_hwnd_raw();
                cx.background_executor()
                    .spawn(async move { openwith::choose_other(&target, hwnd) })
            }
        };
        cx.spawn(async move |this, cx| {
            let r = task.await;
            let _ = this.update(cx, |v, cx| match r {
                Ok(Choose::Cancelled) => (v.log)("abrir-con: diálogo cancelado".into()),
                Ok(Choose::Launched) => (v.log)("abrir-con: lanzado".into()),
                Err(e) => v.notice(e.to_string(), true, cx),
            });
        })
        .detach();
    }

    fn run_menu(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        if self
            .menu
            .as_ref()
            .and_then(|m| m.items.get(i))
            .is_some_and(|it| it.sub && it.enabled)
        {
            return self.open_sub(i, true, cx);
        }
        let Some(m) = self.menu.take() else { return };
        let Some(it) = m.items.get(i).filter(|it| it.enabled).cloned() else {
            self.menu = Some(m);
            return;
        };
        let target = m.target.clone();
        (self.log)(format!("arbol-ops: menu: {}", it.label));
        drop(m); // suelta el `ModalGuard` antes de actuar
        self.do_op(it.op, target, w, cx);
        cx.notify();
    }

    pub(super) fn menu_key(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = &mut self.menu else { return };
        // Story 98: con el foco en el submenú, las teclas lo manejan a él.
        if let Some(sub) = m.sub.as_mut().filter(|s| s.focus) {
            let its = sub_items(&sub.state);
            match key {
                "escape" | "left" => {
                    sub.focus = false;
                    return self.close_sub(cx);
                }
                "down" => sub.sel = sub_step(&its, sub.sel, 1),
                "up" => sub.sel = sub_step(&its, sub.sel, -1),
                "home" => sub.sel = first_enabled(&its),
                "enter" | "space" => {
                    let i = sub.sel;
                    return self.run_sub(i, cx);
                }
                _ => {}
            }
            return cx.notify();
        }
        match key {
            "escape" => self.close_menu(cx),
            "down" => m.sel = step(&m.items, m.sel, 1),
            "up" => m.sel = step(&m.items, m.sel, -1),
            "home" => m.sel = m.items.iter().position(|i| i.enabled).unwrap_or(0),
            "right" => {
                let i = m.sel;
                if m.items.get(i).is_some_and(|it| it.sub && it.enabled) {
                    return self.open_sub(i, true, cx);
                }
            }
            "enter" | "space" => {
                let i = m.sel;
                self.run_menu(i, w, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn render_menu(&self, cx: &mut Context<TreeView>) -> Option<AnyElement> {
        let m = self.menu.as_ref()?;
        let t = cx.theme();
        let c = th::color;
        let rows: Vec<AnyElement> = m
            .items
            .iter()
            .enumerate()
            .map(|(i, it)| {
                let on = i == m.sel && it.enabled && !m.sub.as_ref().is_some_and(|s| s.focus);
                row_base(t, ("ctx-fila", i), on, it.enabled, it.sep)
                    .on_hover(cx.listener(move |this, h: &bool, _w, cx| {
                        if *h {
                            if let Some(m) = &mut this.menu {
                                if m.items.get(i).is_some_and(|x| x.enabled) {
                                    m.sel = i;
                                    // Pasar a otra fila cierra el submenú (S262: se descarta su resultado).
                                    if m.sub.as_ref().is_some_and(|s| s.row != i) {
                                        m.sub = None;
                                    }
                                    cx.notify();
                                }
                            }
                        }
                    }))
                    .on_click(
                        cx.listener(move |this, _e: &ClickEvent, w, cx| this.run_menu(i, w, cx)),
                    )
                    .child(div().flex_1().child(it.label.clone()))
                    .when(!it.hint.is_empty(), |d| {
                        d.child(
                            th::text(div(), t.text.xs)
                                .flex_none()
                                .text_color(c(t.fg.muted))
                                .child(it.hint),
                        )
                    })
                    .into_any_element()
            })
            .collect();
        let card = div()
            .id("ctx-menu")
            .w(px(t.widths.ctx_menu))
            .occlude()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(c(t.bg.overlay))
            .border(px(t.borders.hairline))
            .border_color(c(t.border.default))
            .rounded(px(t.radii.lg))
            .flex_none()
            .shadow(vec![th::shadow(t.elevation.level2)])
            .on_any_mouse_down(|_e, _w, cx| cx.stop_propagation())
            .children(rows);
        let sub = self.render_sub(m, cx);
        // Clic fuera de AMBAS tarjetas (principal y submenú): cierra (el clic sigue a lo que haya debajo).
        let wrap = div()
            .id("ctx-wrap")
            .flex()
            .flex_row()
            .items_start()
            .on_mouse_down_out(cx.listener(|this, _e: &MouseDownEvent, _w, cx| this.close_menu(cx)))
            .child(card)
            .children(sub);
        Some(
            deferred(anchored().position(m.pos).snap_to_window().child(wrap))
                .with_priority(3)
                .into_any_element(),
        )
    }

    /// Story 98: tarjeta del submenú «Abrir con», alineada con su fila (margen superior = filas previas).
    fn render_sub(&self, m: &CtxMenu, cx: &mut Context<TreeView>) -> Option<AnyElement> {
        let sub = m.sub.as_ref()?;
        let t = cx.theme();
        let c = th::color;
        let rows: Vec<AnyElement> = sub_items(&sub.state)
            .into_iter()
            .enumerate()
            .map(|(i, it)| {
                let on = i == sub.sel && it.enabled;
                row_base(t, ("ctx-sub", i), on, it.enabled, it.sep)
                    .on_hover(cx.listener(move |this, h: &bool, _w, cx| {
                        if let Some(s) = this.menu.as_mut().and_then(|m| m.sub.as_mut()) {
                            if *h && sub_items(&s.state).get(i).is_some_and(|x| x.enabled) {
                                s.sel = i;
                                s.focus = true;
                                cx.notify();
                            }
                        }
                    }))
                    .on_click(cx.listener(move |this, _e: &ClickEvent, _w, cx| this.run_sub(i, cx)))
                    .child(div().flex_1().min_w_0().truncate().child(it.label))
                    .when(!it.hint.is_empty(), |d| {
                        d.child(
                            th::text(div(), t.text.xs)
                                .flex_none()
                                .text_color(c(t.fg.muted))
                                .child(it.hint),
                        )
                    })
                    .into_any_element()
            })
            .collect();
        // Alto de las filas del principal que preceden a la desplegadora (cada una `palette_row`, borde incluido).
        let above = sub.row as f32 * t.heights.palette_row;
        Some(
            div()
                .id("ctx-submenu")
                .mt(px(above))
                .w(px(t.widths.ctx_menu))
                .flex_none()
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
                .children(rows)
                .into_any_element(),
        )
    }
}

/// Fila de menú con el estilo común (principal y submenú): alto, marcador de selección y colores por estado.
fn row_base(
    t: &'static agm_theme::Theme,
    id: (&'static str, usize),
    on: bool,
    enabled: bool,
    sep: bool,
) -> Stateful<Div> {
    let c = th::color;
    th::text(div().id(id), t.text.base)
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
        .when(sep, |d| {
            d.border_t(px(t.borders.hairline))
                .border_color(c(t.border.subtle))
        })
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
}

#[cfg(test)]
mod tests {
    use super::{
        apply_handlers, first_enabled, items, step, sub_items, sub_step, Applied, CtxMenu, MenuCtx,
        Sub, SubState,
    };
    use agm_core::openwith::{self, Handler, OpenTarget};
    use agm_core::treeops::Op;
    use gpui::Point;

    #[test]
    fn el_menu_de_fila_tiene_todas_las_acciones_y_el_del_vacio_solo_las_de_la_raiz() {
        let fila: Vec<Op> = items(MenuCtx {
            on_row: true,
            n: 1,
            roots: 1,
            can_paste: true,
            is_file: false,
        })
        .iter()
        .map(|i| i.op)
        .collect();
        assert_eq!(
            fila,
            vec![
                Op::Copy,
                Op::Cut,
                Op::Paste,
                Op::Rename,
                Op::Delete,
                Op::NewFile,
                Op::NewDir
            ]
        );
        let vacio: Vec<Op> = items(MenuCtx {
            on_row: false,
            n: 1,
            roots: 1,
            can_paste: true,
            is_file: false,
        })
        .iter()
        .map(|i| i.op)
        .collect();
        assert_eq!(
            vacio,
            vec![
                Op::Paste,
                Op::NewFile,
                Op::NewDir,
                Op::Reload,
                Op::ProjectPatterns
            ]
        );
    }

    #[test]
    fn pegar_se_desactiva_sin_portapapeles_y_el_teclado_lo_salta() {
        let v = items(MenuCtx {
            on_row: true,
            n: 1,
            roots: 1,
            can_paste: false,
            is_file: false,
        });
        assert!(!v.iter().find(|i| i.op == Op::Paste).unwrap().enabled);
        let paste = v.iter().position(|i| i.op == Op::Paste).unwrap();
        assert_eq!(
            step(&v, paste - 1, 1),
            paste + 1,
            "↓ salta la entrada desactivada"
        );
        assert_eq!(step(&v, paste + 1, -1), paste - 1, "↑ también");
        assert_eq!(step(&v, 0, -1), 0, "no da la vuelta");
        assert_eq!(step(&v, v.len() - 1, 1), v.len() - 1);
    }

    #[test]
    fn con_varios_se_deshabilitan_renombrar_y_nuevo_y_eliminar_cuenta_los_elementos() {
        let v = items(MenuCtx {
            on_row: true,
            n: 3,
            roots: 3,
            can_paste: true,
            is_file: false,
        });
        let en = |op| v.iter().find(|i| i.op == op).unwrap().enabled;
        assert!(en(Op::Copy) && en(Op::Cut) && en(Op::Paste) && en(Op::Delete));
        assert!(!en(Op::Rename) && !en(Op::NewFile) && !en(Op::NewDir));
        assert_eq!(
            v.iter().find(|i| i.op == Op::Delete).unwrap().label,
            "Eliminar 3 elementos"
        );
        // No hay «Abrir» ni «Abrir Claude aquí» (fuera de alcance).
        assert!(v.iter().all(|i| !i.label.starts_with("Abrir")));
        // Carpeta + 2 hijos = 1 raíz: la etiqueta no cambia, pero Renombrar sigue inerte (hay 3 seleccionados).
        let v = items(MenuCtx {
            on_row: true,
            n: 3,
            roots: 1,
            can_paste: true,
            is_file: false,
        });
        assert_eq!(
            v.iter().find(|i| i.op == Op::Delete).unwrap().label,
            "Eliminar"
        );
        assert!(!v.iter().find(|i| i.op == Op::Rename).unwrap().enabled);
        // El menú del vacío no depende de la selección.
        let v = items(MenuCtx {
            on_row: false,
            n: 5,
            roots: 5,
            can_paste: true,
            is_file: false,
        });
        assert!(v.iter().all(|i| i.enabled));
    }

    fn ctx(on_row: bool, n: usize, is_file: bool) -> MenuCtx {
        MenuCtx {
            on_row,
            n,
            roots: n,
            can_paste: true,
            is_file,
        }
    }

    #[test]
    fn abrir_con_solo_sobre_archivos_deshabilitada_con_varios_ac1_ac4() {
        let ow = |v: &[super::Item]| v.iter().find(|i| i.op == Op::OpenWith).cloned();
        let f = items(ctx(true, 1, true));
        let e = ow(&f).expect("archivo");
        assert!(e.enabled && e.sub && e.sep && e.label == "Abrir con");
        assert!(ow(&items(ctx(true, 1, false))).is_none(), "carpeta");
        assert!(ow(&items(ctx(false, 1, false))).is_none(), "vacío");
        assert!(
            ow(&items(ctx(false, 1, true))).is_none(),
            "vacío aunque is_file"
        );
        let m = ow(&items(ctx(true, 3, true))).expect("multi");
        assert!(!m.enabled, "AC4");
        assert_eq!(
            items(ctx(true, 1, true)).iter().filter(|i| i.sub).count(),
            1
        );
    }

    fn h(id: &str, name: &str, d: bool) -> Handler {
        Handler {
            id: id.into(),
            name: name.into(),
            is_default: d,
        }
    }

    #[test]
    fn submenu_lista_predeterminada_recomendadas_y_elegir_otra_ac2_ac5() {
        let l = sub_items(&SubState::Loading);
        assert_eq!(l.len(), 1);
        assert!(!l[0].enabled && l[0].label == "Cargando…");
        let v = sub_items(&SubState::Ready(vec![
            h(openwith::DEFAULT_ID, "Bloc de notas", true),
            h("code.exe", "Code", false),
        ]));
        assert_eq!(
            v.iter().map(|i| i.label.as_str()).collect::<Vec<_>>(),
            ["Bloc de notas", "Code", "Elegir otra aplicación…"]
        );
        assert_eq!(v[0].hint, "Predeterminada");
        assert_eq!(v[0].id.as_deref(), Some(openwith::DEFAULT_ID));
        assert!(v[2].id.is_none() && v[2].sep);
        // Sin asociación (S265): solo «Elegir otra aplicación…», sin separador huérfano.
        let v = sub_items(&SubState::Ready(vec![]));
        assert_eq!(v.len(), 1);
        assert!(v[0].id.is_none() && !v[0].sep && v[0].enabled);
        assert_eq!(first_enabled(&v), 0);
        assert_eq!(first_enabled(&sub_items(&SubState::Loading)), 0);
    }

    fn menu_con_sub(gen: u64) -> Option<CtxMenu> {
        Some(CtxMenu {
            pos: Point::default(),
            target: Some("a.txt".into()),
            items: items(ctx(true, 1, true)),
            sel: 0,
            sub: Some(Sub {
                gen,
                target: OpenTarget {
                    path: r"C:\p\a.txt".into(),
                    ext: ".txt".into(),
                },
                state: SubState::Loading,
                sel: 0,
                row: 7,
                focus: true,
            }),
            _guard: None,
        })
    }

    #[test]
    fn resultado_obsoleto_o_con_menu_cerrado_se_descarta_ac9() {
        let ok = || Ok(vec![h("a", "A", false)]);
        let mut cerrado: Option<CtxMenu> = None;
        assert_eq!(apply_handlers(&mut cerrado, 1, ok()), Applied::Discarded);
        let mut m = menu_con_sub(2);
        assert_eq!(
            apply_handlers(&mut m, 1, ok()),
            Applied::Discarded,
            "otra generación"
        );
        assert_eq!(
            m.as_ref().unwrap().sub.as_ref().unwrap().state,
            SubState::Loading
        );
        let mut sin_sub = menu_con_sub(2);
        sin_sub.as_mut().unwrap().sub = None;
        assert_eq!(apply_handlers(&mut sin_sub, 2, ok()), Applied::Discarded);
        assert_eq!(apply_handlers(&mut m, 2, ok()), Applied::Ready);
        let s = m.as_ref().unwrap().sub.as_ref().unwrap();
        assert!(matches!(&s.state, SubState::Ready(v) if v.len() == 1));
        assert_eq!(s.sel, 0);
    }

    #[test]
    fn error_de_enumeracion_cierra_el_submenu_y_da_el_motivo_ac8() {
        let mut m = menu_con_sub(5);
        let r = apply_handlers(&mut m, 5, Err(openwith::OpenWithError::Os("boom".into())));
        assert_eq!(r, Applied::Failed("boom".into()));
        assert!(m.as_ref().unwrap().sub.is_none());
    }

    #[test]
    fn teclado_del_submenu_salta_deshabilitadas_ac12() {
        let v = sub_items(&SubState::Ready(vec![
            h("a", "A", false),
            h("b", "B", false),
        ]));
        assert_eq!(sub_step(&v, 0, 1), 1);
        assert_eq!(sub_step(&v, 1, 1), 2);
        assert_eq!(sub_step(&v, 2, 1), 2, "no da la vuelta");
        assert_eq!(sub_step(&v, 0, -1), 0);
        let l = sub_items(&SubState::Loading);
        assert_eq!(sub_step(&l, 0, 1), 0, "Cargando… no es seleccionable");
    }
}
