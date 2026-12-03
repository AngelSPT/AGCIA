//! `agm-md`: analizador puro de Markdown (CommonMark + tablas, tachado y tareas GFM) a un arbol de
//! bloques/inlines (story 101, architecture §16.2 (b)). Sin gpui ni E/S: lo reutilizan el manual y la
//! vista previa. El HTML embebido NUNCA produce estructura: se devuelve como `Text` literal.
//!
//! Garantias: sin panico ni recursion sin limite (anidado <= [`MAX_DEPTH`], bloques <= [`MAX_BLOCKS`]);
//! si se recorta algo, `Doc::truncated` es `true` (y, al cortar por cantidad o tamano, el ultimo bloque
//! del nivel superior es [`Block::Truncated`]).

mod clip;
mod model;
mod parse;

pub use clip::clip_source;
pub use model::{inlines_text, Align, Block, Doc, HeadingRef, Inline, ListItem};
pub use parse::{parse, parse_bytes, parse_with, Limits, MAX_BLOCKS, MAX_DEPTH, MAX_INPUT_BYTES};
