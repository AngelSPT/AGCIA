//! Archivos abiertos de una pestaña de proyecto (story 133, FR-97, S313/S314): módulo puro, sin gpui.
//!
//! `OpenFiles` mantiene las ranuras de archivo (una por archivo abierto; el `CodeView` es único por pestaña), el activo,
//! el historial de posiciones (Atrás/Adelante, ≥ 50 entradas) y la pila de cerrados (≤ 20, con cursor) para «Reabrir».
use serde::{Deserialize, Serialize};

/// Capacidad del historial de posiciones (S314: garantiza al menos `HISTORY_MIN`).
pub const HISTORY_MAX: usize = 100;
/// Entradas mínimas garantizadas de Atrás (S314).
pub const HISTORY_MIN: usize = 50;
/// Tope de la pila de cerrados (S314).
pub const CLOSED_MAX: usize = 20;

/// Ranura de archivo: ruta, cursor (línea/columna, base 0) y primera línea visible.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileTab {
    pub path: String,
    pub line: usize,
    pub col: usize,
    pub top: usize,
}

impl FileTab {
    pub fn new(path: impl Into<String>) -> Self {
        FileTab {
            path: path.into(),
            ..Default::default()
        }
    }
}

/// Forma persistida en `state.json` (`TabState.files`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FilesState {
    pub tabs: Vec<FileTab>,
    pub active: usize,
}

/// Posición del historial: archivo + línea/columna.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pos {
    pub path: String,
    pub line: usize,
    pub col: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct OpenFiles {
    tabs: Vec<FileTab>,
    active: usize,
    history: Vec<Pos>,
    /// Índice de la entrada vigente en `history` (válido si `history` no está vacío).
    hpos: usize,
    closed: Vec<FileTab>,
}

impl OpenFiles {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reconstruye desde lo persistido (descarta duplicados y rutas vacías; acota el activo).
    pub fn from_state(s: &FilesState) -> Self {
        let mut o = OpenFiles::new();
        for t in &s.tabs {
            if !t.path.is_empty() && o.index_of(&t.path).is_none() {
                o.tabs.push(t.clone());
            }
        }
        o.active = s.active.min(o.tabs.len().saturating_sub(1));
        o
    }

    pub fn to_state(&self) -> FilesState {
        FilesState {
            tabs: self.tabs.clone(),
            active: self.active,
        }
    }

    pub fn tabs(&self) -> &[FileTab] {
        &self.tabs
    }
    pub fn len(&self) -> usize {
        self.tabs.len()
    }
    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }
    pub fn active_index(&self) -> Option<usize> {
        (!self.tabs.is_empty()).then_some(self.active)
    }
    pub fn active(&self) -> Option<&FileTab> {
        self.tabs.get(self.active)
    }
    pub fn closed(&self) -> &[FileTab] {
        &self.closed
    }
    pub fn index_of(&self, path: &str) -> Option<usize> {
        self.tabs.iter().position(|t| t.path == path)
    }

    /// Abre `path` (o activa la ranura existente) y devuelve su índice.
    pub fn open(&mut self, path: &str) -> usize {
        let i = match self.index_of(path) {
            Some(i) => i,
            None => {
                self.tabs.push(FileTab::new(path));
                self.tabs.len() - 1
            }
        };
        self.active = i;
        i
    }

    /// Activa la ranura `i` (ignora índices fuera de rango).
    pub fn activate(&mut self, i: usize) -> bool {
        if i < self.tabs.len() {
            self.active = i;
            true
        } else {
            false
        }
    }

    /// Renombra la ranura `from` a `to` (renombrado/movido desde el árbol). Si `to` ya existía, la ranura vieja se descarta.
    /// También corrige los cerrados y el historial. `true` si había ranura (abierta) con esa ruta.
    pub fn rename(&mut self, from: &str, to: &str) -> bool {
        for c in self.closed.iter_mut().filter(|c| c.path == from) {
            c.path = to.to_string();
        }
        for p in self.history.iter_mut().filter(|p| p.path == from) {
            p.path = to.to_string();
        }
        let Some(i) = self.index_of(from) else {
            return false;
        };
        match self.index_of(to) {
            Some(j) if j != i => {
                self.tabs.remove(i);
                if self.active > i || self.active >= self.tabs.len() {
                    self.active = self.active.saturating_sub(1);
                }
            }
            _ => self.tabs[i].path = to.to_string(),
        }
        self.active = self.active.min(self.tabs.len().saturating_sub(1));
        true
    }

    /// Quita la ranura `i` SIN apilarla en cerrados (el archivo ya no existe: no hay nada que reabrir).
    pub fn discard(&mut self, i: usize) -> Option<FileTab> {
        let t = self.close(i)?;
        self.closed.pop();
        Some(t)
    }

    /// Guarda cursor y desplazamiento de la ranura activa.
    pub fn set_cursor(&mut self, line: usize, col: usize, top: usize) {
        if let Some(t) = self.tabs.get_mut(self.active) {
            t.line = line;
            t.col = col;
            t.top = top;
        }
    }

    /// Cierra la ranura `i`: la apila en cerrados (≤ 20) y activa la vecina. Devuelve la ranura cerrada.
    pub fn close(&mut self, i: usize) -> Option<FileTab> {
        if i >= self.tabs.len() {
            return None;
        }
        let t = self.tabs.remove(i);
        self.closed.push(t.clone());
        if self.closed.len() > CLOSED_MAX {
            self.closed.remove(0);
        }
        if self.active > i || self.active >= self.tabs.len() {
            self.active = self
                .active
                .saturating_sub(1)
                .min(self.tabs.len().saturating_sub(1));
        }
        Some(t)
    }

    /// Reabre el último cerrado con su cursor (si ya estuviera abierto, lo descarta y prueba el anterior).
    pub fn reopen(&mut self) -> Option<FileTab> {
        while let Some(t) = self.closed.pop() {
            if self.index_of(&t.path).is_some() {
                continue;
            }
            self.tabs.push(t.clone());
            self.active = self.tabs.len() - 1;
            return Some(t);
        }
        None
    }

    /// Registra una posición en el historial (salto). Descarta duplicados consecutivos y la cola «Adelante».
    pub fn push_pos(&mut self, path: &str, line: usize, col: usize) {
        let p = Pos {
            path: path.to_string(),
            line,
            col,
        };
        if !self.history.is_empty() {
            if self.history[self.hpos] == p {
                return;
            }
            self.history.truncate(self.hpos + 1);
        }
        self.history.push(p);
        if self.history.len() > HISTORY_MAX {
            self.history.remove(0);
        }
        self.hpos = self.history.len() - 1;
    }

    pub fn can_back(&self) -> bool {
        self.hpos > 0 && !self.history.is_empty()
    }
    pub fn can_forward(&self) -> bool {
        !self.history.is_empty() && self.hpos + 1 < self.history.len()
    }

    /// Atrás: devuelve la posición anterior del historial.
    pub fn back(&mut self) -> Option<Pos> {
        if !self.can_back() {
            return None;
        }
        self.hpos -= 1;
        Some(self.history[self.hpos].clone())
    }

    /// Adelante: rehace una posición deshecha con Atrás.
    pub fn forward(&mut self) -> Option<Pos> {
        if !self.can_forward() {
            return None;
        }
        self.hpos += 1;
        Some(self.history[self.hpos].clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::TabState;

    #[test]
    fn rename_sigue_al_archivo_y_discard_no_apila_cerrados() {
        let mut o = OpenFiles::new();
        o.open("a.rs");
        o.open("b.rs");
        o.push_pos("a.rs", 3, 1);
        assert!(o.rename("a.rs", "z.rs"));
        assert_eq!(o.tabs()[0].path, "z.rs");
        assert_eq!(o.back().map(|p| p.path), None, "un solo punto: nada atrás");
        assert!(!o.rename("nada.rs", "q.rs"));
        // renombrar sobre una ruta ya abierta funde las ranuras
        assert!(o.rename("z.rs", "b.rs"));
        assert_eq!(o.len(), 1);
        assert_eq!(o.active().unwrap().path, "b.rs");
        // discard: sin pila de cerrados
        assert!(o.discard(0).is_some());
        assert!(o.closed().is_empty());
        assert!(o.is_empty());
    }

    #[test]
    fn abrir_tres_y_reabrir_existente_lo_activa() {
        let mut o = OpenFiles::new();
        o.open("a.rs");
        o.open("b.rs");
        assert_eq!(o.open("c.rs"), 2);
        assert_eq!(o.len(), 3);
        assert_eq!(o.active().unwrap().path, "c.rs");
        assert_eq!(o.open("a.rs"), 0);
        assert_eq!(o.len(), 3);
        assert_eq!(o.active_index(), Some(0));
    }

    #[test]
    fn historial_60_saltos_atras_y_adelante() {
        let mut o = OpenFiles::new();
        for i in 0..60 {
            o.push_pos("f.rs", i, 0);
        }
        let mut n = 0;
        while o.back().is_some() {
            n += 1;
        }
        assert!(n >= HISTORY_MIN, "{n}");
        assert_eq!(n, 59);
        let mut m = 0;
        while let Some(p) = o.forward() {
            m += 1;
            assert_eq!(p.line, m);
        }
        assert_eq!(m, n);
        assert_eq!(o.back().unwrap().line, 58);
    }

    #[test]
    fn historial_descarta_duplicados_consecutivos_y_cola() {
        let mut o = OpenFiles::new();
        o.push_pos("a", 1, 0);
        o.push_pos("a", 1, 0);
        o.push_pos("a", 2, 0);
        assert_eq!(o.back().unwrap().line, 1);
        assert!(o.can_forward());
        o.push_pos("a", 9, 0);
        assert!(!o.can_forward());
        assert_eq!(o.back().unwrap().line, 1);
        assert!(o.back().is_none());
    }

    #[test]
    fn cerrar_y_reopen_devuelve_ultimo_con_cursor() {
        let mut o = OpenFiles::new();
        o.open("a.rs");
        o.set_cursor(3, 4, 2);
        o.open("b.rs");
        o.close(1);
        o.close(0);
        let t = o.reopen().unwrap();
        assert_eq!(t.path, "a.rs");
        assert_eq!((t.line, t.col, t.top), (3, 4, 2));
        assert_eq!(o.active().unwrap().path, "a.rs");
        assert_eq!(o.reopen().unwrap().path, "b.rs");
        assert!(o.reopen().is_none());
    }

    #[test]
    fn pila_de_cerrados_no_pasa_de_20() {
        let mut o = OpenFiles::new();
        for i in 0..30 {
            o.open(&format!("f{i}"));
            o.close(0);
        }
        assert_eq!(o.closed().len(), CLOSED_MAX);
        assert_eq!(o.reopen().unwrap().path, "f29");
    }

    #[test]
    fn cerrar_ajusta_activo() {
        let mut o = OpenFiles::new();
        o.open("a");
        o.open("b");
        o.open("c");
        o.close(2);
        assert_eq!(o.active().unwrap().path, "b");
        o.activate(1);
        o.close(0);
        assert_eq!(o.active().unwrap().path, "b");
        assert!(o.close(9).is_none());
    }

    #[test]
    fn state_json_antiguo_sin_files_carga() {
        let t: TabState = serde_json::from_str(r#"{"project":"p","cwd":"/x"}"#).unwrap();
        assert!(t.files.is_none());
        let t: TabState = serde_json::from_str(r#"{"project":"p","files":"basura"}"#).unwrap();
        assert!(t.files.is_none());
        let mut o = OpenFiles::new();
        o.open("a.rs");
        o.set_cursor(1, 2, 3);
        o.open("b.rs");
        let t = TabState {
            files: Some(o.to_state()),
            ..Default::default()
        };
        let j = serde_json::to_string(&t).unwrap();
        let t2: TabState = serde_json::from_str(&j).unwrap();
        let o2 = OpenFiles::from_state(&t2.files.unwrap());
        assert_eq!(o2.tabs(), o.tabs());
        assert_eq!(o2.active_index(), Some(1));
        let j = serde_json::to_string(&TabState::default()).unwrap();
        assert!(!j.contains("files"));
    }
    #[test]
    fn qa133_reopen_salta_abiertos_y_cerrar_ultimo() {
        let mut o = OpenFiles::new();
        o.open("a");
        o.open("b");
        o.close(1);
        o.open("b");
        o.close(1);
        o.open("b"); // `b` ya abierto: los dos cerrados `b` se descartan
        assert!(o.reopen().is_none());
        o.close(0);
        o.close(0);
        assert!(o.is_empty() && o.active().is_none() && o.active_index().is_none());
        assert_eq!(o.reopen().unwrap().path, "b");
    }

    #[test]
    fn qa133_historial_acotado_y_estado_malformado() {
        let mut o = OpenFiles::new();
        for i in 0..250 {
            o.push_pos("f", i, 0);
        }
        let mut n = 0;
        while o.back().is_some() {
            n += 1;
        }
        assert_eq!(n, HISTORY_MAX - 1);
        let f: FilesState =
            serde_json::from_str(r#"{"tabs":[{"path":"a"},{"path":"a"},{"path":""}],"active":9}"#)
                .unwrap();
        let o = OpenFiles::from_state(&f);
        assert_eq!((o.len(), o.active_index()), (1, Some(0)));
        let t: crate::state::TabState =
            serde_json::from_str(r#"{"project":"p","files":{"tabs":[{"path":5}]},"cwd":"/x"}"#)
                .unwrap();
        assert!(t.files.is_none());
        assert_eq!(t.cwd, "/x");
    }

    #[test]
    fn s138_saltos_en_el_mismo_archivo_se_recorren_con_atras_y_adelante() {
        let mut o = OpenFiles::new();
        o.open("a");
        o.push_pos("a", 2, 0); // partida
        o.push_pos("a", 40, 3); // llegada del salto (enlace/goto)
        o.push_pos("a", 40, 3); // duplicado consecutivo: no se apila
        let p = o.back().unwrap();
        assert_eq!((p.path.as_str(), p.line), ("a", 2));
        let p = o.forward().unwrap();
        assert_eq!((p.line, p.col), (40, 3));
        assert!(o.forward().is_none());
    }
}
