//! Benchmark de ráfaga del árbol de Windows en proceso (story 35, criterio PRD < 5 % de un núcleo).
//! Uso: tree_burst <RAIZ> <FICHEROS> <SEGUNDOS> [SALIDA.json] [ETIQUETA]
//! Crea en RAIZ un `.gitignore` (node_modules/, target/), `src/` y `node_modules/pkg/`; un proceso hijo escribe
//! FICHEROS ficheros en la carpeta ignorada repartidos en SEGUNDOS, mientras el proceso medido mantiene el árbol
//! (`spawn_tree` Local) y cada ~0,7 s crea/borra un fichero en `src/` midiendo la latencia hasta el snapshot.
//! Mide la CPU (usuario+núcleo) del proceso medido, no la del generador.
use agm_core::tree::{spawn_tree_with, HelperPool, Root, TreeHandle, TreeMsg};
use agm_proto::TreeEntry;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(windows)]
fn cpu_seconds() -> f64 {
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn GetProcessTimes(h: isize, c: *mut u64, e: *mut u64, k: *mut u64, u: *mut u64) -> i32;
    }
    let (mut c, mut e, mut k, mut u) = (0u64, 0u64, 0u64, 0u64);
    unsafe { GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u) };
    (k + u) as f64 / 1e7
}
#[cfg(not(windows))]
fn cpu_seconds() -> f64 {
    let s = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let f: Vec<&str> = s
        .rsplit(')')
        .next()
        .unwrap_or("")
        .split_whitespace()
        .collect();
    let p = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.);
    (p(11) + p(12)) / 100.
}

fn gen(dir: &Path, n: usize, secs: f64) {
    let t0 = Instant::now();
    for i in 0..n {
        let _ = std::fs::write(dir.join(format!("f{i}.js")), "x");
        let due = Duration::from_secs_f64(secs * (i + 1) as f64 / n as f64);
        if let Some(w) = due.checked_sub(t0.elapsed()) {
            std::thread::sleep(w);
        }
    }
}

fn pct(v: &mut [f64], p: f64) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    if v.is_empty() {
        return 0.;
    }
    let k = (v.len() - 1) as f64 * p;
    let (lo, hi) = (k.floor() as usize, k.ceil() as usize);
    v[lo] + (v[hi] - v[lo]) * (k - lo as f64)
}

fn wait_snapshot(
    h: &TreeHandle,
    snaps: &mut usize,
    pred: impl Fn(&[TreeEntry]) -> bool,
) -> Option<Instant> {
    let end = Instant::now() + Duration::from_secs(5);
    while let Some(d) = end.checked_duration_since(Instant::now()) {
        if let Ok(TreeMsg::Snapshot { entries, .. }) = h.rx.recv_timeout(d) {
            *snaps += 1;
            if pred(&entries) {
                return Some(Instant::now());
            }
        }
    }
    None
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a[0] == "gen" {
        gen(
            Path::new(&a[1]),
            a[2].parse().unwrap(),
            a[3].parse().unwrap(),
        );
        return;
    }
    let root = PathBuf::from(&a[0]);
    let (n, secs): (usize, f64) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
    std::fs::write(root.join(".gitignore"), "node_modules/\ntarget/\n").unwrap();
    std::fs::write(root.join("src/main.rs"), "").unwrap();
    let on_fs_n = Arc::new(AtomicUsize::new(0));
    let c = on_fs_n.clone();
    let pool = HelperPool::with_spawner(Box::new(|_| unreachable!()));
    let h = spawn_tree_with(
        Root::Local {
            path: root.to_string_lossy().into_owned(),
        },
        pool,
        Arc::new(|| {}),
        Some(Arc::new(move || {
            c.fetch_add(1, Ordering::Relaxed);
        })),
    );
    let mut snaps = 0usize;
    wait_snapshot(&h, &mut snaps, |_| true).expect("sin snapshot inicial");
    std::thread::sleep(Duration::from_secs(1));
    let (cpu0, t0) = (cpu_seconds(), Instant::now());
    let me = std::env::current_exe().unwrap();
    let mut child = std::process::Command::new(me)
        .args([
            "gen",
            root.join("node_modules/pkg").to_str().unwrap(),
            &n.to_string(),
            &secs.to_string(),
        ])
        .spawn()
        .unwrap();
    let snaps0 = snaps;
    let mut lat = vec![];
    let mut i = 0;
    while child.try_wait().unwrap().is_none() {
        std::thread::sleep(Duration::from_millis(700));
        let name = format!("probe{i}.rs");
        let p = root.join("src").join(&name);
        let t = Instant::now();
        std::fs::write(&p, "").unwrap();
        if let Some(e) = wait_snapshot(&h, &mut snaps, |es| es.iter().any(|x| x.name == name)) {
            lat.push((e - t).as_secs_f64() * 1000.);
        }
        let t = Instant::now();
        std::fs::remove_file(&p).unwrap();
        if let Some(e) = wait_snapshot(&h, &mut snaps, |es| !es.iter().any(|x| x.name == name)) {
            lat.push((e - t).as_secs_f64() * 1000.);
        }
        i += 1;
    }
    let (cpu1, wall) = (cpu_seconds(), t0.elapsed().as_secs_f64());
    let cpu = cpu1 - cpu0;
    let label = a.get(4).cloned().unwrap_or_else(|| "run".into());
    let mut l2 = lat.clone();
    let json = format!(
        "{{\"scenario\":\"tree-burst-ignored\",\"label\":\"{label}\",\"os\":\"{}\",\"files\":{n},\"burst_s\":{secs},\"wall_s\":{wall:.2},\"cpu_s\":{cpu:.3},\"cpu_pct_of_core\":{:.2},\"snapshots_during_burst\":{},\"on_fs_calls\":{},\"latency_samples\":{},\"latency_ms_p50\":{:.1},\"latency_ms_max\":{:.1},\"latency_ms\":{:?}}}",
        std::env::consts::OS,
        cpu / wall * 100.,
        snaps - snaps0,
        on_fs_n.load(Ordering::Relaxed),
        lat.len(),
        pct(&mut l2, 0.5),
        pct(&mut l2, 1.0),
        lat.iter().map(|x| (x * 10.).round() / 10.).collect::<Vec<_>>()
    );
    println!("{json}");
    if let Some(out) = a.get(3).filter(|s| !s.is_empty()) {
        std::fs::write(out, &json).unwrap();
    }
    let _ = std::fs::remove_dir_all(&root);
}
