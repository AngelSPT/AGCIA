//! Búsqueda de texto en el documento (story 109). Parte pura (sin gpui): trabaja sobre el `Doc` y los elementos de la
//! lista, NUNCA sobre bloques ya instanciados (riesgo 2 de la story). El orden en que se recorren los textos de un
//! elemento es el MISMO en que `render_item` pinta sus inlines/líneas; así, la coincidencia n-ésima de un elemento al
//! buscar es la n-ésima que se marca al pintar (contador `Opts::hit`).
//!
//! La comparación ignora mayúsculas y diacríticos (`fold_char`, 1→1) y las marcas combinantes (NFD).
use super::blocks::flatten_inlines;
use super::code::display_line;
use super::layout::{code_lines, Item};
use agm_core::viewer::{fold_char, fold_key};
use agm_md::{Block, Doc};
use std::ops::Range;

/// Dónde cae un texto dentro de su elemento (para estimar el desfase del salto).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Where {
    /// Texto corrido (párrafo, encabezado, ítem de lista, celda anidada).
    Text,
    /// Línea `n` (relativa al trozo) de un bloque de código.
    Line(usize),
    /// Fila `n` (relativa al trozo; la cabecera cuenta como fila 0 del primer trozo) de una tabla.
    Row(usize),
}

/// Clave de comparación de la consulta (vacía si no hay nada que buscar).
pub fn needle(q: &str) -> Vec<char> {
    fold_key(q, false)
}

/// Rangos (en bytes, en límites de carácter) de las coincidencias no solapadas de `needle` en `hay`.
pub fn find_all(hay: &str, needle: &[char]) -> Vec<Range<usize>> {
    if needle.is_empty() || hay.is_empty() {
        return Vec::new();
    }
    let mut chars: Vec<char> = Vec::with_capacity(hay.len());
    let mut starts: Vec<usize> = Vec::with_capacity(hay.len());
    let mut ends: Vec<usize> = Vec::with_capacity(hay.len());
    for (b, c) in hay.char_indices() {
        let e = b + c.len_utf8();
        if ('\u{300}'..='\u{36f}').contains(&c) {
            if let Some(last) = ends.last_mut() {
                *last = e;
            }
            continue;
        }
        chars.push(fold_char(c));
        starts.push(b);
        ends.push(e);
    }
    let n = needle.len();
    let mut out = Vec::new();
    let mut i = 0;
    while i + n <= chars.len() {
        if chars[i..i + n] == *needle {
            out.push(starts[i]..ends[i + n - 1]);
            i += n;
        } else {
            i += 1;
        }
    }
    out
}

fn block_pieces(b: &Block, out: &mut Vec<(Where, String)>) {
    match b {
        Block::Heading { inlines, .. } | Block::Paragraph(inlines) => {
            out.push((Where::Text, flatten_inlines(inlines, false).text))
        }
        Block::List { items, .. } => {
            for it in items {
                for c in &it.blocks {
                    block_pieces(c, out);
                }
            }
        }
        Block::Quote(bs) => {
            for c in bs {
                block_pieces(c, out);
            }
        }
        Block::Code { text, .. } => {
            for (i, l) in code_lines(text).into_iter().enumerate() {
                out.push((Where::Line(i), display_line(l)));
            }
        }
        Block::Table { aligns, head, rows } => {
            table_pieces(aligns.len(), head, rows, 0..rows.len(), out)
        }
        Block::Rule | Block::Image { .. } | Block::Truncated => {}
    }
}

type Cells = Vec<Vec<agm_md::Inline>>;

fn table_pieces(
    n_aligns: usize,
    head: &Cells,
    rows: &[Cells],
    range: Range<usize>,
    out: &mut Vec<(Where, String)>,
) {
    let ncols = n_aligns.max(head.len()).max(1);
    let first = range.start == 0;
    if first {
        for c in head.iter().take(ncols) {
            out.push((Where::Row(0), flatten_inlines(c, false).text));
        }
    }
    for ri in range.clone() {
        let Some(r) = rows.get(ri) else { break };
        let row = ri - range.start + usize::from(first);
        for c in r.iter().take(ncols) {
            out.push((Where::Row(row), flatten_inlines(c, false).text));
        }
    }
}

/// Textos buscables de un elemento, en el orden en que se pintan.
pub fn pieces(doc: &Doc, it: &Item) -> Vec<(Where, String)> {
    let mut out = Vec::new();
    match *it {
        Item::Block(b) => block_pieces(&doc.blocks[b], &mut out),
        Item::Entry { block, item, .. } => {
            if let Block::List { items, .. } = &doc.blocks[block] {
                for c in &items[item].blocks {
                    block_pieces(c, &mut out);
                }
            }
        }
        Item::Code { block, from, to } => {
            if let Block::Code { text, .. } = &doc.blocks[block] {
                for (i, l) in code_lines(text).into_iter().enumerate() {
                    if (from..to).contains(&i) {
                        out.push((Where::Line(i - from), display_line(l)));
                    }
                }
            }
        }
        Item::Table { block, from, to } => {
            if let Block::Table { aligns, head, rows } = &doc.blocks[block] {
                table_pieces(aligns.len(), head, rows, from..to, &mut out);
            }
        }
    }
    out
}

/// Coincidencias por elemento: `(índice de elemento, cuántas)` solo de los que tienen alguna, en orden de documento.
pub fn scan(doc: &Doc, items: &[Item], needle: &[char]) -> Vec<(usize, usize)> {
    if needle.is_empty() {
        return Vec::new();
    }
    items
        .iter()
        .enumerate()
        .filter_map(|(ix, it)| {
            let n: usize = pieces(doc, it)
                .iter()
                .map(|(_, s)| find_all(s, needle).len())
                .sum();
            (n > 0).then_some((ix, n))
        })
        .collect()
}

#[cfg(test)]
/// Posición dentro del elemento de su coincidencia número `occ` (0-based).
pub fn locate(doc: &Doc, it: &Item, needle: &[char], occ: usize) -> Where {
    let mut seen = 0;
    for (w, s) in pieces(doc, it) {
        let n = find_all(&s, needle).len();
        if occ < seen + n {
            return w;
        }
        seen += n;
    }
    Where::Text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::md_view::layout::flatten;
    use std::prelude::v1::test;

    fn nd(s: &str) -> Vec<char> {
        needle(s)
    }

    #[test]
    fn find_all_ignora_mayusculas_y_acentos_y_da_rangos_de_bytes() {
        let hay = "Árbol de archivos, árbol";
        let r = find_all(hay, &nd("arbol"));
        assert_eq!(r.len(), 2);
        assert_eq!(&hay[r[0].clone()], "Árbol");
        assert_eq!(&hay[r[1].clone()], "árbol");
        assert!(find_all(hay, &nd("")).is_empty());
        assert!(find_all("", &nd("a")).is_empty());
        // no solapadas
        assert_eq!(find_all("aaaa", &nd("aa")).len(), 2);
    }

    #[test]
    fn find_all_acepta_marcas_combinantes() {
        let hay = "a\u{301}rbol y ñu";
        let r = find_all(hay, &nd("árbol"));
        assert_eq!(r.len(), 1);
        assert_eq!(&hay[r[0].clone()], "a\u{301}rbol");
        assert_eq!(find_all(hay, &nd("NU")).len(), 1);
    }

    #[test]
    fn scan_cuenta_por_elemento_y_locate_ubica_en_codigo_y_tablas() {
        let md = "# Terminal\n\nUn terminal.\n\n```\nuno\ndos terminal\n```\n\n| a | b |\n|---|---|\n| x | terminal |\n";
        let doc = agm_md::parse(md);
        let items = flatten(&doc);
        let n = nd("terminal");
        let hits = scan(&doc, &items, &n);
        let total: usize = hits.iter().map(|h| h.1).sum();
        assert_eq!(total, 4, "{hits:?}");
        // cada elemento: el contador de pieces coincide con scan
        for &(ix, c) in &hits {
            assert_eq!(
                pieces(&doc, &items[ix])
                    .iter()
                    .map(|(_, s)| find_all(s, &n).len())
                    .sum::<usize>(),
                c
            );
        }
        let code_ix = items
            .iter()
            .position(|i| matches!(i, Item::Code { .. }))
            .unwrap();
        assert_eq!(locate(&doc, &items[code_ix], &n, 0), Where::Line(1));
        let tab_ix = items
            .iter()
            .position(|i| matches!(i, Item::Table { .. }))
            .unwrap();
        // cabecera = fila 0, primera fila de datos = fila 1
        assert_eq!(locate(&doc, &items[tab_ix], &n, 0), Where::Row(1));
    }
}
