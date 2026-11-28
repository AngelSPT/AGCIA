//! Único crate que importa `gpui`: ventana, paneles, TermView.
mod code_view;
mod divider;
mod empty_state;
mod git_deco;
pub mod fonts;
mod icons;
mod input_gate;
mod keys;
mod manual_view;
pub mod motion;
mod palette;
mod scrollbar;
mod panel_view;
mod panes;
mod term_list;
mod tabs;
mod toast;
mod term_links;
mod term_view;
mod tree_view;
mod usage_view;
mod window;
mod window_frame;
#[cfg(windows)]
pub mod winclip;
pub mod theme;

pub use panes::SHELL_CMD;
pub use tabs::{PanelConfig, TreeConfig, WorkspaceConfig, WorkspaceView};
pub use term_view::{DeadProbe, LinkCfg, Reopen, TermEvent, TmuxOps};
pub use input_gate::{InputGate, ModalGuard};
pub use term_view::{pct, BenchResult, BenchSpec, Opener, TermConfig, ThroughputCase, ThroughputSpec};
pub use tree_view::{TreeEvent, TreeView};
pub use window::{run, Marks, UiOptions};
pub use toast::{register as register_notifications, unregister as unregister_notifications};
mod dialog;
mod edit;
