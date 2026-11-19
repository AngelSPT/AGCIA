//! agm-helper (Linux/WSL): `--stdio` habla el protocolo v1 (agm-proto): Hello, ListTree, Watch.
//! Sin PTYs, hooks ni git (v1/v2). `--list RUTA [reps]` y `--version` para diagnóstico.
mod tree;
mod watch;

use agm_proto::*;
use std::collections::HashMap;
use std::io::Write;
use std::sync::{Arc, Mutex};

pub type Out = Arc<Mutex<std::io::Stdout>>;

pub fn send(out: &Out, ty: u8, id: u32, payload: &[u8]) {
    let mut o = out.lock().unwrap();
    if Frame::new(ty, id, payload.to_vec()).write_to(&mut *o).is_err() {
        std::process::exit(0); // el cliente se fue
    }
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    match argv.first().map(String::as_str) {
        Some("--version") => return println!("agm-helper {} (proto {})", env!("CARGO_PKG_VERSION"), PROTO_VERSION),
        Some("--list") if argv.len() > 1 => return tree::cli_list(&argv[1..]),
        Some("--stdio") => {}
        _ => {
            eprintln!("uso: agm-helper --stdio | --list RUTA [reps] | --version");
            std::process::exit(2);
        }
    }
    let out: Out = Arc::new(Mutex::new(std::io::stdout()));
    let mut stdin = std::io::BufReader::with_capacity(256 * 1024, std::io::stdin());
    let mut watchers: HashMap<u32, watch::Watcher> = HashMap::new();
    // Si stdin falla o se cierra (app muerta) salimos; los watchers se sueltan.
    while let Ok(Some(f)) = Frame::read_from(&mut stdin) {
        match f.ty {
            HELLO => {
                // Responde siempre con su versión; la decisión de compatibilidad es de la app.
                let ok = HelloOk { proto: PROTO_VERSION, helper_version: env!("CARGO_PKG_VERSION").into() };
                send(&out, HELLO_OK, f.id, &serde_json::to_vec(&ok).unwrap());
            }
            LIST_TREE => {
                let Ok(req) = serde_json::from_slice::<ListTreeReq>(&f.payload) else { continue };
                let (o, id) = (out.clone(), f.id);
                std::thread::spawn(move || tree::list_tree(&o, id, req));
            }
            WATCH => {
                let Ok(req) = serde_json::from_slice::<WatchReq>(&f.payload) else { continue };
                match watch::Watcher::start(out.clone(), f.id, &req.path) {
                    Some(w) => {
                        watchers.insert(f.id, w);
                    }
                    None => eprintln!("agm-helper: no se pudo vigilar {}", req.path),
                }
            }
            UNWATCH => {
                watchers.remove(&f.id);
            }
            _ => {} // tipos desconocidos: descartados
        }
    }
    let _ = std::io::stdout().flush();
}
