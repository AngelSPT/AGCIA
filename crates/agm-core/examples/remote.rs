//! Modo `--bench remote` headless (sin UI): abre una ConPTY (opcionalmente con tmux) y la conduce desde un fichero de comandos.
//! Uso (Windows): remote.exe [--cmd bash] [--no-tmux] [--socket agm-test-x] --remote-file cmds.txt
//! Comandos (una línea cada uno, el fichero se sondea): `w <texto>` (admite \r \n \e \\), `dump <ruta>` (texto de la rejilla +
//! línea `ALT_SCREEN=true|false`), `sleep <ms>`, `quit`.
#[cfg(windows)]
use agm_core::conpty::{ConPty, ConptyApi};
#[cfg(windows)]
use agm_core::pty::{tmux_argv, Spec};
#[cfg(windows)]
use agm_core::session::TermSession;
#[cfg(windows)]
use std::time::Duration;

#[cfg(windows)]
fn unesc(s: &str) -> Vec<u8> {
    let mut o = vec![];
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('r') => o.push(b'\r'),
                Some('n') => o.push(b'\n'),
                Some('e') => o.push(0x1b),
                Some(x) => o.extend(x.to_string().bytes()),
                None => o.push(b'\\'),
            }
        } else {
            o.extend(c.to_string().bytes());
        }
    }
    o
}

#[cfg(windows)]
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let get = |k: &str| {
        a.iter()
            .position(|x| x == k)
            .and_then(|i| a.get(i + 1))
            .cloned()
    };
    let cmd = get("--cmd").unwrap_or_else(|| "bash".into());
    let file = get("--remote-file").expect("--remote-file");
    let socket = get("--socket").unwrap_or_else(|| format!("agm-test-{}", std::process::id()));
    let no_tmux = a.iter().any(|x| x == "--no-tmux");
    let argv = if no_tmux {
        vec![cmd]
    } else {
        tmux_argv(&socket, None, "remote-0", &[&cmd])
    };
    let spec = Spec::new(120, 30, "/tmp", argv);
    let api = ConptyApi::load().expect("conpty.dll");
    let s = TermSession::open(
        spec.cols,
        spec.rows,
        Box::new(move |d, e| ConPty::open(&api, &spec, d, e)),
    )
    .expect("ConPty");
    let mut done = 0usize;
    loop {
        let txt = std::fs::read_to_string(&file).unwrap_or_default();
        let lines: Vec<&str> = txt.lines().collect();
        for l in lines.iter().skip(done) {
            let (op, arg) = l.split_once(' ').unwrap_or((l, ""));
            match op {
                "w" => s.write(&unesc(arg)),
                "sleep" => std::thread::sleep(Duration::from_millis(arg.parse().unwrap_or(0))),
                "dump" => {
                    let t = format!("{}ALT_SCREEN={}\n", s.screen_text(), s.is_alt_screen());
                    let _ = std::fs::write(arg, t);
                }
                "quit" => {
                    s.close();
                    if !no_tmux {
                        let _ = std::process::Command::new("wsl.exe")
                            .args(["-d", "Ubuntu", "--", "tmux", "-L", &socket, "kill-server"])
                            .output();
                    }
                    return;
                }
                _ => {}
            }
        }
        done = lines.len();
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// ConPTY solo existe en Windows: en otras plataformas el ejemplo compila (clippy/`--all-targets`) pero no hace nada.
#[cfg(not(windows))]
fn main() {
    eprintln!("remote: ejemplo solo para Windows (ConPTY)");
}
