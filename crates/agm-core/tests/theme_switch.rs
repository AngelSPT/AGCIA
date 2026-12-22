//! QA story 99 (R76/S277/S278): conmutación real de tema (con el tema de prueba `ThemeId::Test`, feature `test-theme`)
//! y comprobación de que las cachés del core con color resuelto se invalidan. Proceso de test propio: no compite con
//! los tests unitarios que asumen el Oscuro.
use agm_core::term::{ansi, def_bg, def_fg, indexed, rgb3};
use agm_core::viewer::{Highlighter, IncHighlighter};
use agm_theme::{active, generation, set_active, ThemeId};
use std::time::Duration;

const RS: &str = "fn main() { let x = 42; // fin\n}\n";

fn colores(hl: &mut Highlighter) -> Vec<(std::ops::Range<usize>, u32)> {
    RS.lines().flat_map(|l| hl.line(l)).collect()
}

#[test]
fn conmutar_invalida_term_syntect_y_editor() {
    set_active(ThemeId::Dark);
    let g0 = generation();
    let (bg0, fg0, a3, i40) = (def_bg(), def_fg(), ansi(3), indexed(40));
    assert_eq!(bg0, rgb3(active().terminal.bg));
    let spans_dark = colores(&mut Highlighter::new("a.rs", ""));
    assert!(!spans_dark.is_empty());
    let v: Vec<String> = RS.lines().map(str::to_string).collect();
    let mut inc = IncHighlighter::new("a.rs", "");
    assert!(inc.advance(&mut |i| v.get(i).cloned(), v.len(), Duration::from_secs(5)));
    let inc_dark = inc.spans(0).cloned();
    assert!(
        !inc.sync_theme(),
        "sin cambio de tema no hay nada que rehacer"
    );
    assert_eq!(inc.valid(), v.len());

    assert!(set_active(ThemeId::Test));
    assert_eq!(generation(), g0 + 1);
    // terminal: la paleta (y las respuestas OSC 4/10/11) resuelven con el tema nuevo
    assert_eq!(def_bg(), (4, 5, 6));
    assert_ne!(def_fg(), fg0);
    assert_eq!(ansi(3), (0x0D, 0x0E, 0x0F));
    assert_ne!(ansi(3), a3);
    assert_eq!(indexed(3), ansi(3));
    assert_eq!(indexed(40), i40, "el cubo 6x6x6 no depende del tema");
    // syntect: un resaltador nuevo usa el tema nuevo
    let spans_test = colores(&mut Highlighter::new("a.rs", ""));
    assert_ne!(spans_test, spans_dark, "el resaltado debe cambiar de color");
    // editor: el resaltador incremental detecta el cambio, descarta lo calculado y recalcula con colores nuevos
    assert!(inc.sync_theme());
    assert_eq!(
        inc.valid(),
        0,
        "lo calculado con el tema anterior se descarta"
    );
    assert!(inc.advance(&mut |i| v.get(i).cloned(), v.len(), Duration::from_secs(5)));
    assert_ne!(inc.spans(0).cloned(), inc_dark);
    assert!(!inc.sync_theme());

    // Los cuatro temas de álbum deben actualizar también un archivo ya abierto.
    for id in [
        ThemeId::MansBestFriend,
        ThemeId::Data,
        ThemeId::Teselia,
        ThemeId::Musu,
    ] {
        assert!(set_active(id));
        let theme = active();
        assert_eq!(def_bg(), rgb3(theme.terminal.bg));
        assert_eq!(def_fg(), rgb3(theme.terminal.fg));
        for (i, color) in theme.terminal.ansi.iter().enumerate() {
            assert_eq!(ansi(i), rgb3(*color));
        }
        assert!(inc.sync_theme());
        assert!(inc.advance(&mut |i| v.get(i).cloned(), v.len(), Duration::from_secs(5)));
        let spans = inc.spans(0).unwrap();
        assert!(spans.iter().any(|(_, c)| *c == theme.syntax.keyword));
        assert!(spans.iter().any(|(_, c)| *c == theme.syntax.function));
        assert!(spans.iter().any(|(_, c)| *c == theme.syntax.number));
    }

    // vuelta al Oscuro: idénticos a antes
    assert!(set_active(ThemeId::Dark));
    assert_eq!((def_bg(), def_fg(), ansi(3)), (bg0, fg0, a3));
    assert_eq!(colores(&mut Highlighter::new("a.rs", "")), spans_dark);
}
