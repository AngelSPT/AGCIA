#![cfg_attr(windows, windows_subsystem = "windows")]
//! agm-app: arranque que une core y ui. Ventana + primer frame y, tras él, un terminal con `claude` (stories 03 y 05).
//!
//! Opciones: `--cmd <comando>` (por defecto `claude`), `--cwd <ruta Linux>` (por defecto el home de WSL),
//! `--no-tmux`, `--socket <nombre>` / `--session <nombre>` (tmux; por defecto `agm` / `agm-0`), `--no-term` (solo ventana),
//! `--bench latency [--n 200] [--out <json>]` (latencia NFR-2/3 con QPC interno, S22),
//! `--bench throughput [--reps 5] [--file /tmp/agm100m.txt] [--variant <sufijo>] --out <prefijo.json>` (NFR-5: `cat` 100 MB y `seq`),
//! `--remote-file <fichero>` (modo remoto de verificación: `w`, `type`, `dump`, `sel`, `copy`, `clip`, `scrollup`, `quit`).
//!
//! Medición: con `AGM_STATS=1` (o `--ready-file <ruta>`) se escribe un JSON con
//! `first_frame_ms` etc. (formato que lee `bench/startup.ps1 -ReadyFile`).
//! `--ready-file` implica medir; `AGM_STATS=1` sin ruta solo lo deja en el log.
#[macro_use]
mod logging;

use std::path::PathBuf;
use std::time::Instant;

/// ms transcurridos desde la creación del proceso (CreateProcess), vía GetProcessTimes.
#[cfg(windows)]
fn since_process_creation_ms() -> f64 {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    unsafe {
        let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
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

/// Opciones de `--bench throughput` y del modo remoto.
struct Tp {
    reps: usize,
    file: String,
    variant: String,
    remote: Option<PathBuf>,
}

/// `C:\a\b` -> `/mnt/c/a/b` (ruta de WSL).
fn win_to_wsl(p: &std::path::Path) -> Option<String> {
    let s = p.to_string_lossy().trim_start_matches(r"\\?\").replace('\\', "/");
    let (d, rest) = s.split_once(':')?;
    (d.len() == 1).then(|| format!("/mnt/{}{}", d.to_ascii_lowercase(), rest))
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

/// Resuelve la configuración del terminal y guarda `state.json` (best-effort: un fallo solo se registra).
fn resolve_term(cmd: Option<String>, cwd: Option<String>, socket: Option<String>, session: Option<String>, no_term: bool) -> (String, String, String, String) {
    use agm_core::state;
    let dir = state::state_dir();
    let (cfg, loaded) = match &dir {
        Some(d) => (state::load_config(d), Some(state::load(d))),
        None => (state::Config::default(), None),
    };
    if let Some(b) = loaded.as_ref().and_then(|l| l.bad_copy.as_ref()) {
        log!("state.json ilegible: copia en {}; se arranca con estado vacío", b.display());
    }
    let saved = loaded.as_ref().and_then(|l| l.state.term.clone()).unwrap_or_default();
    let pick = |cli: Option<String>, st: &str, cf: Option<String>, def: &str| -> String {
        cli.or_else(|| Some(st.to_string()).filter(|v| !v.is_empty())).or(cf).unwrap_or_else(|| def.to_string())
    };
    let r = (pick(cmd, &saved.cmd, cfg.cmd, "claude"), pick(cwd, &saved.cwd, cfg.cwd, ""), pick(socket, &saved.socket, cfg.socket, "agm"), pick(session, &saved.session, cfg.session, "agm-0"));
    log!("estado: dir={dir:?} restaurado={} sesion={} socket={}", !saved.session.is_empty(), r.3, r.2);
    if let (Some(d), false) = (&dir, no_term) {
        let st = state::State { term: Some(state::TermState { socket: r.2.clone(), session: r.3.clone(), cwd: r.1.clone(), cmd: r.0.clone() }), ..Default::default() };
        if let Err(e) = state::save(d, &st) {
            log!("no se pudo guardar state.json: {e}");
        }
    }
    r
}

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

fn arr(v: &[f64]) -> String {
    format!("[{}]", v.iter().map(|x| format!("{x:.3}")).collect::<Vec<_>>().join(","))
}

fn main() {
    let t_main = Instant::now();
    logging::init();
    let mut ready_file: Option<PathBuf> = None;
    let (mut cmd, mut cwd, mut socket, mut session) = (None::<String>, None::<String>, None::<String>, None::<String>);
    let (mut no_tmux, mut no_term, mut bench, mut bench_n, mut out) = (false, false, None::<String>, 200usize, None::<PathBuf>);
    let (mut reps, mut big_file, mut variant, mut remote) = (5usize, "/tmp/agm100m.txt".to_string(), String::new(), None::<PathBuf>);
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--ready-file" => ready_file = it.next().map(PathBuf::from),
            "--cmd" => cmd = it.next().or(cmd),
            "--cwd" => cwd = it.next().or(cwd),
            "--socket" => socket = it.next().or(socket),
            "--session" => session = it.next().or(session),
            "--no-tmux" => no_tmux = true,
            "--no-term" => no_term = true,
            "--bench" => bench = it.next(),
            "--n" => bench_n = it.next().and_then(|v| v.parse().ok()).unwrap_or(bench_n),
            "--out" => out = it.next().map(PathBuf::from),
            "--reps" => reps = it.next().and_then(|v| v.parse().ok()).unwrap_or(reps),
            "--file" => big_file = it.next().unwrap_or(big_file),
            "--variant" => variant = it.next().unwrap_or(variant),
            "--remote-file" => remote = it.next().map(PathBuf::from),
            _ => {}
        }
    }
    // Story 07: precedencia CLI > state.json > config.toml > defecto. La sesión tmux guardada se reengancha con `new -A`.
    let (cmd, cwd, socket, session) = resolve_term(cmd, cwd, socket, session, no_term);
    let stats = std::env::var("AGM_STATS").map(|v| v == "1").unwrap_or(false) || ready_file.is_some();
    // Desfase CreateProcess -> main(): ahora - tiempo de proceso - tiempo desde main.
    let cp_to_main = since_process_creation_ms() - t_main.elapsed().as_secs_f64() * 1000.;
    log!("arranque: main() a {cp_to_main:.1} ms de CreateProcess");

    let term = if no_term { None } else { Some(term_config(t_main, cmd.clone(), cwd, socket, session, no_tmux, bench, bench_n, out, Tp { reps, file: big_file, variant, remote })) };
    agm_ui::run(agm_ui::UiOptions {
        term,
        title: "agm".into(),
        t_main,
        on_stats: if stats { Some(Box::new(|n| log!("stats renders={n}"))) } else { None },
        on_first_frame: Box::new(move |m| {
            let from_cp = cp_to_main + m.first_frame_ms;
            log!("primer frame: {:.1} ms desde main, {from_cp:.1} ms desde CreateProcess", m.first_frame_ms);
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

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
fn term_config(
    t_main: Instant,
    cmd: String,
    cwd: String,
    socket: String,
    session: String,
    no_tmux: bool,
    bench: Option<String>,
    bench_n: usize,
    out: Option<PathBuf>,
    tp: Tp,
) -> agm_ui::TermConfig {
    use agm_core::conpty::{ConPty, ConptyApi};
    use agm_core::pty::{tmux_argv, Spec};
    use agm_core::session::TermSession;
    let conf = find_tmux_conf();
    log!("terminal: cmd={cmd} cwd={cwd:?} tmux={} conf={conf:?}", !no_tmux);
    let cmd_name = cmd.clone();
    let quiet_ms = if cmd == "claude" { 4000 } else { 1500 };
    let open: agm_ui::Opener = Box::new(move |cols, rows, notify| {
        let api = ConptyApi::load()?;
        // `claude` vive en ~/.local/bin, que no está en el PATH no interactivo de `wsl.exe -- cmd`: shell de login.
        let line = format!("exec {cmd}");
        let sh: Vec<&str> = vec!["bash", "-lc", &line];
        let argv = if no_tmux {
            sh.iter().map(|s| s.to_string()).collect()
        } else {
            tmux_argv(&socket, conf.as_deref(), &session, &sh)
        };
        let spec = Spec::new(cols, rows, cwd.clone(), argv);
        TermSession::open_notify(cols, rows, notify, Box::new(move |d, e| ConPty::open(&api, &spec, d, e)))
    });
    let (cmd_name_t, out_t) = (cmd_name.clone(), out.clone());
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
                    let notes = format!("agm-app --bench throughput ({route}, cmd={cmd_name}); tiempo = escribir el comando hasta el primer paint tras ver el marcador; fps = paints/tiempo; p99 = intervalo entre paints dentro de la repeticion");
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
    agm_ui::TermConfig { open, t_main, log: std::sync::Arc::new(|s| log!("{s}")), bench: bench_spec, throughput: throughput_spec, remote: tp.remote }
}

#[cfg(not(windows))]
#[allow(clippy::too_many_arguments)]
fn term_config(_: Instant, _: String, _: String, _: String, _: String, _: bool, _: Option<String>, _: usize, _: Option<PathBuf>, _: Tp) -> agm_ui::TermConfig {
    unimplemented!("el terminal solo existe en Windows (ConPTY)")
}
