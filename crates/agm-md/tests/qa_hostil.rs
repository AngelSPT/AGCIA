//! QA 101: casos hostiles adicionales (tiempo lineal, sin panico, slugs Unicode).
use agm_md::{parse, Block, Doc, MAX_INPUT_BYTES};
use std::time::Instant;

fn timed(src: &str) -> (Doc, u128) {
    let t = Instant::now();
    let d = parse(src);
    (d, t.elapsed().as_millis())
}

#[test]
fn tabla_enorme_y_lineal() {
    let mk = |n: usize| {
        let mut s = String::from("|a|b|c|\n|:--|:-:|--:|\n");
        for i in 0..n {
            s.push_str(&format!("|{i}|x|y|\n"));
        }
        s
    };
    let (d, t1) = timed(&mk(20_000));
    assert!(matches!(d.blocks[0], Block::Table { .. }));
    let (_, t2) = timed(&mk(80_000));
    assert!(t2 < 5000, "tabla 80k filas: {t2} ms (20k: {t1} ms)");
    eprintln!("tabla 20k {t1} ms, 80k {t2} ms");
}

#[test]
fn tabla_muchas_columnas() {
    let cols = 5000;
    let row = format!("|{}\n", "a|".repeat(cols));
    let sep = format!("|{}\n", "--|".repeat(cols));
    let s = format!("{row}{sep}{row}{row}");
    let (d, t) = timed(&s);
    assert!(!d.blocks.is_empty());
    assert!(t < 3000, "{t} ms");
}

#[test]
fn enlaces_anidados_y_corchetes() {
    let s = "[a [b [c](u3)](u2)](u1) ".repeat(20_000);
    let (_, t) = timed(&s);
    assert!(t < 3000, "{t} ms");
    let s = format!("{}x{}", "[".repeat(100_000), "](u)".repeat(100_000));
    let (_, t) = timed(&s);
    assert!(t < 3000, "{t} ms");
    let s = "*a _b **c ".repeat(50_000);
    let (_, t) = timed(&s);
    assert!(t < 3000, "{t} ms");
}

#[test]
fn lista_10k_y_anidada() {
    let mut s = String::new();
    for i in 0..10_000 {
        s.push_str(&format!("- item {i}\n"));
    }
    let (d, t) = timed(&s);
    match &d.blocks[0] {
        Block::List { items, .. } => assert_eq!(items.len(), 10_000),
        o => panic!("{o:?}"),
    }
    assert!(t < 2000, "{t} ms");
    let mut s = String::new();
    for i in 0..5_000 {
        s.push_str(&" ".repeat((i % 200) * 2));
        s.push_str("- x\n");
        s.push_str(&"> ".repeat(i % 70));
        s.push_str("y\n");
    }
    let (_, t) = timed(&s);
    assert!(t < 3000, "{t} ms");
}

#[test]
fn entrada_32mib_mas_uno() {
    let mut s = "linea de texto normal con **negrita**\n\n".repeat(MAX_INPUT_BYTES / 38 + 2);
    s.truncate(MAX_INPUT_BYTES + 1);
    assert_eq!(s.len(), MAX_INPUT_BYTES + 1);
    let (d, t) = timed(&s);
    assert!(d.truncated);
    assert!(matches!(d.blocks.last(), Some(Block::Truncated)));
    eprintln!("32MiB+1: {t} ms");
}

#[test]
fn entrada_32mib_multibyte_en_limite() {
    let s = "é".repeat(MAX_INPUT_BYTES / 2 + 1);
    let d = parse(&s);
    assert!(d.truncated);
}

#[test]
fn slugs_unicode_espanol() {
    let d = parse("## Configuración\n\n## Configuración\n\n## ¿Qué es AGCIA?\n\n## Año Nuevo – Ñandú\n\n## 日本語\n\n## !!!\n\n## 🙂\n");
    let ids: Vec<_> = d.headings().iter().map(|h| h.id.to_string()).collect();
    eprintln!("{ids:?}");
    assert_eq!(ids[0], "configuración");
    assert_eq!(ids[1], "configuración-1");
    assert_eq!(ids[2], "qué-es-agcia");
    let mut u = ids.clone();
    u.sort();
    u.dedup();
    assert_eq!(u.len(), ids.len());
    assert!(ids.iter().all(|i| !i.is_empty()));
}

#[test]
fn slug_colision_con_sufijo_literal() {
    let d = parse("# a\n# a\n# a-1\n# a\n");
    let ids: Vec<_> = d.headings().iter().map(|h| h.id.to_string()).collect();
    let mut u = ids.clone();
    u.sort();
    u.dedup();
    assert_eq!(u.len(), 4, "{ids:?}");
}

#[test]
fn imagen_ruta_relativa_y_html() {
    let d = parse("![alt *x*](./img/a.png \"t\")\n\n<script>x</script>\n\n[i](#configuración)");
    assert!(
        matches!(&d.blocks[0], Block::Image { url, alt, .. } if url == "./img/a.png" && alt == "alt x")
    );
}
