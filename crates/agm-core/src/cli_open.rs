//! Destinos de apertura desde la terminal, ya resueltos por el invocador.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OpenPath {
    Folder(String),
    File { path: String, parent: String },
}
