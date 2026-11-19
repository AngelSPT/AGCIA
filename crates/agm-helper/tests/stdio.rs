//! Tests de integración del helper por stdio (protocolo v1).
use agm_proto::*;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

struct H {
    child: Child,
    w: ChildStdin,
    rx: Receiver<Frame>,
}
fn spawn() -> H {
    let mut child = Command::new(env!("CARGO_BIN_EXE_agm-helper")).arg("--stdio").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let w = child.stdin.take().unwrap();
    let mut r: ChildStdout = child.stdout.take().unwrap();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        while let Ok(Some(f)) = Frame::read_from(&mut r) {
            if tx.send(f).is_err() {
                break;
            }
        }
    });
    H { child, w, rx }
}
impl Drop for H {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl H {
    fn send(&mut self, f: Frame) {
        f.write_to(&mut self.w).unwrap();
    }
    fn tree(&mut self, path: &str) -> (Vec<TreeEntry>, TreeDone) {
        self.send(Frame::json(LIST_TREE, 9, &ListTreeReq { path: path.into(), hidden: true, batch: 4000 }));
        let mut v = vec![];
        loop {
            match Msg::from_frame(&self.rx.recv_timeout(Duration::from_secs(20)).unwrap()) {
                Msg::TreeBatch { entries, .. } => v.extend(entries),
                Msg::TreeDone { done, .. } => return (v, done),
                _ => {}
            }
        }
    }
    fn inotify_watches(&self) -> usize {
        let dir = format!("/proc/{}/fd", self.child.id());
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            if std::fs::read_link(e.path()).is_ok_and(|l| l.to_string_lossy().contains("inotify")) {
                let info = std::fs::read_to_string(format!("/proc/{}/fdinfo/{}", self.child.id(), e.file_name().to_string_lossy())).unwrap();
                return info.lines().filter(|l| l.starts_with("inotify wd:")).count();
            }
        }
        0
    }
}

fn fixture() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    for dir in ["src/sub", "node_modules/a/b", "target/debug", ".git/objects"] {
        std::fs::create_dir_all(p.join(dir)).unwrap();
    }
    for f in ["src/main.rs", "src/sub/x.rs", "node_modules/a/b/i.js", "target/debug/o", ".git/HEAD", ".hidden", "README.md"] {
        std::fs::write(p.join(f), "x").unwrap();
    }
    std::fs::write(p.join(".gitignore"), "node_modules/\ntarget/\n").unwrap();
    d
}

#[test]
fn hello_responde_con_proto_1() {
    let mut h = spawn();
    h.send(Frame::json(HELLO, 0, &Hello { proto: 1, app: "test".into() }));
    let f = h.rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(f.ty, HELLO_OK);
    match Msg::from_frame(&f) {
        Msg::HelloOk(ok) => assert_eq!(ok.proto, PROTO_VERSION),
        m => panic!("{m:?}"),
    }
}

#[test]
fn tipo_desconocido_no_rompe_el_helper() {
    let mut h = spawn();
    h.send(Frame::new(0x7F, 1, vec![1, 2, 3]));
    h.send(Frame::json(HELLO, 0, &Hello { proto: 1, app: "t".into() }));
    assert_eq!(h.rx.recv_timeout(Duration::from_secs(5)).unwrap().ty, HELLO_OK);
}

#[test]
fn list_tree_respeta_gitignore_y_excluye_git() {
    let d = fixture();
    let mut h = spawn();
    let (e, done) = h.tree(d.path().to_str().unwrap());
    let names: Vec<&str> = e.iter().map(|x| x.name.as_str()).collect();
    for ok in ["src", "main.rs", "x.rs", "README.md", ".hidden", ".gitignore"] {
        assert!(names.contains(&ok), "falta {ok}: {names:?}");
    }
    for bad in ["node_modules", "target", ".git", "HEAD", "i.js"] {
        assert!(!names.contains(&bad), "sobra {bad}: {names:?}");
    }
    assert_eq!(done.count as usize, e.len());
    let src = e.iter().find(|x| x.name == "src").unwrap();
    assert!(src.is_dir && src.depth == 0);
    assert_eq!(e.iter().find(|x| x.name == "x.rs").unwrap().depth, 2);
}

#[test]
fn watch_evento_menor_1s_y_solo_dirs_no_ignorados() {
    let d = fixture();
    let mut h = spawn();
    h.send(Frame::json(WATCH, 5, &WatchReq { path: d.path().to_str().unwrap().into() }));
    std::thread::sleep(Duration::from_millis(300));
    // Dirs no ignorados: raíz, src, src/sub = 3 (no node_modules/{a,b}, target/debug, .git/*).
    assert_eq!(h.inotify_watches(), 3);
    let f = d.path().join("src/sub/nuevo.txt");
    let t0 = Instant::now();
    std::fs::write(&f, "x").unwrap();
    let mut got = false;
    while t0.elapsed() < Duration::from_secs(1) {
        if let Ok(fr) = h.rx.recv_timeout(Duration::from_millis(50)) {
            if let Msg::FsEvent { id: 5, event } = Msg::from_frame(&fr) {
                if event.kind == "create" && event.paths.iter().any(|p| p.ends_with("nuevo.txt")) {
                    got = true;
                    eprintln!("evento create en {:?}", t0.elapsed());
                    break;
                }
            }
        }
    }
    assert!(got, "sin evento create < 1 s");
    // Borrado
    let t0 = Instant::now();
    std::fs::remove_file(&f).unwrap();
    let mut got = false;
    while t0.elapsed() < Duration::from_secs(1) {
        if let Ok(fr) = h.rx.recv_timeout(Duration::from_millis(50)) {
            if let Msg::FsEvent { event, .. } = Msg::from_frame(&fr) {
                if event.kind == "remove" {
                    got = true;
                    break;
                }
            }
        }
    }
    assert!(got, "sin evento remove < 1 s");
    // Un directorio nuevo se vigila al vuelo; uno ignorado no.
    std::fs::create_dir(d.path().join("src/nuevo_dir")).unwrap();
    std::fs::create_dir(d.path().join("target/otro")).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(h.inotify_watches(), 4);
}
