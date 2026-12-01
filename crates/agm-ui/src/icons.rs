//! Iconos por tipo de archivo del árbol (story 25 FR-23, story 53 FR-40): glifos de la Nerd Font (JetBrainsMonoNL,
//! §8.1) con el color de su familia (tokens `icon.*` de `agm-theme`, nunca literales). Sin la Nerd Font el árbol no pinta
//! icono de tipo (los glifos son del área de uso privado y saldrían como un recuadro): ver `crate::fonts::nerd_active`.
//!
//! `kind` resuelve por `match` sobre el nombre exacto o la extensión, sin asignar memoria (O(1) por nombre).

use agm_theme::{Theme, Token};

/// Tipo de icono de una fila del árbol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Dir,
    DirOpen,
    /// Carpeta `.git`.
    DirGit,
    /// Carpeta `node_modules`.
    DirNode,
    File,
    Text,
    Rust,
    Python,
    Xml,
    Markdown,
    Json,
    Toml,
    Yaml,
    Shell,
    PowerShell,
    JavaScript,
    TypeScript,
    Html,
    Css,
    Image,
    Lock,
    Sql,
    C,
    Cpp,
    Go,
    Java,
    Docker,
    /// Archivos de configuración de git (`.gitignore`, `.gitattributes`…).
    Git,
}

/// Todos los tipos (para tests).
#[cfg(test)]
pub const ALL: [Kind; 28] = [
    Kind::Dir,
    Kind::DirOpen,
    Kind::DirGit,
    Kind::DirNode,
    Kind::File,
    Kind::Text,
    Kind::Rust,
    Kind::Python,
    Kind::Xml,
    Kind::Markdown,
    Kind::Json,
    Kind::Toml,
    Kind::Yaml,
    Kind::Shell,
    Kind::PowerShell,
    Kind::JavaScript,
    Kind::TypeScript,
    Kind::Html,
    Kind::Css,
    Kind::Image,
    Kind::Lock,
    Kind::Sql,
    Kind::C,
    Kind::Cpp,
    Kind::Go,
    Kind::Java,
    Kind::Docker,
    Kind::Git,
];

/// Tipo de icono por nombre (nombre exacto o extensión, sin distinguir mayúsculas) y si es carpeta.
pub fn kind(name: &str, is_dir: bool, expanded: bool) -> Kind {
    if is_dir {
        return match name {
            ".git" => Kind::DirGit,
            "node_modules" => Kind::DirNode,
            _ if expanded => Kind::DirOpen,
            _ => Kind::Dir,
        };
    }
    if let Some(k) = by_name(name) {
        return k;
    }
    match name.rsplit_once('.') {
        Some((stem, e)) if !stem.is_empty() => by_ext(e),
        _ => Kind::File,
    }
}

/// Nombres exactos (sin distinguir mayúsculas).
fn by_name(name: &str) -> Option<Kind> {
    if name.len() > 24 {
        return None;
    }
    let is = |s: &str| name.eq_ignore_ascii_case(s);
    if is("dockerfile")
        || is("containerfile")
        || is(".dockerignore")
        || is("docker-compose.yml")
        || is("docker-compose.yaml")
        || is("compose.yaml")
        || is("compose.yml")
    {
        Some(Kind::Docker)
    } else if is("cargo.lock")
        || is("package-lock.json")
        || is("pnpm-lock.yaml")
        || is("yarn.lock")
        || is("poetry.lock")
        || is("go.sum")
        || is("gemfile.lock")
        || is("composer.lock")
        || is("uv.lock")
    {
        Some(Kind::Lock)
    } else if is(".gitignore") || is(".gitattributes") || is(".gitmodules") || is(".gitkeep") {
        Some(Kind::Git)
    } else if is("makefile") || is("justfile") {
        Some(Kind::Shell)
    } else if is("license") || is("licence") || is("copying") || is("notice") {
        Some(Kind::Text)
    } else {
        None
    }
}

/// Extensión → tipo; se pasa a minúsculas en un buffer de pila (sin asignar).
fn by_ext(ext: &str) -> Kind {
    let mut buf = [0u8; 12];
    if ext.len() > buf.len() || !ext.is_ascii() {
        return Kind::File;
    }
    for (d, s) in buf.iter_mut().zip(ext.bytes()) {
        *d = s.to_ascii_lowercase();
    }
    match std::str::from_utf8(&buf[..ext.len()]).unwrap_or("") {
        "rs" => Kind::Rust,
        "py" | "pyi" | "pyw" => Kind::Python,
        "xml" | "xsl" | "xslt" | "xaml" | "csproj" | "plist" => Kind::Xml,
        "md" | "markdown" | "mdx" => Kind::Markdown,
        "json" | "jsonc" | "json5" => Kind::Json,
        "toml" | "ini" | "cfg" | "conf" => Kind::Toml,
        "yaml" | "yml" => Kind::Yaml,
        "sh" | "bash" | "zsh" | "bat" | "cmd" | "fish" => Kind::Shell,
        "ps1" | "psm1" | "psd1" => Kind::PowerShell,
        "js" | "mjs" | "cjs" | "jsx" => Kind::JavaScript,
        "ts" | "mts" | "cts" | "tsx" => Kind::TypeScript,
        "html" | "htm" | "xhtml" | "vue" | "svelte" => Kind::Html,
        "css" | "scss" | "sass" | "less" => Kind::Css,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "svg" | "avif" | "tif"
        | "tiff" => Kind::Image,
        "lock" => Kind::Lock,
        "sql" | "db" | "sqlite" => Kind::Sql,
        "c" | "h" => Kind::C,
        "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" => Kind::Cpp,
        "go" => Kind::Go,
        "java" | "jar" | "kt" => Kind::Java,
        "dockerfile" => Kind::Docker,
        "txt" | "log" | "text" | "rst" => Kind::Text,
        _ => Kind::File,
    }
}

/// Token de color de la familia del tipo (FR-40): carpetas, carpetas especiales y archivos se distinguen por color.
pub fn token(k: Kind) -> Token {
    match k {
        Kind::Dir | Kind::DirOpen => Token::IconFolder,
        Kind::DirGit | Kind::DirNode => Token::IconFolderSpecial,
        Kind::File | Kind::Text => Token::IconFile,
        Kind::Rust => Token::IconRust,
        Kind::Python => Token::IconPython,
        Kind::Xml | Kind::Html => Token::IconHtml,
        Kind::Markdown => Token::IconMarkdown,
        Kind::Json => Token::IconJson,
        Kind::Toml | Kind::Yaml => Token::IconConfig,
        Kind::Shell | Kind::PowerShell => Token::IconShell,
        Kind::JavaScript => Token::IconJs,
        Kind::TypeScript => Token::IconTs,
        Kind::Css => Token::IconCss,
        Kind::Image => Token::IconImage,
        Kind::Lock | Kind::Git => Token::IconLock,
        Kind::Sql => Token::IconSql,
        Kind::C | Kind::Cpp => Token::IconNative,
        Kind::Go => Token::IconGo,
        Kind::Java => Token::IconJava,
        Kind::Docker => Token::IconDocker,
    }
}

/// Color RGB del icono del tipo en el tema.
pub fn color(k: Kind, t: &Theme) -> u32 {
    t.get(token(k))
}

/// Glifo Nerd Font del tipo (nf-fa folder/file/lock/image, nf-dev lenguajes, nf-seti tipos de archivo).
pub fn glyph(k: Kind) -> char {
    match k {
        Kind::Dir => '\u{f07b}',
        Kind::DirOpen => '\u{f07c}',
        Kind::DirGit => '\u{e5fb}',
        Kind::DirNode => '\u{e5fa}',
        Kind::File => '\u{f15b}',
        Kind::Text => '\u{f15c}',
        Kind::Rust => '\u{e7a8}',
        Kind::Python => '\u{e73c}',
        Kind::Xml => '\u{f121}',
        Kind::Markdown => '\u{e73e}',
        Kind::Json => '\u{e60b}',
        Kind::Toml => '\u{e615}',
        Kind::Yaml => '\u{e6a8}',
        Kind::Shell => '\u{e795}',
        Kind::PowerShell => '\u{f120}',
        Kind::JavaScript => '\u{e781}',
        Kind::TypeScript => '\u{e628}',
        Kind::Html => '\u{e736}',
        Kind::Css => '\u{e749}',
        Kind::Image => '\u{f1c5}',
        Kind::Lock => '\u{f023}',
        Kind::Sql => '\u{e706}',
        Kind::C => '\u{e61e}',
        Kind::Cpp => '\u{e61d}',
        Kind::Go => '\u{e627}',
        Kind::Java => '\u{e738}',
        Kind::Docker => '\u{e7b0}',
        Kind::Git => '\u{e702}',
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

/// Botón «Recargar» del árbol (nf-cod refresh; U+21BB no está en las fuentes embebidas).
pub const REFRESH: char = '\u{eb37}';

/// Ojo del árbol (story 114, «Mostrar/Ocultar ignorados»): nf-cod eye / eye-closed.
pub const EYE: char = '\u{ea70}';
pub const EYE_CLOSED: char = '\u{eae7}';

/// Campana de la barra de estado (story 112, QA): nf-fa bell (avisos activos) / bell-slash (No molestar).
pub const BELL: char = '\u{f0f3}';
pub const BELL_SLASH: char = '\u{f1f6}';

/// Lupa de la paleta (nf-fa search).
pub const SEARCH: char = '\u{f002}';

#[cfg(test)]
mod tests {
    use super::*;
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    // Contador de asignaciones por hilo: el test de coste mide solo las de su propio hilo.
    thread_local!(static ALLOCS: Cell<usize> = const { Cell::new(0) });
    struct Counting;
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            let _ = ALLOCS.try_with(|a| a.set(a.get() + 1));
            unsafe { System.alloc(l) }
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            unsafe { System.dealloc(p, l) }
        }
    }
    #[global_allocator]
    static A: Counting = Counting;

    #[test]
    fn cada_tipo_tiene_su_icono() {
        assert_eq!(kind("main.rs", false, false), Kind::Rust);
        assert_eq!(kind("a.PY", false, false), Kind::Python);
        assert_eq!(kind("pom.xml", false, false), Kind::Xml);
        assert_eq!(kind("README.md", false, false), Kind::Markdown);
        assert_eq!(kind("x.json", false, false), Kind::Json);
        assert_eq!(kind("Cargo.toml", false, false), Kind::Toml);
        assert_eq!(kind("run.sh", false, false), Kind::Shell);
        assert_eq!(kind("LICENSE", false, false), Kind::Text);
        assert_eq!(kind("foo", false, false), Kind::File);
        assert_eq!(kind(".gitignore", false, false), Kind::Git);
        assert_eq!(kind("src", true, false), Kind::Dir);
        assert_eq!(kind("src", true, true), Kind::DirOpen);
        for (n, k) in [
            ("app.js", Kind::JavaScript),
            ("App.TSX", Kind::TypeScript),
            ("index.html", Kind::Html),
            ("a.scss", Kind::Css),
            ("ci.yml", Kind::Yaml),
            ("logo.PNG", Kind::Image),
            ("Cargo.lock", Kind::Lock),
            ("pnpm-lock.yaml", Kind::Lock),
            ("setup.ps1", Kind::PowerShell),
            ("q.sql", Kind::Sql),
            ("a.c", Kind::C),
            ("a.hpp", Kind::Cpp),
            ("main.go", Kind::Go),
            ("A.java", Kind::Java),
            ("Dockerfile", Kind::Docker),
            ("notes.txt", Kind::Text),
            (".env", Kind::File),
        ] {
            assert_eq!(kind(n, false, false), k, "{n}");
        }
        assert_eq!(kind(".git", true, true), Kind::DirGit);
        assert_eq!(kind("node_modules", true, false), Kind::DirNode);
        assert_eq!(kind("", false, false), Kind::File);
    }

    #[test]
    fn los_glifos_son_distintos() {
        let mut g: Vec<char> = ALL.iter().map(|k| glyph(*k)).collect();
        g.sort();
        g.dedup();
        assert_eq!(g.len(), ALL.len());
        assert!(ALL.len() >= 20);
    }

    #[test]
    fn color_distinto_por_familia_y_carpetas_distintas_de_archivos() {
        let t = agm_theme::active();
        // Familias = tokens distintos; cada token tiene un color distinto (unicidad en `agm-theme`), y todas las
        // familias nombradas en FR-40 aparecen: ≥ 15 colores distintos en uso.
        let mut cols: Vec<u32> = ALL.iter().map(|k| color(*k, t)).collect();
        cols.sort_unstable();
        cols.dedup();
        assert!(cols.len() >= 15, "solo {} colores distintos", cols.len());
        for dir in [Kind::Dir, Kind::DirOpen, Kind::DirGit, Kind::DirNode] {
            for f in ALL
                .iter()
                .filter(|k| !matches!(k, Kind::Dir | Kind::DirOpen | Kind::DirGit | Kind::DirNode))
            {
                assert_ne!(color(dir, t), color(*f, t), "{dir:?} vs {f:?}");
            }
        }
        assert_ne!(color(Kind::Dir, t), color(Kind::DirGit, t));
        // Mismo tipo de familia ⇒ mismo color; tipos de familias distintas ⇒ distinto.
        assert_eq!(color(Kind::Toml, t), color(Kind::Yaml, t));
        assert_ne!(color(Kind::Rust, t), color(Kind::Python, t));
        assert_ne!(color(Kind::JavaScript, t), color(Kind::TypeScript, t));
    }

    #[test]
    fn kind_no_asigna_memoria_con_21k_nombres() {
        let exts = [
            "rs", "PY", "ts", "tsx", "json", "lock", "md", "toml", "png", "xyz", "html", "c", "go",
            "ps1", "sql", "yaml",
        ];
        let names: Vec<String> = (0..21_000)
            .map(|i| format!("archivo_{i}.{}", exts[i % exts.len()]))
            .collect();
        let before = ALLOCS.with(|a| a.get());
        let mut acc = 0usize;
        for (i, n) in names.iter().enumerate() {
            acc += kind(n, i % 50 == 0, i % 2 == 0) as usize;
            acc += kind("Dockerfile", false, false) as usize;
        }
        let after = ALLOCS.with(|a| a.get());
        assert!(acc > 0);
        assert_eq!(after - before, 0, "kind() asignó memoria");
    }
}
