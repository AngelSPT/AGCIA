//! Pruebas de QA story 35: rename de directorios, directorios nuevos, .gitignore, .git/HEAD|index y modo degradado.
//! Corren en Linux (inotify) y Windows (ReadDirectoryChangesW). Prefijo de carpetas temporales: qa35.
use agm_tree::watch::{TreeWatcher, WatchEvent, MAX_DIRS};
use std::fs;
use std::path::Path;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn tmp() -> tempfile::TempDir {
    tempfile::Builder::new().prefix("qa35").tempdir().unwrap()
}
fn start(p: &Path, max: usize) -> (TreeWatcher, Receiver<WatchEvent>, Receiver<String>) {
    let (tx, rx) = channel();
    let (wtx, wrx) = channel();
    let tx = Mutex::new(tx);
    let wtx = Mutex::new(wtx);
    let w = TreeWatcher::start(
        p,
        max,
        Arc::new(move |e| drop(tx.lock().unwrap().send(e))),
        Arc::new(move |s| drop(wtx.lock().unwrap().send(s))),
    )
    .unwrap();
    (w, rx, wrx)
}
fn wait(rx: &Receiver<WatchEvent>, secs: u64, mut f: impl FnMut(&WatchEvent) -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(secs);
    loop {
        match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok(e) if f(&e) => return true,
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) | Err(_) => return false,
        }
    }
}
fn quiet(rx: &Receiver<WatchEvent>, ms: u64) -> Vec<WatchEvent> {
    let mut v = vec![];
    while let Ok(e) = rx.recv_timeout(Duration::from_millis(ms)) {
        v.push(e);
    }
    v
}
fn sees(rx: &Receiver<WatchEvent>, name: &str) -> bool {
    wait(rx, 5, |e| e.paths.iter().any(|q| q.ends_with(name)))
}

#[test]
fn qa_rename_de_directorio_no_deja_dirs_sin_vigilar() {
    let d = tmp();
    let p = d.path();
    fs::create_dir_all(p.join("a/sub/deep")).unwrap();
    fs::write(p.join("a/sub/f.txt"), "").unwrap();
    let (w, rx, _) = start(p, MAX_DIRS);
    assert_eq!(w.watched(), 4);
    quiet(&rx, 150);
    fs::rename(p.join("a"), p.join("b"))
        .expect("rename a->b (en Windows puede fallar si el watch bloquea)");
    std::thread::sleep(Duration::from_millis(800));
    quiet(&rx, 200);
    println!("QA watched tras a->b = {}", w.watched());
    fs::write(p.join("b/n1.txt"), "").unwrap();
    assert!(sees(&rx, "n1.txt"), "b/ sin vigilar");
    fs::write(p.join("b/sub/n2.txt"), "").unwrap();
    assert!(sees(&rx, "n2.txt"), "b/sub sin vigilar");
    fs::write(p.join("b/sub/deep/n3.txt"), "").unwrap();
    assert!(sees(&rx, "n3.txt"), "b/sub/deep sin vigilar");
    assert_eq!(w.watched(), 4, "conjunto vigilado tras rename");
    fs::rename(p.join("b/sub"), p.join("b/sub2")).unwrap();
    std::thread::sleep(Duration::from_millis(800));
    quiet(&rx, 200);
    fs::write(p.join("b/sub2/deep/n4.txt"), "").unwrap();
    assert!(sees(&rx, "n4.txt"), "sub2/deep sin vigilar");
    fs::rename(p.join("b"), p.join("a")).unwrap();
    std::thread::sleep(Duration::from_millis(800));
    quiet(&rx, 200);
    fs::create_dir(p.join("b")).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    quiet(&rx, 200);
    fs::write(p.join("a/sub2/n5.txt"), "").unwrap();
    assert!(sees(&rx, "n5.txt"));
    fs::write(p.join("b/n6.txt"), "").unwrap();
    assert!(sees(&rx, "n6.txt"));
    println!("QA watched final = {}", w.watched());
}

#[test]
fn qa_rename_rapido_encadenado() {
    let d = tmp();
    let p = d.path();
    fs::create_dir_all(p.join("x/y")).unwrap();
    let (w, rx, _) = start(p, MAX_DIRS);
    quiet(&rx, 150);
    for i in 0..5 {
        let (a, b) = if i % 2 == 0 { ("x", "z") } else { ("z", "x") };
        fs::rename(p.join(a), p.join(b)).unwrap();
    }
    std::thread::sleep(Duration::from_secs(1));
    quiet(&rx, 300);
    // tras 5 renames (impar) el directorio se llama z
    fs::write(p.join("z/y/fin.txt"), "").unwrap();
    assert!(sees(&rx, "fin.txt"), "tras 5 renames");
    assert_eq!(w.watched(), 3);
}

#[test]
fn qa_directorio_nuevo_profundo_y_borrado() {
    let d = tmp();
    let p = d.path();
    let (w, rx, _) = start(p, MAX_DIRS);
    fs::create_dir_all(p.join("n/m/o/q")).unwrap();
    fs::write(p.join("n/m/o/q/z.txt"), "").unwrap();
    assert!(sees(&rx, "z.txt"));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(w.watched(), 5);
    fs::write(p.join("n/m/o/q/z2.txt"), "").unwrap();
    assert!(sees(&rx, "z2.txt"));
    fs::remove_dir_all(p.join("n")).unwrap();
    assert!(wait(&rx, 5, |e| e.kind == "remove"));
    std::thread::sleep(Duration::from_millis(800));
    println!("QA watched tras borrar n = {}", w.watched());
    assert_eq!(w.watched(), 1);
    fs::create_dir_all(p.join("n/m")).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    fs::write(p.join("n/m/again.txt"), "").unwrap();
    assert!(sees(&rx, "again.txt"));
}

#[test]
fn qa_gitignore_crear_modificar_borrar() {
    let d = tmp();
    let p = d.path();
    fs::create_dir_all(p.join("gen/inner")).unwrap();
    fs::create_dir_all(p.join("src")).unwrap();
    let (w, rx, _) = start(p, MAX_DIRS);
    assert_eq!(w.watched(), 4);
    fs::write(p.join(".gitignore"), "gen/\n").unwrap();
    assert!(
        wait(&rx, 5, |e| e.rules),
        "evento rules al crear .gitignore"
    );
    std::thread::sleep(Duration::from_millis(600));
    quiet(&rx, 200);
    println!("QA watched tras crear .gitignore(gen/) = {}", w.watched());
    assert_eq!(w.watched(), 2, "gen y gen/inner dejan de vigilarse");
    {
        use std::io::Write;
        let mut f = fs::OpenOptions::new()
            .append(true)
            .open(p.join(".gitignore"))
            .unwrap();
        writeln!(f, "src/").unwrap();
    }
    assert!(wait(&rx, 5, |e| e.rules), "evento rules al anexar");
    std::thread::sleep(Duration::from_millis(600));
    quiet(&rx, 200);
    assert_eq!(w.watched(), 1);
    fs::remove_file(p.join(".gitignore")).unwrap();
    assert!(wait(&rx, 5, |e| e.rules), "evento rules al borrar");
    std::thread::sleep(Duration::from_millis(800));
    quiet(&rx, 200);
    println!("QA watched tras borrar .gitignore = {}", w.watched());
    assert_eq!(w.watched(), 4);
    fs::write(p.join("gen/inner/k.txt"), "").unwrap();
    assert!(sees(&rx, "k.txt"));
    fs::write(p.join("src/.gitignore"), "*.log\n").unwrap();
    assert!(wait(&rx, 5, |e| e.rules));
}

fn git(p: &Path, args: &[&str]) -> bool {
    std::process::Command::new("git")
        .current_dir(p)
        .args(["-c", "user.name=q", "-c", "user.email=q@q"])
        .args(args)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[test]
fn qa_git_meta_no_entra_en_bucle() {
    let d = tmp();
    let p = d.path();
    if !git(p, &["init", "-q"]) {
        eprintln!("sin git: se omite");
        return;
    }
    fs::write(p.join("a.txt"), "1").unwrap();
    let (w, rx, _) = start(p, MAX_DIRS);
    println!("QA watched con .git = {}", w.watched());
    quiet(&rx, 300);
    assert!(git(p, &["add", "a.txt"]));
    assert!(git(p, &["commit", "-qm", "m"]));
    let ev = quiet(&rx, 800);
    let meta: Vec<_> = ev
        .iter()
        .filter(|e| e.paths.iter().any(|q| agm_tree::watch::is_git_meta(q)))
        .collect();
    println!(
        "QA commit: {} eventos, {} sobre HEAD/index",
        ev.len(),
        meta.len()
    );
    for e in &ev {
        println!("   {} {:?}", e.kind, e.paths);
    }
    assert!(!meta.is_empty(), "commit debe verse en .git/HEAD|index");
    assert!(quiet(&rx, 1500).is_empty(), "sin actividad no hay eventos");
    for _ in 0..5 {
        let _ = std::process::Command::new("git")
            .current_dir(p)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .args(["-c", "core.fsmonitor=false", "status", "--porcelain=v2"])
            .output();
    }
    let ev = quiet(&rx, 1000);
    println!("QA tras 5 git status: {} eventos", ev.len());
    assert!(
        ev.is_empty(),
        "git status con OPTIONAL_LOCKS=0 genera eventos: {ev:?}"
    );
    fs::write(p.join("b.txt"), "2").unwrap();
    assert!(git(p, &["add", "b.txt"]));
    let ev = quiet(&rx, 800);
    let nogit: Vec<_> = ev
        .iter()
        .filter(|e| {
            e.paths
                .iter()
                .any(|q| q.components().any(|c| c.as_os_str() == "objects"))
        })
        .collect();
    assert!(nogit.is_empty());
}

#[test]
fn qa_degradado_sondeo() {
    let d = tmp();
    let p = d.path();
    for i in 0..6 {
        fs::create_dir_all(p.join(format!("d{i}/sub"))).unwrap();
    }
    let (w, rx, wrx) = start(p, 5);
    assert!(w.degraded());
    println!("QA aviso: {:?}", wrx.recv_timeout(Duration::from_secs(1)));
    assert!(wrx.try_recv().is_err(), "un solo aviso");
    std::thread::sleep(Duration::from_millis(3600));
    quiet(&rx, 100);
    fs::write(p.join("d3/a.txt"), "").unwrap();
    let t = Instant::now();
    assert!(wait(&rx, 8, |e| e.kind == "full"), "sondeo no vio d3/a.txt");
    println!("QA latencia sondeo d3/a.txt = {:?}", t.elapsed());
    std::thread::sleep(Duration::from_millis(3600));
    quiet(&rx, 100);
    fs::write(p.join("d3/sub/b.txt"), "").unwrap();
    let seen = wait(&rx, 7, |e| e.kind == "full");
    println!("QA fichero a profundidad 2 en modo degradado visto = {seen}");
    fs::write(p.join("raiz.txt"), "").unwrap();
    assert!(sees(&rx, "raiz.txt"));
    let end = Instant::now() + Duration::from_secs(10);
    let mut i = 0;
    while Instant::now() < end {
        fs::write(p.join(format!("d1/c{i}.txt")), "").unwrap();
        i += 1;
        std::thread::sleep(Duration::from_millis(100));
    }
    let fulls = quiet(&rx, 100).iter().filter(|e| e.kind == "full").count();
    println!("QA full en 10 s de actividad continua = {fulls}");
}

#[test]
fn qa_degradado_sale_al_bajar_de_tope() {
    let d = tmp();
    let p = d.path();
    for i in 0..6 {
        fs::create_dir_all(p.join(format!("d{i}"))).unwrap();
    }
    let (w, rx, _) = start(p, 5);
    assert!(w.degraded());
    for i in 1..6 {
        fs::remove_dir_all(p.join(format!("d{i}"))).unwrap();
    }
    std::thread::sleep(Duration::from_secs(4));
    quiet(&rx, 100);
    println!(
        "QA tras bajar de tope: degraded={} watched={}",
        w.degraded(),
        w.watched()
    );
    fs::write(p.join(".gitignore"), "zz\n").unwrap();
    std::thread::sleep(Duration::from_secs(1));
    println!(
        "QA tras tocar .gitignore: degraded={} watched={}",
        w.degraded(),
        w.watched()
    );
}

/// Sonda: que renombres de directorio permite el SO con watches por directorio (nuestro vigilante) y con un watch
/// recursivo en la raiz (el comportamiento anterior a la story 35).
#[test]
fn qa_sonda_rename_bloqueado() {
    use notify::{RecursiveMode, Watcher};
    // A) con TreeWatcher
    let d = tmp();
    let p = d.path();
    fs::create_dir_all(p.join("hoja")).unwrap();
    fs::create_dir_all(p.join("padre/hijo")).unwrap();
    let (_w, _rx, _) = start(p, MAX_DIRS);
    std::thread::sleep(Duration::from_millis(300));
    println!(
        "QA TreeWatcher: rename hoja (sin subdirs)   = {:?}",
        fs::rename(p.join("hoja"), p.join("hoja2")).map_err(|e| e.to_string())
    );
    println!(
        "QA TreeWatcher: rename padre (con subdir)    = {:?}",
        fs::rename(p.join("padre"), p.join("padre2")).map_err(|e| e.to_string())
    );
    println!(
        "QA TreeWatcher: rename padre/hijo            = {:?}",
        fs::rename(p.join("padre/hijo"), p.join("padre/hijo2")).map_err(|e| e.to_string())
    );
    println!(
        "QA TreeWatcher: remove_dir_all padre         = {:?}",
        fs::remove_dir_all(p.join("padre")).map_err(|e| e.to_string())
    );
    drop(_w);
    // B) notify recursivo en la raiz (antes)
    let d = tmp();
    let p = d.path();
    fs::create_dir_all(p.join("hoja")).unwrap();
    fs::create_dir_all(p.join("padre/hijo")).unwrap();
    let mut w = notify::recommended_watcher(|_r: notify::Result<notify::Event>| {}).unwrap();
    w.watch(p, RecursiveMode::Recursive).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    println!(
        "QA recursivo:   rename hoja                  = {:?}",
        fs::rename(p.join("hoja"), p.join("hoja2")).map_err(|e| e.to_string())
    );
    println!(
        "QA recursivo:   rename padre (con subdir)    = {:?}",
        fs::rename(p.join("padre"), p.join("padre2")).map_err(|e| e.to_string())
    );
    println!(
        "QA recursivo:   remove_dir_all padre2        = {:?}",
        fs::remove_dir_all(p.join("padre2")).map_err(|e| e.to_string())
    );
}

/// Directorio hoja (sin subdirectorios): en Windows el rename SI esta permitido; el vigilante debe seguir al nuevo nombre.
#[test]
fn qa_rename_de_directorio_hoja_sigue_vigilado() {
    let d = tmp();
    let p = d.path();
    fs::create_dir_all(p.join("h")).unwrap();
    let (w, rx, _) = start(p, MAX_DIRS);
    quiet(&rx, 150);
    for (a, b) in [("h", "h2"), ("h2", "h"), ("h", "h3")] {
        fs::rename(p.join(a), p.join(b)).unwrap();
        std::thread::sleep(Duration::from_millis(700));
        quiet(&rx, 200);
        let f = format!("{b}/f.txt");
        fs::write(p.join(&f), "").unwrap();
        assert!(sees(&rx, "f.txt"), "{b} sin vigilar tras rename desde {a}");
        fs::remove_file(p.join(&f)).unwrap();
        quiet(&rx, 200);
        assert_eq!(w.watched(), 2, "tras {a}->{b}");
    }
}
