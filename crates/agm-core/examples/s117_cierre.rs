//! Story 117 (cierre v1.7): cifras sin GUI. Ejecutar con `--release`.
//!   s117_cierre filter [N_CARPETAS]   AC de FR-89: coste por pulsación de `TreeModel::set_filter` (filtro + reconstrucción de
//!                                     filas) con ~50 000 entradas (500 carpetas x 99 archivos), y de `TreeFilter::keep` solo.
//!                                     Imprime una línea JSON con p50/p95/máx de cada pulsación (n = 40 por texto, alternando
//!                                     con otro texto para que cada intento reconstruya de verdad).
use agm_core::tree::TreeModel;
use agm_core::treefilter::{PatternSet, TreeFilter};
use agm_proto::TreeEntry;
use std::sync::Arc;
use std::time::Instant;

fn pct(v: &mut [f64], p: f64) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((v.len() - 1) as f64 * p).round() as usize]
}

fn ent(depth: u16, is_dir: bool, name: &str, ignored: bool) -> TreeEntry {
    TreeEntry {
        is_dir,
        depth,
        name: name.into(),
        ignored,
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.get(1).map(String::as_str) != Some("filter") {
        eprintln!("uso: s117_cierre filter [N_CARPETAS]");
        std::process::exit(2);
    }
    let dirs: usize = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(500);
    let mut v = Vec::with_capacity(dirs * 100 + 8);
    for d in 0..dirs {
        v.push(ent(0, true, &format!("carpeta{d}"), d % 7 == 0));
        for f in 0..99 {
            let n = if f % 11 == 0 {
                format!("Tabla_{d}_{f}.rs")
            } else {
                format!("archivo_{d}_{f}.txt")
            };
            v.push(ent(1, false, &n, d % 7 == 0));
        }
    }
    let pats = Arc::new(PatternSet::new(
        &["*.log", "node_modules", "target", "build/", "src/gen"]
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>(),
    ));
    let mk = |q: &str| TreeFilter::new(q, true, pats.clone());
    let mut m = TreeModel::default();
    m.set_entries(v.clone());
    let mut out = Vec::new();
    for typed in ["t", "ta", "tab", "tabl", "tabla", "tabl", "tab"] {
        let (mut full, mut keep) = (Vec::new(), Vec::new());
        for k in 0..40 {
            m.set_filter(mk(if k % 2 == 0 { "zz" } else { "qq" }));
            std::thread::sleep(std::time::Duration::from_millis(15));
            let t = Instant::now();
            assert!(m.set_filter(mk(typed)));
            full.push(t.elapsed().as_secs_f64() * 1000.0);
            let f = mk(typed);
            let t = Instant::now();
            let kp = f.keep(&v);
            keep.push(t.elapsed().as_secs_f64() * 1000.0);
            assert!(kp.keep.iter().any(|x| *x));
        }
        out.push(format!(
            "{{\"typed\":\"{typed}\",\"set_filter_p50\":{:.2},\"set_filter_p95\":{:.2},\"set_filter_max\":{:.2},\"keep_p50\":{:.2},\"keep_p95\":{:.2},\"filas\":{}}}",
            pct(&mut full.clone(), 0.5),
            pct(&mut full.clone(), 0.95),
            full.iter().cloned().fold(0., f64::max),
            pct(&mut keep.clone(), 0.5),
            pct(&mut keep, 0.95),
            m.rows().len()
        ));
    }
    println!(
        "{{\"entradas\":{},\"n_por_texto\":40,\"pulsaciones\":[{}]}}",
        v.len(),
        out.join(",")
    );
}
