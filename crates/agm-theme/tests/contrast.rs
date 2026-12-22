//! NFR-8: contraste WCAG de todos los pares declarados y cobertura de tokens.
use agm_theme::{contrast, dark, luminance, Min, Pair, Role, Token, BUILTIN, PAIRS, WHITE};

const NOMBRES: [&str; BUILTIN.len()] = [
    "Oscuro",
    "Claro",
    "VS Code",
    "Arcilla",
    "Tierra",
    "Man's Best Friend",
    "DATA",
    "Canciones de Teselia",
    "MUSU",
];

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

/// Pares de `PAIRS` por debajo de su mínimo en un tema (mensaje con tema+par).
fn pares_malos(nombre: &str, th: &agm_theme::Theme) -> Vec<String> {
    PAIRS
        .iter()
        .filter(|p| p.ratio(th) < p.min.ratio())
        .map(|p| {
            format!(
                "tema {nombre}: {:?} sobre {:?}: {:.2} < {}",
                p.fg,
                p.bg,
                p.ratio(th),
                p.min.ratio()
            )
        })
        .collect()
}

#[test]
fn todos_los_pares_cumplen_su_minimo() {
    let mut mal: Vec<String> = Vec::new();
    for (nombre, th) in NOMBRES.iter().zip(BUILTIN.iter()) {
        mal.extend(pares_malos(nombre, th));
    }
    assert!(mal.is_empty(), "pares bajo el mínimo:\n{}", mal.join("\n"));
}

/// R3 de la story 100: un tema roto a propósito DEBE fallar (el test no itera un solo tema por descuido).
#[test]
fn un_tema_roto_a_proposito_falla_en_cada_tema() {
    for (nombre, base) in NOMBRES.iter().zip(BUILTIN.iter()) {
        let mut roto = **base;
        roto.fg.primary = roto.bg.base;
        assert!(
            !pares_malos(nombre, &roto).is_empty(),
            "{nombre}: texto del color del fondo debería romper NFR-8"
        );
        let mut roto = **base;
        roto.terminal.ansi[4] = roto.terminal.bg;
        assert!(
            !pares_malos(nombre, &roto).is_empty(),
            "{nombre}: ANSI 4 = fondo"
        );
    }
}

/// AC4: las 16 ANSI y el fg/bg por defecto del terminal son legibles sobre el fondo del terminal de CADA tema.
#[test]
fn ansi_y_fg_por_defecto_legibles_en_cada_tema() {
    for (nombre, th) in NOMBRES.iter().zip(BUILTIN.iter()) {
        let (bg, sel) = (th.terminal.bg, th.terminal.selection);
        assert!(contrast(th.terminal.fg, bg) >= 4.5, "{nombre}: fg/bg");
        assert!(
            contrast(th.terminal.fg, sel) >= 4.5,
            "{nombre}: fg/selección"
        );
        assert!(contrast(th.terminal.cursor, bg) >= 3.0, "{nombre}: cursor");
        // ANSI 0 («negro»): fondo de selección de programas, no texto (excepción documentada); 1..15 ≥ 3:1.
        for (i, &c) in th.terminal.ansi.iter().enumerate().skip(1) {
            assert!(
                contrast(c, bg) >= 3.0,
                "{nombre}: ansi {i} sobre el fondo del terminal"
            );
            assert!(
                contrast(c, sel) >= 3.0,
                "{nombre}: ansi {i} sobre la selección"
            );
        }
        // Las 16 son distintas entre sí salvo (como mucho) pares fg/bg «brillantes» idénticos: al menos 14 únicas.
        let mut u: Vec<u32> = th.terminal.ansi.to_vec();
        u.sort_unstable();
        u.dedup();
        assert!(
            u.len() >= 14,
            "{nombre}: paleta ANSI con demasiados repetidos"
        );
    }
}

/// Las métricas no-color son idénticas (S276) y cada tema cambia de verdad los colores de superficie.
#[test]
fn paridad_de_metricas_y_temas_distintos() {
    let d = BUILTIN[0];
    for th in BUILTIN.iter() {
        for (a, b) in [
            (format!("{:?}", th.fonts), format!("{:?}", d.fonts)),
            (format!("{:?}", th.text), format!("{:?}", d.text)),
            (format!("{:?}", th.space), format!("{:?}", d.space)),
            (format!("{:?}", th.radii), format!("{:?}", d.radii)),
            (format!("{:?}", th.heights), format!("{:?}", d.heights)),
            (format!("{:?}", th.widths), format!("{:?}", d.widths)),
            (format!("{:?}", th.borders), format!("{:?}", d.borders)),
            (format!("{:?}", th.motion), format!("{:?}", d.motion)),
        ] {
            assert_eq!(a, b);
        }
        // Medidas de los gráficos de uso, igualmente compartidas.
        assert_eq!(th.usage.chart_h, d.usage.chart_h);
        assert_eq!(th.usage.max_w, d.usage.max_w);
        // Ni un color quedó con el centinela magenta.
        assert!(
            !format!("{th:?}").contains(&0xFF00FFu32.to_string()),
            "centinela"
        );
    }
    assert!(luminance(BUILTIN[1].bg.base) > 0.9, "Claro es claro");
    assert!(luminance(BUILTIN[0].bg.base) < 0.05 && luminance(BUILTIN[2].bg.base) < 0.05);
    assert!(
        (0.4..0.85).contains(&luminance(BUILTIN[3].bg.base)),
        "Arcilla es cálido intermedio"
    );
    assert!(
        luminance(BUILTIN[1].terminal.fg) < 0.1 && luminance(BUILTIN[3].terminal.fg) < 0.1,
        "texto oscuro sobre Claro y Arcilla"
    );
    // S225: scrim, sombras y velo definidos (alfa válido) en todos.
    for th in BUILTIN.iter() {
        for a in [
            th.scrim.a,
            th.elevation.level1.color.a,
            th.elevation.level2.color.a,
            th.empty.dim.a,
        ] {
            assert!(a > 0.0 && a <= 0.6);
        }
        assert!(th.empty.dim.a <= 0.45);
    }
}

/// El texto atenuado por el velo del panel muerto sigue legible en todos los temas (S47).
#[test]
fn terminal_atenuado_legible_en_cada_tema() {
    for (nombre, th) in NOMBRES.iter().zip(BUILTIN.iter()) {
        let a = f64::from(th.empty.dim.a);
        let k = |c: u32, sh: u32| ((((c >> sh) & 0xFF) as f64) * (1.0 - a)).round() as u32;
        let blend = |c: u32| (k(c, 16) << 16) | (k(c, 8) << 8) | k(c, 0);
        let r = contrast(blend(th.terminal.fg), blend(th.terminal.bg));
        assert!(r >= 4.5, "{nombre}: terminal atenuado {r:.2}:1");
    }
}

#[test]
fn todo_token_tiene_par_declarado() {
    assert_eq!(uncovered(PAIRS), vec![], "tokens sin par en PAIRS");
}

/// Matriz fondo x texto de `docs/ux-direccion-visual.md` §7 (más los pares sobre `selection.terminal`).
/// Cada celda debe existir en `PAIRS`: quitar una sola la hace fallar (no basta «cada token en algún par»).
fn matriz_ux() -> Vec<(Token, Token)> {
    use Token::*;
    let fondos4 = [BgBase, BgSurface, BgRaised, BgOverlay];
    let fondos3 = [BgBase, BgSurface, BgRaised];
    let mut m = vec![];
    // Todo `fg.*` sobre los 4 fondos y sobre ambas selecciones.
    for fg in [FgPrimary, FgSecondary, FgMuted] {
        m.extend(
            fondos4
                .iter()
                .chain(&[Selection, TerminalSelection])
                .map(|bg| (fg, *bg)),
        );
    }
    // `accent.text` y `focus` sobre los 4 fondos (accent.text además sobre selection); `accent.base` igual.
    for fg in [AccentText, Focus, AccentBase] {
        m.extend(fondos4.iter().map(|bg| (fg, *bg)));
    }
    m.push((AccentText, Selection));
    m.push((AccentHover, BgBase));
    m.push((AccentOnAccent, AccentBase));
    // `status.*.fg` sobre base, surface, raised y su `tint`.
    for (fg, tint) in [
        (StatusOkFg, StatusOkTint),
        (StatusWarnFg, StatusWarnTint),
        (StatusErrorFg, StatusErrorTint),
        (StatusInfoFg, StatusInfoTint),
        (StatusWorkingFg, StatusWorkingTint),
        (StatusWaitingFg, StatusWaitingTint),
    ] {
        m.extend(fondos3.iter().map(|bg| (fg, *bg)));
        m.push((fg, tint));
        m.push((FgPrimary, tint));
    }
    // `syntax.*` sobre base, surface, selection y selection.terminal.
    for fg in [
        SyntaxComment,
        SyntaxKeyword,
        SyntaxString,
        SyntaxNumber,
        SyntaxFunction,
        SyntaxType,
        SyntaxConstant,
        SyntaxPunct,
    ] {
        m.extend(
            [BgBase, BgSurface, Selection, TerminalSelection]
                .iter()
                .map(|bg| (fg, *bg)),
        );
    }
    // `border.strong` (componente) sobre base/surface/raised.
    m.extend(fondos3.iter().map(|bg| (BorderStrong, *bg)));
    // Terminal: texto y cursor sobre su fondo; texto, cursor y ANSI 1..15 (0 es excepción) sobre la selección.
    m.push((TerminalFg, TerminalBg));
    m.push((TerminalCursor, TerminalBg));
    m.push((TerminalFg, TerminalSelection));
    for i in 1..16 {
        m.push((Ansi(i), TerminalBg));
        m.push((Ansi(i), TerminalSelection));
    }
    m
}

fn faltan_de_la_matriz(pairs: &[Pair]) -> Vec<(Token, Token)> {
    matriz_ux()
        .into_iter()
        .filter(|(f, b)| !pairs.iter().any(|p| p.fg == *f && p.bg == *b))
        .collect()
}

#[test]
fn la_matriz_del_ux_esta_declarada_entera() {
    assert_eq!(
        faltan_de_la_matriz(PAIRS),
        vec![],
        "pares del §7 sin declarar en PAIRS"
    );
}

#[test]
fn quitar_una_celda_de_la_matriz_se_detecta() {
    for (f, b) in [
        (Token::FgMuted, Token::BgOverlay),
        (Token::StatusInfoFg, Token::BgBase),
        (Token::SyntaxComment, Token::TerminalSelection),
    ] {
        let sin: Vec<Pair> = PAIRS
            .iter()
            .copied()
            .filter(|p| !(p.fg == f && p.bg == b))
            .collect();
        assert_eq!(faltan_de_la_matriz(&sin), vec![(f, b)]);
    }
}

#[test]
fn token_all_cubre_todo_el_enum() {
    // Un `match` exhaustivo SIN comodín: añadir una variante no compila hasta listarla aquí.
    fn indice(t: Token) -> usize {
        use Token::*;
        match t {
            BgBase => 0,
            BgSurface => 1,
            BgRaised => 2,
            BgOverlay => 3,
            FgPrimary => 4,
            FgSecondary => 5,
            FgMuted => 6,
            BorderSubtle => 7,
            BorderDefault => 8,
            BorderStrong => 9,
            AccentBase => 10,
            AccentHover => 11,
            AccentOnAccent => 12,
            AccentText => 13,
            Focus => 14,
            Selection => 15,
            StatusOkFg => 16,
            StatusOkTint => 17,
            StatusWarnFg => 18,
            StatusWarnTint => 19,
            StatusErrorFg => 20,
            StatusErrorTint => 21,
            StatusInfoFg => 22,
            StatusInfoTint => 23,
            StatusWorkingFg => 24,
            StatusWorkingTint => 25,
            StatusWaitingFg => 26,
            StatusWaitingTint => 27,
            TerminalFg => 28,
            TerminalBg => 29,
            TerminalCursor => 30,
            TerminalSelection => 31,
            Ansi(i) => 32 + i as usize,      // 32..=47
            TabColor(i) => 112 + i as usize, // 112..=119
            SyntaxComment => 48,
            SyntaxKeyword => 49,
            SyntaxString => 50,
            SyntaxNumber => 51,
            SyntaxFunction => 52,
            SyntaxType => 53,
            SyntaxConstant => 54,
            SyntaxPunct => 55,
            Scrollbar => 56,
            ControlBg => 57,
            ControlBgHover => 58,
            ControlBgPressed => 59,
            ControlBgDisabled => 60,
            ControlFg => 61,
            ControlFgDisabled => 62,
            ControlBorder => 63,
            IconFile => 64,
            IconLock => 65,
            IconFolder => 66,
            IconFolderSpecial => 67,
            IconRust => 68,
            IconHtml => 69,
            IconCss => 70,
            IconJs => 71,
            IconTs => 72,
            IconPython => 73,
            IconJson => 74,
            IconMarkdown => 75,
            IconConfig => 76,
            IconShell => 77,
            IconImage => 78,
            IconSql => 79,
            IconNative => 80,
            IconGo => 81,
            IconJava => 82,
            IconDocker => 83,
            GitNew => 84,
            GitModified => 85,
            GitDeleted => 86,
            GitRenamed => 87,
            GitConflict => 88,
            GitIgnored => 89,
            UsageInput => 90,
            UsageOutput => 91,
            UsageAnthropic => 92,
            UsageGoogle => 93,
            UsageOpenai => 94,
            UsageOther => 95,
            UsageHeat0 => 96,
            UsageHeat1 => 97,
            UsageHeat2 => 98,
            UsageHeat3 => 99,
            UsageHeat4 => 100,
            ScrollbarHover => 101,
            ScrollbarActive => 102,
            ScrollbarTrack => 103,
            ImageCheckerA => 104,
            ImageCheckerB => 105,
            SelectionDim => 106,
            StatusBarBg => 107,
            StatusBarFg => 108,
            StatusBarFgMuted => 109,
            StatusBarHover => 110,
            StatusBarBorder => 111,
        }
    }
    let mut idx: Vec<usize> = Token::all().into_iter().map(indice).collect();
    idx.sort_unstable();
    assert_eq!(
        idx,
        (0..120).collect::<Vec<_>>(),
        "Token::all() debe listar cada token exactamente una vez"
    );
}

#[test]
fn falla_si_se_anade_un_fg_sin_par() {
    // Token de prueba: simulamos que `SyntaxPunct` se añadió sin declarar su par.
    let sin: Vec<Pair> = PAIRS
        .iter()
        .copied()
        .filter(|p| p.fg != Token::SyntaxPunct)
        .collect();
    assert_eq!(uncovered(&sin), vec![Token::SyntaxPunct]);
    // Y un fondo sin usar como tal.
    let sin: Vec<Pair> = PAIRS
        .iter()
        .copied()
        .filter(|p| p.bg != Token::BgOverlay)
        .collect();
    assert_eq!(uncovered(&sin), vec![Token::BgOverlay]);
}

#[test]
fn beige_sobre_blanco_no_es_par_de_texto() {
    let th = dark();
    let r = contrast(th.accent.text, WHITE);
    assert!(
        (2.2..2.5).contains(&r),
        "beige/blanco = {r:.2}, esperado ≈ 2,3"
    );
    // Ningún par con fg de acento o de estado tiene un fondo claro: el beige solo va sobre oscuro.
    for p in PAIRS {
        let beige = [
            th.accent.base,
            th.accent.text,
            th.focus,
            th.status.waiting.fg,
        ];
        if beige.contains(&th.get(p.fg)) {
            assert!(
                luminance(th.get(p.bg)) < 0.1,
                "{:?} sobre fondo claro {:?}",
                p.fg,
                p.bg
            );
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
    // La selección de terminal (#322721) mantiene muted/comment/punct ≥ 4,5 y sigue visible sobre base.
    let sel = th.terminal.selection;
    assert!(
        contrast(th.fg.muted, sel) >= 4.5
            && contrast(th.syntax.comment, sel) >= 4.5
            && contrast(th.syntax.punct, sel) >= 4.5
    );
    assert!(
        contrast(sel, th.bg.base) >= 1.3,
        "selección terminal poco visible: {:.3}",
        contrast(sel, th.bg.base)
    );
    // ANSI 8 (#737373) cumple 3:1 sobre la selección del terminal.
    assert!(contrast(th.terminal.ansi[8], sel) >= 3.0);
    // Los 15 restantes cumplen ≥ 3:1 (también «negro brillante», 3,98).
    for i in 1..16u8 {
        assert!(
            contrast(th.terminal.ansi[i as usize], th.terminal.bg) >= 3.0,
            "ansi {i}"
        );
    }
}

#[test]
fn escalas_y_movimiento_respetan_la_direccion_visual() {
    let th = dark();
    assert!(th.motion.base_ms <= 150 && th.motion.fast_ms < th.motion.base_ms);
    let s = th.space;
    assert_eq!(
        [s.s1, s.s2, s.s3, s.s4, s.s5, s.s6],
        [4.0, 8.0, 12.0, 16.0, 24.0, 32.0]
    );
    assert_eq!((th.text.xs.size, th.text.xl.size), (11.0, 20.0));
    assert_eq!((th.radii.sm, th.radii.md, th.radii.lg), (4.0, 6.0, 10.0));
    assert_eq!(th.borders.hairline, 1.0);
    assert_eq!(Min::Text.ratio(), 4.5);
    // El beige solo se repite en acento/foco/selección/espera/cursor; la sintaxis no lo usa.
    for t in [
        th.syntax.comment,
        th.syntax.keyword,
        th.syntax.string,
        th.syntax.number,
        th.syntax.function,
        th.syntax.r#type,
        th.syntax.constant,
        th.syntax.punct,
    ] {
        assert_ne!(t, 0xD9A07A);
    }
}

/// Story 24 (S47): el terminal de un panel sin proceso se atenúa con `empty.dim` encima; su texto sigue legible (≥ 4,5:1,
/// NFR-8) y la banda de acción usa pares ya declarados (`fg.secondary`/`bg.surface`,
/// `accent.text`/`bg.base` y `bg.raised`, `fg.primary`/`bg.raised`).
#[test]
fn el_terminal_atenuado_por_el_scrim_sigue_legible() {
    let th = dark();
    let blend = |c: u32| -> u32 {
        let a = th.empty.dim.a as f64;
        assert!(a <= 0.45 + 1e-6, "velo del panel muerto ≤ 45 %");
        let k = |sh: u32| ((((c >> sh) & 0xFF) as f64) * (1.0 - a)).round() as u32;
        (k(16) << 16) | (k(8) << 8) | k(0)
    };
    let (fg, bg) = (blend(th.terminal.fg), blend(th.terminal.bg));
    let r = contrast(fg, bg);
    assert!(
        r >= Min::Text.ratio(),
        "terminal atenuado {r:.2}:1 (NFR-8: texto 4,5:1)"
    );
    for (f, b) in [
        (th.fg.secondary, th.bg.surface),
        (th.accent.text, th.bg.base),
        (th.accent.text, th.bg.raised),
        (th.fg.primary, th.bg.raised),
    ] {
        assert!(contrast(f, b) >= Min::Text.ratio());
    }
}

/// FR-44 (S102, S92): el botón se distingue de la cabecera/superficies sin tocar su brillo, y los pares `control.*`
/// están declarados (quitar uno rompe el test).
#[test]
fn los_controles_se_distinguen_de_su_superficie() {
    use Token::*;
    let th = dark();
    // Superficie del botón vs cabecera (viewer_header/pane_header = bg.surface) y demás superficies adyacentes.
    for (nombre, bg) in [
        ("base", th.bg.base),
        ("surface", th.bg.surface),
        ("raised", th.bg.raised),
        ("overlay", th.bg.overlay),
    ] {
        let l = contrast(th.control.bg, bg);
        assert!(l >= 1.3, "control.bg/{nombre}: luminancia {l:.2} < 1,3");
        // Trazo del botón: ≥ 3:1 sobre la superficie.
        let b = contrast(th.control.border, bg);
        assert!(b >= 3.0, "control.border/{nombre}: {b:.2} < 3");
    }
    // Los estados siguen distinguibles entre sí y legibles.
    for bg in [th.control.bg, th.control.bg_hover, th.control.bg_pressed] {
        assert!(contrast(th.control.fg, bg) >= 4.5);
    }
    assert!(
        contrast(th.control.bg, th.control.bg_hover) >= 1.1
            && contrast(th.control.bg, th.control.bg_pressed) >= 1.1
    );
    assert!(
        contrast(th.control.bg, th.control.bg_disabled) >= 1.1
            && contrast(th.control.fg, th.control.fg_disabled) >= 1.5
    );
    // Las superficies estáticas NO cambian de brillo (FR-44).
    assert_eq!(
        (th.bg.base, th.bg.surface, th.bg.raised, th.bg.overlay),
        (0x111111, 0x171717, 0x1E1E1E, 0x262626)
    );
    // Pares declarados.
    for (f, b) in [
        (ControlFg, ControlBg),
        (ControlFg, ControlBgHover),
        (ControlFg, ControlBgPressed),
        (ControlBorder, BgSurface),
        (ControlBorder, BgOverlay),
    ] {
        assert!(
            PAIRS.iter().any(|p| p.fg == f && p.bg == b),
            "falta el par {f:?}/{b:?}"
        );
    }
    assert!(th.heights.hit_min >= 24.0 && th.heights.icon_button >= th.heights.hit_min);
}

#[test]
fn iconos_fr40_distintos_y_con_contraste() {
    use Token::*;
    let th = dark();
    let ic = [
        IconFile,
        IconLock,
        IconFolder,
        IconFolderSpecial,
        IconRust,
        IconHtml,
        IconCss,
        IconJs,
        IconTs,
        IconPython,
        IconJson,
        IconMarkdown,
        IconConfig,
        IconShell,
        IconImage,
        IconSql,
        IconNative,
        IconGo,
        IconJava,
        IconDocker,
    ];
    assert!(ic.len() >= 15);
    for t in ic {
        for bg in [BgSurface, BgRaised, Selection] {
            assert!(
                PAIRS.iter().any(|p| p.fg == t && p.bg == bg),
                "falta el par {t:?}/{bg:?}"
            );
            assert!(contrast(th.get(t), th.get(bg)) >= 3.0, "{t:?}/{bg:?}");
        }
    }
    // Unicidad: ninguna pareja de familias con el mismo color ni casi el mismo (distancia RGB >= 30).
    let rgb = |v: u32| {
        [
            (v >> 16 & 255) as f64,
            (v >> 8 & 255) as f64,
            (v & 255) as f64,
        ]
    };
    for (i, a) in ic.iter().enumerate() {
        for b in &ic[i + 1..] {
            let (x, y) = (rgb(th.get(*a)), rgb(th.get(*b)));
            let d = ((x[0] - y[0]).powi(2) + (x[1] - y[1]).powi(2) + (x[2] - y[2]).powi(2)).sqrt();
            assert!(d >= 30.0, "{a:?} y {b:?} demasiado parecidos ({d:.0})");
        }
    }
}

/// Story 76 (FR-58): la selección sin foco del árbol se distingue del hover (`bg.raised`) y de la superficie.
#[test]
fn selection_dim_se_distingue_del_hover_y_de_la_superficie() {
    let th = dark();
    let chan = |c: u32, s: u32| ((c >> s) & 0xFF) as i32;
    let diff = |a: u32, b: u32| {
        [16u32, 8, 0]
            .iter()
            .map(|s| (chan(a, *s) - chan(b, *s)).abs())
            .sum::<i32>()
    };
    assert!(
        diff(th.selection_dim, th.bg.raised) >= 10,
        "demasiado parecida al hover"
    );
    assert!(
        diff(th.selection_dim, th.bg.surface) >= 10,
        "demasiado parecida a la superficie"
    );
}

#[test]
fn tierra_reserva_el_fondo_mas_oscuro_para_la_terminal() {
    use agm_theme::{CLAY, DARK, EARTH};
    let base = luminance(EARTH.bg.base);
    assert!(luminance(DARK.bg.base) < base && base < luminance(CLAY.bg.base));
    for color in [
        EARTH.bg.base,
        EARTH.bg.surface,
        EARTH.bg.raised,
        EARTH.bg.overlay,
    ] {
        let [_, r, g, b] = color.to_be_bytes();
        assert!(r > g && g > b, "superficie cálida");
        assert!(luminance(EARTH.terminal.bg) < luminance(color));
    }
    assert!(luminance(EARTH.terminal.bg) < 0.01);
    for ink in &EARTH.terminal.ansi[1..] {
        assert!(contrast(*ink, EARTH.terminal.bg) >= 4.5);
    }
}

#[test]
fn mans_best_friend_conserva_el_marfil_y_la_barra_oscura() {
    let t = &agm_theme::MANS_BEST_FRIEND;
    for paper in [t.bg.base, t.terminal.bg] {
        let [_, r, g, b] = paper.to_be_bytes();
        assert!(r.abs_diff(g) <= 5 && g >= b && luminance(paper) > 0.9);
        assert!(contrast(t.status_bar.bg, paper) > 12.);
    }
    assert!(contrast(t.status_bar.fg_muted, t.status_bar.hover) >= 4.5);
    assert!(contrast(t.accent.base, t.bg.base) >= 4.5);
    assert!(contrast(t.status_bar.border, t.status_bar.bg) >= 3.);
}
