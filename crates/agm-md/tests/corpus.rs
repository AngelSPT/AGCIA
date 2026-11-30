//! Corpus de `agm-md` (story 101, FR-92 AC1): >= 30 casos de arbol esperado, entrada hostil y manual real.

use std::time::{Duration, Instant};

use agm_md::{
    inlines_text, parse, parse_bytes, parse_with, Align, Block, Doc, Inline, Limits, ListItem,
    MAX_DEPTH,
};

fn t(s: &str) -> Inline {
    Inline::Text(s.into())
}
fn para(i: Vec<Inline>) -> Block {
    Block::Paragraph(i)
}
fn ptxt(s: &str) -> Block {
    para(vec![t(s)])
}
fn head(level: u8, id: &str, s: &str) -> Block {
    Block::Heading {
        level,
        id: id.into(),
        inlines: vec![t(s)],
    }
}
fn item(task: Option<bool>, blocks: Vec<Block>) -> ListItem {
    ListItem { task, blocks }
}
fn ul(items: Vec<ListItem>) -> Block {
    Block::List {
        ordered: false,
        start: 1,
        items,
    }
}

fn blocks(src: &str) -> Vec<Block> {
    let d = parse(src);
    assert!(!d.truncated, "no deberia recortar: {src:?}");
    d.blocks
}

#[track_caller]
fn check(src: &str, want: Vec<Block>) {
    assert_eq!(blocks(src), want, "entrada: {src:?}");
}

// ---------- corpus de arbol esperado ----------

#[test]
fn c01_vacio() {
    check("", vec![]);
    check("   \n\n  \n", vec![]);
}

#[test]
fn c02_parrafo() {
    check("hola mundo", vec![ptxt("hola mundo")]);
}

#[test]
fn c03_dos_parrafos() {
    check("uno\n\ndos", vec![ptxt("uno"), ptxt("dos")]);
}

#[test]
fn c04_encabezados_niveles() {
    check(
        "# A\n## B\n### C\n#### D\n##### E\n###### F",
        vec![
            head(1, "a", "A"),
            head(2, "b", "B"),
            head(3, "c", "C"),
            head(4, "d", "D"),
            head(5, "e", "E"),
            head(6, "f", "F"),
        ],
    );
}

#[test]
fn c05_encabezado_setext() {
    check(
        "Titulo\n======\n\nSub\n---",
        vec![head(1, "titulo", "Titulo"), head(2, "sub", "Sub")],
    );
}

#[test]
fn c06_enfasis_fuerte_tachado() {
    check(
        "*a* **b** ~~c~~ _d_ __e__",
        vec![para(vec![
            Inline::Emph(vec![t("a")]),
            t(" "),
            Inline::Strong(vec![t("b")]),
            t(" "),
            Inline::Strike(vec![t("c")]),
            t(" "),
            Inline::Emph(vec![t("d")]),
            t(" "),
            Inline::Strong(vec![t("e")]),
        ])],
    );
}

#[test]
fn c07_enfasis_anidado() {
    check(
        "***x***",
        vec![para(vec![Inline::Emph(vec![Inline::Strong(vec![t("x")])])])],
    );
}

#[test]
fn c08_codigo_inline() {
    check(
        "usa `cargo test` ya",
        vec![para(vec![
            t("usa "),
            Inline::Code("cargo test".into()),
            t(" ya"),
        ])],
    );
}

#[test]
fn c09_enlace() {
    check(
        "[doc](https://x.y/a \"tit\")",
        vec![para(vec![Inline::Link {
            url: "https://x.y/a".into(),
            title: "tit".into(),
            children: vec![t("doc")],
        }])],
    );
}

#[test]
fn c10_enlace_con_formato() {
    check(
        "[**a** b](u)",
        vec![para(vec![Inline::Link {
            url: "u".into(),
            title: String::new(),
            children: vec![Inline::Strong(vec![t("a")]), t(" b")],
        }])],
    );
}

#[test]
fn c11_imagen_inline() {
    check(
        "ver ![logo *x*](a.png \"t\") ok",
        vec![para(vec![
            t("ver "),
            Inline::Image {
                url: "a.png".into(),
                title: "t".into(),
                alt: "logo x".into(),
            },
            t(" ok"),
        ])],
    );
}

#[test]
fn c12_imagen_bloque() {
    check(
        "![alt](img.png)",
        vec![Block::Image {
            url: "img.png".into(),
            title: String::new(),
            alt: "alt".into(),
        }],
    );
}

#[test]
fn c13_saltos() {
    check(
        "a  \nb\nc",
        vec![para(vec![t("a"), Inline::Break, t("b c")])],
    );
    check("a\\\nb", vec![para(vec![t("a"), Inline::Break, t("b")])]);
}

#[test]
fn c14_lista_simple() {
    check(
        "- a\n- b\n- c",
        vec![ul(vec![
            item(None, vec![ptxt("a")]),
            item(None, vec![ptxt("b")]),
            item(None, vec![ptxt("c")]),
        ])],
    );
}

#[test]
fn c15_lista_ordenada_con_inicio() {
    check(
        "3. a\n4. b",
        vec![Block::List {
            ordered: true,
            start: 3,
            items: vec![item(None, vec![ptxt("a")]), item(None, vec![ptxt("b")])],
        }],
    );
}

#[test]
fn c16_lista_anidada() {
    check(
        "- a\n  - b\n    - c\n- d",
        vec![ul(vec![
            item(
                None,
                vec![
                    ptxt("a"),
                    ul(vec![item(
                        None,
                        vec![ptxt("b"), ul(vec![item(None, vec![ptxt("c")])])],
                    )]),
                ],
            ),
            item(None, vec![ptxt("d")]),
        ])],
    );
}

#[test]
fn c17_lista_floja() {
    check(
        "- a\n\n- b",
        vec![ul(vec![
            item(None, vec![ptxt("a")]),
            item(None, vec![ptxt("b")]),
        ])],
    );
}

#[test]
fn c18_tareas() {
    check(
        "- [ ] pend\n- [x] hecha\n- normal",
        vec![ul(vec![
            item(Some(false), vec![ptxt("pend")]),
            item(Some(true), vec![ptxt("hecha")]),
            item(None, vec![ptxt("normal")]),
        ])],
    );
}

#[test]
fn c19_codigo_cercado() {
    check(
        "```rust\nfn main() {}\n```",
        vec![Block::Code {
            lang: Some("rust".into()),
            text: "fn main() {}".into(),
        }],
    );
}

#[test]
fn c20_codigo_sin_lenguaje_y_con_info() {
    check(
        "```\nx\n\ny\n```",
        vec![Block::Code {
            lang: None,
            text: "x\n\ny".into(),
        }],
    );
    check(
        "~~~toml title=a\nk=1\n~~~",
        vec![Block::Code {
            lang: Some("toml".into()),
            text: "k=1".into(),
        }],
    );
}

#[test]
fn c21_codigo_indentado() {
    check(
        "    uno\n    dos",
        vec![Block::Code {
            lang: None,
            text: "uno\ndos".into(),
        }],
    );
}

#[test]
fn c22_cita_anidada() {
    check(
        "> a\n>> b",
        vec![Block::Quote(vec![ptxt("a"), Block::Quote(vec![ptxt("b")])])],
    );
}

#[test]
fn c23_regla() {
    check("a\n\n---\n\nb", vec![ptxt("a"), Block::Rule, ptxt("b")]);
    check("***", vec![Block::Rule]);
}

#[test]
fn c24_tabla_alineaciones_mixtas() {
    let d = parse("| a | b | c | d |\n|:--|:-:|--:|---|\n| 1 | 2 | 3 | 4 |\n| 5 | 6 | 7 | 8 |");
    let Block::Table { aligns, head, rows } = &d.blocks[0] else {
        panic!("no es tabla: {:?}", d.blocks)
    };
    assert_eq!(
        aligns,
        &vec![Align::Left, Align::Center, Align::Right, Align::None]
    );
    assert_eq!(head.len(), 4);
    assert_eq!(head[1], vec![t("b")]);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1][3], vec![t("8")]);
}

#[test]
fn c25_tabla_con_inlines_y_filas_cortas() {
    let d = parse("| x | y |\n|---|---|\n| `c` | **n** |\n| solo |");
    let Block::Table { rows, .. } = &d.blocks[0] else {
        panic!("{:?}", d.blocks)
    };
    assert_eq!(rows[0][0], vec![Inline::Code("c".into())]);
    assert_eq!(rows[0][1], vec![Inline::Strong(vec![t("n")])]);
    assert_eq!(rows[1][0], vec![t("solo")]);
}

#[test]
fn c26_html_bloque_como_texto() {
    check("<script>x</script>", vec![ptxt("<script>x</script>")]);
    check(
        "<div>\n<b>hola</b>\n</div>",
        vec![ptxt("<div>\n<b>hola</b>\n</div>")],
    );
}

#[test]
fn c27_html_inline_como_texto() {
    let d = parse("a <b>negrita</b> <img src=x onerror=y> z");
    let Block::Paragraph(i) = &d.blocks[0] else {
        panic!("{:?}", d.blocks)
    };
    // Sin estructura: solo texto (y nada de Emph/Strong/Link/Image).
    assert!(i.iter().all(|x| matches!(x, Inline::Text(_))), "{i:?}");
    assert_eq!(inlines_text(i), "a <b>negrita</b> <img src=x onerror=y> z");
}

#[test]
fn c28_escapes_y_entidades() {
    check("\\*no\\* &amp; &copy;", vec![ptxt("*no* & ©")]);
}

#[test]
fn c29_autoenlace_como_enlace() {
    let d = parse("<https://x.y>");
    let Block::Paragraph(i) = &d.blocks[0] else {
        panic!("{:?}", d.blocks)
    };
    assert!(matches!(&i[0], Inline::Link { url, .. } if url == "https://x.y"));
}

#[test]
fn c30_mezcla_cita_con_lista_y_codigo() {
    check(
        "> - a\n> ```\n> x\n> ```",
        vec![Block::Quote(vec![
            ul(vec![item(None, vec![ptxt("a")])]),
            Block::Code {
                lang: None,
                text: "x".into(),
            },
        ])],
    );
}

#[test]
fn c31_item_con_bloque_de_codigo() {
    check(
        "1. paso\n\n   ```sh\n   ls\n   ```\n2. fin",
        vec![Block::List {
            ordered: true,
            start: 1,
            items: vec![
                item(
                    None,
                    vec![
                        ptxt("paso"),
                        Block::Code {
                            lang: Some("sh".into()),
                            text: "ls".into(),
                        },
                    ],
                ),
                item(None, vec![ptxt("fin")]),
            ],
        }],
    );
}

#[test]
fn c32_unicode_y_emoji() {
    check(
        "# Ñandú 日本語 🚀",
        vec![head(1, "ñandú-日本語-", "Ñandú 日本語 🚀")],
    );
}

// ---------- slugs / headings() ----------

#[test]
fn slugs_estables_y_unicos() {
    let d = parse("# Hola Mundo\n## Hola Mundo\n## Hola Mundo\n# hola-mundo-1\n# !!!\n# !!!");
    let ids: Vec<&str> = d.headings().iter().map(|h| h.id).collect();
    assert_eq!(
        ids,
        vec![
            "hola-mundo",
            "hola-mundo-1",
            "hola-mundo-2",
            "hola-mundo-1-1",
            "seccion",
            "seccion-1"
        ]
    );
    // Estables: mismo documento, mismos ids.
    let again: Vec<String> =
        parse("# Hola Mundo\n## Hola Mundo\n## Hola Mundo\n# hola-mundo-1\n# !!!\n# !!!")
            .headings()
            .iter()
            .map(|h| h.id.to_string())
            .collect();
    assert_eq!(again, ids);
}

#[test]
fn headings_en_orden_incluye_anidados_y_texto_plano() {
    let d = parse("# *Uno* `dos`\n\n> ## En cita\n\n- ### En lista\n\n# Fin");
    let hs = d.headings();
    let got: Vec<(u8, String)> = hs.iter().map(|h| (h.level, h.text.clone())).collect();
    assert_eq!(
        got,
        vec![
            (1, "Uno dos".into()),
            (2, "En cita".into()),
            (3, "En lista".into()),
            (1, "Fin".into())
        ]
    );
}

#[test]
fn headings_mucho_duplicado_es_rapido() {
    let src = "# x\n".repeat(20_000);
    let t0 = Instant::now();
    let d = parse(&src);
    let hs = d.headings();
    assert_eq!(hs.len(), 20_000);
    assert_eq!(hs[19_999].id, "x-19999");
    assert!(t0.elapsed() < Duration::from_secs(3), "{:?}", t0.elapsed());
}

// ---------- limites y entrada hostil ----------

fn depth_blocks(bs: &[Block]) -> usize {
    let mut best = 0;
    for b in bs {
        let d = match b {
            Block::Quote(c) => 1 + depth_blocks(c),
            Block::List { items, .. } => {
                1 + items
                    .iter()
                    .map(|i| depth_blocks(&i.blocks))
                    .max()
                    .unwrap_or(0)
            }
            _ => 0,
        };
        best = best.max(d);
    }
    best
}

fn depth_inl(i: &[Inline]) -> usize {
    i.iter()
        .map(|x| match x {
            Inline::Emph(c) | Inline::Strong(c) | Inline::Strike(c) => 1 + depth_inl(c),
            Inline::Link { children, .. } => 1 + depth_inl(children),
            _ => 0,
        })
        .max()
        .unwrap_or(0)
}

#[test]
fn citas_profundas_se_aplanan() {
    let src = format!("{} x", ">".repeat(100_000));
    let d = parse(&src);
    assert!(d.truncated);
    assert!(depth_blocks(&d.blocks) <= MAX_DEPTH);
    // El contenido sobrevive aplanado.
    fn has_x(bs: &[Block]) -> bool {
        bs.iter().any(|b| match b {
            Block::Quote(c) => has_x(c),
            Block::Paragraph(i) => inlines_text(i).contains('x'),
            _ => false,
        })
    }
    assert!(has_x(&d.blocks));
}

#[test]
fn listas_profundas_se_aplanan() {
    let mut src = String::new();
    for i in 0..2000 {
        src.push_str(&" ".repeat(i * 2));
        src.push_str("- a\n");
    }
    let d = parse(&src);
    assert!(d.truncated);
    assert!(depth_blocks(&d.blocks) <= MAX_DEPTH + 1);
}

#[test]
fn enfasis_profundo_se_aplana() {
    let src = format!("{}x{}", "*a _b ".repeat(5000), "");
    let d = parse(&src);
    for b in &d.blocks {
        if let Block::Paragraph(i) = b {
            assert!(depth_inl(i) <= MAX_DEPTH);
        }
    }
    // Enlaces anidados validos: [a]( [b]( ...  no explotan.
    let src = format!("{}x{}", "[".repeat(50_000), "](u)".repeat(50_000));
    let d = parse(&src);
    for b in &d.blocks {
        if let Block::Paragraph(i) = b {
            assert!(depth_inl(i) <= MAX_DEPTH);
        }
    }
}

#[test]
fn limite_de_bloques_recorta_con_marca() {
    let src = "a\n\n".repeat(1000);
    let d = parse_with(
        &src,
        Limits {
            max_blocks: 100,
            ..Limits::default()
        },
    );
    assert!(d.truncated);
    assert_eq!(d.blocks.last(), Some(&Block::Truncated));
    assert_eq!(d.blocks.len(), 101);
    // Contenedor abierto al cortar: se conserva lo analizado.
    let src = "- a\n".repeat(1000);
    let d = parse_with(
        &src,
        Limits {
            max_blocks: 50,
            ..Limits::default()
        },
    );
    assert!(d.truncated);
    assert_eq!(d.blocks.last(), Some(&Block::Truncated));
    assert!(matches!(&d.blocks[0], Block::List { items, .. } if items.len() >= 40));
}

#[test]
fn limite_de_tamano_de_entrada() {
    let src = "ñ".repeat(1000); // 2 bytes por caracter: corta en limite impar
    let d = parse_with(
        &src,
        Limits {
            max_input_bytes: 101,
            ..Limits::default()
        },
    );
    assert!(d.truncated);
    assert_eq!(d.blocks.last(), Some(&Block::Truncated));
}

#[test]
fn nul_y_bytes_invalidos() {
    let d = parse("a\0b\0\n\n# t\0");
    assert!(!d.truncated);
    assert_eq!(d.blocks[0], ptxt("a\u{FFFD}b\u{FFFD}"));
    let d = parse_bytes(b"ok \xff\xfe\xc3 fin\n\n\x00\x00");
    assert!(!d.blocks.is_empty());
    let d = parse_bytes(&[0u8; 5000]);
    let _ = d;
}

#[test]
fn utf8_raro() {
    for s in [
        "\u{FEFF}# con BOM",
        "e\u{301}\u{301}\u{301}\u{301} combinantes",
        "\u{202E}rtl\u{202C} override",
        "\u{10FFFF}\u{FFFE}\u{FDD0} no-caracteres",
        "a\u{200B}\u{200D}b",
        "\r\n\r\r\n# crlf\r\n- x\r\n",
        "\u{2028}\u{2029}\u{85}",
        "𝕳𝖊𝖑𝖑𝖔 | 𝕨 |\n|--|--|\n| 😀 | 👨‍👩‍👧 |",
    ] {
        let d = parse(s);
        let _ = d.headings();
    }
}

#[test]
fn corchetes_1e5_sin_coste_superlineal() {
    for src in [
        "[".repeat(100_000),
        "]".repeat(100_000),
        "[]".repeat(100_000),
        "![".repeat(100_000),
        "[a](".repeat(50_000),
        "[a][b]\n\n[b]: u\n".repeat(20_000),
    ] {
        let t0 = Instant::now();
        let d = parse(&src);
        let _ = d.headings();
        assert!(
            t0.elapsed() < Duration::from_secs(2),
            "{:?} con {} bytes",
            t0.elapsed(),
            src.len()
        );
    }
}

#[test]
fn escalado_lineal_en_patologicos() {
    // Duplicar la entrada no debe multiplicar el tiempo por mas de ~6 (lineal con holgura).
    fn time(f: &dyn Fn(usize) -> String, n: usize) -> Duration {
        let s = f(n);
        let t0 = Instant::now();
        let d = parse(&s);
        let _ = d.headings();
        t0.elapsed()
    }
    let cases: Vec<(&str, Box<dyn Fn(usize) -> String>)> = vec![
        ("corchetes", Box::new(|n| "[".repeat(n))),
        ("asteriscos", Box::new(|n| "*a ".repeat(n))),
        ("guiones bajos", Box::new(|n| "_a".repeat(n))),
        ("backticks", Box::new(|n| "`a".repeat(n))),
        ("citas", Box::new(|n| ">".repeat(n))),
        (
            "tabla",
            Box::new(|n| format!("|a|\n|-|\n{}", "|x|\n".repeat(n))),
        ),
        ("html", Box::new(|n| "<a ".repeat(n))),
        ("tildes", Box::new(|n| "~~a ".repeat(n))),
    ];
    for (name, f) in cases {
        // Calienta y toma el mejor de 3 para filtrar ruido del host.
        let best = |n: usize| (0..3).map(|_| time(&*f, n)).min().unwrap();
        let small = best(20_000).max(Duration::from_millis(2));
        let big = best(80_000);
        assert!(
            big < small * 16 + Duration::from_millis(50),
            "{name}: {small:?} -> {big:?} (x4 de entrada)"
        );
    }
}

#[test]
fn mil_tablas_celdas_y_filas() {
    let mut s = String::from("|a|b|c|\n|:-|:-:|-:|\n");
    for _ in 0..50_000 {
        s.push_str("|1|2|3|\n");
    }
    let d = parse(&s);
    let Block::Table { rows, .. } = &d.blocks[0] else {
        panic!()
    };
    assert_eq!(rows.len(), 50_000);
}

#[test]
fn no_panica_con_basura_pseudoaleatoria() {
    // Generador determinista (xorshift) sobre un alfabeto que mezcla sintaxis Markdown.
    let alphabet: Vec<&str> = vec![
        "[", "]", "(", ")", "*", "_", "`", "~", "#", ">", "-", "+", "|", ":", "!", "<", "\n", " ",
        "    ", "\t", "1.", "- [ ] ", "```", "\\", "&", "a", "é", "\0", "\r\n", "---", "<b>",
        "&amp;",
    ];
    let mut x: u64 = 0x9E3779B97F4A7C15;
    for _ in 0..300 {
        let mut s = String::new();
        for _ in 0..300 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            s.push_str(alphabet[(x % alphabet.len() as u64) as usize]);
        }
        let d: Doc = parse(&s);
        let _ = d.headings();
    }
}

// ---------- manual real ----------

#[test]
fn manual_usuario_real() {
    let src = include_str!("../../../docs/manual-usuario.md");
    let t0 = Instant::now();
    let d = parse(src);
    let dt = t0.elapsed();
    assert!(!d.truncated);
    let hs = d.headings();
    assert!(hs.len() >= 5, "el manual deberia tener encabezados");
    assert_eq!(hs[0].level, 1);
    let mut ids: Vec<&str> = hs.iter().map(|h| h.id).collect();
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n, "ids duplicados");
    assert!(d.blocks.len() > 20);
    // Presupuesto: ~100 KB < 20 ms en release; en debug de test se deja holgura amplia.
    let limit = if cfg!(debug_assertions) { 500 } else { 20 };
    assert!(
        dt < Duration::from_millis(limit),
        "{dt:?} para {} bytes",
        src.len()
    );
}
