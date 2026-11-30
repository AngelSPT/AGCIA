//! Story 62 (FR-48): color y letra git compartidos por el árbol y la cabecera del visor (tokens `git.*` del tema).
use agm_core::gitmarks::{Deco, Mark};
use agm_theme::Theme;

/// Color del nombre/letra de un estado (token `git.*`).
pub fn color(t: &Theme, m: Mark) -> u32 {
    match m {
        Mark::Ignored => t.git.ignored,
        Mark::Untracked | Mark::Added => t.git.new,
        Mark::Renamed => t.git.renamed,
        Mark::Modified => t.git.modified,
        Mark::Deleted => t.git.deleted,
        Mark::Conflict => t.git.conflict,
    }
}

/// Glifo a la derecha de la fila y su color: la letra del estado en su color; una carpeta con descendientes con cambios
/// lleva un punto atenuado (`git.ignored`); un ignorado no lleva nada (solo el nombre atenuado).
pub fn letter(t: &Theme, d: Deco) -> Option<(u32, char)> {
    if d.inherited {
        return Some((t.git.ignored, '•'));
    }
    d.mark.glyph().map(|g| (color(t, d.mark), g))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colores_y_letras() {
        let t = agm_theme::active();
        let d = |mark, inherited| Deco { mark, inherited };
        assert_eq!(
            letter(t, d(Mark::Modified, false)),
            Some((t.git.modified, 'M'))
        );
        assert_eq!(letter(t, d(Mark::Untracked, false)), Some((t.git.new, 'U')));
        assert_eq!(
            letter(t, d(Mark::Deleted, true)),
            Some((t.git.ignored, '•')),
            "carpeta heredada: punto atenuado, sin letra"
        );
        assert_eq!(letter(t, d(Mark::Ignored, false)), None);
        let todos = [
            Mark::Untracked,
            Mark::Modified,
            Mark::Deleted,
            Mark::Renamed,
            Mark::Conflict,
            Mark::Ignored,
        ];
        let mut cols: Vec<u32> = todos.iter().map(|m| color(t, *m)).collect();
        cols.sort_unstable();
        cols.dedup();
        assert_eq!(cols.len(), todos.len(), "cada estado con su color");
        assert_eq!(
            color(t, Mark::Added),
            color(t, Mark::Untracked),
            "nuevo y sin seguimiento: ambos verdes"
        );
    }
}
