//! Núcleo sin UI: modelo, estado, PtyIo, emulación, cliente del helper. No depende de gpui.
pub mod helper_client;
pub mod layout;
pub mod model;
pub mod pty;
pub mod recover;
pub mod session;
pub mod state;
pub mod term;
pub mod tree;
pub mod winplace;
pub mod wsl;
#[cfg(windows)]
pub mod conpty;
