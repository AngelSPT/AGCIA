//! Diseño puro de `md_view` (story 102, architecture §16.2 (b), R80): aplanado del documento en ELEMENTOS de lista
//! virtualizada, índice de anclas, espaciado, estimación de alturas y huella de invalidación. Sin gpui ni E/S.
//!
//! Por qué elementos y no bloques: un bloque gigante (un ```` ``` ```` de 5 000 líneas, una tabla de 2 000 filas, una lista
//! de 800 elementos) sería UN elemento de la lista y se instanciaría entero cada vez que asomase. Se trocean en elementos
//! acotados ([`CODE_CHUNK_LINES`], [`TABLE_CHUNK_ROWS`], un elemento por ítem de lista de primer nivel).
//!
//! R80 (alturas variables): el desplazamiento de la lista se ancla a `(índice de elemento, desfase dentro del elemento)`, no a
//! píxeles absolutos; por eso medir un elemento no mueve lo que se ve y saltar a una ancla (`anchors`) es EXACTO aunque los
//! elementos intermedios aún no se hayan medido. La altura estimada ([`mean_estimate`]) solo da el tamaño inicial del
//! pulgar de la barra; cada altura real la sustituye al formarse el elemento.
use agm_md::{inlines_text, Block, Doc, ListItem};
use agm_theme::{TextStyle, Theme};
use std::collections::HashMap;

/// Líneas máximas de un trozo de bloque de código.
pub const CODE_CHUNK_LINES: usize = 80;
/// Filas de datos máximas de un trozo de tabla.
pub const TABLE_CHUNK_ROWS: usize = 40;

/// Un elemento de la lista virtualizada.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    /// Bloque de primer nivel entero (encabezado, párrafo, cita, regla, imagen, marca de recorte; también listas vacías).
    Block(usize),
    /// Un elemento de una lista de primer nivel; `last` = es el último de la lista.
    Entry {
        block: usize,
        item: usize,
        last: bool,
    },
    /// Líneas `[from, to)` de un bloque de código.
    Code {
        block: usize,
        from: usize,
        to: usize,
    },
    /// Filas de datos `[from, to)` de una tabla (la cabecera va con `from == 0`).
    Table {
        block: usize,
        from: usize,
        to: usize,
    },
}

/// Bloque de primer nivel al que pertenece un elemento (story 144).
pub fn block_of(i: Item) -> usize {
    match i {
        Item::Block(b)
        | Item::Entry { block: b, .. }
        | Item::Code { block: b, .. }
        | Item::Table { block: b, .. } => b,
    }
}

/// Primer elemento del bloque `block`; si no existe (más allá del último), el primero del último bloque. `None` sin elementos.
pub fn first_item_of_block(items: &[Item], block: usize) -> Option<usize> {
    let last = block_of(*items.last()?);
    let want = block.min(last);
    items.iter().position(|i| block_of(*i) >= want)
}

/// Líneas de un bloque de código (un salto final no añade línea vacía; vacío = una línea).
pub fn code_lines(text: &str) -> Vec<&str> {
    let mut v: Vec<&str> = text.split('\n').collect();
    if v.len() > 1 && v.last() == Some(&"") {
        v.pop();
    }
    v
}

/// Aplana el documento en elementos de lista, en orden.
pub fn flatten(doc: &Doc) -> Vec<Item> {
    let mut out = Vec::new();
    for (b, block) in doc.blocks.iter().enumerate() {
        match block {
            Block::List { items, .. } if !items.is_empty() => {
                let n = items.len();
                for i in 0..n {
                    out.push(Item::Entry {
                        block: b,
                        item: i,
                        last: i + 1 == n,
                    });
                }
            }
            Block::Code { text, .. } => {
                let n = code_lines(text).len();
                let mut from = 0;
                while from < n {
                    let to = (from + CODE_CHUNK_LINES).min(n);
                    out.push(Item::Code { block: b, from, to });
                    from = to;
                }
            }
            Block::Table { rows, .. } => {
                let mut from = 0;
                loop {
                    let to = (from + TABLE_CHUNK_ROWS).min(rows.len());
                    out.push(Item::Table { block: b, from, to });
                    if to >= rows.len() {
                        break;
                    }
                    from = to;
                }
            }
            _ => out.push(Item::Block(b)),
        }
    }
    out
}

fn collect_headings<'a>(blocks: &'a [Block], out: &mut Vec<&'a str>) {
    for b in blocks {
        match b {
            Block::Heading { id, .. } => out.push(id),
            Block::Quote(bs) => collect_headings(bs, out),
            Block::List { items, .. } => {
                for it in items {
                    collect_headings(&it.blocks, out);
                }
            }
            _ => {}
        }
    }
}

/// `id` de encabezado → índice del PRIMER elemento que lo contiene (los anidados en citas/listas apuntan a su contenedor).
pub fn anchors(doc: &Doc, items: &[Item]) -> HashMap<String, usize> {
    let mut map = HashMap::new();
    for (ix, it) in items.iter().enumerate() {
        let mut ids = Vec::new();
        match *it {
            Item::Block(b) => collect_headings(std::slice::from_ref(&doc.blocks[b]), &mut ids),
            Item::Entry { block, item, .. } => {
                if let Block::List { items: li, .. } = &doc.blocks[block] {
                    collect_headings(&li[item].blocks, &mut ids);
                }
            }
            Item::Code { .. } | Item::Table { .. } => {}
        }
        for id in ids {
            map.entry(id.to_string()).or_insert(ix);
        }
    }
    map
}

// ---------------------------------------------------------------------------------------------
// Tipografía y espaciado (todo sale de la escala y de `space` del tema)
// ---------------------------------------------------------------------------------------------

/// Cuerpo de lectura: tamaño e interlínea de `md` con el peso de `base` (400).
pub fn body_text(t: &Theme) -> TextStyle {
    TextStyle {
        weight: t.text.base.weight,
        ..t.text.md
    }
}

/// Texto de los bloques de código (como el visor).
pub fn code_text(t: &Theme) -> TextStyle {
    t.text.terminal
}

/// Escala de encabezados h1–h6: `xl`, `lg`, `md`, `base`, `base`, `sm`; todos en negrita (peso de `xl`).
pub fn heading_text(t: &Theme, level: u8) -> TextStyle {
    let s = match level {
        0 | 1 => t.text.xl,
        2 => t.text.lg,
        3 => t.text.md,
        4 | 5 => t.text.base,
        _ => t.text.sm,
    };
    TextStyle {
        weight: bold(t),
        ..s
    }
}

/// Peso de negrita del tema (el de `xl`).
pub fn bold(t: &Theme) -> u16 {
    t.text.xl.weight
}

/// Ancho máximo del texto (medida de lectura): dos veces el ancho máximo de tarjeta.
pub fn reading_width(t: &Theme) -> f32 {
    t.widths.card_max * 2.0
}

/// Ancho útil del texto en una vista de `view_w` px: sin los márgenes laterales y acotado por la medida de lectura.
pub fn content_width(view_w: f32, t: &Theme) -> f32 {
    (view_w - 2.0 * gutter(t))
        .min(reading_width(t))
        .max(t.widths.badge_min)
}

/// Margen lateral del documento.
pub fn gutter(t: &Theme) -> f32 {
    t.space.s5
}

/// Espacio ANTES del elemento (solo encabezados, para separar secciones; el primer elemento no lo lleva).
pub fn space_before(doc: &Doc, it: &Item, ix: usize, t: &Theme) -> f32 {
    if ix == 0 {
        return 0.0;
    }
    match *it {
        Item::Block(b) => match &doc.blocks[b] {
            Block::Heading { level, .. } => match level {
                0..=1 => t.space.s6,
                2 => t.space.s5,
                3 => t.space.s4,
                _ => t.space.s3,
            },
            Block::Rule => t.space.s2,
            _ => 0.0,
        },
        _ => 0.0,
    }
}

/// Espacio DESPUÉS del elemento.
pub fn space_after(doc: &Doc, it: &Item, t: &Theme) -> f32 {
    match *it {
        Item::Block(b) => match &doc.blocks[b] {
            Block::Heading { level, .. } => match level {
                0..=1 => t.space.s4,
                2 => t.space.s3,
                _ => t.space.s2,
            },
            _ => t.space.s4,
        },
        // Los ítems de una lista van juntos; tras el último, el espacio normal entre bloques.
        Item::Entry { last, .. } => {
            if last {
                t.space.s4
            } else {
                t.space.s2
            }
        }
        Item::Code { block, to, .. } => {
            if let Block::Code { text, .. } = &doc.blocks[block] {
                if to < code_lines(text).len() {
                    return 0.0;
                }
            }
            t.space.s4
        }
        Item::Table { block, to, .. } => {
            if let Block::Table { rows, .. } = &doc.blocks[block] {
                if to < rows.len() {
                    return 0.0;
                }
            }
            t.space.s4
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Estimación de alturas (solo para el pulgar inicial de la barra)
// ---------------------------------------------------------------------------------------------

/// Ancho medio de un carácter proporcional, en centésimas del tamaño de fuente.
const CHAR_EM_PCT: u32 = 55;

/// Líneas que ocupa un texto de `chars` caracteres en `width` px con fuente de `size` px (≥ 1).
pub fn wrapped_lines(chars: usize, width: f32, size: f32) -> usize {
    let per_line = (width / (size * CHAR_EM_PCT as f32 / 100.0))
        .floor()
        .max(1.0) as usize;
    chars.div_ceil(per_line).max(1)
}

fn block_height(b: &Block, width: f32, t: &Theme) -> f32 {
    let body = body_text(t);
    match b {
        Block::Heading { level, inlines, .. } => {
            let st = heading_text(t, *level);
            wrapped_lines(inlines_text(inlines).chars().count(), width, st.size) as f32 * st.line
                + t.space.s2
        }
        Block::Paragraph(i) => {
            wrapped_lines(inlines_text(i).chars().count(), width, body.size) as f32 * body.line
                + t.space.s2
        }
        Block::List { items, .. } => {
            let inner = width - t.space.s5;
            items
                .iter()
                .map(|it| item_height(it, inner, t) + t.space.s1)
                .sum::<f32>()
        }
        Block::Code { text, .. } => code_lines(text).len() as f32 * code_text(t).line + t.space.s4,
        Block::Quote(bs) => blocks_height(bs, width - t.space.s5, t) + t.space.s2,
        Block::Table { rows, .. } => (rows.len() + 1) as f32 * (body.line + t.space.s3),
        Block::Rule => t.space.s3,
        Block::Image { .. } => t.widths.card_max,
        Block::Truncated => body.line,
    }
}

fn blocks_height(blocks: &[Block], width: f32, t: &Theme) -> f32 {
    blocks
        .iter()
        .map(|b| block_height(b, width, t))
        .sum::<f32>()
}

fn item_height(it: &ListItem, width: f32, t: &Theme) -> f32 {
    blocks_height(&it.blocks, width, t).max(body_text(t).line)
}

/// Altura estimada del elemento `it` para una vista de `view_w` px de ancho (incluye sus espacios).
pub fn estimate_height(doc: &Doc, it: &Item, ix: usize, view_w: f32, t: &Theme) -> f32 {
    let width = content_width(view_w, t);
    let own = match *it {
        Item::Block(b) => blocks_height(std::slice::from_ref(&doc.blocks[b]), width, t),
        Item::Entry { block, item, .. } => match &doc.blocks[block] {
            Block::List { items, .. } => item_height(&items[item], width - t.space.s5, t),
            _ => 0.0,
        },
        Item::Code { from, to, .. } => {
            let head = if from == 0 {
                t.heights.pane_header
            } else {
                0.0
            };
            head + (to - from) as f32 * code_text(t).line + t.space.s3
        }
        Item::Table { from, to, .. } => {
            let head = if from == 0 { 1 } else { 0 };
            (to - from + head) as f32 * (body_text(t).line + t.space.s3)
        }
    };
    own + space_before(doc, it, ix, t) + space_after(doc, it, t)
}

/// Media de las alturas estimadas: tamaño inicial uniforme de los elementos aún sin medir (el pulgar de la barra nace con
/// un tamaño razonable y converge al medirse). `None` si no hay elementos.
pub fn mean_estimate(doc: &Doc, items: &[Item], view_w: f32, t: &Theme) -> Option<f32> {
    if items.is_empty() {
        return None;
    }
    let total: f32 = items
        .iter()
        .enumerate()
        .map(|(i, it)| estimate_height(doc, it, i, view_w, t))
        .sum();
    Some(total / items.len() as f32)
}

// ---------------------------------------------------------------------------------------------
// Huella de invalidación
// ---------------------------------------------------------------------------------------------

/// Lo que invalida la altura cacheada de los elementos: ancho de la vista, generación de tema y tamaño de fuente.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutKey {
    /// Ancho redondeado a px enteros (el sub-píxel no cambia el ajuste de línea de forma apreciable).
    pub width: u32,
    pub theme_gen: u64,
    /// Bits del tamaño base del tema (el zoom de la 104 lo cambiará).
    pub font: u32,
}

impl LayoutKey {
    pub fn new(width: f32, theme_gen: u64, t: &Theme) -> Self {
        LayoutKey {
            width: width.max(0.0).round() as u32,
            theme_gen,
            font: t.text.md.size.to_bits(),
        }
    }
}

/// Qué cambió respecto a la huella anterior.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Igual (o primera observación: no hay nada cacheado).
    Same,
    /// Solo el ancho: las alturas se reajustan (la lista lo hace sola), las cachés de color/medida de texto siguen válidas.
    Resized,
    /// Tema o fuente: alturas, colores resaltados y anchos de columna caducan.
    Restyled,
}

/// Recuerda la última huella vista.
#[derive(Default)]
pub struct Tracker(Option<LayoutKey>);

impl Tracker {
    pub fn observe(&mut self, k: LayoutKey) -> Change {
        let prev = self.0.replace(k);
        match prev {
            None => Change::Same,
            Some(p) if p.theme_gen != k.theme_gen || p.font != k.font => Change::Restyled,
            Some(p) if p.width != k.width => Change::Resized,
            Some(_) => Change::Same,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agm_md::parse;

    fn doc(md: &str) -> Doc {
        parse(md)
    }

    /// Story 144: bloque <-> elemento (las listas, el código y las tablas pueden ocupar varios elementos).
    #[test]
    fn bloque_y_primer_elemento_de_un_bloque() {
        let d = doc("# T\n\n- a\n- b\n- c\n\n```\nx\n```\n\nfin\n");
        let it = flatten(&d);
        // bloques: 0 encabezado, 1 lista (3 elementos), 2 código, 3 párrafo
        assert_eq!(it.len(), 6);
        assert_eq!(first_item_of_block(&it, 0), Some(0));
        assert_eq!(first_item_of_block(&it, 1), Some(1));
        assert_eq!(first_item_of_block(&it, 2), Some(4));
        assert_eq!(first_item_of_block(&it, 3), Some(5));
        assert_eq!(first_item_of_block(&it, 99), Some(5), "se acota al último");
        assert_eq!(first_item_of_block(&[], 0), None);
        assert_eq!(block_of(it[3]), 1);
        assert_eq!(block_of(it[4]), 2);
    }

    #[test]
    fn code_lines_ignora_el_salto_final() {
        assert_eq!(code_lines(""), [""]);
        assert_eq!(code_lines("a"), ["a"]);
        assert_eq!(code_lines("a\n"), ["a"]);
        assert_eq!(code_lines("a\n\nb\n"), ["a", "", "b"]);
    }

    #[test]
    fn flatten_trocea_listas_codigo_y_tablas() {
        let md = format!(
            "# T\n\n- a\n- b\n- c\n\n```rust\n{}```\n\n| x | y |\n|---|---|\n{}\npie\n",
            "l\n".repeat(CODE_CHUNK_LINES * 2 + 5),
            "| 1 | 2 |\n".repeat(TABLE_CHUNK_ROWS + 3)
        );
        let d = doc(&md);
        let it = flatten(&d);
        // h1 + 3 ítems + 3 trozos de código + 2 trozos de tabla + párrafo
        assert_eq!(it.len(), 1 + 3 + 3 + 2 + 1, "{it:?}");
        assert!(matches!(it[0], Item::Block(0)));
        assert!(matches!(
            it[3],
            Item::Entry {
                item: 2,
                last: true,
                ..
            }
        ));
        let codes: Vec<_> = it
            .iter()
            .filter_map(|i| match i {
                Item::Code { from, to, .. } => Some((*from, *to)),
                _ => None,
            })
            .collect();
        assert_eq!(
            codes,
            [
                (0, CODE_CHUNK_LINES),
                (CODE_CHUNK_LINES, CODE_CHUNK_LINES * 2),
                (CODE_CHUNK_LINES * 2, CODE_CHUNK_LINES * 2 + 5)
            ]
        );
        let tables: Vec<_> = it
            .iter()
            .filter_map(|i| match i {
                Item::Table { from, to, .. } => Some((*from, *to)),
                _ => None,
            })
            .collect();
        assert_eq!(
            tables,
            [
                (0, TABLE_CHUNK_ROWS),
                (TABLE_CHUNK_ROWS, TABLE_CHUNK_ROWS + 3)
            ]
        );
    }

    #[test]
    fn tabla_sin_filas_y_codigo_vacio_dan_un_elemento() {
        let d = doc("| a |\n|---|\n\n```\n```\n");
        let it = flatten(&d);
        assert_eq!(it.len(), 2, "{it:?}");
        assert!(matches!(it[0], Item::Table { from: 0, to: 0, .. }));
        assert!(matches!(it[1], Item::Code { from: 0, to: 1, .. }));
    }

    #[test]
    fn documento_vacio_no_da_elementos() {
        let d = doc("");
        assert!(flatten(&d).is_empty());
        assert!(mean_estimate(&d, &[], 800.0, agm_theme::active()).is_none());
    }

    #[test]
    fn anclas_apuntan_al_primer_elemento_con_el_encabezado() {
        let d = doc("# Uno\n\ntexto\n\n## Dos\n\n- a\n- b\n\n> ## En cita\n\n## Dos\n");
        let it = flatten(&d);
        let a = anchors(&d, &it);
        assert_eq!(a["uno"], 0);
        assert_eq!(a["dos"], 2);
        // la cita es un elemento propio y contiene al encabezado anidado
        let q = it
            .iter()
            .position(|i| matches!(i, Item::Block(b) if matches!(d.blocks[*b], Block::Quote(_))))
            .unwrap();
        assert_eq!(a["en-cita"], q);
        // el segundo «Dos» tiene id distinto (agm-md lo desambigua) y también está
        assert!(a.contains_key("dos-1"));
        // todos los encabezados de `Doc::headings()` tienen ancla (la 109 los usa para el índice)
        for h in d.headings() {
            assert!(a.contains_key(h.id), "falta ancla de {}", h.id);
        }
    }

    #[test]
    fn el_ancla_de_una_lista_apunta_a_su_item() {
        let d = doc("- uno\n- ## Titulo\n\n  texto\n- tres\n");
        let it = flatten(&d);
        let a = anchors(&d, &it);
        // el encabezado vive en el 2.º ítem (índice 1 de la lista)
        assert_eq!(a.get("titulo"), Some(&1));
    }

    #[test]
    fn espaciado_usa_solo_tokens_y_el_primer_elemento_no_lleva_espacio_previo() {
        let t = agm_theme::active();
        let d = doc("# A\n\n## B\n\ntexto\n");
        let it = flatten(&d);
        assert_eq!(space_before(&d, &it[0], 0, t), 0.0);
        assert_eq!(space_before(&d, &it[1], 1, t), t.space.s5);
        assert_eq!(space_before(&d, &it[2], 2, t), 0.0);
        assert_eq!(space_after(&d, &it[2], t), t.space.s4);
        // mayor jerarquía ⇒ más aire arriba
        assert!(space_before(&d, &Item::Block(0), 1, t) > space_before(&d, &Item::Block(1), 1, t));
    }

    #[test]
    fn la_escala_de_encabezados_es_monotona_y_en_negrita() {
        let t = agm_theme::active();
        let sizes: Vec<f32> = (1..=6).map(|l| heading_text(t, l).size).collect();
        assert!(sizes.windows(2).all(|w| w[0] >= w[1]), "{sizes:?}");
        assert!(sizes[0] > body_text(t).size);
        assert!((1..=6).all(|l| heading_text(t, l).weight == bold(t)));
        assert_eq!(body_text(t).weight, t.text.base.weight);
    }

    #[test]
    fn la_estimacion_crece_con_el_texto_y_baja_con_el_ancho() {
        let t = agm_theme::active();
        let corto = doc("hola\n");
        let largo = doc(&"palabra ".repeat(400));
        let hc = estimate_height(&corto, &flatten(&corto)[0], 0, 900.0, t);
        let hl = estimate_height(&largo, &flatten(&largo)[0], 0, 900.0, t);
        assert!(hl > hc * 5.0, "{hl} vs {hc}");
        let estrecho = estimate_height(&largo, &flatten(&largo)[0], 0, 400.0, t);
        assert!(estrecho > hl, "{estrecho} vs {hl}");
        // acotada por la medida de lectura: en una ventana enorme no sigue bajando
        let a = estimate_height(&largo, &flatten(&largo)[0], 0, 5000.0, t);
        let b = estimate_height(&largo, &flatten(&largo)[0], 0, 9000.0, t);
        assert_eq!(a, b);
    }

    #[test]
    fn la_media_estimada_es_finita_y_positiva_con_5000_lineas() {
        let t = agm_theme::active();
        let mut md = String::new();
        for i in 0..1000 {
            md.push_str(&format!(
                "## Sección {i}\n\nPárrafo con **negrita**, `código` y un [enlace](#x).\nOtra línea.\n\n- a\n- b\n\n"
            ));
        }
        let d = doc(&md);
        let it = flatten(&d);
        let m = mean_estimate(&d, &it, 1000.0, t).unwrap();
        assert!(m.is_finite() && m > 0.0, "{m}");
    }

    #[test]
    fn la_huella_distingue_ancho_tema_y_fuente() {
        let t = agm_theme::active();
        let mut tr = Tracker::default();
        let g = agm_theme::generation();
        assert_eq!(tr.observe(LayoutKey::new(800.0, g, t)), Change::Same);
        assert_eq!(tr.observe(LayoutKey::new(800.4, g, t)), Change::Same);
        assert_eq!(tr.observe(LayoutKey::new(640.0, g, t)), Change::Resized);
        assert_eq!(
            tr.observe(LayoutKey::new(640.0, g + 1, t)),
            Change::Restyled
        );
        let mut t2 = *t;
        t2.text.md.size += 1.0;
        assert_eq!(
            tr.observe(LayoutKey::new(640.0, g + 1, &t2)),
            Change::Restyled
        );
        // cambiar ancho y tema a la vez cuenta como tema (invalida más)
        assert_eq!(
            tr.observe(LayoutKey::new(100.0, g + 2, &t2)),
            Change::Restyled
        );
        assert_eq!(tr.observe(LayoutKey::new(100.0, g + 2, &t2)), Change::Same);
    }

    #[test]
    fn el_zoom_invalida_la_huella_y_escala_alturas() {
        use crate::md_view::scale::scale_theme;
        let b = agm_theme::active();
        let g = agm_theme::generation();
        let mut tr = Tracker::default();
        let t13 = scale_theme(b, 13);
        let t24 = scale_theme(b, 24);
        assert_eq!(tr.observe(LayoutKey::new(800.0, g, &t13)), Change::Same);
        assert_eq!(tr.observe(LayoutKey::new(800.0, g, &t24)), Change::Restyled);
        assert_eq!(tr.observe(LayoutKey::new(800.0, g, &t24)), Change::Same);
        assert_eq!(tr.observe(LayoutKey::new(800.0, g, &t13)), Change::Restyled);
        // las alturas estimadas crecen con el zoom y a 8 son menores que a 13
        let d = doc("# T\n\nUn párrafo.\n\n```\na\nb\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n");
        let it = flatten(&d);
        let h = |t: &Theme| mean_estimate(&d, &it, 900.0, t).unwrap();
        let (h8, h13, h24) = (h(&scale_theme(b, 8)), h(&t13), h(&t24));
        assert!(h8 < h13 && h13 < h24, "{h8} {h13} {h24}");
    }

    #[test]
    fn wrapped_lines_acota_por_abajo_en_uno() {
        assert_eq!(wrapped_lines(0, 100.0, 14.0), 1);
        assert_eq!(wrapped_lines(1, 0.0, 14.0), 1);
        assert!(wrapped_lines(1000, 100.0, 14.0) > 50);
    }
}
