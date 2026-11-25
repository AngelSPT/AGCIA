//! Story 71 (FR-54, architecture §11.3, S154–S157): estado del scrollback de tmux de un panel y canal para consultarlo y
//! moverlo sin sondeo.
//!
//! - [`TmuxScroll`]: UNA consulta `display-message -p` con [`agm_proto::TMUX_SCROLL_FORMAT`] (formato ampliado de la story
//!   52). [`parse_scroll`] trata el formato viejo o una salida rara como «desconocido» (`None`), nunca con pánico.
//! - Métricas en líneas, puras ([`Metrics`]): `content = history + height`, `viewport = height`,
//!   `offset = history − pos` (desde ARRIBA, como el desplazamiento de una barra: en el fondo `offset` es el máximo,
//!   `content − viewport`; en el extremo superior del historial es 0). [`goto_line_for`] es la inversa (`N` de
//!   `goto-line`). Sin historial o con pantalla alternativa no hay barra ([`has_bar`], S157).
//! - [`ScrollRoute`]: ejecuta un [`TmuxOp`] por el helper de la distro (feature `tmux`, ~ms) y, si el helper es antiguo o no
//!   está, por `wsl.exe` en modo degradado (0,1–0,5 s por orden) con un aviso de una sola vez. Nunca envía teclas al
//!   programa del panel (solo comandos del modo copia) ni pasa nada por un shell.
use crate::tree::{HelperPool, TmuxFail};
pub use agm_proto::TmuxOp;
use agm_proto::{tmux_scroll_args, TmuxReq};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Estado de scrollback del panel activo de una sesión tmux.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TmuxScroll {
    /// `#{pane_in_mode}`: el panel está en un modo de tmux (modo copia).
    pub in_mode: bool,
    /// `#{pane_id}` (`%<n>`).
    pub pane_id: String,
    /// `#{history_size}`: líneas de historial por encima de la pantalla.
    pub history: u32,
    /// `#{scroll_position}`: líneas subidas desde el fondo en modo copia (vacío fuera del modo ⇒ 0).
    pub pos: u32,
    /// `#{alternate_on}`: pantalla alternativa (vim, TUI a pantalla completa).
    pub alt: bool,
    /// `#{pane_height}`: filas visibles.
    pub height: u32,
}

/// Geometría de la barra en líneas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Metrics {
    /// Líneas totales: historial + pantalla.
    pub content: u32,
    /// Líneas visibles.
    pub viewport: u32,
    /// Primera línea visible contada desde arriba (0 = extremo superior del historial; `content − viewport` = fondo).
    pub offset: u32,
}

impl Metrics {
    /// Desplazamiento máximo (`content − viewport`): la vista viva.
    pub fn max_offset(&self) -> u32 {
        self.content.saturating_sub(self.viewport)
    }
}

/// ¿Se muestra la barra? Solo con historial y fuera de la pantalla alternativa (AC1 de FR-54, S157).
pub fn has_bar(alt: bool, history: u32) -> bool {
    !alt && history > 0
}

/// Línea de `goto-line` (= `#{scroll_position}` resultante) para dejar la vista en `offset` (desde arriba). Un `offset`
/// mayor que el historial se acota al fondo (0).
pub fn goto_line_for(history: u32, offset: u32) -> u32 {
    history.saturating_sub(offset)
}

impl TmuxScroll {
    pub fn metrics(&self) -> Metrics {
        let pos = if self.in_mode { self.pos.min(self.history) } else { 0 };
        Metrics { content: self.history.saturating_add(self.height), viewport: self.height, offset: self.history - pos }
    }
    pub fn has_bar(&self) -> bool {
        has_bar(self.alt, self.history)
    }
    /// `N` de `goto-line` para dejar la vista en `offset` (ver [`goto_line_for`]).
    pub fn goto_line_for(&self, offset: u32) -> u32 {
        goto_line_for(self.history, offset)
    }
    /// En el fondo (vista viva o modo copia en la última línea).
    pub fn at_bottom(&self) -> bool {
        !self.in_mode || self.pos == 0
    }
}

/// Interpreta la salida de [`agm_proto::TMUX_SCROLL_FORMAT`] (primera línea). `None` = «desconocido»: formato viejo
/// (`#{pane_in_mode} #{pane_id}`), campos que no son números, panel inexistente (tmux imprime campos vacíos) o vacío.
pub fn parse_scroll(out: &str) -> Option<TmuxScroll> {
    let line = out.lines().next()?.trim_end_matches('\r');
    let f: Vec<&str> = line.split(' ').collect();
    if f.len() != 6 {
        return None;
    }
    let flag = |s: &str| match s {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    };
    let num = |s: &str| s.parse::<u32>().ok();
    let in_mode = flag(f[0])?;
    let pane_id = f[1];
    if !pane_id.strip_prefix('%').is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit())) {
        return None;
    }
    let pos = match f[3] {
        "" => 0,
        s => num(s)?,
    };
    Some(TmuxScroll { in_mode, pane_id: pane_id.into(), history: num(f[2])?, pos: if in_mode { pos } else { 0 }, alt: flag(f[4])?, height: num(f[5])? })
}

/// Orden por el helper: `Ok(salida)` o el fallo.
pub type FastFn = Box<dyn Fn(&TmuxReq) -> Result<String, TmuxFail> + Send + Sync>;
/// Orden degradada: argumentos de `tmux` (sin el ejecutable) -> salida estándar (`None` si no se pudo ejecutar).
pub type SlowFn = Box<dyn Fn(&[String]) -> Option<String> + Send + Sync>;
/// Lo que la UI guarda por panel (`TmuxOps::scroll`).
pub type ScrollFn = Arc<dyn Fn(TmuxOp) -> Option<TmuxScroll> + Send + Sync>;

/// Aviso único del modo degradado.
pub const DEGRADED_NOTICE: &str = "reinstala el helper para una barra fluida";
/// Tras un fallo de conexión con el helper (no instalado, caído), cuánto se usa `wsl.exe` antes de reintentar el helper: un
/// helper ausente no se relanza en cada orden.
pub const FAST_RETRY: Duration = Duration::from_secs(30);

/// Canal de scrollback de tmux compartido por todos los paneles de un socket (un aviso por app, no por panel).
pub struct ScrollRoute {
    socket: String,
    fast: Option<FastFn>,
    slow: SlowFn,
    notice: Box<dyn Fn(&str) + Send + Sync>,
    /// El helper es antiguo (sin `tmux`): degradado hasta reiniciar la app.
    old: AtomicBool,
    /// Último fallo de conexión con el helper.
    down_at: Mutex<Option<Instant>>,
    warned: AtomicBool,
}

impl ScrollRoute {
    /// `fast = None`: sin helper (siempre degradado). `notice` recibe [`DEGRADED_NOTICE`] la primera vez que se degrada.
    pub fn new(socket: &str, fast: Option<FastFn>, slow: SlowFn, notice: Box<dyn Fn(&str) + Send + Sync>) -> Arc<Self> {
        Arc::new(Self { socket: socket.into(), fast, slow, notice, old: false.into(), down_at: Mutex::new(None), warned: false.into() })
    }

    /// Producción: helper compartido de `distro` y, si no, `wsl.exe -d <distro> --exec tmux …`.
    pub fn wsl(pool: Arc<HelperPool>, distro: &str, socket: &str, notice: Box<dyn Fn(&str) + Send + Sync>) -> Arc<Self> {
        let (d1, d2) = (distro.to_string(), distro.to_string());
        let fast: FastFn = Box::new(move |req| pool.tmux(&d1, req));
        let slow: SlowFn = Box::new(move |args| {
            let mut argv = vec!["tmux".to_string()];
            argv.extend_from_slice(args);
            // El tope de `wsl.exe` es mayor que el del helper: incluye el arranque de `wsl.exe` (0,1–0,5 s).
            crate::sessions::run_wsl_out(&d2, &argv, Duration::from_millis(agm_proto::TMUX_TIMEOUT_MS * 2)).ok().map(|(_, out)| out)
        });
        Self::new(socket, Some(fast), slow, notice)
    }

    /// ¿Se está usando `wsl.exe` (sin helper con `tmux`)? La UI aplica entonces el arrastre una sola vez al soltar (§11.3).
    pub fn degraded(&self) -> bool {
        self.fast.is_none() || self.old.load(Ordering::SeqCst) || self.down_at.lock().unwrap().is_some_and(|t| t.elapsed() < FAST_RETRY)
    }

    /// Ejecuta `op` en la sesión y devuelve el estado posterior; `None` = no se pudo saber (sesión inexistente, nombre no
    /// válido, tmux sin responder). Bloqueante: llamar desde un hilo de fondo.
    pub fn run(&self, session: &str, op: TmuxOp) -> Option<TmuxScroll> {
        let args = tmux_scroll_args(&self.socket, session, op)?;
        if let (Some(fast), false) = (&self.fast, self.degraded()) {
            let req = TmuxReq { socket: self.socket.clone(), session: session.into(), op };
            match fast(&req) {
                Ok(out) => {
                    *self.down_at.lock().unwrap() = None;
                    return parse_scroll(&out);
                }
                // El helper respondió: tmux falló o la sesión no existe; `wsl.exe` no daría otra cosa.
                Err(TmuxFail::Remote(..)) => return None,
                Err(TmuxFail::Old(_)) => self.old.store(true, Ordering::SeqCst),
                Err(TmuxFail::Down(_)) => *self.down_at.lock().unwrap() = Some(Instant::now()),
            }
        }
        if !self.warned.swap(true, Ordering::SeqCst) {
            (self.notice)(DEGRADED_NOTICE);
        }
        parse_scroll(&(self.slow)(&args)?)
    }

    /// Cierre por panel para `TmuxOps::scroll`.
    pub fn for_session(self: &Arc<Self>, session: &str) -> ScrollFn {
        let (me, s) = (self.clone(), session.to_string());
        Arc::new(move |op| me.run(&s, op))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(in_mode: bool, history: u32, pos: u32, alt: bool, height: u32) -> TmuxScroll {
        TmuxScroll { in_mode, pane_id: "%1".into(), history, pos, alt, height }
    }

    #[test]
    fn parse_con_y_sin_campos_nuevos() {
        assert_eq!(parse_scroll("0 %0 184  0 20\n"), Some(st(false, 184, 0, false, 20)).map(|s| TmuxScroll { pane_id: "%0".into(), ..s }));
        assert_eq!(parse_scroll("1 %7 184 50 0 20\n").unwrap(), TmuxScroll { in_mode: true, pane_id: "%7".into(), history: 184, pos: 50, alt: false, height: 20 });
        assert!(parse_scroll("0 %3 0  1 40").unwrap().alt);
        assert_eq!(parse_scroll("1 %3 10 4 0 5\r\n").unwrap().pos, 4);
        // formato viejo de la story 52, vacíos, panel inexistente (tmux imprime campos vacíos) y basura: «desconocido»
        for raw in ["1 %5", "0 %5\n", "", "\n", "     \n", "x %1 1  0 1", "1 1 1  0 1", "1 %1 -1  0 1", "1 %1 1 a 0 1", "1 %1 1  2 1", "1 %1 1  0 1 extra", "1 %1 99999999999  0 1", "ñ ñ ñ ñ ñ ñ"] {
            assert_eq!(parse_scroll(raw), None, "{raw:?}");
        }
        // fuera del modo copia la posición es la vista viva, aunque tmux imprimiera un número
        assert_eq!(parse_scroll("0 %1 10 3 0 5").unwrap().pos, 0);
    }

    #[test]
    fn metricas_y_barra() {
        // sin historial ⇒ sin barra; pantalla alternativa ⇒ sin barra
        assert!(!has_bar(false, 0) && !st(false, 0, 0, false, 40).has_bar());
        assert!(!has_bar(true, 500) && !st(false, 500, 0, true, 40).has_bar());
        assert!(has_bar(false, 1));
        // fondo (vista viva o pos = 0): offset máximo desde arriba = content − viewport, pulgar abajo
        let fondo = st(false, 100, 0, false, 40);
        let m = fondo.metrics();
        assert_eq!(m, Metrics { content: 140, viewport: 40, offset: 100 });
        assert_eq!(m.offset, m.max_offset());
        assert!(fondo.at_bottom() && st(true, 100, 0, false, 40).at_bottom());
        // extremo superior del historial: offset 0
        let arriba = st(true, 100, 100, false, 40);
        assert_eq!(arriba.metrics().offset, 0);
        assert!(!arriba.at_bottom());
        // intermedio y posición mayor que el historial (acotada)
        assert_eq!(st(true, 100, 30, false, 40).metrics().offset, 70);
        assert_eq!(st(true, 100, 500, false, 40).metrics().offset, 0);
        // goto_line_for es la inversa de offset
        for pos in [0, 1, 30, 99, 100] {
            let s = st(true, 100, pos, false, 40);
            assert_eq!(s.goto_line_for(s.metrics().offset), pos);
        }
        assert_eq!(goto_line_for(100, 1000), 0, "más allá del fondo ⇒ fondo");
        assert_eq!(st(false, u32::MAX, 0, false, 10).metrics().content, u32::MAX, "sin desbordar");
    }

    fn route(fast: Option<FastFn>, slow_out: Option<&'static str>, calls: Arc<Mutex<Vec<String>>>, notices: Arc<Mutex<u32>>) -> Arc<ScrollRoute> {
        let c = calls.clone();
        let slow: SlowFn = Box::new(move |a| {
            c.lock().unwrap().push(format!("slow {}", a.join(" ")));
            slow_out.map(String::from)
        });
        ScrollRoute::new("agm", fast, slow, Box::new(move |_| *notices.lock().unwrap() += 1))
    }

    #[test]
    fn helper_con_feature_no_degrada() {
        let calls = Arc::new(Mutex::new(vec![]));
        let n = Arc::new(Mutex::new(0));
        let c = calls.clone();
        let fast: FastFn = Box::new(move |r| {
            c.lock().unwrap().push(format!("fast {:?}", r.op));
            Ok("1 %2 50 9 0 10\n".into())
        });
        let r = route(Some(fast), None, calls.clone(), n.clone());
        assert_eq!(r.run("s-1", TmuxOp::Goto { n: 9 }).unwrap().pos, 9);
        assert!(!r.degraded());
        assert_eq!(*n.lock().unwrap(), 0);
        assert_eq!(calls.lock().unwrap().as_slice(), ["fast Goto { n: 9 }"]);
        // nombres no válidos: no se ejecuta nada
        assert_eq!(r.run("a;b", TmuxOp::Query), None);
        assert_eq!(calls.lock().unwrap().len(), 1);
    }

    #[test]
    fn helper_antiguo_degrada_a_wsl_con_un_solo_aviso() {
        let calls = Arc::new(Mutex::new(vec![]));
        let n = Arc::new(Mutex::new(0));
        let c = calls.clone();
        let fast: FastFn = Box::new(move |_| {
            c.lock().unwrap().push("fast".into());
            Err(TmuxFail::Old("viejo".into()))
        });
        let r = route(Some(fast), Some("0 %2 50  0 10\n"), calls.clone(), n.clone());
        for _ in 0..3 {
            assert_eq!(r.run("s-1", TmuxOp::Query).unwrap().history, 50);
        }
        assert!(r.degraded());
        assert_eq!(*n.lock().unwrap(), 1, "aviso único");
        let v = calls.lock().unwrap().clone();
        assert_eq!(v.iter().filter(|s| *s == "fast").count(), 1, "un helper antiguo no se vuelve a preguntar: {v:?}");
        assert_eq!(v[1], format!("slow -L agm display-message -p -t =s-1: {}", agm_proto::TMUX_SCROLL_FORMAT));
    }

    #[test]
    fn helper_caido_degrada_y_reintenta_tras_la_espera() {
        let calls = Arc::new(Mutex::new(vec![]));
        let n = Arc::new(Mutex::new(0));
        let fast: FastFn = Box::new(|_| Err(TmuxFail::Down("sin helper".into())));
        let r = route(Some(fast), Some("0 %2 5  0 10"), calls.clone(), n.clone());
        assert!(r.run("s", TmuxOp::Cancel).is_some());
        assert!(r.degraded());
        // pasada la espera, se vuelve a probar el helper
        *r.down_at.lock().unwrap() = Some(Instant::now() - FAST_RETRY - Duration::from_millis(1));
        assert!(!r.degraded());
        // error remoto (sesión inexistente): ni degradado ni `wsl.exe`
        let fast: FastFn = Box::new(|_| Err(TmuxFail::Remote(Some("failed".into()), "can't find session".into())));
        let r2 = route(Some(fast), Some("0 %2 5  0 10"), calls.clone(), n.clone());
        let before = calls.lock().unwrap().len();
        assert_eq!(r2.run("s", TmuxOp::Query), None);
        assert_eq!(calls.lock().unwrap().len(), before);
        // sin helper en absoluto: siempre degradado
        let r3 = route(None, None, calls, n);
        assert!(r3.degraded() && r3.run("s", TmuxOp::Query).is_none());
    }
}
