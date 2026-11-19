//! Árbol de divisiones de los paneles de una pestaña (story 09, FR-7). Sin UI ni procesos: solo geometría y
//! reglas (dividir, cerrar con reparto del espacio y foco al vecino, mover separadores, foco direccional).
//! El layout vive en memoria: su persistencia es la story 10.

pub type PaneId = u32;

/// Grosor del separador, en píxeles lógicos.
pub const SEP: f32 = 4.0;
/// Tamaño mínimo de un panel a cada lado de un separador, en píxeles lógicos.
pub const MIN_PANE: f32 = 80.0;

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
    Bash,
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
    Split { axis: Axis, ratio: f32, a: Box<Node>, b: Box<Node> },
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

impl Default for Layout {
    fn default() -> Self {
        Self::new()
    }
}

impl Layout {
    /// Un único panel (id 0) con el foco.
    pub fn new() -> Layout {
        Layout { root: Node::Leaf(0), focus: 0, next: 1 }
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

    pub fn is_empty(&self) -> bool {
        false
    }

    /// Divide el panel con foco en `axis`: el nuevo panel queda a la derecha/abajo, mitad y mitad, y toma el foco.
    pub fn split(&mut self, axis: Axis) -> PaneId {
        let new = self.next;
        self.next += 1;
        fn go(n: &mut Node, at: PaneId, axis: Axis, new: PaneId) -> bool {
            match n {
                Node::Leaf(i) if *i == at => {
                    *n = Node::Split { axis, ratio: 0.5, a: Box::new(Node::Leaf(at)), b: Box::new(Node::Leaf(new)) };
                    true
                }
                Node::Leaf(_) => false,
                Node::Split { a, b, .. } => go(a, at, axis, new) || go(b, at, axis, new),
            }
        }
        let done = go(&mut self.root, self.focus, axis, new);
        debug_assert!(done, "el foco siempre es una hoja");
        self.focus = new;
        new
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
            let Node::Split { a, b, .. } = n else { return None };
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
        fn go(n: &Node, r: Rect, path: &mut Vec<bool>, panes: &mut Vec<(PaneId, Rect)>, seps: &mut Vec<Sep>) {
            match n {
                Node::Leaf(i) => panes.push((*i, r)),
                Node::Split { axis, ratio, a, b } => {
                    let (ra, rs, rb) = split_rect(r, *axis, *ratio);
                    seps.push(Sep { path: path.clone(), axis: *axis, rect: rs, parent: r });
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
        go(&self.root, Rect { x: 0., y: 0., w, h }, &mut vec![], &mut panes, &mut seps);
        (panes, seps)
    }

    /// Mueve el separador `path` para que quede centrado en `pos` (coordenada absoluta en el eje de la división,
    /// calculada con `w`x`h`). Respeta `MIN_PANE` a cada lado (si no cabe, 50 %).
    pub fn drag(&mut self, path: &[bool], pos: f32, w: f32, h: f32) -> bool {
        let Some(sep) = self.rects(w, h).1.into_iter().find(|s| s.path == path) else { return false };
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
                Dir::Right => (r.x - (cur.x + cur.w), ov(cur.y, cur.y + cur.h, r.y, r.y + r.h)),
                Dir::Left => (cur.x - (r.x + r.w), ov(cur.y, cur.y + cur.h, r.y, r.y + r.h)),
                Dir::Down => (r.y - (cur.y + cur.h), ov(cur.x, cur.x + cur.w, r.x, r.x + r.w)),
                Dir::Up => (cur.y - (r.y + r.h), ov(cur.x, cur.x + cur.w, r.x, r.x + r.w)),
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
        let Some(sep) = self.rects(w, h).1.into_iter().find(|s| s.path == path) else { return false };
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
    if min >= 0.5 { 0.5 } else { r.clamp(min, 1. - min) }
}

/// Reparte `r` en (a, separador, b). Los píxeles se redondean: a + SEP + b == tamaño exacto.
fn split_rect(r: Rect, axis: Axis, ratio: f32) -> (Rect, Rect, Rect) {
    match axis {
        Axis::Horizontal => {
            let avail = (r.w - SEP).max(0.);
            let wa = (avail * ratio).round();
            let wb = avail - wa;
            (Rect { w: wa, ..r }, Rect { x: r.x + wa, w: SEP, ..r }, Rect { x: r.x + wa + SEP, w: wb, ..r })
        }
        Axis::Vertical => {
            let avail = (r.h - SEP).max(0.);
            let ha = (avail * ratio).round();
            let hb = avail - ha;
            (Rect { h: ha, ..r }, Rect { y: r.y + ha, h: SEP, ..r }, Rect { y: r.y + ha + SEP, h: hb, ..r })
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
        p.iter().map(|x| x.1.w * x.1.h).sum::<f32>() + s.iter().map(|x| x.rect.w * x.rect.h).sum::<f32>()
    }

    #[test]
    fn un_panel_ocupa_todo() {
        let l = Layout::new();
        let (p, s) = l.rects(W, H);
        assert_eq!(p, vec![(0, Rect { x: 0., y: 0., w: W, h: H })]);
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
        assert!((area(&l) - W * H).abs() < 1.0, "paneles + separadores cubren el área");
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
        assert_eq!(l.rects(W, H).0, vec![(1, Rect { x: 0., y: 0., w: W, h: H })]);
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
            l.split(if i % 2 == 0 { Axis::Horizontal } else { Axis::Vertical });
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
}
