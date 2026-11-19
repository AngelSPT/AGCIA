//! Único crate que importa `gpui`: ventana, paneles, TermView.
mod keys;
mod term_view;
mod window;

pub use term_view::{BenchResult, BenchSpec, Opener, TermConfig};
pub use window::{run, Marks, UiOptions};
