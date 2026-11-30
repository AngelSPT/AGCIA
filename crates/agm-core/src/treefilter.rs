//! Filtro del árbol de archivos (story 114, FR-89 b; architecture §16.2): predicado puro `visible(entry)` y filtro
//! incremental por nombre, aplicados por `TreeModel::rebuild` sobre lo ya cargado (jamás releen el disco).
//!
//! Tres capas: (1) «Ocultar ignorados» (`TreeEntry::ignored`, story 113), (2) patrones glob del usuario (`hidden_patterns`;
//! un patrón sin `/` se compara con el NOMBRE en cualquier nivel, con `/` o anclado con `/` inicial con la ruta relativa;
//! `/` final = solo carpetas) y (3) el texto del filtro (subcadena sin distinguir mayúsculas), que deja solo las
//! coincidencias y sus ancestros. Ocultar una carpeta oculta todo su contenido. Un glob que `globset` no admite se
//! descarta sin pánico (el aviso ya lo da `settings::glob_is_valid`, story 103).
use agm_proto::TreeEntry;
use globset::{Glob, GlobSet, GlobSetBuilder};
use std::collections::HashSet;
use std::sync::Arc;

/// Un grupo de patrones. Los literales (`target`) y las extensiones (`*.log`), que son casi todos, se resuelven sin pasar
/// por el autómata de `globset` (mucho más barato por entrada, también en compilaciones de depuración).
#[derive(Default)]
struct Matcher {
    literals: HashSet<String>,
    suffixes: Vec<String>,
    set: Option<GlobSet>,
}

const META: &[char] = &['*', '?', '[', ']', '{', '}', '\\'];

impl Matcher {
    fn is_match(&self, s: &str) -> bool {
        self.literals.contains(s)
            || self.suffixes.iter().any(|x| s.ends_with(x.as_str()))
            || self.set.as_ref().is_some_and(|g| g.is_match(s))
    }
    fn is_empty(&self) -> bool {
        self.literals.is_empty() && self.suffixes.is_empty() && self.set.is_none()
    }
}

struct MatcherBuilder {
    m: Matcher,
    set: GlobSetBuilder,
    has_set: bool,
}

impl MatcherBuilder {
    fn new() -> Self {
        MatcherBuilder {
            m: Matcher::default(),
            set: GlobSetBuilder::new(),
            has_set: false,
        }
    }
    fn add(&mut self, pat: &str, g: Glob) {
        if !pat.contains(META) {
            self.m.literals.insert(pat.to_string());
        } else if let Some(x) = pat
            .strip_prefix('*')
            .filter(|x| !x.is_empty() && !x.contains(META))
        {
            self.m.suffixes.push(x.to_string());
        } else {
            self.set.add(g);
            self.has_set = true;
        }
    }
    fn build(self) -> Matcher {
        let mut m = self.m;
        if self.has_set {
            m.set = self.set.build().ok();
        }
        m
    }
}

/// Patrones ocultos compilados (conjuntos de `globset`: una sola pasada por entrada, sin recorrer patrón a patrón).
#[derive(Default)]
pub struct PatternSet {
    raw: Vec<String>,
    names: Matcher,
    name_dirs: Matcher,
    paths: Matcher,
    path_dirs: Matcher,
}

impl PatternSet {
    /// Compila `patterns` (los vacíos o no admitidos se ignoran).
    pub fn new(patterns: &[String]) -> Self {
        let mut b: [MatcherBuilder; 4] = std::array::from_fn(|_| MatcherBuilder::new());
        let mut raw = Vec::new();
        for p in patterns {
            let t = p.trim();
            let (dir_only, t) = match t.strip_suffix('/') {
                Some(x) => (true, x),
                None => (false, t),
            };
            let (anchored, t) = match t.strip_prefix('/') {
                Some(x) => (true, x),
                None => (false, t),
            };
            if t.is_empty() {
                continue;
            }
            let Ok(g) = Glob::new(t) else { continue };
            let by_path = anchored || t.contains('/');
            let slot = usize::from(by_path) * 2 + usize::from(dir_only);
            b[slot].add(t, g);
            raw.push(p.clone());
        }
        let mut sets = b.into_iter().map(MatcherBuilder::build);
        let mut next = || sets.next().unwrap_or_default();
        PatternSet {
            raw,
            names: next(),
            name_dirs: next(),
            paths: next(),
            path_dirs: next(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.raw.is_empty()
    }
    /// Los patrones válidos tal como se dieron.
    pub fn raw(&self) -> &[String] {
        &self.raw
    }
    fn needs_path(&self) -> bool {
        !self.paths.is_empty() || !self.path_dirs.is_empty()
    }
    /// ¿Oculta el patrón esta entrada? `rel` solo se mira si hay patrones con ruta.
    pub fn hides(&self, name: &str, rel: &str, is_dir: bool) -> bool {
        self.names.is_match(name)
            || (is_dir && self.name_dirs.is_match(name))
            || self.paths.is_match(rel)
            || (is_dir && self.path_dirs.is_match(rel))
    }
    /// Primer patrón que oculta la ruta `rel` (relativa, con `/`): mira cada nivel (una carpeta oculta lo de dentro). Lo usa
    /// el aviso de «guardado pero oculto» (story 119) para señalar el patrón del usuario.
    pub fn first_hiding(&self, rel: &str) -> Option<&str> {
        let comps: Vec<&str> = rel.split('/').filter(|c| !c.is_empty()).collect();
        let mut acc = String::new();
        for (i, c) in comps.iter().enumerate() {
            if !acc.is_empty() {
                acc.push('/');
            }
            acc.push_str(c);
            // El último componente puede ser carpeta o archivo (no se sabe aquí): vale cualquiera de los dos casos.
            let kinds: &[bool] = if i + 1 < comps.len() {
                &[true]
            } else {
                &[false, true]
            };
            for &is_dir in kinds {
                if self.hides(c, &acc, is_dir) {
                    return self
                        .raw
                        .iter()
                        .map(String::as_str)
                        .find(|p| PatternSet::new(&[(*p).to_string()]).hides(c, &acc, is_dir));
                }
            }
        }
        None
    }
}

/// Resultado de evaluar un filtro sobre una lista de entradas (en el orden de la lista).
pub struct Keep {
    /// La entrada se muestra (coincidencia o ancestro de una; sin texto: simplemente no está oculta).
    pub keep: Vec<bool>,
    /// La entrada tiene algún hijo mostrado.
    pub kids: Vec<bool>,
}

/// Filtro del árbol: texto + «Ocultar ignorados» + patrones.
#[derive(Clone)]
pub struct TreeFilter {
    /// Texto en minúsculas (vacío = sin filtro por nombre).
    query: String,
    hide_ignored: bool,
    patterns: Arc<PatternSet>,
}

impl Default for TreeFilter {
    fn default() -> Self {
        TreeFilter::new("", false, Arc::new(PatternSet::default()))
    }
}

impl PartialEq for TreeFilter {
    fn eq(&self, o: &Self) -> bool {
        self.query == o.query
            && self.hide_ignored == o.hide_ignored
            && (Arc::ptr_eq(&self.patterns, &o.patterns) || self.patterns.raw == o.patterns.raw)
    }
}

impl TreeFilter {
    pub fn new(query: &str, hide_ignored: bool, patterns: Arc<PatternSet>) -> Self {
        TreeFilter {
            query: query.to_lowercase(),
            hide_ignored,
            patterns,
        }
    }
    pub fn query(&self) -> &str {
        &self.query
    }
    pub fn has_query(&self) -> bool {
        !self.query.is_empty()
    }
    /// Sin texto, sin ocultar ignorados y sin patrones: el árbol completo.
    pub fn is_identity(&self) -> bool {
        self.query.is_empty() && !self.hide_ignored && self.patterns.is_empty()
    }
    /// Copia con otro texto (mismos ignorados y patrones).
    pub fn with_query(&self, query: &str) -> Self {
        TreeFilter::new(query, self.hide_ignored, self.patterns.clone())
    }
    /// Predicado base `visible(entry)` (sin el texto): ¿se oculta por ignorada o por un patrón? `rel` solo importa con
    /// patrones con ruta.
    pub fn visible(&self, name: &str, rel: &str, is_dir: bool, ignored: bool) -> bool {
        !(self.patterns.hides(name, rel, is_dir) || (self.hide_ignored && ignored))
    }
    /// ¿El nombre contiene el texto (sin distinguir mayúsculas)? Sin texto, siempre.
    pub fn matches(&self, name: &str) -> bool {
        contains_ci(name, &self.query)
    }

    /// Evalúa todas las entradas en O(n): una pasada con pila de ancestros (cada ancestro se marca una sola vez). Lo oculto
    /// se salta con todo su contenido. Sin texto, `keep` = no oculto.
    pub fn keep(&self, entries: &[TreeEntry]) -> Keep {
        let n = entries.len();
        let mut keep = vec![false; n];
        let mut kids = vec![false; n];
        let q = self.has_query();
        let need_path = self.patterns.needs_path();
        let mut stack: Vec<usize> = Vec::new();
        let mut buf = String::new();
        let mut ends: Vec<usize> = Vec::new();
        let mut skip: Option<u16> = None;
        for (i, e) in entries.iter().enumerate() {
            if let Some(h) = skip {
                if e.depth > h {
                    continue;
                }
                skip = None;
            }
            let d = (e.depth as usize).min(stack.len());
            stack.truncate(d);
            let rel: &str = if need_path {
                ends.truncate(d);
                buf.truncate(ends.last().copied().unwrap_or(0));
                if !buf.is_empty() {
                    buf.push('/');
                }
                buf.push_str(&e.name);
                ends.push(buf.len());
                &buf
            } else {
                ""
            };
            if !self.visible(&e.name, rel, e.is_dir, e.ignored) {
                skip = Some(e.depth);
                continue;
            }
            stack.push(i);
            if !q {
                keep[i] = true;
                if d > 0 {
                    kids[stack[d - 1]] = true;
                }
            } else if self.matches(&e.name) {
                keep[i] = true;
                for k in (0..d).rev() {
                    let j = stack[k];
                    kids[j] = true;
                    if keep[j] {
                        break;
                    }
                    keep[j] = true;
                }
            }
        }
        Keep { keep, kids }
    }
}

/// Subcadena sin distinguir mayúsculas; `needle` ya en minúsculas. Sin reservar memoria para nombres ASCII (el caso común).
fn contains_ci(hay: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    if hay.is_ascii() && needle.is_ascii() {
        let (h, n) = (hay.as_bytes(), needle.as_bytes());
        if n.len() > h.len() {
            return false;
        }
        let first = n[0];
        for i in 0..=(h.len() - n.len()) {
            if h[i].to_ascii_lowercase() != first {
                continue;
            }
            let mut j = 1;
            while j < n.len() && h[i + j].to_ascii_lowercase() == n[j] {
                j += 1;
            }
            if j == n.len() {
                return true;
            }
        }
        return false;
    }
    hay.to_lowercase().contains(needle)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::time::Instant;

    fn e(depth: u16, is_dir: bool, name: &str, ignored: bool) -> TreeEntry {
        TreeEntry {
            is_dir,
            depth,
            name: name.into(),
            ignored,
        }
    }
    fn pats(p: &[&str]) -> Arc<PatternSet> {
        Arc::new(PatternSet::new(
            &p.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        ))
    }
    fn names(v: &[TreeEntry], k: &Keep) -> Vec<String> {
        v.iter()
            .zip(&k.keep)
            .filter(|(_, k)| **k)
            .map(|(e, _)| e.name.clone())
            .collect()
    }
    fn sample() -> Vec<TreeEntry> {
        vec![
            e(0, true, "src", false),
            e(1, true, "tabs", false),
            e(2, false, "render.rs", false),
            e(1, false, "main.rs", false),
            e(0, true, "target", true),
            e(1, false, "x.o", true),
            e(0, false, "Tabla.md", false),
            e(0, false, "captura-1.png", true),
        ]
    }

    #[test]
    fn texto_deja_coincidencias_y_ancestros() {
        let v = sample();
        let f = TreeFilter::new("TAB", false, pats(&[]));
        let k = f.keep(&v);
        assert_eq!(names(&v, &k), ["src", "tabs", "Tabla.md"]);
        assert!(k.kids[0] && !k.kids[1]);
        let k = f.with_query("render").keep(&v);
        assert_eq!(names(&v, &k), ["src", "tabs", "render.rs"]);
        assert!(k.kids[0] && k.kids[1]);
        assert!(names(&v, &f.with_query("zzz").keep(&v)).is_empty());
    }

    #[test]
    fn ocultar_ignorados_quita_carpeta_y_contenido() {
        let v = sample();
        let k = TreeFilter::new("", true, pats(&[])).keep(&v);
        assert_eq!(
            names(&v, &k),
            ["src", "tabs", "render.rs", "main.rs", "Tabla.md"]
        );
        let k = TreeFilter::new("", false, pats(&[])).keep(&v);
        assert_eq!(names(&v, &k).len(), v.len());
    }

    #[test]
    fn patrones_por_nombre_ruta_y_carpeta() {
        let v = sample();
        let k = TreeFilter::new("", false, pats(&["target", "*.png"])).keep(&v);
        assert_eq!(
            names(&v, &k),
            ["src", "tabs", "render.rs", "main.rs", "Tabla.md"]
        );
        // con ruta, anclado y solo carpetas
        let k = TreeFilter::new("", false, pats(&["src/tabs"])).keep(&v);
        assert!(!names(&v, &k).contains(&"render.rs".to_string()));
        assert!(names(&v, &k).contains(&"main.rs".to_string()));
        let k = TreeFilter::new("", false, pats(&["/tabs"])).keep(&v);
        assert!(
            names(&v, &k).contains(&"render.rs".to_string()),
            "anclado a la raíz: tabs no es de la raíz"
        );
        let k = TreeFilter::new("", false, pats(&["main.rs/"])).keep(&v);
        assert!(
            names(&v, &k).contains(&"main.rs".to_string()),
            "con / final solo carpetas"
        );
    }

    #[test]
    fn patron_invalido_o_vacio_no_entra_en_panico() {
        let p = PatternSet::new(&["{a".into(), "".into(), "  ".into(), "/".into(), "ok".into()]);
        assert_eq!(p.raw(), ["ok"]);
        assert!(p.hides("ok", "ok", false));
    }

    #[test]
    fn primer_patron_que_oculta_una_ruta() {
        let p = PatternSet::new(&["*.log".into(), "build".into()]);
        assert_eq!(p.first_hiding("a/b.log"), Some("*.log"));
        assert_eq!(p.first_hiding("build/x/y.txt"), Some("build"));
        assert_eq!(p.first_hiding("src/a.rs"), None);
    }

    #[test]
    fn comparacion_sin_mayusculas_y_unicode() {
        assert!(contains_ci("README.md", "readme"));
        assert!(contains_ci("Ñandú.txt", "ñand"));
        assert!(!contains_ci("a", "ab"));
    }

    /// Comprueba el presupuesto de AC4 (FR-89): 50 ms por pulsación con 50 000 entradas. En `--release` (el binario real) el
    /// límite es absoluto: 50 ms. En depuración (donde corre `check.sh`, a veces con el host cargado por otras compilaciones)
    /// la hora de pared no sirve: se compara con una pasada de referencia de la misma forma (una asignación por entrada),
    /// medida en el mismo instante, y se exige una razón < 25 (en un host tranquilo sale ~4; un coste O(n²) saldría ~1000).
    /// Se toma el mejor de 12 intentos con pausas, para caer en algún instante tranquilo. `prep` va antes de cada intento.
    pub(crate) fn budget_check(
        label: &str,
        v: &[TreeEntry],
        mut prep: impl FnMut(usize),
        mut work: impl FnMut(),
    ) -> f64 {
        let (mut best_ms, mut best_ratio) = (f64::MAX, f64::MAX);
        for k in 0..12 {
            prep(k);
            std::thread::sleep(std::time::Duration::from_millis(15));
            let t = Instant::now();
            let n: usize = v.iter().map(|e| e.name.to_lowercase().len()).sum();
            std::hint::black_box(n);
            let reference = t.elapsed().as_secs_f64() * 1000.;
            let t = Instant::now();
            work();
            let ms = t.elapsed().as_secs_f64() * 1000.;
            best_ms = best_ms.min(ms);
            best_ratio = best_ratio.min(ms / reference.max(0.01));
        }
        if cfg!(debug_assertions) {
            assert!(
                best_ratio < 25.,
                "{label}: {best_ms:.1} ms = {best_ratio:.1}x la pasada de referencia (límite 25x)"
            );
        } else {
            assert!(
                best_ms < 50.,
                "{label}: {best_ms:.1} ms con {} entradas (límite 50 ms)",
                v.len()
            );
        }
        best_ms
    }

    /// AC4 de FR-89: < 50 ms por pulsación con 50 000 entradas (texto + ignorados + patrones). Se toma el mejor de 12 por
    /// ruido del host; el filtro es O(n) sin reservas por entrada.
    #[test]
    fn rendimiento_50000_entradas_por_pulsacion() {
        let mut v = Vec::with_capacity(50_100);
        for d in 0..500 {
            v.push(e(0, true, &format!("carpeta{d}"), d % 7 == 0));
            for f in 0..99 {
                let n = if f % 11 == 0 {
                    format!("Tabla_{d}_{f}.rs")
                } else {
                    format!("archivo_{d}_{f}.txt")
                };
                v.push(e(1, false, &n, d % 7 == 0));
            }
        }
        assert!(v.len() >= 50_000);
        let p = pats(&["*.log", "node_modules", "target", "build/", "src/gen"]);
        for typed in ["t", "ta", "tab", "tabl", "tabla"] {
            let f = TreeFilter::new(typed, true, p.clone());
            budget_check(
                &format!("«{typed}»"),
                &v,
                |_| {},
                || {
                    let k = f.keep(&v);
                    assert!(k.keep.iter().any(|x| *x));
                },
            );
        }
    }
}
