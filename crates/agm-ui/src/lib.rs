//! Único crate que importa `gpui`: ventana, paneles, TermView.
mod code_view;
mod keys;
mod panes;
mod tabs;
mod term_view;
mod tree_view;
mod window;

pub use tabs::{TreeConfig, WorkspaceConfig, WorkspaceView};
pub use term_view::{pct, BenchResult, BenchSpec, Opener, TermConfig, ThroughputCase, ThroughputSpec};
pub use tree_view::{TreeEvent, TreeView};
pub use window::{run, Marks, UiOptions};
