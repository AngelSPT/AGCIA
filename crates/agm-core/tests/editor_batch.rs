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

/// QA 134: teclear con varios cursores (lotes de solo inserciones adyacentes) forma un solo paso de deshacer.
#[test]
fn batch_typing_fusiona_inserciones_adyacentes() {
    let mut d = doc("ab cd ef");
    d.batch_typing(&[(2..2, "x".into()), (5..5, "x".into())], (3, 3))
        .unwrap();
    d.batch_typing(&[(3..3, "y".into()), (7..7, "y".into())], (4, 4))
        .unwrap(); // continúa justo tras cada «x»
    assert_eq!(d.text(), "abxy cdxy ef");
    assert_eq!(d.undo_step_edits(), 2);
    // otra posición: no se fusiona
    d.batch_typing(&[(0..0, "z".into()), (1..1, "z".into())], (1, 1))
        .unwrap();
    assert!(d.undo().is_some());
    assert_eq!(d.text(), "abxy cdxy ef");
    assert!(d.undo().is_some());
    assert_eq!(d.text(), "ab cd ef");
    assert!(d.undo().is_none());
    assert!(d.redo().is_some());
    assert_eq!(d.text(), "abxy cdxy ef");
}

/// Story 145 (FR-102): la recarga silenciosa conserva la pila y se deshace como una operación.
#[test]
fn adopt_reload_conserva_pila_y_deshace_como_una_operacion() {
    let mut d = doc("uno\ndos\ntres");
    d.insert(0, "x").unwrap();
    let p = d.prepare_save(SaveOpts::default()).unwrap();
    let ok = WriteOk {
        size: p.bytes.len() as u64,
        sha256: sha(&p.bytes),
    };
    d.mark_saved(&p, &ok).unwrap();
    assert!(!d.dirty);
    let nuevo = doc("xuno\nDOS\ntres");
    assert!(d.adopt_reload(&nuevo));
    assert_eq!(d.text(), "xuno\nDOS\ntres");
    assert!(!d.dirty, "la recarga no ensucia");
    assert_eq!(d.base_sha256, nuevo.base_sha256, "hash base = disco nuevo");
    assert!(d.undo().is_some());
    assert_eq!(d.text(), "xuno\ndos\ntres");
    assert!(d.dirty, "deshacer la recarga ensucia");
    // la pila anterior sigue ahí: el tecleo previo se deshace
    assert!(d.undo().is_some());
    assert_eq!(d.text(), "uno\ndos\ntres");
    d.redo();
    d.redo();
    assert_eq!(d.text(), "xuno\nDOS\ntres");
}

#[test]
fn adopt_reload_no_aplica_con_cambios_locales_ni_solo_lectura() {
    let mut d = doc("abc");
    d.insert(3, "d").unwrap();
    assert!(!d.adopt_reload(&doc("otro")), "sucio: manda la banda");
    assert_eq!(d.text(), "abcd");
    let mut ro = Document::from_bytes(b"hola", true, 1000);
    assert!(!ro.adopt_reload(&doc("otro")));
    let mut d = doc("abc");
    assert!(!d.adopt_reload(&Document::from_bytes(b"x", true, 1000)));
    assert_eq!(d.text(), "abc");
}

#[test]
fn adopt_reload_copia_metadatos_de_disco() {
    let mut d = doc("a\nb\n");
    assert!(d.adopt_reload(&doc("a\r\nb\r\nc")));
    assert_eq!(d.eol, Eol::CrLf);
    assert!(!d.final_newline);
    assert_eq!(d.text(), "a\nb\nc");
}

#[test]
fn adopt_reload_encadenadas_respetan_el_tope() {
    let mut d = doc("0");
    for i in 1..=5200 {
        assert!(d.adopt_reload(&doc(&i.to_string())));
    }
    let mut n = 0;
    while d.undo().is_some() {
        n += 1;
    }
    assert_eq!(n, 5000, "UNDO_MAX");
    assert!(!d.can_undo());
}

fn sha(b: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}
