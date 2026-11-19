//! agm-helper: multiplexa PTYs Linux sobre stdin/stdout (ruta b del spike).
//! Trama: u8 tipo | u32 LE id | u32 LE len | payload. Ver PROTOCOL.md.
use portable_pty::{native_pty_system, CommandBuilder, MasterPty, PtySize};
use serde::Deserialize;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

const OPEN: u8 = 1;
const INPUT: u8 = 2;
const RESIZE: u8 = 3;
const CLOSE: u8 = 4;
const LIST_TREE: u8 = 5;
const WATCH: u8 = 6;
const UNWATCH: u8 = 7;
const OPENED: u8 = 0x81;
const OUTPUT: u8 = 0x82;
const EXITED: u8 = 0x83;
const TREE_BATCH: u8 = 0x84;
const TREE_DONE: u8 = 0x85;
const FS_EVENT: u8 = 0x86;

#[derive(Deserialize)]
struct OpenReq {
    cols: u16,
    rows: u16,
    cwd: Option<String>,
    argv: Vec<String>,
}
#[derive(Deserialize)]
struct SizeReq {
    cols: u16,
    rows: u16,
}

#[derive(Deserialize)]
struct ListReq {
    path: String,
    #[serde(default = "yes")]
    hidden: bool,
    #[serde(default = "batch_default")]
    batch: usize,
}
fn yes() -> bool {
    true
}
fn batch_default() -> usize {
    4000
}
#[derive(Deserialize)]
struct WatchReq {
    path: String,
}

/// Recorre `path` respetando .gitignore (crate `ignore`), ordenado por nombre, sin `.git`.
/// Llama a `f(profundidad_desde_0, es_dir, nombre)` por entrada; devuelve el número de entradas.
fn walk_tree(path: &str, hidden: bool, mut f: impl FnMut(u16, bool, &str)) -> usize {
    let walker = ignore::WalkBuilder::new(path)
        .hidden(!hidden)
        .git_ignore(true)
        .git_global(false)
        .sort_by_file_name(|a, b| a.cmp(b))
        .filter_entry(|e| e.file_name() != ".git")
        .build();
    let mut n = 0;
    for r in walker {
        let Ok(e) = r else { continue };
        if e.depth() == 0 {
            continue;
        }
        let name = e.file_name().to_string_lossy();
        f((e.depth() - 1) as u16, e.file_type().map_or(false, |t| t.is_dir()), &name);
        n += 1;
    }
    n
}

/// Entrada de TreeBatch: u8 flags (bit0 = dir) | u16 LE profundidad | u16 LE longitud nombre | nombre UTF-8.
fn push_entry(buf: &mut Vec<u8>, depth: u16, is_dir: bool, name: &str) {
    let nb = &name.as_bytes()[..name.len().min(u16::MAX as usize)];
    buf.push(is_dir as u8);
    buf.extend_from_slice(&depth.to_le_bytes());
    buf.extend_from_slice(&(nb.len() as u16).to_le_bytes());
    buf.extend_from_slice(nb);
}

fn list_tree(out: &Out, id: u32, req: ListReq) {
    let t0 = std::time::Instant::now();
    let mut buf = Vec::with_capacity(128 * 1024);
    let mut in_batch = 0usize;
    let n = walk_tree(&req.path, req.hidden, |d, dir, name| {
        push_entry(&mut buf, d, dir, name);
        in_batch += 1;
        if in_batch >= req.batch {
            send(out, TREE_BATCH, id, &buf);
            buf.clear();
            in_batch = 0;
        }
    });
    if !buf.is_empty() {
        send(out, TREE_BATCH, id, &buf);
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.;
    send(out, TREE_DONE, id, format!("{{\"count\":{n},\"ms\":{ms:.3}}}").as_bytes());
}

fn kind_name(k: &notify::EventKind) -> &'static str {
    use notify::EventKind::*;
    match k {
        Create(_) => "create",
        Modify(notify::event::ModifyKind::Name(_)) => "rename",
        Modify(_) => "modify",
        Remove(_) => "remove",
        _ => "other",
    }
}

fn start_watch(out: &Out, id: u32, path: &str) -> Option<notify::RecommendedWatcher> {
    use notify::Watcher;
    let o = out.clone();
    let mut w = notify::recommended_watcher(move |r: notify::Result<notify::Event>| {
        let Ok(ev) = r else { return };
        if matches!(ev.kind, notify::EventKind::Access(_)) {
            return;
        }
        let paths: Vec<String> = ev.paths.iter().map(|p| p.to_string_lossy().into_owned()).filter(|p| !p.contains("/.git/")).collect();
        if paths.is_empty() {
            return;
        }
        send(&o, FS_EVENT, id, serde_json::json!({"kind": kind_name(&ev.kind), "paths": paths}).to_string().as_bytes());
    })
    .ok()?;
    w.watch(std::path::Path::new(path), notify::RecursiveMode::Recursive).ok()?;
    Some(w)
}

/// `agm-helper --list RUTA [reps]`: listado puro (sin transporte); imprime ms por repetición.
fn cli_list(args: &[String]) {
    let path = &args[0];
    let reps: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(10);
    for _ in 0..reps {
        let t0 = std::time::Instant::now();
        let n = walk_tree(path, true, |_, _, _| {});
        println!("{} entradas {:.3} ms", n, t0.elapsed().as_secs_f64() * 1000.);
    }
}

/// `agm-helper --watch-test DIR [reps]`: latencia crear fichero -> evento inotify, dentro del proceso.
fn cli_watch_test(args: &[String]) {
    use notify::Watcher;
    let dir = std::path::PathBuf::from(&args[0]);
    let reps: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(10);
    let (tx, rx) = std::sync::mpsc::channel::<notify::Event>();
    let mut w = notify::recommended_watcher(move |r: notify::Result<notify::Event>| {
        if let Ok(e) = r {
            let _ = tx.send(e);
        }
    })
    .unwrap();
    let t_w = std::time::Instant::now();
    w.watch(&dir, notify::RecursiveMode::Recursive).unwrap();
    println!("watch recursivo registrado en {:.1} ms", t_w.elapsed().as_secs_f64() * 1000.);
    for i in 0..reps {
        let f = dir.join(format!("agm-watch-test-{i}.tmp"));
        while rx.try_recv().is_ok() {}
        let t0 = std::time::Instant::now();
        std::fs::write(&f, b"x").unwrap();
        loop {
            match rx.recv_timeout(std::time::Duration::from_secs(5)) {
                Ok(e) if matches!(e.kind, notify::EventKind::Create(_)) && e.paths.contains(&f) => {
                    println!("evento create en {:.3} ms", t0.elapsed().as_secs_f64() * 1000.);
                    break;
                }
                Ok(_) => continue,
                Err(_) => {
                    println!("timeout");
                    break;
                }
            }
        }
        std::fs::remove_file(&f).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

type Out = Arc<Mutex<std::io::Stdout>>;

fn send(out: &Out, t: u8, id: u32, payload: &[u8]) {
    let mut buf = Vec::with_capacity(9 + payload.len());
    buf.push(t);
    buf.extend_from_slice(&id.to_le_bytes());
    buf.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    buf.extend_from_slice(payload);
    let mut o = out.lock().unwrap();
    if o.write_all(&buf).is_err() || o.flush().is_err() {
        std::process::exit(0); // el cliente se fue
    }
}

struct Session {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    killer: Box<dyn portable_pty::ChildKiller + Send + Sync>,
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    match argv.first().map(|s| s.as_str()) {
        Some("--list") if argv.len() > 1 => return cli_list(&argv[1..]),
        Some("--watch-test") if argv.len() > 1 => return cli_watch_test(&argv[1..]),
        _ => {}
    }
    if !std::env::args().any(|a| a == "--stdio") {
        eprintln!("uso: agm-helper --stdio");
        std::process::exit(2);
    }
    let out: Out = Arc::new(Mutex::new(std::io::stdout()));
    let mut stdin = std::io::BufReader::with_capacity(256 * 1024, std::io::stdin());
    let sessions: Arc<Mutex<HashMap<u32, Session>>> = Default::default();
    let pty = native_pty_system();
    let mut watchers: HashMap<u32, notify::RecommendedWatcher> = HashMap::new();
    let mut hdr = [0u8; 9];
    loop {
        if stdin.read_exact(&mut hdr).is_err() {
            break;
        }
        let t = hdr[0];
        let id = u32::from_le_bytes(hdr[1..5].try_into().unwrap());
        let len = u32::from_le_bytes(hdr[5..9].try_into().unwrap()) as usize;
        let mut p = vec![0u8; len];
        if stdin.read_exact(&mut p).is_err() {
            break;
        }
        match t {
            OPEN => {
                let Ok(req) = serde_json::from_slice::<OpenReq>(&p) else { continue };
                let size = PtySize { rows: req.rows, cols: req.cols, pixel_width: 0, pixel_height: 0 };
                let Ok(pair) = pty.openpty(size) else { continue };
                let mut cmd = if req.argv.is_empty() {
                    CommandBuilder::new_default_prog()
                } else {
                    let mut c = CommandBuilder::new(&req.argv[0]);
                    c.args(&req.argv[1..]);
                    c
                };
                if let Some(cwd) = &req.cwd {
                    cmd.cwd(cwd);
                }
                cmd.env("TERM", "xterm-256color");
                cmd.env("COLORTERM", "truecolor");
                let Ok(mut child) = pair.slave.spawn_command(cmd) else {
                    send(&out, EXITED, id, br#"{"code":127}"#);
                    continue;
                };
                drop(pair.slave);
                let mut reader = pair.master.try_clone_reader().unwrap();
                let writer = pair.master.take_writer().unwrap();
                let killer = child.clone_killer();
                sessions.lock().unwrap().insert(id, Session { master: pair.master, writer, killer });
                send(&out, OPENED, id, b"");
                let out2 = out.clone();
                let sess2 = sessions.clone();
                std::thread::spawn(move || {
                    let mut buf = vec![0u8; 256 * 1024];
                    loop {
                        match reader.read(&mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => send(&out2, OUTPUT, id, &buf[..n]),
                        }
                    }
                    let code = child.wait().map(|s| s.exit_code() as i64).unwrap_or(-1);
                    sess2.lock().unwrap().remove(&id);
                    send(&out2, EXITED, id, format!("{{\"code\":{code}}}").as_bytes());
                });
            }
            INPUT => {
                if let Some(s) = sessions.lock().unwrap().get_mut(&id) {
                    let _ = s.writer.write_all(&p);
                    let _ = s.writer.flush();
                }
            }
            RESIZE => {
                if let (Ok(r), Some(s)) = (serde_json::from_slice::<SizeReq>(&p), sessions.lock().unwrap().get(&id)) {
                    let _ = s.master.resize(PtySize { rows: r.rows, cols: r.cols, pixel_width: 0, pixel_height: 0 });
                }
            }
            CLOSE => {
                if let Some(s) = sessions.lock().unwrap().get_mut(&id) {
                    let _ = s.killer.kill();
                }
            }
            LIST_TREE => {
                let Ok(req) = serde_json::from_slice::<ListReq>(&p) else { continue };
                let o = out.clone();
                std::thread::spawn(move || list_tree(&o, id, req));
            }
            WATCH => {
                let Ok(req) = serde_json::from_slice::<WatchReq>(&p) else { continue };
                if let Some(w) = start_watch(&out, id, &req.path) {
                    watchers.insert(id, w);
                }
            }
            UNWATCH => {
                watchers.remove(&id);
            }
            _ => {}
        }
    }
    // stdin cerrado: matar todo
    for (_, s) in sessions.lock().unwrap().iter_mut() {
        let _ = s.killer.kill();
    }
}
