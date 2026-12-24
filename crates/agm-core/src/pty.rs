//! Abstracción de PTY (architecture §2): `PtyIo` + tipos de lanzamiento. Sin dependencias de UI.
use std::sync::Arc;

/// Callback de lectura: recibe los bytes tal como salen de la PTY (pueden cortar un carácter UTF-8).
pub type OnData = Box<dyn FnMut(&[u8]) + Send>;
/// Callback de salida: código de salida del proceso hijo (se llama una sola vez, tras la última lectura).
pub type OnExit = Box<dyn FnOnce(i64) + Send>;

/// A remote write may start only while its network connection and short deadline remain valid.
#[derive(Clone)]
pub struct InputLease {
    connection: std::sync::Weak<()>,
    deadline: std::time::Instant,
}
impl InputLease {
    pub fn new(connection: std::sync::Weak<()>, deadline: std::time::Instant) -> Self {
        Self {
            connection,
            deadline,
        }
    }
    pub fn valid(&self) -> bool {
        std::time::Instant::now() < self.deadline && self.connection.upgrade().is_some()
    }
}

pub trait PtyIo: Send + Sync {
    /// Escribe entrada (teclas) en la PTY. NO debe bloquear al llamador (story 91): puede descartar si el hijo no drena.
    fn write(&self, data: &[u8]);
    /// Pegado SIN bloquear: `true` si se encoló entero; `false` = no cabe ahora (nada se encola; usar `write_paste`).
    fn try_write_paste(&self, data: &[u8]) -> bool {
        self.write(data);
        true
    }
    /// `false` rechaza el prompt sin encolarlo ni llamar a `ack`. Si se acepta, solo `ack(true)` confirma
    /// la escritura completa en la PTY. El consumo por el agente se comprueba con sus eventos de turno.
    fn try_write_prompt(&self, _data: &[u8], _ack: Box<dyn FnOnce(bool) + Send>) -> bool {
        false
    }
    /// Dedicated remote block: reject unless the writer is idle; ACK only after the real write.
    /// Implementations without this contract reject without invoking `ack`.
    fn try_write_remote(
        &self,
        _data: &[u8],
        _lease: InputLease,
        _ack: Box<dyn FnOnce(bool) + Send>,
    ) -> bool {
        false
    }
    /// Pegado con backpressure: BLOQUEA al llamador hasta entregar todo. Solo desde un hilo de fondo, nunca desde la UI.
    fn write_paste(&self, data: &[u8]) {
        self.write(data);
    }
    fn resize(&self, cols: u16, rows: u16);
    /// Cierra la PTY y mata al hijo. Idempotente y sin bloqueo indefinido.
    fn close(&self);
    /// `Some(código)` cuando el hijo ya terminó.
    fn exit_code(&self) -> Option<i64>;
}

/// Qué ejecutar dentro de la PTY: `wsl.exe -d <distro> --exec <argv…>` (con `cwd`: entrando antes en la carpeta, ver `wsl.rs`).
#[derive(Clone, Debug)]
pub struct Spec {
    pub cols: u16,
    pub rows: u16,
    /// Directorio de trabajo Linux (se pasa como argumento posicional a un `cd` fijo, nunca por un shell). Vacío = el de por defecto.
    pub cwd: String,
    pub argv: Vec<String>,
    pub distro: String,
}

impl Spec {
    pub fn new(cols: u16, rows: u16, cwd: impl Into<String>, argv: Vec<String>) -> Self {
        Spec {
            cols,
            rows,
            cwd: cwd.into(),
            argv,
            distro: "Ubuntu".into(),
        }
    }
}

/// argv Linux de una sesión tmux persistente: `tmux -L <socket> [-f <conf>] new -A -s <sesion> [cmd…]`.
/// Los datos van como argumentos propios (sin shell); tmux trata un `;` final como separador, de ahí [`crate::wsl::tmux_arg`].
pub fn tmux_argv(socket: &str, conf: Option<&str>, session: &str, cmd: &[&str]) -> Vec<String> {
    tmux_new(socket, conf, session, cmd, true)
}

/// Reengancha exclusivamente el cliente, sin recrear la sesión si murió mientras tanto.
pub fn tmux_attach_argv(socket: &str, session: &str) -> Vec<String> {
    use crate::wsl::tmux_arg;
    vec![
        "tmux".into(),
        "-L".into(),
        tmux_arg(socket),
        "attach-session".into(),
        "-t".into(),
        tmux_arg(&format!("={session}")),
    ]
}

fn tmux_new(
    socket: &str,
    conf: Option<&str>,
    session: &str,
    cmd: &[&str],
    attach: bool,
) -> Vec<String> {
    use crate::wsl::tmux_arg;
    let mut v: Vec<String> = vec!["tmux".into(), "-L".into(), tmux_arg(socket)];
    if let Some(c) = conf {
        v.push("-f".into());
        v.push(tmux_arg(c));
    }
    v.push("new".into());
    if attach {
        v.push("-A".into());
    }
    v.push("-s".into());
    v.push(tmux_arg(&crate::wsl::tmux_fmt_escape(session)));
    v.extend(cmd.iter().map(|s| tmux_arg(s)));
    v
}

/// Como [`tmux_argv`], y en la misma invocación anota la carpeta de la sesión (`@agm_cwd`, identidad sesión<->carpeta)
/// encadenando `\; set-option -q @agm_cwd <ruta>`: la ruta es un argumento más, nunca pasa por un shell.
/// `cwd` vacío: se anota `#{pane_current_path}` (carpeta por defecto de WSL).
pub fn tmux_argv_cwd(
    socket: &str,
    conf: Option<&str>,
    session: &str,
    cwd: &str,
    cmd: &[&str],
) -> Vec<String> {
    tmux_argv_cwd_nonce(socket, conf, session, cwd, cmd, "")
}

/// Como [`tmux_argv_cwd`], con la marca única del lanzamiento en la línea de «proceso terminado» (QA 24 D8).
pub fn tmux_argv_cwd_nonce(
    socket: &str,
    conf: Option<&str>,
    session: &str,
    cwd: &str,
    cmd: &[&str],
    nonce: &str,
) -> Vec<String> {
    tmux_pane_argv(socket, conf, session, cwd, cmd, nonce, true)
}

/// Historial exige una sesión nueva (`attach = false`). Una colisión de nombre entre
/// el sondeo y `new` debe fallar sin conectar el panel a la conversación de otro cliente.
pub fn tmux_pane_argv(
    socket: &str,
    conf: Option<&str>,
    session: &str,
    cwd: &str,
    cmd: &[&str],
    nonce: &str,
    attach: bool,
) -> Vec<String> {
    use crate::wsl::tmux_arg;
    let mut v = tmux_new(socket, conf, session, cmd, attach);
    // Story 24 (S47): el panel conserva su salida al morir el proceso (`remain-on-exit`) y tmux dibuja al pie una línea con el
    // código REAL (`crate::empty::dead_format`), que la app reconoce. Por panel (no solo en `agm.conf`) para que valga también
    // en un servidor tmux ya iniciado con la configuración anterior.
    for (opt, val) in [
        ("remain-on-exit", "on"),
        (
            "remain-on-exit-format",
            crate::empty::dead_format(nonce).as_str(),
        ),
    ] {
        v.push(";".into());
        v.extend(["set-option", "-q", "-p", opt].map(String::from));
        v.push(crate::wsl::tmux_arg(val));
    }
    // Story 52: sin menús de ratón de tmux, también en un servidor ya iniciado con la configuración anterior (`unbind -q`: sin error si no existe).
    for key in MOUSE_MENU_KEYS {
        v.push(";".into());
        v.extend(["unbind-key", "-q", "-n", key].map(String::from));
    }
    v.push(";".into());
    v.extend(["set-option", "-q"].map(String::from));
    if cwd.is_empty() {
        v.push("-F".into());
    }
    // sin `-t`: el objetivo implícito es la sesión recién creada/adjuntada (`-t =<sesión>` aún no resuelve en ese punto de la cola)
    v.push("@agm_cwd".into());
    v.push(tmux_arg(&if cwd.is_empty() {
        "#{pane_current_path}".to_string()
    } else {
        crate::wsl::encode_cwd(cwd)
    }));
    v
}

/// Teclas raíz de tmux que abren un `display-menu` con el botón derecho (tmux ≥ 3.0). La app reenvía el «down» del clic derecho
/// sin «up», el menú captura el teclado hasta Esc/clic y el panel parece bloqueado (story 52, FR-37, §10.1 hipótesis 2).
pub const MOUSE_MENU_KEYS: [&str; 7] = [
    "MouseDown3Pane",
    "MouseDown3Status",
    "MouseDown3StatusLeft",
    "MouseDown3StatusRight",
    "M-MouseDown3Pane",
    "M-MouseDown3Status",
    "M-MouseDown3StatusLeft",
];

/// Comandos UI → core (architecture §4). El core nunca llama a la UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Input(Vec<u8>),
    Resize { cols: u16, rows: u16 },
    Close,
}

/// Eventos core → UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// La rejilla cambió (coalescido: varios cambios pueden dar un solo evento).
    Wakeup,
    /// El hijo terminó con este código.
    Exit(i64),
}

pub type SharedPty = Arc<dyn PtyIo>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn historial_nunca_se_adhiere_a_una_sesion_ajena() {
        let compose =
            |attach| tmux_pane_argv("test", None, "proy-0", "/x", &["bash"], "nonce", attach);
        let restored = compose(true);
        assert_eq!(&restored[3..7], ["new", "-A", "-s", "proy-0"]);
        let history = compose(false);
        assert_eq!(&history[3..6], ["new", "-s", "proy-0"]);
        assert!(!history.contains(&"-A".to_string()));
        assert_eq!(
            tmux_attach_argv("test", "proy-0"),
            ["tmux", "-L", "test", "attach-session", "-t", "=proy-0"]
        );
    }

    #[test]
    fn el_nombre_de_sesion_escapa_formatos_de_tmux() {
        let v = tmux_argv("s", None, "#(touch /x)-#{host}", &["bash"]);
        let i = v.iter().position(|a| a == "-s").unwrap();
        assert_eq!(v[i + 1], "##(touch /x)-##{host}");
        assert_eq!(tmux_argv("s", None, "ok_1-0", &[])[i + 1], "ok_1-0");
    }

    #[test]
    fn la_ruta_va_como_argumento_propio_tras_el_separador() {
        for cwd in [
            "/tmp/a b",
            "/tmp/c$(touch x)",
            "/tmp/`x`",
            "/tmp/q\"uo",
            "/tmp/end;",
            "/tmp/d$a|b",
        ] {
            let v = tmux_argv_cwd("s", None, "ses", cwd, &["bash", "-lc", "exec claude"]);
            let i = v.iter().position(|a| a == "@agm_cwd").expect("@agm_cwd") - 2;
            assert_eq!(&v[i - 1..i + 3], [";", "set-option", "-q", "@agm_cwd"]);
            assert!(
                v.contains(&"remain-on-exit".to_string()),
                "S47: remain-on-exit por panel"
            );
            for k in MOUSE_MENU_KEYS {
                assert!(
                    v.windows(5)
                        .any(|w| w == [";", "unbind-key", "-q", "-n", k]),
                    "S52: {k} desvinculado por panel"
                );
            }
            // tmux quita la barra de `\;` (ver wsl::tmux_arg): el dato original se reconstruye exacto
            let last = v.last().unwrap();
            let last = last
                .strip_suffix("\\;")
                .map(|x| format!("{x};"))
                .unwrap_or(last.clone());
            assert_eq!(crate::wsl::decode_cwd(&last), cwd);
            assert!(!v.iter().any(|a| a.contains("sh -c") || a == "--"));
        }
        let v = tmux_argv_cwd("s", None, "ses", "", &["bash"]);
        assert!(v.contains(&"-F".to_string()) && v.last().unwrap() == "#{pane_current_path}");
    }
}
