//! Núcleo del multicursor (FR-101, story 131, architecture §17.2 h): conjunto de selecciones normalizado, sin UI.
//!
//! Posiciones en **caracteres**. Un [`CursorSet`] siempre está normalizado: ordenado por posición, sin selecciones
//! solapadas ni adyacentes (se fusionan) y con al menos una selección. Eso garantiza la precondición de
//! `assist` (selecciones disjuntas, en orden) y de `Document::batch` (rangos no solapados). El principal es
//! el último añadido; sobrevive a las fusiones.
use crate::assist::{Sel as Pair, Src};
use crate::search::{compile, find_all, Matcher, Query};
use std::ops::Range;

/// Selección con dirección: `anchor` fijo, `head` donde está el cursor. Vacía = cursor simple.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sel {
    pub anchor: usize,
    pub head: usize,
}

impl Sel {
    pub fn new(anchor: usize, head: usize) -> Self {
        Sel { anchor, head }
    }
    pub fn caret(at: usize) -> Self {
        Sel {
            anchor: at,
            head: at,
        }
    }
    pub fn start(&self) -> usize {
        self.anchor.min(self.head)
    }
    pub fn end(&self) -> usize {
        self.anchor.max(self.head)
    }
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
    pub fn range(&self) -> Range<usize> {
        self.start()..self.end()
    }
    fn backward(&self) -> bool {
        self.head < self.anchor
    }
    fn with_range(r: Range<usize>, backward: bool) -> Self {
        if backward {
            Sel {
                anchor: r.end,
                head: r.start,
            }
        } else {
            Sel {
                anchor: r.start,
                head: r.end,
            }
        }
    }
}

impl From<Pair> for Sel {
    fn from((anchor, head): Pair) -> Self {
        Sel { anchor, head }
    }
}

/// Conjunto normalizado de selecciones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CursorSet {
    sels: Vec<Sel>,
    primary: usize,
}

/// Fusiona `sels` (con índice del principal): orden por `(start, end)` estable, y une las que se solapan o
/// se tocan (incluidos dos cursores en la misma posición). Devuelve la lista y el índice del principal.
fn normalize(sels: &[Sel], primary: usize) -> (Vec<Sel>, usize) {
    if sels.is_empty() {
        return (vec![Sel::caret(0)], 0);
    }
    let primary = primary.min(sels.len() - 1);
    let mut idx: Vec<usize> = (0..sels.len()).collect();
    idx.sort_by_key(|&i| (sels[i].start(), sels[i].end())); // sort_by_key es estable
    let mut out: Vec<Sel> = Vec::with_capacity(sels.len());
    let mut prim = 0;
    // Dirección del grupo: la del principal si lo contiene; si no, la de su primer miembro.
    let mut back = false;
    let mut group_has_primary = false;
    for &i in &idx {
        let s = sels[i];
        let join = out.last().is_some_and(|l| s.start() <= l.end());
        if join {
            let l = out.last_mut().expect("hay último");
            let r = l.start()..l.end().max(s.end());
            if i == primary {
                back = s.backward();
                group_has_primary = true;
            }
            *l = Sel::with_range(r, back);
        } else {
            back = s.backward();
            group_has_primary = i == primary;
            out.push(s);
        }
        if group_has_primary {
            prim = out.len() - 1;
        }
    }
    (out, prim)
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl CursorSet {
    /// Un solo cursor.
    pub fn new(sel: Sel) -> Self {
        CursorSet {
            sels: vec![sel],
            primary: 0,
        }
    }

    /// Normaliza `sels`; `primary` es un índice de la lista dada (se acota). Lista vacía ⇒ cursor en 0.
    pub fn from_sels(sels: &[Sel], primary: usize) -> Self {
        let (sels, primary) = normalize(sels, primary);
        CursorSet { sels, primary }
    }

    /// Desde pares `(ancla, cabeza)` (formato de `assist`).
    pub fn from_pairs(pairs: &[Pair], primary: usize) -> Self {
        let v: Vec<Sel> = pairs.iter().copied().map(Sel::from).collect();
        Self::from_sels(&v, primary)
    }

    /// Pares `(ancla, cabeza)` en orden, listos para `assist` (disjuntos por construcción).
    pub fn to_pairs(&self) -> Vec<Pair> {
        self.sels.iter().map(|s| (s.anchor, s.head)).collect()
    }

    pub fn sels(&self) -> &[Sel] {
        &self.sels
    }
    pub fn len(&self) -> usize {
        self.sels.len()
    }
    /// Nunca está vacío (siempre hay al menos un cursor).
    pub fn is_empty(&self) -> bool {
        false
    }
    /// Índice del principal dentro de [`sels`](Self::sels).
    pub fn primary_index(&self) -> usize {
        self.primary
    }
    pub fn primary(&self) -> Sel {
        self.sels[self.primary]
    }

    /// Deja solo el principal (Esc).
    pub fn collapse_to_primary(&mut self) {
        self.sels = vec![self.primary()];
        self.primary = 0;
    }

    /// Añade una selección (pasa a ser la principal) y renormaliza.
    pub fn add(&mut self, sel: Sel) {
        let mut v = self.sels.clone();
        v.push(sel);
        let p = v.len() - 1;
        let (s, p) = normalize(&v, p);
        self.sels = s;
        self.primary = p;
    }

    /// Ctrl+D: si el principal es un cursor vacío, selecciona la palabra bajo él; si no, añade la siguiente
    /// aparición (literal, sensible a mayúsculas) del texto del principal que no esté ya seleccionada, dando la
    /// vuelta al final. Devuelve `true` si cambió algo.
    pub fn add_next_occurrence(&mut self, src: &dyn Src) -> bool {
        let p = self.primary();
        if p.is_empty() {
            let Some(r) = word_at(src, p.head) else {
                return false;
            };
            let i = self.primary;
            self.sels[i] = Sel::new(r.start, r.end);
            return true;
        }
        let needle = src.slice(p.range());
        let text = src.slice(0..src.len_chars());
        let Some(m) = literal(&needle) else {
            return false;
        };
        let found = find_all(&text, &m, usize::MAX);
        let n = found.len();
        if n == 0 {
            return false;
        }
        let first_after = found.partition_point(|r| r.start < p.end());
        // Desde la primera posterior, dando la vuelta, la primera que no esté ya seleccionada.
        for k in 0..n {
            let r = found[(first_after + k) % n].clone();
            if !self.overlaps(&r) {
                self.add(Sel::new(r.start, r.end));
                return true;
            }
        }
        false
    }

    /// Selecciona todas las apariciones del texto del principal (Alt+Shift+L sobre la selección). Con un cursor
    /// vacío usa la palabra bajo él. Devuelve cuántas selecciones quedan.
    pub fn add_all_occurrences(&mut self, src: &dyn Src, limit: usize) -> usize {
        let p = self.primary();
        let r = if p.is_empty() {
            word_at(src, p.head)
        } else {
            Some(p.range())
        };
        let Some(r) = r else { return self.len() };
        let needle = src.slice(r);
        let Some(m) = literal(&needle) else {
            return self.len();
        };
        let text = src.slice(0..src.len_chars());
        self.add_all_matches(&text, &m, limit)
    }

    /// Sustituye las selecciones por todas las coincidencias de `m` en `text` (hasta `limit`); el principal es la
    /// última. Sin coincidencias no cambia nada. Devuelve cuántas selecciones quedan.
    pub fn add_all_matches(&mut self, text: &str, m: &Matcher, limit: usize) -> usize {
        let found = find_all(text, m, limit);
        if found.is_empty() {
            return self.len();
        }
        let v: Vec<Sel> = found.iter().map(|r| Sel::new(r.start, r.end)).collect();
        let p = v.len() - 1;
        let (s, p) = normalize(&v, p);
        self.sels = s;
        self.primary = p;
        self.len()
    }

    /// Selección en columna de `from` a `to` (línea, columna), ambos extremos incluidos. Una selección por línea,
    /// con las columnas acotadas a la longitud de cada línea y las líneas al documento. El principal es la de `to`.
    pub fn column(src: &dyn Src, from: (usize, usize), to: (usize, usize)) -> Self {
        let last = src.len_lines().saturating_sub(1);
        let (l0, l1) = (from.0.min(last), to.0.min(last));
        let (lo, hi) = (l0.min(l1), l0.max(l1));
        let mut v = Vec::with_capacity(hi - lo + 1);
        for l in lo..=hi {
            let base = src.line_to_char(l);
            let len = src.line_len(l);
            v.push(Sel::new(base + from.1.min(len), base + to.1.min(len)));
        }
        let p = if l1 >= l0 { v.len() - 1 } else { 0 };
        Self::from_sels(&v, p)
    }

    /// Traslada las selecciones tras aplicar `edits` (rangos sobre el texto ORIGINAL, como en `Document::batch`;
    /// se ordenan si hace falta y no deben solaparse). Una posición en o tras el final de una edición se desplaza
    /// por su diferencia de longitud; una dentro de un rango sustituido pasa al final del texto insertado; una
    /// en el inicio de una edición con borrado se queda antes. Lineal en selecciones + ediciones.
    pub fn map_through(&mut self, edits: &[(Range<usize>, String)]) {
        let mut order: Vec<usize> = (0..edits.len()).collect();
        let key = |i: usize| (edits[i].0.start, edits[i].0.end);
        if order.windows(2).any(|w| key(w[1]) < key(w[0])) {
            order.sort_by_key(|&i| key(i));
        }
        let e: Vec<(&Range<usize>, isize)> = order
            .iter()
            .map(|&i| (&edits[i].0, edits[i].1.chars().count() as isize))
            .collect();
        let starts = sweep(&e, self.sels.iter().map(|s| s.start()));
        let ends = sweep(&e, self.sels.iter().map(|s| s.end()));
        let mapped: Vec<Sel> = self
            .sels
            .iter()
            .zip(starts.into_iter().zip(ends))
            .map(|(s, (a, b))| Sel::with_range(a..b.max(a), s.backward()))
            .collect();
        let (s, p) = normalize(&mapped, self.primary);
        self.sels = s;
        self.primary = p;
    }

    fn overlaps(&self, r: &Range<usize>) -> bool {
        // sels ordenadas y disjuntas: búsqueda binaria por final.
        let i = self.sels.partition_point(|s| s.end() < r.start);
        self.sels
            .get(i)
            .is_some_and(|s| s.start() < r.end || s.range() == *r)
    }
}

/// Barrido monotónico: `pos` no decrece. `edits` ordenadas y disjuntas con su longitud insertada.
fn sweep(edits: &[(&Range<usize>, isize)], pos: impl Iterator<Item = usize>) -> Vec<usize> {
    let mut j = 0;
    let mut delta: isize = 0; // suma de diferencias de las ediciones ya cerradas (end <= p)
    let mut out = Vec::new();
    for p in pos {
        while j < edits.len() && edits[j].0.end <= p {
            let (r, ins) = edits[j];
            delta += ins - (r.end - r.start) as isize;
            j += 1;
        }
        let mapped = match edits.get(j) {
            // p dentro del rango sustituido (start < p < end)
            Some((r, ins)) if r.start < p => r.start as isize + delta + ins,
            _ => p as isize + delta,
        };
        out.push(mapped.max(0) as usize);
    }
    out
}

fn literal(needle: &str) -> Option<Matcher> {
    if needle.is_empty() {
        return None;
    }
    compile(&Query {
        text: needle.to_string(),
        case: true,
        word: false,
        regex: false,
    })
    .ok()
}

fn word_at(src: &dyn Src, at: usize) -> Option<Range<usize>> {
    let n = src.len_chars();
    let at = at.min(n);
    let on = |i: usize| src.char_at(i).is_some_and(is_word);
    // Palabra que contiene el carácter siguiente o, si no, el anterior.
    let pivot = if on(at) {
        at
    } else if at > 0 && on(at - 1) {
        at - 1
    } else {
        return None;
    };
    let mut s = pivot;
    while s > 0 && on(s - 1) {
        s -= 1;
    }
    let mut e = pivot + 1;
    while on(e) {
        e += 1;
    }
    Some(s..e)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assist::Text;
    use crate::editor::Document;

    fn ed(r: Range<usize>, t: &str) -> (Range<usize>, String) {
        (r, t.to_string())
    }

    #[test]
    fn normaliza_orden_y_fusiona_solapadas_y_adyacentes() {
        let c = CursorSet::from_sels(
            &[
                Sel::new(8, 10),
                Sel::new(0, 3),
                Sel::new(2, 5),
                Sel::new(5, 6),
                Sel::caret(20),
            ],
            0,
        );
        assert_eq!(c.sels(), &[Sel::new(0, 6), Sel::new(8, 10), Sel::caret(20)]);
        // dos cursores en la misma posición = uno; un cursor pegado a una selección se funde
        let c = CursorSet::from_sels(&[Sel::caret(4), Sel::caret(4), Sel::new(1, 4)], 0);
        assert_eq!(c.sels(), &[Sel::new(1, 4)]);
        assert_eq!(CursorSet::from_sels(&[], 3).sels(), &[Sel::caret(0)]);
    }

    #[test]
    fn orden_estable_y_disjuntas() {
        let v: Vec<Sel> = (0..50).rev().map(|i| Sel::new(i * 4, i * 4 + 2)).collect();
        let c = CursorSet::from_sels(&v, 0);
        assert_eq!(c.len(), 50);
        assert!(c.sels().windows(2).all(|w| w[0].end() < w[1].start()));
        let again = CursorSet::from_sels(c.sels(), c.primary_index());
        assert_eq!(c, again);
    }

    #[test]
    fn principal_sobrevive_a_la_fusion_y_conserva_direccion() {
        let c = CursorSet::from_sels(&[Sel::new(0, 3), Sel::new(6, 2)], 1);
        assert_eq!(c.len(), 1);
        assert_eq!(c.primary(), Sel::new(6, 0)); // dirección del principal
        let c = CursorSet::from_sels(&[Sel::new(0, 1), Sel::new(5, 9), Sel::new(7, 8)], 2);
        assert_eq!(c.primary_index(), 1);
        assert_eq!(c.primary(), Sel::new(5, 9));
    }

    #[test]
    fn siguiente_ocurrencia_x3_y_escribir_reemplaza_las_tres() {
        let mut d = Document::new_file();
        d.insert(0, "foo x foo y foo z").unwrap();
        let mut c = CursorSet::new(Sel::caret(1));
        assert!(c.add_next_occurrence(&d)); // palabra bajo el cursor
        assert_eq!(c.len(), 1);
        assert!(c.add_next_occurrence(&d));
        assert!(c.add_next_occurrence(&d));
        assert_eq!(c.len(), 3);
        assert!(!c.add_next_occurrence(&d)); // ya están todas
        assert_eq!(c.primary(), Sel::new(12, 15));
        let edits: Vec<_> = c.sels().iter().map(|s| ed(s.range(), "bar")).collect();
        let mut after = c.clone();
        after.map_through(&edits);
        d.batch(&edits, (0, 0)).unwrap();
        assert_eq!(d.text(), "bar x bar y bar z");
        assert_eq!(
            after.sels().iter().map(|s| s.range()).collect::<Vec<_>>(),
            vec![0..3, 6..9, 12..15]
        );
        assert!(d.undo().is_some());
        assert_eq!(d.text(), "foo x foo y foo z");
    }

    #[test]
    fn siguiente_ocurrencia_da_la_vuelta_y_no_repite() {
        let t = Text::new("ab ab ab");
        let mut c = CursorSet::new(Sel::new(6, 8));
        assert!(c.add_next_occurrence(&t));
        assert_eq!(c.primary(), Sel::new(0, 2)); // vuelta al inicio
        assert!(c.add_next_occurrence(&t));
        assert_eq!(c.primary(), Sel::new(3, 5));
        assert!(!c.add_next_occurrence(&t));
        assert_eq!(c.len(), 3);
        // sin palabra bajo el cursor
        let mut c = CursorSet::new(Sel::caret(2));
        assert!(!c.add_next_occurrence(&Text::new("a  b")));
    }

    #[test]
    fn todas_las_coincidencias() {
        let t = Text::new("foo Foo foo");
        let mut c = CursorSet::new(Sel::new(0, 3));
        assert_eq!(c.add_all_occurrences(&t, 100), 2); // sensible a mayúsculas
        let m = compile(&Query {
            text: "foo".into(),
            case: false,
            word: false,
            regex: false,
        })
        .unwrap();
        assert_eq!(c.add_all_matches("foo Foo foo", &m, 100), 3);
        assert_eq!(c.add_all_matches("foo Foo foo", &m, 2), 2);
        let none = compile(&Query {
            text: "zzz".into(),
            ..Query::default()
        })
        .unwrap();
        assert_eq!(c.add_all_matches("foo", &none, 10), 2); // sin cambios
    }

    #[test]
    fn columna_acota_a_cada_linea() {
        // líneas: 0 «abcdefgh» @0, 1 «ab» @9, 2 «abcdefghij» @12, 3 «» @23, 4 «abcdefg» @24, 5 «zz» @32
        let t = Text::new("abcdefgh\nab\nabcdefghij\n\nabcdefg\nzz");
        let c = CursorSet::column(&t, (0, 3), (4, 6));
        assert_eq!(c.len(), 5);
        let got: Vec<(usize, usize)> = c.sels().iter().map(|s| (s.anchor, s.head)).collect();
        assert_eq!(got, vec![(3, 6), (11, 11), (15, 18), (23, 23), (27, 30)]);
        assert_eq!(c.primary_index(), 4);
        // hacia arriba y líneas fuera de rango
        let c = CursorSet::column(&t, (2, 1), (0, 1));
        assert_eq!(c.len(), 3);
        assert_eq!(c.primary_index(), 0);
        assert_eq!(CursorSet::column(&t, (5, 0), (99, 1)).len(), 1);
    }

    #[test]
    fn map_through_desplaza_y_resuelve_rangos_sustituidos() {
        let mut c = CursorSet::from_sels(&[Sel::caret(2), Sel::new(5, 8), Sel::new(10, 12)], 2);
        c.map_through(&[ed(2..2, "XX"), ed(4..6, ""), ed(11..12, "abc")]);
        assert_eq!(c.sels()[0], Sel::caret(4)); // tras la inserción
        assert_eq!(c.sels()[1], Sel::new(6, 8)); // 5 dentro de 4..6 → 4+2; 8 → 8+2-2
        assert_eq!(c.sels()[2], Sel::new(10, 14)); // 12 = fin de 11..12 → 12 + 2 (XX) - 2 + 3 - 1 ... = 14
        assert_eq!(c.primary_index(), 2);
    }

    #[test]
    fn map_through_fusiona_si_las_ediciones_juntan_selecciones() {
        let mut c = CursorSet::from_sels(&[Sel::new(0, 2), Sel::new(4, 6)], 0);
        c.map_through(&[ed(2..4, "")]);
        assert_eq!(c.sels(), &[Sel::new(0, 4)]);
    }

    #[test]
    fn map_through_con_mil_selecciones() {
        let n = 1000;
        let sels: Vec<Sel> = (0..n).map(|i| Sel::caret(i * 3)).collect();
        let mut c = CursorSet::from_sels(&sels, 0);
        let edits: Vec<_> = (0..n).map(|i| ed(i * 3..i * 3, "ab")).collect();
        c.map_through(&edits);
        assert_eq!(c.len(), n);
        for (i, s) in c.sels().iter().enumerate() {
            assert_eq!(*s, Sel::caret(i * 3 + (i + 1) * 2));
        }
        // ediciones desordenadas dan lo mismo
        let mut rev = edits.clone();
        rev.reverse();
        let mut c2 = CursorSet::from_sels(&sels, 0);
        c2.map_through(&rev);
        assert_eq!(c, c2);
    }

    #[test]
    fn integra_con_assist_y_batch() {
        let mut d = Document::new_file();
        d.insert(0, "a\nb\nc").unwrap();
        let c = CursorSet::column(&d, (0, 0), (2, 0));
        assert_eq!(c.len(), 3);
        // selecciones de `column` pueden pegar entre sí: el conjunto ya viene disjunto para assist
        let plan = crate::assist::dup_lines(&d, &c.to_pairs(), crate::assist::Dir::Down);
        plan.apply(&mut d, c.primary_index()).unwrap();
        assert_eq!(d.text(), "a\nb\nc\na\nb\nc"); // assist agrupa líneas contiguas
    }

    #[test]
    fn qa_multibyte_crlf_y_bordes() {
        // multibyte: posiciones en caracteres
        let t = Text::new("ñandú x ñandú");
        let mut c = CursorSet::new(Sel::caret(2));
        assert!(c.add_next_occurrence(&t));
        assert_eq!(c.primary(), Sel::new(0, 5));
        assert!(c.add_next_occurrence(&t));
        assert_eq!(c.primary(), Sel::new(8, 13));
        // cursor al final de la palabra y al final del documento
        assert_eq!(word_at(&t, 5), Some(0..5));
        assert_eq!(word_at(&t, 13), Some(8..13));
        // CRLF: Document normaliza; las columnas no cuentan el \r
        let mut d = Document::new_file();
        d.insert(0, "ab\r\nc\r\nabcd").unwrap();
        let c = CursorSet::column(&d, (0, 1), (2, 3));
        assert_eq!(c.len(), 3);
        for s in c.sels() {
            assert!(s.end() <= d.len_chars());
        }
        // map_through en bordes: inserción en el inicio y fin de una selección
        let mut c = CursorSet::new(Sel::new(3, 5));
        c.map_through(&[ed(3..3, "XX")]);
        assert_eq!(c.primary(), Sel::new(5, 7));
        let mut c = CursorSet::new(Sel::new(3, 5));
        c.map_through(&[ed(5..5, "XX")]);
        assert_eq!(c.primary(), Sel::new(3, 7));
        let mut c = CursorSet::new(Sel::new(5, 3));
        c.map_through(&[ed(0..2, "")]);
        assert_eq!(c.primary(), Sel::new(3, 1));
        // sin ediciones
        let mut c = CursorSet::new(Sel::new(5, 3));
        c.map_through(&[]);
        assert_eq!(c.primary(), Sel::new(5, 3));
    }
}
