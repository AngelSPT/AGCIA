//! Ajuste de línea (soft wrap) puro (story 58, FR-43 b; architecture §10.3, R28). El editor es monoespaciado, así que
//! el ajuste se calcula por COLUMNAS (celdas), sin medir texto con GPUI: una línea lógica se parte en filas visuales de
//! a lo sumo `cols` celdas, cortando tras un espacio si cabe y, si la palabra es más larga que la fila, en duro.
//!
//! Ancho de celda: tabulador hasta el siguiente múltiplo de [`TAB`] (relativo al INICIO DE LA FILA, porque cada fila
//! se pinta como un texto aparte), anchos Unicode (CJK/emoji = 2, combinantes = 0) y 1 para el resto.
//! Las posiciones son índices de CARÁCTER dentro de la línea lógica. Una posición que coincide con el inicio de una fila
//! de continuación pertenece a esa fila (columna 0); el final de la línea pertenece a su última fila. Por eso
//! `to_logical(to_visual(p)) == p` para toda posición `p` (propiedad probada con multibyte y ancho mixto).
use std::collections::HashMap;
use std::ops::Range;
use unicode_width::UnicodeWidthChar;

/// Ancho del tabulador al mostrarlo.
pub const TAB: usize = 4;
/// Las líneas de más caracteres que esto no se ajustan (siguen cortadas en una sola fila).
pub const MAX_WRAP_CHARS: usize = 2000;

/// Celdas que ocupa `ch` si empieza en la columna `col` de su fila.
pub fn cell_w(ch: char, col: usize) -> usize {
    if ch == '\t' {
        TAB - col % TAB
    } else {
        ch.width().unwrap_or(1)
    }
}

/// Celdas que ocupan los caracteres `chars` pintados desde el inicio de una fila.
pub fn cells_of(chars: &[char]) -> usize {
    chars.iter().fold(0, |x, ch| x + cell_w(*ch, x))
}

/// Índice (dentro de `chars`) del carácter bajo la columna fraccionaria `cells`, redondeando al borde más cercano.
/// Devuelve `chars.len()` si cae más allá del final.
pub fn char_at_cells(chars: &[char], cells: f32) -> usize {
    let mut x = 0usize;
    for (i, ch) in chars.iter().enumerate() {
        let w = cell_w(*ch, x);
        if cells < x as f32 + w as f32 / 2. {
            return i;
        }
        x += w;
    }
    chars.len()
}

/// Inicios (en caracteres) de las filas de continuación de `text` ajustado a `cols` celdas (vacío = cabe en una fila).
pub fn wrap_line(text: &str, cols: usize) -> Vec<usize> {
    let cols = cols.max(1);
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let (mut row_start, mut x) = (0usize, 0usize);
    // posición (> row_start) donde puede empezar una fila: justo tras un espacio de la fila actual
    let mut last_break: Option<usize> = None;
    let mut i = 0;
    while i < chars.len() {
        let w = cell_w(chars[i], x);
        if x + w > cols && i > row_start {
            let start = last_break.filter(|b| *b > row_start).unwrap_or(i);
            out.push(start);
            row_start = start;
            x = cells_of(&chars[start..i]);
            last_break = None;
            continue; // se vuelve a medir el mismo carácter en la fila nueva
        }
        x += w;
        if chars[i].is_whitespace() {
            last_break = Some(i + 1);
        }
        i += 1;
    }
    out
}

/// ¿Parte ajustado este archivo? Texto (`.md`, `.markdown`, `.txt`) y archivos sin extensión, siempre; el resto (código)
/// solo si la preferencia global `wrap_default_code` lo pide (S91).
pub fn wraps_by_default(path: &str, code_pref: bool) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match name.rsplit_once('.') {
        None | Some(("", _)) => true, // sin extensión (`LICENSE`, `.env`)
        Some((_, ext)) => {
            matches!(ext.to_ascii_lowercase().as_str(), "md" | "markdown" | "txt") || code_pref
        }
    }
}

/// Filas visuales de un texto: para cada línea lógica, cuántas filas ocupa y dónde empieza cada una.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WrapMap {
    cols: usize,
    /// Primera fila visual de cada línea lógica; `first[n]` = total de filas.
    first: Vec<usize>,
    /// Inicios de las filas de continuación de las líneas que ocupan más de una fila.
    brk: HashMap<usize, Vec<usize>>,
}

fn line_breaks(cols: usize, len: usize, text: &dyn Fn() -> String) -> Vec<usize> {
    // ninguna línea de `len` caracteres con `len * TAB <= cols` puede pasar de una fila (celda máxima = TAB): sin leerla
    if len * TAB <= cols || len > MAX_WRAP_CHARS {
        return Vec::new();
    }
    wrap_line(&text(), cols)
}

impl WrapMap {
    /// Mapa de `n` líneas ajustadas a `cols` celdas. `len(i)` = caracteres de la línea `i`; `text(i)` = su texto
    /// (solo se pide para las líneas que podrían no caber).
    pub fn new(
        cols: usize,
        n: usize,
        len: &dyn Fn(usize) -> usize,
        text: &dyn Fn(usize) -> String,
    ) -> Self {
        let cols = cols.max(1);
        let mut first = Vec::with_capacity(n + 1);
        let mut brk = HashMap::new();
        let mut rows = 0;
        for i in 0..n {
            first.push(rows);
            let b = line_breaks(cols, len(i), &|| text(i));
            rows += b.len() + 1;
            if !b.is_empty() {
                brk.insert(i, b);
            }
        }
        first.push(rows);
        WrapMap { cols, first, brk }
    }

    pub fn cols(&self) -> usize {
        self.cols
    }
    /// Líneas lógicas.
    pub fn lines(&self) -> usize {
        self.first.len() - 1
    }
    /// Filas visuales totales.
    pub fn rows(&self) -> usize {
        self.first[self.first.len() - 1]
    }
    pub fn first_row(&self, line: usize) -> usize {
        self.first[line.min(self.lines())]
    }
    pub fn rows_of(&self, line: usize) -> usize {
        self.brk.get(&line).map_or(1, |b| b.len() + 1)
    }

    /// (línea lógica, fila dentro de la línea) de la fila visual `row` (acotada a la última).
    pub fn locate(&self, row: usize) -> (usize, usize) {
        let n = self.lines();
        if n == 0 {
            return (0, 0);
        }
        let row = row.min(self.rows().saturating_sub(1));
        let line = self.first[..n]
            .partition_point(|f| *f <= row)
            .saturating_sub(1);
        (line, row - self.first[line])
    }

    /// Rango de caracteres de la fila `k` de la línea `line` (de `len` caracteres).
    pub fn segment(&self, line: usize, k: usize, len: usize) -> Range<usize> {
        match self.brk.get(&line) {
            None => 0..len,
            Some(b) => {
                let s = if k == 0 {
                    0
                } else {
                    b[(k - 1).min(b.len() - 1)]
                };
                let e = b.get(k).copied().unwrap_or(len);
                s..e.max(s)
            }
        }
    }

    /// Story 92 (FR-74c): cambia el número de líneas lógicas SIN reconstruir el mapa. Con `delta > 0` inserta `delta`
    /// líneas de una fila justo después de `line`; con `delta < 0` quita `-delta` líneas desde `line + 1`. Las líneas
    /// nuevas son provisionales: quien llama debe recalcular con `update_line` las afectadas. Coste O(líneas), sin leer texto.
    pub fn splice_lines(&mut self, line: usize, delta: isize) {
        let n = self.lines();
        if delta == 0 || line >= n {
            return;
        }
        let at = line + 1;
        if delta > 0 {
            let k = delta as usize;
            // las filas de la línea `line` no cambian: las nuevas empiezan donde acababa la anterior (1 fila cada una)
            let base = self.first[at];
            self.first.splice(at..at, (0..k).map(|j| base + j));
            for f in &mut self.first[at + k..] {
                *f += k;
            }
            self.rekey(|l| if l >= at { Some(l + k) } else { Some(l) });
        } else {
            let k = delta.unsigned_abs().min(n - at);
            let (lo, hi) = (at, at + k);
            let rows_removed = self.first[hi] - self.first[lo];
            self.first.drain(lo..hi);
            for f in &mut self.first[lo..] {
                *f -= rows_removed;
            }
            self.rekey(|l| {
                if l < lo {
                    Some(l)
                } else if l < hi {
                    None
                } else {
                    Some(l - k)
                }
            });
        }
    }

    fn rekey(&mut self, f: impl Fn(usize) -> Option<usize>) {
        if self.brk.is_empty() {
            return;
        }
        let old = std::mem::take(&mut self.brk);
        self.brk = old
            .into_iter()
            .filter_map(|(l, b)| f(l).map(|n| (n, b)))
            .collect();
    }

    /// Recalcula solo la línea `line` (la edición no cambió el número de líneas) y desplaza las filas siguientes.
    pub fn update_line(&mut self, line: usize, len: usize, text: &dyn Fn() -> String) {
        if line >= self.lines() {
            return;
        }
        let old = self.rows_of(line);
        let b = line_breaks(self.cols, len, text);
        let new = b.len() + 1;
        if b.is_empty() {
            self.brk.remove(&line);
        } else {
            self.brk.insert(line, b);
        }
        if new != old {
            for f in &mut self.first[line + 1..] {
                *f = (*f + new) - old;
            }
        }
    }

    /// (fila visual, columna en celdas) de la posición `col` (caracteres) de la línea `line` cuyo texto es `text`.
    pub fn to_visual(&self, line: usize, col: usize, text: &str) -> (usize, usize) {
        let k = self
            .brk
            .get(&line)
            .map_or(0, |b| b.partition_point(|s| *s <= col));
        let len = text.chars().count();
        let seg = self.segment(line, k, len);
        let chars: Vec<char> = text
            .chars()
            .skip(seg.start)
            .take(col.min(len).saturating_sub(seg.start))
            .collect();
        (self.first_row(line) + k, cells_of(&chars))
    }

    /// (línea lógica, columna en caracteres) bajo la celda `cells` de la fila visual `row`. En una fila que no es la
    /// última de su línea no pasa del último carácter de la fila (el siguiente pertenece a la fila de abajo).
    pub fn to_logical(&self, row: usize, cells: f32, text: &str) -> (usize, usize) {
        let (line, k) = self.locate(row);
        let all: Vec<char> = text.chars().collect();
        let seg = self.segment(line, k, all.len());
        let idx = char_at_cells(&all[seg.clone()], cells.max(0.));
        let last_row = k + 1 == self.rows_of(line);
        let max = if last_row {
            seg.len()
        } else {
            seg.len().saturating_sub(1)
        };
        (line, seg.start + idx.min(max))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(cols: usize, lines: &[&str]) -> WrapMap {
        WrapMap::new(cols, lines.len(), &|i| lines[i].chars().count(), &|i| {
            lines[i].to_string()
        })
    }

    fn rows_text(text: &str, cols: usize) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        let mut starts = vec![0];
        starts.extend(wrap_line(text, cols));
        starts.push(chars.len());
        starts
            .windows(2)
            .map(|w| chars[w[0]..w[1]].iter().collect())
            .collect()
    }

    #[test]
    fn corta_en_espacio_si_cabe_y_en_duro_si_no() {
        assert_eq!(
            rows_text("hola mundo cruel", 10),
            ["hola ", "mundo ", "cruel"]
        );
        assert_eq!(rows_text("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(rows_text("ab abcdefghij", 6), ["ab ", "abcdef", "ghij"]);
        assert_eq!(rows_text("corto", 80), ["corto"]);
        assert_eq!(rows_text("", 5), [""]);
        // cada fila cabe en `cols` celdas
        for r in rows_text(
            "una línea bastante larga con palabras y     espacios sueltos",
            9,
        ) {
            assert!(cells_of(&r.chars().collect::<Vec<_>>()) <= 9, "{r:?}");
        }
    }

    #[test]
    fn ancho_mixto_cjk_y_tabuladores() {
        // el CJK ocupa 2 celdas: caben 2 por fila de 5 celdas
        assert_eq!(rows_text("日本語日本語", 5), ["日本", "語日", "本語"]);
        assert_eq!(rows_text("a日b日c", 3), ["a日", "b日", "c"]);
        // el tabulador mide hasta el siguiente múltiplo de 4 desde el inicio de la fila
        assert_eq!(rows_text("ab\tcd\tef", 6), ["ab\t", "cd\tef"]);
        // una celda más ancha que la fila no se queda sin avanzar
        assert_eq!(rows_text("日日", 1), ["日", "日"]);
    }

    #[test]
    fn ajuste_por_defecto_segun_extension_y_preferencia() {
        for p in [
            "/a/notas.md",
            "C:\\x\\LEEME.TXT",
            "/a/LICENSE",
            "/a/.env",
            "a.markdown",
        ] {
            assert!(wraps_by_default(p, false), "{p}");
        }
        for p in ["/a/main.rs", "x.json", "run.sh", "/a.b/Dockerfile.dev"] {
            assert!(!wraps_by_default(p, false), "{p}");
            assert!(wraps_by_default(p, true), "{p} con wrap_default_code=true");
        }
        assert!(
            wraps_by_default("/a.d/README", false),
            "el punto de la carpeta no es extensión"
        );
    }

    #[test]
    fn filas_y_localizacion() {
        let m = map(4, &["abcdefgh", "", "xy", "123456789"]);
        assert_eq!(m.lines(), 4);
        assert_eq!(
            (m.rows_of(0), m.rows_of(1), m.rows_of(2), m.rows_of(3)),
            (2, 1, 1, 3)
        );
        assert_eq!(m.rows(), 7);
        assert_eq!(
            (
                m.first_row(0),
                m.first_row(1),
                m.first_row(2),
                m.first_row(3)
            ),
            (0, 2, 3, 4)
        );
        assert_eq!(m.locate(0), (0, 0));
        assert_eq!(m.locate(1), (0, 1));
        assert_eq!(m.locate(2), (1, 0));
        assert_eq!(m.locate(6), (3, 2));
        assert_eq!(m.locate(99), (3, 2));
        assert_eq!(m.segment(3, 2, 9), 8..9);
    }

    #[test]
    fn las_lineas_enormes_no_se_ajustan() {
        let big = "a ".repeat(MAX_WRAP_CHARS);
        let m = map(10, &[big.as_str(), "a b c d e f g h i j k l m n o p"]);
        assert_eq!(m.rows_of(0), 1);
        assert!(m.rows_of(1) > 1);
    }

    /// Story 92 (FR-74c): insertar/quitar líneas con `splice_lines` + `update_line` de las tocadas equivale a reconstruir.
    #[test]
    fn splice_lines_equivale_a_reconstruir() {
        let base = [
            "uno dos tres cuatro cinco seis",
            "corta",
            "otra línea larga para ajustar bien en varias filas",
            "x",
            "última línea bastante larga también para ajustar",
        ];
        let build =
            |l: &[String]| WrapMap::new(8, l.len(), &|i| l[i].chars().count(), &|i| l[i].clone());
        // (primera línea editada, líneas viejas reemplazadas, líneas que quedan en su lugar)
        let casos: [(usize, usize, Vec<&str>); 7] = [
            (0, 1, vec!["uno dos tres", "cuatro cinco seis"]), // Enter en medio de una línea larga
            (1, 1, vec!["co", "rta"]),
            (2, 1, vec!["a b c d e f g h", "", "i j k l m n o p q r s"]), // inserción multilínea
            (4, 1, vec!["fin", "", ""]),
            (1, 3, vec!["fusion de varias lineas en una"]), // borrar saltos
            (0, 5, vec!["z"]),
            (3, 2, vec!["p", "q"]),
        ];
        for (at, viejas, nuevas) in casos {
            let mut lines: Vec<String> = base.iter().map(|s| s.to_string()).collect();
            let mut m = build(&lines);
            let delta = nuevas.len() as isize - viejas as isize;
            lines.splice(at..at + viejas, nuevas.iter().map(|s| s.to_string()));
            m.splice_lines(at, delta);
            assert_eq!(m.lines(), lines.len(), "caso {at} {nuevas:?}");
            for l in at..(at + nuevas.len()).min(lines.len()) {
                let l2 = lines.clone();
                m.update_line(l, l2[l].chars().count(), &|| l2[l].clone());
            }
            assert_eq!(m, build(&lines), "caso {at} {nuevas:?}");
        }
    }

    #[test]
    fn update_line_equivale_a_reconstruir() {
        let mut lines: Vec<String> = [
            "uno dos tres cuatro",
            "corta",
            "otra línea larga para ajustar bien",
            "x",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let build =
            |l: &[String]| WrapMap::new(8, l.len(), &|i| l[i].chars().count(), &|i| l[i].clone());
        let mut m = build(&lines);
        for (i, new) in [
            (1usize, "ahora esta línea es muy larga y se ajusta"),
            (0, "c"),
            (2, ""),
            (3, "a b c d e f g h i j k"),
        ] {
            lines[i] = new.to_string();
            let l = lines.clone();
            m.update_line(i, l[i].chars().count(), &|| l[i].clone());
            assert_eq!(m, build(&lines), "tras editar la línea {i}");
        }
    }

    /// R28: `to_logical(to_visual(p)) == p` para toda posición, con multibyte y ancho mixto, y en todo ancho.
    #[test]
    fn ida_y_vuelta_visual_logico() {
        let lines = [
            "texto normal con varias palabras para ajustar en filas",
            "日本語 mezclado con ascii y áéíóú ñ 😀 emoji y\ttab\totro",
            "\t\tsangrado con tabuladores y mucho texto detrás del tabulador",
            "ççççççççççççççççççççççççççççç",
            "e\u{301}e\u{301}e\u{301} combinantes e\u{301} e\u{301} sueltos",
            "",
            "a",
        ];
        for cols in 1..=40 {
            let m = map(cols, &lines);
            for (l, text) in lines.iter().enumerate() {
                let n = text.chars().count();
                let chars: Vec<char> = text.chars().collect();
                for p in 0..=n {
                    // dentro de un grafema (justo antes de un carácter de ancho 0) la posición comparte celda con la anterior
                    if chars.get(p).is_some_and(|c| cell_w(*c, 0) == 0) {
                        continue;
                    }
                    let (row, x) = m.to_visual(l, p, text);
                    assert_eq!(m.locate(row).0, l, "cols {cols} línea {l} pos {p}");
                    let (l2, p2) = m.to_logical(row, x as f32, text);
                    assert_eq!(
                        (l2, p2),
                        (l, p),
                        "cols {cols} línea {l} pos {p}: fila {row} x {x}"
                    );
                }
            }
        }
    }

    #[test]
    fn clic_a_la_derecha_de_una_fila_no_salta_a_la_siguiente() {
        let m = map(5, &["abc def ghi"]);
        // filas: "abc ", "def ", "ghi"
        let (_, p) = m.to_logical(0, 99., "abc def ghi");
        assert_eq!(p, 3, "último carácter de la fila 0");
        let (_, p) = m.to_logical(2, 99., "abc def ghi");
        assert_eq!(p, 11, "final de la línea en la última fila");
        // clic sobre la segunda mitad de una celda elige el borde derecho
        assert_eq!(m.to_logical(1, 1.6, "abc def ghi"), (0, 6));
    }

    /// Medida (story 66, FR-43 b con 1 MB): `cargo test --release -p agm-core -- --ignored --nocapture bench_wrap_1mb`.
    /// Construye el `WrapMap` de ~1 MB de prosa (líneas de ~120 y ~4000 caracteres) y re-ajusta una línea.
    #[test]
    #[ignore = "medida, no regresion"]
    fn bench_wrap_1mb() {
        let prosa = "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore. ";
        let mut lines: Vec<String> = Vec::new();
        let mut total = 0usize;
        while total < 1_048_576 {
            let l = if lines.len() % 50 == 49 {
                prosa.repeat(40)
            } else {
                format!("{prosa}ñandú {}", lines.len())
            };
            total += l.len() + 1;
            lines.push(l);
        }
        for cols in [100usize, 60] {
            let t = std::time::Instant::now();
            let m = WrapMap::new(cols, lines.len(), &|i| lines[i].chars().count(), &|i| {
                lines[i].clone()
            });
            let t_all = t.elapsed();
            let t2 = std::time::Instant::now();
            let mut m2 = m;
            m2.update_line(10, lines[10].chars().count(), &|| lines[10].clone());
            eprintln!("wrap 1 MB ({} líneas, {} filas) a {cols} cols: construir {:.1} ms; actualizar 1 línea {:.3} ms", lines.len(), m2.rows(), t_all.as_secs_f64() * 1e3, t2.elapsed().as_secs_f64() * 1e3);
        }
    }
}
