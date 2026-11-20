//! Visor de código de solo lectura (story 14, FR-6/FR-9). Sin UI: lectura (con tope), troceado en líneas,
//! resaltado con `syntect` (S17) y búsqueda difusa por nombre (Ctrl+P).
//!
//! Lectura: carpetas WSL -> `READ_FILE` del helper compartido (no UNC: `\\wsl.localhost` es mucho más lento,
//! architecture §5; ni `wsl.exe` por lectura: ~190 ms de arranque); carpetas de Windows -> `std::fs`.
//! Los syntaxes/temas se cargan una sola vez (`preload`, desde un hilo tras el primer frame, NFR-1).
use crate::tree::{HelperPool, Root};
use std::ops::Range;
use std::sync::OnceLock;
use syntect::easy::HighlightLines;
use syntect::highlighting::{Theme, ThemeSet};
use syntect::parsing::{SyntaxReference, SyntaxSet};

/// Tope de lectura: por encima se trunca y se avisa (un archivo de 1 MB entra entero).
pub const MAX_BYTES: u64 = 2 * 1024 * 1024;
/// Las líneas más largas se cortan al mostrarlas (minificados): ni se resaltan ni se pintan enteras.
pub const MAX_LINE_CHARS: usize = 2000;
/// Ancho del tabulador al expandirlo.
const TAB: usize = 4;

/// Contenido leído de un fichero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    pub text: String,
    pub truncated: bool,
    pub total: u64,
    /// Contiene NUL en los primeros 8 KB: no se muestra como texto.
    pub binary: bool,
}

/// Convierte bytes crudos en [`Loaded`]. Si estaba truncado se descarta la línea cortada a medias.
pub fn decode(mut data: Vec<u8>, truncated: bool, total: u64) -> Loaded {
    if data.iter().take(8192).any(|&b| b == 0) {
        return Loaded { text: String::new(), truncated, total, binary: true };
    }
    if truncated {
        if let Some(i) = data.iter().rposition(|&b| b == b'\n') {
            data.truncate(i + 1);
        }
    }
    Loaded { text: String::from_utf8_lossy(&data).into_owned(), truncated, total, binary: false }
}

/// Lee `full` (ruta en el sistema de `root`). Bloqueante: llamar desde un hilo de fondo.
pub fn load(root: &Root, full: &str, pool: &HelperPool) -> Result<Loaded, String> {
    match root {
        Root::Wsl { distro, .. } => {
            let (data, truncated, total) = pool.read_file(distro, full, MAX_BYTES)?;
            Ok(decode(data, truncated, total))
        }
        Root::Local { .. } => {
            use std::io::Read;
            let f = std::fs::File::open(full).map_err(|e| format!("no se pudo abrir {full}: {e}"))?;
            let meta = f.metadata().map_err(|e| e.to_string())?;
            if !meta.is_file() {
                return Err("no es un fichero regular".into());
            }
            let mut buf = Vec::with_capacity(meta.len().min(MAX_BYTES) as usize);
            f.take(MAX_BYTES).read_to_end(&mut buf).map_err(|e| e.to_string())?;
            let truncated = meta.len() > buf.len() as u64;
            Ok(decode(buf, truncated, meta.len()))
        }
    }
}

/// Líneas listas para pintar: sin `\r`, tabuladores expandidos, cortadas a [`MAX_LINE_CHARS`].
pub fn split_lines(text: &str) -> Vec<String> {
    text.lines().map(prepare_line).collect()
}

fn prepare_line(l: &str) -> String {
    let mut out = String::with_capacity(l.len());
    let mut col = 0;
    for ch in l.chars() {
        if col >= MAX_LINE_CHARS {
            out.push('…');
            break;
        }
        if ch == '\t' {
            let n = TAB - col % TAB;
            out.extend(std::iter::repeat_n(' ', n));
            col += n;
        } else {
            out.push(ch);
            col += 1;
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Resaltado
// ---------------------------------------------------------------------------------------------

struct Assets {
    ss: SyntaxSet,
    theme: Theme,
}

static ASSETS: OnceLock<Assets> = OnceLock::new();

fn assets() -> &'static Assets {
    ASSETS.get_or_init(|| {
        let ss = SyntaxSet::load_defaults_newlines();
        let mut ts = ThemeSet::load_defaults();
        let theme = ts.themes.remove("base16-ocean.dark").or_else(|| ts.themes.into_values().next()).expect("temas por defecto");
        Assets { ss, theme }
    })
}

/// Carga syntaxes y tema (idempotente, bloqueante). Se llama desde un hilo tras el primer frame.
pub fn preload() {
    let _ = assets();
}

/// Un tramo coloreado de una línea: rango en bytes y color `0xRRGGBB`.
pub type Span = (Range<usize>, u32);

/// Resaltador incremental de un fichero: se alimenta línea a línea (el estado de análisis es secuencial).
pub struct Highlighter {
    hl: Option<HighlightLines<'static>>,
    /// Nombre del lenguaje detectado (`Rust`, `Python`, `XML`…) o `Texto`.
    pub language: String,
}

impl Highlighter {
    /// Elige el lenguaje por extensión/nombre; si no, por la primera línea (`#!/usr/bin/env python`, `<?xml`).
    pub fn new(path: &str, first_line: &str) -> Self {
        let a = assets();
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        let ext = name.rsplit_once('.').map(|x| x.1).unwrap_or("");
        let syn: Option<&'static SyntaxReference> = a
            .ss
            .find_syntax_by_extension(ext)
            .or_else(|| a.ss.find_syntax_by_extension(name))
            .or_else(|| a.ss.find_syntax_by_first_line(first_line))
            .filter(|s| s.name != "Plain Text");
        match syn {
            Some(s) => Highlighter { hl: Some(HighlightLines::new(s, &a.theme)), language: s.name.clone() },
            None => Highlighter { hl: None, language: "Texto".into() },
        }
    }

    /// Spans de la siguiente línea (sin salto de línea). Texto plano => vacío (se pinta con el color por defecto).
    pub fn line(&mut self, text: &str) -> Vec<Span> {
        let Some(hl) = self.hl.as_mut() else { return Vec::new() };
        // Una línea cortada por `MAX_LINE_CHARS` no se analiza: evita el coste de minificados.
        if text.ends_with('…') && text.chars().count() > MAX_LINE_CHARS {
            return Vec::new();
        }
        let mut with_nl = String::with_capacity(text.len() + 1);
        with_nl.push_str(text);
        with_nl.push('\n');
        let Ok(parts) = hl.highlight_line(&with_nl, &assets().ss) else { return Vec::new() };
        let mut out = Vec::with_capacity(parts.len());
        let mut pos = 0;
        for (st, s) in parts {
            let end = (pos + s.len()).min(text.len());
            if end > pos {
                let c = st.foreground;
                out.push((pos..end, (c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32));
            }
            pos += s.len();
        }
        out
    }
}

// ---------------------------------------------------------------------------------------------
// Búsqueda por nombre (Ctrl+P)
// ---------------------------------------------------------------------------------------------

/// Puntuación de `query` (subsecuencia, sin distinguir mayúsculas) sobre la ruta `path`; `None` si no coincide.
/// Premia coincidir en el nombre de archivo, el inicio de palabra y los caracteres contiguos, y penaliza rutas largas.
pub fn fuzzy_score(path: &str, query: &str) -> Option<i64> {
    let q: Vec<char> = query.chars().filter(|c| !c.is_whitespace()).flat_map(|c| c.to_lowercase()).collect();
    if q.is_empty() {
        return Some(0);
    }
    let p: Vec<char> = path.chars().flat_map(|c| c.to_lowercase()).collect();
    let name_start = p.iter().rposition(|&c| c == '/' || c == '\\').map_or(0, |i| i + 1);
    let mut score = 0i64;
    let (mut qi, mut prev) = (0usize, None::<usize>);
    for (i, &c) in p.iter().enumerate() {
        if qi < q.len() && c == q[qi] {
            score += 1;
            if i > 0 && prev == Some(i - 1) {
                score += 5; // contiguo
            }
            if i == 0 || matches!(p[i - 1], '/' | '\\' | '_' | '-' | '.' | ' ') {
                score += 8; // inicio de palabra
            }
            if i >= name_start {
                score += 3; // dentro del nombre
            }
            prev = Some(i);
            qi += 1;
        }
    }
    if qi < q.len() {
        return None;
    }
    // el nombre contiene la consulta tal cual: gran premio
    let name: String = p[name_start..].iter().collect();
    let qs: String = q.iter().collect();
    if name.contains(&qs) {
        score += 40;
    }
    if name.starts_with(&qs) {
        score += 20;
    }
    Some(score * 10 - p.len() as i64)
}

/// Los `limit` mejores resultados (índices en `paths`), de mayor a menor puntuación.
pub fn fuzzy_filter(paths: &[String], query: &str, limit: usize) -> Vec<usize> {
    let mut v: Vec<(i64, usize)> = paths.iter().enumerate().filter_map(|(i, p)| fuzzy_score(p, query).map(|s| (s, i))).collect();
    v.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    v.truncate(limit);
    v.into_iter().map(|x| x.1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hl_all(path: &str, src: &str) -> (String, Vec<Vec<Span>>) {
        let lines = split_lines(src);
        let mut h = Highlighter::new(path, lines.first().map_or("", |s| s));
        let out = lines.iter().map(|l| h.line(l)).collect();
        (h.language.clone(), out)
    }

    #[test]
    fn lenguajes_rs_py_xml() {
        let (l, s) = hl_all("src/main.rs", "fn main() {\n    let x = \"hola\"; // c\n}\n");
        assert_eq!(l, "Rust");
        assert!(s[1].len() > 3, "{:?}", s[1]);
        let (l, s) = hl_all("a/b.py", "def f(x):\n    return 'a' + str(x)\n");
        assert_eq!(l, "Python");
        assert!(s[0].len() > 1);
        let (l, s) = hl_all("c.xml", "<?xml version=\"1.0\"?>\n<a b=\"c\"><d/></a>\n");
        assert_eq!(l, "XML");
        assert!(s[1].len() > 2);
        // distintos colores en una misma línea (palabra clave vs cadena)
        let cols: std::collections::HashSet<u32> = hl_all("m.rs", "let s = \"x\";\n").1[0].iter().map(|x| x.1).collect();
        assert!(cols.len() >= 2, "{cols:?}");
    }

    #[test]
    fn spans_cubren_la_linea_en_fronteras_de_caracter() {
        let (_, s) = hl_all("m.rs", "let ñandú = \"añb€\"; // ü\n");
        let line = "let ñandú = \"añb€\"; // ü";
        let mut pos = 0;
        for (r, _) in &s[0] {
            assert_eq!(r.start, pos);
            assert!(line.is_char_boundary(r.start) && line.is_char_boundary(r.end));
            pos = r.end;
        }
        assert_eq!(pos, line.len());
    }

    #[test]
    fn lenguaje_por_primera_linea_y_texto_plano() {
        assert_eq!(hl_all("script", "#!/usr/bin/env python3\nprint(1)\n").0, "Python");
        let (l, s) = hl_all("notas.zzz", "nada\n");
        assert_eq!(l, "Texto");
        assert!(s[0].is_empty());
    }

    #[test]
    fn lineas_tabs_cr_y_corte() {
        assert_eq!(split_lines("a\tb\r\nc\n"), vec!["a   b", "c"]);
        let l = &split_lines(&"x".repeat(5000))[0];
        assert_eq!(l.chars().count(), MAX_LINE_CHARS + 1);
        let mut h = Highlighter::new("a.rs", "");
        assert!(h.line(l).is_empty());
    }

    #[test]
    fn decode_binario_y_truncado() {
        assert!(decode(vec![1, 0, 2], false, 3).binary);
        let d = decode(b"uno\ndos\ntre".to_vec(), true, 100);
        assert_eq!(d.text, "uno\ndos\n");
        assert!(d.truncated);
        assert_eq!(decode("é\n".as_bytes().to_vec(), false, 3).text, "é\n");
        assert!(decode(vec![0xff, b'a'], false, 2).text.contains('a')); // UTF-8 inválido: lossy, sin pánico
    }

    #[test]
    fn load_local_trunca_archivos_grandes() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("big.txt");
        std::fs::write(&p, "linea de relleno 0123456789\n".repeat(120_000)).unwrap(); // ~3,2 MB
        let pool = HelperPool::with_spawner(Box::new(|_| Err(crate::helper_client::HelperError::NoHello)));
        let root = Root::Local { path: d.path().to_string_lossy().into_owned() };
        let l = load(&root, &p.to_string_lossy(), &pool).unwrap();
        assert!(l.truncated && l.total > MAX_BYTES && l.text.len() as u64 <= MAX_BYTES && l.text.ends_with('\n'));
        assert!(load(&root, &d.path().to_string_lossy(), &pool).is_err());
        assert!(load(&root, &d.path().join("no").to_string_lossy(), &pool).is_err());
    }

    /// Lectura de una carpeta WSL por el pool con el helper real (si está compilado en target/debug).
    #[test]
    #[ignore = "requiere target/debug/agm-helper (Linux/WSL): scripts/check.sh usa --include-ignored"]
    fn load_wsl_por_helper_real() {
        let bin = crate::helper_client::tests::helper_debug_bin();
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f.rs");
        std::fs::write(&p, "fn main() {}\n".repeat(200_000)).unwrap(); // ~2,6 MB
        let pool = HelperPool::with_spawner(Box::new(move |_| crate::helper_client::HelperClient::spawn_with(bin, &["--stdio"], "t")));
        let root = Root::Wsl { distro: "x".into(), path: d.path().to_string_lossy().into_owned() };
        let l = load(&root, &p.to_string_lossy(), &pool).unwrap();
        assert!(l.truncated && l.total > MAX_BYTES && l.text.len() as u64 <= MAX_BYTES && !l.binary);
        assert!(load(&root, &d.path().to_string_lossy(), &pool).is_err());
        std::fs::write(d.path().join("b.bin"), [0u8, 1, 2]).unwrap();
        assert!(load(&root, &d.path().join("b.bin").to_string_lossy(), &pool).unwrap().binary);
        assert_eq!(pool.spawned(), 1);
    }

    #[test]
    fn fuzzy_prefiere_nombre_y_exige_subsecuencia() {
        let v: Vec<String> = ["src/main.rs", "src/domain/model.rs", "docs/maintenance.md", "README.md", "ñandú/mañana.txt"].map(String::from).to_vec();
        assert_eq!(v[fuzzy_filter(&v, "main", 5)[0]], "src/main.rs");
        assert_eq!(fuzzy_filter(&v, "readme", 5), vec![3]);
        assert!(fuzzy_filter(&v, "zzz", 5).is_empty());
        assert_eq!(fuzzy_filter(&v, "MAÑ", 5), vec![4]);
        assert_eq!(fuzzy_filter(&v, "", 3).len(), 3);
        assert_eq!(v[fuzzy_filter(&v, "mdl", 5)[0]], "src/domain/model.rs");
    }

    /// Tiempos de referencia (no falla): `cargo test -p agm-core --release viewer::tests::bench -- --nocapture`.
    #[test]
    fn bench_1mb() {
        use std::time::Instant;
        let t = Instant::now();
        preload();
        eprintln!("preload syntect: {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
        let rs = "use std::collections::HashMap;\n\n/// Doc\npub fn f(x: &str) -> Option<u32> {\n    let m: HashMap<String, u32> = HashMap::new();\n    for (k, v) in &m { println!(\"{k}={v}\"); }\n    x.parse().ok() // fin\n}\n".repeat(4500);
        let py = "def f(x):\n    return [i for i in range(x) if i % 2]  # c\n\nclass A:\n    pass\n".repeat(8000);
        let xml = "<a b=\"c\"><d>texto</d><!-- c --></a>\n".repeat(25000);
        for (name, src) in [("m.rs", rs), ("m.py", py), ("m.xml", xml)] {
            let t = Instant::now();
            let l = decode(src.clone().into_bytes(), false, src.len() as u64);
            let lines = split_lines(&l.text);
            let t_split = t.elapsed();
            let mut h = Highlighter::new(name, &lines[0]);
            let t1 = Instant::now();
            let first: Vec<_> = lines.iter().take(200).map(|x| h.line(x)).collect();
            let t_first = t1.elapsed();
            let all: Vec<_> = lines.iter().skip(200).map(|x| h.line(x)).collect();
            eprintln!("{name}: {} KB, {} lineas; trocear {:.1} ms; primeras 200 lineas {:.1} ms; todo {:.1} ms ({})", src.len() / 1024, lines.len(), t_split.as_secs_f64() * 1e3, t_first.as_secs_f64() * 1e3, t1.elapsed().as_secs_f64() * 1e3, first.len() + all.len());
        }
    }
}
