//! Orden único del árbol de archivos (FR-33, S66, architecture §9.5): carpetas antes que archivos, nombres sin distinguir
//! mayúsculas y desempate por bytes. Lo aplican el helper (WSL), el listado local (Windows), los refrescos incrementales
//! y, defensivamente, el hilo del árbol tras `TreeDone` (un helper antiguo no obliga a reinstalar).
use agm_proto::TreeEntry;
use std::cmp::Ordering;

/// Comparador de hermanos: carpeta < archivo; luego nombre en minúsculas (Unicode, sin asignar); luego bytes (`A` < `a`).
pub fn cmp_entry(a_dir: bool, a_name: &str, b_dir: bool, b_name: &str) -> Ordering {
    b_dir
        .cmp(&a_dir)
        .then_with(|| {
            a_name
                .chars()
                .flat_map(char::to_lowercase)
                .cmp(b_name.chars().flat_map(char::to_lowercase))
        })
        .then_with(|| a_name.as_bytes().cmp(b_name.as_bytes()))
}

fn cmp_te(a: &TreeEntry, b: &TreeEntry) -> Ordering {
    cmp_entry(a.is_dir, &a.name, b.is_dir, &b.name)
}

/// ¿Ya está en orden? Una pasada con la última entrada vista a cada profundidad (hermanos consecutivos de un mismo padre).
fn is_ordered(entries: &[TreeEntry]) -> bool {
    let mut last: Vec<Option<usize>> = Vec::new();
    for (i, e) in entries.iter().enumerate() {
        let d = e.depth as usize;
        last.truncate(d + 1);
        last.resize(d + 1, None);
        if let Some(p) = last[d] {
            if cmp_te(&entries[p], e) == Ordering::Greater {
                return false;
            }
        }
        last[d] = Some(i);
    }
    true
}

/// Ordena `entries` (DFS plano: cada carpeta seguida de sus descendientes) con [`cmp_entry`] entre hermanos, conservando
/// la jerarquía. Idempotente; no-op (una pasada) si ya está ordenada.
pub fn order(entries: &mut Vec<TreeEntry>) {
    if is_ordered(entries) {
        return;
    }
    let mut idx = Vec::with_capacity(entries.len());
    order_range(entries, 0, entries.len(), &mut idx);
    let mut old: Vec<Option<TreeEntry>> = std::mem::take(entries).into_iter().map(Some).collect();
    entries.extend(
        idx.into_iter()
            .map(|i| old[i].take().expect("índice repetido")),
    );
}

/// Agrega a `out` los índices de `[start, end)` ordenados: los hermanos son las entradas de la profundidad mínima del tramo.
fn order_range(e: &[TreeEntry], start: usize, end: usize, out: &mut Vec<usize>) {
    if start >= end {
        return;
    }
    let base = e[start..end].iter().map(|x| x.depth).min().unwrap_or(0);
    // grupos [cabeza, fin de su subárbol)
    let mut groups: Vec<(usize, usize)> = Vec::new();
    let mut i = start;
    while i < end {
        let mut j = i + 1;
        while j < end && e[j].depth > base {
            j += 1;
        }
        groups.push((i, j));
        i = j;
    }
    groups.sort_by(|a, b| cmp_te(&e[a.0], &e[b.0]));
    for (h, fin) in groups {
        out.push(h);
        order_range(e, h + 1, fin, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn te(d: u16, dir: bool, n: &str) -> TreeEntry {
        TreeEntry {
            is_dir: dir,
            depth: d,
            name: n.into(),
        }
    }

    #[test]
    fn ejemplo_del_prd() {
        let mut v = vec![
            te(0, false, "b.txt"),
            te(0, true, "A"),
            te(0, false, "a.rs"),
            te(0, true, "B"),
            te(0, true, ".git"),
            te(0, true, "z"),
        ];
        order(&mut v);
        let n: Vec<&str> = v.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(n, [".git", "A", "B", "z", "a.rs", "b.txt"]);
    }

    #[test]
    fn ñ_espacios_y_desempate_binario() {
        let mut v = vec![
            te(0, false, "b"),
            te(0, false, "a"),
            te(0, false, "A"),
            te(0, false, "ñ"),
            te(0, false, "Ñ"),
            te(0, false, "a b"),
            te(0, false, "n"),
        ];
        order(&mut v);
        let n: Vec<&str> = v.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(n, ["A", "a", "a b", "b", "n", "Ñ", "ñ"]);
    }

    #[test]
    fn conserva_la_jerarquia() {
        let mut v = vec![
            te(0, true, "z"),
            te(1, false, "y"),
            te(1, true, "B"),
            te(2, false, "q"),
            te(0, true, "a"),
            te(1, false, "k"),
        ];
        order(&mut v);
        let n: Vec<(u16, &str)> = v.iter().map(|e| (e.depth, e.name.as_str())).collect();
        assert_eq!(
            n,
            [(0, "a"), (1, "k"), (0, "z"), (1, "B"), (2, "q"), (1, "y")]
        );
        let w = v.clone();
        order(&mut v);
        assert_eq!(v, w, "idempotente");
    }

    #[test]
    fn cmp_antisimetrico_y_transitivo() {
        let nombres = [
            "", "a", "A", "b", "B", "ñ", "Ñ", ".git", "z.rs", "Z.rs", "a b",
        ];
        let mut all = Vec::new();
        for d in [false, true] {
            for n in nombres {
                all.push((d, n));
            }
        }
        for &a in &all {
            for &b in &all {
                let ab = cmp_entry(a.0, a.1, b.0, b.1);
                assert_eq!(ab, cmp_entry(b.0, b.1, a.0, a.1).reverse(), "{a:?} {b:?}");
                for &c in &all {
                    if ab != Ordering::Greater && cmp_entry(b.0, b.1, c.0, c.1) != Ordering::Greater
                    {
                        assert_ne!(
                            cmp_entry(a.0, a.1, c.0, c.1),
                            Ordering::Greater,
                            "{a:?} {b:?} {c:?}"
                        );
                    }
                }
            }
        }
    }
}
