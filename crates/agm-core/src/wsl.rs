//! Único punto por el que se construyen las líneas de comandos de `wsl.exe` (story 08, ronda 3).
//!
//! Regla: **ningún dato de usuario (ruta, nombre de sesión, socket) entra jamás en una línea de shell**.
//! Se usa `wsl.exe -d <distro> --exec <programa> <args…>`: `--exec` ejecuta el programa sin shell
//! (comprobado: `$(…)`, backticks, `$VAR`, `"`, `\`, `'`, `;`, `|`, `&`, `#`, espacios y Unicode llegan literales).
//! La capa Windows (`CreateProcessW`) exige escapar cada argumento con las reglas de MSVC: [`quote_win_arg`].
//! El `cmd` configurado por el usuario sí es un comando de shell a propósito, pero va como UN argumento de
//! `bash -lc` y nunca lleva rutas ni nombres de carpeta.
use std::process::Command;

/// Escapa un argumento según las reglas de `CommandLineToArgvW` / MSVC (comillas y barras invertidas).
pub fn quote_win_arg(a: &str) -> String {
    if !a.is_empty() && !a.contains([' ', '\t', '\n', '\x0b', '"']) {
        return a.to_string();
    }
    let mut out = String::from("\"");
    let mut backslashes = 0usize;
    for c in a.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                // las barras previas a una comilla se duplican y la comilla se escapa
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    // las barras finales preceden a la comilla de cierre: se duplican
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
    out
}

/// Script fijo (sin datos de usuario) que entra en la carpeta recibida como `$1` y ejecuta el resto sin shell.
/// Se usa en lugar de `wsl.exe --cd`: `--cd` reinterpreta su valor y una carpeta con `"` rompe (comprobado con una
/// prueba real: `chdir(.../dq\)` y un `bash -c` espurio). Con esto la ruta es un argumento posicional más.
pub const CD_SCRIPT: &str = "cd -- \"$1\" && shift && exec \"$@\"";

/// Argumentos (sin `wsl.exe`) de `wsl.exe -d <distro> --exec [bash -c CD_SCRIPT agm-cd <cwd>] <argv…>`.
pub fn exec_args(distro: &str, cwd: &str, argv: &[String]) -> Vec<String> {
    let mut a: Vec<String> = vec!["-d".into(), distro.into(), "--exec".into()];
    if !cwd.is_empty() {
        a.extend(["bash", "-c", CD_SCRIPT, "agm-cd"].map(String::from));
        a.push(cwd.into());
    }
    a.extend(argv.iter().cloned());
    a
}

/// Línea de comandos Windows completa (para `CreateProcessW`) de [`exec_args`].
pub fn exec_cmdline(distro: &str, cwd: &str, argv: &[String]) -> String {
    std::iter::once("wsl.exe".to_string())
        .chain(exec_args(distro, cwd, argv))
        .map(|a| quote_win_arg(&a))
        .collect::<Vec<_>>()
        .join(" ")
}

/// `Command` de `wsl.exe -d <distro> --exec <argv…>` (std aplica las reglas de MSVC por sí mismo).
/// En Windows se le añade `CREATE_NO_WINDOW`.
pub fn exec_command(distro: &str, argv: &[&str]) -> Command {
    let argv: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
    let mut c = agm_git::proc::command("wsl.exe");
    c.args(exec_args(distro, "", &argv));
    c
}

/// Un argumento para tmux: tmux trata un argumento que termina en `;` como separador de comandos
/// (`\;` lo hace literal), así que un dato que acabe en `;` se escribe con una barra delante.
pub fn tmux_arg(s: &str) -> String {
    if let Some(base) = s.strip_suffix(';') {
        format!("{base}\\;")
    } else {
        s.to_string()
    }
}

/// Escapa `#` como `##` en un valor que tmux expande como formato (`new -s/-n/-c`, `rename-session`, `display`,
/// `set-option -F`…): sin esto `#(cmd)` se ejecutaría. Defensa en profundidad: los nombres ya se validan al cargar.
pub fn tmux_fmt_escape(s: &str) -> String {
    s.replace('#', "##")
}

/// `true` si la ruta no se puede comprobar/guardar de forma fiable (saltos de línea o NUL).
pub fn has_control(s: &str) -> bool {
    s.chars().any(|c| c == '\n' || c == '\r' || c == '\0')
}

const HEX_PREFIX: &str = "hex:";

/// Valor con el que se guarda una carpeta en la opción tmux `@agm_cwd`. `tmux set-option` altera `$` (lo escapa:
/// `a$b` queda `a\$b`, comprobado) y el formato de `list-sessions` usa `|` como separador, así que una ruta con
/// `$`, `|` o caracteres de control se guarda como `hex:<utf-8 en hexadecimal>`; el resto, tal cual.
pub fn encode_cwd(p: &str) -> String {
    if p.chars().any(|c| c == '$' || c == '|' || c.is_control()) {
        format!(
            "{HEX_PREFIX}{}",
            p.bytes().map(|b| format!("{b:02x}")).collect::<String>()
        )
    } else {
        p.to_string()
    }
}

/// Inversa de [`encode_cwd`]; un valor sin prefijo (o un hex mal formado) se devuelve como está.
pub fn decode_cwd(v: &str) -> String {
    let Some(h) = v.strip_prefix(HEX_PREFIX) else {
        return v.to_string();
    };
    let b: Option<Vec<u8>> = (0..h.len())
        .step_by(2)
        .map(|i| h.get(i..i + 2).and_then(|x| u8::from_str_radix(x, 16).ok()))
        .collect();
    b.and_then(|b| String::from_utf8(b).ok())
        .unwrap_or_else(|| v.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Referencia: `CommandLineToArgvW` / MSVCRT para un solo argumento ya tokenizado.
    fn parse(line: &str) -> Vec<String> {
        let cs: Vec<char> = line.chars().collect();
        let (mut i, mut out) = (0, vec![]);
        loop {
            while i < cs.len() && (cs[i] == ' ' || cs[i] == '\t') {
                i += 1;
            }
            if i >= cs.len() {
                return out;
            }
            let (mut cur, mut inq) = (String::new(), false);
            loop {
                let mut bs = 0;
                while i < cs.len() && cs[i] == '\\' {
                    bs += 1;
                    i += 1;
                }
                if i < cs.len() && cs[i] == '"' {
                    cur.extend(std::iter::repeat_n('\\', bs / 2));
                    if bs % 2 == 1 {
                        cur.push('"');
                    } else {
                        inq = !inq;
                    }
                    i += 1;
                    continue;
                }
                cur.extend(std::iter::repeat_n('\\', bs));
                if i >= cs.len() || (!inq && (cs[i] == ' ' || cs[i] == '\t')) {
                    break;
                }
                cur.push(cs[i]);
                i += 1;
            }
            out.push(cur);
        }
    }

    pub const HOSTILE: &[&str] = &[
        "/tmp/a b",
        "/tmp/c$(touch /tmp/X) d",
        "/tmp/`touch /tmp/X`",
        "/tmp/$HOME",
        "/tmp/q\"uo",
        "/tmp/back\\slash",
        "/tmp/trail\\",
        "/tmp/two\\\\",
        "/tmp/s'q",
        "/tmp/semi;colon",
        "/tmp/pipe|x",
        "/tmp/amp&x",
        "/tmp/ha#sh",
        "/tmp/ñandú",
        "/tmp/日本",
        "/tmp/a\\\"b c\\",
        "",
        "/tmp/end;",
        "/tmp/end\\;",
        "/tmp/p|q",
        "/tmp/dol$a",
    ];

    #[test]
    fn quote_ida_y_vuelta() {
        for h in HOSTILE {
            let line = format!("wsl.exe {} {}", quote_win_arg(h), quote_win_arg("fin"));
            assert_eq!(
                parse(&line),
                vec!["wsl.exe".to_string(), h.to_string(), "fin".to_string()],
                "{h:?} -> {line}"
            );
        }
    }

    #[test]
    fn cmdline_usa_exec_y_nunca_deja_la_ruta_suelta() {
        let argv: Vec<String> = ["tmux", "-L", "s", "new", "-A", "-s", "x"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        for h in HOSTILE.iter().filter(|h| !h.is_empty()) {
            let l = exec_cmdline("Ubuntu", h, &argv);
            let p = parse(&l);
            assert_eq!(
                &p[..8],
                ["wsl.exe", "-d", "Ubuntu", "--exec", "bash", "-c", CD_SCRIPT, "agm-cd"],
                "{l}"
            );
            assert_eq!(p[8], *h, "{l}");
            assert_eq!(&p[9..], &argv[..]);
            assert!(!p.contains(&"--".to_string()) && !p.contains(&"--cd".to_string()));
        }
        assert_eq!(
            parse(&exec_cmdline("Ubuntu", "", &argv))[3..],
            ["--exec".to_string()]
                .iter()
                .chain(argv.iter())
                .cloned()
                .collect::<Vec<_>>()[..]
        );
    }

    #[test]
    fn cwd_en_tmux_ida_y_vuelta() {
        for h in HOSTILE {
            assert_eq!(decode_cwd(&encode_cwd(h)), *h);
        }
        assert_eq!(encode_cwd("/tmp/a b"), "/tmp/a b");
        assert!(
            encode_cwd("/tmp/x$HOME").starts_with("hex:")
                && !encode_cwd("/tmp/x$HOME").contains('$')
        );
        assert!(!encode_cwd("/tmp/a|b").contains('|'));
    }

    #[test]
    fn tmux_arg_escapa_punto_y_coma_final() {
        assert_eq!(tmux_arg("a;"), "a\\;");
        assert_eq!(tmux_arg("a\\;"), "a\\\\;");
        assert_eq!(tmux_arg("a;b"), "a;b");
        assert_eq!(tmux_arg(";"), "\\;");
    }
}
