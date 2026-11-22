//! Story 32 (FR-11): marcas de git del árbol (M/A/?) y resumen de la barra de estado, a partir del `GitInfo` del
//! helper (o de `agm_git` en carpetas Windows). Tope de 2000 rutas: el que ya impone `GitInfo::files`; los
//! contadores del resumen son completos aunque se trunque.
use agm_proto::GitInfo;
use std::collections::HashMap;

/// Marca de una fila del árbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mark {
    /// Carpeta que contiene algún cambio (no se sabe cuál sin abrirla).
    Inside,
    /// `?` sin seguimiento.
    Untracked,
    /// `A` añadido al índice.
    Added,
    /// `M` modificado (también renombrado, copiado, borrado o en conflicto: algo cambió en esa ruta).
    Modified,
}

impl Mark {
    /// Letra que se pinta en la fila.
    pub fn glyph(self) -> char {
        match self {
            Mark::Inside => '•',
            Mark::Untracked => '?',
            Mark::Added => 'A',
            Mark::Modified => 'M',
        }
    }
}

/// Marca por ruta relativa a la raíz del repositorio, con `/` y sin barra final.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GitMarks {
    map: HashMap<String, Mark>,
}

impl GitMarks {
    pub fn from_info(info: &GitInfo) -> Self {
        let mut map: HashMap<String, Mark> = HashMap::with_capacity(info.files.len() * 2);
        for f in &info.files {
            let mark = match (f.x.as_str(), f.y.as_str()) {
                ("?", _) => Mark::Untracked,
                ("A", "." | "") => Mark::Added,
                _ => Mark::Modified,
            };
            let path = f.p.trim_end_matches('/');
            if path.is_empty() {
                continue;
            }
            let e = map.entry(path.to_string()).or_insert(mark);
            *e = (*e).max(mark);
            // Las carpetas que lo contienen: un punto (la marca de la propia entrada no se hereda).
            let mut end = path.len();
            while let Some(i) = path[..end].rfind('/') {
                map.entry(path[..i].to_string()).or_insert(Mark::Inside);
                end = i;
            }
        }
        GitMarks { map }
    }

    pub fn get(&self, rel: &str) -> Option<Mark> {
        self.map.get(rel).copied()
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

/// Recuentos de la barra de estado. `M` = rutas con cambios en el árbol de trabajo o el índice que no son altas;
/// `A` = altas al índice; `?` = entradas sin seguimiento (una carpeta nueva cuenta 1). Salen de `files` mientras no
/// haya truncado; con truncado se usan los contadores completos del helper (`staged`/`modified` pueden contar una
/// misma ruta dos veces, por eso con truncado `M` = `modified`, `A` no se desglosa).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub modified: u32,
    pub added: u32,
    pub untracked: u32,
    pub conflicted: u32,
}

impl Counts {
    pub fn from_info(info: &GitInfo) -> Self {
        if info.truncated {
            return Counts { modified: info.modified.max(info.staged), added: 0, untracked: info.untracked, conflicted: info.conflicted };
        }
        let mut c = Counts { conflicted: info.conflicted, ..Default::default() };
        for f in &info.files {
            match (f.x.as_str(), f.y.as_str()) {
                ("?", _) => c.untracked += 1,
                ("U", _) | (_, "U") => {} // contados en `conflicted`
                ("A", "." | "") => c.added += 1,
                _ => c.modified += 1,
            }
        }
        c
    }

    pub fn total(&self) -> u32 {
        self.modified + self.added + self.untracked + self.conflicted
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agm_proto::GitFile;

    fn f(p: &str, x: &str, y: &str) -> GitFile {
        GitFile { p: p.into(), x: x.into(), y: y.into() }
    }

    #[test]
    fn letras_por_estado() {
        let info = GitInfo {
            files: vec![f("src/a.rs", ".", "M"), f("src/b.rs", "A", "."), f("c.txt", "?", "?"), f("src/new/", "?", "?"), f("d.rs", "M", "M"), f("e.rs", "R", "."), f("x/y/z.rs", "A", "M")],
            total: 7,
            ..Default::default()
        };
        let m = GitMarks::from_info(&info);
        assert_eq!(m.get("src/a.rs"), Some(Mark::Modified));
        assert_eq!(m.get("src/b.rs"), Some(Mark::Added));
        assert_eq!(m.get("c.txt"), Some(Mark::Untracked));
        assert_eq!(m.get("src/new"), Some(Mark::Untracked), "carpeta sin seguimiento: sin barra final");
        assert_eq!(m.get("d.rs"), Some(Mark::Modified));
        assert_eq!(m.get("e.rs"), Some(Mark::Modified));
        assert_eq!(m.get("x/y/z.rs"), Some(Mark::Modified), "alta con cambios posteriores = M");
        assert_eq!(m.get("src"), Some(Mark::Inside));
        assert_eq!(m.get("x/y"), Some(Mark::Inside));
        assert_eq!(m.get("x"), Some(Mark::Inside));
        assert_eq!(m.get("limpio.rs"), None);
        assert_eq!(Mark::Modified.glyph(), 'M');
    }

    #[test]
    fn una_carpeta_sin_seguimiento_no_se_degrada_a_punto() {
        let info = GitInfo { files: vec![f("a/b.rs", ".", "M"), f("a/", "?", "?")], ..Default::default() };
        assert_eq!(GitMarks::from_info(&info).get("a"), Some(Mark::Untracked));
        let info = GitInfo { files: vec![f("a/", "?", "?"), f("a/b.rs", ".", "M")], ..Default::default() };
        assert_eq!(GitMarks::from_info(&info).get("a"), Some(Mark::Untracked));
    }

    #[test]
    fn recuentos() {
        let info = GitInfo { files: vec![f("a", ".", "M"), f("b", "A", "."), f("c", "?", "?"), f("d", "M", "M")], total: 4, ..Default::default() };
        assert_eq!(Counts::from_info(&info), Counts { modified: 2, added: 1, untracked: 1, conflicted: 0 });
        assert_eq!(Counts::from_info(&info).total(), 4);
        let t = GitInfo { files: vec![f("a", ".", "M")], truncated: true, modified: 3000, staged: 10, untracked: 5000, total: 8010, ..Default::default() };
        assert_eq!(Counts::from_info(&t), Counts { modified: 3000, added: 0, untracked: 5000, conflicted: 0 });
    }

    /// Coste con el tope de 2000 rutas (profundidad 4): construir las marcas es de microsegundos a pocos ms.
    #[test]
    fn coste_con_2000_rutas() {
        let files: Vec<GitFile> = (0..2000).map(|i| f(&format!("crates/c{}/src/m{}/f{}.rs", i % 40, i % 17, i), if i % 3 == 0 { "?" } else { "." }, if i % 3 == 0 { "?" } else { "M" })).collect();
        let info = GitInfo { files, total: 2000, ..Default::default() };
        let t = std::time::Instant::now();
        let mut n = 0;
        for _ in 0..100 {
            n += GitMarks::from_info(&info).len();
        }
        let us = t.elapsed().as_micros() / 100;
        let t2 = std::time::Instant::now();
        let c = Counts::from_info(&info);
        println!("gitmarks: 2000 rutas -> {us} us por construccion ({} entradas), recuentos en {} us, {c:?}", n / 100, t2.elapsed().as_micros());
        assert!(us < 20_000, "{us} us");
    }
}
