#![cfg_attr(windows, windows_subsystem = "windows")]
//! AGCIA (binario `agcia`, crate `agm-app`): arranque que une core y ui. Ventana + primer frame y, tras él, un terminal con `claude` (stories 03 y 05).
//!
//! Opciones: `--cmd <comando>` (por defecto `claude`), `--cwd <ruta Linux>` (por defecto el home de WSL),
//! `<ruta>` abre un archivo o carpeta. `--open <carpeta>` es repetible. `--no-tmux`, `--socket <nombre>` / `--session <nombre>` (tmux; por defecto `agm` / `agm-0`), `--no-term` (solo ventana),
//! `--bench latency [--n 200] [--out <json>]` (latencia NFR-2/3 con QPC interno, S22),
//! `--bench throughput [--reps 5] [--file /tmp/agm100m.txt] [--variant <sufijo>] --out <prefijo.json>` (NFR-5: `cat` 100 MB y `seq`),
//! `--remote-file <fichero>` (solo con `--features test-hooks`; modo remoto de verificación: `w`, `type`, `dump`, `sel`, `copy`, `clip`, `scrollup`, `quit`).
//!
//! Medición: con `AGM_STATS=1` (o `--ready-file <ruta>`) se escribe un JSON con
//! `first_frame_ms` etc. (formato que lee `bench/startup.ps1 -ReadyFile`).
//! `--ready-file` implica medir; `AGM_STATS=1` sin ruta solo lo deja en el log.
#[macro_use]
mod logging;
mod cli_paths;
mod instance;

use agm_core::cli_open::OpenPath;
use agm_core::diag::LockOk;
use std::path::PathBuf;
use std::time::Instant;

/// ms transcurridos desde la creación del proceso (CreateProcess), vía GetProcessTimes.
#[cfg(windows)]
fn since_process_creation_ms() -> f64 {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    unsafe {
        let (mut c, mut e, mut k, mut u) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        let _ = GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u);
        let now = GetSystemTimePreciseAsFileTime();
        let t = |f: FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64;
        (t(now) - t(c)) / 10_000.
    }
}
#[cfg(not(windows))]
fn since_process_creation_ms() -> f64 {
    0.
}

/// Fuentes OFL embebidas (story 22; licencias y orígenes en `assets/fonts/NOTICE.md`).
fn font_config() -> agm_ui::fonts::FontConfig {
    macro_rules! ttf {
        ($n:literal) => {
            include_bytes!(concat!("../assets/fonts/", $n)) as &'static [u8]
        };
    }
    agm_ui::fonts::FontConfig {
        bytes: agm_ui::fonts::FontBytes {
            ui_first: vec![
                ttf!("SpaceGrotesk-Regular.ttf"),
                ttf!("SpaceGrotesk-Medium.ttf"),
            ],
            ui_late: vec![ttf!("SpaceGrotesk-Bold.ttf")],
            mono: vec![
                ttf!("JetBrainsMonoNLNerdFontMono-Regular.ttf"),
                ttf!("JetBrainsMonoNLNerdFontMono-Bold.ttf"),
            ],
        },
        terminal_nerd: TERMINAL_NERD_FONT,
        log: std::sync::Arc::new(|s| log!("{s}")),
    }
}

/// Puerta de latencia A10 (architecture §8.1): `true` = la Nerd Font es la fuente del terminal. Decisión medida de la
/// story 22 en `bench/results/` (ver `docs/compat-tui.md`). `AGM_TERM_FONT=cascadia|nerd` la anula solo para medir.
const TERMINAL_NERD_FONT: bool = true;

const HELP: &str = "AGCIA: gestor multiproyecto de terminales (WSL + tmux)\n\nUso: agcia [opciones] [--] [ruta ...]\n\nCada ruta abre un archivo o una carpeta. Por ejemplo: agcia .\nOpciones: --open <carpeta>, --cmd <comando>, --cwd <ruta>, --no-tmux, --no-term, --version, --licenses, --register-notifications, --uninstall-notifications, --help\n";

/// Avisos y licencias de las fuentes embebidas (OFL 1.1, MIT, Apache 2.0, CC BY 4.0); `agcia --licenses` los imprime.
/// Incluye también los avisos del resaltado de sintaxis (story 54: two-face/bat/syntect y gramáticas), del `THIRD-PARTY-LICENSES` de la raíz.
const THIRD_PARTY_LICENSES: &str = concat!(
    include_str!("../assets/fonts/THIRD-PARTY-LICENSES.txt"),
    "\n\n",
    include_str!("../../../THIRD-PARTY-LICENSES")
);

/// El exe es del subsistema Windows y usa la consola del invocador para la CLI.
fn attach_parent_console() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

fn print_info(text: &str) {
    attach_parent_console();
    // Una tubería cerrada no debe provocar un pánico (QA 17 obs. 1).
    use std::io::Write;
    let _ = std::io::stdout().write_all(text.as_bytes());
}

fn cli_fail(error: &str) -> ! {
    use std::io::Write;
    attach_parent_console();
    let _ = writeln!(std::io::stderr(), "AGCIA: {error}");
    std::process::exit(2);
}

/// Opciones de `--bench throughput` y del modo remoto (el bench y el modo remoto solo existen con `test-hooks`).
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
struct Tp {
    reps: usize,
    file: String,
    variant: String,
    #[cfg(feature = "test-hooks")]
    remote: Option<PathBuf>,
}

/// `C:\a\b` -> `/mnt/c/a/b` (ruta de WSL); la traducción vive en `agm_core::model`.
fn win_to_wsl(p: &std::path::Path) -> Option<String> {
    agm_core::model::to_wsl("", &p.to_string_lossy())
}

/// `tmux/agm.conf` del repo/instalación, buscado junto al exe y en sus padres (target/release -> raíz del repo).
fn find_tmux_conf() -> Option<String> {
    let mut d = std::env::current_exe().ok()?;
    for _ in 0..4 {
        d.pop();
        let c = d.join("tmux").join("agm.conf");
        if c.exists() {
            return win_to_wsl(&c);
        }
    }
    None
}

/// Distro de WSL: `distro` de `config.toml` o `Ubuntu`. Se fija una vez en el arranque.
static DISTRO: std::sync::OnceLock<String> = std::sync::OnceLock::new();
fn distro() -> &'static str {
    DISTRO.get().map(|s| s.as_str()).unwrap_or("Ubuntu")
}

/// Sesiones tmux que la app restauró de `state.json` en este arranque (story 11): se consumen al abrir cada panel.
static RESTORED: std::sync::Mutex<std::collections::BTreeSet<String>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

/// La sesión de la pestaña también aparece en el layout. Solo se consume una vez,
/// incluso si más adelante se reutiliza el nombre para un panel nuevo.
fn take_restored(session: &str) -> bool {
    RESTORED.lock_ok().remove(session)
}

/// Sesiones vivas del servidor tmux del socket (nombre + carpeta). Sin servidor o sin wsl: lista vacía.
#[cfg(windows)]
fn list_live(socket: &str) -> Vec<agm_core::model::LiveSession> {
    let out = agm_core::wsl::exec_command(
        distro(),
        &[
            "tmux",
            "-L",
            socket,
            "list-sessions",
            "-F",
            agm_core::model::LIVE_FORMAT,
        ],
    )
    .output();
    match out {
        Ok(o) if o.status.success() => {
            agm_core::model::parse_live(&String::from_utf8_lossy(&o.stdout))
        }
        _ => Vec::new(),
    }
}
#[cfg(not(windows))]
fn list_live(_: &str) -> Vec<agm_core::model::LiveSession> {
    Vec::new()
}

/// Sondeo de apertura de una carpeta (story 94, FR-71): comprueba que existe y trae las sesiones tmux vivas con UNA sola
/// invocación de `wsl.exe` (`agm_core::wslprobe`). Corre SIEMPRE en un hilo de fondo (nunca en el de UI).
/// Ruta Linux: directorio y sesiones en WSL; WSL caído o lento = `Err` (la pestaña muestra el error). Ruta de Windows:
/// `is_dir` local y WSL solo para las sesiones (para no reenganchar la de otra carpeta homónima); si WSL falla se abre
/// igualmente con la lista vacía (como antes: lo validará la ConPTY).
#[cfg_attr(not(windows), allow(dead_code))]
fn probe_open(socket: &str, path: &str) -> Result<agm_core::wslprobe::OpenProbe, String> {
    use agm_core::wslprobe::{open_probe, OpenProbe, RealWsl};
    // Solo con `test-hooks`: simula un WSL lento (prueba real de la story 94).
    #[cfg(feature = "test-hooks")]
    if let Some(ms) = std::env::var("AGM_TEST_PROBE_DELAY_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
    {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
    let p = path.trim();
    let runner = RealWsl {
        distro: distro().to_string(),
    };
    #[cfg(windows)]
    let unc = if cli_paths::is_wsl_unc(std::path::Path::new(p)) {
        Some(
            agm_core::model::to_wsl(distro(), p)
                .ok_or_else(|| format!("ruta no disponible en WSL: {p}"))?,
        )
    } else {
        None
    };
    #[cfg(not(windows))]
    let unc: Option<String> = None;
    if let Some(path) = unc.as_deref().or_else(|| p.starts_with('/').then_some(p)) {
        let r = open_probe(&runner, distro(), socket, Some(path))?;
        return if r.dir_ok {
            Ok(r)
        } else {
            Err(format!("la carpeta no existe: {p}"))
        };
    }
    if agm_core::wsl::has_control(p) || !std::path::Path::new(p).is_dir() {
        return Err(format!("la carpeta no existe: {p}"));
    }
    Ok(
        open_probe(&runner, distro(), socket, None).unwrap_or_else(|e| {
            log!("sondeo de apertura de {p}: {e}; se abre sin lista de sesiones");
            OpenProbe {
                dir_ok: true,
                live: Vec::new(),
            }
        }),
    )
}

/// Carpetas de `--open` a abrir: recortadas, sin vacías ni repetidas (misma carpeta canónica, `folders::key`).
fn pending_open_paths(open: &[String]) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for f in open {
        let f = f.trim();
        if f.is_empty() {
            continue;
        }
        let k = agm_core::folders::key(f).unwrap_or_else(|| f.to_string());
        if !seen.contains(&k) {
            seen.push(k);
            out.push(f.to_string());
        }
    }
    out
}

/// Arranque (stories 07/08): lee `state.json` y `config.toml`, decide las pestañas (`model::plan_launch`:
/// CLI > state.json > config.toml > defecto; una pestaña por CLI es efímera y no se persiste) y añade las
/// carpetas de `--open`. Devuelve el plan y el directorio de estado donde persistir (si procede).
fn resolve_launch(
    cli: agm_core::model::Cli,
    open: &[String],
    has_positional: bool,
    no_term: bool,
) -> (agm_core::model::Launch, Option<PathBuf>) {
    use agm_core::state;
    let dir = state::state_dir();
    let (cfg, loaded) = match &dir {
        Some(d) => {
            // Story 103 (FR-83): validación campo a campo; cada aviso a agm.log y un único toast al arrancar (S285).
            let (cfg, mut issues) = agm_core::settings::load_config_checked(d);
            // Story 107 (FR-90 b): atajos reasignados de `[keys]`. Lo inválido (reservado, AltGr, conflicto, comando
            // desconocido) usa el defecto con aviso, como el resto de campos; la tabla efectiva rige desde el primer frame.
            let (keymap, key_issues) = agm_core::shortcuts::KeyMap::from_config(&cfg.keys);
            agm_core::shortcuts::set_active(keymap);
            issues.extend(
                key_issues
                    .into_iter()
                    .map(|(k, r)| agm_core::settings::ConfigIssue::new(k, r)),
            );
            if !issues.is_empty() {
                for i in &issues {
                    log!("config.toml: {i}");
                }
                agm_core::settings::set_startup_notice(agm_core::settings::issues_summary(&issues));
            }
            (cfg, state::load(d))
        }
        None => (
            state::Config::default(),
            state::Loaded {
                state: state::State::default(),
                existed: false,
                bad_copy: None,
            },
        ),
    };
    if let Some(d) = &cfg.distro {
        let _ = DISTRO.set(d.clone());
    }
    // Story 105 (S216): zoom de fuente inicial (`font_px`, ya validado) y escritor de ajustes para persistir cada cambio.
    agm_ui::zoom::init(dir.as_deref(), cfg.font_px, |e| log!("config.toml: {e}"));
    // Story 103 (S213): el tema se fija ANTES de abrir la ventana, así el primer frame ya lo usa (sin parpadeo).
    if let Some(t) = cfg.theme {
        agm_theme::set_active(t);
    }
    // Story 104/112: «No molestar» arranca con lo guardado (lo consulta el ToastHost antes de cada aviso).
    agm_ui::set_dnd(cfg.dnd.unwrap_or(false));
    // Story 158 (FR-112): confirmar pegado multilínea (por defecto sí).
    agm_ui::set_paste_confirm(cfg.paste_confirm_on());
    // Story 114: «Ocultar ignorados» y patrones ocultos del árbol (ya validados) rigen desde el primer árbol.
    agm_ui::init_tree_filter(
        cfg.hide_ignored,
        cfg.hidden_patterns.as_deref(),
        &cfg.projects,
    );
    if let Some(b) = &loaded.bad_copy {
        log!(
            "state.json ilegible: copia en {}; se arranca con estado vacío",
            b.display()
        );
    }
    let mut l = agm_core::model::plan_launch(&cli, &loaded.state, &cfg, loaded.existed);
    for w in &l.warnings {
        log!("{w}");
    }
    if l.persist && loaded.existed {
        // Story 177: solo las sesiones restauradas exigen una referencia si tmux las perdió.
        let mut r = RESTORED.lock_ok();
        for t in &l.ws.tabs {
            r.insert(t.session.clone());
            r.extend(
                t.layout
                    .iter()
                    .flat_map(|ly| ly.panes.iter().map(|p| p.session.clone())),
            );
        }
    }
    if (has_positional || !open.is_empty()) && l.persist && l.ws.tabs.len() == 1 && !loaded.existed
    {
        l.ws.tabs.clear(); // la pestaña por defecto sobra si el usuario pide carpetas concretas
    }
    // Story 94 (FR-71): ni `check_dir` ni `list_live` aquí (ejecutarían `wsl.exe` antes de la ventana). Las carpetas de
    // `--open` quedan pendientes; la UI las valida y las abre en segundo plano tras el primer fotograma.
    l.pending_open = pending_open_paths(open);
    log!(
        "estado: dir={dir:?} pestañas={} activa={} socket={} persistir={}",
        l.ws.tabs.len(),
        l.ws.active,
        l.socket,
        l.persist
    );
    let persist_dir = if l.persist && !no_term { dir } else { None };
    if let Some(d) = &persist_dir {
        if let Err(e) = state::save(d, &l.ws.to_state(&l.socket)) {
            log!("no se pudo guardar state.json: {e}");
        }
    }
    (l, persist_dir)
}

#[cfg(feature = "test-hooks")]
fn pct(v: &[f64], p: f64) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let r = p / 100. * (s.len() - 1) as f64;
    let (lo, hi) = (r.floor() as usize, r.ceil() as usize);
    s[lo] + (s[hi] - s[lo]) * (r - lo as f64)
}

#[cfg(feature = "test-hooks")]
fn arr(v: &[f64]) -> String {
    format!(
        "[{}]",
        v.iter()
            .map(|x| format!("{x:.3}"))
            .collect::<Vec<_>>()
            .join(",")
    )
}

fn main() {
    let t_main = Instant::now();
    let mut ready_file: Option<PathBuf> = None;
    let (mut cmd, mut cwd, mut socket, mut session) = (
        None::<String>,
        None::<String>,
        None::<String>,
        None::<String>,
    );
    let mut open: Vec<String> = Vec::new();
    let mut positional = Vec::new();
    let (mut no_tmux, mut no_term, mut bench, mut bench_n, mut out) =
        (false, false, None::<String>, 200usize, None::<PathBuf>);
    let (mut reps, mut big_file, mut variant, mut remote) = (
        5usize,
        "/tmp/agm100m.txt".to_string(),
        String::new(),
        None::<PathBuf>,
    );
    #[cfg(not(feature = "test-hooks"))]
    let _ = &mut remote;
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--version" | "-V" => {
                return print_info(&format!("AGCIA {}\n", env!("CARGO_PKG_VERSION")))
            }
            "--help" | "-h" => return print_info(HELP),
            "--licenses" => return print_info(THIRD_PARTY_LICENSES),
            // Story 31: registro/retirada del AUMID `AGCIA` de las notificaciones (HKCU; idempotentes).
            "--register-notifications" => {
                return print_info(&format!(
                    "{}\n",
                    agm_ui::register_notifications().unwrap_or_else(|e| format!("error: {e}"))
                ))
            }
            "--uninstall-notifications" => {
                return print_info(&format!(
                    "{}\n",
                    agm_ui::unregister_notifications().unwrap_or_else(|e| format!("error: {e}"))
                ))
            }
            "--ready-file" => ready_file = it.next().map(PathBuf::from),
            "--cmd" => cmd = it.next().or(cmd),
            "--cwd" => cwd = it.next().or(cwd),
            "--socket" => socket = it.next().or(socket),
            "--session" => session = it.next().or(session),
            "--open" => open.extend(it.next()),
            "--no-tmux" => no_tmux = true,
            "--no-term" => no_term = true,
            "--bench" => bench = it.next(),
            "--n" => bench_n = it.next().and_then(|v| v.parse().ok()).unwrap_or(bench_n),
            "--out" => out = it.next().map(PathBuf::from),
            "--reps" => reps = it.next().and_then(|v| v.parse().ok()).unwrap_or(reps),
            "--file" => big_file = it.next().unwrap_or(big_file),
            "--variant" => variant = it.next().unwrap_or(variant),
            #[cfg(feature = "test-hooks")]
            "--remote-file" => remote = it.next().map(PathBuf::from),
            "--" => {
                positional.extend(it);
                break;
            }
            _ if a.starts_with('-') => cli_fail(&format!("opción desconocida: {a}")),
            _ => positional.push(a),
        }
    }
    if no_term && !positional.is_empty() {
        cli_fail("--no-term impide abrir archivos y carpetas");
    }
    let profile = agm_core::state::state_dir();
    let requested = if positional.is_empty() {
        Vec::new()
    } else {
        let configured = profile
            .as_deref()
            .and_then(|dir| agm_core::settings::load_config_checked(dir).0.distro);
        match cli_paths::resolve(&positional, configured.as_deref().unwrap_or("Ubuntu")) {
            Ok(paths) => paths,
            Err(err) => cli_fail(&err),
        }
    };
    let (mut open_tx, open_rx) = futures::channel::mpsc::channel(32);
    let has_positional = !requested.is_empty();
    if has_positional {
        open_tx
            .try_send(requested.clone())
            .expect("cola de apertura inicial vacía");
    }
    let normal =
        !no_term && cmd.is_none() && cwd.is_none() && socket.is_none() && session.is_none();
    let _primary = match profile.as_deref().filter(|_| normal) {
        Some(dir) => {
            let mut request: Vec<_> = pending_open_paths(&open)
                .into_iter()
                .map(OpenPath::Folder)
                .collect();
            request.extend(requested);
            let sender = std::sync::Mutex::new(open_tx);
            match instance::route(dir, &request, move |paths| {
                sender.lock_ok().try_send(paths).is_ok()
            }) {
                Ok(instance::Route::Forwarded) => return,
                Ok(instance::Route::Primary(primary)) => Some(primary),
                Err(err) => cli_fail(&format!("no se pudo abrir en AGCIA: {err}")),
            }
        }
        None => None,
    };
    logging::init();
    // Story 87 (FR-76): todo pánico (hilos, `Task` de GPUI) deja traza en agm.log; antes de crear la ventana.
    agm_core::diag::install_panic_hook(|t| log!("{t}"));
    #[cfg(windows)]
    agm_core::diag::install_seh_logger(|t| log!("{t}"));
    agm_core::ptywriter::set_log(|t| log!("{t}"));
    agm_core::term::set_clipboard_log(|t| log!("{t}"));
    // Story 07: precedencia CLI > state.json > config.toml > defecto. La sesión tmux guardada se reengancha con `new -A`.
    let (launch, persist_dir) = resolve_launch(
        agm_core::model::Cli {
            cmd,
            cwd,
            socket,
            session,
        },
        &open,
        has_positional,
        no_term,
    );
    let stats = std::env::var("AGM_STATS")
        .map(|v| v == "1")
        .unwrap_or(false)
        || ready_file.is_some();
    // Desfase CreateProcess -> main(): ahora - tiempo de proceso - tiempo desde main.
    let cp_to_main = since_process_creation_ms() - t_main.elapsed().as_secs_f64() * 1000.;
    log!("arranque: main() a {cp_to_main:.1} ms de CreateProcess");

    let term = if no_term {
        None
    } else {
        Some(term_config(
            t_main,
            launch,
            persist_dir,
            no_tmux,
            bench,
            bench_n,
            out,
            Tp {
                reps,
                file: big_file,
                variant,
                #[cfg(feature = "test-hooks")]
                remote,
            },
        ))
    };
    agm_ui::run(agm_ui::UiOptions {
        term,
        open_requests: (!no_term).then_some(open_rx),
        title: "AGCIA".into(),
        fonts: Some(font_config()),
        t_main,
        on_stats: if stats {
            Some(Box::new(|n| {
                log!(
                    "stats renders={n} wakeups={} driver_wakeups={} reducir_animaciones={}",
                    agm_core::motion::wakeups(),
                    agm_core::panel_driver::wakeups_total(),
                    agm_core::motion::reduce()
                )
            }))
        } else {
            None
        },
        on_first_frame: Box::new(move |m| {
            let from_cp = cp_to_main + m.first_frame_ms;
            log!(
                "primer frame: {:.1} ms desde main, {from_cp:.1} ms desde CreateProcess",
                m.first_frame_ms
            );
            if !stats {
                return;
            }
            let json = format!(
                "{{\"samples\":[{from_cp:.2}],\"first_frame_ms\":[{:.2}],\"first_frame_from_cp_ms\":[{from_cp:.2}],\"window_created_ms\":[{:.2}],\"first_render_ms\":[{:.2}],\"cp_to_main_ms\":[{cp_to_main:.2}]}}",
                m.first_frame_ms, m.window_created_ms, m.first_render_ms
            );
            if let Some(p) = &ready_file {
                let tmp = p.with_extension("tmp");
                if std::fs::write(&tmp, &json).is_ok() {
                    let _ = std::fs::rename(&tmp, p);
                }
            }
            log!("stats {json}");
        }),
    });
    log!("salida limpia");
}

/// La simulación de QA cubre inicio, restauración y reinicio desde la banda de panel muerto.
#[cfg(windows)]
fn panel_launch_line(cmd: &str, restored: bool, first_args: &[String]) -> String {
    #[cfg(feature = "test-hooks")]
    if std::env::var_os("AGM_TEST_FAKE_CLAUDE").is_some() {
        let unavailable = std::env::var("AGM_TEST_UNAVAILABLE_ID").ok();
        return agm_core::recover::simulated_launch_line(
            cmd,
            restored,
            first_args,
            unavailable.as_deref(),
        );
    }
    agm_core::recover::launch_line(cmd, restored, first_args)
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
fn term_config(
    t_main: Instant,
    launch: agm_core::model::Launch,
    persist_dir: Option<PathBuf>,
    no_tmux: bool,
    bench: Option<String>,
    bench_n: usize,
    out: Option<PathBuf>,
    tp: Tp,
) -> agm_ui::WorkspaceConfig {
    use agm_core::conpty::{ConPty, ConptyApi};
    use agm_core::model::Tab;
    use agm_core::pty::{tmux_attach_argv, tmux_pane_argv, Spec};
    use agm_core::session::TermSession;
    use std::sync::Arc;
    let agm_core::model::Launch {
        ws,
        socket,
        cmd,
        pending_open: open_on_start,
        ..
    } = launch;
    let conf = find_tmux_conf();
    log!(
        "terminal: {} pestaña(s) tmux={} conf={conf:?}",
        ws.tabs.len(),
        !no_tmux
    );
    // Benchmarks y modo remoto (story 06) solo aplican a la primera pestaña que se abra.
    // Sin `test-hooks` el binario no incluye el bench: `--bench`/`--n`/`--out` se aceptan pero se ignoran.
    #[cfg(not(feature = "test-hooks"))]
    let _ = (bench, bench_n, out, tp);
    #[cfg(feature = "test-hooks")]
    let first = Arc::new(std::sync::Mutex::new(Some((bench, bench_n, out, tp))));
    let sock = socket.clone();
    // Un helper por distro para todo (árbol, Panel y scrollback de tmux, story 71): el pool se crea una vez.
    let pool = helper_pool();
    // Story 71: canal de scrollback compartido por todos los paneles (un único aviso de modo degradado por app).
    let scroll_route = agm_core::tmuxscroll::ScrollRoute::wsl(
        pool.clone(),
        distro(),
        &socket,
        Box::new(|s: &str| log!("barra de terminal: {s}")),
    );
    let (pool_links, pool_capture) = (pool.clone(), pool.clone());
    let make_term: Box<dyn Fn(&Tab) -> agm_ui::TermConfig> = Box::new(move |tab: &Tab| {
        let (cmd, cwd, session) = (tab.cmd.clone(), tab.cwd.clone(), tab.session.clone());
        let launch_agent = agm_core::termpaste::launch_agent(&cmd);
        // Argumentos transitorios de Historial o reconstruidos del ID guardado de este panel.
        let first_args = tab.first_args.clone();
        let drop_dir = cwd.clone();
        let (socket, conf) = (sock.clone(), conf.clone());
        log!("terminal: sesion={session}");
        #[cfg(feature = "test-hooks")]
        let cmd_name = cmd.clone();
        // QA 24 D8: marca única de este lanzamiento para la línea de «proceso terminado» de tmux.
        let nonce = agm_core::empty::new_nonce();
        let nonce_cfg = nonce.clone();
        let restored = take_restored(&session);
        let resume_attempt = ((restored || !first_args.is_empty())
            && agm_core::recover::is_agent_cmd(&cmd))
        .then_some(!first_args.is_empty());
        #[cfg(feature = "test-hooks")]
        let quiet_ms = if cmd == "claude" { 4000 } else { 1500 };
        // Story 19: un arrastre iniciado en este terminal que acaba fuera lo deja en modo copia de tmux; el core lo cancela
        // (`send-keys -X cancel` por wsl.rs, solo si `#{pane_in_mode}`=1). Sin tmux no hay nada que cancelar.
        let is_dead: Option<agm_ui::DeadProbe> = (!no_tmux).then(|| {
            let (sock, sess) = (socket.clone(), session.clone());
            Arc::new(move || agm_core::sessions::pane_is_dead(distro(), &sock, &sess))
                as agm_ui::DeadProbe
        });
        let cancel_copy: Option<Arc<dyn Fn() + Send + Sync>> = (!no_tmux).then(|| {
            let (sock, sess) = (sock.clone(), session.clone());
            Arc::new(move || {
                agm_core::sessions::cancel_copy_mode(distro(), &sock, &sess, &|s| log!("{s}"));
            }) as Arc<dyn Fn() + Send + Sync>
        });
        let (sess_for_ops, sock_for_ops) = (session.clone(), socket.clone());
        let launch =
            move |cols: u16, rows: u16, notify: Arc<dyn Fn() + Send + Sync>, reattach: bool| {
                let api = ConptyApi::load()?;
                let argv = if reattach {
                    // «Recuperar terminal» solo vuelve a conectar el cliente. El ID del primer
                    // arranque ya puede haber cambiado por un reinicio explícito del panel.
                    tmux_attach_argv(&socket, &session)
                } else {
                    // new -A decide de forma atómica: conserva el proceso si sigue vivo o ejecuta
                    // la reanudación exacta si desapareció. Una lista de sesiones podría caducar.
                    let line = panel_launch_line(&cmd, restored, &first_args);
                    let sh = ["bash", "-lc", &line];
                    if no_tmux {
                        sh.iter().map(|s| s.to_string()).collect()
                    } else {
                        let attach = restored || first_args.is_empty();
                        tmux_pane_argv(
                            &socket,
                            conf.as_deref(),
                            &session,
                            &cwd,
                            &sh,
                            &nonce,
                            attach,
                        )
                    }
                };
                let mut spec = Spec::new(cols, rows, cwd.clone(), argv);
                spec.distro = distro().to_string();
                // Story 91 (P8): con tmux el scrollback es el de tmux; el historial de alacritty es 0.
                TermSession::open_with(
                    cols,
                    rows,
                    (!no_tmux).then_some(0),
                    notify,
                    Box::new(move |d, e| ConPty::open(&api, &spec, d, e)),
                )
            };
        let launch = Arc::new(launch);
        let open: agm_ui::Opener = {
            let launch = launch.clone();
            Box::new(move |cols, rows, notify| launch(cols, rows, notify, false))
        };
        // Story 82 (§13.3): cwd del panel (`pane_current_path` + `$HOME`) por tmux, para `TmuxOps::cwd` y el resolvedor de enlaces.
        let cwd_fn = (!no_tmux).then(|| scroll_route.cwd_for_session(&sess_for_ops));
        let link = {
            use agm_core::tree::Root;
            let tab_root = Root::for_tab(distro(), &tab.cwd, &tab.origin);
            let root = match &tab_root {
                Some(Root::Wsl { path, .. }) => path.clone(),
                Some(Root::Local { path }) => {
                    agm_core::model::to_wsl(distro(), path).unwrap_or_default()
                }
                None => String::new(),
            };
            Some(agm_ui::LinkCfg {
                backend: Arc::new(agm_core::linkcheck::HelperBackend::new(
                    pool_links.clone(),
                    distro(),
                    cwd_fn.clone(),
                )),
                root,
                tab_root,
                distro: distro().to_string(),
            })
        };
        let tmux_ops: Option<agm_ui::TmuxOps> = (!no_tmux).then(|| {
            let scroll = scroll_route.for_session(&sess_for_ops);
            let paste_context = scroll_route.paste_for_session(&sess_for_ops);
            let cwd = cwd_fn.clone().expect("cwd_fn con tmux");
            let route = scroll_route.clone();
            let (sock_a, sess_a, sock_b, sess_b, sock_c, sess_c) = (
                sock_for_ops.clone(),
                sess_for_ops.clone(),
                sock_for_ops.clone(),
                sess_for_ops.clone(),
                sock_for_ops,
                sess_for_ops,
            );
            let pool_c = pool_capture.clone();
            agm_ui::TmuxOps {
                scroll,
                paste_context,
                degraded: Arc::new(move || route.degraded()),
                cwd,
                probe_copy: Arc::new(move || {
                    agm_core::sessions::probe_copy_mode(distro(), &sock_a, &sess_a)
                }),
                recover: Arc::new(move || {
                    agm_core::sessions::recover_session(distro(), &sock_b, &sess_b, &|s| {
                        log!("{s}")
                    })
                }),
                reopen: Arc::new(move |cols, rows, notify| launch(cols, rows, notify, true)),
                capture: Arc::new(move |query: &str, case_sensitive: bool| {
                    let req = agm_proto::CaptureReq {
                        socket: sock_c.clone(),
                        session: sess_c.clone(),
                        query: query.to_string(),
                        case_sensitive,
                    };
                    pool_c
                        .capture(distro(), &req)
                        .map_err(|e| agm_core::termsearch::classify(&e))
                }),
            }
        });
        #[cfg(feature = "test-hooks")]
        let Some((bench, bench_n, out, tp)) = first.lock_ok().take() else {
            return agm_ui::TermConfig {
                open,
                launch_agent,
                resume_attempt,
                t_main,
                log: Arc::new(|s| log!("{s}")),
                bench: None,
                throughput: None,
                #[cfg(feature = "test-hooks")]
                remote: None,
                cancel_copy,
                is_dead,
                nonce: nonce_cfg.clone(),
                tmux: tmux_ops,
                drop_dir: drop_dir.clone(),
                link: link.clone(),
            };
        };
        #[cfg(feature = "test-hooks")]
        let (cmd_name_t, out_t) = (cmd_name.clone(), out.clone());
        #[cfg(feature = "test-hooks")]
        let bench_spec = match bench.as_deref() {
            Some("latency") => Some(agm_ui::BenchSpec {
                n: bench_n,
                quiet_ms,
                done: Box::new(move |r| {
                    let (t, p, a) = (&r.total_ms, &r.pty_ms, &r.app_ms);
                    let json = format!(
                    "{{\"scenario\":\"latency\",\"cmd\":\"{cmd_name}\",\"n\":{},\"timeouts\":{},\"note\":\"{}\",\"total_p50\":{:.3},\"total_p95\":{:.3},\"pty_p50\":{:.3},\"pty_p95\":{:.3},\"app_p50\":{:.3},\"app_p95\":{:.3},\"total_ms\":{},\"pty_ms\":{},\"app_ms\":{}}}",
                    t.len(), r.timeouts, r.note, pct(t, 50.), pct(t, 95.), pct(p, 50.), pct(p, 95.), pct(a, 50.), pct(a, 95.), arr(t), arr(p), arr(a),
                );
                    log!("bench latency: total p50 {:.2} ms, app p50 {:.2} ms, pty p50 {:.2} ms (n={}, timeouts={})", pct(t, 50.), pct(a, 50.), pct(p, 50.), t.len(), r.timeouts);
                    if let Some(p) = &out {
                        let _ = std::fs::write(p, json);
                    }
                }),
            }),
            _ => None,
        };
        // NFR-5: `cat` de 100 MB (`--file`, por defecto /tmp/agm100m.txt) y `seq 1 5000000`. `__DO""NE__` evita que el eco del
        // comando coincida con el marcador. Un JSON por caso: `<out sin .json>-<caso>[-variant].json`.
        #[cfg(feature = "test-hooks")]
        let throughput_spec = (bench.as_deref() == Some("throughput")).then(|| {
        let (file, variant) = (tp.file.clone(), tp.variant.clone());
        let (out, cmd_name) = (out_t, cmd_name_t);
        agm_ui::ThroughputSpec {
            reps: tp.reps,
            cases: vec![
                ("cat".to_string(), format!("cat {file}; echo __DO\"\"NE__\r")),
                ("seq".to_string(), "seq 1 5000000; echo __DO\"\"NE__\r".to_string()),
            ],
            quiet_ms,
            done: Box::new(move |cases| {
                let route = if no_tmux { "sin tmux" } else { "con tmux" };
                for c in &cases {
                    let notes = format!("agcia --bench throughput ({route}, cmd={cmd_name}); tiempo = escribir el comando hasta el primer paint tras ver el marcador; fps = paints/tiempo; p99 = intervalo entre paints dentro de la repeticion");
                    let v = if variant.is_empty() { c.name.clone() } else { format!("{}-{variant}", c.name) };
                    let json = c.json(&v, &notes);
                    log!("bench throughput {v}: n={} fallos={} total_p50={:.0} ms fps_p50={:.1} p99_frame_p50={:.2} ms (p95 {:.2}) max_frame_p50={:.1} ms {:.1} MB/s",
                        c.total_ms.len(), c.failed, agm_ui::pct(&c.total_ms, 50.), agm_ui::pct(&c.fps, 50.), agm_ui::pct(&c.p99_frame_ms, 50.), agm_ui::pct(&c.p99_frame_ms, 95.), agm_ui::pct(&c.max_frame_ms, 50.), agm_ui::pct(&c.mb_per_s, 50.));
                    if let Some(p) = &out {
                        let stem = p.with_extension("");
                        let f = format!("{}-{v}.json", stem.to_string_lossy());
                        let _ = std::fs::write(f, json);
                    }
                }
            }),
        }
    });
        agm_ui::TermConfig {
            open,
            launch_agent,
            resume_attempt,
            t_main,
            log: Arc::new(|s| log!("{s}")),
            #[cfg(feature = "test-hooks")]
            bench: bench_spec,
            #[cfg(feature = "test-hooks")]
            throughput: throughput_spec,
            #[cfg(feature = "test-hooks")]
            remote: tp.remote,
            cancel_copy,
            is_dead,
            nonce: nonce_cfg,
            tmux: tmux_ops,
            drop_dir,
            link,
        }
    });
    let live_sock = socket.clone();
    let live: Arc<dyn Fn() -> Vec<agm_core::model::LiveSession> + Send + Sync> =
        Arc::new(move || list_live(&live_sock));
    let sock = socket.clone();
    let persist_dir_for_tracker = persist_dir.clone();
    // Story 43: favoritas/recientes solo si la sesión persiste (no en CLI efímeras ni sin terminal).
    let folders = persist_dir
        .as_deref()
        .map(|d| Arc::new(agm_core::folders::FolderStore::open(d)));
    // Story 156 (FR-106): biblioteca de plantillas, solo si la sesión persiste (misma carpeta de estado que `folders.json`).
    let library = persist_dir
        .as_deref()
        .map(|d| Arc::new(agm_core::library::LibraryStore::open(d)));
    // Story 165 (FR-107): colas de prompts por sesión (`queues.json`), en la misma carpeta de estado.
    let queues = persist_dir
        .as_deref()
        .map(|d| Arc::new(agm_core::promptq::QueueStore::open(d)));
    // Story 162 (FR-110): confianza por sha256 de `.agcia/tasks.toml`, solo si la sesión persiste.
    let tasks_trust = persist_dir
        .as_deref()
        .map(|d| Arc::new(agm_core::tasks::TrustStore::open(d)));
    // Story 44: existencia de las carpetas del menú «Archivo» (caché 30 s; el lote de WSL corre en un hilo de fondo).
    let exist_cache = Arc::new(std::sync::Mutex::new(
        agm_core::folders::ExistCache::default(),
    ));
    let exists: Arc<dyn Fn(&[String]) -> Vec<bool> + Send + Sync> =
        Arc::new(move |paths: &[String]| exist_cache.lock_ok().check_real(distro(), paths));
    // Story 93 (FR-77): el estado se serializa y escribe en un hilo escritor con coalescencia; la UI solo clona.
    let writer = persist_dir.as_ref().map(|d| {
        Arc::new(agm_core::state::StateWriter::new(d, |e| {
            log!("{e}");
        }))
    });
    // Story 104 (FR-83): «Ajustes» guarda `config.toml` por un escritor coalescente propio (S284). Su vaciado al salir va
    // junto al del estado (pendiente de QA 103): un cambio recién hecho no se pierde al cerrar la ventana.
    let settings = agm_core::state::state_dir().map(|d| {
        let writer = Arc::new(agm_core::settings::ConfigWriter::new(&d, |e| log!("{e}")));
        agm_ui::SettingsConfig { dir: d, writer }
    });
    let config_writer = settings.as_ref().map(|s| s.writer.clone());
    let flush_writer = writer.clone();
    let flush: Arc<dyn Fn()> = Arc::new(move || {
        agm_ui::zoom::flush(); // config.toml (font_px): guardado final
        if let Some(w) = &flush_writer {
            if !w.flush(agm_core::state::FLUSH_TIMEOUT) {
                log!("state.json: el guardado final no terminó en 2 s");
            }
        }
        if let Some(w) = &config_writer {
            if !w.flush(agm_core::state::FLUSH_TIMEOUT) {
                log!("config.toml: el guardado final no terminó en 2 s");
            }
        }
    });
    let persist: Arc<dyn Fn(&agm_core::model::Workspace)> = Arc::new(move |w| {
        if let Some(wr) = &writer {
            wr.submit(w.to_state(&sock));
        }
    });
    // Cerrar una pestaña o un panel mata sus sesiones (story 19); cerrar la ventana no mata nada. El kill corre en
    // hilos de fondo con tiempo límite de 10 s (`agm_core::sessions`); el conjunto "en vuelo" vive en `tracker`.
    let kill_sock = socket.clone();
    let kill: agm_core::sessions::Killer = Arc::new(move |session: &str| {
        // Solo con `test-hooks`: retrasa el kill para observar el nombre "en vuelo" de forma determinista (e2e de la story 19).
        #[cfg(feature = "test-hooks")]
        if let Some(ms) = std::env::var("AGM_TEST_KILL_DELAY_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
        {
            std::thread::sleep(std::time::Duration::from_millis(ms));
        }
        agm_core::sessions::kill_session(distro(), &kill_sock, session, &|s| log!("{s}"))
    });
    let tracker = agm_core::sessions::KillTracker::new(&socket, persist_dir_for_tracker.as_deref());
    let probe_sock = socket.clone();
    let probe: Arc<dyn Fn(&str) -> Result<agm_core::wslprobe::OpenProbe, String> + Send + Sync> =
        Arc::new(move |p: &str| probe_open(&probe_sock, p));
    let tree = Some(agm_ui::TreeConfig {
        // un único helper por distro y sesión de app (A4/S18), lanzado al abrir el primer árbol WSL
        pool,
        root_for: Arc::new(|t: &Tab| agm_core::tree::Root::for_tab(distro(), &t.cwd, &t.origin)),
    });
    // Story 23 (S42): proceso en primer plano de cada panel, para confirmar al cerrar una pestaña con `claude` activo.
    let fg_sock = socket.clone();
    let fg: Arc<
        dyn Fn(&[String]) -> Result<Vec<agm_core::sessions::PaneProc>, String> + Send + Sync,
    > = Arc::new(move |sessions: &[String]| {
        agm_core::sessions::foreground_commands(distro(), &fg_sock, sessions, &|s| log!("{s}"))
    });
    let mark_restored: Arc<dyn Fn(&[String])> =
        Arc::new(|s: &[String]| RESTORED.lock_ok().extend(s.iter().cloned()));
    // S47: relanza el proceso de un panel muerto (tmux lo conserva con su salida, `remain-on-exit`).
    let respawn_sock = socket.clone();
    let respawn: Arc<dyn Fn(&str, &str, bool, &[String], &str) -> bool + Send + Sync> =
        Arc::new(move |session, cmd, resume, first_args, nonce| {
            let line = panel_launch_line(cmd, resume, first_args);
            agm_core::sessions::respawn_pane(distro(), &respawn_sock, session, &line, nonce, &|s| {
                log!("{s}")
            })
        });
    let panel = tree.as_ref().map(|t| agm_ui::PanelConfig {
        pool: t.pool.clone(),
        distro: distro().to_string(),
        socket: socket.clone(),
    });
    let helper = helper_install_cfg(tree.as_ref().map(|t| t.pool.clone()));
    let diag = diag_cfg(tree.as_ref().map(|t| t.pool.clone()));
    agm_ui::WorkspaceConfig {
        ws,
        cmd,
        make_term,
        persist,
        flush,
        kill,
        tracker,
        probe,
        open_on_start,
        live,
        log: Arc::new(|s| log!("{s}")),
        tree,
        fg,
        mark_restored,
        respawn,
        panel,
        folders,
        library,
        queues,
        tasks_trust,
        exists,
        settings,
        helper,
        diag,
    }
}

/// «Diagnóstico» (story 111, FR-86): log, carpeta del log y recogida de versiones. La consulta a WSL (tmux, distro, helper)
/// tiene un plazo duro de 3 s y corre en segundo plano; sin WSL todo sale «n/d». Con `test-hooks`, `AGM_TEST_DIAG_NOCLIP=1`
/// deja el texto generado en el log en lugar de tocar el portapapeles del sistema.
#[cfg_attr(not(windows), allow(dead_code))]
fn diag_cfg(
    pool: Option<std::sync::Arc<agm_core::tree::HelperPool>>,
) -> Option<agm_ui::DiagConfig> {
    use agm_core::diag::{self, Versions};
    use std::sync::Arc;
    let gather: Arc<dyn Fn() -> Versions + Send + Sync> = Arc::new(move || {
        let start = std::time::Instant::now();
        let remaining = || diag::INFO_TIMEOUT.saturating_sub(start.elapsed());
        let (build_tx, build_rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = build_tx.send(diag::app_build());
        });
        let (tx, rx) = std::sync::mpsc::channel();
        if let Some(p) = pool.clone() {
            std::thread::spawn(move || {
                let _ = tx.send(p.helper_report(distro()).ok());
            });
        } else {
            drop(tx);
        }
        let runner = Arc::new(agm_core::wslprobe::RealWsl {
            distro: distro().to_string(),
        });
        // WSL y las dos huellas se calculan en paralelo, con un único plazo para las tres consultas.
        let (tmux, distro_name) = diag::wsl_info(runner, remaining());
        let helper = rx.recv_timeout(remaining()).ok().flatten();
        let build = build_rx.recv_timeout(remaining()).ok().flatten();
        Versions {
            agcia: Some(diag::build_label(env!("CARGO_PKG_VERSION"), build)),
            helper,
            tmux,
            distro: distro_name,
            os: os_version(),
            theme: None,
        }
    });
    #[allow(unused_mut)]
    let mut open_folder: Arc<dyn Fn(&std::path::Path) -> Result<(), String> + Send + Sync> =
        Arc::new(|d| agm_core::shellopen::open_folder(d).map_err(|e| e.to_string()));
    #[cfg(feature = "test-hooks")]
    if std::env::var("AGM_TEST_DIAG_NOFOLDER").is_ok_and(|v| v == "1") {
        // Verificación: registra la carpeta que se abriría, sin lanzar el Explorador.
        open_folder = Arc::new(|d| {
            log!("diagnostico-carpeta: {} existe={}", d.display(), d.is_dir());
            Ok(())
        });
    }
    #[cfg(feature = "test-hooks")]
    let sink: Option<Arc<dyn diag::TextSink + Send + Sync>> =
        if std::env::var("AGM_TEST_DIAG_NOCLIP").is_ok_and(|v| v == "1") {
            struct LogSink;
            impl diag::TextSink for LogSink {
                fn put(&self, text: &str) {
                    log!("diagnostico-info-text:\n{text}");
                }
            }
            Some(Arc::new(LogSink))
        } else {
            None
        };
    #[cfg(not(feature = "test-hooks"))]
    let sink: Option<Arc<dyn diag::TextSink + Send + Sync>> = None;
    Some(agm_ui::DiagConfig {
        log_path: logging::path(),
        gather,
        open_folder,
        sink,
    })
}

/// Versión del sistema (`ver` de cmd, sin ventana); fuera de Windows, el nombre del SO.
fn os_version() -> Option<String> {
    #[cfg(windows)]
    {
        let o = agm_git::proc::command("cmd") // FR-32: CREATE_NO_WINDOW
            .args(["/C", "ver"])
            .output()
            .ok()?;
        let t = String::from_utf8_lossy(&o.stdout).trim().to_string();
        (!t.is_empty()).then_some(t)
    }
    #[cfg(not(windows))]
    {
        Some(std::env::consts::OS.to_string())
    }
}

/// Helper de Linux embebido en el exe (story 110, S281): lo genera `scripts/embed-helper.sh` y lo incrusta `build.rs`.
/// Sin él (compilación dev sin `embed-helper.sh`) la app funciona igual, pero sin banda ni comandos de instalación.
#[cfg(agm_helper_embedded)]
mod embedded_helper {
    pub static BYTES: &[u8] = include_bytes!(concat!(env!("AGM_HELPER_DIR"), "/agm-helper"));
    pub const SHA256: &str = include_str!(concat!(env!("AGM_HELPER_DIR"), "/agm-helper.sha256"));
    pub const VERSION: &str = include_str!(concat!(env!("AGM_HELPER_DIR"), "/agm-helper.version"));
}
#[cfg(not(agm_helper_embedded))]
mod embedded_helper {
    pub static BYTES: &[u8] = &[];
    pub const SHA256: &str = "";
    pub const VERSION: &str = "";
}

/// Instalación del helper embebido (story 110, FR-87). Destino y HOME de `install-hooks` solo se pueden cambiar con
/// `test-hooks` (`AGM_TEST_HELPER_DEST`, `AGM_TEST_HELPER_HOME`): las pruebas nunca tocan el helper ni el `settings.json` reales.
#[cfg_attr(not(windows), allow(dead_code))]
fn helper_install_cfg(
    pool: Option<std::sync::Arc<agm_core::tree::HelperPool>>,
) -> Option<agm_ui::HelperInstallConfig> {
    use agm_core::helper_install::{self as hi, HelperState};
    use std::sync::Arc;
    if embedded_helper::BYTES.is_empty() {
        return None;
    }
    let pool = pool?;
    let (dest, home): (Option<String>, Option<String>) = {
        #[cfg(feature = "test-hooks")]
        {
            (
                std::env::var("AGM_TEST_HELPER_DEST")
                    .ok()
                    .filter(|v| !v.is_empty()),
                std::env::var("AGM_TEST_HELPER_HOME")
                    .ok()
                    .filter(|v| !v.is_empty()),
            )
        }
        #[cfg(not(feature = "test-hooks"))]
        {
            (None, None)
        }
    };
    let version = embedded_helper::VERSION.trim().to_string();
    let emb_version = version.clone();
    let (p1, d1) = (pool.clone(), dest.clone());
    let check: Arc<dyn Fn() -> HelperState + Send + Sync> = Arc::new(move || {
        let installed = match &d1 {
            // Con destino de prueba se consulta ESE binario (`--version`), no el helper del pool.
            Some(d) => {
                let r = agm_core::wslprobe::RealWsl {
                    distro: distro().to_string(),
                };
                use agm_core::wslprobe::WslRun;
                r.run(
                    &[d.clone(), "--version".to_string()],
                    std::time::Duration::from_secs(5),
                )
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| {
                    String::from_utf8_lossy(&o.stdout)
                        .split_whitespace()
                        .nth(1)
                        .map(|v| {
                            (
                                v.to_string(),
                                hi::REQUIRED_FEATURES
                                    .iter()
                                    .map(|s| s.to_string())
                                    .collect(),
                            )
                        })
                })
            }
            None => p1.helper_info(distro()).ok(),
        };
        let r = hi::assess(
            installed
                .as_ref()
                .map(|(v, f): &(String, Vec<String>)| (v.as_str(), f.as_slice())),
            &emb_version,
        );
        log!(
            "helper: instalado={:?} embebido={emb_version} -> {r:?}",
            installed.as_ref().map(|i| &i.0)
        );
        r
    });
    let (d2, p2) = (dest.clone(), pool);
    let install: Arc<dyn Fn() -> Result<String, String> + Send + Sync> = Arc::new(move || {
        let runner = agm_core::wslprobe::RealWsl {
            distro: distro().to_string(),
        };
        let emb = hi::Embedded {
            version: embedded_helper::VERSION.trim(),
            sha256: embedded_helper::SHA256.trim(),
            bytes: embedded_helper::BYTES,
        };
        let r = hi::install(&runner, &emb, d2.as_deref()).map_err(|e| e.to_string())?;
        if d2.is_none() {
            // Reconexión: el siguiente uso del pool lanza el helper nuevo (solo el proceso que lanzó esta app).
            p2.invalidate(distro());
        }
        Ok(r.version_line)
    });
    let hooks: Arc<dyn Fn() -> Result<String, String> + Send + Sync> = Arc::new(move || {
        let runner = agm_core::wslprobe::RealWsl {
            distro: distro().to_string(),
        };
        hi::install_hooks(&runner, dest.as_deref(), home.as_deref()).map_err(|e| e.to_string())
    });
    Some(agm_ui::HelperInstallConfig {
        embedded_version: version,
        embedded_sha256: embedded_helper::SHA256.trim(),
        check,
        install,
        hooks,
    })
}

/// Helper compartido por distro. Solo con `test-hooks`, `AGM_TEST_HELPER_MISSING=1` simula «helper no instalado»
/// (el listado recibe el mismo error que sin `~/.local/bin/agm-helper`) sin tocar el helper real (story 24).
#[cfg_attr(not(windows), allow(dead_code))]
fn helper_pool() -> std::sync::Arc<agm_core::tree::HelperPool> {
    #[cfg(feature = "test-hooks")]
    if std::env::var("AGM_TEST_HELPER_MISSING").is_ok_and(|v| v == "1") {
        return agm_core::tree::HelperPool::with_spawner(Box::new(|_| {
            Err(agm_core::helper_client::HelperError::NoHello)
        }));
    }
    agm_core::tree::HelperPool::wsl()
}

#[cfg(not(windows))]
#[allow(clippy::too_many_arguments)]
fn term_config(
    _: Instant,
    _: agm_core::model::Launch,
    _: Option<PathBuf>,
    _: bool,
    _: Option<String>,
    _: usize,
    _: Option<PathBuf>,
    _: Tp,
) -> agm_ui::WorkspaceConfig {
    unimplemented!("el terminal solo existe en Windows (ConPTY)")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_principal_se_restaura_una_sola_vez() {
        let session = "principal-177";
        RESTORED
            .lock_ok()
            .extend([session.to_owned(), session.to_owned()]);
        assert!(take_restored(session));
        assert!(!take_restored(session));
    }

    /// Nombres tipográficos (ID 16, o 1 si no hay) de la tabla `name` de un TTF.
    fn families(d: &[u8]) -> Vec<String> {
        let u16at = |o: usize| u16::from_be_bytes([d[o], d[o + 1]]) as usize;
        let u32at = |o: usize| u32::from_be_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]) as usize;
        assert_eq!(&d[0..4], &[0, 1, 0, 0], "no es un TTF");
        let tag = (0..u16at(4))
            .map(|i| 12 + 16 * i)
            .find(|o| &d[*o..*o + 4] == b"name")
            .expect("tabla name");
        let (t, n) = (u32at(tag + 8), u16at(u32at(tag + 8) + 2));
        let so = t + u16at(t + 4);
        let by_id = |want: usize| -> Vec<String> {
            (0..n)
                .map(|j| t + 6 + 12 * j)
                .filter(|r| u16at(*r) == 3 && u16at(*r + 6) == want)
                .map(|r| {
                    let (l, o) = (u16at(r + 8), u16at(r + 10));
                    let u: Vec<u16> = d[so + o..so + o + l]
                        .chunks(2)
                        .map(|c| u16::from_be_bytes([c[0], c[1]]))
                        .collect();
                    String::from_utf16_lossy(&u)
                })
                .collect()
        };
        let f16 = by_id(16);
        if f16.is_empty() {
            by_id(1)
        } else {
            f16
        }
    }

    #[test]
    fn licencias_de_terceros_van_en_el_binario() {
        for needle in [
            "SIL OPEN FONT LICENSE Version 1.1",
            "Apache License",
            "Version 2.0, January 2004",
            "https://creativecommons.org/licenses/by/4.0/",
            "MIT License",
            "Codicons",
            "Font Awesome",
            "Space Grotesk",
            "JetBrainsMonoNL",
            "two-face",
            "syntect",
            "bat-developers",
        ] {
            assert!(THIRD_PARTY_LICENSES.contains(needle), "falta {needle}");
        }
    }

    /// Story 94 (FR-71 AC2): `--open` no valida ni consulta WSL al resolver el arranque (ventana primero): las carpetas
    /// quedan pendientes, recortadas y sin repetidas por ruta canónica, aunque no existan.
    #[test]
    fn open_queda_pendiente_sin_validar_ni_repetir() {
        let o: Vec<String> = [
            "/no/existe/uno",
            " /no/existe/uno ",
            r"C:\no\existe\Dos",
            r"c:\NO\existe\dos",
            "",
            "/mas/uno",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            pending_open_paths(&o),
            vec!["/no/existe/uno", r"C:\no\existe\Dos", "/mas/uno"]
        );
        assert!(pending_open_paths(&[]).is_empty());
    }

    #[test]
    fn fuentes_embebidas_son_ttf_con_la_familia_que_declara_el_tema() {
        let f = font_config().bytes;
        let t = agm_theme::active().fonts;
        for b in f.ui_first.iter().chain(&f.ui_late) {
            assert!(families(b).iter().any(|n| n == t.ui), "{:?}", families(b));
        }
        assert_eq!(f.mono.len(), 2);
        for b in &f.mono {
            assert!(families(b).iter().any(|n| n == t.mono), "{:?}", families(b));
        }
        // El conjunto pesa lo anotado en la story (≈ 5,3 MB (NL: 2 x 2,5 MB + Space Grotesk 0,35 MB)).
        let total: usize = f
            .ui_first
            .iter()
            .chain(&f.ui_late)
            .chain(&f.mono)
            .map(|b| b.len())
            .sum();
        assert!((5_200_000..5_500_000).contains(&total), "{total}");
    }
}
