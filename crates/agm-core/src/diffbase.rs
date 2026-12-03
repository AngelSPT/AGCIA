//! Story 142 (FR-98): base de `HEAD` de un archivo abierto. Solo conecta `linediff` con el helper (WSL) o `agm_git` (Windows);
//! las llamadas son BLOQUEANTES: solo desde hilos de fondo, nunca desde el hilo de UI.
use crate::tree::{HelperPool, Root};

/// Ruta de `full` relativa a `root` con `/` (sin distinguir `\`/`/`; en Windows tampoco mayúsculas). `None` si cae
/// fuera de la raíz o es la propia raíz.
pub fn rel_in_root(root: &str, full: &str, ci: bool) -> Option<String> {
    let norm = |s: &str| s.replace('\\', "/");
    let (r, f) = (norm(root), norm(full));
    let r = r.trim_end_matches('/');
    let head = f.get(..r.len())?;
    let same = if ci {
        head.eq_ignore_ascii_case(r)
    } else {
        head == r
    };
    let rest = f[r.len()..].strip_prefix('/')?;
    (same && !rest.is_empty()).then(|| rest.to_string())
}

/// Texto de `HEAD:<archivo>` si existe y es texto; `None` = sin base (fuera de git, sin git, sin seguimiento, binario,
/// demasiado grande o cualquier error: sin marcas y sin aviso). Bloqueante.
pub fn head_base(root: &Root, pool: &HelperPool, full: &str) -> Option<String> {
    let ci = matches!(root, Root::Local { .. });
    let rel = rel_in_root(root.path(), full, ci)?;
    let d = match root {
        Root::Wsl { distro, path } => pool.git_show(distro, path, &rel).ok()?,
        Root::Local { path } => agm_git::show_head(std::path::Path::new(path), &rel).ok()?,
    };
    (d.found && !d.binary && !d.truncated).then_some(d.text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ruta_relativa_a_la_raiz() {
        assert_eq!(
            rel_in_root("/p", "/p/a/b.rs", false).as_deref(),
            Some("a/b.rs")
        );
        assert_eq!(
            rel_in_root("/p/", "/p/b.rs", false).as_deref(),
            Some("b.rs")
        );
        assert_eq!(
            rel_in_root("C:\\x", "c:\\X\\a\\b.rs", true).as_deref(),
            Some("a/b.rs")
        );
        assert_eq!(rel_in_root("/p", "/q/b.rs", false), None);
        assert_eq!(rel_in_root("/p", "/pq/b.rs", false), None);
        assert_eq!(rel_in_root("/p", "/p", false), None);
    }
}
