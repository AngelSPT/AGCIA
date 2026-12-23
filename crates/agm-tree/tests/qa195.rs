//! La vista completa sigue las ramas que Git ignora sin vigilar repositorios
//! anidados ni otros directorios referenciados por enlaces.
use agm_tree::watch::{TreeWatcher, WatchEvent, MAX_DIRS};
use std::fs;
use std::path::Path;
use std::sync::{
    mpsc::{channel, Receiver},
    Arc,
};
use std::time::{Duration, Instant};

fn start(root: &Path, max: usize) -> (TreeWatcher, Receiver<WatchEvent>) {
    let (tx, rx) = channel();
    let w = TreeWatcher::start_with(
        root,
        max,
        true,
        Arc::new(move |e| drop(tx.send(e))),
        Arc::new(|_| {}),
    )
    .unwrap();
    (w, rx)
}

fn expect(rx: &Receiver<WatchEvent>, path: &str, kind: &str) {
    let end = Instant::now() + Duration::from_secs(5);
    while let Ok(e) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
        if e.kind == kind && e.paths.iter().any(|p| p.ends_with(path)) {
            assert!(!e.git_only);
            return;
        }
    }
    panic!("No llegó {kind} para {path}");
}

#[test]
fn cambios_en_carpetas_ignoradas_antes_y_despues_de_renombrar() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    fs::write(
        p.join(".gitignore"),
        "salidas/\nevaluacion/fotos/\nPROJECT-STATE.md\n",
    )
    .unwrap();
    fs::create_dir_all(p.join("salidas/retrato")).unwrap();
    let (w, rx) = start(p, MAX_DIRS);
    assert_eq!(w.watched(), 3);
    fs::write(p.join("salidas/retrato/uno.jpg"), "").unwrap();
    expect(&rx, "salidas/retrato/uno.jpg", "create");
    fs::write(p.join("PROJECT-STATE.md"), "").unwrap();
    expect(&rx, "PROJECT-STATE.md", "create");

    fs::create_dir_all(p.join("evaluacion/fotos/lote")).unwrap();
    fs::write(p.join("evaluacion/fotos/lote/base.jpg"), "").unwrap();
    expect(&rx, "evaluacion/fotos/lote/base.jpg", "create");
    fs::rename(
        p.join("evaluacion/fotos/lote"),
        p.join("evaluacion/fotos/fin"),
    )
    .unwrap();
    expect(&rx, "evaluacion/fotos/fin", "rename");
    fs::write(p.join("evaluacion/fotos/fin/dos.jpg"), "").unwrap();
    expect(&rx, "evaluacion/fotos/fin/dos.jpg", "create");
    fs::remove_file(p.join("evaluacion/fotos/fin/dos.jpg")).unwrap();
    expect(&rx, "evaluacion/fotos/fin/dos.jpg", "remove");

    fs::write(p.join(".gitignore"), "evaluacion/\nsalidas/\n").unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    while !rx
        .recv_timeout(end.saturating_duration_since(Instant::now()))
        .unwrap()
        .rules
    {}
    fs::write(p.join("evaluacion/fotos/fin/tres.jpg"), "").unwrap();
    expect(&rx, "evaluacion/fotos/fin/tres.jpg", "create");
}

#[test]
fn se_aplica_el_tope_a_todas_las_carpetas_visibles() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    fs::write(p.join(".gitignore"), "salidas/\n").unwrap();
    fs::create_dir_all(p.join("salidas/lote/sub")).unwrap();
    let (w, _) = start(p, 3);
    assert!(w.degraded());
    assert_eq!(w.watched(), 1);
}

#[cfg(unix)]
#[test]
fn una_alta_no_vigila_enlaces_ni_directorios_git_anidados() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("proyecto");
    let ext = dir.path().join("exterior");
    fs::create_dir(&p).unwrap();
    fs::create_dir(&ext).unwrap();
    let (w, rx) = start(&p, MAX_DIRS);
    symlink(&ext, p.join("externo")).unwrap();
    expect(&rx, "externo", "create");
    let incoming = dir.path().join("entrante");
    fs::create_dir_all(incoming.join(".git/objects")).unwrap();
    fs::write(incoming.join("fin.txt"), "").unwrap();
    // El evento de fin.txt llega tras procesar el alta completa, incluido el enlace previo.
    fs::rename(incoming, p.join("un_repo")).unwrap();
    expect(&rx, "un_repo/fin.txt", "create");
    assert_eq!(w.watched(), 2);
    fs::write(ext.join("fuera"), "").unwrap();
    fs::write(p.join("un_repo/.git/objects/oculto"), "").unwrap();
    fs::write(p.join("un_repo/listo"), "").unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let e = rx
            .recv_timeout(end.saturating_duration_since(Instant::now()))
            .unwrap();
        assert!(!e
            .paths
            .iter()
            .any(|q| q.ends_with("fuera") || q.ends_with("oculto")));
        if e.paths.iter().any(|q| q.ends_with("listo")) {
            break;
        }
    }
}
