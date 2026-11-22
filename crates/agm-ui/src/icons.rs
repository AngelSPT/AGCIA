//! Iconos por tipo de archivo del árbol (story 25, FR-23): glifos de la Nerd Font (JetBrainsMonoNL, §8.1), siempre
//! monocromos (el color lo pone el tema, nunca el lenguaje). Sin la Nerd Font el árbol no pinta icono de tipo (los
//! glifos son del área de uso privado y saldrían como un recuadro): ver `crate::fonts::nerd_active`.

/// Tipo de icono de una fila del árbol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Dir,
    DirOpen,
    File,
    Rust,
    Python,
    Xml,
    Markdown,
    Json,
    Toml,
    Shell,
}

/// Tipo de icono por nombre (la extensión, sin distinguir mayúsculas) y si es carpeta.
pub fn kind(name: &str, is_dir: bool, expanded: bool) -> Kind {
    if is_dir {
        return if expanded { Kind::DirOpen } else { Kind::Dir };
    }
    let ext = match name.rsplit_once('.') {
        Some((stem, e)) if !stem.is_empty() => e.to_ascii_lowercase(),
        _ => return Kind::File,
    };
    match ext.as_str() {
        "rs" => Kind::Rust,
        "py" | "pyi" => Kind::Python,
        "xml" | "xsl" | "xslt" | "svg" | "xaml" | "csproj" | "plist" => Kind::Xml,
        "md" | "markdown" => Kind::Markdown,
        "json" | "jsonc" => Kind::Json,
        "toml" => Kind::Toml,
        "sh" | "bash" | "zsh" | "ps1" | "bat" | "cmd" => Kind::Shell,
        _ => Kind::File,
    }
}

/// Glifo Nerd Font del tipo (nf-fa folder/file/code, nf-dev rust/python/markdown/terminal, nf-seti json/config).
pub fn glyph(k: Kind) -> char {
    match k {
        Kind::Dir => '\u{f07b}',
        Kind::DirOpen => '\u{f07c}',
        Kind::File => '\u{f15b}',
        Kind::Rust => '\u{e7a8}',
        Kind::Python => '\u{e73c}',
        Kind::Xml => '\u{f121}',
        Kind::Markdown => '\u{e73e}',
        Kind::Json => '\u{e60b}',
        Kind::Toml => '\u{e615}',
        Kind::Shell => '\u{e795}',
    }
}

/// Chevron de carpeta: con Nerd Font (nf-cod chevron-right / chevron-down) o, sin ella, triángulos de Cascadia Mono.
pub fn chevron(expanded: bool, nerd: bool) -> char {
    match (nerd, expanded) {
        (true, true) => '\u{eab4}',
        (true, false) => '\u{eab6}',
        (false, true) => '▾',
        (false, false) => '▸',
    }
}

/// Lupa de la paleta (nf-fa search).
pub const SEARCH: char = '\u{f002}';

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_tipo_tiene_su_icono() {
        assert_eq!(kind("main.rs", false, false), Kind::Rust);
        assert_eq!(kind("a.PY", false, false), Kind::Python);
        assert_eq!(kind("pom.xml", false, false), Kind::Xml);
        assert_eq!(kind("README.md", false, false), Kind::Markdown);
        assert_eq!(kind("x.json", false, false), Kind::Json);
        assert_eq!(kind("Cargo.toml", false, false), Kind::Toml);
        assert_eq!(kind("run.sh", false, false), Kind::Shell);
        assert_eq!(kind("LICENSE", false, false), Kind::File);
        assert_eq!(kind(".gitignore", false, false), Kind::File);
        assert_eq!(kind("src", true, false), Kind::Dir);
        assert_eq!(kind("src", true, true), Kind::DirOpen);
    }

    #[test]
    fn los_glifos_son_distintos() {
        let all = [Kind::Dir, Kind::DirOpen, Kind::File, Kind::Rust, Kind::Python, Kind::Xml, Kind::Markdown, Kind::Json, Kind::Toml, Kind::Shell];
        let mut g: Vec<char> = all.iter().map(|k| glyph(*k)).collect();
        g.sort();
        g.dedup();
        assert_eq!(g.len(), all.len());
    }
}
