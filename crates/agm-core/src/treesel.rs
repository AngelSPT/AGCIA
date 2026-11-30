//! Modelo puro de selección múltiple del árbol (story 76, FR-58/FR-62, architecture §12.1/§12.5).
//!
//! Sin UI: opera sobre las filas visibles (`TreeModel::rows()`) y rutas relativas (`Row.path`, con `/`). El árbol de la
//! UI (`agm-ui::tree_view`) guarda una [`Selection`] por pestaña y delega aquí los gestos (Ctrl/Mayús+clic, Mayús+↑/↓,
//! Ctrl+A, Esc) y la poda tras recargas y colapsos. `minimal_roots` es la fuente de las operaciones en lote (story 78).
use crate::tree::Row;
use std::collections::HashSet;

/// Modificadores de un clic en una fila.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
}

/// Selección del árbol: conjunto, ancla (origen de los rangos) y foco (la fila «activa»: F2, Intro, flechas).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub set: HashSet<String>,
    pub anchor: Option<String>,
    pub focus: Option<String>,
}

/// Acción de teclado de selección (resuelta por [`key_action`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelKey {
    /// Ctrl+A.
    SelectAll,
    /// Esc (con ≥ 2 seleccionados limpia; con ≤ 1 la UI conserva «devolver el foco»).
    Clear,
    /// Mayús+↑/↓ (`-1` / `+1`).
    Extend(isize),
}

fn index_of(rows: &[Row], path: &str) -> Option<usize> {
    rows.iter().position(|r| &*r.path == path)
}

impl Selection {
    pub fn is_empty(&self) -> bool {
        self.set.is_empty()
    }

    pub fn len(&self) -> usize {
        self.set.len()
    }

    pub fn contains(&self, path: &str) -> bool {
        self.set.contains(path)
    }

    /// Foco actual (la fila sobre la que actúan F2, Intro y las flechas).
    pub fn focus(&self) -> Option<&str> {
        self.focus.as_deref()
    }

    /// Selección única: `path` es a la vez el único elemento, el ancla y el foco.
    pub fn select_only(&mut self, path: &str) {
        self.set.clear();
        self.set.insert(path.to_string());
        self.anchor = Some(path.to_string());
        self.focus = Some(path.to_string());
    }

    /// Aplica un clic con modificadores sobre la fila `path`.
    pub fn click(&mut self, rows: &[Row], path: &str, m: Mods) {
        match (m.ctrl, m.shift) {
            (false, false) => self.select_only(path),
            (true, false) => {
                if !self.set.remove(path) {
                    self.set.insert(path.to_string());
                }
                self.anchor = Some(path.to_string());
                self.focus = Some(path.to_string());
            }
            (false, true) => self.range(rows, path, false),
            (true, true) => self.range(rows, path, true),
        }
    }

    /// Rango ancla → `path`; `add` conserva lo ya seleccionado (Ctrl+Mayús) y si no sustituye (Mayús). Sin ancla visible,
    /// el ancla pasa a ser `path`. El ancla no se mueve; el foco sí.
    fn range(&mut self, rows: &[Row], path: &str, add: bool) {
        let Some(to) = index_of(rows, path) else {
            return;
        };
        let from = self
            .anchor
            .as_deref()
            .and_then(|a| index_of(rows, a))
            .unwrap_or(to);
        if self.anchor.is_none()
            || self
                .anchor
                .as_deref()
                .is_some_and(|a| index_of(rows, a).is_none())
        {
            self.anchor = Some(path.to_string());
        }
        if !add {
            self.set.clear();
        }
        let (lo, hi) = if from <= to { (from, to) } else { (to, from) };
        self.set
            .extend(rows[lo..=hi].iter().map(|r| r.path.to_string()));
        self.focus = Some(path.to_string());
    }

    /// Mayús+↑/↓: extiende desde el ancla hasta la fila vecina del foco (sin salir de la lista).
    pub fn extend(&mut self, rows: &[Row], delta: isize) {
        if rows.is_empty() {
            return;
        }
        let Some(cur) = self.focus.as_deref().and_then(|f| index_of(rows, f)) else {
            self.select_only(&rows[0].path);
            return;
        };
        let next = (cur as isize + delta).clamp(0, rows.len() as isize - 1) as usize;
        let path = rows[next].path.to_string();
        self.range(rows, &path, false);
    }

    /// ↑/↓ sin Mayús: el foco se mueve y la selección colapsa a una fila (sin foco previo, parte de la primera).
    pub fn move_to(&mut self, rows: &[Row], delta: isize) {
        if rows.is_empty() {
            return;
        }
        let next = match self.focus.as_deref().and_then(|f| index_of(rows, f)) {
            None => 0,
            Some(i) => (i as isize + delta).clamp(0, rows.len() as isize - 1) as usize,
        };
        let path = rows[next].path.to_string();
        self.select_only(&path);
    }

    /// Ctrl+A: todas las filas visibles (la raíz no es fila). Conserva ancla y foco si existen.
    pub fn select_all(&mut self, rows: &[Row]) {
        if rows.is_empty() {
            return;
        }
        self.set = rows.iter().map(|r| r.path.to_string()).collect();
        if self
            .focus
            .as_deref()
            .and_then(|f| index_of(rows, f))
            .is_none()
        {
            self.focus = Some(rows[0].path.to_string());
        }
        if self
            .anchor
            .as_deref()
            .and_then(|a| index_of(rows, a))
            .is_none()
        {
            self.anchor = self.focus.clone();
        }
    }

    /// Esc con varios: ninguna fila resaltada; el foco (y el ancla) se conservan.
    pub fn clear(&mut self) {
        self.set.clear();
        self.anchor = self.focus.clone();
    }

    /// Clic en el vacío del árbol (story 118): ninguna fila resaltada y sin foco/ancla; «pegar» y «nuevo» actúan en la raíz.
    pub fn clear_all(&mut self) {
        self.set.clear();
        self.anchor = None;
        self.focus = None;
    }

    /// Conjunto a consultar en el listado tras una recarga: lo seleccionado más ancla y foco.
    pub fn query_set(&self) -> HashSet<String> {
        let mut q = self.set.clone();
        q.extend(self.anchor.iter().cloned());
        q.extend(self.focus.iter().cloned());
        q
    }

    /// Quita lo que ya no existe (`present` = rutas del conjunto que siguen en el árbol, aunque estén colapsadas). El ancla
    /// y el foco se anulan si desaparecen.
    pub fn prune(&mut self, present: &HashSet<String>) {
        self.set.retain(|p| present.contains(p));
        if self.anchor.as_ref().is_some_and(|a| !present.contains(a)) {
            self.anchor = None;
        }
        if self.focus.as_ref().is_some_and(|f| !present.contains(f)) {
            self.focus = None;
        }
    }

    /// Tras colapsar: quita los seleccionados que no son visibles y no tienen un ancestro seleccionado (los que sí lo
    /// tienen siguen cubiertos por él). Anula el ancla si deja de ser visible. Devuelve `true` si el FOCO quedó oculto
    /// (la UI lo pasa a la carpeta colapsada).
    pub fn prune_hidden(&mut self, rows: &[Row]) -> bool {
        let visible: HashSet<&str> = rows.iter().map(|r| &*r.path).collect();
        let snapshot = self.set.clone();
        self.set
            .retain(|p| visible.contains(p.as_str()) || has_selected_ancestor(&snapshot, p));
        if self.anchor.as_deref().is_some_and(|a| !visible.contains(a)) {
            self.anchor = None;
        }
        self.focus.as_deref().is_some_and(|f| !visible.contains(f))
    }

    /// Raíces mínimas del lote en orden visual (regla del ancestro, S170): las filas seleccionadas sin ancestro
    /// seleccionado. Única fuente de borrar/mover/copiar/cortar/arrastrar.
    pub fn minimal_roots(&self, rows: &[Row]) -> Vec<String> {
        rows.iter()
            .filter(|r| self.set.contains(&*r.path) && !has_selected_ancestor(&self.set, &r.path))
            .map(|r| r.path.to_string())
            .collect()
    }
}

fn has_selected_ancestor(set: &HashSet<String>, path: &str) -> bool {
    let mut cur = path;
    while let Some((parent, _)) = cur.rsplit_once('/') {
        if set.contains(parent) {
            return true;
        }
        cur = parent;
    }
    false
}

/// Tecla de selección del árbol. Pura y con las mismas guardas que `treeops::tree_key_action`: solo con el foco EN el
/// árbol, sin entrada de nombre activa y sin Alt/Meta (AltGr llega como Ctrl+Alt).
pub fn key_action(
    key: &str,
    ctrl: bool,
    shift: bool,
    alt: bool,
    platform: bool,
    tree_focused: bool,
    editing: bool,
) -> Option<SelKey> {
    if !tree_focused || editing || alt || platform {
        return None;
    }
    match (key, ctrl, shift) {
        ("a", true, false) => Some(SelKey::SelectAll),
        ("escape", false, false) => Some(SelKey::Clear),
        ("up", false, true) => Some(SelKey::Extend(-1)),
        ("down", false, true) => Some(SelKey::Extend(1)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_all_deja_sin_seleccion_ni_foco() {
        let mut s = Selection::default();
        s.set.insert("a".into());
        s.anchor = Some("a".into());
        s.focus = Some("a".into());
        s.clear_all();
        assert!(s.is_empty() && s.focus.is_none() && s.anchor.is_none());
    }

    const NONE: Mods = Mods {
        ctrl: false,
        shift: false,
    };
    const CTRL: Mods = Mods {
        ctrl: true,
        shift: false,
    };
    const SHIFT: Mods = Mods {
        ctrl: false,
        shift: true,
    };
    const BOTH: Mods = Mods {
        ctrl: true,
        shift: true,
    };

    /// a/, a/b.rs, a/c.rs, d/, d/e.rs, f.md  (a y d expandidas)
    fn rows() -> Vec<Row> {
        let r = |p: &str, dir: bool| Row::new(p, p.matches('/').count() as u16, dir, dir);
        vec![
            r("a", true),
            r("a/b.rs", false),
            r("a/c.rs", false),
            r("d", true),
            r("d/e.rs", false),
            r("f.md", false),
        ]
    }

    fn sel(paths: &[&str], anchor: Option<&str>, focus: Option<&str>) -> Selection {
        Selection {
            set: paths.iter().map(|s| s.to_string()).collect(),
            anchor: anchor.map(Into::into),
            focus: focus.map(Into::into),
        }
    }

    fn names(s: &Selection) -> Vec<String> {
        let mut v: Vec<_> = s.set.iter().cloned().collect();
        v.sort();
        v
    }

    #[test]
    fn clic_simple_es_seleccion_unica_con_y_sin_ancla() {
        let rows = rows();
        let mut s = Selection::default();
        s.click(&rows, "a/b.rs", NONE);
        assert_eq!(names(&s), ["a/b.rs"]);
        assert_eq!(
            (s.anchor.as_deref(), s.focus.as_deref()),
            (Some("a/b.rs"), Some("a/b.rs"))
        );
        let mut s = sel(&["a", "f.md"], Some("a"), Some("f.md"));
        s.click(&rows, "d/e.rs", NONE);
        assert_eq!(names(&s), ["d/e.rs"]);
        assert_eq!(s.anchor.as_deref(), Some("d/e.rs"));
    }

    #[test]
    fn ctrl_clic_alterna_y_mueve_ancla_y_foco() {
        let rows = rows();
        let mut s = Selection::default();
        s.click(&rows, "a/b.rs", CTRL); // sin ancla: añade
        s.click(&rows, "f.md", CTRL);
        s.click(&rows, "d/e.rs", CTRL);
        assert_eq!(names(&s), ["a/b.rs", "d/e.rs", "f.md"]);
        assert_eq!(
            (s.anchor.as_deref(), s.focus.as_deref()),
            (Some("d/e.rs"), Some("d/e.rs"))
        );
        s.click(&rows, "f.md", CTRL); // de nuevo: quita
        assert_eq!(names(&s), ["a/b.rs", "d/e.rs"]);
        assert_eq!(s.anchor.as_deref(), Some("f.md"));
    }

    #[test]
    fn mayus_clic_con_y_sin_ancla_sustituye() {
        let rows = rows();
        // Sin ancla: el ancla es la propia fila (selección de 1).
        let mut s = Selection::default();
        s.click(&rows, "a/c.rs", SHIFT);
        assert_eq!(names(&s), ["a/c.rs"]);
        assert_eq!(s.anchor.as_deref(), Some("a/c.rs"));
        // Con ancla: rango y sustitución; el ancla no se mueve.
        let mut s = sel(&["f.md"], Some("a/b.rs"), Some("f.md"));
        s.click(&rows, "d", SHIFT);
        assert_eq!(names(&s), ["a/b.rs", "a/c.rs", "d"]);
        assert_eq!(
            (s.anchor.as_deref(), s.focus.as_deref()),
            (Some("a/b.rs"), Some("d"))
        );
    }

    #[test]
    fn mayus_clic_rango_invertido() {
        let rows = rows();
        let mut s = sel(&["d/e.rs"], Some("d/e.rs"), Some("d/e.rs"));
        s.click(&rows, "a/c.rs", SHIFT);
        assert_eq!(names(&s), ["a/c.rs", "d", "d/e.rs"]);
        assert_eq!(s.anchor.as_deref(), Some("d/e.rs"));
    }

    #[test]
    fn ctrl_mayus_clic_anade_el_rango() {
        let rows = rows();
        let mut s = sel(&["a"], Some("a"), Some("a"));
        s.click(&rows, "d/e.rs", CTRL);
        s.click(&rows, "f.md", BOTH); // rango d/e.rs → f.md, conserva "a"
        assert_eq!(names(&s), ["a", "d/e.rs", "f.md"]);
        let mut s = Selection::default();
        s.click(&rows, "a/c.rs", BOTH); // sin ancla
        assert_eq!(names(&s), ["a/c.rs"]);
    }

    #[test]
    fn mayus_clic_tras_ctrl_clic_parte_del_ultimo_ancla() {
        let rows = rows();
        let mut s = Selection::default();
        s.click(&rows, "a", CTRL);
        s.click(&rows, "a/c.rs", CTRL); // ancla = a/c.rs
        s.click(&rows, "d/e.rs", SHIFT); // sustituye el conjunto por a/c.rs → d/e.rs
        assert_eq!(names(&s), ["a/c.rs", "d", "d/e.rs"]);
    }

    #[test]
    fn ancla_oculta_o_fila_desconocida() {
        let rows = rows();
        let mut s = sel(&["zz"], Some("zz"), Some("zz"));
        s.click(&rows, "d", SHIFT);
        assert_eq!(names(&s), ["d"]);
        assert_eq!(s.anchor.as_deref(), Some("d"));
        let mut s = sel(&["a"], Some("a"), Some("a"));
        s.click(&rows, "no-existe", SHIFT);
        assert_eq!(names(&s), ["a"], "fila desconocida: sin cambios");
    }

    #[test]
    fn extend_desde_el_ancla_y_move_to_colapsa() {
        let rows = rows();
        let mut s = sel(&["a/c.rs"], Some("a/c.rs"), Some("a/c.rs"));
        s.extend(&rows, 1);
        s.extend(&rows, 1);
        assert_eq!(names(&s), ["a/c.rs", "d", "d/e.rs"]);
        assert_eq!(
            (s.anchor.as_deref(), s.focus.as_deref()),
            (Some("a/c.rs"), Some("d/e.rs"))
        );
        s.extend(&rows, -1); // se encoge hacia el ancla
        assert_eq!(names(&s), ["a/c.rs", "d"]);
        s.extend(&rows, -1);
        s.extend(&rows, -1); // cruza el ancla
        assert_eq!(names(&s), ["a/b.rs", "a/c.rs"]);
        s.move_to(&rows, 1); // sin Mayús: colapsa a una
        assert_eq!(names(&s), ["a/c.rs"]);
        assert_eq!(s.focus.as_deref(), Some("a/c.rs"));
        // topes
        let mut s = sel(&["f.md"], Some("f.md"), Some("f.md"));
        s.extend(&rows, 1);
        s.move_to(&rows, 5);
        assert_eq!(names(&s), ["f.md"]);
        let mut s = Selection::default();
        s.extend(&rows, 1);
        assert_eq!(names(&s), ["a"]);
        let mut s = Selection::default();
        s.move_to(&rows, -1);
        assert_eq!(names(&s), ["a"]);
        s.move_to(&[], 1);
        s.extend(&[], 1);
        assert_eq!(names(&s), ["a"], "sin filas no hace nada");
    }

    #[test]
    fn select_all_sin_raiz_y_clear_deja_el_foco() {
        let rows = rows();
        let mut s = sel(&["a"], Some("a"), Some("a"));
        s.select_all(&rows);
        assert_eq!(s.len(), rows.len());
        assert!(!s.contains(""), "la raíz no es fila");
        assert_eq!(s.focus.as_deref(), Some("a"));
        s.clear();
        assert!(s.is_empty());
        assert_eq!(
            (s.anchor.as_deref(), s.focus.as_deref()),
            (Some("a"), Some("a"))
        );
        let mut s = Selection::default();
        s.select_all(&rows);
        assert_eq!(s.focus.as_deref(), Some("a"));
        let mut s = Selection::default();
        s.select_all(&[]);
        assert!(s.is_empty());
    }

    #[test]
    fn prune_anula_ancla_y_foco_si_desaparecen() {
        let mut s = sel(&["a", "a/b.rs", "f.md"], Some("a/b.rs"), Some("f.md"));
        let present: HashSet<String> = ["a", "f.md"].iter().map(|s| s.to_string()).collect();
        s.prune(&present);
        assert_eq!(names(&s), ["a", "f.md"]);
        assert_eq!(
            (s.anchor.as_deref(), s.focus.as_deref()),
            (None, Some("f.md"))
        );
        s.prune(&HashSet::new());
        assert!(s.is_empty() && s.focus.is_none());
        // query_set incluye ancla y foco fuera del conjunto (tras Esc)
        let mut s = sel(&["a"], Some("a"), Some("a"));
        s.clear();
        assert!(s.query_set().contains("a"));
    }

    #[test]
    fn prune_hidden_quita_ocultos_sin_ancestro_seleccionado() {
        let mut rows = rows();
        // «a» colapsada: a/b.rs y a/c.rs no son visibles.
        rows.retain(|r| !r.path.starts_with("a/"));
        let mut s = sel(
            &["a/b.rs", "d/e.rs", "f.md"],
            Some("a/b.rs"),
            Some("a/b.rs"),
        );
        assert!(s.prune_hidden(&rows), "el foco quedó oculto");
        assert_eq!(names(&s), ["d/e.rs", "f.md"]);
        assert_eq!(s.anchor, None);
        // Con el ancestro seleccionado, los ocultos se conservan (los cubre el ancestro).
        let mut s = sel(&["a", "a/b.rs"], Some("a"), Some("a"));
        assert!(!s.prune_hidden(&rows));
        assert_eq!(names(&s), ["a", "a/b.rs"]);
    }

    #[test]
    fn minimal_roots_en_orden_visual_con_regla_del_ancestro() {
        let rows = rows();
        let s = sel(&["f.md", "a/b.rs", "a", "d/e.rs", "d"], None, None);
        assert_eq!(s.minimal_roots(&rows), ["a", "d", "f.md"]);
        let s = sel(&["f.md", "d/e.rs", "a/c.rs"], None, None);
        assert_eq!(
            s.minimal_roots(&rows),
            ["a/c.rs", "d/e.rs", "f.md"],
            "orden visual, no de inserción"
        );
        let s = sel(&["a/b"], None, None); // «a/b» no es prefijo de ruta de «a/b.rs»
        assert!(s.minimal_roots(&rows).is_empty());
        let s = sel(&["a/b.rs", "a/bb.rs"], None, None);
        assert_eq!(s.minimal_roots(&rows), ["a/b.rs"], "solo filas visibles");
    }

    #[test]
    fn key_action_guardas() {
        let k =
            |key, ctrl, shift, alt, plat, foc, ed| key_action(key, ctrl, shift, alt, plat, foc, ed);
        assert_eq!(
            k("a", true, false, false, false, true, false),
            Some(SelKey::SelectAll)
        );
        assert_eq!(
            k("escape", false, false, false, false, true, false),
            Some(SelKey::Clear)
        );
        assert_eq!(
            k("up", false, true, false, false, true, false),
            Some(SelKey::Extend(-1))
        );
        assert_eq!(
            k("down", false, true, false, false, true, false),
            Some(SelKey::Extend(1))
        );
        // sin foco en el árbol (terminal o editor), con entrada de nombre, Alt/AltGr o Meta: nada
        for (foc, ed, alt, plat) in [
            (false, false, false, false),
            (true, true, false, false),
            (true, false, true, false),
            (true, false, false, true),
        ] {
            assert_eq!(k("a", true, false, alt, plat, foc, ed), None);
            assert_eq!(k("escape", false, false, alt, plat, foc, ed), None);
            assert_eq!(k("up", false, true, alt, plat, foc, ed), None);
        }
        // otras combinaciones no son de selección
        assert_eq!(k("a", false, false, false, false, true, false), None);
        assert_eq!(k("a", true, true, false, false, true, false), None);
        assert_eq!(k("up", false, false, false, false, true, false), None);
        assert_eq!(k("up", true, true, false, false, true, false), None);
    }
}
