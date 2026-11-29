//! Story 82 (FR-66/68/69, architecture §13.2/§13.4): partes PURAS del gesto Ctrl+clic del terminal, sin GPUI ni E/S.
//! `logical_line` une las filas que el ajuste de línea parte (tope 4), `osc8_span` lee un hipervínculo OSC 8 y
//! `link_gate` decide qué hace el ratón con Ctrl (down/up/move coordinados, R48). `TermView` solo las cablea.
use alacritty_terminal::term::cell::Hyperlink;

/// Filas máximas que une una línea lógica (FR-68).
pub(crate) const MAX_ROWS: usize = 4;

/// Una celda de la rejilla visible, ya reducida a lo que importa al detector.
#[derive(Clone, Debug, Default)]
pub(crate) struct LCell {
    pub ch: char,
    /// `Flags::WRAPLINE`: la fila continúa en la siguiente (casi nunca llega bajo tmux, S196).
    pub wrap: bool,
    /// `WIDE_CHAR_SPACER` / `LEADING_WIDE_CHAR_SPACER`: no es un carácter (se omite).
    pub spacer: bool,
    /// `WIDE_CHAR`: ocupa dos columnas.
    pub wide: bool,
}

/// Línea lógica: caracteres, su celda `(fila, col)` y su ancho (1 o 2), y el índice del carácter bajo el puntero.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Joined {
    pub chars: Vec<char>,
    pub pos: Vec<(usize, usize)>,
    pub width: Vec<u8>,
    pub at: usize,
}

/// Tramo subrayable: `(fila, col inicial, col final exclusiva)`.
pub(crate) type Span = (usize, usize, usize);

fn blank(c: char) -> bool {
    c == ' ' || c == '\0' || c == '\t'
}

/// ¿La fila `r` continúa en la `r + 1`? `WRAPLINE` en su última celda o (S188/S196, la vía principal bajo tmux) su última
/// columna no blanca y la primera de la siguiente también.
fn joins(cell: &dyn Fn(usize, usize) -> LCell, cols: usize, r: usize) -> bool {
    let last = cell(r, cols - 1);
    let first = cell(r + 1, 0);
    last.wrap || (!blank(last.ch) && !last.spacer && !blank(first.ch) && !first.spacer)
}

fn build(
    cell: &dyn Fn(usize, usize) -> LCell,
    cols: usize,
    top: usize,
    bottom: usize,
    row: usize,
    col: usize,
) -> Joined {
    let (mut chars, mut pos, mut width) = (Vec::new(), Vec::new(), Vec::new());
    let mut at = None;
    for r in top..=bottom {
        for c in 0..cols {
            let x = cell(r, c);
            if x.spacer {
                // el puntero sobre la mitad derecha de un carácter ancho cuenta como ese carácter
                if r == row
                    && c == col
                    && !chars.is_empty()
                    && pos.last() == Some(&(r, c.wrapping_sub(1)))
                {
                    at = Some(chars.len() - 1);
                }
                continue;
            }
            if r == row && c == col {
                at = Some(chars.len());
            }
            chars.push(if x.ch == '\0' || x.ch == '\t' {
                ' '
            } else {
                x.ch
            });
            pos.push((r, c));
            width.push(if x.wide { 2 } else { 1 });
        }
    }
    let at = at.unwrap_or(chars.len());
    Joined {
        chars,
        pos,
        width,
        at,
    }
}

/// Línea(s) lógica(s) bajo la celda `(row, col)` de una rejilla de `rows` x `cols` (filas visibles; con scrollback o modo copia
/// `cell` lee `Line(y - display_offset)`). Primero la variante unida (si hubo unión) y luego la de solo la fila: vale la
/// primera que exista (R49: una unión espuria nunca enlaza algo inexistente).
pub(crate) fn logical_line(
    rows: usize,
    cols: usize,
    cell: &dyn Fn(usize, usize) -> LCell,
    row: usize,
    col: usize,
) -> Vec<Joined> {
    if row >= rows || cols == 0 || col >= cols {
        return Vec::new();
    }
    let (mut top, mut bottom) = (row, row);
    while bottom - top + 1 < MAX_ROWS && top > 0 && joins(cell, cols, top - 1) {
        top -= 1;
    }
    while bottom - top + 1 < MAX_ROWS && bottom + 1 < rows && joins(cell, cols, bottom) {
        bottom += 1;
    }
    let single = build(cell, cols, row, row, row, col);
    if top == bottom {
        return vec![single];
    }
    vec![build(cell, cols, top, bottom, row, col), single]
}

/// Tramos `(fila, c0, c1)` de los caracteres `start..end` de una línea lógica (uno por fila tocada).
pub(crate) fn spans_of(j: &Joined, start: usize, end: usize) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    let end = end.min(j.chars.len());
    for i in start..end {
        let (r, c) = j.pos[i];
        let c1 = c + j.width[i] as usize;
        match out.last_mut() {
            Some(last) if last.0 == r => last.2 = c1,
            _ => out.push((r, c, c1)),
        }
    }
    out
}

/// OSC 8 bajo `(row, col)`: URI y tramos de las celdas contiguas con el MISMO `uri` (hasta `MAX_ROWS` filas desde la del puntero).
pub(crate) fn osc8_span(
    rows: usize,
    cols: usize,
    link: &dyn Fn(usize, usize) -> Option<Hyperlink>,
    row: usize,
    col: usize,
) -> Option<(String, Vec<Span>)> {
    if row >= rows || cols == 0 || col >= cols {
        return None;
    }
    let uri = link(row, col)?.uri().to_string();
    let same = |r: usize, c: usize| link(r, c).is_some_and(|h| h.uri() == uri);
    let lo_row = row.saturating_sub(MAX_ROWS - 1);
    let hi_row = (row + MAX_ROWS - 1).min(rows - 1);
    let (mut a, mut b) = ((row, col), (row, col));
    loop {
        let prev = if a.1 > 0 {
            Some((a.0, a.1 - 1))
        } else if a.0 > lo_row {
            Some((a.0 - 1, cols - 1))
        } else {
            None
        };
        match prev {
            Some((r, c)) if same(r, c) => a = (r, c),
            _ => break,
        }
    }
    loop {
        let next = if b.1 + 1 < cols {
            Some((b.0, b.1 + 1))
        } else if b.0 < hi_row {
            Some((b.0 + 1, 0))
        } else {
            None
        };
        match next {
            Some((r, c)) if same(r, c) => b = (r, c),
            _ => break,
        }
    }
    let mut spans: Vec<Span> = Vec::new();
    for r in a.0..=b.0 {
        let c0 = if r == a.0 { a.1 } else { 0 };
        let c1 = if r == b.0 { b.1 + 1 } else { cols };
        spans.push((r, c0, c1));
    }
    Some((uri, spans))
}

/// Evento de ratón visto por la decisión del gesto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LinkEv {
    /// Botón izquierdo pulsado; `ctrl` = Ctrl SIN Mayús ni Alt.
    Down {
        ctrl: bool,
    },
    Up,
    Move {
        ctrl: bool,
        pressed: bool,
    },
}

/// Decisión del gesto (S195, R48). `link_down`: hay una pulsación consumida en curso. Devuelve `(consumir, link_down_nuevo)`:
/// consumir = NO se envía informe de ratón ni se inicia selección. La decisión del «up» sale de `link_down`, no del Ctrl
/// actual: un down consumido consume su up (nunca queda un up huérfano) y un down enviado a tmux envía su up aunque entre
/// tanto se pulsara Ctrl.
pub(crate) fn link_gate(link_down: bool, ev: LinkEv) -> (bool, bool) {
    match ev {
        LinkEv::Down { ctrl } => (ctrl, ctrl),
        LinkEv::Up => (link_down, false),
        // sin botón con Ctrl: solo hover (sin `mouse_report(2)`); con nuestra pulsación en curso (Ctrl+arrastre): nada
        LinkEv::Move { ctrl, pressed } => (link_down || (ctrl && !pressed), link_down),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::term_view::{sep_gate, MouseEv};

    /// Rejilla de prueba: cada fila es un `&str` de exactamente `cols` columnas; `wrap` marca filas con `WRAPLINE`.
    fn grid<'a>(rows: &'a [&'a str], wrap: &'a [usize]) -> impl Fn(usize, usize) -> LCell + 'a {
        move |r, c| {
            let ch = rows[r].chars().nth(c).unwrap_or(' ');
            let last = c + 1 == rows[r].chars().count();
            LCell {
                ch,
                wrap: last && wrap.contains(&r),
                spacer: ch == '\u{1}',
                wide: ch as u32 > 0x2e80,
            }
        }
    }
    fn text(j: &Joined) -> String {
        j.chars.iter().collect()
    }

    #[test]
    fn una_fila_sin_union_da_una_sola_variante() {
        let g = ["ver src/a.rs ahora ", "otra linea hola.. "];
        let v = logical_line(2, 19, &grid(&g, &[]), 0, 6);
        assert_eq!(v.len(), 1);
        assert_eq!(text(&v[0]), "ver src/a.rs ahora ");
        assert_eq!(v[0].at, 6);
    }

    #[test]
    fn wraplines_une_arriba_y_abajo_y_da_dos_variantes() {
        let g = ["vea /home/a/b/c ", "/dir/archivo.rs ", "fin             "];
        // la fila 0 y la 1 con WRAPLINE
        let v = logical_line(3, 16, &grid(&g, &[0]), 1, 3);
        assert_eq!(v.len(), 2);
        assert_eq!(text(&v[0]), "vea /home/a/b/c /dir/archivo.rs ");
        assert_eq!(v[0].pos[16], (1, 0));
        assert_eq!(v[0].at, 19, "índice del puntero dentro de la línea unida");
        assert_eq!(text(&v[1]), "/dir/archivo.rs ", "variante de solo la fila");
        assert_eq!(v[1].at, 3);
    }

    #[test]
    fn ultima_columna_no_blanca_une_aunque_no_haya_wrapline() {
        // bajo tmux no llega WRAPLINE (S196): la última columna no blanca y la primera de la siguiente
        let g = ["x /home/a/b/ca", "rpeta/archivo.rs"];
        let v = logical_line(2, 14, &grid(&g, &[]), 0, 4);
        assert_eq!(v.len(), 2);
        assert!(text(&v[0]).starts_with("x /home/a/b/ca"));
    }

    #[test]
    fn dos_rutas_en_filas_contiguas_sin_ultima_columna_no_se_unen() {
        let g = ["/home/a/uno.rs   ", "/home/a/dos.rs   "];
        assert_eq!(logical_line(2, 17, &grid(&g, &[]), 0, 3).len(), 1);
        assert_eq!(logical_line(2, 17, &grid(&g, &[]), 1, 3).len(), 1);
    }

    #[test]
    fn cajas_de_tui_se_unen_pero_queda_la_variante_de_solo_la_fila() {
        // el borde derecho `│` en la última columna y el izquierdo en la primera: unión espuria (R49) con variante simple
        let g = ["│ src/a.rs     │", "│ src/b.rs     │", "│ src/c.rs     │"];
        let v = logical_line(3, 16, &grid(&g, &[]), 1, 4);
        assert_eq!(v.len(), 2);
        assert_eq!(text(&v[1]), "│ src/b.rs     │");
        assert!(
            text(&v[0]).contains("││"),
            "la unión espuria existe, pero la simple va después"
        );
    }

    #[test]
    fn tope_de_cuatro_filas() {
        let g = [
            "aaaaaaaa", "bbbbbbbb", "cccccccc", "dddddddd", "eeeeeeee", "ffffffff",
        ];
        let v = logical_line(6, 8, &grid(&g, &[]), 3, 2);
        assert_eq!(v[0].chars.len(), 4 * 8);
        let rows: std::collections::BTreeSet<usize> = v[0].pos.iter().map(|p| p.0).collect();
        assert_eq!(rows.len(), 4);
        assert!(rows.contains(&3));
        let v = logical_line(6, 8, &grid(&g, &[]), 0, 0);
        assert_eq!(v[0].pos.last().unwrap().0, 3, "hacia abajo también tope 4");
    }

    #[test]
    fn caracteres_anchos_omiten_su_espaciador_y_ocupan_dos_columnas() {
        // `漢` (ancho) + espaciador `\u{1}`
        let g = ["a漢\u{1}b/x.rs "];
        let c = grid(&g, &[]);
        let v = logical_line(1, 10, &c, 0, 3);
        assert_eq!(text(&v[0]), "a漢b/x.rs ");
        assert_eq!(v[0].width, vec![1, 2, 1, 1, 1, 1, 1, 1, 1]);
        assert_eq!(v[0].pos[2], (0, 3), "b está en la columna 3");
        assert_eq!(spans_of(&v[0], 1, 3), vec![(0, 1, 4)]);
        // el puntero sobre el espaciador (columna 2) cuenta como el carácter ancho
        let v = logical_line(1, 10, &c, 0, 2);
        assert_eq!(v[0].at, 1);
    }

    #[test]
    fn spans_de_una_ruta_partida_son_dos_tramos() {
        let g = ["vea /home/a/b/c ", "/dir/archivo.rs "];
        let v = logical_line(2, 16, &grid(&g, &[0]), 1, 3);
        let j = &v[0];
        let start = 4;
        let end = text(j).find(".rs").unwrap() + 3;
        assert_eq!(spans_of(j, start, end), vec![(0, 4, 16), (1, 0, 15)]);
    }

    #[test]
    fn fuera_de_rejilla_no_hay_linea() {
        let g = ["abc"];
        assert!(logical_line(1, 3, &grid(&g, &[]), 1, 0).is_empty());
        assert!(logical_line(1, 3, &grid(&g, &[]), 0, 3).is_empty());
        assert!(logical_line(1, 0, &grid(&g, &[]), 0, 0).is_empty());
    }

    fn hl(uri: &str) -> Hyperlink {
        Hyperlink::new(None::<String>, uri.to_string())
    }

    #[test]
    fn osc8_toma_las_celdas_contiguas_con_el_mismo_uri() {
        // fila de 10 columnas: celdas 2..=5 con el enlace A, 6..=7 con B
        let link = |r: usize, c: usize| -> Option<Hyperlink> {
            assert_eq!(r, 0);
            match c {
                2..=5 => Some(hl("https://a.example/x")),
                6..=7 => Some(hl("https://b.example/y")),
                _ => None,
            }
        };
        let (u, s) = osc8_span(1, 10, &link, 0, 4).unwrap();
        assert_eq!(u, "https://a.example/x");
        assert_eq!(s, vec![(0, 2, 6)]);
        let (u, s) = osc8_span(1, 10, &link, 0, 6).unwrap();
        assert_eq!((u.as_str(), s), ("https://b.example/y", vec![(0, 6, 8)]));
        assert!(osc8_span(1, 10, &link, 0, 0).is_none());
    }

    #[test]
    fn osc8_cruza_filas_con_el_mismo_uri() {
        let link = |r: usize, c: usize| -> Option<Hyperlink> {
            ((r == 0 && c >= 6) || (r == 1 && c < 3)).then(|| hl("https://a.example/largo"))
        };
        let (_, s) = osc8_span(2, 10, &link, 1, 1).unwrap();
        assert_eq!(s, vec![(0, 6, 10), (1, 0, 3)]);
    }

    #[test]
    fn tabla_de_transiciones_de_link_gate() {
        use LinkEv::*;
        // (link_down, evento) -> (consumir, link_down nuevo)
        let t = [
            (false, Down { ctrl: true }, (true, true)),
            (false, Down { ctrl: false }, (false, false)),
            (true, Down { ctrl: false }, (false, false)),
            (true, Up, (true, false)),
            (false, Up, (false, false)),
            (
                false,
                Move {
                    ctrl: true,
                    pressed: false,
                },
                (true, false),
            ),
            (
                false,
                Move {
                    ctrl: false,
                    pressed: false,
                },
                (false, false),
            ),
            (
                false,
                Move {
                    ctrl: true,
                    pressed: true,
                },
                (false, false),
            ),
            (
                false,
                Move {
                    ctrl: false,
                    pressed: true,
                },
                (false, false),
            ),
            (
                true,
                Move {
                    ctrl: true,
                    pressed: true,
                },
                (true, true),
            ),
            (
                true,
                Move {
                    ctrl: false,
                    pressed: true,
                },
                (true, true),
            ),
            (
                true,
                Move {
                    ctrl: true,
                    pressed: false,
                },
                (true, true),
            ),
        ];
        for (ld, ev, want) in t {
            assert_eq!(link_gate(ld, ev), want, "link_down={ld} {ev:?}");
        }
    }

    /// Reproduce la composición de los manejadores de `TermView` (`sep_gate` + `link_gate`) y cuenta los informes a la PTY.
    struct Sim {
        down_here: bool,
        link_down: bool,
        reports: Vec<&'static str>,
    }
    impl Sim {
        fn down(&mut self, ctrl: bool) {
            let (sup, flag) = sep_gate(false, self.down_here, MouseEv::Down);
            self.down_here = flag;
            if sup {
                return;
            }
            let (consume, ld) = link_gate(self.link_down, LinkEv::Down { ctrl });
            self.link_down = ld;
            if consume {
                self.down_here = false; // el clic no empezó «aquí» para tmux: su up y sus movimientos se suprimen
                return;
            }
            self.reports.push("down");
        }
        fn mv(&mut self, ctrl: bool, pressed: bool) {
            let (sup, flag) = sep_gate(false, self.down_here, MouseEv::Move { pressed });
            self.down_here = flag;
            if sup {
                return;
            }
            let (consume, _) = link_gate(self.link_down, LinkEv::Move { ctrl, pressed });
            if !consume {
                self.reports.push("move");
            }
        }
        fn up(&mut self) {
            let (consume, ld) = link_gate(self.link_down, LinkEv::Up);
            self.link_down = ld;
            let (sup, flag) = sep_gate(false, self.down_here, MouseEv::Up);
            self.down_here = flag;
            if consume || sup {
                return;
            }
            self.reports.push("up");
        }
    }

    #[test]
    fn ctrl_clic_no_envia_down_up_ni_move() {
        let mut s = Sim {
            down_here: false,
            link_down: false,
            reports: vec![],
        };
        s.mv(true, false); // hover con Ctrl
        s.down(true);
        s.mv(true, true); // Ctrl+arrastre
        s.mv(false, true); // se soltó Ctrl a mitad del arrastre
        s.up();
        assert!(s.reports.is_empty(), "{:?}", s.reports);
        assert!(!s.link_down && !s.down_here);
    }

    #[test]
    fn ctrl_se_suelta_o_se_pulsa_entre_down_y_up_mantiene_el_par() {
        // down con Ctrl, up sin Ctrl: el up se consume igual
        let mut s = Sim {
            down_here: false,
            link_down: false,
            reports: vec![],
        };
        s.down(true);
        s.up();
        assert!(s.reports.is_empty());
        // down SIN Ctrl, Ctrl pulsado antes del up: el par completo llega a tmux
        let mut s = Sim {
            down_here: false,
            link_down: false,
            reports: vec![],
        };
        s.down(false);
        s.mv(true, true);
        s.up();
        assert_eq!(s.reports, vec!["down", "move", "up"]);
    }

    #[test]
    fn clic_normal_arrastre_y_movimiento_sin_ctrl_van_a_tmux() {
        let mut s = Sim {
            down_here: false,
            link_down: false,
            reports: vec![],
        };
        s.mv(false, false);
        s.down(false);
        s.mv(false, true);
        s.up();
        assert_eq!(s.reports, vec!["move", "down", "move", "up"]);
    }

    /// Story 83 (FR-70 AC3): coste de la detección por evento de ratón (sin FS) sobre una fila de 500 columnas y sobre 4 filas
    /// unidas (2 000 celdas). Mide `logical_line` + `detect` + `spans_of` en cada columna de la fila bajo el puntero (peor caso
    /// incluido) y exige < 1 ms de media y de p99 en release (el máximo se informa: depende del planificador del host). `cargo test --release -p agm-ui s83_ -- --ignored --nocapture`.
    #[test]
    #[ignore = "medición de rendimiento (story 83); ejecutar en release"]
    fn s83_coste_de_deteccion_en_500_columnas_y_4_filas_unidas() {
        const COLS: usize = 500;
        // Fila de 500 columnas con rutas con sufijo, URL, texto y ruido; el último carácter es no blanco (une con la siguiente).
        let unit = "ver src/componentes/vista/archivo_largo.rs:123:45 y /home/angel/PROYECTOS/gestor/crates/agm-ui/src/term_view.rs (línea 9) https://example.com/a/b?c=1&d=2 \\wsl.localhost\\Ubuntu\\home\\x\\a.rs `a b/c.rs` ";
        let mut row = String::new();
        while row.chars().count() < COLS - 1 {
            row.push_str(unit);
        }
        let row: String = row
            .chars()
            .take(COLS - 1)
            .chain(std::iter::once('x'))
            .collect();
        // Rejilla precalculada (acceso O(1) a la celda, como `Grid` de alacritty): el cierre `grid` de los otros tests es O(columna).
        let cells: Vec<Vec<char>> = (0..4).map(|_| row.chars().collect()).collect();
        let g = |r: usize, c: usize| LCell {
            ch: cells[r][c],
            wrap: false,
            spacer: false,
            wide: false,
        };
        let medir = |nrows: usize, fila: usize| -> (f64, f64, f64, usize) {
            let (mut tot, mut n, mut chars) = (0f64, 0usize, 0usize);
            let mut v: Vec<f64> = Vec::new();
            for _rep in 0..20 {
                for col in 0..COLS {
                    let t = std::time::Instant::now();
                    let js = logical_line(nrows, COLS, &g, fila, col);
                    let mut hits = 0usize;
                    for j in &js {
                        chars = chars.max(j.chars.len());
                        if let Some(c) = agm_core::termlink::detect(&j.chars, j.at) {
                            hits += spans_of(j, c.start, c.end).len();
                        }
                    }
                    std::hint::black_box(hits);
                    let us = t.elapsed().as_secs_f64() * 1e6;
                    tot += us;
                    v.push(us);
                    n += 1;
                }
            }
            v.sort_by(|a, b| a.partial_cmp(b).unwrap());
            (tot / n as f64, v[n * 99 / 100], v[n - 1], chars)
        };
        let (m1, p1, x1, c1) = medir(1, 0);
        let (m4, p4, x4, c4) = medir(4, 1);
        eprintln!("s83 deteccion 1 fila x 500 cols: media {m1:.1} us, p99 {p1:.1} us, max {x1:.1} us ({c1} car.)");
        eprintln!("s83 deteccion 4 filas unidas x 500 cols: media {m4:.1} us, p99 {p4:.1} us, max {x4:.1} us ({c4} car.)");
        assert_eq!(c4, 4 * COLS, "las 4 filas deben unirse");
        if !cfg!(debug_assertions) {
            assert!(m1 < 1000.0 && m4 < 1000.0, "media >= 1 ms");
            assert!(p1 < 1000.0 && p4 < 1000.0, "p99 >= 1 ms");
        }
    }
}
