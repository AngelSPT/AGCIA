//! Menú contextual del árbol (story 47, FR-35): clic derecho sobre una fila o sobre el vacío. Overlay propio (mismo patrón
//! que el desplegable «Archivo»): se pinta en `deferred` + `anchored` sobre todo lo demás, cierra el `InputGate` mientras
//! existe (`ModalGuard`), se maneja con el teclado (↑/↓, Enter, Esc) y se cierra con un clic fuera.
use super::TreeView;
use crate::input_gate::ModalGuard;
use crate::theme::{self as th, ActiveTheme};
use agm_core::treeops::{self, Op};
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
}

pub(super) struct CtxMenu {
    pub pos: Point<Pixels>,
    /// Fila sobre la que se abrió (`None` = el vacío: acciones sobre la raíz).
    pub target: Option<String>,
    pub items: Vec<Item>,
    pub sel: usize,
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
}

/// Entradas del menú. Sobre una fila: Copiar, Cortar, Pegar, Renombrar, Eliminar, Nuevo archivo, Nueva carpeta; sobre el
/// vacío solo lo que actúa sobre la raíz (Pegar, Nuevo archivo, Nueva carpeta). Pegar se desactiva sin nada copiado.
pub(super) fn items(ctx: MenuCtx) -> Vec<Item> {
    let MenuCtx {
        on_row,
        n,
        roots,
        can_paste,
    } = ctx;
    let multi = on_row && n >= 2;
    let it = |op, label: &'static str, hint, enabled, sep| Item {
        op,
        label: Cow::Borrowed(label),
        hint,
        enabled,
        sep,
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
        let items = items(MenuCtx {
            on_row: target.is_some(),
            n: self.sel.len().max(1),
            roots: roots.max(1),
            can_paste,
        });
        let sel = items.iter().position(|i| i.enabled).unwrap_or(0);
        (self.log)(format!("arbol-ops: menu abierto sobre {:?}", target));
        self.menu = Some(CtxMenu {
            pos,
            target,
            items,
            sel,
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

    fn run_menu(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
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
        match key {
            "escape" => self.close_menu(cx),
            "down" => m.sel = step(&m.items, m.sel, 1),
            "up" => m.sel = step(&m.items, m.sel, -1),
            "home" => m.sel = m.items.iter().position(|i| i.enabled).unwrap_or(0),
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
                let on = i == m.sel && it.enabled;
                th::text(div().id(("ctx-fila", i)), t.text.base)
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
                    .when(it.sep, |d| {
                        d.border_t(px(t.borders.hairline))
                            .border_color(c(t.border.subtle))
                    })
                    .when(it.enabled, |d| d.cursor_pointer())
                    .when(on, |d| {
                        d.bg(c(t.selection))
                            .border_l(px(t.borders.marker))
                            .border_color(c(t.accent.base))
                    })
                    .text_color(c(if !it.enabled {
                        t.fg.muted
                    } else if on {
                        t.fg.primary
                    } else {
                        t.fg.secondary
                    }))
                    .on_hover(cx.listener(move |this, h: &bool, _w, cx| {
                        if *h {
                            if let Some(m) = &mut this.menu {
                                if m.items.get(i).is_some_and(|x| x.enabled) {
                                    m.sel = i;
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
}

#[cfg(test)]
mod tests {
    use super::{items, step, MenuCtx};
    use agm_core::treeops::Op;

    #[test]
    fn el_menu_de_fila_tiene_todas_las_acciones_y_el_del_vacio_solo_las_de_la_raiz() {
        let fila: Vec<Op> = items(MenuCtx {
            on_row: true,
            n: 1,
            roots: 1,
            can_paste: true,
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
        })
        .iter()
        .map(|i| i.op)
        .collect();
        assert_eq!(vacio, vec![Op::Paste, Op::NewFile, Op::NewDir]);
    }

    #[test]
    fn pegar_se_desactiva_sin_portapapeles_y_el_teclado_lo_salta() {
        let v = items(MenuCtx {
            on_row: true,
            n: 1,
            roots: 1,
            can_paste: false,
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
        });
        assert!(v.iter().all(|i| i.enabled));
    }
}
