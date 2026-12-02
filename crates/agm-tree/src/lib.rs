//! Criterio único del árbol de archivos (story 13): el mismo recorrido y el mismo filtro de ignore para el
//! helper de WSL y para el árbol de Windows en proceso, de modo que no puedan divergir.
pub mod grep;
mod lockok;
pub mod order;
pub mod watch;

pub use order::{cmp_entry, order};

use crate::lockok::LockOk;
use agm_proto::TreeEntry;
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Recorrido DFS (sin ordenar: el orden lo da [`order`], FR-33) que respeta `.gitignore` (aunque la raíz no sea un repo), excluye `.git`
/// y no sigue symlinks. `max_depth = Some(1)` lista solo los hijos directos.
pub fn walker(path: impl AsRef<Path>, hidden: bool, max_depth: Option<usize>) -> ignore::Walk {
    walker_with(path, hidden, max_depth, false)
}

/// Como [`walker`]; con `show_ignored` (story 113, FR-89 a) no aplica `.gitignore` ni `.git/info/exclude`: lista también lo
/// ignorado (quien llama lo marca con [`Filter::is_ignored`]). `.git` sigue excluido y `.ignore` sigue aplicándose.
pub fn walker_with(
    path: impl AsRef<Path>,
    hidden: bool,
    max_depth: Option<usize>,
    show_ignored: bool,
) -> ignore::Walk {
    ignore::WalkBuilder::new(path)
        .hidden(!hidden)
        .git_ignore(!show_ignored)
        .git_exclude(!show_ignored)
        .git_global(false)
        .require_git(false)
        .max_depth(max_depth)
        .filter_entry(|e| e.file_name() != ".git")
        .build()
}

/// Lista (ordenada con [`order`]) lo que cuelga de `path` como [`TreeEntry`] con profundidad 0 = hijos directos (story 113).
/// Con `show_ignored` incluye también lo ignorado y lo marca (`ignored`): una entrada está ignorada si el recorrido
/// normal (con `.gitignore`, incluidos los de los ancestros de `path`) no la devuelve. Lo ignorado por un ancestro de
/// `path` (o por `path` mismo) no se puede saber desde aquí: quien lista una subcarpeta ignorada propaga la marca.
pub fn list_entries(
    path: impl AsRef<Path>,
    hidden: bool,
    max_depth: Option<usize>,
    show_ignored: bool,
) -> Vec<TreeEntry> {
    let path = path.as_ref();
    let visible: Option<std::collections::HashSet<PathBuf>> = show_ignored.then(|| {
        walker_with(path, hidden, max_depth, false)
            .flatten()
            .map(|e| e.into_path())
            .collect()
    });
    let mut v = Vec::new();
    for r in walker_with(path, hidden, max_depth, show_ignored) {
        let Ok(e) = r else { continue };
        if e.depth() == 0 {
            continue;
        }
        v.push(TreeEntry {
            is_dir: e.file_type().is_some_and(|t| t.is_dir()),
            depth: (e.depth() - 1) as u16,
            ignored: visible.as_ref().is_some_and(|s| !s.contains(e.path())),
            name: e.file_name().to_string_lossy().into_owned(),
        });
    }
    order(&mut v);
    v
}

/// ¿Es un fichero que cambia las reglas de ignore (`.gitignore` en cualquier nivel o `.git/info/exclude`)?
/// Cualquier evento sobre él (create, modify, remove, rename) obliga a relistar entero.
pub fn is_rules_file(path: &Path) -> bool {
    if path.file_name().is_some_and(|n| n == ".gitignore") {
        return true;
    }
    let mut c = path.components().rev();
    matches!((c.next(), c.next(), c.next()), (Some(a), Some(b), Some(g)) if a.as_os_str() == "exclude" && b.as_os_str() == "info" && g.as_os_str() == ".git")
}

type Matcher = Option<Arc<Gitignore>>;

/// Por qué se ignora una ruta (story 119): la regla tal cual está escrita y el archivo que la contiene.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IgnoreReason {
    /// Patrón original (`captura-*.png`, `dist/`).
    pub pattern: String,
    /// Archivo de reglas: `.gitignore` (o `.git/info/exclude`) con ruta relativa a la raíz, separador `/`.
    pub source: String,
    /// Ruta (relativa a la raíz, `/`) del ancestro ignorado cuando la regla lo afecta a él y no al propio elemento.
    pub via: Option<String>,
}

/// Reglas de ignore para rutas bajo `root`: `.gitignore` de cada directorio ancestro (el más profundo gana) y
/// `.git/info/exclude` de la raíz; `.git` siempre se ignora. Las reglas y el veredicto por directorio se cachean
/// (los eventos de rutas ignoradas son baratos); `reset` los invalida cuando cambia alguna regla.
pub struct Filter {
    root: PathBuf,
    cache: Mutex<HashMap<PathBuf, Matcher>>,
    dirs: Mutex<HashMap<PathBuf, bool>>,
}

impl Filter {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            cache: Mutex::new(HashMap::new()),
            dirs: Mutex::new(HashMap::new()),
        }
    }
    /// Invalida lo cacheado (cambió algún `.gitignore` o `.git/info/exclude`).
    pub fn reset(&self) {
        self.cache.lock_ok().clear();
        self.dirs.lock_ok().clear();
    }
    fn matcher(&self, dir: &Path) -> Matcher {
        let mut c = self.cache.lock_ok();
        c.entry(dir.to_path_buf())
            .or_insert_with(|| {
                let mut b = GitignoreBuilder::new(dir);
                let mut any =
                    b.add(dir.join(".gitignore")).is_none() && dir.join(".gitignore").is_file();
                if dir == self.root {
                    any |= b.add(dir.join(".git/info/exclude")).is_none()
                        && dir.join(".git/info/exclude").is_file();
                }
                if any {
                    b.build().ok().map(Arc::new)
                } else {
                    None
                }
            })
            .clone()
    }
    /// Veredicto de `path` mirando solo su último componente contra las reglas de sus ancestros.
    fn check_last(&self, path: &Path, is_dir: bool) -> bool {
        if path.file_name().is_some_and(|n| n == ".git") {
            return true;
        }
        let Some(parent) = path.parent() else {
            return false;
        };
        // matchers de root..=parent (el más profundo, al final)
        let Ok(rel) = parent.strip_prefix(&self.root) else {
            return false;
        };
        let mut cur = self.root.clone();
        let mut ms: Vec<Arc<Gitignore>> = self.matcher(&cur).into_iter().collect();
        for c in rel.components() {
            cur.push(c);
            ms.extend(self.matcher(&cur));
        }
        for m in ms.iter().rev() {
            let r = m.matched(path, is_dir);
            if r.is_ignore() {
                return true;
            }
            if r.is_whitelist() {
                break;
            }
        }
        false
    }
    fn dir_ignored(&self, dir: &Path) -> bool {
        if dir == self.root || !dir.starts_with(&self.root) {
            return false;
        }
        if let Some(&v) = self.dirs.lock_ok().get(dir) {
            return v;
        }
        let v = dir.parent().is_some_and(|p| self.dir_ignored(p)) || self.check_last(dir, true);
        self.dirs.lock_ok().insert(dir.to_path_buf(), v);
        v
    }
    /// ¿Está ignorado el directorio que contiene `path`? Barato (veredicto cacheado por directorio, sin tocar el disco):
    /// descarta los eventos de carpetas ignoradas antes de cualquier otro trabajo.
    pub fn parent_ignored(&self, path: &Path) -> bool {
        path.starts_with(&self.root) && path.parent().is_some_and(|p| self.dir_ignored(p))
    }
    /// Regla que ignora el último componente de `path` (la más profunda que decide; una negación `!` posterior la anula).
    fn reason_last(&self, path: &Path, is_dir: bool) -> Option<IgnoreReason> {
        if path.file_name().is_some_and(|n| n == ".git") {
            return Some(IgnoreReason {
                pattern: ".git".into(),
                source: "git".into(),
                via: None,
            });
        }
        let rel = path.parent()?.strip_prefix(&self.root).ok()?;
        let mut cur = self.root.clone();
        let mut ms: Vec<Arc<Gitignore>> = self.matcher(&cur).into_iter().collect();
        for c in rel.components() {
            cur.push(c);
            ms.extend(self.matcher(&cur));
        }
        for m in ms.iter().rev() {
            match m.matched(path, is_dir) {
                ignore::Match::Ignore(g) => {
                    let from = g.from().map(|f| {
                        let r = f.strip_prefix(&self.root).unwrap_or(f);
                        r.to_string_lossy().replace('\\', "/")
                    });
                    return Some(IgnoreReason {
                        pattern: g.original().to_string(),
                        source: from.unwrap_or_default(),
                        via: None,
                    });
                }
                ignore::Match::Whitelist(_) => return None,
                ignore::Match::None => {}
            }
        }
        None
    }
    /// Motivo por el que `path` no se muestra: la regla del propio elemento o, si no, la del ancestro ignorado más alto
    /// (`via`). `None` si no está ignorado. Lectura puntual de los `.gitignore` de su cadena; no recorre el árbol.
    pub fn why_ignored(&self, path: &Path, is_dir: bool) -> Option<IgnoreReason> {
        if !path.starts_with(&self.root) || path == self.root {
            return None;
        }
        let rel = path.strip_prefix(&self.root).ok()?;
        let mut cur = self.root.clone();
        let comps: Vec<_> = rel.components().collect();
        for (i, c) in comps.iter().enumerate() {
            cur.push(c);
            let last = i + 1 == comps.len();
            if let Some(mut r) = self.reason_last(&cur, if last { is_dir } else { true }) {
                if !last {
                    r.via = Some(
                        cur.strip_prefix(&self.root)
                            .unwrap_or(&cur)
                            .to_string_lossy()
                            .replace('\\', "/"),
                    );
                }
                return Some(r);
            }
        }
        None
    }
    /// ¿Está `path` (o alguno de sus ancestros bajo la raíz) ignorado?
    pub fn is_ignored(&self, path: &Path, is_dir: bool) -> bool {
        if !path.starts_with(&self.root) || path == self.root {
            return false;
        }
        path.parent().is_some_and(|p| self.dir_ignored(p)) || self.check_last(path, is_dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn rules_file_detecta_gitignore_y_exclude() {
        assert!(is_rules_file(Path::new("/r/.gitignore")));
        assert!(is_rules_file(Path::new("/r/a/b/.gitignore")));
        assert!(is_rules_file(Path::new("/r/.git/info/exclude")));
        assert!(!is_rules_file(Path::new("/r/info/exclude")));
        assert!(!is_rules_file(Path::new("/r/a.rs")));
    }

    #[test]
    fn filter_ancestros_anidados_y_whitelist() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        fs::write(p.join(".gitignore"), "target/\n*.log\n").unwrap();
        fs::create_dir_all(p.join("a/target/x")).unwrap();
        fs::create_dir_all(p.join("a/b")).unwrap();
        fs::write(p.join("a/.gitignore"), "!keep.log\nsecret\n").unwrap();
        let f = Filter::new(p);
        assert!(f.is_ignored(&p.join("target"), true));
        assert!(f.is_ignored(&p.join("target/deep/x.rs"), false));
        assert!(f.is_ignored(&p.join("a/target/x"), true));
        assert!(f.is_ignored(&p.join("a/b/x.log"), false));
        assert!(!f.is_ignored(&p.join("a/keep.log"), false));
        assert!(f.is_ignored(&p.join("a/b/secret"), false));
        assert!(f.is_ignored(&p.join(".git/HEAD"), false));
        assert!(!f.is_ignored(&p.join("a/b/ok.rs"), false));
        assert!(!f.is_ignored(p, true));
        fs::write(p.join(".gitignore"), "").unwrap();
        f.reset();
        assert!(!f.is_ignored(&p.join("target/deep/x.rs"), false));
    }

    #[test]
    fn why_ignored_exclude_anidado_negacion_y_ancestro() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        fs::create_dir_all(p.join(".git/info")).unwrap();
        fs::write(p.join(".git/info/exclude"), "captura-*.png\n").unwrap();
        fs::create_dir_all(p.join("sub/deep")).unwrap();
        fs::write(p.join("sub/.gitignore"), "*.log\n!keep.log\n").unwrap();
        fs::write(p.join(".gitignore"), "dist/\n").unwrap();
        let f = Filter::new(p);
        let r = f.why_ignored(&p.join("captura-1.png"), false).unwrap();
        assert_eq!(r.pattern, "captura-*.png");
        assert_eq!(r.source, ".git/info/exclude");
        assert_eq!(r.via, None);
        let r = f.why_ignored(&p.join("sub/a.log"), false).unwrap();
        assert_eq!(
            (r.pattern.as_str(), r.source.as_str()),
            ("*.log", "sub/.gitignore")
        );
        assert!(f.why_ignored(&p.join("sub/keep.log"), false).is_none());
        assert!(f.why_ignored(&p.join("sub/deep/ok.rs"), false).is_none());
        let r = f.why_ignored(&p.join("dist/x/y.txt"), false).unwrap();
        assert_eq!(
            (r.pattern.as_str(), r.source.as_str()),
            ("dist/", ".gitignore")
        );
        assert_eq!(r.via.as_deref(), Some("dist"));
        assert!(f.why_ignored(p, true).is_none());
    }
}

#[cfg(test)]
mod tests_ignored {
    use super::*;
    use std::fs;

    fn names(w: ignore::Walk, root: &Path) -> Vec<String> {
        let mut v: Vec<String> = w
            .flatten()
            .filter(|e| e.depth() > 0)
            .map(|e| {
                e.path()
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        v.sort();
        v
    }

    /// Story 113: `show_ignored=false` es idéntico a `walker`; `true` añade lo ignorado (también `.git/info/exclude`) sin `.git`.
    #[test]
    fn walker_with_equivale_y_lista_ignorados() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        fs::create_dir_all(p.join(".git/info")).unwrap();
        fs::write(p.join(".git/info/exclude"), "captura-*.png\n").unwrap();
        fs::write(p.join(".gitignore"), "target/\n").unwrap();
        fs::create_dir_all(p.join("target/debug")).unwrap();
        fs::write(p.join("target/debug/x"), "").unwrap();
        fs::write(p.join("captura-1.png"), "").unwrap();
        fs::write(p.join("a.rs"), "").unwrap();
        assert_eq!(
            names(walker_with(p, true, None, false), p),
            names(walker(p, true, None), p)
        );
        assert_eq!(names(walker(p, true, None), p), [".gitignore", "a.rs"]);
        let all = names(walker_with(p, true, None, true), p);
        assert_eq!(
            all,
            [
                ".gitignore",
                "a.rs",
                "captura-1.png",
                "target",
                "target/debug",
                "target/debug/x"
            ]
        );
        // marcas (`list_entries`): coinciden con el Filter y la lista sin ignorados es la de siempre
        let marcadas: Vec<(String, bool)> = list_entries(p, true, None, true)
            .into_iter()
            .map(|e| (e.name, e.ignored))
            .collect();
        assert!(marcadas.contains(&("target".into(), true)));
        assert!(marcadas.contains(&("x".into(), true)));
        assert!(marcadas.contains(&("captura-1.png".into(), true)));
        assert!(marcadas.contains(&("a.rs".into(), false)));
        let normal = list_entries(p, true, None, false);
        assert!(normal.iter().all(|e| !e.ignored));
        assert_eq!(normal.len(), 2);
        let f = Filter::new(p);
        assert!(f.is_ignored(&p.join("target/debug/x"), false));
        // subcarpeta: las reglas de los ancestros de la raíz del listado sí se aplican
        fs::create_dir_all(p.join("sub")).unwrap();
        fs::write(p.join("sub/captura-2.png"), "").unwrap();
        fs::write(p.join("sub/b.rs"), "").unwrap();
        let sub: Vec<(String, bool)> = list_entries(p.join("sub"), true, Some(1), true)
            .into_iter()
            .map(|e| (e.name, e.ignored))
            .collect();
        assert_eq!(
            sub,
            [
                ("b.rs".to_string(), false),
                ("captura-2.png".to_string(), true)
            ]
        );
    }
}
