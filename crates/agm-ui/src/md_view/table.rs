//! Tablas de `md_view` (story 102): ancho de columna = el del contenido formado (texto medido, con tope por columna),
//! alineación de `Table.aligns`, cabecera diferenciada, filas con cebra tenue y desplazamiento horizontal propio.
use super::blocks::{align_cell, flatten_inlines, framed, measure_width, TextLook};
use super::layout;
use super::{MdView, Opts};
use crate::theme::{self as th};
use agm_md::{Align, Inline};
use agm_theme::Theme;
use gpui::*;
use std::ops::Range;
use std::rc::Rc;

/// Holgura (en px) que se suma al ancho medido de cada celda: el ajuste de línea de la maquetación puede necesitar un
/// pelo más que la medida suelta del texto y partiría la última letra.
fn slack(t: &Theme) -> f32 {
    t.space.s1
}

/// Filas de datos que se miden para fijar el ancho de las columnas (las siguientes se ajustan al ancho resultante).
pub const MEASURE_ROWS: usize = 300;

/// Ancho de cada columna a partir de los anchos medidos del texto de sus celdas: el máximo + `pad` a cada lado, entre `min`
/// y `cap`. Tolera filas con menos (o más) celdas que columnas.
pub fn col_widths(measured: &[Vec<f32>], ncols: usize, pad: f32, min: f32, cap: f32) -> Vec<f32> {
    (0..ncols.max(1))
        .map(|c| {
            let w = measured
                .iter()
                .filter_map(|r| r.get(c))
                .fold(f32::default(), |a, b| a.max(*b));
            (w + 2.0 * pad).clamp(min, cap.max(min))
        })
        .collect()
}

/// Ajusta los anchos naturales de columna al ancho disponible `avail`: si ya caben, quedan como están; si no, las columnas
/// MÁS anchas que `floor` ceden el exceso en proporción a lo que pasan de `floor` (las estrechas no se tocan, así los
/// números y las claves cortas no se parten). Si ni con todas en `floor` cabe, se quedan en `floor` y la tabla desborda
/// (desplazamiento horizontal propio).
pub fn fit_widths(natural: &[f32], avail: f32, floor: f32) -> Vec<f32> {
    let total: f32 = natural.iter().sum();
    if total <= avail {
        return natural.to_vec();
    }
    let slack: Vec<f32> = natural
        .iter()
        .map(|w| (w - floor).max(f32::default()))
        .collect();
    let slack_sum: f32 = slack.iter().sum();
    let excess = total - avail;
    if slack_sum <= excess {
        return natural.iter().zip(&slack).map(|(w, s)| w - s).collect();
    }
    natural
        .iter()
        .zip(&slack)
        .map(|(w, s)| w - excess * s / slack_sum)
        .collect()
}

impl MdView {
    fn table_widths(
        &mut self,
        key: usize,
        ncols: usize,
        head: &[Vec<Inline>],
        rows: &[Vec<Vec<Inline>>],
        window: &Window,
        t: &Theme,
    ) -> Rc<Vec<f32>> {
        let gen = agm_theme::generation();
        if let Some((g, w)) = self.cols.get(&key) {
            if *g == gen && w.len() == ncols.max(1) {
                return w.clone();
            }
        }
        let body = layout::body_text(t);
        let head_look = TextLook {
            fg: th::color(t.fg.primary),
            code_bg: th::color(t.bg.overlay),
            weight: layout::bold(t),
        };
        let row_look = TextLook {
            fg: th::color(t.fg.primary),
            code_bg: th::color(t.bg.raised),
            weight: body.weight,
        };
        let mut measured: Vec<Vec<f32>> = Vec::with_capacity(rows.len().min(MEASURE_ROWS) + 1);
        measured.push(
            head.iter()
                .map(|c| {
                    measure_width(window, &flatten_inlines(c, true), body, &head_look, t) + slack(t)
                })
                .collect(),
        );
        for r in rows.iter().take(MEASURE_ROWS) {
            measured.push(
                r.iter()
                    .map(|c| {
                        measure_width(window, &flatten_inlines(c, true), body, &row_look, t)
                            + slack(t)
                    })
                    .collect(),
            );
        }
        let w = Rc::new(col_widths(
            &measured,
            ncols,
            t.space.s3,
            t.widths.badge_min,
            t.widths.palette,
        ));
        self.cols.insert(key, (gen, w.clone()));
        w
    }

    /// Un trozo (`range` de filas de datos) de la tabla `key`; la cabecera solo va en el primer trozo.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_table(
        &mut self,
        key: usize,
        aligns: &[Align],
        head: &[Vec<Inline>],
        rows: &[Vec<Vec<Inline>>],
        range: Range<usize>,
        o: &Opts,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let zt = self.zt.get();
        let t = &*zt;
        let ncols = aligns.len().max(head.len()).max(1);
        let natural = self.table_widths(key, ncols, head, rows, window, t);
        let view_w = self.view_w;
        let avail = layout::content_width(view_w, t) - 2.0 * t.borders.hairline;
        let widths = fit_widths(&natural, avail, t.widths.badge_max);
        let total: f32 = widths.iter().sum();
        let first = range.start == 0;
        let last = range.end >= rows.len();
        let body = layout::body_text(t);
        let hair = th::px(t.borders.hairline);

        let cell = |inl: &[Inline], c: usize, look: &TextLook, this: &MdView| -> AnyElement {
            let a = aligns.get(c).copied().unwrap_or(Align::None);
            align_cell(
                div()
                    .w(th::px(widths[c.min(widths.len() - 1)]))
                    .flex_none()
                    .px(th::px(t.space.s3))
                    .py(th::px(t.space.s2)),
                a,
            )
            .child(this.inline_text(inl, body, look, o, t))
            .into_any_element()
        };

        let h = self.hscroll_for(key, cx);
        *self.cur_hs.borrow_mut() = Some(h.handle.clone());
        let mut table = div().flex().flex_col().flex_none().w(th::px(total));
        if first {
            let look = TextLook {
                fg: th::color(t.fg.primary),
                code_bg: th::color(t.bg.overlay),
                weight: layout::bold(t),
            };
            let mut row = div()
                .flex()
                .flex_row()
                .w(th::px(total))
                .bg(th::color(t.bg.raised))
                .border_b(hair)
                .border_color(th::color(t.border.default));
            for c in 0..ncols {
                let empty: Vec<Inline> = Vec::new();
                row = row.child(cell(head.get(c).unwrap_or(&empty), c, &look, self));
            }
            table = table.child(row);
        }
        let look = TextLook {
            fg: th::color(t.fg.primary),
            code_bg: th::color(t.bg.raised),
            weight: body.weight,
        };
        for ri in range.clone() {
            let Some(r) = rows.get(ri) else { break };
            let mut row = div().flex().flex_row().w(th::px(total));
            if ri % 2 == 1 {
                row = row.bg(th::color(t.bg.surface));
            }
            if !(last && ri + 1 == range.end) {
                row = row.border_b(hair).border_color(th::color(t.border.subtle));
            }
            for c in 0..ncols {
                let empty: Vec<Inline> = Vec::new();
                row = row.child(cell(r.get(c).unwrap_or(&empty), c, &look, self));
            }
            table = table.child(row);
        }

        *self.cur_hs.borrow_mut() = None;
        let scroller = div()
            .relative()
            .w_full()
            .child(
                div()
                    .id(ElementId::NamedInteger("md-table-x".into(), key as u64))
                    .w_full()
                    .flex()
                    .flex_row()
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .on_scroll(super::shift_wheel(&h))
                    .track_scroll(&h.handle)
                    .child(table),
            )
            .child(crate::scrollbar::scrollbar(
                &h.bar,
                h.handle.clone(),
                Axis::Horizontal,
            ));

        // Marco que se ajusta al contenido (sin pasar del ancho disponible).
        let frame = framed(
            div()
                .w(th::px(total + 2.0 * t.borders.hairline))
                .max_w_full()
                .bg(th::color(t.bg.base)),
            first,
            last,
            t,
        )
        .child(scroller);
        div()
            .w_full()
            .flex()
            .flex_row()
            .child(frame)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui::*` trae un atributo `test` propio que taparía al de la librería estándar.
    use std::prelude::v1::test;

    #[test]
    fn col_widths_toma_el_maximo_con_relleno_y_topes() {
        let m = vec![vec![40.0, 10.0, 900.0], vec![60.0, 12.0, 20.0]];
        let w = col_widths(&m, 3, 12.0, 48.0, 560.0);
        assert_eq!(w, [84.0, 48.0, 560.0]);
    }

    #[test]
    fn fit_widths_no_toca_lo_que_cabe_y_recorta_las_anchas() {
        // cabe: igual
        assert_eq!(fit_widths(&[100.0, 200.0], 400.0, 50.0), [100.0, 200.0]);
        // 120 + 170 + 330 + 560 = 1180 en 840: solo ceden las que pasan de 200 (330 y 560), en proporción a su holgura
        let w = fit_widths(&[120.0, 170.0, 330.0, 560.0], 840.0, 200.0);
        assert_eq!(w[0], 120.0);
        assert_eq!(w[1], 170.0);
        assert!((w.iter().sum::<f32>() - 840.0).abs() < 0.01, "{w:?}");
        assert!(
            w[2] < 330.0 && w[3] < 560.0 && w[2] >= 200.0 && w[3] >= 200.0,
            "{w:?}"
        );
        // ni con todo en el suelo cabe: suelo (desborda y se desplaza)
        let w = fit_widths(&[300.0, 300.0, 300.0], 100.0, 200.0);
        assert_eq!(w, [200.0, 200.0, 200.0]);
        // columnas estrechas jamás bajan de su natural aunque falte sitio
        let w = fit_widths(&[60.0, 60.0, 900.0], 500.0, 200.0);
        assert_eq!(&w[..2], [60.0, 60.0]);
        assert!((w[2] - 380.0).abs() < 0.01, "{w:?}");
        assert!(fit_widths(&[], 10.0, 5.0).is_empty());
    }

    #[test]
    fn col_widths_tolera_filas_irregulares_y_cero_columnas() {
        let m = vec![vec![100.0], vec![], vec![10.0, 30.0, 50.0]];
        let w = col_widths(&m, 4, 4.0, 20.0, 200.0);
        assert_eq!(w, [108.0, 38.0, 58.0, 20.0]);
        assert_eq!(col_widths(&[], 0, 4.0, 20.0, 200.0), [20.0]);
        // un tope menor que el mínimo no produce ancho menor que el mínimo
        assert_eq!(col_widths(&[vec![500.0]], 1, 0.0, 48.0, 10.0), [48.0]);
    }
}
