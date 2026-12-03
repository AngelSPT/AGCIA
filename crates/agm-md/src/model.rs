//! Modelo del documento: arbol de bloques e inlines.

/// Alineacion de una columna de tabla (`:--`, `:-:`, `--:`; `---` = `None`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    None,
    Left,
    Center,
    Right,
}

/// Elemento de una lista; `task` = `Some(marcada)` si es una tarea (`- [ ]` / `- [x]`).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ListItem {
    pub task: Option<bool>,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    /// `id` = slug estable y unico dentro del documento.
    Heading {
        level: u8,
        id: String,
        inlines: Vec<Inline>,
    },
    Paragraph(Vec<Inline>),
    List {
        ordered: bool,
        /// Numero del primer elemento (solo relevante si `ordered`).
        start: u64,
        items: Vec<ListItem>,
    },
    Table {
        aligns: Vec<Align>,
        head: Vec<Vec<Inline>>,
        rows: Vec<Vec<Vec<Inline>>>,
    },
    Code {
        lang: Option<String>,
        text: String,
    },
    Quote(Vec<Block>),
    Rule,
    /// Parrafo que contiene solo una imagen.
    Image {
        url: String,
        title: String,
        alt: String,
    },
    /// Marca de recorte por limite de bloques o de tamano de entrada (al final del nivel superior).
    Truncated,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inline {
    Text(String),
    Code(String),
    Emph(Vec<Inline>),
    Strong(Vec<Inline>),
    Strike(Vec<Inline>),
    Link {
        url: String,
        title: String,
        children: Vec<Inline>,
    },
    Image {
        url: String,
        title: String,
        alt: String,
    },
    /// Salto de linea duro (el blando se representa como `Text(" ")`).
    Break,
}

/// Encabezado del documento (para el indice lateral).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeadingRef<'a> {
    pub level: u8,
    pub id: &'a str,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Doc {
    pub blocks: Vec<Block>,
    /// Linea de fuente (0-based) donde empieza cada bloque de nivel 1; paralelo a `blocks`
    /// (`block_lines.len() == blocks.len()`; `Truncated` apunta a la ultima linea).
    pub block_lines: Vec<usize>,
    /// `true` si se aplico algun limite (anidado, bloques o tamano) y el contenido esta recortado/aplanado.
    pub truncated: bool,
}

impl Doc {
    /// Índice del bloque de primer nivel que contiene la línea de fuente `line` (base 0): el último cuyo inicio es
    /// `<= line`; antes del primero, el 0. Sin bloques, 0. Story 144 (sincronía del desplazamiento, editor maestro).
    pub fn block_at_line(&self, line: usize) -> usize {
        self.block_lines
            .partition_point(|&l| l <= line)
            .saturating_sub(1)
    }

    /// Línea de fuente (base 0) donde empieza el bloque de primer nivel `block`; `None` si no existe.
    pub fn line_of_block(&self, block: usize) -> Option<usize> {
        self.block_lines.get(block).copied()
    }

    /// Encabezados en orden de documento (incluye los anidados en citas/listas). Iterativo.
    pub fn headings(&self) -> Vec<HeadingRef<'_>> {
        let mut out = Vec::new();
        let mut stack: Vec<&Block> = self.blocks.iter().rev().collect();
        while let Some(b) = stack.pop() {
            match b {
                Block::Heading { level, id, inlines } => out.push(HeadingRef {
                    level: *level,
                    id,
                    text: inlines_text(inlines),
                }),
                Block::Quote(bs) => stack.extend(bs.iter().rev()),
                Block::List { items, .. } => {
                    for it in items.iter().rev() {
                        stack.extend(it.blocks.iter().rev());
                    }
                }
                _ => {}
            }
        }
        out
    }
}

/// Texto plano de una secuencia de inlines (saltos duros = espacio, imagenes = su alt).
pub fn inlines_text(inl: &[Inline]) -> String {
    let mut s = String::new();
    push_text(inl, &mut s);
    s
}

fn push_text(inl: &[Inline], out: &mut String) {
    for i in inl {
        match i {
            Inline::Text(t) | Inline::Code(t) => out.push_str(t),
            Inline::Emph(c) | Inline::Strong(c) | Inline::Strike(c) => push_text(c, out),
            Inline::Link { children, .. } => push_text(children, out),
            Inline::Image { alt, .. } => out.push_str(alt),
            Inline::Break => out.push(' '),
        }
    }
}
