//! Story 97 (cierre v1.6): cifras de FR-72 y FR-73 sin GUI. Se ejecuta en Windows con `--release --features test-hooks`.
//!   s97_cierre tree <DISTRO> <RUTA_LINUX> [SUBCARPETA] [N]   FR-72 AC2: árbol WSL grande, N eventos aislados (crear/borrar un
//!                                                            fichero en SUBCARPETA); mide, en el «hilo de UI» simulado, el coste de
//!                                                            `TreeModel::set_entries` (rebuild) con el árbol colapsado y con TODO
//!                                                            expandido, y los contadores de relistados/clones/filas.
//!   s97_cierre hist [LINEAS]                                 FR-73 AC4: memoria del historial interno de alacritty (None frente a Some(0)).
//!   s97_cierre lock [MB] [MBps]                                     FR-73 AC5: espera de un «paint» simulado (lock del TermState cada ~6 ms)
//!                                                            mientras el lector avanza MB de texto en trozos de 64 KiB (como un `cat`).
use agm_core::diag::LockOk;
use agm_core::helper_client::HelperClient;
use agm_core::pty::{OnData, OnExit, PtyIo, SharedPty};
use agm_core::session::TermSession;
use agm_core::term::{Listener, TermState};
use agm_core::tree::{counters, spawn_tree, HelperPool, Root, TreeHandle, TreeModel, TreeMsg};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn pct(v: &mut [f64], p: f64) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((v.len() - 1) as f64 * p).round() as usize]
}

fn touch_rm(distro: &str, create: bool, f: &str) {
    if create {
        wsl(distro, &["touch", f]);
    } else {
        wsl(distro, &["rm", "-f", f]);
    }
}

fn wsl(distro: &str, args: &[&str]) {
    let st = Command::new("wsl.exe")
        .args(["-d", distro, "--exec"])
        .args(args)
        .status()
        .unwrap();
    assert!(st.success());
}

/// Espera el siguiente `Snapshot` de refresco; devuelve las entradas y `since_event_ms`, o `None` si no llega en `t`.
fn next_refresh(
    h: &TreeHandle,
    t: Duration,
) -> Option<(std::sync::Arc<[agm_proto::TreeEntry]>, f64, f64)> {
    let dl = Instant::now() + t;
    loop {
        let left = dl.saturating_duration_since(Instant::now());
        match h.rx.recv_timeout(left) {
            Ok(TreeMsg::Snapshot {
                entries,
                ms,
                refresh: true,
                since_event_ms,
            }) => return Some((entries, ms, since_event_ms)),
            Ok(TreeMsg::Error(e)) => panic!("{e}"),
            Ok(_) => {}
            Err(_) => return None,
        }
    }
}

fn tree(a: &[String]) {
    let (distro, path) = (a[0].clone(), a[1].clone());
    let sub = a.get(2).cloned().unwrap_or_default();
    let n: usize = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(10);
    let pool = match std::env::var("AGM_HELPER_BIN") {
        // Helper AISLADO (nunca el hook.sock del usuario): en Windows se lanza por `wsl.exe` con un XDG_RUNTIME_DIR propio.
        Ok(bin) => HelperPool::with_spawner(Box::new(move |d| {
            if cfg!(windows) {
                HelperClient::spawn_with(
                    "wsl.exe",
                    &[
                        "-d",
                        d,
                        "--exec",
                        "env",
                        "XDG_RUNTIME_DIR=/tmp/agm-d97-xdg",
                        "AGM_NO_CLAUDE_VERSION=1",
                        &bin,
                        "--stdio",
                    ],
                    "s97",
                )
            } else {
                HelperClient::spawn_isolated(&bin, "s97")
            }
        })),
        Err(_) => HelperPool::wsl(),
    };
    let root = Root::Wsl {
        distro: distro.clone(),
        path: path.clone(),
    };
    let h = spawn_tree(root, pool.clone(), Arc::new(|| {}));
    let first = loop {
        match h
            .rx
            .recv_timeout(Duration::from_secs(60))
            .expect("sin snapshot")
        {
            TreeMsg::Snapshot { entries, ms, .. } => break (entries, ms),
            TreeMsg::Error(e) => panic!("{e}"),
            _ => {}
        }
    };
    println!(
        "arbol inicial: {} entradas, listado {:.1} ms",
        first.0.len(),
        first.1
    );
    let mut model = TreeModel::default();
    let t = Instant::now();
    model.set_entries(first.0.clone());
    println!(
        "set_entries inicial (colapsado): {:.2} ms, filas {}",
        t.elapsed().as_secs_f64() * 1e3,
        model.rows().len()
    );
    // Expande TODAS las carpetas del primer nivel y subniveles (peor caso: ~todas las entradas son filas).
    let dirs: Vec<String> = {
        let mut st: Vec<&str> = Vec::new();
        let mut v = Vec::new();
        for e in first.0.iter() {
            st.truncate(e.depth as usize);
            st.push(&e.name);
            if e.is_dir {
                v.push(st.join("/"));
            }
        }
        v
    };
    for d in &dirs {
        model.set_expanded(d, true);
    }
    println!(
        "todo expandido: {} carpetas, {} filas",
        dirs.len(),
        model.rows().len()
    );
    let target = if sub.is_empty() {
        path.clone()
    } else {
        format!("{path}/{sub}")
    };
    let (mut ui_ms, mut ui_ms_col, mut since, mut list_ms) = (vec![], vec![], vec![], vec![]);
    let (mut relists, mut clones, mut rows) = (0usize, 0usize, 0usize);
    for i in 0..n * 2 {
        let create = i % 2 == 0;
        let f = format!("{target}/agm-s97-{}.tmp", std::process::id());
        let (r0, c0, b0) = (
            counters::relist_calls(&path),
            counters::snapshot_clones(),
            counters::rows_built(),
        );
        touch_rm(&distro, create, &f);
        let mut got = 0;
        while let Some((entries, ms, se)) = next_refresh(
            &h,
            Duration::from_millis(if got == 0 { 5000 } else { 1200 }),
        ) {
            got += 1;
            let t = Instant::now();
            model.set_entries(entries);
            let u = t.elapsed().as_secs_f64() * 1e3;
            ui_ms.push(u);
            since.push(se);
            list_ms.push(ms);
        }
        assert!(got > 0, "sin refresco tras el evento {i}");
        relists += counters::relist_calls(&path) - r0;
        clones += counters::snapshot_clones() - c0;
        rows += counters::rows_built() - b0;
        // misma medición con el árbol colapsado (lo que ve el usuario por defecto)
        std::thread::sleep(Duration::from_millis(300));
    }
    // colapsado: colapsa todo y repite eventos
    for d in dirs.iter().rev() {
        model.set_expanded(d, false);
    }
    for i in 0..n * 2 {
        let create = i % 2 == 0;
        let f = format!("{target}/agm-s97-{}.tmp", std::process::id());
        touch_rm(&distro, create, &f);
        let mut got = 0;
        while let Some((entries, _, _)) = next_refresh(
            &h,
            Duration::from_millis(if got == 0 { 5000 } else { 1200 }),
        ) {
            got += 1;
            let t = Instant::now();
            model.set_entries(entries);
            ui_ms_col.push(t.elapsed().as_secs_f64() * 1e3);
        }
        assert!(got > 0);
        std::thread::sleep(Duration::from_millis(300));
    }
    println!("eventos expandido: n={} (snapshots)", ui_ms.len());
    println!(
        "  set_entries en el hilo de UI (todo expandido, {} filas): p50 {:.2} ms, p95 {:.2} ms, max {:.2} ms",
        model.rows().len().max(first.0.len()),
        pct(&mut ui_ms.clone(), 0.5),
        pct(&mut ui_ms.clone(), 0.95),
        ui_ms.iter().cloned().fold(0., f64::max)
    );
    println!(
        "  set_entries colapsado (n={}): p50 {:.2} ms, p95 {:.2} ms, max {:.2} ms",
        ui_ms_col.len(),
        pct(&mut ui_ms_col.clone(), 0.5),
        pct(&mut ui_ms_col.clone(), 0.95),
        ui_ms_col.iter().cloned().fold(0., f64::max)
    );
    println!(
        "  evento -> snapshot (since_event_ms): p50 {:.1} ms, p95 {:.1} ms; relistado del hilo del arbol: p50 {:.1} ms",
        pct(&mut since.clone(), 0.5),
        pct(&mut since.clone(), 0.95),
        pct(&mut list_ms.clone(), 0.5)
    );
    println!(
        "  contadores en {} eventos (relist_calls={relists}, snapshot_clones={clones}, rows_built={rows})",
        n * 2
    );
    println!("helpers lanzados: {}", pool.spawned());
}

struct NullPty;
impl PtyIo for NullPty {
    fn write(&self, _: &[u8]) {}
    fn resize(&self, _: u16, _: u16) {}
    fn close(&self) {}
    fn exit_code(&self) -> Option<i64> {
        None
    }
}

fn lock(a: &[String]) {
    let mb: usize = a.first().and_then(|s| s.parse().ok()).unwrap_or(100);
    // MB/s del lector (0 = sin pausa: prueba de estres, ~20x mas rapido que la PTY real; el `cat` de NFR-5 entrega 7-9 MB/s).
    let rate: f64 = a.get(1).and_then(|s| s.parse().ok()).unwrap_or(9.0);
    let slot: Arc<Mutex<Option<OnData>>> = Arc::new(Mutex::new(None));
    let s2 = slot.clone();
    let sess = TermSession::open_with(
        200,
        50,
        Some(0),
        Arc::new(|| {}),
        Box::new(move |on_data: OnData, _: OnExit| {
            *s2.lock().unwrap() = Some(on_data);
            Ok(Arc::new(NullPty) as SharedPty)
        }),
    )
    .unwrap();
    let mut on_data = slot.lock().unwrap().take().unwrap();
    let term = sess.term.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let st2 = stop.clone();
    // «paint» simulado: toma el lock ~cada 6,9 ms (144 fps) y lo retiene lo que tarda leer la rejilla (se mide la ESPERA).
    let painter = std::thread::spawn(move || {
        let mut waits = Vec::new();
        while !st2.load(Ordering::Relaxed) {
            let t = Instant::now();
            let g = term.lock_ok();
            waits.push(t.elapsed().as_secs_f64() * 1e3);
            let _ = g.screen_text().len();
            drop(g);
            std::thread::sleep(Duration::from_micros(6900));
        }
        waits
    });
    // 74 MB de base64 en líneas de 76 columnas (como /tmp/agm100m.txt), repetido hasta `mb` MB.
    let mut line = Vec::with_capacity(78);
    let mut seed = 12345u64;
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut block = Vec::with_capacity(1 << 20);
    while block.len() < (1 << 20) {
        line.clear();
        for _ in 0..76 {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            line.push(alphabet[(seed >> 58) as usize]);
        }
        line.extend_from_slice(b"\r\n");
        block.extend_from_slice(&line);
    }
    let total = mb << 20;
    let t0 = Instant::now();
    let mut sent = 0usize;
    while sent < total {
        for c in block.chunks(64 * 1024) {
            on_data(c);
            sent += c.len();
            if rate > 0.0 {
                let due = t0 + Duration::from_secs_f64(sent as f64 / (rate * 1048576.0));
                if let Some(d) = due.checked_duration_since(Instant::now()) {
                    std::thread::sleep(d);
                }
            }
        }
    }
    let dt = t0.elapsed().as_secs_f64();
    stop.store(true, Ordering::Relaxed);
    let waits = painter.join().unwrap();
    let hold = sess.take_max_lock_hold_ns() as f64 / 1e6;
    println!(
        "lector: {} MB en {:.2} s ({:.1} MB/s; objetivo {} MB/s, 0 = sin pausa) en trozos de 64 KiB (advance en trozos de 16 KiB)",
        sent >> 20,
        dt,
        (sent >> 20) as f64 / dt,
        rate
    );
    println!(
        "espera del paint por el lock: n={} p50 {:.3} ms, p99 {:.3} ms, p99.9 {:.3} ms, max {:.3} ms; retencion maxima del lector por trozo {:.3} ms",
        waits.len(),
        pct(&mut waits.clone(), 0.5),
        pct(&mut waits.clone(), 0.99),
        pct(&mut waits.clone(), 0.999),
        waits.iter().cloned().fold(0., f64::max),
        hold
    );
}

/// Memoria privada del proceso en MB (Windows: PrivateUsage; Linux: RSS).
#[cfg(windows)]
fn private_mb() -> f64 {
    #[repr(C)]
    struct Pmc {
        cb: u32,
        page_faults: u32,
        peak_ws: usize,
        ws: usize,
        a: usize,
        b: usize,
        c: usize,
        d: usize,
        pagefile: usize,
        peak_pagefile: usize,
        private: usize,
    }
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(h: isize, p: *mut Pmc, cb: u32) -> i32;
    }
    let mut m: Pmc = unsafe { std::mem::zeroed() };
    m.cb = std::mem::size_of::<Pmc>() as u32;
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut m, m.cb) };
    m.private as f64 / 1048576.0
}
#[cfg(not(windows))]
fn private_mb() -> f64 {
    let s = std::fs::read_to_string("/proc/self/statm").unwrap_or_default();
    let pages: f64 = s
        .split_whitespace()
        .nth(1)
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.0);
    pages * 4096.0 / 1048576.0
}

/// FR-73 AC4 (P8): coste de memoria del historial interno de alacritty al desplazar la pantalla PRINCIPAL (sin pantalla alterna).
/// `None` = historial por defecto (v1.5, 10 000 lineas); `Some(0)` = con tmux (v1.6). Se alimenta `N` lineas y se mide la memoria privada.
fn hist(a: &[String]) {
    let n: usize = a.first().and_then(|s| s.parse().ok()).unwrap_or(40000);
    let (cols, rows) = (200u16, 50u16);
    let mut line = vec![b'x'; cols as usize - 2];
    line.extend_from_slice(b"\r\n");
    for (name, h) in [
        ("v1.5 (historial por defecto)", None),
        ("v1.6 con tmux (historial 0)", Some(0usize)),
    ] {
        let base = private_mb();
        let mut t = TermState::with_history(cols, rows, Listener::default(), h);
        let m0 = private_mb();
        for i in 0..n {
            // texto variado para que no sea una fila vacia reutilizable
            line[0] = b'a' + (i % 26) as u8;
            t.advance(&line);
        }
        let m1 = private_mb();
        println!(
            "{name}: {n} lineas de {cols} columnas: memoria privada {base:.1} -> {m0:.1} (rejilla vacia) -> {m1:.1} MB; crecimiento por las lineas {:.1} MB",
            m1 - m0
        );
        drop(t);
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.first().map(|s| s.as_str()) {
        Some("tree") => tree(&a[1..]),
        Some("lock") => lock(&a[1..]),
        Some("hist") => hist(&a[1..]),
        _ => {
            eprintln!(
                "uso: s97_cierre tree <DISTRO> <RUTA> [SUB] [N] | lock [MB] [MB/s] | hist [LINEAS]"
            )
        }
    }
}
