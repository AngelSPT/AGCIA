//! Story 38 (S54, riesgo 12): los pares de la barra de título propia están declarados en `PAIRS` con su mínimo (el
//! estado inactivo atenúa a `fg.muted` y no baja de 3:1) y los tokens nuevos de medida son los de la maqueta.
use agm_theme::{contrast, dark, Min, PAIRS};

#[test]
fn la_barra_de_titulo_declara_sus_pares_nfr8() {
    use agm_theme::Token::*;
    let th = dark();
    let casos = [
        (FgSecondary, BgBase, Min::Text),            // nombre del proyecto
        (FgMuted, BgBase, Min::Component),           // glifos en reposo e inactiva
        (FgPrimary, BgRaised, Min::Component),       // glifos con hover
        (FgPrimary, BgSurface, Min::Component),      // glifos pulsados
        (StatusErrorFg, StatusErrorTint, Min::Text), // cerrar con hover/pulsado
        (StatusErrorFg, BgBase, Min::Component),
        (AccentBase, BgBase, Min::Component), // anillo de foco de teclado
    ];
    for (fg, bg, min) in casos {
        let p = PAIRS
            .iter()
            .find(|p| p.fg == fg && p.bg == bg && (p.min == min || p.min == Min::Text))
            .unwrap_or_else(|| panic!("par {fg:?}/{bg:?} sin declarar"));
        assert!(
            p.ratio(th) >= min.ratio(),
            "{fg:?}/{bg:?} {:.2}:1",
            p.ratio(th)
        );
    }
    assert!(contrast(th.status.error.fg, th.status.error.tint) >= 5.1);
    assert_eq!(
        (
            th.heights.title_bar,
            th.widths.window_button,
            th.borders.glyph
        ),
        (32.0, 46.0, 1.5)
    );
}
