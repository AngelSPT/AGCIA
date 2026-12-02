//! `parse`: eventos de `pulldown-cmark` -> arbol propio, con una pila explicita (sin recursion) y limites.

use std::collections::{HashMap, HashSet};

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::model::{inlines_text, Align, Block, Doc, Inline, ListItem};

/// Anidado maximo de contenedores (citas/listas) e inlines (enfasis/enlaces). Lo que excede se aplana.
pub const MAX_DEPTH: usize = 32;
/// Maximo de bloques (incluye elementos de lista, filas y encabezado de tabla). Lo que excede se recorta.
pub const MAX_BLOCKS: usize = 1_000_000;
/// Tamano maximo de entrada analizado (bytes); el resto se recorta en un limite de caracter.
pub const MAX_INPUT_BYTES: usize = 32 * 1024 * 1024;

/// Limites configurables (las pruebas los reducen para ejercitar el recorte sin 1 M de bloques).
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_depth: usize,
    pub max_blocks: usize,
    pub max_input_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_depth: MAX_DEPTH,
            max_blocks: MAX_BLOCKS,
            max_input_bytes: MAX_INPUT_BYTES,
        }
    }
}

/// Analiza `src` con los limites por defecto. Nunca entra en panico.
pub fn parse(src: &str) -> Doc {
    parse_with(src, Limits::default())
}

/// Como [`parse`] pero desde bytes arbitrarios (UTF-8 invalido -> U+FFFD).
pub fn parse_bytes(src: &[u8]) -> Doc {
    parse(&String::from_utf8_lossy(src))
}

pub fn parse_with(src: &str, limits: Limits) -> Doc {
    let mut truncated_input = false;
    let mut src = src;
    if src.len() > limits.max_input_bytes {
        let mut cut = limits.max_input_bytes;
        while !src.is_char_boundary(cut) {
            cut -= 1;
        }
        src = &src[..cut];
        truncated_input = true;
    }
    // NUL: CommonMark exige sustituirlo por U+FFFD.
    let cleaned;
    if src.contains('\0') {
        cleaned = src.replace('\0', "\u{FFFD}");
        src = &cleaned;
    }
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut b = Builder::new(limits);
    b.line_starts.push(0);
    b.line_starts
        .extend(src.match_indices('\n').map(|(i, _)| i + 1));
    for (ev, range) in Parser::new_ext(src, opts).into_offset_iter() {
        b.cur_line = b.line_of(range.start);
        if !b.event(ev) {
            break;
        }
    }
    b.finish(truncated_input)
}

enum SpanKind {
    Emph,
    Strong,
    Strike,
    Link { url: String, title: String },
    Image { url: String, title: String },
}

enum Frame {
    Root(Vec<Block>),
    Quote(Vec<Block>),
    List {
        ordered: bool,
        start: u64,
        items: Vec<ListItem>,
    },
    Item {
        task: Option<bool>,
        blocks: Vec<Block>,
        /// Texto de un elemento "apretado" (sin parrafo explicito) pendiente de volcar.
        loose: Vec<Inline>,
    },
    Para(Vec<Inline>),
    Heading {
        level: u8,
        inl: Vec<Inline>,
    },
    Code {
        lang: Option<String>,
        text: String,
    },
    Html(String),
    Table {
        aligns: Vec<Align>,
        head: Vec<Vec<Inline>>,
        rows: Vec<Vec<Vec<Inline>>>,
    },
    Row {
        head: bool,
        cells: Vec<Vec<Inline>>,
    },
    Cell(Vec<Inline>),
    Span {
        kind: SpanKind,
        inl: Vec<Inline>,
    },
}

struct Slugger {
    used: HashSet<String>,
    next: HashMap<String, u32>,
}

impl Slugger {
    fn id(&mut self, text: &str) -> String {
        let mut base: String = String::new();
        for ch in text.chars() {
            if base.len() >= 200 {
                break;
            }
            if ch.is_alphanumeric() {
                base.extend(ch.to_lowercase());
            } else if ch == '_' {
                base.push('_');
            } else if ch == '-' || ch.is_whitespace() {
                base.push('-');
            }
        }
        if base.is_empty() {
            base.push_str("seccion");
        }
        if self.used.insert(base.clone()) {
            return base;
        }
        let n = self.next.entry(base.clone()).or_insert(0);
        loop {
            *n += 1;
            let cand = format!("{base}-{n}");
            if self.used.insert(cand.clone()) {
                return cand;
            }
        }
    }
}

struct Builder {
    limits: Limits,
    stack: Vec<Frame>,
    /// Por cada Start de contenedor/span: `true` si se aplano (no se creo marco).
    skips: Vec<bool>,
    box_depth: usize,
    inl_depth: usize,
    blocks: usize,
    truncated: bool,
    cut: bool,
    finishing: bool,
    slugs: Slugger,
    /// Offset de inicio de cada linea de la fuente (para `block_lines`).
    line_starts: Vec<usize>,
    /// Linea (0-based) del evento en curso.
    cur_line: usize,
    /// Linea inicial del bloque de nivel 1 que se esta construyendo.
    root_start: Option<usize>,
    block_lines: Vec<usize>,
}

impl Builder {
    fn new(limits: Limits) -> Self {
        Builder {
            limits,
            stack: vec![Frame::Root(Vec::new())],
            skips: Vec::new(),
            box_depth: 0,
            inl_depth: 0,
            blocks: 0,
            truncated: false,
            cut: false,
            finishing: false,
            slugs: Slugger {
                used: HashSet::new(),
                next: HashMap::new(),
            },
            line_starts: Vec::new(),
            cur_line: 0,
            root_start: None,
            block_lines: Vec::new(),
        }
    }

    /// Linea (0-based) que contiene el offset de bytes `off`.
    fn line_of(&self, off: usize) -> usize {
        self.line_starts
            .partition_point(|&s| s <= off)
            .saturating_sub(1)
    }

    /// Anota el inicio de un bloque si se abre directamente bajo la raiz.
    fn mark_start(&mut self) {
        if matches!(self.stack.last(), Some(Frame::Root(_))) {
            self.root_start = Some(self.cur_line);
        }
    }

    fn push_root(&mut self, b: Block) {
        let line = self.root_start.take().unwrap_or(self.cur_line);
        self.block_lines.push(line);
        if let Some(Frame::Root(bs)) = self.stack.last_mut() {
            bs.push(b);
        }
    }

    /// Cuenta un bloque; `false` si se supero el limite (entonces se detiene el analisis).
    fn count(&mut self) -> bool {
        if self.finishing {
            return true;
        }
        self.blocks += 1;
        if self.blocks > self.limits.max_blocks {
            self.cut = true;
            return false;
        }
        true
    }

    /// Devuelve `false` para detener el analisis.
    fn event(&mut self, ev: Event<'_>) -> bool {
        match ev {
            Event::Start(tag) => return self.start(tag),
            Event::End(end) => self.end(end),
            Event::Text(t) => match self.stack.last_mut() {
                Some(Frame::Code { text, .. }) | Some(Frame::Html(text)) => text.push_str(&t),
                _ => self.inline(Inline::Text(t.into_string())),
            },
            Event::Code(t) => self.inline(Inline::Code(t.into_string())),
            Event::Html(t) | Event::InlineHtml(t) => match self.stack.last_mut() {
                Some(Frame::Html(text)) | Some(Frame::Code { text, .. }) => text.push_str(&t),
                _ => self.inline(Inline::Text(t.into_string())),
            },
            Event::SoftBreak => match self.stack.last_mut() {
                Some(Frame::Html(text)) | Some(Frame::Code { text, .. }) => text.push('\n'),
                _ => self.inline(Inline::Text(" ".into())),
            },
            Event::HardBreak => self.inline(Inline::Break),
            Event::Rule => {
                self.mark_start();
                if !self.count() {
                    return false;
                }
                self.block(Block::Rule);
            }
            Event::TaskListMarker(done) => {
                if let Some(Frame::Item { task, .. }) = self.stack.last_mut() {
                    *task = Some(done);
                }
            }
            // Extensiones no habilitadas: ignorar sin romper.
            _ => {}
        }
        !self.cut
    }

    fn start(&mut self, tag: Tag<'_>) -> bool {
        if matches!(
            tag,
            Tag::Paragraph
                | Tag::Heading { .. }
                | Tag::BlockQuote(_)
                | Tag::List(_)
                | Tag::CodeBlock(_)
                | Tag::HtmlBlock
                | Tag::Table(_)
        ) {
            self.mark_start();
        }
        match tag {
            Tag::Paragraph => {
                self.flush_loose();
                self.stack.push(Frame::Para(Vec::new()));
            }
            Tag::Heading { level, .. } => {
                self.flush_loose();
                self.stack.push(Frame::Heading {
                    level: heading_level(level),
                    inl: Vec::new(),
                });
            }
            Tag::BlockQuote(_) => {
                self.flush_loose();
                let skip = self.box_depth >= self.limits.max_depth;
                self.skips.push(skip);
                if skip {
                    self.truncated = true;
                } else {
                    self.box_depth += 1;
                    self.stack.push(Frame::Quote(Vec::new()));
                }
            }
            Tag::List(start) => {
                self.flush_loose();
                let skip = self.box_depth >= self.limits.max_depth;
                self.skips.push(skip);
                if skip {
                    self.truncated = true;
                } else {
                    self.box_depth += 1;
                    self.stack.push(Frame::List {
                        ordered: start.is_some(),
                        start: start.unwrap_or(1),
                        items: Vec::new(),
                    });
                }
            }
            Tag::Item => {
                // El elemento hereda la decision de su lista.
                let skip = self.skips.last().copied().unwrap_or(false);
                self.skips.push(skip);
                if !skip {
                    if !self.count() {
                        return false;
                    }
                    self.stack.push(Frame::Item {
                        task: None,
                        blocks: Vec::new(),
                        loose: Vec::new(),
                    });
                }
            }
            Tag::CodeBlock(kind) => {
                self.flush_loose();
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => info
                        .split_whitespace()
                        .next()
                        .map(|s| s.to_string())
                        .filter(|s| !s.is_empty()),
                    CodeBlockKind::Indented => None,
                };
                self.stack.push(Frame::Code {
                    lang,
                    text: String::new(),
                });
            }
            Tag::HtmlBlock => {
                self.flush_loose();
                self.stack.push(Frame::Html(String::new()));
            }
            Tag::Table(aligns) => {
                self.flush_loose();
                self.stack.push(Frame::Table {
                    aligns: aligns.iter().map(|a| align(*a)).collect(),
                    head: Vec::new(),
                    rows: Vec::new(),
                });
            }
            Tag::TableHead => self.stack.push(Frame::Row {
                head: true,
                cells: Vec::new(),
            }),
            Tag::TableRow => {
                if !self.count() {
                    return false;
                }
                self.stack.push(Frame::Row {
                    head: false,
                    cells: Vec::new(),
                });
            }
            Tag::TableCell => self.stack.push(Frame::Cell(Vec::new())),
            Tag::Emphasis => self.span(Some(SpanKind::Emph)),
            Tag::Strong => self.span(Some(SpanKind::Strong)),
            Tag::Strikethrough => self.span(Some(SpanKind::Strike)),
            Tag::Link {
                dest_url, title, ..
            } => self.span(Some(SpanKind::Link {
                url: dest_url.into_string(),
                title: title.into_string(),
            })),
            Tag::Image {
                dest_url, title, ..
            } => self.span(Some(SpanKind::Image {
                url: dest_url.into_string(),
                title: title.into_string(),
            })),
            // Extensiones no habilitadas: sin marco ni entrada en `skips` (su End se ignora igual).
            _ => {}
        }
        true
    }

    fn span(&mut self, kind: Option<SpanKind>) {
        let skip = self.inl_depth >= self.limits.max_depth;
        self.skips.push(skip);
        if skip {
            self.truncated = true;
        } else if let Some(kind) = kind {
            self.inl_depth += 1;
            self.stack.push(Frame::Span {
                kind,
                inl: Vec::new(),
            });
        }
    }

    fn end(&mut self, end: TagEnd) {
        match end {
            TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::Item => {
                if !self.skips.pop().unwrap_or(false) {
                    if !matches!(end, TagEnd::Item) {
                        self.box_depth = self.box_depth.saturating_sub(1);
                    }
                    self.close();
                }
            }
            TagEnd::Emphasis
            | TagEnd::Strong
            | TagEnd::Strikethrough
            | TagEnd::Link
            | TagEnd::Image => {
                if !self.skips.pop().unwrap_or(false) {
                    self.inl_depth = self.inl_depth.saturating_sub(1);
                    self.close();
                }
            }
            TagEnd::Paragraph
            | TagEnd::Heading(_)
            | TagEnd::CodeBlock
            | TagEnd::HtmlBlock
            | TagEnd::Table
            | TagEnd::TableHead
            | TagEnd::TableRow
            | TagEnd::TableCell => self.close(),
            _ => {}
        }
    }

    /// Cierra el marco superior y lo engancha a su padre.
    fn close(&mut self) {
        if self.stack.len() <= 1 {
            return;
        }
        let Some(frame) = self.stack.pop() else {
            return;
        };
        match frame {
            Frame::Root(b) => self.stack.push(Frame::Root(b)),
            Frame::Quote(bs) => self.block(Block::Quote(bs)),
            Frame::List {
                ordered,
                start,
                items,
            } => self.block(Block::List {
                ordered,
                start,
                items,
            }),
            Frame::Item {
                task,
                mut blocks,
                loose,
            } => {
                if !loose.is_empty() {
                    blocks.push(Block::Paragraph(loose));
                }
                let item = ListItem { task, blocks };
                match self.stack.last_mut() {
                    Some(Frame::List { items, .. }) => items.push(item),
                    _ => self.block(Block::Quote(item.blocks)),
                }
            }
            Frame::Para(inl) => {
                if let [Inline::Image { url, title, alt }] = inl.as_slice() {
                    let b = Block::Image {
                        url: url.clone(),
                        title: title.clone(),
                        alt: alt.clone(),
                    };
                    self.block(b);
                } else if !inl.is_empty() {
                    self.block(Block::Paragraph(inl));
                }
            }
            Frame::Heading { level, inl } => {
                let id = self.slugs.id(&inlines_text(&inl));
                self.block(Block::Heading {
                    level,
                    id,
                    inlines: inl,
                });
            }
            Frame::Code { lang, mut text } => {
                if text.ends_with('\n') {
                    text.pop();
                }
                self.block(Block::Code { lang, text });
            }
            Frame::Html(mut text) => {
                while text.ends_with(['\n', '\r']) {
                    text.pop();
                }
                if !text.is_empty() {
                    self.block(Block::Paragraph(vec![Inline::Text(text)]));
                }
            }
            Frame::Table { aligns, head, rows } => self.block(Block::Table { aligns, head, rows }),
            Frame::Row { head, cells } => {
                if let Some(Frame::Table {
                    head: h, rows: r, ..
                }) = self.stack.last_mut()
                {
                    if head {
                        *h = cells;
                    } else {
                        r.push(cells);
                    }
                }
            }
            Frame::Cell(inl) => {
                if let Some(Frame::Row { cells, .. }) = self.stack.last_mut() {
                    cells.push(inl);
                }
            }
            Frame::Span { kind, inl } => {
                let node = match kind {
                    SpanKind::Emph => Inline::Emph(inl),
                    SpanKind::Strong => Inline::Strong(inl),
                    SpanKind::Strike => Inline::Strike(inl),
                    SpanKind::Link { url, title } => Inline::Link {
                        url,
                        title,
                        children: inl,
                    },
                    SpanKind::Image { url, title } => Inline::Image {
                        url,
                        title,
                        alt: inlines_text(&inl),
                    },
                };
                self.inline(node);
            }
        }
    }

    /// Vuelca el texto "apretado" del elemento de lista superior como parrafo.
    fn flush_loose(&mut self) {
        if let Some(Frame::Item { blocks, loose, .. }) = self.stack.last_mut() {
            if !loose.is_empty() {
                blocks.push(Block::Paragraph(std::mem::take(loose)));
            }
        }
    }

    fn block(&mut self, b: Block) {
        // Los bloques simples se cuentan aqui; los contenedores y filas ya contaron al abrirse.
        if matches!(
            b,
            Block::Paragraph(_)
                | Block::Heading { .. }
                | Block::Code { .. }
                | Block::Image { .. }
                | Block::Table { .. }
                | Block::Quote(_)
                | Block::List { .. }
        ) && !self.count()
        {
            return;
        }
        self.flush_loose();
        match self.stack.last_mut() {
            Some(Frame::Root(_)) => self.push_root(b),
            Some(Frame::Quote(bs)) => bs.push(b),
            Some(Frame::Item { blocks, .. }) => blocks.push(b),
            // Contexto inesperado (p. ej. lista aplanada dentro de lista): lo mas cercano que acepta bloques.
            _ => {
                for f in self.stack.iter_mut().rev() {
                    match f {
                        Frame::Root(_) => {
                            self.push_root(b);
                            return;
                        }
                        Frame::Quote(bs) => {
                            bs.push(b);
                            return;
                        }
                        Frame::Item { blocks, .. } => {
                            blocks.push(b);
                            return;
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    fn inline(&mut self, node: Inline) {
        let target = match self.stack.last_mut() {
            Some(Frame::Para(v))
            | Some(Frame::Cell(v))
            | Some(Frame::Heading { inl: v, .. })
            | Some(Frame::Span { inl: v, .. })
            | Some(Frame::Item { loose: v, .. }) => v,
            _ => {
                // Inline suelto fuera de un contexto de inlines: parrafo propio.
                self.block(Block::Paragraph(vec![node]));
                return;
            }
        };
        if let Inline::Text(t) = &node {
            if let Some(Inline::Text(prev)) = target.last_mut() {
                prev.push_str(t);
                return;
            }
        }
        target.push(node);
    }

    fn finish(mut self, truncated_input: bool) -> Doc {
        // Si se corto a medias, cierra los marcos abiertos para conservar lo ya analizado.
        self.finishing = true;
        while self.stack.len() > 1 {
            self.close();
        }
        let mut blocks = match self.stack.pop() {
            Some(Frame::Root(b)) => b,
            _ => Vec::new(),
        };
        let cut = self.cut || truncated_input;
        let mut block_lines = std::mem::take(&mut self.block_lines);
        if cut {
            blocks.push(Block::Truncated);
            block_lines.push(self.line_starts.len().saturating_sub(1));
        }
        block_lines.resize(blocks.len(), 0);
        Doc {
            blocks,
            block_lines,
            truncated: self.truncated || cut,
        }
    }
}

fn heading_level(l: HeadingLevel) -> u8 {
    match l {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

fn align(a: pulldown_cmark::Alignment) -> Align {
    match a {
        pulldown_cmark::Alignment::None => Align::None,
        pulldown_cmark::Alignment::Left => Align::Left,
        pulldown_cmark::Alignment::Center => Align::Center,
        pulldown_cmark::Alignment::Right => Align::Right,
    }
}
