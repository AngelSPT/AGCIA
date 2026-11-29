//! Formateo ÚNICO de rutas para insertarlas en una terminal (story 59, S105; lo usan FR-41 y FR-47). Puro y sin E/S.
//! Nunca se construye una cadena de shell para EJECUTAR: son bytes que se escriben en la entrada de la terminal, así que
//! el objetivo es que el shell las lea como UN solo argumento literal, sin expandir ni ejecutar nada.

/// Shell de una terminal Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WinShell {
    PowerShell,
    Cmd,
}

/// Comillas simples POSIX: `'` -> `'\''`. Todo lo demás (espacios, `$`, `;`, `` ` ``, saltos de línea, Unicode) es literal.
/// El NUL no existe en una ruta y se descarta.
pub fn quote_posix(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for c in s.chars() {
        match c {
            '\0' => {}
            '\'' => out.push_str("'\\''"),
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// Entrecomillado para un shell de Windows. PowerShell: comillas simples (literal total) duplicando `'` y también las
/// comillas tipográficas, que PowerShell trata como comilla simple. cmd: comillas dobles; `"` no puede aparecer en una
/// ruta de Windows y, si llega, se duplica. Limitación conocida de cmd: `%VAR%` se expande incluso entre comillas.
pub fn quote_windows(s: &str, shell: WinShell) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    match shell {
        WinShell::PowerShell => {
            out.push('\'');
            for c in s.chars() {
                match c {
                    '\0' => {}
                    '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' => {
                        out.push(c);
                        out.push(c);
                    }
                    c => out.push(c),
                }
            }
            out.push('\'');
        }
        WinShell::Cmd => {
            out.push('"');
            for c in s.chars() {
                match c {
                    '\0' => {}
                    '"' => out.push_str("\"\""),
                    c => out.push(c),
                }
            }
            out.push('"');
        }
    }
    out
}

fn comps(p: &str, windows: bool) -> Vec<String> {
    p.split(|c| c == '/' || (windows && c == '\\'))
        .filter(|c| !c.is_empty() && *c != ".")
        .map(|c| {
            if windows {
                c.to_lowercase()
            } else {
                c.to_string()
            }
        })
        .collect()
}

/// Ruta de `item` relativa a `root` (separada por `/`) si está DENTRO de `root` (por componentes, no por prefijo de texto);
/// `None` si está fuera o si alguno de los dos lleva `..`. `item == root` da `.`. En Windows (`windows = true`) no distingue
/// mayúsculas y acepta `\`; el resultado conserva el texto original de `item`.
pub fn relativize(root: &str, item: &str, windows: bool) -> Option<String> {
    let sep = |c: char| c == '/' || (windows && c == '\\');
    let (r, i) = (comps(root, windows), comps(item, windows));
    if r.iter().chain(i.iter()).any(|c| c == "..") || i.len() < r.len() || i[..r.len()] != r[..] {
        return None;
    }
    // Mismo reparto que `comps` pero sobre el texto original (conserva mayúsculas).
    let orig: Vec<&str> = item
        .split(sep)
        .filter(|c| !c.is_empty() && *c != ".")
        .collect();
    let rest = &orig[r.len()..];
    Some(if rest.is_empty() {
        ".".to_string()
    } else {
        rest.join("/")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOSTILES: &[&str] = &[
        "a b",
        "it's",
        "$(touch /tmp/pwn)",
        "`id`",
        "a;b&c|d",
        "x\ny",
        "\"q\"",
        "-rf",
        "ñandú ç 日本",
        "~/x",
        "*?[a]",
        "\\n",
        "a'; rm -rf ~; echo '",
        "''",
        "$HOME",
        "!!",
        "#c",
        "a\tb",
    ];

    #[test]
    fn posix_es_literal_con_printf() {
        for h in HOSTILES {
            let q = quote_posix(h);
            let out = std::process::Command::new("sh")
                .arg("-c")
                .arg(format!("printf %s {q}"))
                .output()
                .expect("sh");
            assert_eq!(String::from_utf8(out.stdout).unwrap(), *h, "{h:?} -> {q}");
            // y ningún efecto lateral
            assert!(!std::path::Path::new("/tmp/pwn").exists() || *h != "$(touch /tmp/pwn)");
        }
    }

    #[test]
    fn posix_forma() {
        assert_eq!(quote_posix("a b"), "'a b'");
        assert_eq!(quote_posix("it's"), r"'it'\''s'");
        assert_eq!(quote_posix("a\0b"), "'ab'");
    }

    #[test]
    fn windows_formas() {
        assert_eq!(
            quote_windows(r"C:\a b\it's.png", WinShell::PowerShell),
            r"'C:\a b\it''s.png'"
        );
        assert_eq!(
            quote_windows("a\u{2019}b", WinShell::PowerShell),
            "'a\u{2019}\u{2019}b'"
        );
        assert_eq!(quote_windows("a$(x)`b", WinShell::PowerShell), "'a$(x)`b'");
        assert_eq!(
            quote_windows(r"C:\a b\c.png", WinShell::Cmd),
            r#""C:\a b\c.png""#
        );
        assert_eq!(quote_windows("a\"b&c", WinShell::Cmd), "\"a\"\"b&c\"");
    }

    #[test]
    fn relativiza_por_componentes() {
        assert_eq!(
            relativize("/home/u/p", "/home/u/p/src/a b.rs", false).as_deref(),
            Some("src/a b.rs")
        );
        assert_eq!(
            relativize("/home/u/p/", "/home/u/p", false).as_deref(),
            Some(".")
        );
        assert_eq!(
            relativize("/home/u/p", "/home/u/pp/a", false),
            None,
            "prefijo de texto no es dentro"
        );
        assert_eq!(relativize("/home/u/p", "/home/u/p/../q", false), None);
        assert_eq!(relativize("/home/u/p", "/etc/passwd", false), None);
        assert_eq!(
            relativize("/home/U/p", "/home/u/p/a", false),
            None,
            "POSIX distingue mayúsculas"
        );
        assert_eq!(
            relativize(r"C:\Users\A\p", r"c:\users\a\P\Src\x.rs", true).as_deref(),
            Some("Src/x.rs")
        );
        assert_eq!(relativize(r"C:\Users\A\p", r"C:\Users\A\pp\x", true), None);
        assert_eq!(relativize(r"C:\p", r"D:\p\x", true), None);
    }
}
