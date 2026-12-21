//! Árbol de divisiones de los paneles de una pestaña (story 09, FR-7). Sin UI ni procesos: solo geometría y
//! reglas (dividir, cerrar con reparto del espacio y foco al vecino, mover separadores, foco direccional).
//! Persistencia (story 10): `export`/`import` convierten de/a `state::NodeState` (`import` valida todo).
use crate::claude::AgentId;
use crate::state::{LayoutState, NodeState, PaneState};

pub type PaneId = u32;

/// Grosor del separador, en píxeles lógicos.
pub const SEP: f32 = 4.0;
/// Tamaño mínimo de un panel a cada lado de un separador, en píxeles lógicos.
pub const MIN_PANE: f32 = 80.0;

/// Tope de paneles de una pestaña. Acota también el coste de importar/pintar un `state.json` hostil.
pub const MAX_PANES: usize = 32;
/// Tope de profundidad del árbol (divisiones anidadas). Todas las funciones recursivas sobre `Node` quedan
/// acotadas por él (la pila de la UI no aguanta layouts de cientos de niveles).
pub const MAX_DEPTH: usize = 16;
/// Proporción mínima/máxima de una división al importar (evita paneles de 1 columna).
pub const RATIO_MIN: f32 = 0.05;
pub const RATIO_MAX: f32 = 0.95;

/// Eje de una división: `Horizontal` = paneles lado a lado (separador vertical); `Vertical` = apilados.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

/// Qué ejecuta un panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneKind {
    Claude,
    Antigravity,
    Codex,
    OpenCode,
    Bash,
}

impl PaneKind {
    /// Tipo persistido en `PaneState.kind`. No adivinar un proveedor para un ID desconocido.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "claude" => Self::Claude,
            "antigravity" => Self::Antigravity,
            "codex" => Self::Codex,
            "opencode" => Self::OpenCode,
            "bash" => Self::Bash,
            _ => return None,
        })
    }

    pub fn agent(self) -> Option<AgentId> {
        match self {
            Self::Claude => Some(AgentId::Claude),
            Self::Antigravity => Some(AgentId::Antigravity),
            Self::Codex => Some(AgentId::Codex),
            Self::OpenCode => Some(AgentId::OpenCode),
            Self::Bash => None,
        }
    }

    pub fn is_agent(self) -> bool {
        self.agent().is_some()
    }

    pub fn resume_args(self, id: &str) -> Option<Vec<String>> {
        crate::history::resume_args_for(self.agent()?, id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Nodo del árbol (solo lectura para quien pinta).
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Leaf(PaneId),
    Split {
        axis: Axis,
        ratio: f32,
        a: Box<Node>,
        b: Box<Node>,
    },
}

/// Un separador arrastrable: `path` identifica la división (false = hijo a, true = hijo b, desde la raíz).
#[derive(Clone, Debug, PartialEq)]
pub struct Sep {
    pub path: Vec<bool>,
    pub axis: Axis,
    pub rect: Rect,
    /// Área de la división que contiene el separador (para convertir el puntero en `ratio`).
    pub parent: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    root: Node,
    focus: PaneId,
    next: PaneId,
}

fn contains(n: &Node, id: PaneId) -> bool {
    match n {
        Node::Leaf(i) => *i == id,
        Node::Split { a, b, .. } => contains(a, id) || contains(b, id),
    }
}

impl Default for Layout {
    fn default() -> Self {
        Self::new()
    }
}

impl Layout {
    /// Un único panel (id 0) con el foco.
    pub fn new() -> Layout {
        Layout {
            root: Node::Leaf(0),
            focus: 0,
            next: 1,
        }
    }

    /// Árbol, foco y contador de ids para `state.json`; `panes` lo aporta quien conoce sesiones y tipos.
    pub fn export(&self, panes: Vec<PaneState>) -> LayoutState {
        fn go(n: &Node) -> NodeState {
            match n {
                Node::Leaf(id) => NodeState::Leaf { id: *id },
                Node::Split { axis, ratio, a, b } => NodeState::Split {
                    axis: if *axis == Axis::Horizontal { "h" } else { "v" }.into(),
                    ratio: (ratio.clamp(0., 1.) as f64 * 1_000_000.).round() as u32,
                    a: Box::new(go(a)),
                    b: Box::new(go(b)),
                },
            }
        }
        LayoutState {
            root: go(&self.root),
            focus: self.focus,
            next: self.next,
            panes,
            maximized: None,
        }
    }

    /// Reconstruye el layout de un `state.json`. `None` si es incoherente: eje desconocido, ids repetidos, más de
    /// `MAX_PANES` paneles o profundidad absurda, o hojas que no coinciden con `panes`. Un foco que no existe pasa
    /// al primer panel; `next` se sube por encima de todos los ids.
    pub fn import(l: &LayoutState) -> Option<Layout> {
        fn go(n: &NodeState, depth: usize, ids: &mut Vec<PaneId>) -> Option<Node> {
            if depth > MAX_DEPTH {
                return None;
            }
            match n {
                NodeState::Leaf { id } => {
                    ids.push(*id);
                    if ids.len() > MAX_PANES {
                        return None;
                    }
                    Some(Node::Leaf(*id))
                }
                NodeState::Split { axis, ratio, a, b } => {
                    let axis = match axis.as_str() {
                        "h" => Axis::Horizontal,
                        "v" => Axis::Vertical,
                        _ => return None,
                    };
                    let ratio =
                        ((*ratio).min(1_000_000) as f32 / 1_000_000.).clamp(RATIO_MIN, RATIO_MAX);
                    Some(Node::Split {
                        axis,
                        ratio,
                        a: Box::new(go(a, depth + 1, ids)?),
                        b: Box::new(go(b, depth + 1, ids)?),
                    })
                }
            }
        }
        let mut ids = vec![];
        let root = go(&l.root, 0, &mut ids)?;
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        sorted.dedup();
        let mut from_panes: Vec<PaneId> = l.panes.iter().map(|p| p.id).collect();
        from_panes.sort_unstable();
        if sorted.len() != ids.len() || sorted != from_panes {
            return None;
        }
        let focus = if ids.contains(&l.focus) {
            l.focus
        } else {
            ids[0]
        };
        let next = l.next.max(sorted.last().map_or(0, |m| m.saturating_add(1)));
        Some(Layout { root, focus, next })
    }

    pub fn root(&self) -> &Node {
        &self.root
    }

    pub fn focus(&self) -> PaneId {
        self.focus
    }

    /// Da el foco a `id` si existe.
    pub fn set_focus(&mut self, id: PaneId) -> bool {
        let ok = self.panes().contains(&id);
        if ok {
            self.focus = id;
        }
        ok
    }

    /// Paneles en orden de recorrido (izquierda/arriba primero).
    pub fn panes(&self) -> Vec<PaneId> {
        fn go(n: &Node, out: &mut Vec<PaneId>) {
            match n {
                Node::Leaf(i) => out.push(*i),
                Node::Split { a, b, .. } => {
                    go(a, out);
                    go(b, out);
                }
            }
        }
        let mut v = vec![];
        go(&self.root, &mut v);
        v
    }

    pub fn len(&self) -> usize {
        self.panes().len()
    }

    /// Paneles en el orden de la lista de terminales (por `PaneId`: creación, estable al mover divisiones).
    pub fn order(&self) -> Vec<PaneId> {
        let mut v = self.panes();
        v.sort_unstable();
        v
    }

    /// Siguiente (`forward`) o anterior panel en el orden de la lista, con vuelta (story 56, FR-36). Da el foco y lo
    /// devuelve; `None` con un solo panel (nada que cambiar).
    pub fn cycle_focus(&mut self, forward: bool) -> Option<PaneId> {
        let o = self.order();
        if o.len() < 2 {
            return None;
        }
        let i = o.iter().position(|p| *p == self.focus).unwrap_or(0);
        let n = if forward {
            (i + 1) % o.len()
        } else {
            (i + o.len() - 1) % o.len()
        };
        self.focus = o[n];
        Some(self.focus)
    }

    /// Coherencia del zoom (story 56): el maximizado es siempre el panel con foco y solo existe con ≥ 2 paneles; un id que
    /// no existe se ignora. Pura para poder probarla sin GUI.
    pub fn normalize_zoom(&self, zoom: Option<PaneId>) -> Option<PaneId> {
        zoom.filter(|_| self.len() > 1).map(|_| self.focus)
    }

    /// «n de m» del panel `id` en el orden de la lista (n desde 1).
    pub fn position_of(&self, id: PaneId) -> Option<(usize, usize)> {
        let o = self.order();
        o.iter().position(|p| *p == id).map(|i| (i + 1, o.len()))
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    /// Profundidad (nº de divisiones por encima) de la hoja `id`.
    fn depth_of(&self, id: PaneId) -> usize {
        let mut n = &self.root;
        let mut d = 0;
        loop {
            match n {
                Node::Leaf(_) => return d,
                Node::Split { a, b, .. } => {
                    d += 1;
                    n = if contains(a, id) { a } else { b };
                }
            }
        }
    }

    /// `true` si el panel con foco se puede dividir sin pasar de `MAX_PANES` paneles ni `MAX_DEPTH` niveles.
    pub fn can_split(&self) -> bool {
        self.len() < MAX_PANES && self.depth_of(self.focus) < MAX_DEPTH
    }

    /// Divide el panel con foco en `axis`: el nuevo panel queda a la derecha/abajo, mitad y mitad, y toma el foco.
    pub fn split(&mut self, axis: Axis) -> PaneId {
        self.split_at(self.focus, axis)
    }

    /// Como `split`, pero divide la hoja `at` (debe existir); el nuevo panel toma el foco.
    fn split_at(&mut self, at: PaneId, axis: Axis) -> PaneId {
        let new = self.next;
        self.next += 1;
        fn go(n: &mut Node, at: PaneId, axis: Axis, new: PaneId) -> bool {
            match n {
                Node::Leaf(i) if *i == at => {
                    *n = Node::Split {
                        axis,
                        ratio: 0.5,
                        a: Box::new(Node::Leaf(at)),
                        b: Box::new(Node::Leaf(new)),
                    };
                    true
                }
                Node::Leaf(_) => false,
                Node::Split { a, b, .. } => go(a, at, axis, new) || go(b, at, axis, new),
            }
        }
        let done = go(&mut self.root, at, axis, new);
        debug_assert!(done, "`at` siempre es una hoja");
        self.focus = new;
        new
    }

    /// «+» (story 41, S63): añade un panel dividiendo la hoja de MAYOR ÁREA de `rects` (los rectángulos actuales, p. ej.
    /// de `rects(w, h)`), no la enfocada, por su lado largo (ancho >= alto -> `Horizontal`, si no `Vertical`); así los
    /// paneles quedan equilibrados y 10 terminales no degeneran. Mitad y mitad; el nuevo toma el foco. `None` (sin
    /// cambios) si no cabe: `MAX_PANES`, `MAX_DEPTH` o algún lado quedaría bajo `MIN_PANE`.
    pub fn add_balanced(&mut self, rects: &[(PaneId, Rect)]) -> Option<PaneId> {
        if self.len() >= MAX_PANES {
            return None;
        }
        let mut cands: Vec<&(PaneId, Rect)> = rects
            .iter()
            .filter(|(i, _)| contains(&self.root, *i))
            .collect();
        // estable: a igual área gana el primero (orden de recorrido)
        cands.sort_by(|a, b| (b.1.w * b.1.h).total_cmp(&(a.1.w * a.1.h)));
        let &(id, r) = cands
            .into_iter()
            .find(|(i, _)| self.depth_of(*i) < MAX_DEPTH)?;
        let (axis, side) = if r.w >= r.h {
            (Axis::Horizontal, r.w)
        } else {
            (Axis::Vertical, r.h)
        };
        if (side - SEP) / 2. < MIN_PANE {
            return None;
        }
        Some(self.split_at(id, axis))
    }

    /// Cierra `id`: su hermano ocupa todo el espacio. Si `id` tenía el foco, pasa al vecino adyacente (la hoja
    /// más cercana del hermano); si no, el foco no cambia. `None` si es el único panel o no existe.
    pub fn close(&mut self, id: PaneId) -> Option<PaneId> {
        if self.len() <= 1 || !self.panes().contains(&id) {
            return None;
        }
        fn first(n: &Node) -> PaneId {
            match n {
                Node::Leaf(i) => *i,
                Node::Split { a, .. } => first(a),
            }
        }
        fn last(n: &Node) -> PaneId {
            match n {
                Node::Leaf(i) => *i,
                Node::Split { b, .. } => last(b),
            }
        }
        /// Devuelve el vecino si encontró y cerró `id` bajo `n`.
        fn go(n: &mut Node, id: PaneId) -> Option<PaneId> {
            let Node::Split { a, b, .. } = n else {
                return None;
            };
            if matches!(**a, Node::Leaf(i) if i == id) {
                let nb = first(b);
                *n = std::mem::replace(&mut **b, Node::Leaf(0));
                return Some(nb);
            }
            if matches!(**b, Node::Leaf(i) if i == id) {
                let nb = last(a);
                *n = std::mem::replace(&mut **a, Node::Leaf(0));
                return Some(nb);
            }
            go(a, id).or_else(|| go(b, id))
        }
        let nb = go(&mut self.root, id)?;
        if self.focus == id {
            self.focus = nb;
        }
        Some(self.focus)
    }

    /// Rectángulos de los paneles y separadores para un área de `w` x `h` (origen 0,0).
    pub fn rects(&self, w: f32, h: f32) -> (Vec<(PaneId, Rect)>, Vec<Sep>) {
        fn go(
            n: &Node,
            r: Rect,
            path: &mut Vec<bool>,
            panes: &mut Vec<(PaneId, Rect)>,
            seps: &mut Vec<Sep>,
        ) {
            match n {
                Node::Leaf(i) => panes.push((*i, r)),
                Node::Split { axis, ratio, a, b } => {
                    let (ra, rs, rb) = split_rect(r, *axis, *ratio);
                    seps.push(Sep {
                        path: path.clone(),
                        axis: *axis,
                        rect: rs,
                        parent: r,
                    });
                    path.push(false);
                    go(a, ra, path, panes, seps);
                    path.pop();
                    path.push(true);
                    go(b, rb, path, panes, seps);
                    path.pop();
                }
            }
        }
        let (mut panes, mut seps) = (vec![], vec![]);
        go(
            &self.root,
            Rect { x: 0., y: 0., w, h },
            &mut vec![],
            &mut panes,
            &mut seps,
        );
        (panes, seps)
    }

    /// Mueve el separador `path` para que quede centrado en `pos` (coordenada absoluta en el eje de la división,
    /// calculada con `w`x`h`). Respeta `MIN_PANE` a cada lado (si no cabe, 50 %).
    pub fn drag(&mut self, path: &[bool], pos: f32, w: f32, h: f32) -> bool {
        let Some(sep) = self.rects(w, h).1.into_iter().find(|s| s.path == path) else {
            return false;
        };
        let (start, size) = match sep.axis {
            Axis::Horizontal => (sep.parent.x, sep.parent.w),
            Axis::Vertical => (sep.parent.y, sep.parent.h),
        };
        self.drag_in(path, pos - start, size)
    }

    /// Como `drag`, pero con `pos` relativa al origen de la división y `size` su tamaño en ese eje (es lo que
    /// conoce la UI: los límites del contenedor de la división).
    pub fn drag_in(&mut self, path: &[bool], pos: f32, size: f32) -> bool {
        let avail = (size - SEP).max(1.);
        let r = clamp_ratio(((pos - SEP / 2.) / avail).clamp(0., 1.), avail);
        let mut n = &mut self.root;
        for &step in path {
            match n {
                Node::Split { a, b, .. } => n = if step { b } else { a },
                Node::Leaf(_) => return false,
            }
        }
        if let Node::Split { ratio, .. } = n {
            *ratio = r;
            true
        } else {
            false
        }
    }

    /// Vecino del panel con foco en la dirección `dir` (el de mayor solape; a igualdad, el más cercano).
    pub fn neighbor(&self, dir: Dir, w: f32, h: f32) -> Option<PaneId> {
        let (panes, _) = self.rects(w, h);
        let cur = panes.iter().find(|(i, _)| *i == self.focus)?.1;
        let ov = |a0: f32, a1: f32, b0: f32, b1: f32| (a1.min(b1) - a0.max(b0)).max(0.);
        let mut best: Option<(PaneId, f32, f32)> = None; // (id, solape, distancia)
        for (i, r) in panes.iter().filter(|(i, _)| *i != self.focus) {
            let (gap, overlap) = match dir {
                Dir::Right => (
                    r.x - (cur.x + cur.w),
                    ov(cur.y, cur.y + cur.h, r.y, r.y + r.h),
                ),
                Dir::Left => (
                    cur.x - (r.x + r.w),
                    ov(cur.y, cur.y + cur.h, r.y, r.y + r.h),
                ),
                Dir::Down => (
                    r.y - (cur.y + cur.h),
                    ov(cur.x, cur.x + cur.w, r.x, r.x + r.w),
                ),
                Dir::Up => (
                    cur.y - (r.y + r.h),
                    ov(cur.x, cur.x + cur.w, r.x, r.x + r.w),
                ),
            };
            if gap < -0.5 || overlap <= 0.5 {
                continue;
            }
            let better = match best {
                None => true,
                Some((_, bo, bg)) => gap < bg - 0.5 || ((gap - bg).abs() <= 0.5 && overlap > bo),
            };
            if better {
                best = Some((*i, overlap, gap));
            }
        }
        best.map(|b| b.0)
    }

    /// Mueve el foco al vecino en `dir`; `false` si no hay.
    pub fn focus_dir(&mut self, dir: Dir, w: f32, h: f32) -> bool {
        match self.neighbor(dir, w, h) {
            Some(i) => {
                self.focus = i;
                true
            }
            None => false,
        }
    }

    /// Fija la proporción de la división `path` (0..1), con los mismos límites que `drag` (para pruebas/atajos).
    pub fn set_ratio(&mut self, path: &[bool], ratio: f32, w: f32, h: f32) -> bool {
        let Some(sep) = self.rects(w, h).1.into_iter().find(|s| s.path == path) else {
            return false;
        };
        let (start, size) = match sep.axis {
            Axis::Horizontal => (sep.parent.x, sep.parent.w),
            Axis::Vertical => (sep.parent.y, sep.parent.h),
        };
        let avail = (size - SEP).max(1.);
        self.drag(path, start + SEP / 2. + ratio * avail, w, h)
    }
}

fn clamp_ratio(r: f32, avail: f32) -> f32 {
    let min = MIN_PANE / avail;
    if min >= 0.5 {
        0.5
    } else {
        r.clamp(min, 1. - min)
    }
}

/// Reparte `r` en (a, separador, b). Los píxeles se redondean: a + SEP + b == tamaño exacto.
fn split_rect(r: Rect, axis: Axis, ratio: f32) -> (Rect, Rect, Rect) {
    match axis {
        Axis::Horizontal => {
            let avail = (r.w - SEP).max(0.);
            let wa = (avail * ratio).round();
            let wb = avail - wa;
            (
                Rect { w: wa, ..r },
                Rect {
                    x: r.x + wa,
                    w: SEP,
                    ..r
                },
                Rect {
                    x: r.x + wa + SEP,
                    w: wb,
                    ..r
                },
            )
        }
        Axis::Vertical => {
            let avail = (r.h - SEP).max(0.);
            let ha = (avail * ratio).round();
            let hb = avail - ha;
            (
                Rect { h: ha, ..r },
                Rect {
                    y: r.y + ha,
                    h: SEP,
                    ..r
                },
                Rect {
                    y: r.y + ha + SEP,
                    h: hb,
                    ..r
                },
            )
        }
    }
}

/// Celdas (columnas, filas) que caben en un panel de `w`x`h` px con relleno `pad` y celda `cw`x`ch`.
pub fn cells(w: f32, h: f32, pad: f32, cw: f32, ch: f32) -> (u16, u16) {
    let c = (((w - 2. * pad) / cw).floor() as i32).clamp(1, 32767) as u16;
    let r = (((h - 2. * pad) / ch).floor() as i32).clamp(1, 32767) as u16;
    (c, r)
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: f32 = 1200.;
    const H: f32 = 768.;

    fn area(l: &Layout) -> f32 {
        let (p, s) = l.rects(W, H);
        p.iter().map(|x| x.1.w * x.1.h).sum::<f32>()
            + s.iter().map(|x| x.rect.w * x.rect.h).sum::<f32>()
    }

    #[test]
    fn un_panel_ocupa_todo() {
        let l = Layout::new();
        let (p, s) = l.rects(W, H);
        assert_eq!(
            p,
            vec![(
                0,
                Rect {
                    x: 0.,
                    y: 0.,
                    w: W,
                    h: H
                }
            )]
        );
        assert!(s.is_empty());
    }

    #[test]
    fn dividir_tres_veces_y_cerrar_uno_reparte_el_espacio_y_pasa_el_foco() {
        let mut l = Layout::new();
        assert_eq!(l.split(Axis::Horizontal), 1); // [0 | 1]
        assert_eq!(l.focus(), 1);
        assert_eq!(l.split(Axis::Vertical), 2); // [0 | (1 / 2)]
        assert_eq!(l.split(Axis::Horizontal), 3); // [0 | (1 / (2 | 3))]
        assert_eq!(l.panes(), vec![0, 1, 2, 3]);
        assert_eq!(l.focus(), 3);
        assert!(
            (area(&l) - W * H).abs() < 1.0,
            "paneles + separadores cubren el área"
        );
        // Cierra el panel con foco (3): el espacio pasa a su hermano (2) y el foco al vecino adyacente.
        assert_eq!(l.close(3), Some(2));
        assert_eq!(l.focus(), 2);
        assert_eq!(l.panes(), vec![0, 1, 2]);
        let (p, _) = l.rects(W, H);
        let r2 = p.iter().find(|x| x.0 == 2).unwrap().1;
        let r1 = p.iter().find(|x| x.0 == 1).unwrap().1;
        assert_eq!(r2.w, r1.w, "2 ocupa todo el ancho que tenía el par");
        assert!((area(&l) - W * H).abs() < 1.0);
        // Cerrar un panel sin foco no mueve el foco.
        assert_eq!(l.close(0), Some(2));
        assert_eq!(l.focus(), 2);
        assert_eq!(l.panes(), vec![1, 2]);
        // El último no se puede cerrar.
        l.close(1).unwrap();
        assert_eq!(l.close(2), None);
        assert_eq!(l.panes(), vec![2]);
        assert_eq!(l.focus(), 2);
    }

    #[test]
    fn cerrar_el_primero_da_el_foco_al_siguiente() {
        let mut l = Layout::new();
        l.split(Axis::Horizontal);
        l.set_focus(0);
        assert_eq!(l.close(0), Some(1));
        assert_eq!(l.focus(), 1);
        assert_eq!(
            l.rects(W, H).0,
            vec![(
                1,
                Rect {
                    x: 0.,
                    y: 0.,
                    w: W,
                    h: H
                }
            )]
        );
    }

    #[test]
    fn separadores_suman_exacto_y_arrastre_respeta_minimos() {
        let mut l = Layout::new();
        l.split(Axis::Horizontal);
        let (p, s) = l.rects(W, H);
        assert_eq!(p[0].1.w + SEP + p[1].1.w, W);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].rect.x, p[0].1.w);
        // Arrastre normal: el separador queda centrado en el puntero.
        assert!(l.drag(&[], 300., W, H));
        let (p, _) = l.rects(W, H);
        assert!((p[0].1.w - (300. - SEP / 2.)).abs() <= 1.0);
        // Arrastre más allá de los límites: respeta MIN_PANE.
        l.drag(&[], 5., W, H);
        assert_eq!(l.rects(W, H).0[0].1.w, MIN_PANE);
        l.drag(&[], 5000., W, H);
        assert_eq!(l.rects(W, H).0[1].1.w, MIN_PANE);
        // Una ruta que no existe no hace nada.
        assert!(!l.drag(&[true, true], 100., W, H));
    }

    #[test]
    fn arrastre_en_division_anidada() {
        let mut l = Layout::new();
        l.split(Axis::Horizontal);
        l.split(Axis::Vertical); // 0 | (1 / 2)
        let (_, seps) = l.rects(W, H);
        let inner = seps.iter().find(|s| s.path == vec![true]).unwrap().clone();
        assert_eq!(inner.axis, Axis::Vertical);
        l.drag(&[true], 200., W, H);
        let (p, _) = l.rects(W, H);
        let r1 = p.iter().find(|x| x.0 == 1).unwrap().1;
        let r2 = p.iter().find(|x| x.0 == 2).unwrap().1;
        assert!((r1.h - (200. - SEP / 2.)).abs() <= 1.0);
        assert_eq!(r1.h + SEP + r2.h, H);
        assert_eq!(r1.w, r2.w);
    }

    #[test]
    fn foco_direccional() {
        let mut l = Layout::new();
        l.split(Axis::Horizontal); // 0 | 1
        l.split(Axis::Vertical); // 0 | (1 / 2); foco 2
        assert_eq!(l.neighbor(Dir::Up, W, H), Some(1));
        assert_eq!(l.neighbor(Dir::Left, W, H), Some(0));
        assert_eq!(l.neighbor(Dir::Right, W, H), None);
        assert_eq!(l.neighbor(Dir::Down, W, H), None);
        assert!(l.focus_dir(Dir::Left, W, H));
        assert_eq!(l.focus(), 0);
        assert!(l.focus_dir(Dir::Right, W, H));
        assert!(l.focus() == 1 || l.focus() == 2);
        assert!(!l.focus_dir(Dir::Up, W, H) || l.focus() == 1);
    }

    #[test]
    fn diez_paneles_ids_unicos() {
        let mut l = Layout::new();
        for i in 0..9 {
            l.split(if i % 2 == 0 {
                Axis::Horizontal
            } else {
                Axis::Vertical
            });
        }
        let mut p = l.panes();
        assert_eq!(p.len(), 10);
        p.sort();
        p.dedup();
        assert_eq!(p.len(), 10);
        // Un id nunca se reutiliza tras cerrar.
        l.close(5);
        assert_eq!(l.split(Axis::Horizontal), 10);
    }

    #[test]
    fn celdas_por_panel() {
        assert_eq!(cells(800., 400., 4., 8., 16.), (99, 24));
        assert_eq!(cells(1., 1., 4., 8., 16.), (1, 1));
    }

    fn panes_de(l: &Layout) -> Vec<PaneState> {
        l.panes()
            .into_iter()
            .map(|id| PaneState {
                id,
                session: format!("p-{id}"),
                kind: "claude".into(),
                ..Default::default()
            })
            .collect()
    }

    #[test]
    fn export_import_ida_y_vuelta() {
        let mut l = Layout::new();
        l.split(Axis::Horizontal);
        l.split(Axis::Vertical);
        l.set_focus(1);
        l.split(Axis::Vertical);
        l.drag_in(&[], 333.0, 1000.);
        l.close(2);
        let ex = l.export(panes_de(&l));
        let back = Layout::import(&ex).expect("importa");
        assert_eq!(back.export(panes_de(&back)), ex);
        assert_eq!(
            (back.focus(), back.panes(), back.len()),
            (l.focus(), l.panes(), l.len())
        );
        // los tamaños sobreviven (a 1e-6) y los ids no se reutilizan
        let (r1, _) = l.rects(1000., 800.);
        let (r2, _) = back.rects(1000., 800.);
        for ((i1, a), (i2, b)) in r1.iter().zip(&r2) {
            assert!(i1 == i2 && (a.w - b.w).abs() < 0.01 && (a.h - b.h).abs() < 0.01);
        }
        let mut back = back;
        assert_eq!(back.split(Axis::Horizontal), l.export(vec![]).next);
    }

    #[test]
    fn import_rechaza_incoherencias() {
        let mut l = Layout::new();
        l.split(Axis::Horizontal);
        let ok = l.export(panes_de(&l));
        assert!(Layout::import(&ok).is_some());
        // ids repetidos
        let dup = LayoutState {
            root: NodeState::Split {
                axis: "h".into(),
                ratio: 5e5 as u32,
                a: Box::new(NodeState::Leaf { id: 0 }),
                b: Box::new(NodeState::Leaf { id: 0 }),
            },
            ..ok.clone()
        };
        assert!(Layout::import(&dup).is_none());
        // eje desconocido
        let mut bad = ok.clone();
        if let NodeState::Split { axis, .. } = &mut bad.root {
            *axis = "x".into();
        }
        assert!(Layout::import(&bad).is_none());
        // hojas y paneles no coinciden
        let mut bad = ok.clone();
        bad.panes.pop();
        assert!(Layout::import(&bad).is_none());
        // foco inexistente -> primer panel; next se sube por encima de los ids
        let mut odd = ok.clone();
        odd.focus = 99;
        odd.next = 0;
        let im = Layout::import(&odd).unwrap();
        assert_eq!(im.focus(), 0);
        let mut im = im;
        assert_eq!(im.split(Axis::Vertical), 2);
        // profundidad absurda: no desborda la pila
        let mut deep = NodeState::Leaf { id: 0 };
        for i in 1..5000u32 {
            deep = NodeState::Split {
                axis: "h".into(),
                ratio: 5e5 as u32,
                a: Box::new(deep),
                b: Box::new(NodeState::Leaf { id: i }),
            };
        }
        let st = LayoutState {
            root: deep,
            focus: 0,
            next: 5000,
            panes: vec![],
            maximized: None,
        };
        assert!(Layout::import(&st).is_none());
        std::mem::forget(st); // soltar 5000 niveles recursivamente es innecesario aquí
    }

    fn cadena(n: u32) -> LayoutState {
        // n+1 hojas anidadas hacia la izquierda (profundidad n)
        let mut t = NodeState::Leaf { id: 0 };
        for i in 1..=n {
            t = NodeState::Split {
                axis: if i % 2 == 0 { "h" } else { "v" }.into(),
                ratio: 5e5 as u32,
                a: Box::new(t),
                b: Box::new(NodeState::Leaf { id: i }),
            };
        }
        LayoutState {
            root: t,
            focus: 0,
            next: n + 1,
            panes: (0..=n)
                .map(|id| PaneState {
                    id,
                    session: format!("s-{id}"),
                    kind: "bash".into(),
                    ..Default::default()
                })
                .collect(),
            maximized: None,
        }
    }

    #[test]
    fn import_topes_de_profundidad_y_paneles() {
        assert!(Layout::import(&cadena(MAX_DEPTH as u32)).is_some());
        assert!(Layout::import(&cadena(MAX_DEPTH as u32 + 1)).is_none());
        assert!(Layout::import(&cadena(64)).is_none());
        fn bal(lo: u32, hi: u32) -> NodeState {
            if hi - lo == 1 {
                return NodeState::Leaf { id: lo };
            }
            let m = (lo + hi) / 2;
            NodeState::Split {
                axis: "h".into(),
                ratio: 5e5 as u32,
                a: Box::new(bal(lo, m)),
                b: Box::new(bal(m, hi)),
            }
        }
        for (n, ok) in [
            (MAX_PANES as u32, true),
            (MAX_PANES as u32 + 1, false),
            (65, false),
        ] {
            let st = LayoutState {
                root: bal(0, n),
                focus: 0,
                next: n,
                panes: (0..n)
                    .map(|id| PaneState {
                        id,
                        session: format!("s-{id}"),
                        kind: "bash".into(),
                        ..Default::default()
                    })
                    .collect(),
                maximized: None,
            };
            assert_eq!(Layout::import(&st).is_some(), ok, "{n} paneles");
        }
    }

    #[test]
    fn import_acota_ratios() {
        let mut st = cadena(1);
        for (raw, esperado) in [
            (0u32, RATIO_MIN),
            (1_000_000, RATIO_MAX),
            (4_000_000_000, RATIO_MAX),
            (500_000, 0.5),
        ] {
            if let NodeState::Split { ratio, .. } = &mut st.root {
                *ratio = raw;
            }
            let l = Layout::import(&st).unwrap();
            let Node::Split { ratio, .. } = l.root() else {
                panic!()
            };
            assert!((ratio - esperado).abs() < 1e-6, "{raw} -> {ratio}");
        }
    }

    #[test]
    fn can_split_respeta_topes() {
        let mut l = Layout::new();
        let mut n = 1;
        while l.can_split() {
            l.split(Axis::Horizontal); // el foco baja siempre por la derecha: profundidad creciente
            n += 1;
        }
        assert_eq!(n, MAX_DEPTH + 1);
        assert!(
            Layout::import(&l.export(panes_de(&l))).is_some(),
            "lo que la UI puede crear se puede importar"
        );
        let mut l = Layout::new();
        while l.can_split() {
            l.split(Axis::Horizontal);
            l.set_focus(0);
        }
        assert!(l.len() <= MAX_PANES);
        assert!(Layout::import(&l.export(panes_de(&l))).is_some());
    }

    #[test]
    fn add_balanced_reparte_por_el_lado_largo_y_toma_el_foco() {
        let mut l = Layout::new();
        let (p, _) = l.rects(W, H);
        assert_eq!(l.add_balanced(&p), Some(1));
        assert_eq!(l.focus(), 1);
        let (p, _) = l.rects(W, H);
        // 1200x768: ancho > alto -> lado a lado; la hoja mayor es la 0 (empate: la primera)
        assert!(matches!(
            l.root(),
            Node::Split {
                axis: Axis::Horizontal,
                ..
            }
        ));
        assert_eq!(l.add_balanced(&p), Some(2));
        // 2.ª división: 598x768 (alto > ancho) -> apilados dentro de la hoja 0
        let Node::Split { a, .. } = l.root() else {
            panic!()
        };
        assert!(matches!(
            **a,
            Node::Split {
                axis: Axis::Vertical,
                ..
            }
        ));
        assert_eq!(l.panes(), vec![0, 2, 1]);
    }

    #[test]
    fn add_balanced_con_diez_terminales_no_baja_de_min_pane() {
        let mut l = Layout::new();
        for n in 2..=10 {
            let (p, _) = l.rects(W, H);
            assert!(l.add_balanced(&p).is_some(), "terminal {n}");
        }
        assert_eq!(l.len(), 10);
        let (p, _) = l.rects(W, H);
        for (i, r) in &p {
            assert!(
                r.w >= MIN_PANE && r.h >= MIN_PANE,
                "panel {i} degenerado: {r:?}"
            );
        }
        // sin pérdida de área
        assert!((area(&l) - W * H).abs() < 1.);
        // ids en orden de creación
        let mut ids = l.panes();
        ids.sort_unstable();
        assert_eq!(ids, (0..10).collect::<Vec<_>>());
    }

    #[test]
    fn story56_ciclo_con_vuelta_en_orden_de_lista_y_zoom_coherente() {
        let mut l = Layout::new();
        assert_eq!(
            l.cycle_focus(true),
            None,
            "con un solo panel no hay a dónde ir"
        );
        assert_eq!(
            l.normalize_zoom(Some(0)),
            None,
            "sin ≥ 2 paneles no hay zoom"
        );
        let (p, _) = l.rects(W, H);
        l.add_balanced(&p);
        let (p, _) = l.rects(W, H);
        l.add_balanced(&p);
        // ids 0, 1, 2; el orden de recorrido es [0, 2, 1] pero el ciclo sigue el de la lista (por id)
        assert_eq!(l.panes(), vec![0, 2, 1]);
        assert_eq!(l.order(), vec![0, 1, 2]);
        assert_eq!(l.focus(), 2);
        assert_eq!(l.cycle_focus(true), Some(0), "vuelta del último al primero");
        assert_eq!(l.cycle_focus(true), Some(1));
        assert_eq!(l.cycle_focus(false), Some(0));
        assert_eq!(
            l.cycle_focus(false),
            Some(2),
            "vuelta del primero al último"
        );
        assert_eq!(l.position_of(2), Some((3, 3)));
        assert_eq!(l.position_of(9), None);
        // el zoom sigue al foco
        assert_eq!(l.normalize_zoom(Some(0)), Some(2));
        assert_eq!(l.normalize_zoom(None), None);
        // maximizar no toca el árbol: restaurar devuelve exactamente las mismas proporciones
        let before = l.clone();
        let _ = l.normalize_zoom(Some(1));
        assert_eq!(l, before);
        // cerrar hasta quedar uno: el zoom desaparece
        l.close(2);
        l.close(1);
        assert_eq!(l.normalize_zoom(Some(0)), None);
    }

    #[test]
    fn story56_maximized_es_aditivo_y_tolerante() {
        let mut l = Layout::new();
        l.split(Axis::Horizontal);
        let base = l.export(panes_de(&l));
        let txt = serde_json::to_string(&base).unwrap();
        assert!(
            !txt.contains("maximized"),
            "sin zoom no se escribe el campo: {txt}"
        );
        // v1.1 sin el campo carga
        let back: LayoutState = serde_json::from_str(&txt).unwrap();
        assert_eq!(back.maximized, None);
        // con el campo, ida y vuelta
        let with = LayoutState {
            maximized: Some(1),
            ..base.clone()
        };
        let back: LayoutState =
            serde_json::from_str(&serde_json::to_string(&with).unwrap()).unwrap();
        assert_eq!(back.maximized, Some(1));
        // valores hostiles no invalidan el layout
        for bad in ["\"x\"", "-3", "1.5", "null", "[1]", "99999999999"] {
            let mut v: serde_json::Value = serde_json::from_str(&txt).unwrap();
            v["maximized"] = serde_json::from_str(bad).unwrap();
            let got: LayoutState = serde_json::from_value(v).unwrap();
            assert_eq!(got.maximized, None, "{bad}");
            assert!(Layout::import(&got).is_some());
        }
    }

    #[test]
    fn add_balanced_falla_limpio_si_no_cabe() {
        let mut l = Layout::new();
        let tiny = [(
            0u32,
            Rect {
                x: 0.,
                y: 0.,
                w: 100.,
                h: 100.,
            },
        )];
        assert_eq!(l.add_balanced(&tiny), None);
        assert_eq!(l, Layout::new());
        assert_eq!(l.add_balanced(&[]), None);
        // tope de paneles
        let mut l = Layout::new();
        for _ in 1..MAX_PANES {
            l.split(Axis::Horizontal);
        }
        let (p, _) = l.rects(100_000., 100_000.);
        assert_eq!(l.add_balanced(&p), None);
        assert_eq!(l.len(), MAX_PANES);
    }
}
