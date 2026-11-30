//! Resolución de enlaces del Markdown renderizado (story 102, FR-67/69, AC5). Pura y sin E/S: decide QUÉ es un enlace y
//! si está permitido; abrirlo es cosa de quien aloja la vista (`MdContext::on_link`).
//!
//! Reglas (todo lo que no cumple devuelve `None` y el clic no hace nada):
//! - `#ancla` salta al encabezado con ese `id` (la vista lo resuelve sola; nunca llega a `on_link`).
//! - `http(s)://host…` sin espacios, sin caracteres de control y de longitud acotada (FR-69).
//! - Ruta relativa, ruta absoluta o `file:` (FR-67): solo si, normalizada léxicamente (sin `..` que escape), queda DENTRO
//!   de `base_dir`. Sin `base_dir` no hay ruta que abrir. `file://otro-equipo/…` (UNC) tampoco.
//! - Cualquier otro esquema (`javascript:`, `data:`, `mailto:`, `ms-…:`…) se ignora.
use std::path::{Component, Path, PathBuf};

/// Longitud máxima admitida de un destino de enlace.
pub const MAX_LINK_LEN: usize = 2048;

/// Destino ya validado de un enlace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    /// Encabezado del propio documento (`id` ya decodificado).
    Anchor(String),
    /// Archivo o carpeta DENTRO de `base_dir`; `fragment` = lo que seguía a `#` (p. ej. un encabezado del destino).
    Path {
        path: PathBuf,
        fragment: Option<String>,
    },
    /// URL `http(s)` validada.
    Web(String),
}

/// Decodifica `%XX` (UTF-8 estricto); `None` si la secuencia es inválida.
fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Esquema del destino (`http`, `javascript`…) si lo tiene. Una sola letra (`C:\x`) es una unidad de disco, no esquema.
fn scheme(url: &str) -> Option<&str> {
    let (s, _) = url.split_once(':')?;
    let first_ok = s.chars().next().is_some_and(|c| c.is_ascii_alphabetic());
    let rest_ok = s
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    (first_ok && rest_ok && s.len() > 1).then_some(s)
}

/// URL web válida: `//` + host no vacío y de caracteres admitidos; sin `\`, espacios ni `<>"`.
fn web_ok(url: &str) -> bool {
    let Some((_, rest)) = url.split_once("://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or(host);
    !host.is_empty()
        && !url.contains(['\\', ' ', '<', '>', '"'])
        && host
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']' | '_'))
}

/// Normaliza sin tocar el disco: quita `.`, resuelve `..`. `None` si `..` sale de la raíz de la propia ruta.
fn normalize(p: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    Some(out)
}

/// `file:` → ruta de texto (`file:///C:/x` → `C:/x`; `file:///home/u` → `/home/u`; `file:rel` → `rel`). `None` si lleva
/// un equipo remoto en la autoridad.
fn file_uri_path(url: &str) -> Option<String> {
    let rest = &url[url.find(':')? + 1..];
    let path = if let Some(r) = rest.strip_prefix("//") {
        let (auth, path) = r.split_at(r.find('/').unwrap_or(r.len()));
        if !(auth.is_empty() || auth.eq_ignore_ascii_case("localhost")) {
            return None;
        }
        path.to_string()
    } else {
        rest.to_string()
    };
    let b = path.as_bytes();
    // `/C:/x` → `C:/x`
    if b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' {
        return Some(path[1..].to_string());
    }
    Some(path)
}

fn path_target(raw: &str, base: Option<&Path>) -> Option<LinkTarget> {
    let base = normalize(base?)?;
    let (body, fragment) = match raw.split_once('#') {
        Some((b, f)) => (b, Some(percent_decode(f)?).filter(|f| !f.is_empty())),
        None => (raw, None),
    };
    let body = body.split('?').next().unwrap_or(body);
    let body = percent_decode(body)?;
    if body.is_empty() || body.contains('\0') {
        return None;
    }
    let p = Path::new(&body);
    let anchored = p.is_absolute()
        || p.has_root()
        || p.components()
            .next()
            .is_some_and(|c| matches!(c, Component::Prefix(_)));
    let joined = if anchored {
        p.to_path_buf()
    } else {
        base.join(p)
    };
    let path = normalize(&joined)?;
    path.starts_with(&base)
        .then_some(LinkTarget::Path { path, fragment })
}

/// Clasifica y valida un destino de enlace. `None` = no hacer nada.
pub fn resolve_link(url: &str, base_dir: Option<&Path>) -> Option<LinkTarget> {
    let url = url.trim();
    if url.is_empty() || url.len() > MAX_LINK_LEN || url.chars().any(char::is_control) {
        return None;
    }
    if let Some(id) = url.strip_prefix('#') {
        return percent_decode(id)
            .filter(|s| !s.is_empty())
            .map(LinkTarget::Anchor);
    }
    match scheme(url) {
        Some(s) if s.eq_ignore_ascii_case("http") || s.eq_ignore_ascii_case("https") => {
            web_ok(url).then(|| LinkTarget::Web(url.to_string()))
        }
        Some(s) if s.eq_ignore_ascii_case("file") => path_target(&file_uri_path(url)?, base_dir),
        Some(_) => None,
        None => path_target(url, base_dir),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> PathBuf {
        PathBuf::from(if cfg!(windows) {
            r"C:\proy\docs"
        } else {
            "/proy/docs"
        })
    }

    fn rel(p: &str) -> PathBuf {
        base().join(p)
    }

    #[test]
    fn ancla_salta_al_encabezado() {
        assert_eq!(
            resolve_link("#guía-de-atajos", None),
            Some(LinkTarget::Anchor("guía-de-atajos".into()))
        );
        assert_eq!(
            resolve_link("#gu%C3%ADa", None),
            Some(LinkTarget::Anchor("guía".into()))
        );
        assert_eq!(resolve_link("#", None), None);
        assert_eq!(resolve_link("#%FF", None), None);
    }

    #[test]
    fn http_y_https_validos() {
        for u in [
            "http://a.io",
            "https://example.com/p?q=1#x",
            "HTTPS://A.b:8080/x",
        ] {
            assert_eq!(
                resolve_link(u, None),
                Some(LinkTarget::Web(u.into())),
                "{u}"
            );
        }
        for u in [
            "https://",
            "http:///x",
            "https://a b.com",
            "https://a.com/<x>",
            "http:example.com",
            "https://a\\b",
        ] {
            assert_eq!(resolve_link(u, Some(&base())), None, "{u}");
        }
    }

    #[test]
    fn esquemas_peligrosos_no_hacen_nada() {
        for u in [
            "javascript:alert(1)",
            "JavaScript:alert(1)",
            "data:text/html,<b>x</b>",
            "vbscript:x",
            "mailto:a@b.c",
            "ms-settings:network",
            "ftp://x.org/f",
            "tel:123",
        ] {
            assert_eq!(resolve_link(u, Some(&base())), None, "{u}");
        }
    }

    #[test]
    fn relativo_abre_dentro_de_base() {
        let b = base();
        assert_eq!(
            resolve_link("./a.md", Some(&b)),
            Some(LinkTarget::Path {
                path: rel("a.md"),
                fragment: None
            })
        );
        assert_eq!(
            resolve_link("sub/dir/../b%20c.md#sec%C3%B3n", Some(&b)),
            Some(LinkTarget::Path {
                path: rel("sub").join("b c.md"),
                fragment: Some("secón".into())
            })
        );
        assert_eq!(
            resolve_link("a.md?x=1", Some(&b)),
            Some(LinkTarget::Path {
                path: rel("a.md"),
                fragment: None
            })
        );
    }

    #[test]
    fn relativo_que_escapa_de_base_se_ignora() {
        let b = base();
        for u in [
            "../x.md",
            "a/../../x.md",
            "../../../../../etc/passwd",
            "sub/../..",
        ] {
            assert_eq!(resolve_link(u, Some(&b)), None, "{u}");
        }
        // sin base no hay nada que abrir
        assert_eq!(resolve_link("./a.md", None), None);
    }

    #[test]
    fn absolutas_solo_dentro_de_base() {
        let b = base();
        let inside = rel("x.md");
        let s = inside.to_string_lossy().replace('\\', "/");
        assert_eq!(
            resolve_link(&s, Some(&b)),
            Some(LinkTarget::Path {
                path: inside,
                fragment: None
            })
        );
        for u in ["/etc/passwd", "/proy/otra/x.md"] {
            assert_eq!(resolve_link(u, Some(&b)), None, "{u}");
        }
        if cfg!(windows) {
            for u in [
                r"C:\Windows\win.ini",
                "C:/Windows/win.ini",
                r"\\srv\share\x",
            ] {
                assert_eq!(resolve_link(u, Some(&b)), None, "{u}");
            }
        }
    }

    #[test]
    fn file_uri_solo_si_cae_dentro_de_base() {
        let b = base();
        let inside = rel("a.md");
        let uri = if cfg!(windows) {
            "file:///C:/proy/docs/a.md"
        } else {
            "file:///proy/docs/a.md"
        };
        assert_eq!(
            resolve_link(uri, Some(&b)),
            Some(LinkTarget::Path {
                path: inside.clone(),
                fragment: None
            })
        );
        assert_eq!(
            resolve_link("file:./a.md", Some(&b)),
            Some(LinkTarget::Path {
                path: inside,
                fragment: None
            })
        );
        for u in [
            "file:///etc/passwd",
            "file://servidor/share/a.md",
            "file:///proy/docs/../../etc/passwd",
            "file://",
        ] {
            assert_eq!(resolve_link(u, Some(&b)), None, "{u}");
        }
        if cfg!(windows) {
            assert_eq!(resolve_link("file:///C:/Windows/win.ini", Some(&b)), None);
        }
    }

    #[test]
    fn entradas_hostiles() {
        let b = base();
        assert_eq!(resolve_link("", Some(&b)), None);
        assert_eq!(resolve_link("   ", Some(&b)), None);
        assert_eq!(resolve_link("a\0b", Some(&b)), None);
        assert_eq!(resolve_link("a%00b.md", Some(&b)), None);
        assert_eq!(resolve_link("a\nb.md", Some(&b)), None);
        assert_eq!(resolve_link("%ZZ", Some(&b)), None);
        let largo = format!("https://a.com/{}", "x".repeat(MAX_LINK_LEN));
        assert_eq!(resolve_link(&largo, Some(&b)), None);
    }

    /// QA 102: variantes de ofuscación y de ruta que no deben escapar de `base_dir` ni colar esquemas.
    #[test]
    fn qa_ofuscaciones_de_ruta_y_esquema() {
        let b = base();
        for u in [
            "%2e%2e/x.md",
            "%2E%2E/%2e%2e/x.md",
            "a/%2e%2e/%2e%2e/x.md",
            "..%2fx.md",
            "a/..%2f..%2fx.md",
            "%2e%2e%2f%2e%2e%2fetc/passwd",
            "FILE:///etc/passwd",
            "File://srv/share/a.md",
            "file:////srv/share/a.md",
            "file://localhost/etc/passwd",
            "file:///proy/docs%2f..%2f..%2fetc/passwd",
            "//srv/share/x",
            "JaVaScRiPt:alert(1)",
            " javascript:alert(1)",
            "java\tscript:alert(1)",
            "javascript\u{0}:alert(1)",
            "javascript&colon;alert(1)x:y",
            "DaTa:text/html,x",
            "vbscript:msgbox",
            "%6a%61%76%61script:alert(1)",
        ] {
            // `%6a…script:` no es un esquema: se trata como ruta relativa; jamás puede salir de base.
            match resolve_link(u, Some(&b)) {
                None => {}
                Some(LinkTarget::Path { path, .. }) => {
                    assert!(path.starts_with(&b), "{u} escapó: {path:?}");
                    assert!(!u.to_ascii_lowercase().starts_with("file"), "{u}");
                }
                other => panic!("{u} -> {other:?}"),
            }
        }
        // los que sí deben ser None de forma estricta
        for u in [
            "%2e%2e/x.md",
            "..%2fx.md",
            "FILE:///etc/passwd",
            "file:////srv/share/a.md",
            "file://localhost/etc/passwd",
            "//srv/share/x",
            "JaVaScRiPt:alert(1)",
            "DaTa:text/html,x",
        ] {
            assert_eq!(resolve_link(u, Some(&b)), None, "{u}");
        }
        // el esquema en mayúsculas de http y file se acepta igual
        assert!(matches!(
            resolve_link("HtTp://a.io", None),
            Some(LinkTarget::Web(_))
        ));
        let uri = if cfg!(windows) {
            "FILE:///C:/proy/docs/a.md"
        } else {
            "FILE:///proy/docs/a.md"
        };
        assert!(matches!(
            resolve_link(uri, Some(&b)),
            Some(LinkTarget::Path { .. })
        ));
    }

    #[test]
    fn qa_windows_unc_unidades_y_barras() {
        if !cfg!(windows) {
            return;
        }
        let b = base();
        for u in [
            r"\\srv\share\x",
            r"\\?\C:\Windows\win.ini",
            r"\\.\C:\x",
            r"..\x.md",
            r"a\..\..\x.md",
            "..%5cx.md",
            "D:/x.md",
            "D:x.md",
            "C:x.md",
            "file:///D:/x.md",
            "file://srv/C$/x.md",
            "file:////srv/share/x.md",
        ] {
            assert_eq!(resolve_link(u, Some(&b)), None, "{u}");
        }
        // misma unidad, distinta capitalización de la ruta base: sigue dentro
        assert!(resolve_link("file:///c:/proy/docs/a.md", Some(&b)).is_some());
    }
}
