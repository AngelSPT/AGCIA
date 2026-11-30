//! Story 32 (FR-11) y 62 (FR-48): decoración git del árbol (color + letra estilo VS Code) y resumen de la barra de
//! estado, a partir del `GitInfo` del helper (o de `agm_git` en carpetas Windows). Tope de 2000 rutas: el que ya impone
//! `GitInfo::files`; los contadores del resumen son completos aunque se trunque.
use agm_proto::GitInfo;
use std::collections::{HashMap, HashSet};

/// Estado git de una ruta (FR-48, S125). El orden de las variantes ES la prioridad cuando hay varios (de menor a
/// mayor): ignorado < sin seguimiento < añadido < renombrado < modificado < eliminado < conflicto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mark {
    /// `!` ignorado por `.gitignore`: se atenúa, sin letra.
    Ignored,
    /// `U` sin seguimiento.
    Untracked,
    /// `A` añadido al índice.
    Added,
    /// `R` renombrado.
    Renamed,
    /// `M` modificado.
    Modified,
    /// `D` eliminado.
    Deleted,
    /// `C` conflicto sin resolver.
    Conflict,
}

impl Mark {
    /// Letra que se pinta a la derecha de la fila (`None` en ignorados: solo se atenúan, como VS Code).
    pub fn glyph(self) -> Option<char> {
        match self {
            Mark::Ignored => None,
            Mark::Untracked => Some('U'),
            Mark::Added => Some('A'),
            Mark::Renamed => Some('R'),
            Mark::Modified => Some('M'),
            Mark::Deleted => Some('D'),
            Mark::Conflict => Some('C'),
        }
    }

    /// Estado de una entrada de `git status --porcelain=v2` con columnas `x` (índice) e `y` (árbol de trabajo).
    /// Función pura: tabla de S125. `None` = limpio (`.`/`.`).
    pub fn for_xy(x: &str, y: &str) -> Option<Mark> {
        let (x, y) = (
            x.chars().next().unwrap_or('.'),
            y.chars().next().unwrap_or('.'),
        );
        Some(match (x, y) {
            ('.', '.') | (' ', ' ') => return None,
            ('?', _) => Mark::Untracked,
            ('!', _) => Mark::Ignored,
            // Registros `u`: UU, AA, DD, AU, UA, DU, UD.
            ('U', _) | (_, 'U') | ('A', 'A') | ('D', 'D') => Mark::Conflict,
            ('D', _) | (_, 'D') => Mark::Deleted,
            ('M' | 'T', _) | (_, 'M' | 'T') => Mark::Modified,
            ('R', _) | (_, 'R') => Mark::Renamed,
            ('A' | 'C', _) | (_, 'A' | 'C') => Mark::Added,
            _ => Mark::Modified,
        })
    }
}

/// Decoración de una fila: el estado y si es heredado (carpeta con descendientes con cambios: color del estado de
/// mayor prioridad, SIN letra y con punto atenuado).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Deco {
    pub mark: Mark,
    pub inherited: bool,
}

impl Deco {
    /// Letra de la fila: ninguna en carpetas heredadas y en ignorados.
    pub fn glyph(self) -> Option<char> {
        if self.inherited {
            None
        } else {
            self.mark.glyph()
        }
    }
}

/// Decoración por ruta relativa a la raíz del repositorio, con `/` y sin barra final.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GitMarks {
    map: HashMap<String, Deco>,
    /// Entradas ignoradas (carpetas sin la `/` final): lo que cuelga de ellas se atenúa sin enumerarlo.
    ignored: HashSet<String>,
}

impl GitMarks {
    pub fn from_info(info: &GitInfo) -> Self {
        let mut map: HashMap<String, Deco> = HashMap::with_capacity(info.files.len() * 2);
        for f in &info.files {
            let Some(mark) = Mark::for_xy(&f.x, &f.y) else {
                continue;
            };
            let path = f.p.trim_end_matches('/');
            if path.is_empty() {
                continue;
            }
            match map.get_mut(path) {
                Some(d) if !d.inherited => d.mark = d.mark.max(mark),
                Some(d) => {
                    *d = Deco {
                        mark,
                        inherited: false,
                    }
                }
                None => {
                    map.insert(
                        path.to_string(),
                        Deco {
                            mark,
                            inherited: false,
                        },
                    );
                }
            }
            // Las carpetas que lo contienen heredan el estado de mayor prioridad (la propia entrada de una carpeta
            // sin seguimiento no se degrada).
            let mut end = path.len();
            while let Some(i) = path[..end].rfind('/') {
                match map.get_mut(&path[..i]) {
                    Some(d) if d.inherited => d.mark = d.mark.max(mark),
                    Some(_) => {}
                    None => {
                        map.insert(
                            path[..i].to_string(),
                            Deco {
                                mark,
                                inherited: true,
                            },
                        );
                    }
                }
                end = i;
            }
        }
        let ignored = info
            .ignored_dirs
            .iter()
            .map(|p| p.trim_end_matches('/').to_string())
            .filter(|p| !p.is_empty())
            .collect();
        GitMarks { map, ignored }
    }

    /// Decoración de `rel`. Lo que cuelga de una carpeta sin seguimiento (`U`) o ignorada hereda ese estado.
    pub fn get(&self, rel: &str) -> Option<Deco> {
        if let Some(d) = self.map.get(rel) {
            return Some(*d);
        }
        let mut end = rel.len();
        while let Some(i) = rel[..end].rfind('/') {
            let a = &rel[..i];
            if self.ignored.contains(a) {
                return Some(Deco {
                    mark: Mark::Ignored,
                    inherited: false,
                });
            }
            if let Some(
                d @ Deco {
                    mark: Mark::Untracked,
                    inherited: false,
                },
            ) = self.map.get(a)
            {
                return Some(*d);
            }
            end = i;
        }
        if self.ignored.contains(rel) {
            return Some(Deco {
                mark: Mark::Ignored,
                inherited: false,
            });
        }
        None
    }

    pub fn len(&self) -> usize {
        self.map.len() + self.ignored.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty() && self.ignored.is_empty()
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
            return Counts {
                modified: info.modified.max(info.staged),
                added: 0,
                untracked: info.untracked,
                conflicted: info.conflicted,
            };
        }
        let mut c = Counts {
            conflicted: info.conflicted,
            ..Default::default()
        };
        for f in &info.files {
            match (f.x.as_str(), f.y.as_str()) {
                ("?", _) => c.untracked += 1,
                (x, y) if Mark::for_xy(x, y) == Some(Mark::Conflict) => {} // contados en `conflicted`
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
        GitFile {
            p: p.into(),
            x: x.into(),
            y: y.into(),
        }
    }

    fn m(g: &GitMarks, p: &str) -> Option<(Mark, bool)> {
        g.get(p).map(|d| (d.mark, d.inherited))
    }

    #[test]
    fn tabla_porcelain_v2() {
        let casos = [
            (".", "M", Some(Mark::Modified)),
            ("M", ".", Some(Mark::Modified)),
            ("M", "M", Some(Mark::Modified)),
            ("T", ".", Some(Mark::Modified)),
            ("A", ".", Some(Mark::Added)),
            ("A", "M", Some(Mark::Modified)),
            ("A", "D", Some(Mark::Deleted)),
            ("C", ".", Some(Mark::Added)),
            (".", "D", Some(Mark::Deleted)),
            ("D", ".", Some(Mark::Deleted)),
            ("R", ".", Some(Mark::Renamed)),
            ("R", "M", Some(Mark::Modified)),
            ("?", "?", Some(Mark::Untracked)),
            ("!", "!", Some(Mark::Ignored)),
            ("U", "U", Some(Mark::Conflict)),
            ("A", "A", Some(Mark::Conflict)),
            ("D", "D", Some(Mark::Conflict)),
            ("A", "U", Some(Mark::Conflict)),
            ("D", "U", Some(Mark::Conflict)),
            (".", ".", None),
        ];
        for (x, y, e) in casos {
            assert_eq!(Mark::for_xy(x, y), e, "{x}{y}");
        }
        assert!(
            Mark::Conflict > Mark::Deleted
                && Mark::Deleted > Mark::Modified
                && Mark::Modified > Mark::Renamed
        );
        assert!(
            Mark::Renamed > Mark::Added
                && Mark::Added > Mark::Untracked
                && Mark::Untracked > Mark::Ignored
        );
        let g: Vec<_> = [
            Mark::Ignored,
            Mark::Untracked,
            Mark::Added,
            Mark::Renamed,
            Mark::Modified,
            Mark::Deleted,
            Mark::Conflict,
        ]
        .map(Mark::glyph)
        .into();
        assert_eq!(
            g,
            vec![
                None,
                Some('U'),
                Some('A'),
                Some('R'),
                Some('M'),
                Some('D'),
                Some('C')
            ]
        );
    }

    #[test]
    fn letras_por_estado_y_herencia() {
        let info = GitInfo {
            files: vec![
                f("src/a.rs", ".", "M"),
                f("src/b.rs", "A", "."),
                f("c.txt", "?", "?"),
                f("src/new/", "?", "?"),
                f("d.rs", "M", "M"),
                f("e.rs", "R", "."),
                f("x/y/z.rs", "A", "M"),
                f("x/gone.rs", ".", "D"),
                f("k.rs", "U", "U"),
            ],
            ignored_dirs: vec!["target/".into(), "x/out.log".into()],
            total: 9,
            ..Default::default()
        };
        let g = GitMarks::from_info(&info);
        assert_eq!(m(&g, "src/a.rs"), Some((Mark::Modified, false)));
        assert_eq!(m(&g, "src/b.rs"), Some((Mark::Added, false)));
        assert_eq!(m(&g, "c.txt"), Some((Mark::Untracked, false)));
        assert_eq!(
            m(&g, "src/new"),
            Some((Mark::Untracked, false)),
            "carpeta sin seguimiento: sin barra final"
        );
        assert_eq!(
            m(&g, "src/new/hijo.rs"),
            Some((Mark::Untracked, false)),
            "lo que hay dentro de una carpeta nueva es U"
        );
        assert_eq!(m(&g, "e.rs"), Some((Mark::Renamed, false)));
        assert_eq!(
            m(&g, "x/y/z.rs"),
            Some((Mark::Modified, false)),
            "alta con cambios posteriores = M"
        );
        assert_eq!(m(&g, "k.rs"), Some((Mark::Conflict, false)));
        // Carpetas: color del estado de mayor prioridad entre los descendientes, heredado (sin letra).
        assert_eq!(m(&g, "src"), Some((Mark::Modified, true)));
        assert_eq!(m(&g, "x/y"), Some((Mark::Modified, true)));
        assert_eq!(m(&g, "x"), Some((Mark::Deleted, true)), "D > M");
        assert_eq!(g.get("src").unwrap().glyph(), None);
        assert_eq!(g.get("src/a.rs").unwrap().glyph(), Some('M'));
        assert_eq!(m(&g, "limpio.rs"), None);
        assert_eq!(m(&g, "src/limpia"), None, "carpeta sin cambios: no hereda");
        // Ignorados: atenuados, sin letra, no se propagan a los padres; lo de dentro de una carpeta ignorada también.
        assert_eq!(m(&g, "target"), Some((Mark::Ignored, false)));
        assert_eq!(m(&g, "target/debug/x.o"), Some((Mark::Ignored, false)));
        assert_eq!(m(&g, "x/out.log"), Some((Mark::Ignored, false)));
        assert_eq!(g.get("target").unwrap().glyph(), None);
        assert_eq!(m(&g, "targets"), None);
    }

    #[test]
    fn una_carpeta_sin_seguimiento_no_se_degrada_a_herencia() {
        let info = GitInfo {
            files: vec![f("a/b.rs", ".", "M"), f("a/", "?", "?")],
            ..Default::default()
        };
        assert_eq!(
            m(&GitMarks::from_info(&info), "a"),
            Some((Mark::Untracked, false))
        );
        let info = GitInfo {
            files: vec![f("a/", "?", "?"), f("a/b.rs", ".", "M")],
            ..Default::default()
        };
        assert_eq!(
            m(&GitMarks::from_info(&info), "a"),
            Some((Mark::Untracked, false))
        );
    }

    #[test]
    fn sin_git_o_limpio_no_decora() {
        let g = GitMarks::from_info(&GitInfo::default());
        assert!(g.is_empty() && g.get("a.rs").is_none() && g.get("a/b").is_none());
    }

    #[test]
    fn recuentos() {
        let info = GitInfo {
            files: vec![
                f("a", ".", "M"),
                f("b", "A", "."),
                f("c", "?", "?"),
                f("d", "M", "M"),
            ],
            total: 4,
            ..Default::default()
        };
        assert_eq!(
            Counts::from_info(&info),
            Counts {
                modified: 2,
                added: 1,
                untracked: 1,
                conflicted: 0
            }
        );
        assert_eq!(Counts::from_info(&info).total(), 4);
        let t = GitInfo {
            files: vec![f("a", ".", "M")],
            truncated: true,
            modified: 3000,
            staged: 10,
            untracked: 5000,
            total: 8010,
            ..Default::default()
        };
        assert_eq!(
            Counts::from_info(&t),
            Counts {
                modified: 3000,
                added: 0,
                untracked: 5000,
                conflicted: 0
            }
        );
    }

    /// Coste con el tope de 2000 rutas (profundidad 4): construir las marcas es de microsegundos a pocos ms.
    ///
    /// Robusto bajo carga (story 106, deuda): en vez de una media con umbral absoluto (la pasada paralela de `--lib` la
    /// inflaba con picos de planificación), se toma el MÍNIMO de varias repeticiones (un pico solo suma, nunca resta) y se
    /// comprueba (a) un techo absoluto holgado y (b) que el coste escala de forma casi lineal: 4x rutas no cuesta más de
    /// 40x (lineal = 4x; un coste cuadrático daría ~16x o más y caería igualmente).
    #[test]
    fn coste_con_2000_rutas() {
        fn info_de(n: usize) -> GitInfo {
            let files: Vec<GitFile> = (0..n)
                .map(|i| {
                    f(
                        &format!("crates/c{}/src/m{}/f{}.rs", i % 40, i % 17, i),
                        if i % 3 == 0 { "?" } else { "." },
                        if i % 3 == 0 { "?" } else { "M" },
                    )
                })
                .collect();
            GitInfo {
                files,
                total: n as u32,
                ..Default::default()
            }
        }
        /// Mínimo, en microsegundos, de `reps` construcciones (y nº de entradas de la última).
        fn minimo_us(info: &GitInfo, reps: usize) -> (u128, usize) {
            let (mut best, mut n) = (u128::MAX, 0);
            for _ in 0..reps {
                let t = std::time::Instant::now();
                n = GitMarks::from_info(info).len();
                best = best.min(t.elapsed().as_micros());
            }
            (best, n)
        }
        let (grande, chica) = (info_de(2000), info_de(500));
        let (us, n) = minimo_us(&grande, 40);
        let (us_chica, _) = minimo_us(&chica, 40);
        let t2 = std::time::Instant::now();
        let c = Counts::from_info(&grande);
        println!("gitmarks: 2000 rutas -> {us} us por construccion ({n} entradas; 500 rutas: {us_chica} us), recuentos en {} us, {c:?}", t2.elapsed().as_micros());
        assert!(us < 50_000, "{us} us");
        // escala casi lineal; el suelo de 20 us evita dividir por ruido de reloj
        assert!(
            us <= us_chica.max(20) * 40,
            "no escala linealmente: 2000 rutas {us} us vs 500 rutas {us_chica} us"
        );
    }
}
