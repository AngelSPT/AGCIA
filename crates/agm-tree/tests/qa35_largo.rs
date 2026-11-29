//! QA 35 ronda 2 (solo Windows, ~3,5 min, `--ignored`): rafaga continua de 130 s en una carpeta ignorada mientras se
//! crean ficheros cada 50 ms en una carpeta no ignorada. Mide: oscilacion recursivo<->por directorio, eventos
//! perdidos en las transiciones, handles colgados y que al volver al recursivo se pueda renombrar un directorio.
#![cfg(windows)]
use agm_tree::watch::{TreeWatcher, WatchEvent, MAX_DIRS};
use std::collections::HashSet;
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn handles() -> u32 {
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn GetProcessHandleCount(h: isize, n: *mut u32) -> i32;
    }
    let mut n = 0u32;
    unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut n) };
    n
}

fn start(p: &std::path::Path) -> (TreeWatcher, Receiver<WatchEvent>) {
    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    let w = TreeWatcher::start(
        p,
        MAX_DIRS,
        Arc::new(move |e| drop(tx.lock().unwrap().send(e))),
        Arc::new(|_| {}),
    )
    .unwrap();
    (w, rx)
}

fn names(e: &WatchEvent, set: &mut HashSet<String>) {
    for q in &e.paths {
        if let Some(n) = q.file_name().and_then(|n| n.to_str()) {
            set.insert(n.to_string());
        }
    }
}

#[test]
#[ignore]
fn qa_largo_oscilacion_y_perdidas() {
    let d = tempfile::Builder::new().prefix("qa35").tempdir().unwrap();
    let p = d.path().to_path_buf();
    fs::write(p.join(".gitignore"), "node_modules/\n").unwrap();
    fs::create_dir_all(p.join("node_modules/a")).unwrap();
    fs::create_dir_all(p.join("src/sub")).unwrap();
    let h0 = handles();
    let (w, rx) = start(&p);
    let stop = Arc::new(AtomicBool::new(false));
    let (s1, p1) = (stop.clone(), p.clone());
    let burst = std::thread::spawn(move || {
        let mut i = 0u32;
        while !s1.load(Ordering::Relaxed) {
            let _ = fs::write(
                p1.join("node_modules/a").join(format!("f{}", i % 3000)),
                "x",
            );
            i += 1;
            if i.is_multiple_of(4) {
                std::thread::sleep(Duration::from_millis(8));
            }
        }
    });
    let (s2, p2) = (stop.clone(), p.clone());
    let writer = std::thread::spawn(move || {
        let mut n = 0u32;
        while !s2.load(Ordering::Relaxed) {
            fs::write(p2.join("src/sub").join(format!("u{n}.txt")), "").unwrap();
            n += 1;
            std::thread::sleep(Duration::from_millis(50));
        }
        n
    });
    let t0 = Instant::now();
    let mut seen = HashSet::new();
    let (mut last, mut trans, mut maxh) = (w.perdir(), 0, h0);
    let mut modes = vec![(0.0f64, last)];
    while t0.elapsed() < Duration::from_secs(130) {
        while let Ok(e) = rx.recv_timeout(Duration::from_millis(40)) {
            names(&e, &mut seen);
        }
        let m = w.perdir();
        if m != last {
            trans += 1;
            last = m;
            modes.push((t0.elapsed().as_secs_f64(), m));
        }
        maxh = maxh.max(handles());
    }
    stop.store(true, Ordering::Relaxed);
    let total = writer.join().unwrap();
    burst.join().unwrap();
    std::thread::sleep(Duration::from_secs(1));
    while let Ok(e) = rx.try_recv() {
        names(&e, &mut seen);
    }
    let missing: Vec<u32> = (0..total)
        .filter(|n| !seen.contains(&format!("u{n}.txt")))
        .collect();
    println!("QA largo: transiciones={trans} modos(t,perdir)={modes:?}");
    println!(
        "QA largo: ficheros creados={total} perdidos={} (primeros: {:?})",
        missing.len(),
        &missing[..missing.len().min(10)]
    );
    println!(
        "QA largo: handles inicio={h0} max={maxh} fin_burst={}",
        handles()
    );
    let t = Instant::now();
    while w.perdir() && t.elapsed() < Duration::from_secs(70) {
        std::thread::sleep(Duration::from_millis(500));
    }
    println!(
        "QA largo: tras la rafaga perdir={} (espera {:?}); handles={}",
        w.perdir(),
        t.elapsed(),
        handles()
    );
    assert!(!w.perdir());
    fs::rename(p.join("src"), p.join("src2")).expect("rename con hijos en recursivo tras oscilar");
    let t = Instant::now();
    loop {
        match fs::rename(p.join("src2"), p.join("src")) {
            Ok(_) => break,
            Err(e) if t.elapsed() < Duration::from_secs(20) => {
                println!(
                    "QA largo: rename de vuelta denegado a {:?}: {e}",
                    t.elapsed()
                );
                std::thread::sleep(Duration::from_millis(500));
            }
            Err(e) => panic!("rename de vuelta: {e}"),
        }
    }
    println!(
        "QA largo: rename de vuelta ok a {:?}; perdir={}",
        t.elapsed(),
        w.perdir()
    );
    while rx.recv_timeout(Duration::from_millis(500)).is_ok() {}
    fs::write(p.join("src/sub/fin.txt"), "").unwrap();
    let mut s2 = HashSet::new();
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end && !s2.contains("fin.txt") {
        if let Ok(e) = rx.recv_timeout(Duration::from_millis(200)) {
            names(&e, &mut s2);
        }
    }
    assert!(s2.contains("fin.txt"));
    drop(w);
    std::thread::sleep(Duration::from_millis(500));
    println!(
        "QA largo: handles tras soltar el vigilante = {} (inicio {h0})",
        handles()
    );
}

/// Tras volver al recursivo (perdir() == false), ¿se puede renombrar enseguida? Mide cuanto tarda en permitirse.
#[test]
#[ignore]
fn qa_rename_tras_volver_a_recursivo() {
    let d = tempfile::Builder::new().prefix("qa35").tempdir().unwrap();
    let p = d.path().to_path_buf();
    fs::write(p.join(".gitignore"), "node_modules/\n").unwrap();
    fs::create_dir_all(p.join("node_modules/a")).unwrap();
    fs::create_dir_all(p.join("src/sub")).unwrap();
    let (w, _rx) = start(&p);
    for i in 0..1500 {
        fs::write(p.join("node_modules/a").join(format!("f{i}")), "x").unwrap();
    }
    let t = Instant::now();
    while !w.perdir() && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(w.perdir());
    // en modo por directorio el rename de src (con hijos) esta denegado: hueco documentado
    println!(
        "QA rename en perdir = {:?}",
        fs::rename(p.join("src"), p.join("src2")).map_err(|e| e.to_string())
    );
    let t = Instant::now();
    while w.perdir() && t.elapsed() < Duration::from_secs(90) {
        std::thread::sleep(Duration::from_millis(100));
    }
    println!("QA volvio a recursivo tras {:?}", t.elapsed());
    let t = Instant::now();
    loop {
        match fs::rename(p.join("src"), p.join("src2")) {
            Ok(_) => {
                println!(
                    "QA rename permitido {:?} despues de perdir()==false",
                    t.elapsed()
                );
                break;
            }
            Err(e) if t.elapsed() < Duration::from_secs(10) => {
                println!("QA rename aun denegado a {:?}: {e}", t.elapsed());
                std::thread::sleep(Duration::from_millis(250));
            }
            Err(e) => panic!("rename nunca permitido: {e}"),
        }
    }
    let t = Instant::now();
    for (a, b) in [("src2", "src"), ("src", "src3"), ("src3", "src")] {
        let r = fs::rename(p.join(a), p.join(b));
        println!(
            "QA rename {a}->{b} tras la vuelta a recursivo = {:?} ({:?})",
            r.map_err(|e| e.to_string()),
            t.elapsed()
        );
        std::thread::sleep(Duration::from_millis(300));
    }
    println!("QA handles={} perdir={}", handles(), w.perdir());
}
