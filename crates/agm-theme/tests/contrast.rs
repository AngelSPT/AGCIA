//! NFR-8: contraste WCAG de todos los pares declarados y cobertura de tokens.
use agm_theme::{contrast, dark, luminance, Min, Pair, Role, Token, PAIRS, WHITE};

fn uncovered(pairs: &[Pair]) -> Vec<Token> {
    Token::all()
        .into_iter()
        .filter(|t| match t.role() {
            Role::Foreground => !pairs.iter().any(|p| p.fg == *t),
            Role::Background => !pairs.iter().any(|p| p.bg == *t),
            Role::Decorative(motivo) => {
                assert!(!motivo.trim().is_empty(), "{t:?}: exención sin motivo");
                false
            }
        })
        .collect()
}

#[test]
fn todos_los_pares_cumplen_su_minimo() {
    let th = dark();
    let mal: Vec<String> = PAIRS
        .iter()
        .filter(|p| p.ratio(th) < p.min.ratio())
        .map(|p| format!("{:?} sobre {:?}: {:.2} < {}", p.fg, p.bg, p.ratio(th), p.min.ratio()))
        .collect();
    assert!(mal.is_empty(), "pares bajo el mínimo:\n{}", mal.join("\n"));
}

#[test]
fn todo_token_tiene_par_declarado() {
    assert_eq!(uncovered(PAIRS), vec![], "tokens sin par en PAIRS");
}

#[test]
fn falla_si_se_anade_un_fg_sin_par() {
    // Token de prueba: simulamos que `SyntaxPunct` se añadió sin declarar su par.
    let sin: Vec<Pair> = PAIRS.iter().copied().filter(|p| p.fg != Token::SyntaxPunct).collect();
    assert_eq!(uncovered(&sin), vec![Token::SyntaxPunct]);
    // Y un fondo sin usar como tal.
    let sin: Vec<Pair> = PAIRS.iter().copied().filter(|p| p.bg != Token::BgOverlay).collect();
    assert_eq!(uncovered(&sin), vec![Token::BgOverlay]);
}

#[test]
fn beige_sobre_blanco_no_es_par_de_texto() {
    let th = dark();
    let r = contrast(th.accent.text, WHITE);
    assert!((2.2..2.5).contains(&r), "beige/blanco = {r:.2}, esperado ≈ 2,3");
    // Ningún par con fg de acento o de estado tiene un fondo claro: el beige solo va sobre oscuro.
    for p in PAIRS {
        let beige = [th.accent.base, th.accent.text, th.focus, th.status.waiting.fg];
        if beige.contains(&th.get(p.fg)) {
            assert!(luminance(th.get(p.bg)) < 0.1, "{:?} sobre fondo claro {:?}", p.fg, p.bg);
        }
        assert_ne!(th.get(p.bg), WHITE, "ningún par usa blanco de fondo");
    }
}

#[test]
fn excepciones_documentadas_son_las_que_dice_el_ux() {
    let th = dark();
    // border.strong sobre overlay: 2,97:1 (no es par; se documenta aquí para que no cambie en silencio).
    let r = contrast(th.border.strong, th.bg.overlay);
    assert!((2.9..3.0).contains(&r), "border.strong/overlay = {r:.2}");
    // ANSI 0 «negro»: fondo de selección, no texto: 1,66:1.
    let r = contrast(th.terminal.ansi[0], th.terminal.bg);
    assert!((1.6..1.7).contains(&r), "ansi0/bg = {r:.2}");
    assert!(!PAIRS.iter().any(|p| p.fg == Token::Ansi(0)));
    // Los 15 restantes cumplen ≥ 3:1 (también «negro brillante», 3,70).
    for i in 1..16u8 {
        assert!(contrast(th.terminal.ansi[i as usize], th.terminal.bg) >= 3.0, "ansi {i}");
    }
}

#[test]
fn escalas_y_movimiento_respetan_la_direccion_visual() {
    let th = dark();
    assert!(th.motion.base_ms <= 150 && th.motion.fast_ms < th.motion.base_ms);
    let s = th.space;
    assert_eq!([s.s1, s.s2, s.s3, s.s4, s.s5, s.s6], [4.0, 8.0, 12.0, 16.0, 24.0, 32.0]);
    assert_eq!((th.text.xs.size, th.text.xl.size), (11.0, 20.0));
    assert_eq!((th.radii.sm, th.radii.md, th.radii.lg), (4.0, 6.0, 10.0));
    assert_eq!(th.borders.hairline, 1.0);
    assert_eq!(Min::Text.ratio(), 4.5);
    // El beige solo se repite en acento/foco/selección/espera/cursor; la sintaxis no lo usa.
    for t in [th.syntax.comment, th.syntax.keyword, th.syntax.string, th.syntax.number, th.syntax.function, th.syntax.r#type, th.syntax.constant, th.syntax.punct] {
        assert_ne!(t, 0xD9A07A);
    }
}
