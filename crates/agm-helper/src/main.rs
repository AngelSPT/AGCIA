//! agm-helper (Linux/WSL): `--stdio` habla el protocolo v1 (agm-proto): Hello, ListTree, Watch, ReadFile, WriteFile (story 33).
//! Story 26: receptor de hooks de Claude dentro de `--stdio` (`hook.sock`), cliente `hook <evento>` e instalador
//! `install-hooks`/`uninstall-hooks`. Story 27: `GitStatus` y `AgentsList`. Story 71: `TmuxReq` (scrollback de tmux). Sin PTYs (v2). `--list RUTA [reps]` y `--version` para diagnóstico.
mod capture;
mod fsops;
mod gitagents;
mod hook;
mod lockok;
mod search;
mod settings;
mod stat;
mod tmux;
mod transcripts;
mod tree;
mod usage;
mod watch;
mod write;

use agm_proto::*;
use lockok::LockOk;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub type Out = Arc<Mutex<std::io::Stdout>>;

pub fn send_error(out: &Out, id: u32, message: String) {
    send(
        out,
        ERROR,
        id,
        &serde_json::to_vec(&ErrorMsg {
            message,
            code: None,
        })
        .unwrap(),
    );
}

pub fn send(out: &Out, ty: u8, id: u32, payload: &[u8]) {
    let mut o = out.lock_ok();
    if Frame::new(ty, id, payload.to_vec())
        .write_to(&mut *o)
        .is_err()
    {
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
    let f = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(O_NONBLOCK | O_NOCTTY)
        .open(path)?;
    let meta = f.metadata()?;
    if !meta.is_file() {
        return Err(std::io::Error::other(kind(&meta)));
    }
    let mut buf = Vec::with_capacity(meta.len().min(max) as usize);
    f.take(max).read_to_end(&mut buf)?;
    Ok((meta.len() > buf.len() as u64, meta.len(), buf))
}

pub fn send_error_code(out: &Out, id: u32, message: String, code: &str) {
    send(
        out,
        ERROR,
        id,
        &serde_json::to_vec(&ErrorMsg {
            message,
            code: Some(code.into()),
        })
        .unwrap(),
    );
}

/// Story 33: `WRITE_FILE`; la lógica (y sus protecciones) vive en `write.rs`.
fn write_file(out: &Out, id: u32, payload: Vec<u8>) {
    let (req, data) = match decode_write_file(&payload) {
        Ok(x) => x,
        Err(e) => return send_error_code(out, id, e, CODE_IO),
    };
    match write::write_file(&req, data) {
        Ok(ok) => send(out, WRITE_OK, id, &serde_json::to_vec(&ok).unwrap()),
        Err(e) => {
            let p: String = req.path.chars().take(200).collect();
            send_error_code(
                out,
                id,
                format!("no se pudo escribir {p}: {}", e.message()),
                e.code(),
            )
        }
    }
}

/// Techo de `ReadFileReq::max` en el helper. Story 74: 50 MiB, el tope de archivo del visor de imágenes (S146/S160); el
/// texto sigue pidiendo 2 MiB y el editor 5 MiB.
const READ_FILE_CAP: u64 = 50 * 1024 * 1024;

fn read_file(out: &Out, id: u32, req: ReadFileReq) {
    // `max` acotado: techo de 50 MiB (el texto pide 2 MiB, QA 14; las imágenes hasta 50 MiB, story 74), y siempre menor que MAX_PAYLOAD para que
    // FILE_DATA (9 B de cabecera propia) quepa en una trama.
    let max = req.max.min(READ_FILE_CAP).min((MAX_PAYLOAD - 16) as u64);
    match read_file_inner(&req.path, max) {
        Ok((trunc, total, data)) => {
            send(out, FILE_DATA, id, &encode_file_data(trunc, total, &data))
        }
        Err(e) => {
            let p: String = req.path.chars().take(200).collect();
            let code = if e.kind() == std::io::ErrorKind::NotFound {
                CODE_NOENT
            } else {
                CODE_IO
            };
            send_error_code(out, id, format!("no se pudo leer {p}: {e}"), code)
        }
    }
}

fn report_outcome(
    label: &str,
    path: &std::path::Path,
    r: Result<settings::Outcome, String>,
    cmd: &str,
    fatal: bool,
) -> i32 {
    match r {
        Ok(settings::Outcome::Unchanged) => {
            println!("sin cambios: {}", path.display());
            0
        }
        Ok(settings::Outcome::Changed { backup }) => {
            println!("actualizado: {}", path.display());
            if let Some(b) = backup {
                println!("copia: {}", b.display());
            }
            0
        }
        Err(e) => {
            eprintln!("agm-helper {cmd} ({label}): {e}");
            if fatal {
                1
            } else {
                println!("omitido: {label} ({e})");
                0
            }
        }
    }
}

fn run_extra_provider(
    label: &str,
    explicit: Option<String>,
    present: bool,
    default_path: fn() -> Result<std::path::PathBuf, String>,
    run_others: bool,
    is_install: bool,
    cmd: &str,
    install_fn: fn(&std::path::Path, &str) -> Result<settings::Outcome, String>,
    uninstall_fn: fn(&std::path::Path) -> Result<settings::Outcome, String>,
    helper: &str,
) -> i32 {
    let is_explicit = explicit.is_some();
    let Some(p) = explicit
        .map(std::path::PathBuf::from)
        .or_else(|| run_others.then(|| default_path().ok()).flatten())
    else {
        return 0;
    };
    if !(is_explicit || present) {
        println!("no instalado: {label} ({})", p.display());
        return 0;
    }
    if is_install {
        return report_outcome(label, &p, install_fn(&p, helper), cmd, is_explicit);
    }
    if std::fs::symlink_metadata(&p).is_ok() {
        return report_outcome(label, &p, uninstall_fn(&p), cmd, is_explicit);
    }
    if is_explicit {
        return report_outcome(label, &p, uninstall_fn(&p), cmd, true);
    }
    println!("no instalado: {label} ({})", p.display());
    0
}

/// `install-hooks` / `uninstall-hooks [--settings FICHERO] [--antigravity-hooks FICHERO] [--gemini-settings FICHERO] [--codex-config FICHERO] [--opencode [FICHERO]] [--all] [--helper RUTA]`; devuelve el código de salida.
fn hooks_cli(cmd: &str, args: &[String]) -> i32 {
    let (
        mut settings_arg,
        mut agy_arg,
        mut gemini_arg,
        mut codex_arg,
        mut opencode_arg,
        mut helper_arg,
    ) = (None, None, None, None, None, None);
    let mut opencode_flag = false;
    let mut all_providers = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--settings" => {
                settings_arg = args.get(i + 1).cloned();
                i += 2;
            }
            "--antigravity-hooks" => {
                agy_arg = args.get(i + 1).cloned();
                i += 2;
            }
            "--gemini-settings" => {
                gemini_arg = args.get(i + 1).cloned();
                i += 2;
            }
            "--codex-config" => {
                codex_arg = args.get(i + 1).cloned();
                i += 2;
            }
            "--opencode-plugin" => {
                opencode_arg = args.get(i + 1).cloned();
                i += 2;
            }
            "--opencode" => {
                if let Some(next) = args.get(i + 1).filter(|s| !s.starts_with("--")) {
                    opencode_arg = Some(next.clone());
                    i += 2;
                } else {
                    opencode_flag = true;
                    i += 1;
                }
            }
            "--helper" => {
                helper_arg = args.get(i + 1).cloned();
                i += 2;
            }
            "--all" => {
                all_providers = true;
                i += 1;
            }
            o => {
                eprintln!("agm-helper {cmd}: argumento desconocido {o}");
                return 2;
            }
        }
    }
    let explicit_settings = settings_arg.is_some();
    let run_others = !explicit_settings || all_providers;
    let path = match settings_arg
        .map(std::path::PathBuf::from)
        .map_or_else(settings::default_path, Ok)
    {
        Ok(p) => p,
        Err(e) => {
            eprintln!("agm-helper {cmd}: {e}");
            return 1;
        }
    };
    let installed = std::env::var_os("HOME")
        .map(|h| std::path::PathBuf::from(h).join(".local/bin/agm-helper"))
        .filter(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned());
    let helper = helper_arg
        .or(installed)
        .or_else(|| {
            std::env::current_exe()
                .ok()
                .map(|p| p.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "agm-helper".into());
    let is_install = cmd == "install-hooks";
    let r = if is_install {
        settings::install(&path, &helper)
    } else {
        settings::uninstall(&path)
    };
    let mut rc = 0;
    match r {
        Ok(settings::Outcome::Unchanged) => println!("sin cambios: {}", path.display()),
        Ok(settings::Outcome::Changed { backup }) => {
            println!("actualizado: {}", path.display());
            if let Some(b) = backup {
                println!("copia: {}", b.display());
            }
        }
        Err(e) => {
            eprintln!("agm-helper {cmd}: {e}");
            rc = 1;
        }
    }
    // Antigravity (`~/.gemini/config/hooks.json`): se instala junto a Claude cuando no se forzó `--settings`
    // (o cuando se pasa `--all` / `--antigravity-hooks` explícito) y existe `~/.gemini`.
    let explicit_agy = agy_arg.is_some();
    let agy_path = agy_arg.map(std::path::PathBuf::from).or_else(|| {
        (run_others && settings::antigravity_present())
            .then(|| settings::default_antigravity_path().ok())
            .flatten()
    });
    if let Some(ap) = agy_path {
        let ar = if is_install {
            settings::install_antigravity(&ap, &helper)
        } else if ap.exists() {
            settings::uninstall_antigravity(&ap)
        } else {
            Ok(settings::Outcome::Unchanged)
        };
        if let Err(e) = ar {
            eprintln!("agm-helper {cmd} (antigravity): {e}");
            if explicit_agy {
                rc = 1;
            }
        } else {
            let _ = report_outcome("antigravity", &ap, ar, cmd, explicit_agy);
        }
    }
    // Gemini CLI (`~/.gemini/settings.json`) y Codex (`~/.codex/config.toml`).
    if run_extra_provider(
        "gemini",
        gemini_arg,
        settings::gemini_present(),
        settings::default_gemini_path,
        run_others,
        is_install,
        cmd,
        settings::install_gemini,
        settings::uninstall_gemini,
        &helper,
    ) != 0
    {
        rc = 1;
    }
    if run_extra_provider(
        "codex",
        codex_arg,
        settings::codex_present(),
        settings::default_codex_path,
        run_others,
        is_install,
        cmd,
        settings::install_codex,
        settings::uninstall_codex,
        &helper,
    ) != 0
    {
        rc = 1;
    }
    let opencode_explicit = if opencode_arg.is_some() {
        opencode_arg
    } else if opencode_flag {
        match settings::default_opencode_path() {
            Ok(p) => Some(p.to_string_lossy().into_owned()),
            Err(e) => {
                eprintln!("agm-helper {cmd} (opencode): {e}");
                rc = 1;
                None
            }
        }
    } else {
        None
    };
    if run_extra_provider(
        "opencode",
        opencode_explicit,
        settings::opencode_present(),
        settings::default_opencode_path,
        run_others,
        is_install,
        cmd,
        settings::install_opencode,
        settings::uninstall_opencode,
        &helper,
    ) != 0
    {
        rc = 1;
    }
    rc
}

/// Registra la versión de `claude` en el log (stderr) sin bloquear el arranque: exec directo, sin shell, con tope.
fn log_claude_version() {
    if std::env::var_os("AGM_NO_CLAUDE_VERSION").is_some() {
        return;
    }
    std::thread::spawn(|| {
        let local =
            std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/bin/claude"));
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut cands = vec![std::path::PathBuf::from("claude")];
            cands.extend(local);
            for c in cands {
                if let Ok(o) = agm_git::proc::command(&c)
                    .arg("--version")
                    .stdin(std::process::Stdio::null())
                    .output()
                {
                    if o.status.success() {
                        let _ = tx.send(
                            String::from_utf8_lossy(&o.stdout)
                                .trim()
                                .chars()
                                .take(80)
                                .collect::<String>(),
                        );
                        return;
                    }
                }
            }
        });
        match rx.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(v) => eprintln!("agm-helper: claude {v}"),
            Err(_) => eprintln!(
                "agm-helper: versión de claude desconocida (no encontrado o sin respuesta)"
            ),
        }
    });
}

/// Calcula la huella una sola vez, fuera del arranque. `/proc/self/exe` sigue señalando
/// al binario en ejecución aunque una actualización haya reemplazado su ruta (S283).
fn helper_build() -> Option<[u8; 32]> {
    use ring::digest::{Context, SHA256};
    use std::io::Read;
    static BUILD: std::sync::OnceLock<Option<[u8; 32]>> = std::sync::OnceLock::new();
    *BUILD.get_or_init(|| {
        let mut exe = std::fs::File::open("/proc/self/exe").ok()?;
        // El helper con Remote y símbolos de depuración también debe responder
        // dentro del plazo de diagnóstico. Usar el backend ya enlazado por Remote.
        let mut hash = Context::new(&SHA256);
        let mut chunk = [0u8; 64 * 1024];
        loop {
            let count = exe.read(&mut chunk).ok()?;
            if count == 0 {
                break;
            }
            hash.update(&chunk[..count]);
        }
        hash.finish().as_ref().try_into().ok()
    })
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    match argv.first().map(String::as_str) {
        Some("--version") => {
            return println!(
                "agm-helper {} (proto {})",
                env!("CARGO_PKG_VERSION"),
                PROTO_VERSION
            )
        }
        Some("--list") if argv.len() > 1 => return tree::cli_list(&argv[1..]),
        Some("--usage") => return usage::cli(&argv[1..]),
        Some("hook") => hook::run_client_args(&argv[1..]),
        Some(c @ ("install-hooks" | "uninstall-hooks")) => {
            std::process::exit(hooks_cli(c, &argv[1..]))
        }
        Some("--forget-workspace") if argv.len() == 1 => {
            if agm_remote::forget_workspace() != std::process::ExitCode::SUCCESS {
                std::process::exit(1);
            }
            return;
        }
        Some("--forget-remote") if argv.len() == 1 => {
            if agm_remote::forget_remote() != std::process::ExitCode::SUCCESS {
                std::process::exit(1);
            }
            return;
        }
        Some("--remote") if argv.len() == 1 => {
            if agm_remote::desktop() != std::process::ExitCode::SUCCESS {
                std::process::exit(1);
            }
            return;
        }
        Some("--stdio") => {}
        _ => {
            eprintln!("uso: agm-helper --stdio | --remote | --forget-remote | --forget-workspace | hook <evento> | install-hooks|uninstall-hooks [--settings FICHERO] | --list RUTA [reps] | --usage [días] | --version");
            std::process::exit(2);
        }
    }
    let out: Out = Arc::new(Mutex::new(std::io::stdout()));
    let mut stdin = std::io::BufReader::with_capacity(256 * 1024, std::io::stdin());
    let mut watchers: HashMap<u32, watch::Watcher> = HashMap::new();
    // Un único receptor por socket (S34): si otro helper ya lo es, esta instancia no declara "hooks" y avisa.
    let mut busy = false;
    let receiver = match hook::Receiver::start({
        let o = out.clone();
        Arc::new(move |ev: &HookEvent| {
            send(
                &o,
                HOOK_EVENT,
                0,
                &serde_json::to_vec(ev).expect("serializar HookEvent"),
            )
        })
    }) {
        hook::Start::Active(r) => Some(r),
        hook::Start::Busy => {
            eprintln!("agm-helper: ya hay otro receptor de hooks activo en {}; esta instancia no recibirá hooks", hook::sock_path().display());
            busy = true;
            None
        }
        hook::Start::Failed(e) => {
            eprintln!("agm-helper: receptor de hooks desactivado: {e}");
            None
        }
    };
    if receiver.is_some() {
        log_claude_version();
    }
    // Si stdin falla o se cierra (app muerta) salimos; los watchers se sueltan.
    loop {
        let f = match Frame::read_from(&mut stdin) {
            Ok(Some(f)) => f,
            // stdin cerrado: salimos ya (sin flush, que podría bloquear con stdout lleno).
            Ok(None) => {
                fsops::shutdown();
                usage::shutdown();
                search::shutdown();
                if let Some(r) = &receiver {
                    r.cleanup();
                }
                std::process::exit(0)
            }
            Err(e) => {
                eprintln!("agm-helper: trama inválida o truncada: {e}");
                std::process::exit(1);
            }
        };
        match f.ty {
            HELLO => {
                // Responde siempre con su versión; la decisión de compatibilidad es de la app.
                let ok = HelloOk {
                    proto: PROTO_VERSION,
                    helper_version: env!("CARGO_PKG_VERSION").into(),
                    features: [
                        Some(FEATURE_READ_FILE),
                        Some(FEATURE_WRITE_FILE),
                        Some(FEATURE_FSOPS),
                        Some(FEATURE_GIT),
                        Some(FEATURE_AGENTS),
                        Some(FEATURE_USAGE),
                        Some(FEATURE_TMUX),
                        Some(FEATURE_STAT),
                        Some(FEATURE_SEARCH),
                        Some(FEATURE_GIT_SHOW),
                        Some(FEATURE_TRANSCRIPTS),
                        Some(FEATURE_CAPTURE),
                        Some(FEATURE_TREE_DEPTH),
                        Some(FEATURE_TREE_IGNORED),
                        Some(FEATURE_ANTIGRAVITY),
                        Some(FEATURE_CLAUDE_EVENTS),
                        Some(FEATURE_CLAUDE_HISTORY),
                        Some(FEATURE_ANTIGRAVITY_EVENTS),
                        Some(FEATURE_ANTIGRAVITY_HISTORY),
                        Some(FEATURE_GEMINI_EVENTS),
                        Some(FEATURE_CODEX_EVENTS),
                        Some(FEATURE_CODEX_HISTORY),
                        Some(FEATURE_CODEX_NOTIFY_PID),
                        Some(FEATURE_OPENCODE_EVENTS),
                        Some(FEATURE_OPENCODE_HISTORY),
                        Some(FEATURE_HELPER_BUILD),
                        receiver.as_ref().map(|_| FEATURE_HOOKS),
                        busy.then_some(FEATURE_HOOKS_BUSY),
                    ]
                    .into_iter()
                    .flatten()
                    .map(String::from)
                    .collect(),
                };
                send(&out, HELLO_OK, f.id, &serde_json::to_vec(&ok).unwrap());
            }
            HELPER_BUILD_REQ => {
                let (o, id) = (out.clone(), f.id);
                std::thread::spawn(move || match helper_build() {
                    Some(hash) => send(&o, HELPER_BUILD_DATA, id, &hash),
                    None => send_error(&o, id, "huella del ejecutable no disponible".into()),
                });
            }
            LIST_TREE => {
                let Ok(req) = serde_json::from_slice::<ListTreeReq>(&f.payload) else {
                    continue;
                };
                let (o, id) = (out.clone(), f.id);
                std::thread::spawn(move || tree::list_tree(&o, id, req));
            }
            WATCH => {
                let Ok(req) = serde_json::from_slice::<WatchReq>(&f.payload) else {
                    continue;
                };
                if !std::path::Path::new(&req.path).is_dir() {
                    send_error(
                        &out,
                        f.id,
                        format!("ruta inexistente o no es un directorio: {}", req.path),
                    );
                    continue;
                }
                match watch::Watcher::start(
                    out.clone(),
                    f.id,
                    &req.path,
                    req.show_ignored == Some(true),
                ) {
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
            WRITE_FILE => {
                let (o, id) = (out.clone(), f.id);
                std::thread::spawn(move || write_file(&o, id, f.payload));
            }
            FS_OP => fsops::fs_op(&out, f.id, &f.payload),
            FS_CANCEL => fsops::fs_cancel(&f.payload),
            GIT_STATUS => gitagents::git_status(&out, f.id, &f.payload),
            AGENTS_LIST => gitagents::agents_list(&out, f.id),
            USAGE_REQ => usage::usage_req(&out, f.id, &f.payload),
            USAGE_CANCEL => usage::usage_cancel(&f.payload),
            TMUX_REQ => tmux::tmux_req(&out, f.id, &f.payload),
            STAT_REQ => stat::stat_req(&out, f.id, &f.payload),
            GIT_SHOW_REQ => gitagents::git_show(&out, f.id, &f.payload),
            TRANSCRIPT_REQ => transcripts::transcript_req(&out, f.id, &f.payload),
            CAPTURE_REQ => capture::capture_req(&out, f.id, &f.payload),
            SEARCH_REQ => search::search_req(&out, f.id, &f.payload),
            SEARCH_CANCEL => search::search_cancel(&f.payload),
            HOOK_DECISION => {
                // Decisión tardía o de una petición ya resuelta: sin efecto.
                if let (Some(r), Ok(d)) = (
                    &receiver,
                    serde_json::from_slice::<HookDecision>(&f.payload),
                ) {
                    r.deliver(&d);
                }
            }
            UNWATCH => {
                watchers.remove(&f.id);
            }
            _ => {} // tipos desconocidos: descartados
        }
    }
}
