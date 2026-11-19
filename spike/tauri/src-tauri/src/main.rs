// Spike F2: Tauri v2 + xterm.js. Código desechable.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use serde::Serialize;
use std::{
    collections::HashMap,
    io::{Read, Write},
    path::PathBuf,
    sync::{Arc, Condvar, Mutex},
    thread,
    time::{Duration, Instant},
};
use tauri::{
    ipc::{Channel, InvokeBody, InvokeResponseBody, Request},
    Manager, State,
};

const WSL_DIR: &str = "/home/angel/PROYECTOS/gestor-multiproyecto";
const TMUX_CONF: &str = "/home/angel/PROYECTOS/gestor-multiproyecto/spike/tmux/agm.conf";
const CLAUDE: &str = "/home/angel/.local/bin/claude";
const TREE_ROOT: &str =
    r"\\wsl.localhost\Ubuntu\home\angel\PROYECTOS\gestor-multiproyecto\spike\fixtures\big";
const BATCH_MS: u64 = 4;

// Sonda de latencia: el lector toma t1 en cuanto read() devuelve el trozo que contiene el eco ('x').
static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
static PROBE_ARMED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static PROBE_T1: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX); // f64 ms desde START (bits)
const UNACKED_LIMIT: usize = 4 << 20;
const BUF_LIMIT: usize = 2 << 20;

#[derive(Serialize, Clone)]
struct Config {
    terminals: u32,
    cmd: String,
    no_tmux: bool,
    bench: Option<String>,
    reps: u32,
    out: String,
    tree_root: String,
    type_text: Option<String>,
    tmux_socket: String,
    #[serde(skip)]
    remote_file: Option<String>,
}

#[derive(Default)]
struct Shared {
    buf: Vec<u8>,
    unacked: usize,
    closed: bool,
}
type Link = Arc<(Mutex<Shared>, Condvar)>;

struct Term {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn Child + Send + Sync>,
    link: Link,
}

struct AppState {
    terms: Mutex<HashMap<u32, Term>>,
    cfg: Config,
    t0: Instant,
}

fn parse_args() -> Config {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let get = |k: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1).cloned());
    let out = get("--out").unwrap_or_else(|| {
        let exe = std::env::current_exe().unwrap_or_default();
        for anc in exe.ancestors() {
            let c = anc.join("bench").join("results");
            if c.is_dir() {
                return c.to_string_lossy().into_owned();
            }
        }
        ".".into()
    });
    Config {
        terminals: get("--terminals").and_then(|v| v.parse().ok()).unwrap_or(6),
        cmd: get("--cmd").unwrap_or_else(|| "bash".into()),
        no_tmux: a.iter().any(|x| x == "--no-tmux"),
        bench: get("--bench"),
        reps: get("--reps").and_then(|v| v.parse().ok()).unwrap_or(10),
        out,
        type_text: get("--type"),
        remote_file: get("--remote-file"),
        tmux_socket: get("--tmux-socket").unwrap_or_else(|| "agm-tauri".into()),
        tree_root: get("--tree-root").unwrap_or_else(|| TREE_ROOT.into()),
    }
}

#[tauri::command]
fn get_config(s: State<AppState>) -> Config {
    s.cfg.clone()
}

#[tauri::command]
fn elapsed_ms(s: State<AppState>) -> f64 {
    s.t0.elapsed().as_secs_f64() * 1000.0
}

/// Arma la sonda (antes de inyectar la tecla).
#[tauri::command]
fn probe_arm() {
    use std::sync::atomic::Ordering::SeqCst;
    PROBE_T1.store(u64::MAX, SeqCst);
    PROBE_ARMED.store(true, SeqCst);
}

/// t1 en ms desde START (mismo origen que elapsed_ms), o None si no se vio el eco.
#[tauri::command]
fn probe_t1() -> Option<f64> {
    let b = PROBE_T1.load(std::sync::atomic::Ordering::SeqCst);
    if b == u64::MAX { None } else { Some(f64::from_bits(b)) }
}

#[derive(Serialize)]
struct TreeResult {
    // [nombre, profundidad, es_dir] aplanado en orden DFS
    names: Vec<String>,
    depth: Vec<u32>,
    dir: Vec<bool>,
    ms: f64,
}

#[tauri::command]
fn list_tree(root: String) -> TreeResult {
    let t = Instant::now();
    let mut names = vec![];
    let mut depth = vec![];
    let mut dir = vec![];
    let walker = ignore::WalkBuilder::new(&root)
        .sort_by_file_name(|a, b| a.cmp(b))
        .filter_entry(|e| e.file_name() != ".git")
        .build();
    for e in walker.flatten() {
        if e.depth() == 0 {
            continue;
        }
        names.push(e.file_name().to_string_lossy().into_owned());
        depth.push(e.depth() as u32 - 1);
        dir.push(e.file_type().map(|t| t.is_dir()).unwrap_or(false));
    }
    TreeResult { names, depth, dir, ms: t.elapsed().as_secs_f64() * 1000.0 }
}

#[tauri::command]
fn spawn_term(
    id: u32,
    cols: u16,
    rows: u16,
    on_data: Channel<InvokeResponseBody>,
    s: State<AppState>,
) -> Result<(), String> {
    let pty = native_pty_system();
    let pair = pty
        .openpty(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })
        .map_err(|e| e.to_string())?;
    let mut cb = CommandBuilder::new("wsl.exe");
    cb.args(["-d", "Ubuntu", "--cd", WSL_DIR, "--"]);
    let claude = s.cfg.cmd == "claude";
    if s.cfg.no_tmux {
        cb.arg("bash");
        if claude {
            cb.args(["-ic", CLAUDE]);
        }
    } else {
        cb.args(["tmux", "-L", &s.cfg.tmux_socket, "-f", TMUX_CONF, "new", "-A", "-s", &format!("tauri-{id}")]);
        if claude {
            cb.arg(CLAUDE);
        }
    }
    let child = pair.slave.spawn_command(cb).map_err(|e| e.to_string())?;
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
    let writer = pair.master.take_writer().map_err(|e| e.to_string())?;
    let link: Link = Arc::new((Mutex::new(Shared::default()), Condvar::new()));

    // Lector: PTY → buffer compartido (con contrapresión)
    let l1 = link.clone();
    thread::spawn(move || {
        let mut tmp = vec![0u8; 64 * 1024];
        loop {
            match reader.read(&mut tmp) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    // t1: read() acaba de devolver (antes de bloquear, copiar o enviar por IPC)
                    let t_read = START.get().map(|s| s.elapsed().as_secs_f64() * 1000.0).unwrap_or(0.0);
                    {
                        use std::sync::atomic::Ordering::SeqCst;
                        if PROBE_ARMED.load(SeqCst) && tmp[..n].contains(&b'x') {
                            PROBE_T1.store(t_read.to_bits(), SeqCst);
                            PROBE_ARMED.store(false, SeqCst);
                        }
                    }
                    let (m, cv) = &*l1;
                    let mut g = m.lock().unwrap();
                    while g.buf.len() > BUF_LIMIT && !g.closed {
                        g = cv.wait(g).unwrap();
                    }
                    g.buf.extend_from_slice(&tmp[..n]);
                    cv.notify_all();
                }
            }
        }
        let (m, cv) = &*l1;
        m.lock().unwrap().closed = true;
        cv.notify_all();
    });
    // Emisor: agrupa cada ~4 ms; si estaba inactivo envía sin esperar (latencia añadida 0).
    let l2 = link.clone();
    thread::spawn(move || {
        let mut last = Instant::now() - Duration::from_secs(1);
        loop {
            let (m, cv) = &*l2;
            let mut g = m.lock().unwrap();
            while (g.buf.is_empty() || g.unacked >= UNACKED_LIMIT) && !g.closed {
                g = cv.wait(g).unwrap();
            }
            if g.buf.is_empty() && g.closed {
                break;
            }
            let since = last.elapsed();
            if since < Duration::from_millis(BATCH_MS) {
                drop(g);
                thread::sleep(Duration::from_millis(BATCH_MS) - since);
                g = m.lock().unwrap();
            }
            let data = std::mem::take(&mut g.buf);
            g.unacked += data.len();
            cv.notify_all();
            drop(g);
            last = Instant::now();
            if on_data.send(InvokeResponseBody::Raw(data)).is_err() {
                break;
            }
        }
    });
    s.terms.lock().unwrap().insert(id, Term { master: pair.master, writer, child, link });
    Ok(())
}

#[tauri::command]
fn write_term(request: Request, s: State<AppState>) -> Result<(), String> {
    let id: u32 = request
        .headers()
        .get("id")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .ok_or("falta cabecera id")?;
    if let InvokeBody::Raw(data) = request.body() {
        let mut t = s.terms.lock().unwrap();
        if let Some(term) = t.get_mut(&id) {
            term.writer.write_all(data).map_err(|e| e.to_string())?;
            term.writer.flush().ok();
        }
    }
    Ok(())
}

#[tauri::command]
fn ack_term(id: u32, n: usize, s: State<AppState>) {
    if let Some(t) = s.terms.lock().unwrap().get(&id) {
        let (m, cv) = &*t.link;
        let mut g = m.lock().unwrap();
        g.unacked = g.unacked.saturating_sub(n);
        cv.notify_all();
    }
}

#[tauri::command]
fn resize_term(id: u32, cols: u16, rows: u16, s: State<AppState>) {
    if let Some(t) = s.terms.lock().unwrap().get(&id) {
        let _ = t.master.resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 });
    }
}

fn kill_all(s: &AppState) {
    if let Ok(mut t) = s.terms.lock() {
        for (_, term) in t.iter_mut() {
            let _ = term.child.kill();
        }
    }
}

fn pct(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    let r = p / 100.0 * (sorted.len() - 1) as f64;
    let (lo, hi) = (r.floor() as usize, r.ceil() as usize);
    sorted[lo] + (sorted[hi] - sorted[lo]) * (r - lo as f64)
}

/// Escribe el JSON del README y sale.
#[tauri::command]
fn bench_finish(
    file: String,
    scenario: String,
    unit: String,
    samples: Vec<f64>,
    notes: String,
    extra: serde_json::Value,
    s: State<AppState>,
) -> Result<(), String> {
    let mut sorted = samples.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mut v = serde_json::json!({
        "candidate": "tauri", "route": "a", "scenario": scenario, "unit": unit,
        "samples": samples, "p50": pct(&sorted, 50.0), "p95": pct(&sorted, 95.0), "notes": notes,
    });
    if let (Some(o), Some(e)) = (v.as_object_mut(), extra.as_object()) {
        for (k, x) in e {
            o.insert(k.clone(), x.clone());
        }
    }
    let path = PathBuf::from(&s.cfg.out).join(file);
    std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap()).map_err(|e| e.to_string())?;
    kill_all(&s);
    std::process::exit(0);
}

fn unescape(s: &str) -> Vec<u8> {
    let (mut o, b, mut i) = (Vec::new(), s.as_bytes(), 0);
    while i < b.len() {
        if b[i] == b'\\' && i + 1 < b.len() {
            i += 1;
            o.push(match b[i] { b'r' => 13, b'n' => 10, b'e' => 27, b't' => 9, c => c });
        } else {
            o.push(b[i]);
        }
        i += 1;
    }
    o
}

fn main() {
    let cfg = parse_args();
    let t0 = *START.get_or_init(Instant::now);
    let state = AppState { terms: Mutex::new(HashMap::new()), cfg, t0 };
    tauri::Builder::default()
        .manage(state)
        .setup(|app| {
            // Modo remoto (verificación visual): líneas nuevas de --remote-file; `w <texto>` escribe en el terminal 1 (el primero), `quit` sale.
            let h = app.handle().clone();
            if let Some(file) = h.state::<AppState>().cfg.remote_file.clone() {
                thread::spawn(move || {
                    let mut done = 0usize;
                    loop {
                        let txt = std::fs::read_to_string(&file).unwrap_or_default();
                        let lines: Vec<&str> = txt.lines().collect();
                        while done < lines.len() {
                            let l = lines[done];
                            done += 1;
                            if let Some(x) = l.strip_prefix("w ") {
                                let st = h.state::<AppState>();
                                let mut g = st.terms.lock().unwrap();
                                if let Some(t) = g.get_mut(&1) {
                                    let _ = t.writer.write_all(&unescape(x));
                                    let _ = t.writer.flush();
                                }
                            } else if l == "quit" {
                                kill_all(&h.state::<AppState>());
                                std::process::exit(0);
                            }
                        }
                        thread::sleep(Duration::from_millis(50));
                    }
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_config, elapsed_ms, probe_arm, probe_t1, list_tree, spawn_term, write_term, ack_term, resize_term,
            bench_finish
        ])
        .on_window_event(|w, ev| {
            if let tauri::WindowEvent::CloseRequested { .. } = ev {
                kill_all(&w.state::<AppState>());
                std::process::exit(0);
            }
        })
        .run(tauri::generate_context!())
        .expect("error al ejecutar tauri");
}
