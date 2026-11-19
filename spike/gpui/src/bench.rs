//! Modos --bench startup|latency|throughput|selftest. Escribe bench/results/gpui-<ruta>-<escenario>[-variante].json
use crate::term::TermShared;
use crate::tree::TreeState;
use crate::Args;
use gpui::{Keystroke, Modifiers};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn pct(v: &[f64], p: f64) -> f64 {
    if v.is_empty() {
        return 0.;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    // interpolación lineal
    let r = p / 100. * (s.len() - 1) as f64;
    let (lo, hi) = (r.floor() as usize, r.ceil() as usize);
    s[lo] + (s[hi] - s[lo]) * (r - lo as f64)
}

fn out_dir(a: &Args) -> std::path::PathBuf {
    if let Some(d) = &a.out_dir {
        return d.into();
    }
    let exe = std::env::current_exe().unwrap();
    // .../gm-spike/gpui/target/release/spike-gpui.exe -> .../gm-spike/bench/results
    exe.ancestors().nth(4).unwrap().join("bench").join("results")
}

fn route_name(a: &Args) -> &'static str {
    match a.route {
        crate::pty::Route::A => "a",
        crate::pty::Route::B => "b",
    }
}

/// Escribe (o, con --append, amplía) el JSON de resultados.
fn write_result(a: &Args, scenario: &str, variant: Option<&str>, unit: &str, samples: Vec<f64>, extra: Value, notes: &str) {
    let dir = out_dir(a);
    let _ = std::fs::create_dir_all(&dir);
    let name = match variant {
        Some(v) => format!("gpui-{}-{}-{}.json", route_name(a), scenario, v),
        None => format!("gpui-{}-{}.json", route_name(a), scenario),
    };
    let path = dir.join(&name);
    let mut samples = samples;
    let mut extra_all = serde_json::Map::new();
    if a.append {
        if let Ok(s) = std::fs::read_to_string(&path) {
            if let Ok(v) = serde_json::from_str::<Value>(&s) {
                let mut prev: Vec<f64> = v["samples"].as_array().map(|x| x.iter().filter_map(|y| y.as_f64()).collect()).unwrap_or_default();
                prev.extend(samples);
                samples = prev;
                if let Some(o) = v.as_object() {
                    for (k, val) in o {
                        if val.is_array() && k != "samples" {
                            extra_all.insert(k.clone(), val.clone());
                        }
                    }
                }
            }
        }
    }
    if let Some(o) = extra.as_object() {
        for (k, val) in o {
            match (extra_all.get_mut(k), val) {
                (Some(Value::Array(prev)), Value::Array(n)) => prev.extend(n.clone()),
                _ => {
                    extra_all.insert(k.clone(), val.clone());
                }
            }
        }
    }
    let mut j = json!({
        "candidate": "gpui", "route": route_name(a), "scenario": scenario, "unit": unit,
        "samples": samples, "p50": pct(&samples, 50.), "p95": pct(&samples, 95.), "notes": notes,
        "n": samples.len(),
    });
    for (k, v) in extra_all {
        j[k] = v;
    }
    if let Some(v) = variant {
        j["variant"] = json!(v);
    }
    std::fs::write(&path, serde_json::to_string_pretty(&j).unwrap()).unwrap();
    crate::logln!("resultado: {}", path.display());
}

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

fn wait_until(timeout: Duration, mut f: impl FnMut() -> bool) -> bool {
    let t0 = Instant::now();
    while t0.elapsed() < timeout {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

fn wait_quiet(t: &TermShared, quiet: Duration, max: Duration) -> bool {
    let t0 = Instant::now();
    loop {
        if t.bytes_total.load(std::sync::atomic::Ordering::Relaxed) > 0 && t.last_output.lock().unwrap().elapsed() >= quiet {
            return true;
        }
        if t0.elapsed() > max {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn key(k: &str, ch: Option<&str>, mods: Modifiers) -> Keystroke {
    Keystroke { modifiers: mods, key: k.to_string(), key_char: ch.map(|s| s.to_string()) }
}

pub fn run(scn: String, a: Arc<Args>, terms: Vec<Arc<TermShared>>, tree: Arc<Mutex<TreeState>>, t_main: Instant) {
    let t = terms[0].clone();
    let kind = if a.no_tmux { "notmux" } else { "tmux" };
    match scn.as_str() {
        "startup" => {
            let ok = wait_until(Duration::from_secs(60), || t.first_content.lock().unwrap().is_some());
            let fc = t.first_content.lock().unwrap().unwrap_or_else(Instant::now);
            let internal = fc.duration_since(t_main).as_secs_f64() * 1000.;
            let rel = |o: Option<Instant>| o.map(|i| i.duration_since(t_main).as_secs_f64() * 1000.).unwrap_or(-1.);
            let (fb, fp) = (rel(*t.first_byte.lock().unwrap()), rel(*t.first_paint.lock().unwrap()));
            // NFR-7: espera a que TODAS las terminales tengan contenido; la última marca el fin de la restauración
            wait_until(Duration::from_secs(60), || terms.iter().all(|x| x.first_content.lock().unwrap().is_some()));
            let all_fc: Vec<Instant> = terms.iter().filter_map(|x| *x.first_content.lock().unwrap()).collect();
            let last_fc = all_fc.iter().copied().max().unwrap_or(fc);
            let all_internal = last_fc.duration_since(t_main).as_secs_f64() * 1000.;
            let per_term: Vec<f64> = all_fc.iter().map(|i| i.duration_since(t_main).as_secs_f64() * 1000.).collect();
            #[cfg(windows)]
            let all_from_cp = since_process_creation_ms() - last_fc.elapsed().as_secs_f64() * 1000.;
            #[cfg(not(windows))]
            let all_from_cp = all_internal;
            let relg = |o: Option<&Instant>| o.map(|i| i.duration_since(t_main).as_secs_f64() * 1000.).unwrap_or(-1.);
            let (tw, trn) = (relg(crate::T_WINDOW.get()), relg(crate::T_RENDER.get()));
            // desfase CreateProcess -> main(): ahora - instante de main - tiempo de proceso
            #[cfg(windows)]
            let cp_to_main = since_process_creation_ms() - t_main.elapsed().as_secs_f64() * 1000.;
            #[cfg(not(windows))]
            let cp_to_main = 0.;
            #[cfg(windows)]
            let from_cp = since_process_creation_ms() - fc.elapsed().as_secs_f64() * 1000.;
            #[cfg(not(windows))]
            let from_cp = internal;
            // árbol
            if !a.no_tree {
                wait_until(Duration::from_secs(120), || tree.lock().unwrap().done);
            }
            let (tms, tn, tvis) = {
                let s = tree.lock().unwrap();
                (s.list_ms.unwrap_or(-1.), s.entries.len(), s.visible.len())
            };
            let notes = format!(
                "desde CreateProcess (GetProcessTimes) hasta el primer frame con contenido en el terminal 0; {} terminales, cmd={} {}; ok={}",
                a.terminals, a.cmd, kind, ok
            );
            let sv = a.variant.clone().or(if a.cmd == "claude" { Some("claude".to_string()) } else { None });
            write_result(&a, "startup", sv.as_deref(), "ms", vec![from_cp], json!({"internal_ms": [internal], "window_created_ms": [tw], "first_render_start_ms": [trn], "cp_to_main_ms": [cp_to_main], "first_byte_ms": [fb], "first_paint_ms": [fp], "tree_list_ms": [tms], "tree_entries": tn, "tree_visible": tvis, "all_content_from_cp_ms": [all_from_cp], "all_content_internal_ms": [all_internal], "terms_with_content": all_fc.len(), "per_term_content_internal_ms": per_term}), &notes);
            if tms >= 0. && a.cmd == "bash" && a.variant.is_none() {
                let mut a2 = Args { ..clone_args(&a) };
                a2.append = a.append;
                write_result(&a2, "tree", None, "ms", vec![tms], json!({"entries": tn}), "listado ignore::WalkBuilder sobre UNC \\\\wsl.localhost, hilo de fondo, respeta .gitignore");
            }
        }
        "latency" => latency(&a, &t, kind),
        "throughput" => throughput(&a, &t, kind),
        "selftest" => selftest(&a, &terms),
        "treehelper" => treehelper(&a),
        "remote" => remote(&a, &terms),
        "dump" => {
            wait_until(Duration::from_secs(60), || t.first_content.lock().unwrap().is_some());
            wait_quiet(&t, Duration::from_millis(4000), Duration::from_secs(60));
            for l in t.screen_text().lines() {
                if !l.trim().is_empty() {
                    crate::logln!("{:?}", l.trim_end());
                    crate::logln!("{:?}", l.trim_end().chars().take(6).map(|c| c as u32).collect::<Vec<_>>());
                }
            }
        }
        other => crate::logln!("escenario desconocido {other}"),
    }
    std::process::exit(0);
}

fn clone_args(a: &Args) -> Args {
    Args {
        terminals: a.terminals,
        route: a.route,
        cmd: a.cmd.clone(),
        no_tmux: a.no_tmux,
        bench: a.bench.clone(),
        append: a.append,
        reps: a.reps,
        conpty_flags: a.conpty_flags,
        out_dir: a.out_dir.clone(),
        tree_path: a.tree_path.clone(),
        tree_wsl: a.tree_wsl.clone(),
        remote_file: a.remote_file.clone(),
        cwd: a.cwd.clone(),
        no_tree: a.no_tree,
        variant: a.variant.clone(),
        n: a.n,
    }
}

fn latency(a: &Args, t: &Arc<TermShared>, kind: &str) {
    let is_claude = a.cmd == "claude";
    let quiet = if is_claude { Duration::from_millis(4000) } else { Duration::from_millis(1500) };
    wait_until(Duration::from_secs(60), || t.first_content.lock().unwrap().is_some());
    wait_quiet(t, quiet, Duration::from_secs(90));
    std::thread::sleep(Duration::from_millis(500));
    let (mut tot, mut t0t1, mut parse, mut t1t2r, mut t2rt2p, mut t1t2p) = (vec![], vec![], vec![], vec![], vec![], vec![]);
    let letters = b"abcdefghijklmnopqrstuvwxyz";
    let mut timeouts = 0;
    let mut seed = 12345u64;
    for i in 0..a.n {
        let c = letters[i % 26];
        {
            let mut p = t.probe.lock().unwrap();
            *p = Default::default();
            p.armed = true;
            p.ch = c;
            p.mode = if is_claude { 1 } else { 0 };
        }
        let s = (c as char).to_string();
        let ks = key(&s, Some(&s), Modifiers::default());
        t.handle_keystroke(&ks); // t0 se toma dentro del manejador
        let ok = wait_until(Duration::from_secs(1), || t.probe.lock().unwrap().t2p.is_some());
        let p = t.probe.lock().unwrap();
        if ok {
            let (t0, t1, t2, t2p, tpar) = (p.t0.unwrap(), p.t1.unwrap(), p.t2.unwrap(), p.t2p.unwrap(), p.t_parsed.unwrap());
            let ms = |a: Instant, b: Instant| b.saturating_duration_since(a).as_secs_f64() * 1000.;
            tot.push(ms(t0, t2p));
            t0t1.push(ms(t0, t1));
            parse.push(ms(t1, tpar));
            t1t2r.push(ms(t1, t2));
            t2rt2p.push(ms(t2, t2p));
            t1t2p.push(ms(t1, t2p));
        } else {
            timeouts += 1;
            if timeouts >= 20 && tot.is_empty() {
                break;
            }
        }
        drop(p);
        t.probe.lock().unwrap().armed = false;
        // jitter para no sincronizar con vsync
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        std::thread::sleep(Duration::from_millis(40 + (seed >> 58)));
        t.handle_keystroke(&key("backspace", None, Modifiers::default()));
        std::thread::sleep(Duration::from_millis(80));
    }
    let variant = if let Some(v) = &a.variant { v.clone() } else if is_claude { "claude".to_string() } else { format!("{}-{}", a.cmd, kind) };
    let notes = format!(
        "Definicion comun GPUI/Tauri. t0=entrada en handle_keystroke (mismo manejador que on_key_down; sin SendInput). t1=el read() del proceso devuelve el trozo que contiene el eco (pipe de ConPTY o stdout del helper), antes de parsear. t2r=fin del trabajo CPU del frame que contiene el eco (fin de la construccion de escena en paint). t2p=aproximacion a Present: entrada del callback on_next_frame pedido en ese paint (inicio del frame siguiente). NO incluye GPU, Present real ni compositor DWM. samples=t2p-t0. Tramos: t0_t1, t1_t2r, t2r_t2p; subtramo propio parse = t1->eco ya parseado en la rejilla (dentro de t1_t2r). El eco se detecta en la rejilla (celda a la izquierda del cursor == tecla; en claude, fila '❯ <tecla>'). Fallos/timeouts: {timeouts}. cmd={} {}",
        a.cmd, kind
    );
    let st = |v: &Vec<f64>, k: &str| ((format!("{k}_p50")), pct(v, 50.), (format!("{k}_p95")), pct(v, 95.));
    let mut extra = serde_json::Map::new();
    for (k, v) in [("t0_t1", &t0t1), ("t1_t2r", &t1t2r), ("t2r_t2p", &t2rt2p), ("t1_t2p", &t1t2p), ("t1_parsed", &parse)] {
        extra.insert(format!("{k}_ms"), json!(v));
        let (a1, b1, a2, b2) = st(v, k);
        extra.insert(a1, json!(b1));
        extra.insert(a2, json!(b2));
    }
    write_result(a, "latency", Some(&variant), "ms", tot, Value::Object(extra), &notes);
}

fn throughput(a: &Args, t: &Arc<TermShared>, kind: &str) {
    wait_until(Duration::from_secs(60), || t.first_content.lock().unwrap().is_some());
    wait_quiet(t, Duration::from_millis(1500), Duration::from_secs(60));
    let cases = [("cat", "cat /tmp/agm100m.txt; echo __DO\"\"NE__\r"), ("seq", "seq 1 5000000; echo __DO\"\"NE__\r")];
    for (name, cmd) in cases {
        let (mut totals, mut frames, mut p99s, mut mbs) = (vec![], vec![], vec![], vec![]);
        for _rep in 0..a.reps {
            {
                let mut tp = t.tput.lock().unwrap();
                *tp = Default::default();
                tp.active = true;
                tp.marker = b"__DONE__".to_vec();
            }
            let t0 = Instant::now();
            t.write(cmd.as_bytes());
            let ok = wait_until(Duration::from_secs(300), || t.tput.lock().unwrap().t_end.is_some());
            let tp = t.tput.lock().unwrap();
            if ok {
                let end = tp.t_end.unwrap();
                let total = end.duration_since(t0).as_secs_f64() * 1000.;
                let fr: Vec<Instant> = tp.frames.iter().cloned().filter(|f| *f >= t0 && *f <= end).collect();
                let mut dts: Vec<f64> = fr.windows(2).map(|w| w[1].duration_since(w[0]).as_secs_f64() * 1000.).collect();
                if dts.is_empty() {
                    dts.push(0.);
                }
                totals.push(total);
                frames.push(fr.len() as f64);
                p99s.push(pct(&dts, 99.));
                mbs.push(tp.bytes as f64 / 1e6 / (total / 1000.));
            }
            drop(tp);
            t.tput.lock().unwrap().active = false;
            wait_quiet(t, Duration::from_millis(700), Duration::from_secs(30));
            t.write(b"clear\r");
            std::thread::sleep(Duration::from_millis(500));
        }
        let variant = format!("{name}-{kind}");
        let notes = format!(
            "{}: tiempo desde escribir el comando hasta recibir el marcador y presentar el frame con él (fin de escena); frames y p99 de intervalo entre paints (canvas) del terminal 0 durante la carga; ventana 1 terminal activo + {} terminales totales; cmd={} {}",
            name, a.terminals, a.cmd, kind
        );
        write_result(a, "throughput", Some(&variant), "ms", totals, json!({"frames": frames, "p99_frame_ms": p99s, "mb_per_s": mbs, "p99_frame_ms_p50": pct(&p99s, 50.), "frames_p50": pct(&frames, 50.), "mb_per_s_p50": pct(&mbs, 50.)}), &notes);
    }
}

fn selftest(a: &Args, terms: &[Arc<TermShared>]) {
    use alacritty_terminal::grid::Dimensions;
    use alacritty_terminal::index::{Column, Line, Point as GP};
    use alacritty_terminal::term::TermMode;
    let t = terms[0].clone();
    wait_until(Duration::from_secs(60), || t.first_content.lock().unwrap().is_some());
    wait_quiet(&t, Duration::from_millis(1500), Duration::from_secs(60));
    let mut res = serde_json::Map::new();
    let b0 = std::cell::Cell::new(t.bytes_total.load(std::sync::atomic::Ordering::Relaxed));
    let send = |s: &str| {
        b0.set(t.bytes_total.load(std::sync::atomic::Ordering::Relaxed));
        t.write(s.as_bytes())
    };
    let settle = || {
        wait_until(Duration::from_secs(5), || t.bytes_total.load(std::sync::atomic::Ordering::Relaxed) > b0.get());
        std::thread::sleep(Duration::from_millis(300));
        wait_quiet(&t, Duration::from_millis(300), Duration::from_secs(10));
    };
    let cell = |l: i32, c: usize| -> (char, alacritty_terminal::vte::ansi::Color, alacritty_terminal::term::cell::Flags) {
        let g = t.inner.lock().unwrap();
        let x = &g.as_ref().unwrap().term.grid()[GP::new(Line(l), Column(c))];
        (x.c, x.fg, x.flags)
    };
    // color verdadero
    send("clear; printf '\\033[38;2;12;34;56mTCOLOR\\033[0m\\n'\r");
    settle();
    let mut ok = false;
    for l in 0..t.size.lock().unwrap().1 as i32 {
        let (c, fg, _) = cell(l, 0);
        if c == 'T' {
            if let alacritty_terminal::vte::ansi::Color::Spec(r) = fg {
                ok = (r.r, r.g, r.b) == (12, 34, 56);
            }
        }
    }
    res.insert("color_verdadero".into(), json!(ok));
    // pantalla alternativa
    send("clear; echo MAIN_MARK; printf '\\033[?1049h'; echo ALT_MARK\r");
    settle();
    let alt_on = t.mode().contains(TermMode::ALT_SCREEN);
    let txt_alt = t.screen_text();
    send("printf '\\033[?1049l'\r");
    settle();
    let alt_off = !t.mode().contains(TermMode::ALT_SCREEN);
    let txt_main = t.screen_text();
    // con tmux la terminal externa ya está en pantalla alternativa (tmux la activa al engancharse: ALT_SCREEN siempre true) y tmux redibuja el alt-screen interno; solo se comprueba el contenido
    let mode_ok = if a.no_tmux { alt_on && alt_off } else { true };
    res.insert("alt_screen_mode_flag_toggles".into(), json!(alt_on && alt_off));
    res.insert("alt_screen".into(), json!(mode_ok && txt_alt.contains("ALT_MARK") && !txt_alt.contains("MAIN_MARK") && txt_main.contains("MAIN_MARK") && !txt_main.contains("ALT_MARK")));
    // DEC 2026 + modos con cat -v (stty -icrnl para ver CR)
    send("clear; stty -icanon -icrnl -echo; (sleep 1; printf '\\033[?1000h\\033[?1006h\\033[?2004h\\033[?1004h') & cat -v; echo EXIT=$?\r");
    settle();
    std::thread::sleep(Duration::from_millis(1800));
    let m = t.mode();
    let p = gpui::point(gpui::px(40.), gpui::px(40.));
    t.mouse_report(0, Some(gpui::MouseButton::Left), p, &Modifiers::default(), false);
    t.mouse_report(1, Some(gpui::MouseButton::Left), p, &Modifiers::default(), false);
    t.mouse_report(3, None, p, &Modifiers::default(), true);
    t.paste("hola\nmundo");
    t.send_focus(false);
    t.send_focus(true);
    t.handle_keystroke(&key("enter", None, Modifiers { shift: true, ..Default::default() }));
    t.handle_keystroke(&key("backspace", None, Modifiers::default()));
    settle();
    let s = t.screen_text();
    res.insert("raton_sgr".into(), json!(m.contains(TermMode::SGR_MOUSE) && s.contains("^[[<0;") && s.contains("M^[[<0;") && s.contains("m") && s.contains("^[[<64;")));
    res.insert("paste_bracketed".into(), json!(m.contains(TermMode::BRACKETED_PASTE) && s.contains("^[[200~hola") && s.contains("^[[201~")));
    res.insert("focus_events".into(), json!(m.contains(TermMode::FOCUS_IN_OUT) && s.contains("^[[O") && s.contains("^[[I")));
    res.insert("shift_enter_esc_cr".into(), json!(s.contains("^[^M")));
    res.insert("backspace_del".into(), json!(s.contains("^?")));
    res.insert("pantalla_cat_v".into(), json!(s));
    send("\x03");
    settle();
    send("stty icrnl echo; clear; printf 'EMOJI:\\xf0\\x9f\\x98\\x80|CJK:\\xe4\\xb8\\xad|e\\xcc\\x81\\n'\r");
    settle();
    let s2 = t.screen_text();
    // ancho doble: tras el emoji la barra debe estar 2 columnas después
    let mut wide = false;
    {
        let g = t.inner.lock().unwrap();
        let term = &g.as_ref().unwrap().term;
        for l in 0..term.screen_lines() as i32 {
            for c in 0..term.columns().saturating_sub(1) {
                let x = &term.grid()[GP::new(Line(l), Column(c))];
                if x.c == '😀' && x.flags.contains(alacritty_terminal::term::cell::Flags::WIDE_CHAR) {
                    wide = true;
                }
            }
        }
    }
    res.insert("utf8_ancho_doble".into(), json!(wide && s2.contains("CJK:")));
    // sincronización 2026 no rompe el parser
    send("clear; printf '\\033[?2026hSYNC_A\\033[?2026l SYNC_B\\n'\r");
    settle();
    let s3 = t.screen_text();
    res.insert("dec2026".into(), json!(s3.contains("SYNC_A SYNC_B") || s3.contains("SYNC_ASYNC_B") || (s3.contains("SYNC_A") && s3.contains("SYNC_B"))));
    let j = Value::Object(res);
    write_result(a, "selftest", Some(&format!("{}-{}", a.cmd, if a.no_tmux { "notmux" } else { "tmux" })), "bool", vec![], j, "comprobaciones automáticas del checklist por inyección en el propio manejador y lectura de la rejilla alacritty");
}

/// Decodifica un lote de TreeBatch (flags u8 | depth u16 LE | len u16 LE | nombre) y devuelve el número de entradas.
fn decode_batch(b: &[u8], out: &mut Vec<crate::tree::Entry>) {
    let mut i = 0;
    while i + 5 <= b.len() {
        let is_dir = b[i] & 1 == 1;
        let depth = u16::from_le_bytes([b[i + 1], b[i + 2]]) as usize;
        let n = u16::from_le_bytes([b[i + 3], b[i + 4]]) as usize;
        let name = String::from_utf8_lossy(&b[i + 5..i + 5 + n]).into_owned();
        out.push(crate::tree::Entry { depth, name, is_dir });
        i += 5 + n;
    }
}

/// Punto 5: árbol vía agm-helper (ruta b): petición -> árbol completo en el cliente; y latencia de inotify extremo a extremo.
fn treehelper(a: &Arc<Args>) {
    use crate::pty::TreeMsg;
    let Some(h) = crate::pty::Helper::shared() else {
        crate::logln!("treehelper requiere --route b");
        return;
    };
    let path = a.tree_wsl.clone();
    let mut totals = vec![];
    let mut helper_ms = vec![];
    let mut first_batch = vec![];
    let mut counts = vec![];
    let mut first_request = -1.0;
    for rep in 0..(a.reps + 1) {
        let (tx, rx) = std::sync::mpsc::channel::<f64>();
        let t0 = Instant::now();
        let mut entries: Vec<crate::tree::Entry> = Vec::new();
        let mut fb: Option<f64> = None;
        h.list_tree(
            500 + rep as u32,
            &path,
            Box::new(move |m| match m {
                TreeMsg::Batch(b) => {
                    decode_batch(b, &mut entries);
                    if fb.is_none() {
                        fb = Some(t0.elapsed().as_secs_f64() * 1000.);
                    }
                }
                TreeMsg::Done(j) => {
                    let v: Value = serde_json::from_slice(j).unwrap_or(Value::Null);
                    let total = t0.elapsed().as_secs_f64() * 1000.;
                    // total, ms del helper, entradas decodificadas, primer lote
                    let _ = tx.send(total);
                    let _ = tx.send(v["ms"].as_f64().unwrap_or(-1.));
                    let _ = tx.send(entries.len() as f64);
                    let _ = tx.send(fb.unwrap_or(-1.));
                }
                _ => {}
            }),
        );
        let get = || rx.recv_timeout(Duration::from_secs(60)).unwrap_or(-1.);
        let (tot, hm, n, f) = (get(), get(), get(), get());
        crate::logln!("treehelper rep {rep}: total {tot:.1} ms, helper {hm:.1} ms, {n} entradas, primer lote {f:.1} ms");
        if rep == 0 {
            first_request = tot;
        } else {
            totals.push(tot);
            helper_ms.push(hm);
            counts.push(n);
            first_batch.push(f);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    write_result(a, "tree", Some("helper"), "ms", totals, json!({"helper_walk_ms": helper_ms, "first_batch_ms": first_batch, "entries": counts, "first_request_ms": first_request}),
        "ListTree por el helper (wsl.exe + pipes): desde enviar la petición hasta recibir y decodificar el último lote (TreeDone). helper_walk_ms = tiempo del walk dentro de WSL medido por el propio helper. La primera petición tras arrancar el proceso va aparte (first_request_ms); samples = n repeticiones siguientes (cache de ficheros caliente)");

    // inotify: crear fichero (vía UNC \\wsl.localhost) -> evento recibido por el protocolo
    let unc_dir = a.tree_path.clone();
    let wsl_dir = path.clone();
    let (etx, erx) = std::sync::mpsc::channel::<(String, Instant)>();
    let etx = Mutex::new(etx);
    h.watch(
        900,
        &wsl_dir,
        Box::new(move |m| {
            if let TreeMsg::Event(j) = m {
                let now = Instant::now();
                if let Ok(v) = serde_json::from_slice::<Value>(j) {
                    if v["kind"] == "create" {
                        for p in v["paths"].as_array().into_iter().flatten() {
                            let _ = etx.lock().unwrap().send((p.as_str().unwrap_or("").to_string(), now));
                        }
                    }
                }
            }
        }),
    );
    std::thread::sleep(Duration::from_millis(1500));
    let mut lat = vec![];
    let mut timeouts = 0;
    for i in 0..a.reps {
        let name = format!("agm-watch-{i}.tmp");
        let f = std::path::Path::new(&unc_dir).join(&name);
        while erx.try_recv().is_ok() {}
        let t0 = Instant::now();
        let _ = std::fs::write(&f, b"x");
        let mut got = None;
        let dl = Instant::now() + Duration::from_secs(5);
        while Instant::now() < dl {
            if let Ok((p, t)) = erx.recv_timeout(Duration::from_millis(50)) {
                if p.ends_with(&name) {
                    got = Some(t);
                    break;
                }
            }
        }
        match got {
            Some(t) => lat.push(t.duration_since(t0).as_secs_f64() * 1000.),
            None => timeouts += 1,
        }
        let _ = std::fs::remove_file(&f);
        std::thread::sleep(Duration::from_millis(300));
    }
    h.unwatch(900);
    write_result(a, "tree-watch", Some("helper"), "ms", lat, json!({"timeouts": timeouts}),
        "crear fichero con std::fs::write sobre \\\\wsl.localhost (9P) hasta recibir el evento Create por el protocolo (inotify recursivo sobre el fixture; el watch ya registrado). Incluye la escritura 9P del lado Windows");
}

/// Interpreta `\\r \\n \\e \\t \\\\` de una línea de comandos remotos.
fn unescape(s: &str) -> Vec<u8> {
    let mut o = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 1 < b.len() {
            i += 1;
            match b[i] {
                b'r' => o.push(13),
                b'n' => o.push(10),
                b'e' => o.push(27),
                b't' => o.push(9),
                c => o.push(c),
            }
        } else {
            o.push(b[i]);
        }
        i += 1;
    }
    o
}

/// Modo remoto (verificación visual): lee líneas nuevas de --remote-file. `w <texto>` escribe en la PTY del terminal 0,
/// `dump <fichero>` vuelca texto de pantalla + modo ALT_SCREEN, `quit` sale. Sin escribir resultados.
fn remote(a: &Arc<Args>, terms: &[Arc<TermShared>]) {
    use alacritty_terminal::term::TermMode;
    let t = terms[0].clone();
    let file = a.remote_file.clone().expect("--remote-file");
    let mut done = 0usize;
    loop {
        let txt = std::fs::read_to_string(&file).unwrap_or_default();
        let lines: Vec<&str> = txt.lines().collect();
        while done < lines.len() {
            let l = lines[done];
            done += 1;
            if let Some(x) = l.strip_prefix("w ") {
                t.write(&unescape(x));
            } else if let Some(p) = l.strip_prefix("dump ") {
                let alt = t.mode().contains(TermMode::ALT_SCREEN);
                let size = *t.size.lock().unwrap();
                let _ = std::fs::write(p, format!("ALT_SCREEN={alt}\nSIZE={}x{}\n{}", size.0, size.1, t.screen_text()));
            } else if l == "quit" {
                std::process::exit(0);
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
