//! Mide el árbol (story 13): listado inicial y refresco tras crear/borrar un fichero.
//! Uso: tree_bench wsl <DISTRO> <RUTA_LINUX> [BIN_HELPER]   (sin BIN_HELPER usa `wsl.exe`; desde Windows)
//!      tree_bench local <RUTA>                              (carpeta de Windows en proceso)
use agm_core::helper_client::HelperClient;
use agm_core::tree::{spawn_tree, HelperPool, Root, TreeHandle, TreeMsg};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn snapshot(h: &TreeHandle, refresh: bool) -> (usize, f64, f64) {
    loop {
        match h.rx.recv_timeout(Duration::from_secs(10)) {
            Ok(TreeMsg::Snapshot {
                entries,
                ms,
                refresh: r,
                since_event_ms,
            }) if r == refresh => return (entries.len(), ms, since_event_ms),
            Ok(TreeMsg::Error(e)) => panic!("{e}"),
            Ok(_) => {}
            Err(e) => panic!("sin snapshot: {e}"),
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let t0 = Instant::now();
    let (root, pool, mk): (Root, Arc<HelperPool>, Box<dyn Fn(&str, bool)>) = match a[0].as_str() {
        "wsl" => {
            let (distro, path) = (a[1].clone(), a[2].clone());
            let pool = match a.get(3).cloned() {
                Some(bin) => HelperPool::with_spawner(Box::new(move |_| {
                    HelperClient::spawn_isolated(&bin, "bench")
                })),
                None => HelperPool::wsl(),
            };
            let d2 = distro.clone();
            let mk = Box::new(move |p: &str, create: bool| {
                let args: Vec<&str> = if create {
                    vec!["touch", p]
                } else {
                    vec!["rm", "-f", p]
                };
                if std::env::consts::OS == "windows" {
                    let st = Command::new("wsl.exe")
                        .args(["-d", &d2, "--exec"])
                        .args(&args)
                        .status()
                        .unwrap();
                    assert!(st.success());
                } else {
                    let st = Command::new(args[0]).args(&args[1..]).status().unwrap();
                    assert!(st.success());
                }
            });
            (Root::Wsl { distro, path }, pool, mk)
        }
        _ => {
            let mk = Box::new(|p: &str, create: bool| {
                if create {
                    std::fs::write(p, "").unwrap()
                } else {
                    std::fs::remove_file(p).unwrap()
                }
            });
            (
                Root::Local { path: a[1].clone() },
                HelperPool::with_spawner(Box::new(|_| unreachable!())),
                mk,
            )
        }
    };
    let h = spawn_tree(root.clone(), pool.clone(), Arc::new(|| {}));
    let (n, ms, _) = snapshot(&h, false);
    println!("arbol inicial: {n} entradas, listado {ms:.1} ms, hasta snapshot {:.1} ms (incluye lanzar helper)", t0.elapsed().as_secs_f64() * 1000.);
    let mut samples = vec![];
    for i in 0..5 {
        std::thread::sleep(Duration::from_millis(500));
        let sub = std::env::var("BENCH_SUB").unwrap_or_default();
        let name = root.join(&format!(
            "{sub}{}agm-bench-{}-{i}.tmp",
            if sub.is_empty() { "" } else { "/" },
            std::process::id()
        ));
        let t = Instant::now();
        mk(&name, true);
        let c = t.elapsed().as_secs_f64() * 1000.;
        let (_, ls, _) = snapshot(&h, true);
        let create = t.elapsed().as_secs_f64() * 1000.;
        std::thread::sleep(Duration::from_millis(500));
        let t = Instant::now();
        mk(&name, false);
        let r = t.elapsed().as_secs_f64() * 1000.;
        let _ = snapshot(&h, true);
        let remove = t.elapsed().as_secs_f64() * 1000.;
        println!("  #{i}: crear -> refresco {create:.0} ms (orden {c:.0} + resto {:.0}; relistado {ls:.0}); borrar -> refresco {remove:.0} ms (orden {r:.0} + resto {:.0})", create - c, remove - r);
        samples.push((create - c).max(remove - r));
    }
    println!(
        "peor refresco tras terminar la orden: {:.0} ms",
        samples.iter().cloned().fold(0., f64::max)
    );
    println!("helpers lanzados: {}", pool.spawned());
}
