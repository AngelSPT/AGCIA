//! Único crate que importa `gpui`: ventana, paneles, TermView.
mod action_icon;
mod code_view;
mod divider;
mod empty_state;
pub mod fonts;
mod git_deco;
mod history_view;
mod icons;
mod input_gate;
mod keys;
mod layout_modals;
mod manual_view;
pub mod md_view;
pub mod motion;
mod palette;
mod panel_view;
mod panes;
mod prompt_ask;
mod queue_modals;
mod scrollbar;
mod search_view;
mod settings_view;
mod tabs;
mod task_run;
mod term_links;
mod term_list;
mod term_view;
pub mod theme;
mod toast;
mod tree_view;
mod usage_view;
#[cfg(windows)]
pub mod winclip;
mod window;
mod window_frame;
pub mod zoom;

pub use input_gate::{InputGate, ModalGuard};
pub use panes::SHELL_CMD;
/// «No molestar» (story 104, QA): la app fija el valor de `config.toml` al arrancar.
pub use settings_view::{set_dnd, set_paste_confirm};
pub use tabs::{
    DiagConfig, HelperInstallConfig, PanelConfig, SettingsConfig, TreeConfig, WorkspaceConfig,
    WorkspaceView,
};
#[cfg(feature = "test-hooks")]
pub use term_view::{pct, BenchResult, BenchSpec, ThroughputCase, ThroughputSpec};
pub use term_view::{
    CaptureFn, DeadProbe, LinkCfg, Opener, Reopen, TermConfig, TermEvent, TmuxOps,
};
pub use toast::{register as register_notifications, unregister as unregister_notifications};
pub use tree_view::{TreeEvent, TreeView};

/// Story 114: preferencias del árbol de `config.toml` (ocultar ignorados, patrones ocultos) al arrancar.
pub fn init_tree_filter(
    hide_ignored: Option<bool>,
    patterns: Option<&[String]>,
    projects: &std::collections::BTreeMap<String, Vec<String>>,
) {
    tree_view::filter::init(hide_ignored, patterns, projects);
}
pub use window::{run, Marks, UiOptions};
mod dialog;
mod edit;
