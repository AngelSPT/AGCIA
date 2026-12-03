//! Story 143 (FR-99, S317): `Doc::block_lines` = linea de fuente (0-based) de cada bloque de nivel 1.

use agm_md::{parse, parse_bytes, parse_with, Block, Limits};

#[test]
fn encabezados_tablas_y_codigo() {
    let src = "# Titulo\n\nparrafo uno\nsigue\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```rust\nfn x() {}\n\n```\n\n## Otro\n\n- a\n- b\n\n> cita\n\n---\n\n    indentado\n";
    let d = parse(src);
    assert_eq!(d.block_lines.len(), d.blocks.len());
    let kinds: Vec<(&str, usize)> = d
        .blocks
        .iter()
        .zip(&d.block_lines)
        .map(|(b, l)| {
            let k = match b {
                Block::Heading { .. } => "h",
                Block::Paragraph(_) => "p",
                Block::Table { .. } => "t",
                Block::Code { .. } => "c",
                Block::List { .. } => "l",
                Block::Quote(_) => "q",
                Block::Rule => "r",
                _ => "?",
            };
            (k, *l)
        })
        .collect();
    assert_eq!(
        kinds,
        vec![
            ("h", 0),
            ("p", 2),
            ("t", 5),
            ("c", 9),
            ("h", 14),
            ("l", 16),
            ("q", 19),
            ("r", 21),
            ("c", 23)
        ]
    );
}

#[test]
fn vacio_y_hostil() {
    assert!(parse("").block_lines.is_empty());
    assert!(parse("\n\n\n").block_lines.is_empty());
    for src in [
        "\0\0",
        "<div>\n</div>",
        "> > > x",
        "\u{FEFF}# a",
        "```\nsin cerrar",
    ] {
        let d = parse(src);
        assert_eq!(d.block_lines.len(), d.blocks.len(), "{src:?}");
    }
    let d = parse_bytes(&[0xff, 0xfe, b'\n', b'#', b' ', b'x']);
    assert_eq!(d.block_lines.len(), d.blocks.len());
    let d = parse_with(
        "a\n\nb\n\nc\n\nd\n",
        Limits {
            max_blocks: 2,
            ..Limits::default()
        },
    );
    assert_eq!(d.block_lines.len(), d.blocks.len());
    assert!(matches!(d.blocks.last(), Some(Block::Truncated)));
    assert!(d.block_lines.windows(2).all(|w| w[0] <= w[1]));
}

#[test]
fn html_y_crlf() {
    let d = parse("a\r\n\r\n<div>x</div>\r\n\r\n# h\r\n");
    assert_eq!(d.block_lines, vec![0, 2, 4]);
}
