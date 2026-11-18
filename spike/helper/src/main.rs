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
const OPENED: u8 = 0x81;
const OUTPUT: u8 = 0x82;
const EXITED: u8 = 0x83;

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
    if !std::env::args().any(|a| a == "--stdio") {
        eprintln!("uso: agm-helper --stdio");
        std::process::exit(2);
    }
    let out: Out = Arc::new(Mutex::new(std::io::stdout()));
    let mut stdin = std::io::BufReader::with_capacity(256 * 1024, std::io::stdin());
    let sessions: Arc<Mutex<HashMap<u32, Session>>> = Default::default();
    let pty = native_pty_system();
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
            _ => {}
        }
    }
    // stdin cerrado: matar todo
    for (_, s) in sessions.lock().unwrap().iter_mut() {
        let _ = s.killer.kill();
    }
}
