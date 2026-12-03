//! Recorte de la fuente para la vista previa del editor (story 144, FR-99): se previsualiza como mucho `max` bytes, cortando
//! en un salto de línea (o, si no hay ninguno, en el límite de carácter anterior) para no partir un bloque a medias.

/// Devuelve el prefijo de `text` de como mucho `max` bytes y si se recortó. Nunca parte un carácter UTF-8; si hay un `\n`
/// en el prefijo, corta justo después del último (así la última línea queda entera).
pub fn clip_source(text: &str, max: usize) -> (&str, bool) {
    if text.len() <= max {
        return (text, false);
    }
    let mut cut = max;
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    let head = &text[..cut];
    match head.rfind('\n') {
        Some(i) => (&head[..=i], true),
        None => (head, true),
    }
}

#[cfg(test)]
mod tests {
    use super::clip_source;

    #[test]
    fn dentro_del_limite_no_recorta() {
        assert_eq!(clip_source("abc\ndef", 7), ("abc\ndef", false));
        assert_eq!(clip_source("", 0), ("", false));
    }

    #[test]
    fn corta_tras_el_ultimo_salto_de_linea() {
        assert_eq!(clip_source("aa\nbb\ncc\n", 7), ("aa\nbb\n", true));
        assert_eq!(clip_source("aa\nbb\ncc\n", 6), ("aa\nbb\n", true));
    }

    #[test]
    fn sin_saltos_corta_en_limite_de_caracter() {
        // «ñ» ocupa 2 bytes: con max=3 el corte cae dentro de la segunda
        let (s, cut) = clip_source("ñññ", 3);
        assert!(cut);
        assert_eq!(s, "ñ");
        assert_eq!(clip_source("abcdef", 0), ("", true));
    }
}
