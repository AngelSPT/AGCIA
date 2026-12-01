//! Codificación de teclas especiales a bytes de terminal (xterm). Las teclas de TEXTO no pasan por aquí:
//! llegan por `EntityInputHandler` (WM_CHAR / IME) para que las teclas muertas y AltGr no salgan duplicadas.
use alacritty_terminal::term::TermMode;
use gpui::{KeyDownEvent, Keystroke};

/// ¿La tecla produce texto que Windows entrega además por WM_CHAR (→ `replace_text_in_range`)?
/// Alt solo (WM_SYSCHAR) y Ctrl solo no llegan por WM_CHAR, así que se quedan en `on_key_down`.
/// Ctrl+Alt = AltGr: sí produce WM_CHAR.
pub fn is_text_key(ks: &Keystroke) -> bool {
    let m = &ks.modifiers;
    let text_mods = (!m.control && !m.alt) || (m.control && m.alt);
    text_mods && !m.platform && ks.key_char.as_deref().is_some_and(|s| !s.is_empty())
}

/// Chord de una pulsación (nombres de GPUI), para consultar la tabla efectiva de atajos.
pub fn chord_of(ks: &Keystroke) -> Option<agm_core::shortcuts::KeyChord> {
    let m = &ks.modifiers;
    agm_core::shortcuts::KeyChord::from_keystroke(m.control, m.alt, m.shift, m.platform, &ks.key)
}

/// Story 107: ¿la pulsación es el atajo vigente del ajuste de línea? (`Alt+Shift+Z` por defecto, o el reasignado; `Alt+Z` sigue
/// valiendo mientras no se reasigne: alias oculto, `shortcuts::HIDDEN_ALIASES`.)
pub fn is_wrap_chord(ks: &Keystroke) -> bool {
    chord_of(ks)
        .is_some_and(|c| agm_core::shortcuts::is_active_chord(agm_core::shortcuts::TOGGLE_WRAP, &c))
}

/// Story 107: traduce la pulsación según los atajos reasignados (S286). `None` = sin cambios (lo habitual: sin
/// reasignaciones no cuesta nada). Si es el atajo nuevo de un comando, devuelve la pulsación de su atajo POR DEFECTO, de modo
/// que `WorkspaceView::on_key` aplica sus guardas de foco y ámbito de siempre. Si es el atajo por defecto de un comando que
/// se movió, devuelve una pulsación sin tecla (no activa nada y no se consume: sigue su camino). `Ctrl+Alt` con carácter es
/// AltGr (texto): nunca se traduce.
pub fn remap_event(ev: &KeyDownEvent) -> Option<KeyDownEvent> {
    use agm_core::shortcuts::{is_altgr_text, remap_active, Remap};
    let ks = &ev.keystroke;
    let m = &ks.modifiers;
    if is_altgr_text(m.control, m.alt, ks.key_char.as_deref()) {
        return None;
    }
    let chord = chord_of(ks)?;
    match remap_active(&chord) {
        Remap::Same => None,
        Remap::To(d) => {
            let mut e = ev.clone();
            e.keystroke.modifiers.control = d.ctrl;
            e.keystroke.modifiers.alt = d.alt;
            e.keystroke.modifiers.shift = d.shift;
            e.keystroke.modifiers.platform = false;
            e.keystroke.key = d.key;
            e.keystroke.key_char = None;
            Some(e)
        }
        Remap::Freed => {
            let mut e = ev.clone();
            e.keystroke.key = String::new();
            e.keystroke.key_char = None;
            Some(e)
        }
    }
}

/// Story 107 (QA): un atajo POR DEFECTO liberado (su comando se movió) con Ctrl+Mayús+letra no debe llegar a la PTY: `encode_key`
/// ignora Mayús en Ctrl+letra y mandaría el control de Ctrl+letra (^D = EOF cierra el shell, ^C interrumpe…). Se consume.
pub fn swallow_freed(ks: &Keystroke) -> bool {
    let m = &ks.modifiers;
    m.control && m.shift && !m.alt && !m.platform && ks.key.chars().count() == 1
}

pub fn encode_key(ks: &Keystroke, mode: TermMode) -> Option<Vec<u8>> {
    let m = &ks.modifiers;
    if m.platform {
        return None;
    }
    let key = ks.key.as_str();
    let md = 1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.control as u8;
    let csi = |c: char| -> Vec<u8> {
        if md > 1 {
            format!("\x1b[1;{md}{c}").into_bytes()
        } else if mode.contains(TermMode::APP_CURSOR) {
            format!("\x1bO{c}").into_bytes()
        } else {
            format!("\x1b[{c}").into_bytes()
        }
    };
    let tilde = |n: u8| -> Vec<u8> {
        if md > 1 {
            format!("\x1b[{n};{md}~").into_bytes()
        } else {
            format!("\x1b[{n}~").into_bytes()
        }
    };
    let v = match key {
        // Shift+Enter ⇒ ESC CR (nueva línea en claude); Alt+Enter igual.
        "enter" => {
            if m.shift || m.alt {
                b"\x1b\r".to_vec()
            } else {
                b"\r".to_vec()
            }
        }
        // Backspace ⇒ DEL
        "backspace" => {
            if m.alt {
                b"\x1b\x7f".to_vec()
            } else if m.control {
                b"\x08".to_vec()
            } else {
                b"\x7f".to_vec()
            }
        }
        "tab" => {
            if m.shift {
                b"\x1b[Z".to_vec()
            } else {
                b"\t".to_vec()
            }
        }
        "escape" => b"\x1b".to_vec(),
        "up" => csi('A'),
        "down" => csi('B'),
        "right" => csi('C'),
        "left" => csi('D'),
        "home" => csi('H'),
        "end" => csi('F'),
        "pageup" => tilde(5),
        "pagedown" => tilde(6),
        "delete" => tilde(3),
        "insert" => tilde(2),
        "f1" | "f2" | "f3" | "f4" => {
            let c = (b'P' + key.as_bytes()[1] - b'1') as char;
            if md > 1 {
                format!("\x1b[1;{md}{c}").into_bytes()
            } else {
                format!("\x1bO{c}").into_bytes()
            }
        }
        "f5" => tilde(15),
        "f6" => tilde(17),
        "f7" => tilde(18),
        "f8" => tilde(19),
        "f9" => tilde(20),
        "f10" => tilde(21),
        "f11" => tilde(23),
        "f12" => tilde(24),
        _ => {
            let mut out = Vec::new();
            let single = key.chars().count() == 1;
            if m.control && single {
                let c = key.chars().next().unwrap().to_ascii_lowercase();
                let b = match c {
                    'a'..='z' => c as u8 - b'a' + 1,
                    '@' | ' ' | '2' => 0,
                    '[' | '3' => 0x1b,
                    '\\' | '4' => 0x1c,
                    ']' | '5' => 0x1d,
                    '^' | '6' => 0x1e,
                    '_' | '7' | '-' => 0x1f,
                    '8' => 0x7f,
                    _ => return None,
                };
                if m.alt {
                    out.push(0x1b);
                }
                out.push(b);
                return Some(out);
            }
            if key == "space" {
                if m.control {
                    return Some(vec![0]);
                }
                if m.alt {
                    out.push(0x1b);
                }
                out.push(b' ');
                return Some(out);
            }
            let text = match &ks.key_char {
                Some(s) if !s.is_empty() => s.clone(),
                _ if single => key.to_string(),
                _ => return None,
            };
            if m.alt {
                out.push(0x1b);
            }
            out.extend_from_slice(text.as_bytes());
            return Some(out);
        }
    };
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Modifiers;

    fn ks(key: &str, key_char: Option<&str>, m: Modifiers) -> Keystroke {
        Keystroke {
            modifiers: m,
            key: key.into(),
            key_char: key_char.map(String::from),
        }
    }

    #[test]
    fn chord_liberado_ctrl_shift_letra_se_consume() {
        let cs = Modifiers {
            control: true,
            shift: true,
            ..Default::default()
        };
        assert!(swallow_freed(&ks("d", None, cs)));
        // sin Mayús o con tecla especial no se consume: sigue su camino de siempre
        let c = Modifiers {
            control: true,
            ..Default::default()
        };
        assert!(!swallow_freed(&ks("d", None, c)));
        assert!(!swallow_freed(&ks("f5", None, cs)));
    }

    #[test]
    fn especiales() {
        let n = Modifiers::default();
        let sh = Modifiers {
            shift: true,
            ..Default::default()
        };
        let all = TermMode::empty();
        assert_eq!(encode_key(&ks("enter", None, sh), all).unwrap(), b"\x1b\r");
        assert_eq!(encode_key(&ks("enter", None, n), all).unwrap(), b"\r");
        assert_eq!(encode_key(&ks("backspace", None, n), all).unwrap(), b"\x7f");
        assert_eq!(encode_key(&ks("up", None, n), all).unwrap(), b"\x1b[A");
        assert_eq!(
            encode_key(&ks("up", None, n), TermMode::APP_CURSOR).unwrap(),
            b"\x1bOA"
        );
    }

    /// Story 56 / QA 57 D3: Ctrl+Alt+flecha se codifica como xterm (`CSI 1;7 C/D`, modificador 1+2+4); no es de AGCIA que el
    /// readline por defecto de bash no lo tenga enlazado (muestra «C»/«D» sueltas): se enlaza en `~/.inputrc`.
    #[test]
    fn ctrl_alt_flecha_es_xterm_1_7() {
        let ca = Modifiers {
            control: true,
            alt: true,
            ..Default::default()
        };
        let all = TermMode::empty();
        assert_eq!(
            encode_key(&ks("right", None, ca), all).unwrap(),
            b"\x1b[1;7C"
        );
        assert_eq!(
            encode_key(&ks("left", None, ca), all).unwrap(),
            b"\x1b[1;7D"
        );
        assert!(
            !is_text_key(&ks("right", None, ca)),
            "una flecha no produce texto: no hay WM_CHAR"
        );
    }

    #[test]
    fn teclas_de_texto_van_por_el_input_handler() {
        let n = Modifiers::default();
        let altgr = Modifiers {
            control: true,
            alt: true,
            ..Default::default()
        };
        let alt = Modifiers {
            alt: true,
            ..Default::default()
        };
        let ctrl = Modifiers {
            control: true,
            ..Default::default()
        };
        assert!(is_text_key(&ks("a", Some("a"), n)));
        assert!(is_text_key(&ks("2", Some("@"), altgr))); // AltGr
        assert!(!is_text_key(&ks("a", Some("a"), alt))); // Alt+a: WM_SYSCHAR, va por keydown
        assert!(!is_text_key(&ks("c", Some("c"), ctrl)));
        assert!(!is_text_key(&ks("enter", None, n)));
    }
}
