//! Story 33 (FR-17, R11, S37): núcleo del editor. Ida y vuelta byte a byte por codificación/EOL, ediciones mínimas,
//! solo lectura, conflicto, escritura atómica, permisos y (con el helper real) el camino WSL `0x0B WriteFile`.
use agm_core::editor::*;
use agm_core::tree::{HelperPool, Root};
use sha2::{Digest, Sha256};
use std::path::Path;

fn sha(d: &[u8]) -> String {
    Sha256::digest(d)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn utf16(s: &str, le: bool, bom: bool) -> Vec<u8> {
    let mut v: Vec<u8> = vec![];
    let units: Vec<u16> = bom
        .then_some(0xFEFFu16)
        .into_iter()
        .chain(s.encode_utf16())
        .collect();
    for u in units {
        v.extend(if le { u.to_le_bytes() } else { u.to_be_bytes() });
    }
    v
}
fn leftovers(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains(".agm-"))
        .collect()
}
fn doc(b: &[u8]) -> Document {
    Document::from_bytes(b, false, b.len() as u64)
}
/// Pool sin helper (las rutas locales no lo usan; si lo usaran, el test fallaría).
fn no_pool() -> std::sync::Arc<HelperPool> {
    HelperPool::with_spawner(Box::new(|_| {
        Err(agm_core::helper_client::HelperError::NoHello)
    }))
}
fn local(p: &Path) -> Root {
    Root::Local {
        path: p.to_string_lossy().into(),
    }
}

/// Casos de ida y vuelta: (nombre, bytes, codificación esperada).
fn matrix() -> Vec<(&'static str, Vec<u8>, Encoding)> {
    let win1252_all: Vec<u8> = (0x20u8..=0xFF).chain(*b"\n").collect(); // incluye 0x81, 0x8D, 0x8F, 0x90, 0x9D
    vec![
        ("utf8 lf", b"uno\ndos\ntres\n".to_vec(), Encoding::Utf8),
        ("utf8 sin salto final", b"uno\ndos".to_vec(), Encoding::Utf8),
        ("utf8 vacio", vec![], Encoding::Utf8),
        ("utf8 solo salto", b"\n".to_vec(), Encoding::Utf8),
        (
            "utf8 lineas en blanco finales",
            b"a\n\n\n".to_vec(),
            Encoding::Utf8,
        ),
        (
            "utf8 crlf",
            b"uno\r\ndos\r\ntres\r\n".to_vec(),
            Encoding::Utf8,
        ),
        (
            "utf8 crlf sin salto final",
            b"uno\r\ndos".to_vec(),
            Encoding::Utf8,
        ),
        ("utf8 cr", b"uno\rdos\rtres\r".to_vec(), Encoding::Utf8),
        (
            "utf8 acentos y emoji",
            "ñandú 日本 😀\nfin\n".as_bytes().to_vec(),
            Encoding::Utf8,
        ),
        (
            "utf8 bom lf",
            [&[0xEF, 0xBB, 0xBF][..], b"hola\nmundo\n"].concat(),
            Encoding::Utf8Bom,
        ),
        (
            "utf8 bom crlf sin salto final",
            [&[0xEF, 0xBB, 0xBF][..], "áé\r\nx".as_bytes()].concat(),
            Encoding::Utf8Bom,
        ),
        ("utf8 solo bom", vec![0xEF, 0xBB, 0xBF], Encoding::Utf8Bom),
        (
            "utf16 le bom crlf",
            utf16("uno\r\ndós 😀\r\n", true, true),
            Encoding::Utf16Le,
        ),
        (
            "utf16 be bom lf sin salto final",
            utf16("uno\ndós 日本", false, true),
            Encoding::Utf16Be,
        ),
        (
            "utf16 le solo bom",
            utf16("", true, true),
            Encoding::Utf16Le,
        ),
        (
            "latin1 / windows-1252",
            b"caf\xe9 \xf1and\xfa\r\nm\x80s \x93x\x94\r\n".to_vec(),
            Encoding::Windows1252,
        ),
        (
            "windows-1252 todos los bytes",
            win1252_all,
            Encoding::Windows1252,
        ),
        (
            "windows-1252 sin salto final",
            b"se\xf1or".to_vec(),
            Encoding::Windows1252,
        ),
    ]
}

#[test]
fn ida_y_vuelta_sin_editar_es_identica_byte_a_byte() {
    for (name, bytes, enc) in matrix() {
        let d = doc(&bytes);
        assert_eq!(d.read_only, None, "{name}");
        assert_eq!(d.encoding, enc, "{name}");
        assert!(!d.mixed_eol && !d.dirty, "{name}");
        assert_eq!(
            d.base_sha256.as_deref(),
            Some(sha(&bytes).as_str()),
            "{name}"
        );
        let out = d
            .to_bytes(SaveOpts::default())
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(out, bytes, "{name}: los bytes difieren");
    }
}

#[test]
fn ida_y_vuelta_por_disco_con_hash_igual() {
    let dir = tempfile::tempdir().unwrap();
    let pool = no_pool();
    for (i, (name, bytes, _)) in matrix().into_iter().enumerate() {
        let f = dir.path().join(format!("f{i}.txt"));
        std::fs::write(&f, &bytes).unwrap();
        let root = local(dir.path());
        let mut d = Document::load(&root, f.to_str().unwrap(), &pool).unwrap();
        // sin editar, `save` reescribe los mismos bytes (el temporal + reemplazo no altera nada)
        d.save(&root, f.to_str().unwrap(), &pool, SaveOpts::default())
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(sha(&std::fs::read(&f).unwrap()), sha(&bytes), "{name}");
        assert!(!d.dirty, "{name}");
    }
    assert!(leftovers(dir.path()).is_empty());
}

#[test]
fn eol_dominante_y_salto_final_detectados() {
    let d = doc(b"a\r\nb\r\nc");
    assert_eq!(
        (d.eol, d.final_newline, d.text().as_str()),
        (Eol::CrLf, false, "a\nb\nc")
    );
    let d = doc(b"a\rb\r");
    assert_eq!((d.eol, d.final_newline), (Eol::Cr, true));
    let d = doc(b"a\nb\n");
    assert_eq!((d.eol, d.final_newline, d.len_lines()), (Eol::Lf, true, 2));
}

/// S37: finales mezclados se detectan, avisan y exigen confirmar; confirmado, se normaliza al dominante.
#[test]
fn eol_mezclados_exigen_confirmacion() {
    let bytes = b"a\r\nb\r\nc\nd\re\r\n".to_vec(); // 3 CRLF, 1 LF, 1 CR
    let d = doc(&bytes);
    assert!(d.mixed_eol);
    assert_eq!(d.eol, Eol::CrLf);
    assert!(d.warnings.contains(&Warning::MixedEol {
        crlf: 3,
        lf: 1,
        cr: 1
    }));
    assert_eq!(d.to_bytes(SaveOpts::default()), Err(SaveError::MixedEol));
    assert_eq!(
        d.prepare_save(SaveOpts::default()).unwrap_err(),
        SaveError::MixedEol
    );
    let out = d
        .to_bytes(SaveOpts {
            normalize_eol: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(out, b"a\r\nb\r\nc\r\nd\r\ne\r\n");
    // el caso sutil: `\r\r\n` también es mezcla (un CR suelto + un CRLF)
    assert!(doc(b"x\r\r\ny\r\n").mixed_eol);
    // por disco: sin confirmar NO se escribe nada; confirmando se guarda y deja de ser mixto
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("m.txt");
    std::fs::write(&f, &bytes).unwrap();
    let (root, pool) = (local(dir.path()), no_pool());
    let mut d = Document::load(&root, f.to_str().unwrap(), &pool).unwrap();
    assert_eq!(
        d.save(&root, f.to_str().unwrap(), &pool, SaveOpts::default()),
        Err(SaveError::MixedEol)
    );
    assert_eq!(std::fs::read(&f).unwrap(), bytes);
    d.insert(0, "# ").unwrap();
    d.save(
        &root,
        f.to_str().unwrap(),
        &pool,
        SaveOpts {
            normalize_eol: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(std::fs::read(&f).unwrap(), b"# a\r\nb\r\nc\r\nd\r\ne\r\n");
    assert!(
        !d.mixed_eol
            && !d.dirty
            && d.warnings
                .iter()
                .all(|w| !matches!(w, Warning::MixedEol { .. }))
    );
}

/// Generador determinista (LCG) de textos con todos los finales de línea y caracteres de 1-4 bytes.
fn pseudo_texts(n: usize) -> Vec<String> {
    let alphabet = [
        "a", "b", " ", "é", "ñ", "日", "😀", "\n", "\r\n", "\r", "\t", "x;y", "$",
    ];
    let mut s: u64 = 0x9E3779B97F4A7C15;
    (0..n)
        .map(|_| {
            let len = {
                s = s
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                (s >> 33) % 40
            };
            (0..len)
                .map(|_| {
                    s = s
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    alphabet[((s >> 33) % alphabet.len() as u64) as usize]
                })
                .collect()
        })
        .collect()
}

#[test]
fn ida_y_vuelta_de_textos_pseudoaleatorios_en_todas_las_codificaciones() {
    for t in pseudo_texts(600) {
        let variants: Vec<(Vec<u8>, Encoding)> = vec![
            (t.as_bytes().to_vec(), Encoding::Utf8),
            (
                [&[0xEF, 0xBB, 0xBF][..], t.as_bytes()].concat(),
                Encoding::Utf8Bom,
            ),
            (utf16(&t, true, true), Encoding::Utf16Le),
            (utf16(&t, false, true), Encoding::Utf16Be),
        ];
        for (bytes, enc) in variants {
            let d = doc(&bytes);
            if t.contains('\0') || d.read_only.is_some() {
                continue;
            }
            // solo UTF-8 sin BOM con texto ASCII/UTF-8 puro: la detección puede elegir Utf8 (nunca Windows-1252)
            assert_eq!(d.encoding, enc, "{t:?}");
            if d.mixed_eol {
                assert_eq!(
                    d.to_bytes(SaveOpts::default()),
                    Err(SaveError::MixedEol),
                    "{t:?}"
                );
                // normalizado: mismo texto, todos los finales = dominante, nada más cambia
                let out = d
                    .to_bytes(SaveOpts {
                        normalize_eol: true,
                        ..Default::default()
                    })
                    .unwrap();
                let again = doc(&out);
                assert!(!again.mixed_eol, "{t:?}");
                assert_eq!(again.text(), d.text(), "{t:?}");
                assert_eq!(
                    (again.eol, again.final_newline, again.encoding),
                    (d.eol, d.final_newline, d.encoding),
                    "{t:?}"
                );
            } else {
                assert_eq!(
                    d.to_bytes(SaveOpts::default()).unwrap(),
                    bytes,
                    "{t:?} en {enc:?}"
                );
            }
        }
    }
}

#[test]
fn una_edicion_solo_cambia_lo_editado() {
    // CRLF: se edita la línea 2; el resto de bytes, intacto
    let mut d = doc(b"uno\r\ndos\r\ntres\r\n");
    assert_eq!(d.line(1).as_deref(), Some("dos"));
    d.replace(4..7, "DOS!").unwrap();
    assert!(d.dirty);
    assert_eq!(
        d.to_bytes(SaveOpts::default()).unwrap(),
        b"uno\r\nDOS!\r\ntres\r\n"
    );
    // texto con saltos pegado en un CRLF: se normaliza al EOL del fichero
    let mut d = doc(b"a\r\nb");
    d.insert(1, "x\ny\r\nz").unwrap();
    assert_eq!(
        d.to_bytes(SaveOpts::default()).unwrap(),
        b"ax\r\ny\r\nz\r\nb"
    );
    // UTF-16 BE con BOM: sigue siendo UTF-16 BE con BOM y solo cambia lo editado
    let mut d = doc(&utf16("hola\nmundo", false, true));
    d.replace(0..4, "adiós").unwrap();
    assert_eq!(
        d.to_bytes(SaveOpts::default()).unwrap(),
        utf16("adiós\nmundo", false, true)
    );
    // UTF-8 con BOM sin salto final: no se añade salto final ni se pierde el BOM
    let mut d = doc(&[&[0xEF, 0xBB, 0xBF][..], b"abc"].concat());
    d.insert(3, "d").unwrap();
    assert_eq!(
        d.to_bytes(SaveOpts::default()).unwrap(),
        [&[0xEF, 0xBB, 0xBF][..], b"abcd"].concat()
    );
    // Windows-1252: un carácter representable se guarda como su byte
    let mut d = doc(b"se\xf1or\r\n");
    d.insert(0, "¿").unwrap();
    assert_eq!(
        d.to_bytes(SaveOpts::default()).unwrap(),
        b"\xbfse\xf1or\r\n"
    );
    // editar y deshacer a mano: los bytes vuelven a ser los originales (aunque siga «dirty» hasta guardar)
    let mut d = doc(b"abc\n");
    d.insert(1, "Z").unwrap();
    d.remove(1..2).unwrap();
    assert_eq!(d.to_bytes(SaveOpts::default()).unwrap(), b"abc\n");
    assert!(d.dirty);
    // alternar el salto final y el EOL son ediciones explícitas
    let mut d = doc(b"a\nb\n");
    d.set_final_newline(false).unwrap();
    d.set_eol(Eol::CrLf).unwrap();
    assert_eq!(d.to_bytes(SaveOpts::default()).unwrap(), b"a\r\nb");
    // un rango fuera de límites se acota, sin pánico; y un reemplazo vacío no ensucia
    let mut d = doc(b"abc");
    d.replace(10..20, "").unwrap();
    assert!(!d.dirty);
    d.replace(2..99, "Z").unwrap();
    assert_eq!(d.text(), "abZ");
}

#[test]
fn windows_1252_no_corrompe_con_caracteres_no_representables() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("w.txt");
    let orig = b"se\xf1or\r\n".to_vec();
    std::fs::write(&f, &orig).unwrap();
    let (root, pool) = (local(dir.path()), no_pool());
    let mut d = Document::load(&root, f.to_str().unwrap(), &pool).unwrap();
    assert_eq!(d.encoding, Encoding::Windows1252);
    assert!(d.warnings.contains(&Warning::AssumedWindows1252));
    d.insert(0, "日本").unwrap();
    // no se escribe `&#26085;`: error y el disco no cambia
    assert_eq!(
        d.save(&root, f.to_str().unwrap(), &pool, SaveOpts::default()),
        Err(SaveError::Unmappable('日'))
    );
    assert_eq!(std::fs::read(&f).unwrap(), orig);
    assert!(d.dirty);
    // conversión explícita a UTF-8
    d.set_encoding(Encoding::Utf8).unwrap();
    d.save(&root, f.to_str().unwrap(), &pool, SaveOpts::default())
        .unwrap();
    assert_eq!(std::fs::read(&f).unwrap(), "日本señor\r\n".as_bytes());
}

#[test]
fn solo_lectura_binario_truncado_grande_y_mal_formado() {
    // binario: NUL en los primeros 8 KiB
    let d = doc(b"abc\0def");
    assert_eq!(d.read_only, Some(ReadOnly::Binary));
    assert_eq!(d.len_chars(), 0);
    // NUL pasados los 8 KiB en UTF-8: es texto válido y se conserva
    let mut late = vec![b'a'; 9000];
    late.push(0);
    assert_eq!(doc(&late).read_only, None);
    assert_eq!(doc(&late).to_bytes(SaveOpts::default()).unwrap(), late);
    // UTF-16 con BOM tiene NUL y NO es binario
    assert_eq!(doc(&utf16("ab", true, true)).read_only, None);
    // truncado
    let d = Document::from_bytes(b"parte\n", true, 100);
    assert_eq!(d.read_only, Some(ReadOnly::Truncated));
    // > 5 MiB
    let big = vec![b'x'; EDIT_MAX as usize + 1];
    assert!(matches!(doc(&big).read_only, Some(ReadOnly::TooLarge(_))));
    assert_eq!(
        doc(&vec![b'x'; EDIT_MAX as usize]).read_only,
        None,
        "exactamente el tope sí es editable"
    );
    // UTF-16 con longitud impar o sustituto suelto: no se puede guardar sin pérdida
    let mut odd = utf16("abc", true, true);
    odd.pop();
    assert!(matches!(
        doc(&odd).read_only,
        Some(ReadOnly::Undecodable(_))
    ));
    let lone = [0xFF, 0xFE, 0x00, 0xD8, 0x61, 0x00]; // U+D800 suelto
    assert!(matches!(
        doc(&lone).read_only,
        Some(ReadOnly::Undecodable(_))
    ));
    // UTF-8 inválido tras BOM
    assert!(matches!(
        doc(&[0xEF, 0xBB, 0xBF, 0xFF, 0xFE]).read_only,
        Some(ReadOnly::Undecodable(_))
    ));
    // un documento de solo lectura rechaza editar y guardar
    let mut d = Document::from_bytes(b"parte\n", true, 100);
    assert!(matches!(
        d.insert(0, "x"),
        Err(SaveError::ReadOnly(ReadOnly::Truncated))
    ));
    assert!(matches!(d.set_eol(Eol::CrLf), Err(SaveError::ReadOnly(_))));
    assert!(matches!(
        d.to_bytes(SaveOpts::default()),
        Err(SaveError::ReadOnly(_))
    ));
    assert!(!d.dirty);
}

/// Un fichero ≥ 2 MiB que el visor trunca NO se puede guardar (destruiría el resto); uno de 2-5 MiB leído entero con
/// `Document::load` sí es editable, y uno > 5 MiB es de solo lectura también por disco.
#[test]
fn ficheros_grandes_nunca_se_guardan_truncados() {
    let dir = tempfile::tempdir().unwrap();
    let (root, pool) = (local(dir.path()), no_pool());
    let line = "linea de relleno con texto\n";
    // 2,5 MiB: más que el tope del visor (2 MiB), menos que el del editor
    let mid: String = line.repeat((2_500_000 / line.len()) + 1);
    let f = dir.path().join("mid.txt");
    std::fs::write(&f, &mid).unwrap();
    assert!(mid.len() as u64 > agm_core::viewer::MAX_BYTES && (mid.len() as u64) < EDIT_MAX);
    let viewer = agm_core::viewer::load(&root, f.to_str().unwrap(), &pool).unwrap();
    assert!(viewer.truncated, "el visor trunca a 2 MiB");
    // el editor lo lee ENTERO
    let mut d = Document::load(&root, f.to_str().unwrap(), &pool).unwrap();
    assert_eq!(d.read_only, None);
    assert_eq!(d.len_chars(), mid.len() - 1); // sin el salto final
    d.insert(0, "# ").unwrap();
    d.save(&root, f.to_str().unwrap(), &pool, SaveOpts::default())
        .unwrap();
    assert_eq!(std::fs::read(&f).unwrap(), format!("# {mid}").into_bytes());
    // lo que el visor leyó (truncado) convertido en Document: solo lectura y NO guarda
    let cut = &mid.as_bytes()[..agm_core::viewer::MAX_BYTES as usize];
    let mut t = Document::from_bytes(cut, true, mid.len() as u64);
    assert_eq!(t.read_only, Some(ReadOnly::Truncated));
    let before = std::fs::read(&f).unwrap();
    assert!(matches!(
        t.save(&root, f.to_str().unwrap(), &pool, SaveOpts::default()),
        Err(SaveError::ReadOnly(ReadOnly::Truncated))
    ));
    assert!(matches!(
        t.save(
            &root,
            f.to_str().unwrap(),
            &pool,
            SaveOpts {
                overwrite: true,
                ..Default::default()
            }
        ),
        Err(SaveError::ReadOnly(_))
    ));
    assert_eq!(std::fs::read(&f).unwrap(), before);
    // 5 MiB + 1: solo lectura por disco
    let big = dir.path().join("big.txt");
    std::fs::write(&big, vec![b'y'; EDIT_MAX as usize + 1]).unwrap();
    let mut b = Document::load(&root, big.to_str().unwrap(), &pool).unwrap();
    assert!(matches!(b.read_only, Some(ReadOnly::TooLarge(_))));
    assert!(b
        .save(&root, big.to_str().unwrap(), &pool, SaveOpts::default())
        .is_err());
    assert_eq!(std::fs::metadata(&big).unwrap().len(), EDIT_MAX + 1);
    // binario por disco
    let bin = dir.path().join("b.bin");
    std::fs::write(&bin, [0u8, 1, 2, 3]).unwrap();
    assert_eq!(
        Document::load(&root, bin.to_str().unwrap(), &pool)
            .unwrap()
            .read_only,
        Some(ReadOnly::Binary)
    );
}

/// Story 178. La comparación y su cancelación conservan el historial. Una decisión de
/// sobrescribir se refiere exclusivamente a la versión del disco que se mostró.
fn comparar_y_resolver(root: &Root, path: &str, pool: &HelperPool) {
    std::fs::write(path, "base\n").unwrap();
    let mut d = Document::load(root, path, pool).unwrap();
    d.replace(0..4, "local").unwrap();
    d.insert(0, "otra edición").unwrap();
    d.undo().unwrap();
    let external = utf16("externo 🐦\r\n", true, true);
    std::fs::write(path, &external).unwrap();
    assert!(matches!(
        d.save(root, path, pool, SaveOpts::default()),
        Err(SaveError::Conflict(_))
    ));
    let (revision, base) = (d.revision(), d.base());
    let snapshot = d.comparison_snapshot();
    let review = snapshot.compare_disk(root, path, pool).unwrap();
    assert!(review.diff.starts_with("--- Disco · UTF-16 LE · CRLF"));
    assert!(review.diff.contains("+++ Editor · UTF-8 · LF"));
    assert!(
        review.diff.contains("-externo 🐦\n+local\n"),
        "{}",
        review.diff
    );
    assert_eq!(review.disk_sha256, sha(&external));
    assert_eq!(std::fs::read(path).unwrap(), external);
    drop(review);
    assert_eq!((d.revision(), d.base()), (revision, base));
    assert!(d.dirty && d.can_undo() && d.can_redo());
    assert_eq!(d.text(), "local");
    d.undo().unwrap();
    assert_eq!(d.text(), "base");
    d.redo().unwrap();

    let prepared = d.prepare_save(SaveOpts::default()).unwrap();
    let overwrite =
        |view: &DiskComparison| commit(root, path, pool, &prepared, Some(&view.disk_sha256), false);
    let review = snapshot.compare_disk(root, path, pool).unwrap();
    std::fs::write(path, "externo más reciente").unwrap();
    assert!(matches!(overwrite(&review), Err(SaveError::Conflict(_))));
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "externo más reciente"
    );
    assert!(d.dirty);
    let fresh = snapshot.compare_disk(root, path, pool).unwrap();
    let ok = overwrite(&fresh).unwrap();
    d.mark_saved(&prepared, &ok).unwrap();
    assert!(!d.dirty);
    assert_eq!(std::fs::read(path).unwrap(), b"local\n");
}

#[test]
fn comparacion_local_cancelar_y_sobrescribir_solo_la_version_revisada() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("conflicto.txt");
    comparar_y_resolver(&local(dir.path()), file.to_str().unwrap(), &no_pool());
    assert!(leftovers(dir.path()).is_empty());
}

#[test]
fn comparacion_distingue_formato_salto_final_y_texto_vacio() {
    let dir = tempfile::tempdir().unwrap();
    let (root, pool) = (local(dir.path()), no_pool());
    let file = dir.path().join("formato.txt");
    let compare = |doc: Document| {
        doc.comparison_snapshot()
            .compare_disk(&root, file.to_str().unwrap(), &pool)
            .unwrap()
            .diff
    };
    std::fs::write(&file, b"caf\xe9\r\n").unwrap();
    let u = compare(doc("café\n".as_bytes()));
    assert!(u.contains("Disco · Windows-1252 · CRLF"));
    assert!(u.contains("Editor · UTF-8 · LF"));
    assert!(u.contains("Sin diferencias de texto"));
    let u = compare(doc("café".as_bytes()));
    assert!(u.contains("-café\n+café\n\\ Sin salto final"));
    std::fs::write(&file, b"").unwrap();
    assert!(compare(Document::new_file()).contains("Sin diferencias de texto"));
    assert!(compare(doc(b"\n")).contains("\n+\n"));
}

#[test]
fn comparacion_distingue_tabulador_y_escape_literal_sin_alterar_rutas() {
    let dir = tempfile::tempdir().unwrap();
    let (root, pool) = (local(dir.path()), no_pool());
    let file = dir.path().join("escapes.txt");
    let snapshot = doc(b"a\\tb\n").comparison_snapshot();
    let compare = |text: &str| {
        std::fs::write(&file, text).unwrap();
        snapshot
            .compare_disk(&root, file.to_str().unwrap(), &pool)
            .unwrap()
            .diff
    };
    let escaped = compare("a\tb\n");
    assert!(escaped.contains("-a\\tb\n+a\\\\tb\n"), "{escaped}");
    let normal = compare("C:\\tareas\n");
    assert!(normal.contains("-C:\\tareas\n+a\\tb\n"), "{normal}");
    assert!(!normal.contains("secuencias de escape"));
}

#[test]
fn comparacion_avisa_de_recortes_y_rechaza_lecturas_incompletas() {
    let dir = tempfile::tempdir().unwrap();
    let (root, pool) = (local(dir.path()), no_pool());
    let file = dir.path().join("largo.txt");
    let path = file.to_str().unwrap();
    let snapshot = doc(b"local").comparison_snapshot();
    assert!(snapshot.compare_disk(&root, path, &pool).is_err());
    for bytes in [b"\0binario".as_slice(), &[0xFF, 0xFE, 0x01]] {
        std::fs::write(path, bytes).unwrap();
        assert!(snapshot.compare_disk(&root, path, &pool).is_err());
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
    let long = format!("\t{}\n", "á".repeat(2500));
    std::fs::write(path, &long).unwrap();
    let view = snapshot.compare_disk(&root, path, &pool).unwrap();
    assert!(view.diff.contains("recortadas") && view.diff.contains("…\n"));
    assert!(view.diff.contains("control") && view.diff.contains("-\\tá"));
    assert_eq!(view.disk_sha256, sha(long.as_bytes()));
    let many = "línea\n".repeat(20_001);
    std::fs::write(path, &many).unwrap();
    let partial = Document::new_file()
        .comparison_snapshot()
        .compare_disk(&root, path, &pool)
        .unwrap();
    assert!(partial.diff.contains("Comparación parcial"));
    assert_eq!(partial.diff.matches("-línea\n").count(), 20_000);
    assert_eq!(partial.disk_sha256, sha(many.as_bytes()));
    let cut = Document::from_bytes(b"parte", true, 1234);
    assert!(cut
        .comparison_snapshot()
        .compare_disk(&root, path, &pool)
        .is_err());
}

#[test]
fn conflicto_si_el_disco_cambio_y_no_se_sobrescribe() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("c.txt");
    std::fs::write(&f, "original\n").unwrap();
    let (root, pool) = (local(dir.path()), no_pool());
    let p = f.to_str().unwrap();
    let mut d = Document::load(&root, p, &pool).unwrap();
    d.insert(0, "mio: ").unwrap();
    std::fs::write(&f, "cambiado por otro proceso\n").unwrap();
    let e = d.save(&root, p, &pool, SaveOpts::default()).unwrap_err();
    assert!(matches!(e, SaveError::Conflict(_)), "{e:?}");
    assert_eq!(std::fs::read(&f).unwrap(), b"cambiado por otro proceso\n");
    assert!(d.dirty, "tras un conflicto sigue sucio");
    assert!(leftovers(dir.path()).is_empty());
    // sobrescribir es una decisión explícita
    d.save(
        &root,
        p,
        &pool,
        SaveOpts {
            overwrite: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(std::fs::read(&f).unwrap(), b"mio: original\n");
    assert!(!d.dirty);
    // borrado por otro: conflicto; con overwrite se recrea
    std::fs::remove_file(&f).unwrap();
    d.insert(0, "x").unwrap();
    assert!(matches!(
        d.save(&root, p, &pool, SaveOpts::default()),
        Err(SaveError::Conflict(_))
    ));
    assert!(!f.exists());
    d.save(
        &root,
        p,
        &pool,
        SaveOpts {
            overwrite: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(std::fs::read(&f).unwrap(), b"xmio: original\n");
    // fichero nuevo: se crea; si aparece otro con el mismo nombre, no se pisa
    let n = dir.path().join("nuevo.txt");
    let mut nd = Document::new_file();
    nd.insert(0, "hola").unwrap();
    nd.set_final_newline(true).unwrap();
    nd.save(&root, n.to_str().unwrap(), &pool, SaveOpts::default())
        .unwrap();
    assert_eq!(std::fs::read(&n).unwrap(), b"hola\n");
    let o = dir.path().join("otro.txt");
    std::fs::write(&o, "ajeno").unwrap();
    let mut nd = Document::new_file();
    nd.insert(0, "mio").unwrap();
    assert!(matches!(
        nd.save(&root, o.to_str().unwrap(), &pool, SaveOpts::default()),
        Err(SaveError::Conflict(_))
    ));
    assert_eq!(std::fs::read(&o).unwrap(), b"ajeno");
}

/// Story 34, O1: solo `\n` (y `\r\n`) separan líneas; VT/FF/NEL/LS/PS son texto (ropey sin `unicode_lines`).
#[test]
fn o1_solo_el_salto_de_linea_cuenta_como_linea() {
    let d = doc("uno\u{0B}dos\u{0C}tres\u{85}cuatro\u{2028}cinco\u{2029}seis\nsiete".as_bytes());
    assert_eq!(d.len_lines(), 2);
    assert_eq!(
        d.line(0).unwrap(),
        "uno\u{0B}dos\u{0C}tres\u{85}cuatro\u{2028}cinco\u{2029}seis"
    );
    assert_eq!(d.line(1).unwrap(), "siete");
    assert_eq!(d.line_len(0), 30);
    // guardar sin editar devuelve los mismos bytes
    assert_eq!(
        d.to_bytes(SaveOpts::default()).unwrap(),
        "uno\u{0B}dos\u{0C}tres\u{85}cuatro\u{2028}cinco\u{2029}seis\nsiete".as_bytes()
    );
}

/// Story 34, O7: un documento nuevo termina con salto de línea por defecto; vacío se queda en 0 bytes.
#[test]
fn o7_fichero_nuevo_termina_en_salto_y_vacio_no_crece() {
    let mut d = Document::new_file();
    assert_eq!(d.to_bytes(SaveOpts::default()).unwrap(), b"");
    d.insert(0, "hola").unwrap();
    assert_eq!(d.to_bytes(SaveOpts::default()).unwrap(), b"hola\n");
    // un fichero existente que consiste solo en «\n» conserva su salto
    assert_eq!(doc(b"\n").to_bytes(SaveOpts::default()).unwrap(), b"\n");
    assert_eq!(doc(b"").to_bytes(SaveOpts::default()).unwrap(), b"");
}

/// Story 34, O8: un guardado que sí llegó a disco pero cuya respuesta se perdió no deja un «conflicto» falso.
#[test]
fn o8_si_el_disco_ya_tiene_nuestros_bytes_el_guardado_se_da_por_hecho() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("a.txt");
    std::fs::write(&f, "uno\n").unwrap();
    let (root, pool) = (local(dir.path()), no_pool());
    let mut d = doc(b"uno\n");
    d.insert(3, "X").unwrap();
    // el guardado «anterior» escribió el fichero pero la app no vio el WriteOk
    std::fs::write(&f, "unoX\n").unwrap();
    d.save(&root, f.to_str().unwrap(), &pool, SaveOpts::default())
        .unwrap();
    assert!(!d.dirty);
    assert_eq!(std::fs::read(&f).unwrap(), b"unoX\n");
    // si el disco tiene OTRA cosa, sigue siendo conflicto y el documento sigue sucio
    d.insert(0, "Y").unwrap();
    std::fs::write(&f, "ajeno\n").unwrap();
    assert!(matches!(
        d.save(&root, f.to_str().unwrap(), &pool, SaveOpts::default()),
        Err(SaveError::Conflict(_))
    ));
    assert!(d.dirty);
}

/// Story 34: deshacer/rehacer agrupa el tecleo y no limpia el documento.
#[test]
fn deshacer_y_rehacer() {
    let mut d = doc(b"abc\n");
    d.insert(3, "d").unwrap();
    d.insert(4, "e").unwrap();
    d.insert(5, "\n").unwrap();
    d.insert(6, "x").unwrap();
    assert_eq!(d.text(), "abcde\nx");
    assert_eq!(d.undo().map(|x| x.1), Some(6)); // «x»
    assert_eq!(d.undo().map(|x| x.1), Some(5)); // el salto (la tecla Enter no se agrupa con lo anterior)
    assert_eq!(d.text(), "abcde");
    assert_eq!(d.undo().map(|x| x.1), Some(3)); // «de» juntos
    assert_eq!(d.text(), "abc");
    assert!(
        d.dirty,
        "deshacer hasta el texto guardado NO limpia: solo un WriteOk"
    );
    assert_eq!(d.redo().map(|x| x.1), Some(5));
    assert_eq!(d.text(), "abcde");
    d.remove(4..5).unwrap();
    d.remove(3..4).unwrap();
    assert_eq!(d.text(), "abc");
    assert_eq!(d.undo().map(|x| x.1), Some(5));
    assert_eq!(d.text(), "abcde");
    d.insert(0, "z").unwrap();
    assert!(!d.can_redo(), "una edición nueva descarta lo rehacible");
}

/// R11: nunca limpio sin `WriteOk` válido, y solo si no se editó mientras se guardaba.
#[test]
fn nunca_limpio_sin_writeok_valido() {
    let mut d = doc(b"abc\n");
    d.insert(3, "d").unwrap();
    let p = d.prepare_save(SaveOpts::default()).unwrap();
    // WriteOk con otro hash o tamaño: se rechaza y sigue sucio
    let bad = agm_proto::WriteOk {
        size: p.bytes.len() as u64,
        sha256: sha(b"otra cosa"),
    };
    assert!(d.mark_saved(&p, &bad).is_err() && d.dirty);
    let bad = agm_proto::WriteOk {
        size: 1,
        sha256: sha(&p.bytes),
    };
    assert!(d.mark_saved(&p, &bad).is_err() && d.dirty);
    // edición durante el guardado: el WriteOk es válido pero el texto ya cambió => sigue sucio
    let ok = agm_proto::WriteOk {
        size: p.bytes.len() as u64,
        sha256: sha(&p.bytes),
    };
    d.insert(0, "Z").unwrap();
    d.mark_saved(&p, &ok).unwrap();
    assert!(d.dirty);
    assert_eq!(
        d.base_sha256.as_deref(),
        Some(sha(&p.bytes).as_str()),
        "la base pasa a ser lo que hay en disco"
    );
    // sin ediciones intermedias: limpio
    let p2 = d.prepare_save(SaveOpts::default()).unwrap();
    d.mark_saved(
        &p2,
        &agm_proto::WriteOk {
            size: p2.bytes.len() as u64,
            sha256: sha(&p2.bytes),
        },
    )
    .unwrap();
    assert!(!d.dirty);
}

#[test]
fn escritura_atomica_una_caida_deja_el_original_intacto_y_sin_temporales() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("a.txt");
    std::fs::write(&f, "original").unwrap();
    let e = save_local_with(
        &f,
        b"nuevo contenido mucho mas largo",
        Some(&sha(b"original")),
        false,
        &|| {
            assert_eq!(
                leftovers(dir.path()).len(),
                1,
                "el temporal existe antes del reemplazo"
            );
            Err(std::io::Error::other("caída simulada"))
        },
    )
    .unwrap_err();
    assert!(matches!(e, SaveError::Io(_)), "{e:?}");
    assert_eq!(std::fs::read(&f).unwrap(), b"original");
    assert!(
        leftovers(dir.path()).is_empty(),
        "{:?}",
        leftovers(dir.path())
    );
    // la caída al CREAR deja la carpeta como estaba
    let g = dir.path().join("nuevo.txt");
    assert!(
        save_local_with(&g, b"x", None, true, &|| Err(std::io::Error::other(
            "caída"
        )))
        .is_err()
    );
    assert!(!g.exists() && leftovers(dir.path()).is_empty());
    // cambio concurrente entre la comparación y el reemplazo: conflicto
    let ff = f.clone();
    let e = save_local_with(&f, b"mio!", Some(&sha(b"original")), false, &move || {
        std::fs::write(&ff, b"otro proceso largo")
    })
    .unwrap_err();
    assert!(matches!(e, SaveError::Conflict(_)), "{e:?}");
    assert_eq!(std::fs::read(&f).unwrap(), b"otro proceso largo");
    assert!(leftovers(dir.path()).is_empty());
}

#[test]
fn solo_lectura_da_error_claro_y_no_toca_nada() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("ro.txt");
    std::fs::write(&f, "intocable\n").unwrap();
    let mut perm = std::fs::metadata(&f).unwrap().permissions();
    perm.set_readonly(true);
    std::fs::set_permissions(&f, perm).unwrap();
    let (root, pool) = (local(dir.path()), no_pool());
    let mut d = Document::load(&root, f.to_str().unwrap(), &pool).unwrap();
    d.insert(0, "x").unwrap();
    let e = d
        .save(&root, f.to_str().unwrap(), &pool, SaveOpts::default())
        .unwrap_err();
    assert!(
        matches!(e, SaveError::Perm(ref m) if m.contains("solo lectura")),
        "{e:?}"
    );
    assert_eq!(std::fs::read(&f).unwrap(), b"intocable\n");
    assert!(d.dirty && leftovers(dir.path()).is_empty());
    // también con «sobrescribir»
    assert!(matches!(
        d.save(
            &root,
            f.to_str().unwrap(),
            &pool,
            SaveOpts {
                overwrite: true,
                ..Default::default()
            }
        ),
        Err(SaveError::Perm(_))
    ));
    let mut perm = std::fs::metadata(&f).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    perm.set_readonly(false);
    std::fs::set_permissions(&f, perm).unwrap();
}

#[cfg(unix)]
#[test]
fn unix_conserva_el_modo_y_el_symlink() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("run.sh");
    std::fs::write(&f, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o754)).unwrap();
    let (root, pool) = (local(dir.path()), no_pool());
    let mut d = Document::load(&root, f.to_str().unwrap(), &pool).unwrap();
    d.insert(10, "echo hi\n").unwrap();
    d.save(&root, f.to_str().unwrap(), &pool, SaveOpts::default())
        .unwrap();
    assert_eq!(
        std::fs::metadata(&f).unwrap().permissions().mode() & 0o7777,
        0o754
    );
    // symlink: se escribe el destino y el enlace se conserva
    let link = dir.path().join("enlace");
    symlink("run.sh", &link).unwrap();
    let mut d = Document::load(&root, link.to_str().unwrap(), &pool).unwrap();
    d.insert(0, "# via enlace\n").unwrap();
    d.save(&root, link.to_str().unwrap(), &pool, SaveOpts::default())
        .unwrap();
    assert!(std::fs::symlink_metadata(&link)
        .unwrap()
        .file_type()
        .is_symlink());
    assert!(std::fs::read_to_string(&f)
        .unwrap()
        .starts_with("# via enlace\n"));
    assert_eq!(
        std::fs::metadata(&f).unwrap().permissions().mode() & 0o7777,
        0o754
    );
    assert!(leftovers(dir.path()).is_empty());
}

/// Windows: `ReplaceFileW` conserva los atributos (oculto, archivo) del original.
#[cfg(windows)]
#[test]
fn windows_replacefilew_conserva_atributos() {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN: u32 = 0x2;
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("h.txt");
    std::fs::write(&f, "uno\r\n").unwrap();
    assert!(std::process::Command::new("attrib")
        .arg("+H")
        .arg(&f)
        .status()
        .unwrap()
        .success());
    let before = std::fs::metadata(&f).unwrap().file_attributes();
    assert!(before & HIDDEN != 0);
    let (root, pool) = (local(dir.path()), no_pool());
    let mut d = Document::load(&root, f.to_str().unwrap(), &pool).unwrap();
    d.insert(0, "x").unwrap();
    d.save(&root, f.to_str().unwrap(), &pool, SaveOpts::default())
        .unwrap();
    assert_eq!(std::fs::read(&f).unwrap(), b"xuno\r\n");
    let after = std::fs::metadata(&f).unwrap().file_attributes();
    assert!(
        after & HIDDEN != 0,
        "se perdió el atributo oculto: {before:#x} -> {after:#x}"
    );
    assert!(leftovers(dir.path()).is_empty());
}

#[cfg(unix)]
mod wsl_helper {
    use super::*;
    use agm_core::helper_client::HelperClient;
    use std::path::PathBuf;

    // ---------------------------------------------------------------------------------------------------------------
    // Camino WSL: `0x0B WriteFile` con el helper real (Linux/WSL). `#[ignore]`: scripts/check.sh usa --include-ignored.

    fn helper_bin() -> &'static str {
        let bin = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/debug/agm-helper");
        assert!(
            Path::new(bin).exists(),
            "falta target/debug/agm-helper (cargo build -p agm-helper)"
        );
        bin
    }
    fn helper_pool() -> std::sync::Arc<HelperPool> {
        let bin = helper_bin().to_string();
        HelperPool::with_spawner(Box::new(move |_| {
            HelperClient::spawn_isolated(&bin, "test-editor")
        }))
    }
    fn wsl(p: &Path) -> Root {
        Root::Wsl {
            distro: "test".into(),
            path: p.parent().unwrap().to_string_lossy().into(),
        }
    }

    #[test]
    #[ignore = "requiere target/debug/agm-helper (Linux/WSL)"]
    fn comparacion_wsl_cancelar_y_sobrescribir_solo_la_version_revisada() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("conflicto.txt");
        comparar_y_resolver(&wsl(&file), file.to_str().unwrap(), &helper_pool());
    }

    #[test]
    #[ignore = "requiere target/debug/agm-helper (Linux/WSL)"]
    fn wsl_ida_y_vuelta_edicion_y_hashes_por_el_helper() {
        let dir = tempfile::tempdir().unwrap();
        let pool = helper_pool();
        for (i, (name, bytes, _)) in matrix().into_iter().enumerate() {
            let f: PathBuf = dir.path().join(format!("w{i}.txt"));
            std::fs::write(&f, &bytes).unwrap();
            let root = wsl(&f);
            let p = f.to_str().unwrap();
            let mut d = Document::load(&root, p, &pool).unwrap_or_else(|e| panic!("{name}: {e}"));
            d.save(&root, p, &pool, SaveOpts::default())
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(std::fs::read(&f).unwrap(), bytes, "{name}");
            assert!(!d.dirty, "{name}");
            // y con una edición: solo cambia lo editado
            let mut local = doc(&bytes);
            local.insert(0, "E").unwrap();
            let want = local.to_bytes(SaveOpts::default()).unwrap();
            let mut d3 = Document::load(&root, p, &pool).unwrap();
            d3.insert(0, "E").unwrap();
            d3.save(&root, p, &pool, SaveOpts::default()).unwrap();
            assert_eq!(std::fs::read(&f).unwrap(), want, "{name} editado");
        }
        assert!(leftovers(dir.path()).is_empty());
    }

    #[test]
    #[ignore = "requiere target/debug/agm-helper (Linux/WSL)"]
    fn wsl_conflicto_permisos_symlink_y_grandes_por_el_helper() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let dir = tempfile::tempdir().unwrap();
        let pool = helper_pool();
        let f = dir.path().join("c.txt");
        std::fs::write(&f, "original\n").unwrap();
        let (root, p) = (wsl(&f), f.to_str().unwrap());
        // conflicto: el disco no cambia
        let mut d = Document::load(&root, p, &pool).unwrap();
        d.insert(0, "mio: ").unwrap();
        std::fs::write(&f, "otro\n").unwrap();
        assert!(matches!(
            d.save(&root, p, &pool, SaveOpts::default()),
            Err(SaveError::Conflict(_))
        ));
        assert_eq!(std::fs::read(&f).unwrap(), b"otro\n");
        assert!(d.dirty);
        d.save(
            &root,
            p,
            &pool,
            SaveOpts {
                overwrite: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"mio: original\n");
        assert!(!d.dirty);
        // borrado por otro => conflicto; nuevo => se crea; ya existe => conflicto
        std::fs::remove_file(&f).unwrap();
        d.insert(0, "x").unwrap();
        assert!(matches!(
            d.save(&root, p, &pool, SaveOpts::default()),
            Err(SaveError::Conflict(_))
        ));
        d.save(
            &root,
            p,
            &pool,
            SaveOpts {
                overwrite: true,
                ..Default::default()
            },
        )
        .unwrap();
        let n = dir.path().join("nuevo.txt");
        let mut nd = Document::new_file();
        nd.insert(0, "hola").unwrap();
        nd.save(&root, n.to_str().unwrap(), &pool, SaveOpts::default())
            .unwrap();
        assert_eq!(std::fs::read(&n).unwrap(), b"hola\n"); // O7: un fichero nuevo termina en salto de línea
        let mut nd2 = Document::new_file();
        nd2.insert(0, "mio").unwrap();
        assert!(matches!(
            nd2.save(&root, n.to_str().unwrap(), &pool, SaveOpts::default()),
            Err(SaveError::Conflict(_))
        ));
        assert_eq!(std::fs::read(&n).unwrap(), b"hola\n");
        // permisos: solo lectura => Perm; el modo se conserva en una escritura normal
        let r = dir.path().join("ro.sh");
        std::fs::write(&r, "uno\n").unwrap();
        std::fs::set_permissions(&r, std::fs::Permissions::from_mode(0o754)).unwrap();
        let mut d = Document::load(&root, r.to_str().unwrap(), &pool).unwrap();
        d.insert(0, "#").unwrap();
        d.save(&root, r.to_str().unwrap(), &pool, SaveOpts::default())
            .unwrap();
        assert_eq!(
            std::fs::metadata(&r).unwrap().permissions().mode() & 0o7777,
            0o754
        );
        std::fs::set_permissions(&r, std::fs::Permissions::from_mode(0o444)).unwrap();
        d.insert(0, "#").unwrap();
        assert!(matches!(
            d.save(&root, r.to_str().unwrap(), &pool, SaveOpts::default()),
            Err(SaveError::Perm(_))
        ));
        assert_eq!(std::fs::read(&r).unwrap(), b"#uno\n");
        // symlink
        let real = dir.path().join("real.txt");
        let link = dir.path().join("link.txt");
        std::fs::write(&real, "v1\n").unwrap();
        symlink("real.txt", &link).unwrap();
        let mut d = Document::load(&root, link.to_str().unwrap(), &pool).unwrap();
        d.insert(0, "v2 ").unwrap();
        d.save(&root, link.to_str().unwrap(), &pool, SaveOpts::default())
            .unwrap();
        assert!(std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(std::fs::read(&real).unwrap(), b"v2 v1\n");
        // grandes: 2,5 MiB editable; > 5 MiB y truncado, solo lectura y no se guardan
        let line = "linea de relleno con texto\n";
        let mid = line.repeat(2_500_000 / line.len() + 1);
        let m = dir.path().join("mid.txt");
        std::fs::write(&m, &mid).unwrap();
        let mut d = Document::load(&root, m.to_str().unwrap(), &pool).unwrap();
        assert_eq!(d.read_only, None);
        d.insert(0, "# ").unwrap();
        d.save(&root, m.to_str().unwrap(), &pool, SaveOpts::default())
            .unwrap();
        assert_eq!(std::fs::read(&m).unwrap(), format!("# {mid}").into_bytes());
        let cut = Document::from_bytes(
            &mid.as_bytes()[..agm_core::viewer::MAX_BYTES as usize],
            true,
            mid.len() as u64,
        );
        assert_eq!(cut.read_only, Some(ReadOnly::Truncated));
        let big = dir.path().join("big.txt");
        std::fs::write(&big, vec![b'y'; EDIT_MAX as usize + 1]).unwrap();
        let mut b = Document::load(&root, big.to_str().unwrap(), &pool).unwrap();
        assert!(matches!(b.read_only, Some(ReadOnly::TooLarge(_))));
        assert!(b
            .save(&root, big.to_str().unwrap(), &pool, SaveOpts::default())
            .is_err());
        assert_eq!(std::fs::metadata(&big).unwrap().len(), EDIT_MAX + 1);
        assert!(leftovers(dir.path()).is_empty());
    }

    /// Un helper anterior a la story 33 (sin `write_file`) degrada con aviso y NO emite la trama; el documento sigue sucio.
    #[test]
    fn helper_sin_write_file_degrada_con_aviso() {
        use agm_proto::*;
        let reply = Frame::json(
            HELLO_OK,
            0,
            &HelloOk {
                proto: PROTO_VERSION,
                helper_version: "0.0.1".into(),
                features: vec![FEATURE_READ_FILE.into()],
            },
        )
        .encode();
        let pool = HelperPool::with_spawner(Box::new(move |_| {
            // helper falso: `sh` emite un HelloOk sin `write_file` (leído de un temporal) y descarta lo que reciba
            let dir = std::env::temp_dir().join(format!("agm-oldhelper-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let rf = dir.join("reply.bin");
            std::fs::write(&rf, &reply).unwrap();
            HelperClient::spawn_with(
                "sh",
                &["-c", &format!("cat {}; cat >/dev/null", rf.display())],
                "t",
            )
        }));
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("a.txt");
        std::fs::write(&f, "x").unwrap();
        let root = wsl(&f);
        let mut d = Document::from_bytes(b"x", false, 1);
        d.insert(0, "y").unwrap();
        let e = d
            .save(&root, f.to_str().unwrap(), &pool, SaveOpts::default())
            .unwrap_err();
        assert!(
            matches!(&e, SaveError::Io(m) if m.contains("write_file")),
            "{e:?}"
        );
        assert!(d.dirty);
        assert_eq!(std::fs::read(&f).unwrap(), b"x");
    }
}

/// FR-38 (AC3): abrir sin tocar no marca el documento como modificado, con BOM y finales de línea mezclados.
#[test]
fn abrir_sin_modificar_no_marca_sucio() {
    for data in [
        &b"\xEF\xBB\xBFhola\r\nmundo\n"[..],
        b"a\nb\r\nc",
        b"",
        b"fn main() {}\n",
    ] {
        let d = Document::from_bytes(data, false, data.len() as u64);
        assert!(!d.dirty, "{data:?}");
    }
}

/// QA 92 (riesgo 4): el historial de deshacer (`VecDeque`) descarta lo más antiguo al pasar de 5000 pasos y
/// conserva el orden: se deshace del más reciente al más antiguo y se rehace en el orden inverso.
#[test]
fn qa92_undo_limite_y_orden_con_vecdeque() {
    let mut d = Document::new_file();
    let n = 5010usize;
    for i in 0..n {
        let at = d.len_chars();
        d.replace(at..at, &format!("{i}\n")).unwrap(); // acaba en «\n»: no se fusiona con el paso anterior
    }
    let completo = d.slice(0..d.len_chars());
    let mut pasos = 0;
    while d.undo().is_some() {
        pasos += 1;
        if pasos == 1 {
            let t = d.slice(0..d.len_chars());
            assert!(t.ends_with("5008\n"), "primero se deshace el último paso");
        }
    }
    assert_eq!(pasos, 5000, "tope UNDO_MAX");
    let restante = d.slice(0..d.len_chars());
    assert!(
        restante.starts_with("0\n1\n") && restante.ends_with("9\n"),
        "quedan los 10 pasos más antiguos"
    );
    assert!(!d.can_undo());
    for _ in 0..5000 {
        assert!(d.redo().is_some());
    }
    assert_eq!(
        d.slice(0..d.len_chars()),
        completo,
        "rehacer reconstruye el texto en orden"
    );
    assert!(d.redo().is_none());
}
