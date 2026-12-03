//! QA 143: casos adicionales de `block_lines`.
use agm_md::{parse, parse_with, Limits};

#[test]
fn front_matter_y_bom() {
    let d = parse("---\ntitle: x\n---\n\n# H\n");
    assert_eq!(d.block_lines.len(), d.blocks.len());
    assert_eq!(*d.block_lines.last().unwrap(), 4);
    let d = parse("\u{FEFF}# a\n\ntexto\n");
    assert_eq!(d.block_lines, vec![0, 2]);
}

#[test]
fn listas_anidadas_y_codigo_con_blancos() {
    let d = parse("- a\n  - b\n    - c\n- d\n\ntexto\n\n```\nx\n\n\ny\n```\n\n| a |\n|---|\n| 1 |\n\n<div>\nx\n\ny\n</div>\n\nfin\n");
    assert_eq!(d.block_lines, vec![0, 5, 7, 14, 18, 21, 22, 24]);
}

#[test]
fn crlf_multilinea() {
    let d = parse("# a\r\n\r\n```\r\nx\r\n\r\ny\r\n```\r\n\r\n- a\r\n- b\r\n\r\nfin\r\n");
    assert_eq!(d.block_lines, vec![0, 2, 8, 11]);
}

#[test]
fn recortado_y_monotono() {
    let src: String = (0..50).map(|i| format!("p{i}\n\n")).collect();
    let d = parse_with(
        &src,
        Limits {
            max_blocks: 5,
            ..Limits::default()
        },
    );
    assert_eq!(d.block_lines.len(), d.blocks.len());
    assert!(d.block_lines.windows(2).all(|w| w[0] <= w[1]));
    let d = parse_with(
        &src,
        Limits {
            max_input_bytes: 30,
            ..Limits::default()
        },
    );
    assert_eq!(d.block_lines.len(), d.blocks.len());
    assert!(d.block_lines.windows(2).all(|w| w[0] <= w[1]));
    let d = parse_with(
        &src,
        Limits {
            max_depth: 1,
            ..Limits::default()
        },
    );
    assert_eq!(d.block_lines.len(), d.blocks.len());
}
