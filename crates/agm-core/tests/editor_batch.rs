//! Story 127 (FR-95/100/101/102, S308, R89): deshacer agrupado (`batch`) y reemplazo externo (`adopt_external`).
use agm_core::editor::*;

fn doc(s: &str) -> Document {
    Document::from_bytes(s.as_bytes(), false, s.len() as u64)
}

#[test]
fn batch_300_ediciones_un_undo_un_redo() {
    let base: String = (0..300).map(|i| format!("l{i}\n")).collect();
    let mut d = doc(&base);
    let t0 = d.text();
    let mut edits = vec![];
    let mut p = 0;
    for i in 0..300 {
        let len = format!("l{i}").chars().count();
        edits.push((p..p + len, format!("L{i}")));
        p += len + 1;
    }
    let r0 = d.revision();
    d.batch(&edits, (0, 0)).unwrap();
    assert_eq!(d.revision(), r0 + 1);
    let t1 = d.text();
    assert!(t1.starts_with("L0\nL1\n") && t1.contains("L299"));
    assert!(d.undo().is_some());
    assert_eq!(d.text(), t0);
    assert!(!d.can_undo());
    assert_eq!(d.redo(), Some((0, 0)));
    assert_eq!(d.text(), t1);
}

#[test]
fn batch_inserciones_y_longitudes_distintas() {
    let mut d = doc("abcdef");
    d.batch(
        &[
            (4..6, "".into()),
            (0..0, "XX".into()),
            (2..3, "yyyy".into()),
        ],
        (2, 2),
    )
    .unwrap();
    assert_eq!(d.text(), "XXabyyyyd");
    d.undo();
    assert_eq!(d.text(), "abcdef");
    d.redo();
    assert_eq!(d.text(), "XXabyyyyd");
}

#[test]
fn batch_invalido_no_cambia_nada() {
    let mut d = doc("hola mundo");
    let r = d.revision();
    assert!(d
        .batch(&[(0..5, "a".into()), (3..6, "b".into())], (0, 0))
        .is_err());
    assert!(d.batch(&[(2..99, "a".into())], (0, 0)).is_err());
    assert_eq!(d.text(), "hola mundo");
    assert_eq!(d.revision(), r);
    assert!(!d.can_undo() && !d.dirty);
}

#[test]
fn batch_vacio_es_noop_y_corta_el_agrupado() {
    let mut d = doc("");
    d.insert(0, "a").unwrap();
    d.batch(&[], (0, 0)).unwrap();
    d.batch(&[(1..1, "b".into())], (2, 2)).unwrap();
    d.insert(2, "c").unwrap(); // no se fusiona con el lote
    d.undo();
    assert_eq!(d.text(), "ab");
    d.undo();
    assert_eq!(d.text(), "a");
}

#[test]
fn adopt_external_deshacible_y_sucio_al_deshacer() {
    let mut d = doc("uno\ndos\ntres");
    assert!(!d.dirty);
    d.adopt_external("uno\nDOS!\ntres").unwrap();
    assert_eq!(d.text(), "uno\nDOS!\ntres");
    assert!(!d.dirty, "adoptar no ensucia");
    assert!(d.undo().is_some());
    assert_eq!(d.text(), "uno\ndos\ntres");
    assert!(d.dirty, "R11: deshacer deja sucio");
    d.redo();
    assert_eq!(d.text(), "uno\nDOS!\ntres");
}

#[test]
fn adopt_external_conserva_suciedad_y_barrera() {
    let mut d = doc("abc");
    d.insert(3, "d").unwrap();
    assert!(d.dirty);
    d.adopt_external("abcdX").unwrap();
    assert!(d.dirty);
    d.insert(5, "Y").unwrap(); // tecleo posterior no se fusiona con la adopción
    d.undo();
    assert_eq!(d.text(), "abcdX");
    d.undo();
    assert_eq!(d.text(), "abcd");
    d.undo();
    assert_eq!(d.text(), "abc");
    d.adopt_external("abc").unwrap(); // igual: sin cambios
    assert!(!d.can_undo());
}

#[test]
fn adopt_external_en_solo_lectura_falla() {
    let mut d = Document::from_bytes(b"hola", true, 1000);
    assert!(d.read_only.is_some());
    assert!(d.adopt_external("otro").is_err());
}
