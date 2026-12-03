//! Story 144 (FR-99): correspondencia línea de fuente <-> bloque de primer nivel para sincronizar el desplazamiento.
use agm_md::parse;

#[test]
fn bloque_de_una_linea_y_linea_de_un_bloque() {
    let d = parse("# T\n\npárrafo\nsigue\n\n- a\n- b\n");
    assert_eq!(d.block_lines, vec![0, 2, 5]);
    assert_eq!(d.block_at_line(0), 0);
    assert_eq!(d.block_at_line(1), 0);
    assert_eq!(d.block_at_line(2), 1);
    assert_eq!(d.block_at_line(4), 1);
    assert_eq!(d.block_at_line(6), 2);
    assert_eq!(d.block_at_line(999), 2);
    assert_eq!(d.line_of_block(1), Some(2));
    assert_eq!(d.line_of_block(3), None);
}

#[test]
fn sin_bloques_es_cero() {
    let d = parse("");
    assert_eq!(d.block_at_line(5), 0);
    assert_eq!(d.line_of_block(0), None);
}

#[test]
fn ida_y_vuelta_es_estable() {
    let d = parse("# a\n\n```rs\nx\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\ntexto\n");
    for b in 0..d.block_lines.len() {
        let l = d.line_of_block(b).unwrap();
        assert_eq!(d.block_at_line(l), b);
    }
}
