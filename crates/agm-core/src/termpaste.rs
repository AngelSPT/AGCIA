//! Pegar en una terminal (story 60, FR-41 b/c, S88): lógica PURA (sin E/S ni UI) de qué se pega y con qué bytes.
//!
//! - Prioridad por contexto (S88): archivos (`CF_HDROP`) > texto > imagen. Los agentes usan el pegado
//!   de AGCIA también en pantalla alterna. Las demás aplicaciones conservan S336.
//! - Texto: bracketed paste si la aplicación lo activó (DEC 2004); si no, texto plano con `\r`. Nunca se añade Intro.
//! - Rutas (archivos o el PNG de una captura): cada una entre comillas simples POSIX (`pathfmt::quote_posix`) y unidas por un
//!   espacio, sin Intro. Una ruta con caracteres de control (salto de línea, ESC…) se OMITE (y se cuenta): en un terminal sin
//!   bracketed paste un `\n` dentro de las comillas ejecutaría la línea a medias.
use crate::claude::AgentId;
use crate::model::to_wsl;
use crate::pathfmt::{quote_posix, relativize};
use crate::tree::Root;
use crate::treeops::ClipItem;

/// Qué contenido del portapapeles se pega.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Files,
    Text,
    Image,
    Nothing,
}

/// Prioridad S88 para una terminal: `CF_HDROP` primero, luego texto, luego imagen.
pub fn pick(files: bool, text: bool, image: bool) -> Source {
    if files {
        Source::Files
    } else if text {
        Source::Text
    } else if image {
        Source::Image
    } else {
        Source::Nothing
    }
}

/// Bytes a escribir en la PTY para pegar `text`: `\r\n`/`\n` -> `\r`; con bracketed paste va entre `ESC[200~` y `ESC[201~`.
/// QA 60 D1: en AMBOS modos se quitan los caracteres de control (salvo Tab y el CR de los saltos de línea), DEL y los C1
/// (U+0080..U+009F): un `ESC[201~` embebido no puede cerrar el pegado antes de tiempo ni colar órdenes, y sin bracketed paste un
/// `^C`, `ESC`, `^D`… del portapapeles no llega como tecla a la aplicación (xterm hace lo mismo con los controles).
pub fn text_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let t: String = text
        .replace("\r\n", "\r")
        .replace('\n', "\r")
        .chars()
        .filter(|c| *c == '\t' || *c == '\r' || !(c.is_control()))
        .collect();
    if bracketed {
        let mut v = b"\x1b[200~".to_vec();
        v.extend_from_slice(t.as_bytes());
        v.extend_from_slice(b"\x1b[201~");
        v
    } else {
        t.into_bytes()
    }
}

/// Texto a insertar para `paths` (rutas POSIX ya traducidas): cada una entrecomillada, separadas por un espacio. Devuelve también
/// cuántas se omitieron por llevar caracteres de control.
pub fn paths_text(paths: &[String]) -> (String, usize) {
    let ok: Vec<String> = paths
        .iter()
        .filter(|p| !p.is_empty() && !p.chars().any(char::is_control))
        .map(|p| quote_posix(p))
        .collect();
    (ok.join(" "), paths.len() - ok.len())
}

/// Story 61 (FR-47, S124): forma en que se inserta cada ruta POSIX al SOLTAR archivos en una terminal. Relativa al directorio del
/// proyecto (`project_dir`, el de la pestaña, no el cwd vivo del shell) si el elemento está dentro; absoluta si está fuera, si el
/// proyecto no tiene carpeta o si `absolute` (Shift al soltar). Una relativa que empieza por `-` lleva `./` para que un comando no
/// la lea como opción. El entrecomillado (y la omisión de rutas con controles) lo hace luego [`paths_text`].
pub fn drop_paths(project_dir: &str, paths: &[String], absolute: bool) -> Vec<String> {
    paths
        .iter()
        .map(|p| {
            match (!absolute && !project_dir.trim().is_empty())
                .then(|| relativize(project_dir, p, false))
                .flatten()
            {
                Some(r) if r.starts_with('-') => format!("./{r}"),
                Some(r) => r,
                None => p.clone(),
            }
        })
        .collect()
}

/// Story 157 (S337): como [`drop_paths`] pero relativa al cwd vivo del panel (`cwd`, p. ej. `pane_current_path`) si está
/// debajo de él. Si `cwd` es `None` o está vacío (sin respuesta) cae a la raíz del proyecto (`root`, comportamiento anterior).
/// Si el elemento está fuera del cwd pero dentro de la raíz, no se usa el cwd: se conserva la relativa a la raíz solo cuando
/// no hay cwd; con cwd conocido y elemento fuera de él la ruta queda ABSOLUTA (una relativa a la raíz sería falsa desde el
/// cwd). `./` si empieza por `-`; `absolute` (Mayús) fuerza absoluta.
pub fn drop_paths_cwd(
    cwd: Option<&str>,
    root: &str,
    paths: &[String],
    absolute: bool,
) -> Vec<String> {
    match cwd.filter(|c| !c.trim().is_empty()) {
        Some(c) => drop_paths(c, paths, absolute),
        None => drop_paths(root, paths, absolute),
    }
}

/// Estado observado al pulsar Ctrl+V. Nunca se deduce el proceso del título de la ventana.
#[derive(Debug, PartialEq, Eq)]
pub struct PasteContext {
    pub alt: bool,
    pub command: String,
}

impl PasteContext {
    pub fn parse(out: &str) -> Option<Self> {
        let line = out.strip_suffix('\n').unwrap_or(out);
        let (alt, command) = line.trim_end_matches('\r').split_once('\t')?;
        let alt = match alt {
            "0" => false,
            "1" => true,
            _ => return None,
        };
        if command.chars().any(char::is_control) {
            return None;
        }
        Some(Self {
            alt,
            command: command.into(),
        })
    }
}

fn paste_agent(command: &str) -> Option<AgentId> {
    crate::sessions::command_agent(command).filter(|a| {
        matches!(
            a,
            AgentId::Claude | AgentId::Antigravity | AgentId::Codex | AgentId::OpenCode
        )
    })
}

/// El lanzamiento puede incluir opciones. El nombre de proceso que da tmux no las incluye.
pub fn launch_agent(cmd: &str) -> Option<AgentId> {
    paste_agent(cmd.split_whitespace().next()?)
}

/// S351. Un editor abierto dentro del panel de un agente conserva su propio Ctrl+V.
pub fn paste_for_agent(context: Option<&PasteContext>, launch: Option<AgentId>) -> bool {
    let Some(ctx) = context else {
        return launch.is_some();
    };
    let command = ctx.command.as_str();
    if paste_agent(command).is_some() {
        return true;
    }
    // Algunos lanzadores muestran el intérprete o la versión de Claude. Se exige
    // además que AGCIA haya creado el panel para ese agente.
    match command {
        "" | "node" | "nodejs" | "bun" => launch.is_some(),
        _ => {
            launch == Some(AgentId::Claude)
                && command.split('.').count() == 3
                && command
                    .split('.')
                    .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        }
    }
}

/// Qué hace `Ctrl+V` fuera de un agente (FR-112, S336).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CtrlV {
    /// Pegar el portapapeles (comportamiento de siempre).
    Paste,
    /// Enviar `^V` (0x16) a la aplicación: usa pantalla alterna (vim, less…) y gestiona sus propios pegados.
    SendCtrlV,
}

/// Decisión de `Ctrl+V` según `alternate_on` de tmux (`alt`; `None` = desconocido). Con la aplicación en pantalla alterna
/// ⇒ [`CtrlV::SendCtrlV`]; con `Some(false)` o `None` ⇒ el comportamiento actual: pegar si el portapapeles tiene datos y,
/// si no, `^V` (S88).
pub fn ctrl_v_action(alt: Option<bool>, clipboard_has_data: bool) -> CtrlV {
    if alt == Some(true) || !clipboard_has_data {
        CtrlV::SendCtrlV
    } else {
        CtrlV::Paste
    }
}

/// S336: líneas de `text` (`\r\n`, `\n` y `\r` separan; una última línea vacía tras el salto final no cuenta).
pub fn line_count(text: &str) -> usize {
    let t = text.replace("\r\n", "\n").replace('\r', "\n");
    let t = t.strip_suffix('\n').unwrap_or(&t);
    if t.is_empty() {
        0
    } else {
        t.split('\n').count()
    }
}

/// S336: `Some(líneas)` si hay que pedir confirmación antes de pegar `text` (≥ 2 líneas y `enabled`). `bracketed` se
/// IGNORA a propósito (QA 156 H2, coherente con `promptins::needs_confirm`): bajo tmux el modo BRACKETED_PASTE del emulador
/// exterior no refleja el de la aplicación interna (`cat` dio `bracketed=true`), así que no garantiza que cada `\n` no sea un
/// Intro. Decisión que sustituye a la de §18/S336 («sin bracketed paste»); para un panel que NO pase por tmux, el
/// consumidor puede usar [`needs_confirm_trusting`].
pub fn needs_confirm(text: &str, bracketed: bool, enabled: bool) -> Option<usize> {
    needs_confirm_trusting(text, bracketed, false, enabled)
}

/// Como [`needs_confirm`] pero con `bracketed_reliable = true` el flag `bracketed` sí exime de confirmar (panel sin tmux por
/// medio, donde el modo del emulador es el de la aplicación).
pub fn needs_confirm_trusting(
    text: &str,
    bracketed: bool,
    bracketed_reliable: bool,
    enabled: bool,
) -> Option<usize> {
    if !enabled || (bracketed && bracketed_reliable) {
        return None;
    }
    let n = line_count(text);
    (n >= 2).then_some(n)
}

/// Tope de rutas que una sola inserción por arrastre puede escribir en el terminal (story 78, S180).
pub const MAX_DROP_PATHS: usize = 256;

/// Recorta `paths` a [`MAX_DROP_PATHS`]. Devuelve cuántas se descartaron (0 = no hizo falta).
pub fn cap_drop(paths: &mut Vec<String>) -> usize {
    let extra = paths.len().saturating_sub(MAX_DROP_PATHS);
    paths.truncate(MAX_DROP_PATHS);
    extra
}

/// Rutas POSIX (dentro de la distro) de los elementos del portapapeles de archivos: `C:\x` -> `/mnt/c/x`, los de WSL ya son POSIX.
/// Devuelve también cuántos no se pudieron traducir.
pub fn posix_paths(items: &[ClipItem]) -> (Vec<String>, usize) {
    let mut out = Vec::new();
    let mut bad = 0;
    for it in items {
        let p = match &it.root {
            Root::Local { .. } => to_wsl("", &it.full),
            Root::Wsl { .. } => Some(it.full.clone()),
        };
        match p {
            Some(p) => out.push(p),
            None => bad += 1,
        }
    }
    (out, bad)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirma_multilinea_aunque_el_flag_diga_bracketed() {
        let t = "a\nb\nc\nd\ne";
        assert_eq!(needs_confirm(t, false, true), Some(5));
        assert_eq!(
            needs_confirm(t, true, true),
            Some(5),
            "tmux: flag no fiable"
        );
        assert_eq!(needs_confirm(t, false, false), None);
        assert_eq!(needs_confirm("una", false, true), None);
        assert_eq!(needs_confirm("una\n", false, true), None);
        assert_eq!(needs_confirm("a\r\nb", false, true), Some(2));
        assert_eq!(needs_confirm("", false, true), None);
    }

    #[test]
    fn needs_confirm_trusting_respeta_bracketed_solo_si_es_fiable() {
        let t = "a\nb";
        assert_eq!(needs_confirm_trusting(t, true, true, true), None);
        assert_eq!(needs_confirm_trusting(t, true, false, true), Some(2));
        assert_eq!(needs_confirm_trusting(t, false, true, true), Some(2));
    }

    #[test]
    fn pegado_de_agentes_sigue_al_proceso_activo() {
        for command in [
            "codex",
            "codex-cli",
            "/usr/bin/claude",
            "agy",
            "antigravity",
            "opencode",
            "opencode-cli",
        ] {
            for alt in [0, 1] {
                let ctx = PasteContext::parse(&format!("{alt}\t{command}\r\n")).unwrap();
                assert_eq!(ctx.alt, alt == 1);
                assert!(paste_for_agent(Some(&ctx), None), "{command}");
            }
        }
        let codex = launch_agent("/opt/bin/codex --full-auto");
        assert!(paste_for_agent(None, codex));
        for command in [
            "vim",
            "nvim",
            "nano",
            "less",
            "bash",
            "gemini",
            "my-codex",
            "codex extra",
        ] {
            let ctx = PasteContext::parse(&format!("1\t{command}")).unwrap();
            assert!(!paste_for_agent(Some(&ctx), codex), "{command}");
            assert_eq!(ctrl_v_action(Some(ctx.alt), true), CtrlV::SendCtrlV);
        }
        for command in ["node", "2.1.330"] {
            let ctx = PasteContext::parse(&format!("1\t{command}")).unwrap();
            assert!(!paste_for_agent(Some(&ctx), launch_agent("bash")));
            assert!(paste_for_agent(
                Some(&ctx),
                launch_agent("claude --model x")
            ));
        }
        for bad in ["", "1", "2\tcodex", "1\tcodex\n0\tvim", "1\tvim\tcodex"] {
            assert_eq!(PasteContext::parse(bad), None);
        }
    }

    #[test]
    fn ctrl_v_alt_va_a_la_aplicacion() {
        assert_eq!(ctrl_v_action(Some(true), true), CtrlV::SendCtrlV);
        assert_eq!(ctrl_v_action(Some(false), true), CtrlV::Paste);
        assert_eq!(ctrl_v_action(None, true), CtrlV::Paste);
        assert_eq!(ctrl_v_action(None, false), CtrlV::SendCtrlV, "como hoy");
        assert_eq!(ctrl_v_action(Some(false), false), CtrlV::SendCtrlV);
    }

    #[test]
    fn drop_paths_cwd_relativa_al_cwd_o_a_la_raiz() {
        let p = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            drop_paths_cwd(Some("/p/src"), "/p", &p(&["/p/src/a.rs"]), false),
            ["a.rs"]
        );
        assert_eq!(
            drop_paths_cwd(Some("/p/other"), "/p", &p(&["/p/src/a.rs"]), false),
            ["/p/src/a.rs"],
            "fuera del cwd: absoluta"
        );
        assert_eq!(
            drop_paths_cwd(None, "/p", &p(&["/p/src/a.rs"]), false),
            ["src/a.rs"]
        );
        assert_eq!(
            drop_paths_cwd(Some(" "), "/p", &p(&["/p/src/a.rs"]), false),
            ["src/a.rs"]
        );
        assert_eq!(
            drop_paths_cwd(Some("/p/src"), "/p", &p(&["/p/src/a.rs"]), true),
            ["/p/src/a.rs"]
        );
        assert_eq!(
            drop_paths_cwd(Some("/p"), "/p", &p(&["/p/-x"]), false),
            ["./-x"]
        );
    }

    #[test]
    fn drop_paths_cwd_hostiles_no_inyectan() {
        let p = vec!["/p/a\nrm -rf ~".to_string(), "/p/-x".to_string()];
        let r = drop_paths_cwd(Some("/p"), "/p", &p, false);
        let (txt, omitted) = paths_text(&r);
        assert_eq!(omitted, 1, "el salto de línea se omite");
        assert_eq!(txt, "'./-x'");
    }

    #[test]
    fn qa157_drop_paths_cwd_siempre_entrecomilla_y_no_inyecta() {
        let cwd = "/p/src";
        let nombres = [
            "/p/src/a b.rs",
            "/p/src/it's",
            "/p/src/$(touch x)",
            "/p/src/`id`",
            "/p/src/a;b&c|d",
            "/p/src/ñandú-é.rs",
            "/p/src/-rf",
            "/p/src/../../etc/passwd",
            "/p/srcx/o.rs",
        ];
        let v: Vec<String> = nombres.iter().map(|s| s.to_string()).collect();
        let r = drop_paths_cwd(Some(cwd), "/p", &v, false);
        assert_eq!(r[0], "a b.rs");
        assert_eq!(r[6], "./-rf");
        assert_eq!(r[7], "/p/src/../../etc/passwd", "con `..` no se relativiza");
        assert_eq!(
            r[8], "/p/srcx/o.rs",
            "hermano con prefijo de texto: absoluta"
        );
        let (txt, omitidas) = paths_text(&r);
        assert_eq!(omitidas, 0);
        assert!(txt.contains("'a b.rs'") && txt.contains("'./-rf'"));
        assert!(
            txt.contains("'it'\\''s'") && txt.contains("'$(touch x)'") && txt.contains("'`id`'")
        );
        assert!(txt.contains("'a;b&c|d'") && txt.contains("'ñandú-é.rs'"));
        let con_nl = vec!["/p/src/a\nb".to_string(), "/p/src/ok".to_string()];
        let (t2, o2) = paths_text(&drop_paths_cwd(Some(cwd), "/p", &con_nl, false));
        assert_eq!((t2.as_str(), o2), ("'ok'", 1));
        assert_eq!(
            drop_paths_cwd(Some("/p/src/"), "/p", &["/p/src/a".to_string()], false),
            ["a"]
        );
        assert_eq!(
            drop_paths_cwd(Some("/p/src"), "/p", &["/p/src".to_string()], false),
            ["."]
        );
    }

    #[test]
    fn qa157_line_count_bordes() {
        assert_eq!(line_count("a\rb\rc"), 3);
        assert_eq!(line_count("\n"), 0);
        assert_eq!(line_count("a\n\nb"), 3);
        assert_eq!(
            needs_confirm("a\n\n", false, true),
            Some(2),
            "línea vacía real"
        );
    }

    #[test]
    fn el_tope_de_256_rutas_recorta_y_cuenta() {
        let mut v: Vec<String> = (0..300).map(|i| format!("/a/{i}")).collect();
        assert_eq!(cap_drop(&mut v), 44);
        assert_eq!(v.len(), 256);
        assert_eq!(v[255], "/a/255", "se conservan las primeras, en orden");
        let mut v: Vec<String> = (0..256).map(|i| format!("/a/{i}")).collect();
        assert_eq!(cap_drop(&mut v), 0);
        assert_eq!(v.len(), 256);
    }

    fn item(root: Root, full: &str) -> ClipItem {
        ClipItem {
            root,
            full: full.into(),
        }
    }

    #[test]
    fn prioridad_archivos_texto_imagen() {
        assert_eq!(pick(true, true, true), Source::Files);
        assert_eq!(pick(false, true, true), Source::Text);
        assert_eq!(pick(false, false, true), Source::Image);
        assert_eq!(pick(false, false, false), Source::Nothing);
    }

    #[test]
    fn texto_plano_y_entre_corchetes_sin_intro_anadido() {
        assert_eq!(text_bytes("a\r\nb\nc", false), b"a\rb\rc");
        assert_eq!(
            text_bytes("hola", false),
            b"hola",
            "sin salto final no se añade Intro"
        );
        assert_eq!(text_bytes("hola", true), b"\x1b[200~hola\x1b[201~");
        // un cierre embebido no puede terminar el pegado antes: se quita el ESC
        let v = text_bytes("x\x1b[201~rm -rf ~\n", true);
        assert_eq!(v, b"\x1b[200~x[201~rm -rf ~\r\x1b[201~");
        assert_eq!(v.windows(6).filter(|w| *w == b"\x1b[201~").count(), 1);
    }

    #[test]
    fn controles_se_quitan_en_ambos_modos() {
        // QA 60 D1: sin bracketed paste tampoco llegan ESC, ^C, ^D, DEL ni C1 como teclas
        let hostil = "a\x1b[201~b\x03c\x04d\x7fe\u{9b}f\tg\r\nh\0";
        for br in [false, true] {
            let v = text_bytes(hostil, br);
            let body: &[u8] = if br { &v[6..v.len() - 6] } else { &v };
            assert_eq!(
                std::str::from_utf8(body).unwrap(),
                "a[201~bcdef\tg\rh",
                "bracketed={br}"
            );
        }
    }

    #[test]
    fn cien_kb_con_tildes_llegan_integros() {
        let line = "áéíóú ñ ü — línea de prueba 0123456789\n";
        let text = line.repeat(100 * 1024 / line.len() + 1);
        assert!(text.len() >= 100 * 1024);
        let v = text_bytes(&text, true);
        let body = &v[6..v.len() - 6];
        assert_eq!(
            String::from_utf8(body.to_vec()).unwrap(),
            text.replace('\n', "\r")
        );
    }

    #[test]
    fn rutas_hostiles_no_inyectan() {
        let (s, skipped) = paths_text(&[
            "/mnt/c/a b/ñandú $(rm -rf ~) `x`; 'q'.png".into(),
            "/tmp/ok.png".into(),
        ]);
        assert_eq!(skipped, 0);
        assert_eq!(
            s,
            "'/mnt/c/a b/ñandú $(rm -rf ~) `x`; '\\''q'\\''.png' '/tmp/ok.png'"
        );
        assert!(!s.contains('\n') && !s.contains('\r'));
    }

    #[test]
    fn rutas_con_saltos_de_linea_o_escape_se_omiten() {
        let (s, skipped) = paths_text(&[
            "/tmp/a\nrm -rf ~".into(),
            "/tmp/b\x1b[201~".into(),
            "/tmp/c\r".into(),
            "/tmp/ok".into(),
            String::new(),
        ]);
        assert_eq!(skipped, 4);
        assert_eq!(s, "'/tmp/ok'");
        assert_eq!(paths_text(&[]), (String::new(), 0));
    }

    #[test]
    fn soltar_relativas_dentro_absolutas_fuera_o_con_shift() {
        let p = [
            "/home/u/p/src/a b.rs".to_string(),
            "/etc/hosts".to_string(),
            "/home/u/pp/x".to_string(),
            "/home/u/p/-rf".to_string(),
            "/home/u/p".to_string(),
        ];
        assert_eq!(
            drop_paths("/home/u/p", &p, false),
            vec!["src/a b.rs", "/etc/hosts", "/home/u/pp/x", "./-rf", "."]
        );
        assert_eq!(drop_paths("/home/u/p", &p, true), p.to_vec());
        assert_eq!(
            drop_paths("", &p, false),
            p.to_vec(),
            "sin carpeta de proyecto, absolutas"
        );
        assert_eq!(
            drop_paths("/mnt/c/x", &["/mnt/c/x/ñ/a.txt".to_string()], false),
            vec!["ñ/a.txt"]
        );
    }

    #[test]
    fn soltar_hostiles_no_inyecta_con_printf() {
        let names = [
            "a b",
            "it's",
            "$(touch /tmp/pwn61)",
            "`id`",
            "a;b&c|d",
            "\"q\"",
            "-rf",
            "ñandú ç 日本",
            "*?[a]",
            "a'; rm -rf ~; echo '",
        ];
        let full: Vec<String> = names.iter().map(|n| format!("/home/u/p/{n}")).collect();
        let (line, skipped) = paths_text(&drop_paths("/home/u/p", &full, false));
        assert_eq!(skipped, 0);
        let out = std::process::Command::new("sh")
            .arg("-c")
            .arg(format!("printf '%s\\n' {line}"))
            .output()
            .expect("sh");
        let got: Vec<String> = String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .map(String::from)
            .collect();
        let want: Vec<String> = names
            .iter()
            .map(|n| {
                if n.starts_with('-') {
                    format!("./{n}")
                } else {
                    n.to_string()
                }
            })
            .collect();
        assert_eq!(got, want);
        assert!(!std::path::Path::new("/tmp/pwn61").exists());
        // con salto de línea: se omite, no se inyecta
        let (l2, sk2) = paths_text(&drop_paths(
            "/home/u/p",
            &[
                "/home/u/p/x\nrm -rf ~".to_string(),
                "/home/u/p/ok".to_string(),
            ],
            false,
        ));
        assert_eq!((l2.as_str(), sk2), ("'ok'", 1));
    }

    #[test]
    fn rutas_de_windows_y_de_wsl_a_posix() {
        let (v, bad) = posix_paths(&[
            item(
                Root::Local {
                    path: r"C:\Users\a".into(),
                },
                r"C:\Users\a\Mis fotos\ñ.png",
            ),
            item(
                Root::Wsl {
                    distro: "Ubuntu".into(),
                    path: "/home/u".into(),
                },
                "/home/u/x y.txt",
            ),
            item(Root::Local { path: "x".into() }, "relativa"),
        ]);
        assert_eq!(
            v,
            vec![
                "/mnt/c/Users/a/Mis fotos/ñ.png".to_string(),
                "/home/u/x y.txt".to_string()
            ]
        );
        assert_eq!(bad, 1);
    }
}
