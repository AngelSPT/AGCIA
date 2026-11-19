//! Backends de PTY. Ruta a: ConPTY (conpty.dll+OpenConsole.exe empaquetados). Ruta b: agm-helper por pipes.
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

pub const WSL_CWD: &str = "/home/angel/PROYECTOS/gestor-multiproyecto";
pub const TMUX_CONF: &str = "/home/angel/PROYECTOS/gestor-multiproyecto/spike/tmux/agm.conf";
pub const HELPER: &str = "/home/angel/.local/bin/agm-helper";

pub trait PtyIo: Send + Sync {
    fn write(&self, data: &[u8]);
    fn resize(&self, cols: u16, rows: u16);
    fn close(&self);
}

pub type OnData = Box<dyn FnMut(&[u8]) + Send>;
pub type OnExit = Box<dyn FnOnce(i64) + Send>;

/// Mensajes de árbol/watch del helper (0x84 lote de entradas, 0x85 fin JSON, 0x86 evento JSON).
pub enum TreeMsg<'a> {
    Batch(&'a [u8]),
    Done(&'a [u8]),
    Event(&'a [u8]),
}
pub type OnTree = Box<dyn FnMut(TreeMsg) + Send>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Route {
    A,
    B,
}

/// Comando Linux a ejecutar (argv) dentro de la PTY.
pub struct Spec {
    pub cols: u16,
    pub rows: u16,
    pub cwd: String,
    pub argv: Vec<String>,
}

/// Construye el argv Linux: tmux -L agm ... new -A -s spike-n [cmd] o el comando pelado.
pub fn linux_argv(n: usize, cmd: &str, no_tmux: bool) -> Vec<String> {
    let c = match cmd {
        "claude" => "/home/angel/.local/bin/claude".to_string(),
        other => other.to_string(),
    };
    if no_tmux {
        return vec![c];
    }
    let mut v: Vec<String> = ["tmux", "-L", "agm", "-f", TMUX_CONF, "new", "-A", "-s"].iter().map(|s| s.to_string()).collect();
    v.push(format!("spike-{n}"));
    if cmd != "bash" {
        v.push(c);
    }
    v
}

// ---------------------------------------------------------------- ruta b
pub struct Helper {
    stdin: Mutex<std::process::ChildStdin>,
    handlers: Mutex<HashMap<u32, (OnData, Option<OnExit>)>>,
    tree_handlers: Mutex<HashMap<u32, OnTree>>,
    _child: Mutex<std::process::Child>,
}

static SHARED: std::sync::OnceLock<Arc<Helper>> = std::sync::OnceLock::new();

impl Helper {
    pub fn shared() -> Option<Arc<Helper>> {
        SHARED.get().cloned()
    }
    pub fn start() -> Arc<Helper> {
        use std::os::windows::process::CommandExt;
        let mut child = std::process::Command::new("wsl.exe")
            .args(["-d", "Ubuntu", "--", HELPER, "--stdio"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .spawn()
            .expect("wsl.exe agm-helper");
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let h = Arc::new(Helper { stdin: Mutex::new(stdin), handlers: Default::default(), tree_handlers: Default::default(), _child: Mutex::new(child) });
        let _ = SHARED.set(h.clone());
        let h2 = h.clone();
        std::thread::spawn(move || {
            let mut r = std::io::BufReader::with_capacity(512 * 1024, stdout);
            let mut hdr = [0u8; 9];
            let mut buf = vec![0u8; 1 << 20];
            loop {
                if r.read_exact(&mut hdr).is_err() {
                    break;
                }
                let t = hdr[0];
                let id = u32::from_le_bytes(hdr[1..5].try_into().unwrap());
                let len = u32::from_le_bytes(hdr[5..9].try_into().unwrap()) as usize;
                if buf.len() < len {
                    buf.resize(len, 0);
                }
                if r.read_exact(&mut buf[..len]).is_err() {
                    break;
                }
                match t {
                    0x82 => {
                        if let Some((f, _)) = h2.handlers.lock().unwrap().get_mut(&id) {
                            f(&buf[..len]);
                        }
                    }
                    0x83 => {
                        let code = serde_json::from_slice::<serde_json::Value>(&buf[..len])
                            .ok()
                            .and_then(|v| v["code"].as_i64())
                            .unwrap_or(-1);
                        if let Some((_, Some(e))) = h2.handlers.lock().unwrap().remove(&id) {
                            e(code);
                        }
                    }
                    0x84 | 0x85 | 0x86 => {
                        if let Some(f) = h2.tree_handlers.lock().unwrap().get_mut(&id) {
                            f(match t {
                                0x84 => TreeMsg::Batch(&buf[..len]),
                                0x85 => TreeMsg::Done(&buf[..len]),
                                _ => TreeMsg::Event(&buf[..len]),
                            });
                        }
                    }
                    _ => {}
                }
            }
        });
        h
    }
    /// Pide el listado del árbol (ListTree 0x05) con id de petición `id`; las respuestas llegan a `cb`.
    pub fn list_tree(&self, id: u32, path: &str, cb: OnTree) {
        self.tree_handlers.lock().unwrap().insert(id, cb);
        self.send(5, id, serde_json::json!({"path": path}).to_string().as_bytes());
    }
    /// Suscripción a cambios inotify recursiva (Watch 0x06); eventos 0x86 a `cb`.
    pub fn watch(&self, id: u32, path: &str, cb: OnTree) {
        self.tree_handlers.lock().unwrap().insert(id, cb);
        self.send(6, id, serde_json::json!({"path": path}).to_string().as_bytes());
    }
    pub fn unwatch(&self, id: u32) {
        self.send(7, id, b"");
        self.tree_handlers.lock().unwrap().remove(&id);
    }
    fn send(&self, t: u8, id: u32, p: &[u8]) {
        let mut b = Vec::with_capacity(9 + p.len());
        b.push(t);
        b.extend_from_slice(&id.to_le_bytes());
        b.extend_from_slice(&(p.len() as u32).to_le_bytes());
        b.extend_from_slice(p);
        let mut s = self.stdin.lock().unwrap();
        let _ = s.write_all(&b);
        let _ = s.flush();
    }
    pub fn open(self: &Arc<Self>, id: u32, spec: &Spec, on_data: OnData, on_exit: OnExit) -> Arc<dyn PtyIo> {
        self.handlers.lock().unwrap().insert(id, (on_data, Some(on_exit)));
        let j = serde_json::json!({"cols":spec.cols,"rows":spec.rows,"cwd":spec.cwd,"argv":spec.argv});
        self.send(1, id, j.to_string().as_bytes());
        Arc::new(HelperSession { h: self.clone(), id })
    }
}
struct HelperSession {
    h: Arc<Helper>,
    id: u32,
}
impl PtyIo for HelperSession {
    fn write(&self, d: &[u8]) {
        self.h.send(2, self.id, d)
    }
    fn resize(&self, c: u16, r: u16) {
        self.h.send(3, self.id, format!("{{\"cols\":{c},\"rows\":{r}}}").as_bytes())
    }
    fn close(&self) {
        self.h.send(4, self.id, b"")
    }
}

// ---------------------------------------------------------------- ruta a
use windows::core::{PCSTR, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE};
use windows::Win32::System::LibraryLoader::{GetModuleFileNameW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::*;

#[repr(C)]
#[derive(Clone, Copy)]
struct Coord {
    x: i16,
    y: i16,
}
type FnCreate = unsafe extern "system" fn(Coord, HANDLE, HANDLE, u32, *mut isize) -> i32;
type FnResize = unsafe extern "system" fn(isize, Coord) -> i32;
type FnClose = unsafe extern "system" fn(isize);

pub struct ConptyApi {
    create: FnCreate,
    resize: FnResize,
    close: FnClose,
    pub dll_path: String,
}
unsafe impl Send for ConptyApi {}
unsafe impl Sync for ConptyApi {}

impl ConptyApi {
    /// Carga EXACTAMENTE el conpty.dll junto al exe (ruta absoluta), no el de System32.
    pub fn load() -> Arc<ConptyApi> {
        let exe = std::env::current_exe().unwrap();
        let sys = std::env::var("AGM_SYSTEM_CONPTY").is_ok();
        let dll = if sys { std::path::PathBuf::from("C:\\Windows\\System32\\kernel32.dll") } else { exe.parent().unwrap().join("conpty.dll") };
        assert!(dll.exists(), "falta conpty.dll junto al exe: {}", dll.display());
        let wide: Vec<u16> = dll.to_string_lossy().encode_utf16().chain(Some(0)).collect();
        unsafe {
            let m: HMODULE = LoadLibraryW(PCWSTR(wide.as_ptr())).expect("LoadLibrary conpty.dll");
            let mut p = [0u16; 520];
            let n = GetModuleFileNameW(Some(m), &mut p) as usize;
            let loaded = String::from_utf16_lossy(&p[..n]);
            let f = |name: &[u8]| GetProcAddress(m, PCSTR(name.as_ptr())).expect("export conpty");
            Arc::new(ConptyApi {
                create: std::mem::transmute(f(if sys { b"CreatePseudoConsole\0" } else { b"ConptyCreatePseudoConsole\0" })),
                resize: std::mem::transmute(f(if sys { b"ResizePseudoConsole\0" } else { b"ConptyResizePseudoConsole\0" })),
                close: std::mem::transmute(f(if sys { b"ClosePseudoConsole\0" } else { b"ConptyClosePseudoConsole\0" })),
                dll_path: loaded,
            })
        }
    }
}

struct ConptySession {
    api: Arc<ConptyApi>,
    hpc: isize,
    input: Mutex<std::fs::File>,
    process: HANDLE,
}
unsafe impl Send for ConptySession {}
unsafe impl Sync for ConptySession {}

impl PtyIo for ConptySession {
    fn write(&self, d: &[u8]) {
        let mut f = self.input.lock().unwrap();
        let _ = f.write_all(d);
    }
    fn resize(&self, c: u16, r: u16) {
        unsafe { (self.api.resize)(self.hpc, Coord { x: c as i16, y: r as i16 }) };
    }
    fn close(&self) {
        unsafe {
            let _ = TerminateProcess(self.process, 1);
            (self.api.close)(self.hpc);
        }
    }
}

fn quote(a: &str) -> String {
    if !a.is_empty() && !a.contains([' ', '\t', '"']) {
        a.to_string()
    } else {
        format!("\"{}\"", a.replace('"', "\\\""))
    }
}

pub fn conpty_open(api: &Arc<ConptyApi>, spec: &Spec, flags: u32, mut on_data: OnData, on_exit: OnExit) -> Arc<dyn PtyIo> {
    use std::os::windows::io::{FromRawHandle, RawHandle};
    unsafe {
        let (mut in_r, mut in_w, mut out_r, mut out_w) = (HANDLE::default(), HANDLE::default(), HANDLE::default(), HANDLE::default());
        CreatePipe(&mut in_r, &mut in_w, None, 0).unwrap();
        CreatePipe(&mut out_r, &mut out_w, None, 0).unwrap();
        let mut hpc: isize = 0;
        let hr = (api.create)(Coord { x: spec.cols as i16, y: spec.rows as i16 }, in_r, out_w, flags, &mut hpc);
        assert!(hr >= 0, "ConptyCreatePseudoConsole hr={hr:#x}");
        let _ = CloseHandle(in_r);
        let _ = CloseHandle(out_w);

        // atributo de lista
        let mut size = 0usize;
        let _ = InitializeProcThreadAttributeList(None, 1, None, &mut size);
        let mut attr_buf = vec![0u8; size];
        let attrs = LPPROC_THREAD_ATTRIBUTE_LIST(attr_buf.as_mut_ptr() as *mut _);
        InitializeProcThreadAttributeList(Some(attrs), 1, None, &mut size).unwrap();
        UpdateProcThreadAttribute(attrs, 0, 0x0002_0016, Some(hpc as *const _), std::mem::size_of::<isize>(), None, None).unwrap();
        let mut si = STARTUPINFOEXW::default();
        si.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
        si.lpAttributeList = attrs;
        // sin esto el hijo hereda los std handles del padre (GUI: inválidos) y no escribe en la pseudoconsola
        si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;

        let mut args: Vec<String> = vec!["wsl.exe".into(), "-d".into(), "Ubuntu".into(), "--cd".into(), spec.cwd.clone(), "--".into()];
        args.extend(spec.argv.iter().cloned());
        let mut cmdline = args.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" ");
        if let Ok(c) = std::env::var("AGM_WIN_CMD") {
            cmdline = c;
        }
        crate::logln!("[conpty] cmdline: {cmdline}");
        let mut wide: Vec<u16> = cmdline.encode_utf16().chain(Some(0)).collect();
        let mut pi = PROCESS_INFORMATION::default();
        CreateProcessW(PCWSTR::null(), Some(PWSTR(wide.as_mut_ptr())), None, None, false, EXTENDED_STARTUPINFO_PRESENT, None, PCWSTR::null(), &si.StartupInfo, &mut pi)
            .expect("CreateProcessW wsl.exe");
        let _ = CloseHandle(pi.hThread);
        crate::logln!("[conpty] hijo pid {}", pi.dwProcessId);

        let mut reader = std::fs::File::from_raw_handle(out_r.0 as RawHandle);
        let input = std::fs::File::from_raw_handle(in_w.0 as RawHandle);
        let process = pi.hProcess;
        let sess = Arc::new(ConptySession { api: api.clone(), hpc, input: Mutex::new(input), process });
        let procp = process.0 as usize;
        std::thread::spawn(move || {
            let mut buf = vec![0u8; 256 * 1024];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => on_data(&buf[..n]),
                }
            }
            let mut code = 0u32;
            let _ = GetExitCodeProcess(HANDLE(procp as *mut _), &mut code);
            on_exit(code as i64);
        });
        sess
    }
}
