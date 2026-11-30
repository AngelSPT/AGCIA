//! ListTree: recorrido con `ignore` (respeta .gitignore, excluye `.git`), orden carpetas primero y sin mayúsculas (agm_tree::order), DFS.
use crate::{send, send_error, Out};
use agm_proto::*;

/// Llama a `f(profundidad, es_dir, ignorado, nombre)` por entrada (profundidad 0 = hijos directos).
/// `max_depth` (story 88): `Some(1)` = solo los hijos directos de `path`.
/// `show_ignored` (story 113): lista también lo ignorado y lo marca (`ignorado`); sin él nada viene marcado.
pub fn walk_tree(
    path: &str,
    hidden: bool,
    max_depth: Option<u32>,
    show_ignored: bool,
    mut f: impl FnMut(u16, bool, bool, &str),
) -> u64 {
    // FR-33: el listado ya viene ordenado con el comparador único (carpetas primero, sin mayúsculas).
    let v = agm_tree::list_entries(path, hidden, max_depth.map(|d| d as usize), show_ignored);
    for e in &v {
        f(e.depth, e.is_dir, e.ignored, &e.name);
    }
    v.len() as u64
}

pub fn list_tree(out: &Out, id: u32, req: ListTreeReq) {
    if !std::path::Path::new(&req.path).is_dir() {
        return send_error(
            out,
            id,
            format!("ruta inexistente o no es un directorio: {}", req.path),
        );
    }
    let t0 = std::time::Instant::now();
    let batch = req.batch.max(1) as usize;
    let mut buf = Vec::with_capacity(128 * 1024);
    let mut in_batch = 0usize;
    let n = walk_tree(
        &req.path,
        req.hidden,
        req.max_depth,
        req.show_ignored == Some(true),
        |d, dir, ign, name| {
            push_entry_ign(&mut buf, d, dir, ign, name);
            in_batch += 1;
            if in_batch >= batch {
                send(out, TREE_BATCH, id, &buf);
                buf.clear();
                in_batch = 0;
            }
        },
    );
    if !buf.is_empty() {
        send(out, TREE_BATCH, id, &buf);
    }
    let done = TreeDone {
        count: n,
        ms: t0.elapsed().as_secs_f64() * 1000.,
    };
    send(out, TREE_DONE, id, &serde_json::to_vec(&done).unwrap());
}

pub fn cli_list(args: &[String]) {
    let reps: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(10);
    for _ in 0..reps {
        let t0 = std::time::Instant::now();
        let n = walk_tree(&args[0], true, None, false, |_, _, _, _| {});
        println!(
            "{} entradas {:.3} ms",
            n,
            t0.elapsed().as_secs_f64() * 1000.
        );
    }
}
