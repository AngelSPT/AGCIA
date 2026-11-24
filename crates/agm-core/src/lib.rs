//! Núcleo sin UI: modelo, estado, PtyIo, emulación, cliente del helper. No depende de gpui.
pub mod agf;
pub mod claude;
pub mod gitmarks;
pub mod empty;
pub mod folders;
pub mod helper_client;
pub mod layout;
pub mod model;
pub mod motion;
pub mod monitor;
pub mod notify;
pub mod panel;
pub mod panel_driver;
pub mod clock;
pub mod pty;
pub mod recover;
pub mod session;
pub mod sessions;
pub mod state;
pub mod term;
pub mod tree;
pub mod winplace;
pub mod wsl;
pub mod viewer;
pub mod editor;
#[cfg(windows)]
pub mod conpty;
