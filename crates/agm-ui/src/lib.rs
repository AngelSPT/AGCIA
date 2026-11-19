//! Único crate que importa `gpui`: ventana, paneles, TermView.
mod keys;
mod term_view;
mod window;

pub use term_view::{pct, BenchResult, BenchSpec, Opener, TermConfig, ThroughputCase, ThroughputSpec};
pub use window::{run, Marks, UiOptions};
