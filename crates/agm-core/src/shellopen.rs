//! Story 80 (FR-69, architecture §13.5, S199, R53): abre una URL `http(s)` en el navegador de Windows con
//! `ShellExecuteW("open")`, nunca por `cmd`/`start`. La validación se repite aquí aunque el detector ya la hizo:
//! `file:`, `javascript:`, `ms-*`, `\\host\x`, CR/LF, `%00`, hosts vacíos y > 2048 caracteres no llegan al sistema.

/// Longitud máxima de una URL aceptada.
pub const MAX_URL: usize = 2048;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenError {
    /// No empieza por `http://` o `https://`.
    Scheme,
    TooLong,
    /// Caracteres fuera de ASCII imprimible, o prohibidos (`" < > \` \`, `\`, blancos, `%00`).
    BadChar,
    /// Host vacío o con forma no válida (o con usuario embebido `usuario@`).
    Host,
    /// Solo hay abridor en Windows.
    Unsupported,
    /// Falló la llamada al sistema.
    Os(String),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::Scheme => write!(f, "esquema no permitido"),
            OpenError::TooLong => write!(f, "URL demasiado larga"),
            OpenError::BadChar => write!(f, "carácter no permitido en la URL"),
            OpenError::Host => write!(f, "host no válido"),
            OpenError::Unsupported => write!(f, "solo disponible en Windows"),
            OpenError::Os(e) => write!(f, "{e}"),
        }
    }
}

/// Valida una URL: `http|https` (sin distinguir mayúsculas), ≤ 2048, ASCII imprimible sin `" < > \` \`, `\` ni blancos,
/// sin `%00`, host no vacío (sin usuario embebido).
pub fn validate_url(url: &str) -> Result<(), OpenError> {
    if url.len() > MAX_URL {
        return Err(OpenError::TooLong);
    }
    let lower = url.to_ascii_lowercase();
    let rest = if lower.starts_with("https://") {
        &url[8..]
    } else if lower.starts_with("http://") {
        &url[7..]
    } else {
        return Err(OpenError::Scheme);
    };
    if !url
        .bytes()
        .all(|b| (0x21..=0x7e).contains(&b) && !matches!(b, b'"' | b'<' | b'>' | b'`' | b'\\'))
        || lower.contains("%00")
    {
        return Err(OpenError::BadChar);
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return Err(OpenError::Host);
    }
    let host = if let Some(r) = authority.strip_prefix('[') {
        r.split(']').next().unwrap_or("")
    } else {
        match authority.rsplit_once(':') {
            Some((h, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => h,
            Some((_, _)) => return Err(OpenError::Host),
            None => authority,
        }
    };
    let ok = host
        .bytes()
        .next()
        .is_some_and(|b| b.is_ascii_alphanumeric() || authority.starts_with('['))
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b':'));
    if ok {
        Ok(())
    } else {
        Err(OpenError::Host)
    }
}

/// Abre `url` en el navegador predeterminado. Fuera de Windows devuelve `Unsupported` (compila y pasa en WSL).
pub fn open_url(url: &str) -> Result<(), OpenError> {
    validate_url(url)?;
    imp::open(url)
}

/// Story 111 (FR-86): abre una CARPETA existente en el Explorador (`ShellExecuteW("open")`). Rechaza lo que no sea un
/// directorio existente o lleve caracteres de control; nunca pasa por `cmd`.
pub fn open_folder(dir: &std::path::Path) -> Result<(), OpenError> {
    let s = dir.to_string_lossy();
    if s.is_empty() || s.chars().any(char::is_control) {
        return Err(OpenError::BadChar);
    }
    if !dir.is_dir() {
        return Err(OpenError::Os("la carpeta no existe".into()));
    }
    imp::open(&s)
}

#[cfg(windows)]
mod imp {
    use super::OpenError;
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    pub fn open(url: &str) -> Result<(), OpenError> {
        let h = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                &HSTRING::from(url),
                None,
                None,
                SW_SHOWNORMAL,
            )
        };
        // ShellExecuteW devuelve un valor > 32 si tuvo éxito
        if h.0 as isize > 32 {
            Ok(())
        } else {
            Err(OpenError::Os(format!(
                "ShellExecuteW devolvió {}",
                h.0 as isize
            )))
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::OpenError;
    pub fn open(_url: &str) -> Result<(), OpenError> {
        Err(OpenError::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abrir_carpeta_rechaza_lo_inexistente_y_los_controles() {
        assert!(open_folder(std::path::Path::new("")).is_err());
        assert_eq!(
            open_folder(std::path::Path::new("C:\\x\ny")),
            Err(OpenError::BadChar)
        );
        let r = open_folder(std::path::Path::new("/no/existe/agm-111"));
        assert!(matches!(r, Err(OpenError::Os(_))), "{r:?}");
    }

    #[test]
    fn acepta_http_y_https() {
        for u in [
            "http://example.com",
            "https://example.com/a?b=1#c",
            "HTTPS://Example.com:8080/x",
            "https://[::1]:80/",
            "https://a-b.c_d.example.com/%C3%B1",
            "https://es.wikipedia.org/wiki/Rust_(x)",
        ] {
            assert_eq!(validate_url(u), Ok(()), "{u}");
        }
    }

    #[test]
    fn rechaza_esquemas_y_formas_peligrosas_r53() {
        assert_eq!(validate_url("file:///etc/passwd"), Err(OpenError::Scheme));
        assert_eq!(validate_url("javascript:alert(1)"), Err(OpenError::Scheme));
        assert_eq!(
            validate_url("ms-msdt:/id PCWDiagnostic"),
            Err(OpenError::Scheme)
        );
        assert_eq!(validate_url("\\\\host\\x"), Err(OpenError::Scheme));
        assert_eq!(validate_url("ftp://example.com"), Err(OpenError::Scheme));
        assert_eq!(validate_url(""), Err(OpenError::Scheme));
        for bad in [
            "https://example.com/\r\nx",
            "https://example.com/\n",
            "https://exa mple.com",
            "https://example.com/%00",
            "https://example.com/%00x",
            "https://ex\u{e9}.com",
            "https://example.com/\"",
            "https://example.com/<",
            "https://example.com/>",
            "https://example.com/`",
            "https://example.com\\x",
            "https://example.com/\u{7f}",
        ] {
            assert_eq!(validate_url(bad), Err(OpenError::BadChar), "{bad:?}");
        }
        for bad in [
            "https://",
            "http://",
            "https:///x",
            "https://?x",
            "https://:80/",
            "https://user@evil.com/",
            "https://@/x",
            "https://-a.com",
            "https://a.com:/x",
        ] {
            assert_eq!(validate_url(bad), Err(OpenError::Host), "{bad:?}");
        }
        let long = format!("https://e.com/{}", "a".repeat(MAX_URL));
        assert_eq!(validate_url(&long), Err(OpenError::TooLong));
    }

    #[cfg(not(windows))]
    #[test]
    fn fuera_de_windows_no_abre_nada() {
        assert_eq!(open_url("https://example.com"), Err(OpenError::Unsupported));
        assert_eq!(open_url("file:///etc/passwd"), Err(OpenError::Scheme));
    }
}
