//! Pintado de bloques e inlines de `md_view` (story 102). Todo color y medida sale del tema escalado por el zoom: jerarquía por la escala
//! tipográfica del tema, espaciado por `space.*`, superficies por `bg.*`/`border.*`, énfasis por `accent.*`.
//!
//! La parte pura (aplanar inlines a texto + tramos de estilo + rangos de enlace) está arriba y se prueba sin gpui.
use super::layout::{self, Item};
use super::{MdView, Opts};
use crate::theme::{self as th};
use agm_md::{Align, Block, Inline, ListItem};
use agm_theme::{TextStyle, Theme};
use gpui::*;
use std::ops::Range;

// ---------------------------------------------------------------------------------------------
// Inlines: parte pura
// ---------------------------------------------------------------------------------------------

/// Estilo acumulado de un tramo de texto.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Sty {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: bool,
    /// Texto alternativo de una imagen en línea.
    pub image: bool,
}

/// Inlines aplanados: texto, tramos `(bytes, estilo)` que lo cubren por completo y rangos de enlace.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Flat {
    pub text: String,
    pub runs: Vec<(usize, Sty)>,
    pub links: Vec<(Range<usize>, String)>,
}

/// Profundidad máxima que se recorre (agm-md ya limita el anidado; esto es un cinturón extra).
const MAX_INLINE_DEPTH: usize = 64;

impl Flat {
    fn push(&mut self, s: &str, sty: Sty) {
        if s.is_empty() {
            return;
        }
        self.text.push_str(s);
        match self.runs.last_mut() {
            Some((n, last)) if *last == sty => *n += s.len(),
            _ => self.runs.push((s.len(), sty)),
        }
    }
}

fn walk(inl: &[Inline], sty: Sty, one_line: bool, depth: usize, out: &mut Flat) {
    if depth > MAX_INLINE_DEPTH {
        return;
    }
    for i in inl {
        match i {
            Inline::Text(t) => out.push(t, sty),
            Inline::Code(t) => out.push(t, Sty { code: true, ..sty }),
            Inline::Emph(c) => walk(
                c,
                Sty {
                    italic: true,
                    ..sty
                },
                one_line,
                depth + 1,
                out,
            ),
            Inline::Strong(c) => walk(c, Sty { bold: true, ..sty }, one_line, depth + 1, out),
            Inline::Strike(c) => walk(
                c,
                Sty {
                    strike: true,
                    ..sty
                },
                one_line,
                depth + 1,
                out,
            ),
            Inline::Link { url, children, .. } => {
                let start = out.text.len();
                walk(
                    children,
                    Sty { link: true, ..sty },
                    one_line,
                    depth + 1,
                    out,
                );
                let end = out.text.len();
                if end > start {
                    out.links.push((start..end, url.clone()));
                }
            }
            Inline::Image { alt, .. } => {
                let alt = if alt.is_empty() { "imagen" } else { alt };
                out.push(
                    alt,
                    Sty {
                        image: true,
                        italic: true,
                        ..sty
                    },
                );
            }
            Inline::Break => out.push(if one_line { " " } else { "\n" }, sty),
        }
    }
}

/// Aplana inlines. `one_line` convierte los saltos duros en espacio (celdas de tabla y medidas de ancho).
pub fn flatten_inlines(inl: &[Inline], one_line: bool) -> Flat {
    let mut out = Flat::default();
    walk(inl, Sty::default(), one_line, 0, &mut out);
    out
}

// ---------------------------------------------------------------------------------------------
// Texto con estilo (gpui)
// ---------------------------------------------------------------------------------------------

/// Cómo pintar el texto de un bloque: color base y fondo del código en línea.
#[derive(Clone, Copy)]
pub(super) struct TextLook {
    pub fg: Hsla,
    pub code_bg: Hsla,
    pub weight: u16,
}

/// Tramos de texto de gpui para `flat`.
pub(super) fn text_runs(flat: &Flat, look: &TextLook, t: &Theme) -> Vec<TextRun> {
    let ui = crate::fonts::ui_family();
    let mono = crate::fonts::terminal_family();
    flat.runs
        .iter()
        .map(|(len, s)| {
            let mut f = font(if s.code { mono } else { ui });
            f.weight = th::weight(if s.bold { layout::bold(t) } else { look.weight });
            if s.italic {
                f.style = FontStyle::Italic;
            }
            let color = if s.link {
                th::color(t.accent.text)
            } else if s.image {
                th::color(t.fg.muted)
            } else {
                look.fg
            };
            TextRun {
                len: *len,
                font: f,
                color,
                background_color: s.code.then_some(look.code_bg),
                underline: s.link.then(|| UnderlineStyle {
                    thickness: th::px(t.borders.hairline),
                    color: Some(th::color(t.accent.text)),
                    wavy: false,
                }),
                strikethrough: s.strike.then(|| StrikethroughStyle {
                    thickness: th::px(t.borders.hairline),
                    color: None,
                }),
            }
        })
        .collect()
}

/// Parte los tramos de `runs` en los límites de las marcas de búsqueda y les pone el color de coincidencia (la actual con
/// el acento; las demás con el aviso). Son pares de colores del tema con contraste validado.
pub(super) fn apply_marks(
    runs: Vec<TextRun>,
    marks: &[(Range<usize>, bool)],
    t: &Theme,
) -> Vec<TextRun> {
    if marks.is_empty() {
        return runs;
    }
    let mut out = Vec::with_capacity(runs.len() + marks.len() * 2);
    let mut pos = 0usize;
    for run in runs {
        let end = pos + run.len;
        let mut at = pos;
        for (r, cur) in marks {
            let (a, b) = (r.start.max(at), r.end.min(end));
            if a >= b {
                continue;
            }
            if a > at {
                out.push(TextRun {
                    len: a - at,
                    ..run.clone()
                });
            }
            let (bg, fg) = if *cur {
                (t.accent.base, t.accent.on_accent)
            } else {
                (t.status.warn.tint, t.status.warn.fg)
            };
            out.push(TextRun {
                len: b - a,
                color: th::color(fg),
                background_color: Some(th::color(bg)),
                ..run.clone()
            });
            at = b;
        }
        if at < end {
            out.push(TextRun {
                len: end - at,
                ..run.clone()
            });
        }
        pos = end;
    }
    out
}

/// Ancho en px del texto en una sola línea (medida de columnas de tabla).
pub(super) fn measure_width(
    window: &Window,
    flat: &Flat,
    style: TextStyle,
    look: &TextLook,
    t: &Theme,
) -> f32 {
    if flat.text.is_empty() {
        return f32::default();
    }
    let text: String = flat.text.replace('\n', " ");
    let runs = text_runs(flat, look, t);
    let line = window
        .text_system()
        .shape_line(text.into(), th::px(style.size), &runs, None);
    f32::from(line.width)
}

impl MdView {
    /// Elemento de texto de un bloque de inlines (con enlaces clicables si los hay). `style` fija tamaño e interlínea.
    pub(super) fn inline_text(
        &self,
        inl: &[Inline],
        style: TextStyle,
        look: &TextLook,
        o: &Opts,
        t: &Theme,
    ) -> AnyElement {
        let flat = flatten_inlines(inl, false);
        let mut runs = text_runs(&flat, look, t);
        let mut cur_start = None;
        if self.searching() {
            let marks = self.marks(&flat.text, o);
            cur_start = marks.iter().find(|m| m.1).map(|m| m.0.start);
            runs = apply_marks(runs, &marks, t);
        }
        let ranges: Vec<Range<usize>> = flat.links.iter().map(|l| l.0.clone()).collect();
        let urls: Vec<String> = flat.links.iter().map(|l| l.1.clone()).collect();
        let styled = StyledText::new(SharedString::from(flat.text)).with_runs(runs);
        let probe = cur_start.map(|st| self.hit_probe(styled.layout().clone(), st));
        let inner: AnyElement = if ranges.is_empty() {
            styled.into_any_element()
        } else {
            let lc = self.links.clone();
            InteractiveText::new(o.next_id("md-text"), styled)
                .on_click(ranges, move |i, _w, cx| {
                    if let Some(u) = urls.get(i) {
                        lc.activate(u, cx);
                    }
                })
                .into_any_element()
        };
        th::text(div(), style)
            .w_full()
            .font_family(crate::fonts::ui_family())
            .text_color(look.fg)
            .child(inner)
            .children(probe)
            .into_any_element()
    }

    /// Estilo de texto de cuerpo según dónde está (citas más suaves, celdas de cabecera con su fondo).
    pub(super) fn look(&self, t: &Theme, o: &Opts) -> TextLook {
        TextLook {
            fg: o.fg,
            code_bg: o.code_bg,
            weight: layout::body_text(t).weight,
        }
    }

    /// Pinta un elemento de la lista virtualizada completo (con sus espacios arriba y abajo y la columna de lectura).
    pub(super) fn render_item(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let zt = self.zt.get();
        let t = &*zt;
        let Some(&it) = self.items.get(ix) else {
            return div().into_any_element();
        };
        let doc = self.doc.clone();
        let before = layout::space_before(&doc, &it, ix, t);
        let after = layout::space_after(&doc, &it, t);
        let mut o = Opts::root(ix, t);
        o.cur_hit = self
            .search
            .as_ref()
            .and_then(|s| s.locate(s.cur))
            .filter(|(i, _)| *i == ix)
            .map(|(_, occ)| occ);
        let body = match it {
            Item::Block(b) => self.render_block(&doc.blocks[b], &o, window, cx),
            Item::Entry { block, item, .. } => {
                if let Block::List {
                    ordered,
                    start,
                    items,
                } = &doc.blocks[block]
                {
                    let n = *start + item as u64;
                    self.render_list_item(&items[item], *ordered, n, &o, window, cx)
                } else {
                    div().into_any_element()
                }
            }
            Item::Code { block, from, to } => match &doc.blocks[block] {
                Block::Code { lang, text } => {
                    self.render_code(block, lang.as_deref(), text, from..to, &o, window, cx)
                }
                _ => div().into_any_element(),
            },
            Item::Table { block, from, to } => match &doc.blocks[block] {
                Block::Table { aligns, head, rows } => {
                    self.render_table(block, aligns, head, rows, from..to, &o, window, cx)
                }
                _ => div().into_any_element(),
            },
        };
        let gutter = layout::gutter(t);
        div()
            .w_full()
            .flex()
            .justify_center()
            .px(th::px(gutter))
            .child(
                div()
                    .w_full()
                    .max_w(th::px(layout::reading_width(t)))
                    .pt(th::px(before))
                    .pb(th::px(after))
                    .child(body),
            )
            .into_any_element()
    }

    /// Pinta un bloque (también los anidados en citas y elementos de lista).
    pub(super) fn render_block(
        &mut self,
        b: &Block,
        o: &Opts,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let zt = self.zt.get();
        let t = &*zt;
        let look = self.look(t, o);
        match b {
            Block::Heading { level, inlines, .. } => self.render_heading(*level, inlines, o, t),
            Block::Paragraph(inl) => self.inline_text(inl, layout::body_text(t), &look, o, t),
            Block::List {
                ordered,
                start,
                items,
            } => {
                let mut col = div().w_full().flex().flex_col().gap(th::px(t.space.s1));
                for (i, it) in items.iter().enumerate() {
                    col = col.child(self.render_list_item(
                        it,
                        *ordered,
                        *start + i as u64,
                        o,
                        window,
                        cx,
                    ));
                }
                col.into_any_element()
            }
            Block::Quote(bs) => {
                let inner = Opts {
                    fg: th::color(t.fg.secondary),
                    code_bg: th::color(t.bg.overlay),
                    ..o.child()
                };
                let mut col = div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(th::px(t.space.s3))
                    .pl(th::px(t.space.s4))
                    .pr(th::px(t.space.s4))
                    .py(th::px(t.space.s3))
                    .bg(th::color(t.bg.surface))
                    .border_l(th::px(t.borders.marker))
                    .border_color(th::color(t.accent.base))
                    .rounded_r(th::px(t.radii.md));
                for c in bs {
                    col = col.child(self.render_block(c, &inner, window, cx));
                }
                col.into_any_element()
            }
            Block::Rule => div()
                .w_full()
                .h(th::px(t.borders.hairline))
                .bg(th::color(t.border.default))
                .into_any_element(),
            Block::Code { lang, text } => {
                let n = layout::code_lines(text).len();
                let key = o.next_key();
                self.render_code(key, lang.as_deref(), text, 0..n, o, window, cx)
            }
            Block::Table { aligns, head, rows } => {
                let key = o.next_key();
                self.render_table(key, aligns, head, rows, 0..rows.len(), o, window, cx)
            }
            Block::Image { url, title, alt } => self.render_image(url, title, alt, o, t),
            Block::Truncated => {
                div()
                    .px(th::px(t.space.s3))
                    .py(th::px(t.space.s1))
                    .rounded(th::px(t.radii.sm))
                    .bg(th::color(t.bg.raised))
                    .text_color(th::color(t.fg.muted))
                    .font_family(crate::fonts::ui_family())
                    .child(th::text(div(), t.text.sm).child(
                        "Contenido recortado: el documento supera el tamaño que se muestra.",
                    ))
                    .into_any_element()
            }
        }
    }

    fn render_heading(&self, level: u8, inl: &[Inline], o: &Opts, t: &Theme) -> AnyElement {
        let st = layout::heading_text(t, level);
        let fg = match level {
            0..=3 => th::color(t.fg.primary),
            4 => th::color(t.accent.text),
            5 => th::color(t.fg.secondary),
            _ => th::color(t.fg.muted),
        };
        let look = TextLook {
            fg,
            code_bg: o.code_bg,
            weight: st.weight,
        };
        let text = self.inline_text(inl, st, &look, o, t);
        let mut col = div().w_full().flex().flex_col().child(text);
        match level {
            0..=1 => {
                // Marca de título: barra corta de acento bajo el h1.
                col = col.child(
                    div()
                        .mt(th::px(t.space.s2))
                        .w(th::px(t.space.s6))
                        .h(th::px(t.borders.marker))
                        .rounded(th::px(t.radii.thumb))
                        .bg(th::color(t.accent.base)),
                );
            }
            2 => {
                col = col
                    .pb(th::px(t.space.s2))
                    .border_b(th::px(t.borders.hairline))
                    .border_color(th::color(t.border.default));
            }
            _ => {}
        }
        col.into_any_element()
    }

    fn render_list_item(
        &mut self,
        it: &ListItem,
        ordered: bool,
        number: u64,
        o: &Opts,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let zt = self.zt.get();
        let t = &*zt;
        let body = layout::body_text(t);
        let inner = o.child();
        let marker_w = if ordered && it.task.is_none() {
            th::px(
                t.space
                    .s5
                    .max(body.size * (number.max(1).ilog10() + 2) as f32 + t.space.s1),
            )
        } else {
            th::px(t.space.s5)
        };
        let marker: AnyElement = if let Some(done) = it.task {
            let mut bx = div()
                .size(th::px(t.heights.checkbox))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(th::px(t.radii.sm))
                .border(th::px(t.borders.hairline))
                .border_color(th::color(t.border.strong));
            if done {
                bx = bx
                    .bg(th::color(t.accent.base))
                    .border_color(th::color(t.accent.base))
                    .text_color(th::color(t.accent.on_accent))
                    .child(
                        crate::action_icon::glyph(crate::action_icon::Icon::Check)
                            .size(th::px(t.space.s3)),
                    );
            }
            bx.into_any_element()
        } else if ordered {
            th::text(div(), body)
                .w_full()
                .whitespace_nowrap()
                .pr(th::px(t.space.s2))
                .text_right()
                .text_color(th::color(t.fg.muted))
                .child(format!("{number}."))
                .into_any_element()
        } else {
            let d = th::px(t.space.s1 + t.borders.hairline);
            let dot = div().size(d).flex_none();
            let dot = match o.depth % 3 {
                0 => dot.rounded_full().bg(th::color(t.fg.muted)),
                1 => dot
                    .rounded_full()
                    .border(th::px(t.borders.hairline))
                    .border_color(th::color(t.fg.muted)),
                _ => dot.bg(th::color(t.fg.muted)),
            };
            dot.into_any_element()
        };
        let mut content = div()
            .flex_1()
            .min_w(Pixels::ZERO)
            .flex()
            .flex_col()
            .gap(th::px(t.space.s1));
        for b in &it.blocks {
            content = content.child(self.render_block(b, &inner, window, cx));
        }
        div()
            .w_full()
            .flex()
            .flex_row()
            .items_start()
            .child(
                div()
                    .w(marker_w)
                    .h(th::px(body.line))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_start()
                    .child(marker),
            )
            .child(content)
            .into_any_element()
    }
}

/// Aplica a una caja el marco de un bloque troceado: bordes laterales siempre; arriba/abajo y esquinas redondeadas solo en el
/// primer/último trozo (los trozos intermedios encajan sin costura).
pub(super) fn framed(d: Div, first: bool, last: bool, t: &Theme) -> Div {
    let hair = th::px(t.borders.hairline);
    let r = th::px(t.radii.md);
    let mut d = d
        .border_l(hair)
        .border_r(hair)
        .border_color(th::color(t.border.default));
    if first {
        d = d.border_t(hair).rounded_t(r);
    }
    if last {
        d = d.border_b(hair).rounded_b(r);
    }
    d.overflow_hidden()
}

/// Alineación de columna de tabla a la de texto de gpui.
pub(super) fn align_cell(d: Div, a: Align) -> Div {
    match a {
        Align::Right => d.text_right(),
        Align::Center => d.text_center(),
        Align::Left | Align::None => d.text_left(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui::*` trae un atributo `test` propio que taparía al de la librería estándar.
    use crate::md_view::LinkTarget;
    use agm_md::parse;
    use std::prelude::v1::test;

    fn para(md: &str) -> Vec<Inline> {
        match parse(md).blocks.into_iter().next() {
            Some(Block::Paragraph(i)) => i,
            other => panic!("se esperaba un párrafo: {other:?}"),
        }
    }

    #[test]
    fn aplana_estilos_anidados_y_los_tramos_cubren_el_texto() {
        let f = flatten_inlines(&para("a **b _c_ ~~d~~** `e` f"), false);
        assert_eq!(f.text, "a b c d e f");
        assert_eq!(f.runs.iter().map(|r| r.0).sum::<usize>(), f.text.len());
        let st = |s: &str| {
            let at = f.text.find(s).unwrap();
            let mut pos = 0;
            for (n, sty) in &f.runs {
                if at < pos + n {
                    return *sty;
                }
                pos += n;
            }
            unreachable!()
        };
        assert_eq!(st("a "), Sty::default());
        assert!(st("b").bold && !st("b").italic);
        assert!(st("c").bold && st("c").italic);
        assert!(st("d").bold && st("d").strike);
        assert!(st("e").code && !st("e").bold);
        assert_eq!(st(" f"), Sty::default());
    }

    #[test]
    fn los_enlaces_dan_rango_en_bytes_y_url() {
        let f = flatten_inlines(
            &para("ñandú [guía **rápida**](#guia) y [web](https://a.io)."),
            false,
        );
        assert_eq!(f.links.len(), 2);
        let (r0, u0) = &f.links[0];
        assert_eq!(&f.text[r0.clone()], "guía rápida");
        assert_eq!(u0, "#guia");
        assert_eq!(&f.text[f.links[1].0.clone()], "web");
        assert_eq!(f.links[1].1, "https://a.io");
        // todo lo enlazado lleva estilo de enlace; lo demás no
        let mut pos = 0;
        for (n, s) in &f.runs {
            let inside = f.links.iter().any(|(r, _)| pos >= r.start && pos < r.end);
            assert_eq!(s.link, inside, "tramo en {pos}");
            pos += n;
        }
        assert!(!matches!(
            LinkTarget::Web("x".into()),
            LinkTarget::Anchor(_)
        ));
    }

    #[test]
    fn saltos_duros_segun_el_modo() {
        let i = para("uno  \ndos");
        assert_eq!(flatten_inlines(&i, false).text, "uno\ndos");
        assert_eq!(flatten_inlines(&i, true).text, "uno dos");
    }

    #[test]
    fn imagen_en_linea_y_enlace_vacio() {
        let f = flatten_inlines(&para("a ![logo](x.png) b [](u)"), false);
        assert!(f.text.contains("logo"));
        assert!(f.runs.iter().any(|(_, s)| s.image && s.italic));
        assert!(f.links.is_empty());
        let g = flatten_inlines(&para("![](x.png) y"), false);
        assert!(g.text.starts_with("imagen"));
    }

    #[test]
    fn anidado_profundo_no_desborda() {
        let md = format!("{}x{}", "*a ".repeat(500), "*".repeat(500));
        let f = flatten_inlines(&para(&md), false);
        assert_eq!(f.runs.iter().map(|r| r.0).sum::<usize>(), f.text.len());
    }
}
