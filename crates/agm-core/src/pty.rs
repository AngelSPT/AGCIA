//! Abstracción de PTY (architecture §2): `PtyIo` + tipos de lanzamiento. Sin dependencias de UI.
use std::sync::Arc;

/// Callback de lectura: recibe los bytes tal como salen de la PTY (pueden cortar un carácter UTF-8).
pub type OnData = Box<dyn FnMut(&[u8]) + Send>;
/// Callback de salida: código de salida del proceso hijo (se llama una sola vez, tras la última lectura).
pub type OnExit = Box<dyn FnOnce(i64) + Send>;

pub trait PtyIo: Send + Sync {
    /// Escribe entrada (teclas) en la PTY.
    fn write(&self, data: &[u8]);
    fn resize(&self, cols: u16, rows: u16);
    /// Cierra la PTY y mata al hijo. Idempotente y sin bloqueo indefinido.
    fn close(&self);
    /// `Some(código)` cuando el hijo ya terminó.
    fn exit_code(&self) -> Option<i64>;
}

/// Qué ejecutar dentro de la PTY: `wsl.exe -d <distro> --cd <cwd> -- <argv…>`.
#[derive(Clone, Debug)]
pub struct Spec {
    pub cols: u16,
    pub rows: u16,
    /// Directorio de trabajo Linux (se pasa a `wsl.exe --cd`). Vacío = el de por defecto.
    pub cwd: String,
    pub argv: Vec<String>,
    pub distro: String,
}

impl Spec {
    pub fn new(cols: u16, rows: u16, cwd: impl Into<String>, argv: Vec<String>) -> Self {
        Spec { cols, rows, cwd: cwd.into(), argv, distro: "Ubuntu".into() }
    }
}

/// argv Linux de una sesión tmux persistente: `tmux -L <socket> [-f <conf>] new -A -s <sesion> [cmd…]`.
pub fn tmux_argv(socket: &str, conf: Option<&str>, session: &str, cmd: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = vec!["tmux".into(), "-L".into(), socket.into()];
    if let Some(c) = conf {
        v.push("-f".into());
        v.push(c.into());
    }
    v.extend(["new", "-A", "-s"].map(String::from));
    v.push(session.into());
    v.extend(cmd.iter().map(|s| s.to_string()));
    v
}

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
