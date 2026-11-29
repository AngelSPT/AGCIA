//! QA story 32 (ronda 1): sondeos del Dev no cubiertos. Se ejecutan con `-- --nocapture --test-threads=1` y IMPRIMEN el
//! resultado (los hallazgos no son aserciones: documentan el comportamiento observado en `docs/qa/32.md`).
//!   cargo test -p agm-core --test qa32 -- --nocapture --test-threads=1
//! En Windows (cargo.exe) el árbol local usa el vigilante recursivo/por directorio de la story 35; en Linux, el mismo crate.
use agm_core::agf::{self, AgfMonitor, AgfState, STATE_FILE};
use agm_core::monitor::Event;
use agm_core::tree::{spawn_tree_full, HelperPool, Root};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn tmp(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("qa32-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn state_text(phase: &str) -> String {
    format!("**Feature activa:** f\n**Fase:** {phase}\n\n| # | S | Estado |\n|---|---|---|\n| 1 | a | completada |\n")
}

fn wait_phase(rx: &Receiver<Event>, secs: f32) -> Option<(String, u128)> {
    let t = Instant::now();
    while t.elapsed().as_secs_f32() < secs {
        if let Ok(Event::Agf { state, .. }) = rx.recv_timeout(Duration::from_millis(50)) {
            return Some((
                state.and_then(|s: AgfState| s.phase).unwrap_or_default(),
                t.elapsed().as_millis(),
            ));
        }
    }
    None
}

struct Rig {
    _m: AgfMonitor,
    _h: agm_core::tree::TreeHandle,
    rx: Receiver<Event>,
    reads: Arc<AtomicUsize>,
}

fn rig(root: Root, pool: Arc<HelperPool>) -> Rig {
    let (tx, rx) = channel();
    let reads = Arc::new(AtomicUsize::new(0));
    let (r2, root2, pool2) = (reads.clone(), root.clone(), pool.clone());
    let m = AgfMonitor::spawn_with(
        root.clone(),
        Arc::new(move || {
            r2.fetch_add(1, Ordering::SeqCst);
            agf::read(&root2, &pool2)
        }),
        tx,
        Arc::new(|| {}),
    );
    let h = spawn_tree_full(root, pool, Arc::new(|| {}), None, Some(m.on_paths()));
    Rig {
        _m: m,
        _h: h,
        rx,
        reads,
    }
}

fn local(d: &Path) -> (Root, Arc<HelperPool>) {
    (
        Root::Local {
            path: d.to_string_lossy().into(),
        },
        HelperPool::with_spawner(Box::new(|_| unreachable!())),
    )
}

fn edit(d: &Path, phase: &str) {
    std::fs::write(d.join(STATE_FILE), state_text(phase)).unwrap();
}

/// PROJECT-STATE.md en `.gitignore`: ¿llega el evento y se actualiza la insignia?
fn gitignored(d: &Path, root: Root, pool: Arc<HelperPool>, label: &str) {
    std::fs::write(d.join(".gitignore"), "PROJECT-STATE.md\n").unwrap();
    edit(d, "prd");
    let r = rig(root, pool);
    let first = wait_phase(&r.rx, 8.0);
    println!("[{label}] gitignored: lectura inicial = {first:?}");
    std::thread::sleep(Duration::from_millis(1500));
    edit(d, "qa");
    let t = wait_phase(&r.rx, 4.0);
    println!(
        "[{label}] gitignored: tras editar PROJECT-STATE.md (ignorado) -> {t:?}  lecturas={}",
        r.reads.load(Ordering::SeqCst)
    );
    // Control: sin ignorar.
    std::fs::write(d.join(".gitignore"), "otra-cosa\n").unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    edit(d, "implementacion");
    let t = wait_phase(&r.rx, 4.0);
    println!("[{label}] control sin ignorar: -> {t:?}");
}

#[test]
fn qa_gitignore_local() {
    let d = tmp("gi");
    let (root, pool) = local(&d);
    gitignored(
        &d,
        root,
        pool,
        if cfg!(windows) {
            "Local-Windows"
        } else {
            "Local-Linux"
        },
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[cfg(unix)]
#[test]
#[ignore = "requiere target/debug/agm-helper"]
fn qa_gitignore_wsl() {
    let bin = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/debug/agm-helper").to_string();
    let d = tmp("giw");
    let pool = HelperPool::with_spawner(Box::new(move |_| {
        agm_core::helper_client::HelperClient::spawn_isolated(&bin, "qa32")
    }));
    gitignored(
        &d,
        Root::Wsl {
            distro: "X".into(),
            path: d.to_string_lossy().into(),
        },
        pool,
        "WSL-helper",
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// Modo degradado (> 8000 directorios): ¿se relee en bucle? Actividad continua 15 s en la raíz y en un subdirectorio.
#[test]
fn qa_degradado_sin_bucle() {
    let d = tmp("deg");
    for i in 0..90 {
        for j in 0..90 {
            std::fs::create_dir_all(d.join(format!("d{i:02}/s{j:02}"))).unwrap();
        }
    }
    edit(&d, "prd");
    let (root, pool) = local(&d);
    let r = rig(root, pool);
    let first = wait_phase(&r.rx, 10.0);
    println!("[degradado] lectura inicial = {first:?}");
    std::thread::sleep(Duration::from_secs(5)); // el vigilante arranca y degrada
    let base = r.reads.load(Ordering::SeqCst);
    // 1) edición del archivo en modo degradado
    edit(&d, "qa");
    let t = wait_phase(&r.rx, 6.0);
    println!("[degradado] edicion de PROJECT-STATE.md -> {t:?}");
    // 2) actividad continua en la raíz (cambia nombres: `full`) y en un subdirectorio
    let t0 = Instant::now();
    let mut n = 0;
    let before = r.reads.load(Ordering::SeqCst);
    while t0.elapsed() < Duration::from_secs(15) {
        std::fs::write(d.join(format!("raiz-{n}.txt")), "x").unwrap();
        std::fs::write(d.join("d00/s00").join(format!("h-{n}.txt")), "x").unwrap();
        n += 1;
        std::thread::sleep(Duration::from_millis(200));
    }
    let lecturas = r.reads.load(Ordering::SeqCst) - before;
    println!("[degradado] 15 s de actividad continua ({n} ficheros en raiz y subdir): lecturas de PROJECT-STATE.md = {lecturas} (base {base})");
    std::thread::sleep(Duration::from_secs(8));
    let reposo = r.reads.load(Ordering::SeqCst);
    std::thread::sleep(Duration::from_secs(9));
    println!(
        "[degradado] reposo 9 s: lecturas nuevas = {}",
        r.reads.load(Ordering::SeqCst) - reposo
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// Línea base sin degradar: lecturas con actividad continua (debe ser 0: el evento de otro archivo no relee).
#[test]
fn qa_normal_actividad_ajena_no_relee() {
    let d = tmp("nor");
    edit(&d, "prd");
    let (root, pool) = local(&d);
    let r = rig(root, pool);
    let _ = wait_phase(&r.rx, 8.0);
    std::thread::sleep(Duration::from_secs(2));
    let before = r.reads.load(Ordering::SeqCst);
    let t0 = Instant::now();
    let mut n = 0;
    while t0.elapsed() < Duration::from_secs(8) {
        std::fs::write(d.join(format!("a-{n}.txt")), "x").unwrap();
        n += 1;
        std::thread::sleep(Duration::from_millis(100));
    }
    println!(
        "[normal] {n} ficheros ajenos en 8 s: lecturas nuevas = {}",
        r.reads.load(Ordering::SeqCst) - before
    );
    // Ráfaga de ediciones del propio archivo: ¿cuántas lecturas?
    let before = r.reads.load(Ordering::SeqCst);
    for i in 0..50 {
        edit(&d, &format!("fase{}", i % 3));
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_secs(2));
    println!(
        "[normal] 50 ediciones en 1 s: lecturas = {}",
        r.reads.load(Ordering::SeqCst) - before
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// Ronda 2 (D2): PROJECT-STATE.md ignorado: el evento llega, NO aparece en el árbol y NO provoca relistados.
fn ignorado_ronda2(d: &Path, root: Root, pool: Arc<HelperPool>, label: &str) {
    use agm_core::tree::TreeMsg;
    std::fs::write(d.join(".gitignore"), "PROJECT-STATE.md\n").unwrap();
    edit(d, "prd");
    let (tx, rx) = channel();
    let m = AgfMonitor::spawn_with(
        root.clone(),
        Arc::new({
            let (r, p) = (root.clone(), pool.clone());
            move || agf::read(&r, &p)
        }),
        tx,
        Arc::new(|| {}),
    );
    let h = spawn_tree_full(root, pool, Arc::new(|| {}), None, Some(m.on_paths()));
    let _ = wait_phase(&rx, 8.0);
    std::thread::sleep(Duration::from_millis(1500));
    let snaps = |h: &agm_core::tree::TreeHandle| -> (usize, bool) {
        let mut n = 0;
        let mut has = false;
        while let Ok(m) = h.rx.try_recv() {
            if let TreeMsg::Snapshot { entries, .. } = m {
                n += 1;
                has = entries.iter().any(|e| e.name == STATE_FILE);
            }
        }
        (n, has)
    };
    let (n0, has0) = snaps(&h);
    let mut ok = 0;
    for i in 0..5 {
        edit(d, &format!("f{i}"));
        if wait_phase(&rx, 3.0).is_some() {
            ok += 1;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    std::thread::sleep(Duration::from_secs(2));
    let (n1, has1) = snaps(&h);
    println!("[{label}] ronda2 ignorado: snapshots antes={n0} (con PROJECT-STATE={has0}); 5 ediciones -> insignias={ok}/5; snapshots nuevos={n1} (con PROJECT-STATE={has1})");
}

#[test]
fn qa_ronda2_ignorado_local() {
    let d = tmp("r2");
    let (root, pool) = local(&d);
    ignorado_ronda2(
        &d,
        root,
        pool,
        if cfg!(windows) {
            "Local-Windows"
        } else {
            "Local-Linux"
        },
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[cfg(unix)]
#[test]
#[ignore = "requiere target/debug/agm-helper"]
fn qa_ronda2_ignorado_wsl() {
    let bin = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/debug/agm-helper").to_string();
    let d = tmp("r2w");
    let pool = HelperPool::with_spawner(Box::new(move |_| {
        agm_core::helper_client::HelperClient::spawn_isolated(&bin, "qa32")
    }));
    ignorado_ronda2(
        &d,
        Root::Wsl {
            distro: "X".into(),
            path: d.to_string_lossy().into(),
        },
        pool,
        "WSL-helper",
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// Parser: casos adversariales extra (se imprime el resultado).
#[test]
fn qa_parser_extra() {
    use agm_core::agf::parse;
    let casos: Vec<(&str, String)> = vec![
        ("pipe sin escapar en Story", "**Fase:** qa\n| # | Story | Estado |\n|---|---|---|\n| 1 | a | b | completada |\n| 2 | x | pendiente |\n".into()),
        ("tabla previa con Estado (Bloqueos)", "**Fase:** qa\n| Story | Estado |\n|---|---|\n| 9 | abierto |\n\n## Stories\n| # | Story | Estado |\n|---|---|---|\n| 1 | a | completada |\n".into()),
        ("Estado con anotacion", "**Fase:** qa\n| # | Story | Estado |\n|---|---|---|\n| 1 | a | completada (QA ok) |\n| 2 | b | en progreso |\n".into()),
        ("cita blockquote", "> **Fase:** qa\n".into()),
        ("fase con ANSI", "**Fase:** \u{1b}[31mqa\u{1b}[0m\n".into()),
        ("campo repetido", "**Fase:** qa\n**Fase:** prd\n".into()),
        ("negrita anidada", "**Fase:** **qa**\n".into()),
        ("minusculas en campo", "**fase:** qa\n".into()),
        ("300 KiB con tabla al final", format!("**Fase:** qa\n{}\n| # | Story | Estado |\n|---|---|---|\n| 1 | a | completada |\n", "relleno\n".repeat(40000))),
    ];
    for (n, t) in casos {
        let r = parse(&t);
        println!(
            "[parser] {n}: {:?}",
            r.as_ref().map(|s| (
                s.phase.clone(),
                s.feature.clone(),
                s.stories.clone(),
                s.label()
            ))
        );
    }
}
