use super::{pad, TermView};
use agm_core::term::Listener;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point as GridPoint, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::Term;
use gpui::*;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Benchmark de throughput (NFR-5): ejecuta cada comando `reps` veces y mide tiempo total, fps y p99 de frame.
pub struct ThroughputSpec {
    pub reps: usize,
    /// (nombre, comando de shell). El comando debe terminar imprimiendo `__DONE__` (escrito como `__DO""NE__`).
    pub cases: Vec<(String, String)>,
    pub quiet_ms: u64,
    pub done: Box<dyn FnOnce(Vec<ThroughputCase>) + Send>,
}

#[derive(Default, Debug, Clone)]
pub struct ThroughputCase {
    pub name: String,
    /// desde escribir el comando hasta presentar el frame con el marcador final, ms
    pub total_ms: Vec<f64>,
    pub frames: Vec<f64>,
    pub fps: Vec<f64>,
    /// p99 del intervalo entre paints dentro de cada repetición, ms
    pub p99_frame_ms: Vec<f64>,
    pub max_frame_ms: Vec<f64>,
    pub mb_per_s: Vec<f64>,
    pub bytes: Vec<f64>,
    /// Story 36: paradas > 100 ms entre paints: filas `[rep, desplazamiento desde el inicio ms, intervalo ms, paint previo ms, paint siguiente ms]`.
    pub stalls: Vec<[f64; 5]>,
    pub failed: usize,
}

pub fn pct(v: &[f64], p: f64) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let r = p / 100. * (s.len() - 1) as f64;
    let (lo, hi) = (r.floor() as usize, r.ceil() as usize);
    s[lo] + (s[hi] - s[lo]) * (r - lo as f64)
}

impl ThroughputCase {
    /// JSON en el formato de `bench/results` (`candidate, route, scenario, unit, samples, p50, p95, notes` + extras).
    #[allow(clippy::format_in_format_args)]
    pub fn json(&self, variant: &str, notes: &str) -> String {
        let arr = |v: &[f64]| {
            format!(
                "[{}]",
                v.iter()
                    .map(|x| format!("{x:.3}"))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        };
        format!(
            "{{\"candidate\":\"agm\",\"route\":\"none\",\"scenario\":\"throughput\",\"variant\":\"{variant}\",\"unit\":\"ms\",\"n\":{},\"failed\":{},\"samples\":{},\"p50\":{:.3},\"p95\":{:.3},\"frames\":{},\"fps\":{},\"fps_p50\":{:.2},\"p99_frame_ms\":{},\"p99_frame_ms_p50\":{:.3},\"p99_frame_ms_p95\":{:.3},\"max_frame_ms\":{},\"mb_per_s\":{},\"mb_per_s_p50\":{:.2},\"bytes\":{},\"stalls\":{},\"notes\":\"{}\"}}",
            self.total_ms.len(), self.failed, arr(&self.total_ms), pct(&self.total_ms, 50.), pct(&self.total_ms, 95.), arr(&self.frames), arr(&self.fps), pct(&self.fps, 50.),
            arr(&self.p99_frame_ms), pct(&self.p99_frame_ms, 50.), pct(&self.p99_frame_ms, 95.), arr(&self.max_frame_ms), arr(&self.mb_per_s), pct(&self.mb_per_s, 50.), arr(&self.bytes),
            format!("[{}]", self.stalls.iter().map(|r| format!("[{:.0},{:.1},{:.1},{:.2},{:.2}]", r[0], r[1], r[2], r[3], r[4])).collect::<Vec<_>>().join(",")),
            notes.replace('"', "'"),
        )
    }
}

/// Registro de paints para el benchmark de throughput.
#[derive(Default)]
pub(super) struct Tput {
    pub(super) active: bool,
    pub(super) frames: Vec<Instant>,
    /// Story 36 (NFR-5): duración de cada paint (alineada con `frames`), para atribuir las paradas.
    pub(super) durs: Vec<f64>,
}

/// Story 36: anota la duración del paint al salir (con cualquier `return`).
pub(super) struct TputGuard<'a> {
    pub(super) tput: &'a Mutex<Tput>,
    pub(super) t0: Option<Instant>,
}

impl Drop for TputGuard<'_> {
    fn drop(&mut self) {
        if let Some(t0) = self.t0 {
            self.tput
                .lock()
                .unwrap()
                .durs
                .push(t0.elapsed().as_secs_f64() * 1000.);
        }
    }
}

/// Benchmark de latencia (NFR-2/3) con QPC interno (S22): inyecta `n` teclas y mide tecla → eco en pantalla.
pub struct BenchSpec {
    pub n: usize,
    /// Silencio de salida requerido antes de empezar (claude pinta durante unos segundos).
    pub quiet_ms: u64,
    pub done: Box<dyn FnOnce(BenchResult) + Send>,
}

#[derive(Default, Debug)]
pub struct BenchResult {
    /// tecla → eco presente en la rejilla, pintado y siguiente frame (t0 → t2p), ms. NFR-3 (extremo a extremo interno).
    pub total_ms: Vec<f64>,
    /// tecla → el `read()` de la PTY entrega el eco (tramo ConPTY+WSL+tmux+claude), ms.
    pub pty_ms: Vec<f64>,
    /// parte de la app: total - pty (entrada→write + eco leído→parseado→pintado→siguiente frame), ms. NFR-2.
    pub app_ms: Vec<f64>,
    pub timeouts: usize,
    pub note: String,
}

#[derive(Default)]
pub(super) struct Probe {
    pub(super) armed: bool,
    pub(super) ch: char,
    pub(super) t0: Option<Instant>,
    pub(super) t1: Option<Instant>,
    pub(super) t2: Option<Instant>,
    pub(super) t2p: Option<Instant>,
}

impl TermView {
    // ------------------------------------------------------------ bench de latencia
    pub(super) fn start_bench(&mut self, b: BenchSpec, cx: &mut Context<Self>) {
        let BenchSpec { n, quiet_ms, done } = b;
        cx.spawn(async move |this, cx| {
            let exec = cx.background_executor().clone();
            let t_wait = Instant::now();
            let mut res = BenchResult::default();
            // 1. contenido + silencio
            loop {
                exec.timer(Duration::from_millis(100)).await;
                let ready = this
                    .update(cx, |v, _| v.quiet_for(quiet_ms))
                    .unwrap_or(false);
                if ready || t_wait.elapsed() > Duration::from_secs(120) {
                    if !ready {
                        res.note = "no se alcanzó silencio de salida en 120 s".into();
                    }
                    break;
                }
            }
            exec.timer(Duration::from_millis(500)).await;
            // 2. n teclas
            let letters = b"abcdefghijklmnopqrstuvwxyz";
            let mut seed = 12345u64;
            let mut consecutive_fail = 0;
            for i in 0..n {
                let ch = letters[i % 26] as char;
                let ok = this
                    .update(cx, |v, _| {
                        *v.probe.lock().unwrap() = Probe {
                            armed: true,
                            ch,
                            t0: Some(Instant::now()),
                            ..Default::default()
                        };
                        v.input_text(&ch.to_string());
                    })
                    .is_ok();
                if !ok {
                    return;
                }
                let t_start = Instant::now();
                loop {
                    exec.timer(Duration::from_millis(1)).await;
                    let fin = this
                        .update(cx, |v, _| v.probe.lock().unwrap().t2p.is_some())
                        .unwrap_or(true);
                    if fin || t_start.elapsed() > Duration::from_secs(1) {
                        break;
                    }
                }
                let _ = this.update(cx, |v, _| {
                    let mut p = v.probe.lock().unwrap();
                    p.armed = false;
                    match (p.t0, p.t1, p.t2p) {
                        (Some(t0), Some(t1), Some(t2p)) => {
                            let ms = |a: Instant, b: Instant| {
                                b.saturating_duration_since(a).as_secs_f64() * 1000.
                            };
                            let (tot, pty) = (ms(t0, t2p), ms(t0, t1));
                            res.total_ms.push(tot);
                            res.pty_ms.push(pty);
                            res.app_ms.push(tot - pty);
                            consecutive_fail = 0;
                        }
                        _ => {
                            res.timeouts += 1;
                            consecutive_fail += 1;
                        }
                    }
                    drop(p);
                    v.write(b"\x7f"); // borrar la tecla de prueba
                });
                if consecutive_fail >= 20 && res.total_ms.is_empty() {
                    res.note = "20 timeouts seguidos sin ninguna muestra".into();
                    break;
                }
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                exec.timer(Duration::from_millis(120 + (seed >> 58))).await; // jitter para no sincronizar con vsync
            }
            done(res);
            cx.update(|cx| cx.quit());
        })
        .detach();
    }

    // ------------------------------------------------------------ bench de throughput (NFR-5)
    pub(super) fn start_throughput(&mut self, t: ThroughputSpec, cx: &mut Context<Self>) {
        let ThroughputSpec {
            reps,
            cases,
            quiet_ms,
            done,
        } = t;
        let tput = self.tput.clone();
        cx.spawn(async move |this, cx| {
            let exec = cx.background_executor().clone();
            let _ = wait_quiet(&this, cx, quiet_ms, Duration::from_secs(120)).await;
            let mut out: Vec<ThroughputCase> = Vec::new();
            for (name, cmd) in &cases {
                let mut case = ThroughputCase {
                    name: name.clone(),
                    ..Default::default()
                };
                for _rep in 0..reps {
                    exec.timer(Duration::from_millis(300)).await;
                    let b0 = this
                        .update(cx, |v, _| v.with_session(|s| s.bytes_total()).unwrap_or(0))
                        .unwrap_or(0);
                    let t0 = Instant::now();
                    {
                        let mut t = tput.lock().unwrap();
                        t.frames.clear();
                        t.durs.clear();
                        t.active = true;
                    }
                    let _ = this.update(cx, |v, _| v.write(cmd.as_bytes()));
                    // espera al marcador en la rejilla (fin de la salida); sondeo cada 5 ms
                    let mut t_mark: Option<Instant> = None;
                    while t0.elapsed() < Duration::from_secs(300) {
                        exec.timer(Duration::from_millis(5)).await;
                        let seen = this
                            .update(cx, |v, _| {
                                v.with_session(|s| s.screen_text().contains("__DONE__"))
                                    .unwrap_or(false)
                            })
                            .unwrap_or(true);
                        if seen {
                            t_mark = Some(Instant::now());
                            break;
                        }
                    }
                    // el frame que contiene el marcador: primer paint posterior a la detección
                    let mut t_end = None;
                    if let Some(tm) = t_mark {
                        for _ in 0..100 {
                            exec.timer(Duration::from_millis(2)).await;
                            if let Some(f) = tput.lock().unwrap().frames.iter().find(|f| **f >= tm)
                            {
                                t_end = Some(*f);
                                break;
                            }
                        }
                    }
                    let (frames, durs): (Vec<Instant>, Vec<f64>) = {
                        let mut t = tput.lock().unwrap();
                        t.active = false;
                        (std::mem::take(&mut t.frames), std::mem::take(&mut t.durs))
                    };
                    let b1 = this
                        .update(cx, |v, _| v.with_session(|s| s.bytes_total()).unwrap_or(0))
                        .unwrap_or(0);
                    match t_end.or(t_mark) {
                        Some(end) => {
                            let total = end.duration_since(t0).as_secs_f64();
                            // paradas > 100 ms (story 36): cuándo ocurren y cuánto duró el paint de cada lado
                            for (i, w) in frames.windows(2).enumerate() {
                                let dt = w[1].duration_since(w[0]).as_secs_f64() * 1000.;
                                if w[0] >= t0 && w[1] <= end && dt > 100. {
                                    let d = |k: usize| durs.get(k).copied().unwrap_or(f64::NAN);
                                    case.stalls.push([
                                        _rep as f64,
                                        w[0].duration_since(t0).as_secs_f64() * 1000.,
                                        dt,
                                        d(i),
                                        d(i + 1),
                                    ]);
                                }
                            }
                            let fr: Vec<Instant> = frames
                                .into_iter()
                                .filter(|f| *f >= t0 && *f <= end)
                                .collect();
                            let mut dts: Vec<f64> = fr
                                .windows(2)
                                .map(|w| w[1].duration_since(w[0]).as_secs_f64() * 1000.)
                                .collect();
                            if dts.is_empty() {
                                dts.push(0.);
                            }
                            case.total_ms.push(total * 1000.);
                            case.frames.push(fr.len() as f64);
                            case.fps.push(fr.len() as f64 / total);
                            case.p99_frame_ms.push(pct(&dts, 99.));
                            case.max_frame_ms
                                .push(dts.iter().cloned().fold(0., f64::max));
                            case.bytes.push((b1 - b0) as f64);
                            case.mb_per_s.push((b1 - b0) as f64 / 1e6 / total);
                        }
                        None => case.failed += 1,
                    }
                    let _ = wait_quiet(&this, cx, quiet_ms, Duration::from_secs(60)).await;
                    let _ = this.update(cx, |v, _| v.write(b"clear\r"));
                    exec.timer(Duration::from_millis(400)).await;
                }
                out.push(case);
            }
            done(out);
            cx.update(|cx| cx.quit());
        })
        .detach();
    }

    // ------------------------------------------------------------ modo remoto (verificación visual/automática)
    /// Lee líneas nuevas del fichero y las ejecuta:
    /// `w <texto>` escribe bytes crudos en la PTY (escapes `\r \n \e \t \\ \xHH`), `type <texto>` entra por el camino de
    /// texto (como WM_CHAR), `dump <ruta>` vuelca estado + pantalla, `sel c0 r0 c1 r1` selecciona (coordenadas de pantalla),
    /// `copy` copia la selección, `paste` pega el portapapeles, `clip <ruta>` vuelca el portapapeles, `scrollup <n>`/`scrolldown <n>`, `quit`.
    pub(super) fn start_remote(&mut self, file: std::path::PathBuf, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut done = 0usize;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                let txt = std::fs::read_to_string(&file).unwrap_or_default();
                let lines: Vec<String> = txt.lines().map(String::from).collect();
                while done < lines.len() {
                    let l = lines[done].clone();
                    done += 1;
                    if l == "quit" {
                        let _ = cx.update(|cx| cx.quit());
                        return;
                    }
                    if this.update(cx, |v, cx| v.remote_cmd(&l, cx)).is_err() {
                        return;
                    }
                }
            }
        })
        .detach();
    }

    pub(super) fn remote_cmd(&mut self, l: &str, cx: &mut Context<Self>) {
        let l = l.trim_start_matches('\u{feff}');
        if let Some(x) = l.strip_prefix("w ") {
            self.write(&unescape(x));
        } else if let Some(x) = l.strip_prefix("type ") {
            let t = String::from_utf8_lossy(&unescape(x)).into_owned();
            self.input_text(&t);
        } else if let Some(p) = l.strip_prefix("dump ") {
            let d = self
                .with_session(|s| {
                    let ts = s.term.lock().unwrap();
                    let g = ts.term.grid();
                    let l = self.layout.lock().unwrap();
                    format!(
                        "ALT_SCREEN={}\nSIZE={}x{} GEOM={},{},{},{},{}\nOFFSET={}\nCURSOR={},{}\nMODE={:?}\nSELECTED={:?}\n---\n{}",
                        ts.is_alt_screen(),
                        g.columns(),
                        g.screen_lines(),
                        f32::from(l.origin.x),
                        f32::from(l.origin.y),
                        l.cell_w,
                        l.cell_h,
                        pad(),
                        g.display_offset(),
                        g.cursor.point.line.0,
                        g.cursor.point.column.0,
                        ts.term.mode(),
                        ts.term.selection_to_string(),
                        ts.screen_text()
                    )
                })
                .unwrap_or_default();
            let _ = std::fs::write(p, d);
        } else if let Some(a) = l.strip_prefix("sel ") {
            let n: Vec<i32> = a
                .split_whitespace()
                .filter_map(|v| v.parse().ok())
                .collect();
            if n.len() == 4 {
                self.with_session(|s| {
                    let mut ts = s.term.lock().unwrap();
                    let off = ts.term.grid().display_offset() as i32;
                    let mut sel = Selection::new(
                        SelectionType::Simple,
                        GridPoint::new(Line(n[1] - off), Column(n[0] as usize)),
                        Side::Left,
                    );
                    sel.update(
                        GridPoint::new(Line(n[3] - off), Column(n[2] as usize)),
                        Side::Right,
                    );
                    ts.term.selection = Some(sel);
                });
                self.cache.lock().unwrap().force_full = true;
                cx.notify();
            }
        } else if l == "paste" {
            self.paste_clipboard(true, cx);
        } else if l == "ctrlv" {
            if !self.paste_clipboard(false, cx) {
                self.write(&[0x16]);
            }
        } else if let Some(p) = l.strip_prefix("menu ") {
            // `menu <x> <y>` abre el menú contextual en esa posición de ventana; `menu-run <n>` ejecuta la fila n.
            let n: Vec<f32> = p
                .split_whitespace()
                .filter_map(|v| v.parse().ok())
                .collect();
            if n.len() == 2 {
                self.open_menu(point(px(n[0]), px(n[1])), cx);
            }
        } else if let Some(p) = l.strip_prefix("menu-run ") {
            self.run_menu(p.trim().parse().unwrap_or(0), cx);
        } else if l == "copy" {
            self.copy_selection(cx);
        } else if let Some(p) = l.strip_prefix("clip ") {
            let t = cx
                .read_from_clipboard()
                .and_then(|c| c.text())
                .unwrap_or_default();
            let _ = std::fs::write(p, t);
        } else if let Some(n) = l.strip_prefix("scrollup ") {
            let n: i32 = n.trim().parse().unwrap_or(1);
            self.with_session(|s| s.term.lock().unwrap().term.scroll_display(Scroll::Delta(n)));
            cx.notify();
        } else if let Some(n) = l.strip_prefix("scrolldown ") {
            let n: i32 = n.trim().parse().unwrap_or(1);
            self.with_session(|s| {
                s.term
                    .lock()
                    .unwrap()
                    .term
                    .scroll_display(Scroll::Delta(-n))
            });
            cx.notify();
        }
    }

    pub(super) fn quiet_for(&self, ms: u64) -> bool {
        self.with_session(|s| {
            s.last_output_at()
                .is_some_and(|t| t.elapsed() >= Duration::from_millis(ms))
                && s.screen_text().chars().any(|c| !c.is_whitespace())
        })
        .unwrap_or(false)
    }
}

/// Espera a que la salida lleve `quiet_ms` en silencio (y haya contenido), hasta `max`.
pub(super) async fn wait_quiet(
    this: &WeakEntity<TermView>,
    cx: &mut AsyncApp,
    quiet_ms: u64,
    max: Duration,
) -> bool {
    let exec = cx.background_executor().clone();
    let t = Instant::now();
    loop {
        exec.timer(Duration::from_millis(100)).await;
        let q = this
            .update(cx, |v, _| v.quiet_for(quiet_ms))
            .unwrap_or(true);
        if q || t.elapsed() > max {
            return q;
        }
    }
}

/// Escapes del modo remoto: `\r \n \e \t \\ \xHH`.
pub(super) fn unescape(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut o = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 1 < b.len() {
            i += 1;
            match b[i] {
                b'r' => o.push(b'\r'),
                b'n' => o.push(b'\n'),
                b't' => o.push(b'\t'),
                b'e' => o.push(0x1b),
                b'\\' => o.push(b'\\'),
                b'x' if i + 2 < b.len() => {
                    if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                        o.push(v);
                        i += 2;
                    }
                }
                c => o.push(c),
            }
        } else {
            o.push(b[i]);
        }
        i += 1;
    }
    o
}

/// ¿Está el eco de la tecla `ch` en la rejilla? Caja de entrada de claude (`>`/`❯`, espacio, tecla) o,
/// en un shell, la celda a la izquierda del cursor.
pub(super) fn echo_in_grid(term: &Term<Listener>, ch: char, nrows: usize, ncols: usize) -> bool {
    let g = term.grid();
    let cp = g.cursor.point;
    for l in 0..nrows as i32 {
        let row = &g[Line(l)];
        for c in 0..ncols.saturating_sub(2) {
            let a = row[Column(c)].c;
            let b = row[Column(c + 1)].c;
            if (a == '>' || a == '\u{276f}')
                && (b == ' ' || b == '\u{a0}')
                && row[Column(c + 2)].c == ch
            {
                return true;
            }
        }
    }
    cp.column.0 > 0 && g[cp.line][Column(cp.column.0 - 1)].c == ch
}
