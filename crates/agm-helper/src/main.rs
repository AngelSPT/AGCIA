//! agm-helper (Linux/WSL): `--stdio` habla el protocolo v1 (agm-proto): Hello, ListTree, Watch, ReadFile.
//! Sin PTYs, hooks ni git (v1/v2). `--list RUTA [reps]` y `--version` para diagnóstico.
mod tree;
mod watch;

use agm_proto::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub type Out = Arc<Mutex<std::io::Stdout>>;

pub fn send_error(out: &Out, id: u32, message: String) {
    send(out, ERROR, id, &serde_json::to_vec(&ErrorMsg { message }).unwrap());
}

pub fn send(out: &Out, ty: u8, id: u32, payload: &[u8]) {
    let mut o = out.lock().unwrap();
    if Frame::new(ty, id, payload.to_vec()).write_to(&mut *o).is_err() {
        std::process::exit(0); // el cliente se fue
    }
}

/// Story 14: lee hasta `max` bytes de un fichero regular. Nunca bloquea: `metadata` antes de abrir (stat no abre),
/// `O_NONBLOCK|O_NOCTTY` al abrir (un FIFO sin escritor no cuelga `open`) y `fstat` del fd abierto (cierra la carrera).
fn read_file_inner(path: &str, max: u64) -> std::io::Result<(bool, u64, Vec<u8>)> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    const O_NONBLOCK: i32 = 0o4000;
    const O_NOCTTY: i32 = 0o400;
    let kind = |m: &std::fs::Metadata| {
        let t = m.file_type();
        if t.is_dir() {
            "es un directorio"
        } else if t.is_file() {
            ""
        } else {
            "no es un fichero regular (FIFO, dispositivo o socket)"
        }
    };
    let pre = std::fs::metadata(path)?; // sigue symlinks
    if !pre.is_file() {
        return Err(std::io::Error::other(kind(&pre)));
    }
    let f = std::fs::OpenOptions::new().read(true).custom_flags(O_NONBLOCK | O_NOCTTY).open(path)?;
    let meta = f.metadata()?;
    if !meta.is_file() {
        return Err(std::io::Error::other(kind(&meta)));
    }
    let mut buf = Vec::with_capacity(meta.len().min(max) as usize);
    f.take(max).read_to_end(&mut buf)?;
    Ok((meta.len() > buf.len() as u64, meta.len(), buf))
}

/// Techo de `ReadFileReq::max` en el helper.
const READ_FILE_CAP: u64 = 16 * 1024 * 1024;

fn read_file(out: &Out, id: u32, req: ReadFileReq) {
    // `max` acotado: techo prudente de 16 MiB (la app pide 2 MiB; QA 14), y siempre menor que MAX_PAYLOAD para que
    // FILE_DATA (9 B de cabecera propia) quepa en una trama.
    let max = req.max.min(READ_FILE_CAP).min((MAX_PAYLOAD - 16) as u64);
    match read_file_inner(&req.path, max) {
        Ok((trunc, total, data)) => send(out, FILE_DATA, id, &encode_file_data(trunc, total, &data)),
        Err(e) => {
            let p: String = req.path.chars().take(200).collect();
            send_error(out, id, format!("no se pudo leer {p}: {e}"))
        }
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
    loop {
        let f = match Frame::read_from(&mut stdin) {
            Ok(Some(f)) => f,
            // stdin cerrado: salimos ya (sin flush, que podría bloquear con stdout lleno).
            Ok(None) => std::process::exit(0),
            Err(e) => {
                eprintln!("agm-helper: trama inválida o truncada: {e}");
                std::process::exit(1);
            }
        };
        match f.ty {
            HELLO => {
                // Responde siempre con su versión; la decisión de compatibilidad es de la app.
                let ok = HelloOk { proto: PROTO_VERSION, helper_version: env!("CARGO_PKG_VERSION").into(), features: vec![FEATURE_READ_FILE.into()] };
                send(&out, HELLO_OK, f.id, &serde_json::to_vec(&ok).unwrap());
            }
            LIST_TREE => {
                let Ok(req) = serde_json::from_slice::<ListTreeReq>(&f.payload) else { continue };
                let (o, id) = (out.clone(), f.id);
                std::thread::spawn(move || tree::list_tree(&o, id, req));
            }
            WATCH => {
                let Ok(req) = serde_json::from_slice::<WatchReq>(&f.payload) else { continue };
                if !std::path::Path::new(&req.path).is_dir() {
                    send_error(&out, f.id, format!("ruta inexistente o no es un directorio: {}", req.path));
                    continue;
                }
                match watch::Watcher::start(out.clone(), f.id, &req.path) {
                    Some(w) => {
                        watchers.insert(f.id, w);
                    }
                    None => {
                        eprintln!("agm-helper: no se pudo vigilar {}", req.path);
                        send_error(&out, f.id, format!("no se pudo vigilar {}", req.path));
                    }
                }
            }
            READ_FILE => {
                let Ok(req) = serde_json::from_slice::<ReadFileReq>(&f.payload) else {
                    send_error(&out, f.id, "READ_FILE: JSON inválido".into());
                    continue;
                };
                let (o, id) = (out.clone(), f.id);
                std::thread::spawn(move || read_file(&o, id, req));
            }
            UNWATCH => {
                watchers.remove(&f.id);
            }
            _ => {} // tipos desconocidos: descartados
        }
    }
}
