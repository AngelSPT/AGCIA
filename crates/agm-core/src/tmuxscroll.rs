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
use crate::diag::LockOk;
use crate::termpaste::PasteContext;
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
        let pos = if self.in_mode {
            self.pos.min(self.history)
        } else {
            0
        };
        Metrics {
            content: self.history.saturating_add(self.height),
            viewport: self.height,
            offset: self.history - pos,
        }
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
    if !pane_id
        .strip_prefix('%')
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
    {
        return None;
    }
    let pos = match f[3] {
        "" => 0,
        s => num(s)?,
    };
    Some(TmuxScroll {
        in_mode,
        pane_id: pane_id.into(),
        history: num(f[2])?,
        pos: if in_mode { pos } else { 0 },
        alt: flag(f[4])?,
        height: num(f[5])?,
    })
}

/// Orden por el helper: `Ok(salida)` o el fallo.
pub type FastFn = Box<dyn Fn(&TmuxReq) -> Result<String, TmuxFail> + Send + Sync>;
/// Orden degradada: argumentos de `tmux` (sin el ejecutable) -> salida estándar (`None` si no se pudo ejecutar).
pub type SlowFn = Box<dyn Fn(&[String]) -> Option<String> + Send + Sync>;
/// Lo que la UI guarda por panel (`TmuxOps::scroll`).
pub type ScrollFn = Arc<dyn Fn(TmuxOp) -> Option<TmuxScroll> + Send + Sync>;
pub type PasteFn = Arc<dyn Fn() -> Option<PasteContext> + Send + Sync>;

/// Story 81: lo que la UI guarda por panel para saber su cwd (`TmuxOps::cwd`): `(pane_current_path, $HOME)`.
pub type CwdFn = Arc<dyn Fn() -> Option<(String, String)> + Send + Sync>;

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
    /// Aviso único (log, no toast) de que el helper no entiende `Cwd` (R56).
    cwd_warned: AtomicBool,
}

impl ScrollRoute {
    /// `fast = None`: sin helper (siempre degradado). `notice` recibe [`DEGRADED_NOTICE`] la primera vez que se degrada.
    pub fn new(
        socket: &str,
        fast: Option<FastFn>,
        slow: SlowFn,
        notice: Box<dyn Fn(&str) + Send + Sync>,
    ) -> Arc<Self> {
        Arc::new(Self {
            socket: socket.into(),
            fast,
            slow,
            notice,
            old: false.into(),
            down_at: Mutex::new(None),
            warned: false.into(),
            cwd_warned: false.into(),
        })
    }

    /// Producción: helper compartido de `distro` y, si no, `wsl.exe -d <distro> --exec tmux …`.
    pub fn wsl(
        pool: Arc<HelperPool>,
        distro: &str,
        socket: &str,
        notice: Box<dyn Fn(&str) + Send + Sync>,
    ) -> Arc<Self> {
        let (d1, d2) = (distro.to_string(), distro.to_string());
        let fast: FastFn = Box::new(move |req| pool.tmux(&d1, req));
        let slow: SlowFn = Box::new(move |args| {
            let mut argv = vec!["tmux".to_string()];
            argv.extend_from_slice(args);
            // El tope de `wsl.exe` es mayor que el del helper: incluye el arranque de `wsl.exe` (0,1–0,5 s).
            crate::sessions::run_wsl_out(
                &d2,
                &argv,
                Duration::from_millis(agm_proto::TMUX_TIMEOUT_MS * 2),
            )
            .ok()
            .map(|(_, out)| out)
        });
        Self::new(socket, Some(fast), slow, notice)
    }

    /// ¿Se está usando `wsl.exe` (sin helper con `tmux`)? La UI aplica entonces el arrastre una sola vez al soltar (§11.3).
    pub fn degraded(&self) -> bool {
        self.fast.is_none()
            || self.old.load(Ordering::SeqCst)
            || self
                .down_at
                .lock_ok()
                .is_some_and(|t| t.elapsed() < FAST_RETRY)
    }

    /// Ejecuta `op` en la sesión y devuelve el estado posterior; `None` = no se pudo saber (sesión inexistente, nombre no
    /// válido, tmux sin responder). Bloqueante: llamar desde un hilo de fondo.
    pub fn run(&self, session: &str, op: TmuxOp) -> Option<TmuxScroll> {
        parse_scroll(&self.query_raw(session, op)?)
    }

    fn query_raw(&self, session: &str, op: TmuxOp) -> Option<String> {
        let args = tmux_scroll_args(&self.socket, session, op)?;
        if let (Some(fast), false) = (&self.fast, self.degraded()) {
            let req = TmuxReq {
                socket: self.socket.clone(),
                session: session.into(),
                op,
            };
            match fast(&req) {
                Ok(out) => {
                    *self.down_at.lock_ok() = None;
                    return Some(out);
                }
                // Un helper anterior no entiende esta operación aditiva. Repetir solo esta
                // lectura por WSL no deshabilita la ruta rápida de scroll ni duplica órdenes.
                Err(TmuxFail::Remote(Some(code), _))
                    if op == TmuxOp::PasteContext && code == agm_proto::CODE_INVALID =>
                {
                    return (self.slow)(&args);
                }
                // El helper respondió: tmux falló o la sesión no existe; `wsl.exe` no daría otra cosa.
                Err(TmuxFail::Remote(..)) => return None,
                Err(TmuxFail::Old(_)) => self.old.store(true, Ordering::SeqCst),
                Err(TmuxFail::Down(_)) => *self.down_at.lock_ok() = Some(Instant::now()),
            }
        }
        if !self.warned.swap(true, Ordering::SeqCst) {
            (self.notice)(DEGRADED_NOTICE);
        }
        (self.slow)(&args)
    }

    /// Solo se ejecuta en el hilo de fondo de Ctrl+V.
    pub fn paste_for_session(self: &Arc<Self>, session: &str) -> PasteFn {
        let (route, session) = (self.clone(), session.to_owned());
        Arc::new(move || PasteContext::parse(&route.query_raw(&session, TmuxOp::PasteContext)?))
    }

    /// Story 81 (v1.5, S193): `(pane_current_path, $HOME)` del panel activo de `session`, o `None` (= solo la raíz del proyecto,
    /// sin `~`). Por el helper (`TmuxOp::Cwd`) o, sin helper o con uno sin `tmux`, por `wsl.exe` (0,1–0,5 s; sin `$HOME`:
    /// `home` vacío). Un helper con `tmux` pero sin `Cwd` responde `invalid`: se degrada a la raíz con UN aviso en el log
    /// (R56), sin toast y sin reintentar por `wsl.exe`. Bloqueante: hilo de fondo.
    pub fn cwd(&self, session: &str) -> Option<(String, String)> {
        let args = tmux_scroll_args(&self.socket, session, TmuxOp::Cwd)?;
        if let (Some(fast), false) = (&self.fast, self.degraded()) {
            let req = TmuxReq {
                socket: self.socket.clone(),
                session: session.into(),
                op: TmuxOp::Cwd,
            };
            match fast(&req) {
                Ok(out) => {
                    *self.down_at.lock_ok() = None;
                    return agm_proto::parse_tmux_cwd(&out);
                }
                Err(TmuxFail::Remote(code, _)) => {
                    if code.as_deref() == Some(agm_proto::CODE_INVALID)
                        && !self.cwd_warned.swap(true, Ordering::SeqCst)
                    {
                        eprintln!("agm: el helper instalado no entiende «cwd» de tmux: los enlaces de ruta solo usan la raíz del proyecto (reinstálalo con scripts/install-helper.sh)");
                    }
                    return None;
                }
                Err(TmuxFail::Old(_)) => self.old.store(true, Ordering::SeqCst),
                Err(TmuxFail::Down(_)) => *self.down_at.lock_ok() = Some(Instant::now()),
            }
        }
        agm_proto::parse_tmux_cwd(&(self.slow)(&args)?)
    }

    /// Cierre por panel para `TmuxOps::cwd` (story 81), junto a [`for_session`](Self::for_session).
    pub fn cwd_for_session(self: &Arc<Self>, session: &str) -> CwdFn {
        let (me, s) = (self.clone(), session.to_string());
        Arc::new(move || me.cwd(&s))
    }

    /// Cierre por panel para `TmuxOps::scroll`.
    pub fn for_session(self: &Arc<Self>, session: &str) -> ScrollFn {
        let (me, s) = (self.clone(), session.to_string());
        Arc::new(move |op| me.run(&s, op))
    }
}

// ------------------------------------------------------------------------------------------------ story 72: barra
/// Silencio de salida del PTY tras el que se consulta el estado (S154, política (a)).
pub const OUTPUT_QUIET: Duration = Duration::from_millis(400);
/// Como mucho una consulta por salida cada tanto, aunque la salida no pare (R37).
pub const OUTPUT_EVERY: Duration = Duration::from_secs(2);
/// Líneas por muesca de rueda en modo copia (`send -X -N 5 scroll-up` por defecto de tmux): movimiento optimista.
pub const WHEEL_LINES: u32 = 5;
/// Tope de la retención de teclas mientras viaja un `cancel` (nunca deja la entrada retenida más que esto).
pub const HOLD_MAX: Duration = Duration::from_secs(5);

/// Política de la barra de UNA terminal con tmux (story 72, FR-54, §11.3, S154–S157). Pura y con reloj inyectado: la UI
/// le cuenta eventos (salida, rueda, arrastre, resultados) y ella decide qué orden enviar, sin sondeo.
///
/// - Una sola orden en vuelo ([`next`](Self::next)/[`done`](Self::done)); mientras tanto la última petición gana.
/// - Arrastre: cada movimiento pide `Goto{n}` (que entra solo en modo copia: nada se envía si solo se pulsa y se suelta);
///   soltar en el fondo pide `Cancel` (vista viva); soltar en otro punto deja el modo copia, como la rueda. En modo
///   degradado (sin helper) el arrastre solo mueve el pulgar y se aplica UNA vez al soltar.
/// - Consultas por salida: con [`OUTPUT_QUIET`] de silencio y como mucho cada [`OUTPUT_EVERY`]; en reposo ninguna.
/// - Mientras viaja un `Cancel` pedido por la barra, las teclas se retienen (como mucho [`HOLD_MAX`]) y se entregan al
///   llegar la respuesta: al soltar en el fondo se puede teclear al instante sin que las letras caigan en el modo copia.
#[derive(Debug, Default)]
pub struct BarCtl {
    known: Option<TmuxScroll>,
    /// Posición optimista mientras se arrastra o hasta que tmux confirma, en líneas DESDE EL FONDO (el `N` de `goto-line`):
    /// si el historial crece durante el gesto (Claude escribiendo), el fondo sigue siendo el fondo (0) y soltar ahí cancela.
    view: Option<u32>,
    drag: bool,
    /// En este gesto se envió algo que entra en modo copia.
    sent: bool,
    inflight: Option<TmuxOp>,
    pending: Option<TmuxOp>,
    /// Hubo salida desde la última consulta.
    stale: bool,
    out_first: Option<Instant>,
    out_last: Option<Instant>,
    last_query: Option<Instant>,
    hold_since: Option<Instant>,
    /// Órdenes enviadas a tmux (consultas incluidas): contador para tests y diagnóstico.
    pub sent_ops: u64,
}

impl BarCtl {
    /// Métricas en líneas, con el desplazamiento optimista aplicado; `None` = sin barra (desconocido, sin historial o
    /// pantalla alternativa).
    pub fn metrics(&self) -> Option<Metrics> {
        let k = self.known.as_ref().filter(|k| k.has_bar())?;
        let mut m = k.metrics();
        if let Some(n) = self.view {
            m.offset = m.max_offset().saturating_sub(n);
        }
        Some(m)
    }
    pub fn known(&self) -> Option<&TmuxScroll> {
        self.known.as_ref()
    }
    pub fn dragging(&self) -> bool {
        self.drag
    }
    /// Hay una orden en vuelo, una pendiente o un arrastre: un resultado de otra consulta no debe pisar el estado.
    pub fn busy(&self) -> bool {
        self.drag || self.inflight.is_some() || self.pending.is_some()
    }
    /// Hubo salida sin consultar después.
    pub fn stale(&self) -> bool {
        self.stale
    }
    /// La barra ya pidió entrar en modo copia en este arrastre (la banda de la story 52 aparece de forma optimista).
    pub fn optimistic_copy(&self) -> bool {
        self.sent && self.drag
    }

    /// Salida del PTY: el estado puede haber cambiado (historial, pantalla alternativa).
    pub fn on_output(&mut self, now: Instant) {
        self.stale = true;
        self.out_first.get_or_insert(now);
        self.out_last = Some(now);
    }
    /// Cuánto falta para la consulta por salida (`Some(0)` = ya); `None` = nada que consultar.
    pub fn output_wait(&self, now: Instant) -> Option<Duration> {
        if !self.stale {
            return None;
        }
        let (first, last) = (self.out_first?, self.out_last?);
        let mut due = (last + OUTPUT_QUIET).min(first + OUTPUT_EVERY);
        if let Some(q) = self.last_query {
            due = due.max(q + OUTPUT_EVERY);
        }
        Some(due.saturating_duration_since(now))
    }
    /// Pide una consulta (salida, hover sobre un panel `stale`). No pisa otra orden ni un arrastre.
    pub fn request_query(&mut self) {
        if !self.busy() {
            self.pending = Some(TmuxOp::Query);
        }
    }

    /// Siguiente orden a enviar (queda en vuelo); `None` si ya hay una en vuelo o nada pendiente.
    pub fn next(&mut self, now: Instant) -> Option<TmuxOp> {
        if self.inflight.is_some() {
            return None;
        }
        let op = self.pending.take()?;
        self.inflight = Some(op);
        self.sent_ops += 1;
        // toda orden devuelve el estado completo: cuenta como consulta
        self.last_query = Some(now);
        self.stale = false;
        self.out_first = None;
        if op == TmuxOp::Cancel {
            self.hold_since.get_or_insert(now);
        }
        Some(op)
    }

    /// Llega el resultado de la orden en vuelo (`None` = no se pudo saber). Devuelve la orden que terminó.
    pub fn done(&mut self, res: Option<TmuxScroll>) -> Option<TmuxOp> {
        let op = self.inflight.take();
        if let Some(s) = res {
            self.known = Some(s);
        } else if op.is_some_and(|o| o != TmuxOp::Query) {
            // una orden sin confirmar: el estado real es desconocido hasta la próxima consulta
            self.stale = true;
        }
        if op == Some(TmuxOp::Cancel) {
            self.hold_since = None;
        }
        if self.pending.is_none() && !self.drag {
            self.view = None;
            self.sent = false;
        }
        op
    }

    /// Resultado de una consulta ajena a la cola (la diferida de la story 52): solo se adopta con la barra quieta.
    pub fn adopt(&mut self, s: TmuxScroll) -> bool {
        if self.busy() {
            return false;
        }
        self.known = Some(s);
        self.view = None;
        self.stale = false;
        self.out_first = None;
        true
    }

    /// «Recuperar terminal» / reenganche: se olvida cualquier gesto y la vista vuelve al fondo (la consulta posterior manda).
    pub fn reset(&mut self) {
        self.drag = false;
        self.sent = false;
        self.view = None;
        self.pending = None;
        self.hold_since = None;
        if let Some(k) = self.known.as_mut() {
            k.in_mode = false;
            k.pos = 0;
        }
        self.stale = true;
    }

    /// ¿Se retienen las teclas? Solo mientras viaja un `Cancel` de la barra y como mucho [`HOLD_MAX`].
    pub fn holding(&self, now: Instant) -> bool {
        self.hold_since
            .is_some_and(|t| now.saturating_duration_since(t) < HOLD_MAX)
    }

    fn max(&self) -> Option<u32> {
        self.metrics().map(|m| m.max_offset())
    }
    fn in_mode(&self) -> bool {
        self.sent || self.known.as_ref().is_some_and(|k| k.in_mode)
    }
    /// Líneas desde el fondo para un desplazamiento desde arriba (acotado al historial actual).
    fn lines_from_bottom(&self, offset: u32) -> Option<u32> {
        self.max().map(|max| max.saturating_sub(offset))
    }

    /// Rueda reenviada a tmux (`lines` > 0 = arriba): el pulgar se mueve ya; la consulta diferida lo corrige.
    pub fn wheel(&mut self, lines: i32) {
        let (Some(m), false) = (self.metrics(), self.drag) else {
            return;
        };
        let d = lines.unsigned_abs().saturating_mul(WHEEL_LINES);
        let n = m.max_offset() - m.offset;
        self.view = Some(if lines > 0 {
            n.saturating_add(d).min(m.max_offset())
        } else {
            n.saturating_sub(d)
        });
    }

    /// Pulsar el pulgar (o Mayús+clic en el canal): empieza un arrastre. No se envía nada todavía.
    pub fn press(&mut self) {
        if self.metrics().is_some() {
            self.drag = true;
            self.sent = false;
        }
    }
    /// Movimiento del arrastre: el pulgar sigue al ratón y, con helper, se pide `goto-line` (la última posición gana).
    pub fn drag_to(&mut self, offset: u32, degraded: bool) {
        let Some(n) = self.lines_from_bottom(offset).filter(|_| self.drag) else {
            return;
        };
        if self.view == Some(n) {
            return;
        }
        self.view = Some(n);
        if !degraded && (n > 0 || self.in_mode()) {
            self.pending = Some(TmuxOp::Goto { n });
            self.sent = true;
        }
    }
    /// Soltar: en el fondo ⇒ `Cancel` (vista viva) si se llegó a entrar en modo copia; en otro punto queda en modo copia
    /// (degradado: aquí se aplica el único `goto-line`).
    pub fn release(&mut self, degraded: bool) {
        if !self.drag {
            return;
        }
        self.drag = false;
        let (Some(_), Some(n)) = (self.metrics(), self.view) else {
            self.view = None;
            self.sent = false;
            return;
        };
        if n == 0 {
            if self.in_mode() {
                self.pending = Some(TmuxOp::Cancel);
            } else {
                self.pending = None;
            }
        } else if degraded {
            self.pending = Some(TmuxOp::Goto { n });
            self.sent = true;
        }
        if self.pending.is_none() && self.inflight.is_none() {
            self.view = None;
            self.sent = false;
        }
    }
    /// Clic en el canal (paginar o saltar sin arrastre): una sola orden.
    pub fn jump(&mut self, offset: u32) {
        let Some(n) = self.lines_from_bottom(offset).filter(|_| !self.drag) else {
            return;
        };
        if n == 0 {
            if self.in_mode() {
                self.view = Some(0);
                self.pending = Some(TmuxOp::Cancel);
            }
        } else {
            self.view = Some(n);
            self.pending = Some(TmuxOp::Goto { n });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(in_mode: bool, history: u32, pos: u32, alt: bool, height: u32) -> TmuxScroll {
        TmuxScroll {
            in_mode,
            pane_id: "%1".into(),
            history,
            pos,
            alt,
            height,
        }
    }

    #[test]
    fn parse_con_y_sin_campos_nuevos() {
        assert_eq!(
            parse_scroll("0 %0 184  0 20\n"),
            Some(st(false, 184, 0, false, 20)).map(|s| TmuxScroll {
                pane_id: "%0".into(),
                ..s
            })
        );
        assert_eq!(
            parse_scroll("1 %7 184 50 0 20\n").unwrap(),
            TmuxScroll {
                in_mode: true,
                pane_id: "%7".into(),
                history: 184,
                pos: 50,
                alt: false,
                height: 20
            }
        );
        assert!(parse_scroll("0 %3 0  1 40").unwrap().alt);
        assert_eq!(parse_scroll("1 %3 10 4 0 5\r\n").unwrap().pos, 4);
        // formato viejo de la story 52, vacíos, panel inexistente (tmux imprime campos vacíos) y basura: «desconocido»
        for raw in [
            "1 %5",
            "0 %5\n",
            "",
            "\n",
            "     \n",
            "x %1 1  0 1",
            "1 1 1  0 1",
            "1 %1 -1  0 1",
            "1 %1 1 a 0 1",
            "1 %1 1  2 1",
            "1 %1 1  0 1 extra",
            "1 %1 99999999999  0 1",
            "ñ ñ ñ ñ ñ ñ",
        ] {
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
        assert_eq!(
            m,
            Metrics {
                content: 140,
                viewport: 40,
                offset: 100
            }
        );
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
        assert_eq!(
            st(false, u32::MAX, 0, false, 10).metrics().content,
            u32::MAX,
            "sin desbordar"
        );
    }

    fn route(
        fast: Option<FastFn>,
        slow_out: Option<&'static str>,
        calls: Arc<Mutex<Vec<String>>>,
        notices: Arc<Mutex<u32>>,
    ) -> Arc<ScrollRoute> {
        let c = calls.clone();
        let slow: SlowFn = Box::new(move |a| {
            c.lock_ok().push(format!("slow {}", a.join(" ")));
            slow_out.map(String::from)
        });
        ScrollRoute::new(
            "agm",
            fast,
            slow,
            Box::new(move |_| *notices.lock_ok() += 1),
        )
    }

    #[test]
    fn contexto_de_pegado_consulta_cada_vez_y_admite_helper_anterior() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let c = calls.clone();
        let fast: FastFn = Box::new(move |r| {
            assert_eq!(r.op, TmuxOp::PasteContext);
            assert_eq!(r.session, "s-1");
            let mut log = c.lock_ok();
            log.push("fast".to_owned());
            match log.len() {
                1 => Ok("1\tcodex\n".into()),
                2 => Ok("1\tvim\n".into()),
                _ => Err(TmuxFail::Remote(
                    Some(agm_proto::CODE_INVALID.into()),
                    "old".into(),
                )),
            }
        });
        let r = route(
            Some(fast),
            Some("0\tbash\n"),
            calls.clone(),
            Arc::new(Mutex::new(0)),
        );
        let read = r.paste_for_session("s-1");
        assert_eq!(r.paste_for_session("bad;id")(), None);
        assert_eq!(read().unwrap().command, "codex");
        assert_eq!(read().unwrap().command, "vim");
        assert_eq!(read().unwrap().command, "bash");
        assert_eq!(
            calls.lock_ok().last().unwrap(),
            &format!(
                "slow -L agm display-message -p -t =s-1: {}",
                agm_proto::TMUX_PASTE_FORMAT
            )
        );
        assert!(!r.degraded());
    }

    #[test]
    fn helper_con_feature_no_degrada() {
        let calls = Arc::new(Mutex::new(vec![]));
        let n = Arc::new(Mutex::new(0));
        let c = calls.clone();
        let fast: FastFn = Box::new(move |r| {
            c.lock_ok().push(format!("fast {:?}", r.op));
            Ok("1 %2 50 9 0 10\n".into())
        });
        let r = route(Some(fast), None, calls.clone(), n.clone());
        assert_eq!(r.run("s-1", TmuxOp::Goto { n: 9 }).unwrap().pos, 9);
        assert!(!r.degraded());
        assert_eq!(*n.lock_ok(), 0);
        assert_eq!(calls.lock_ok().as_slice(), ["fast Goto { n: 9 }"]);
        // nombres no válidos: no se ejecuta nada
        assert_eq!(r.run("a;b", TmuxOp::Query), None);
        assert_eq!(calls.lock_ok().len(), 1);
    }

    #[test]
    fn helper_antiguo_degrada_a_wsl_con_un_solo_aviso() {
        let calls = Arc::new(Mutex::new(vec![]));
        let n = Arc::new(Mutex::new(0));
        let c = calls.clone();
        let fast: FastFn = Box::new(move |_| {
            c.lock_ok().push("fast".into());
            Err(TmuxFail::Old("viejo".into()))
        });
        let r = route(
            Some(fast),
            Some("0 %2 50  0 10\n"),
            calls.clone(),
            n.clone(),
        );
        for _ in 0..3 {
            assert_eq!(r.run("s-1", TmuxOp::Query).unwrap().history, 50);
        }
        assert!(r.degraded());
        assert_eq!(*n.lock_ok(), 1, "aviso único");
        let v = calls.lock_ok().clone();
        assert_eq!(
            v.iter().filter(|s| *s == "fast").count(),
            1,
            "un helper antiguo no se vuelve a preguntar: {v:?}"
        );
        assert_eq!(
            v[1],
            format!(
                "slow -L agm display-message -p -t =s-1: {}",
                agm_proto::TMUX_SCROLL_FORMAT
            )
        );
    }

    /// Story 81 (S193, R56): `cwd` por el helper nuevo; helper con `tmux` sin `Cwd` (`invalid`) = solo raíz sin tocar `wsl.exe` y
    /// sin toast; helper sin `tmux` o caído = `wsl.exe` con el mismo argv (sin `$HOME`).
    #[test]
    fn cwd_por_helper_degrada_a_raiz_o_a_wsl() {
        let calls = Arc::new(Mutex::new(vec![]));
        let n = Arc::new(Mutex::new(0));
        let fast: FastFn = Box::new(|r| {
            assert_eq!(r.op, TmuxOp::Cwd);
            Ok("/home/u/p\t/home/u\n".into())
        });
        let r = route(Some(fast), None, calls.clone(), n.clone());
        assert_eq!(
            r.cwd_for_session("s-1")(),
            Some(("/home/u/p".into(), "/home/u".into()))
        );
        assert_eq!(r.cwd("a;b"), None);
        assert!(calls.lock_ok().is_empty());
        // helper con tmux pero sin Cwd: `ERROR invalid` -> None, sin wsl.exe, sin toast
        let c = Arc::new(Mutex::new(vec![]));
        let fast: FastFn = Box::new(|_| {
            Err(TmuxFail::Remote(
                Some("invalid".into()),
                "JSON inválido".into(),
            ))
        });
        let r = route(Some(fast), Some("/x\n"), c.clone(), n.clone());
        assert_eq!((r.cwd("s-1"), r.cwd("s-1")), (None, None));
        assert!(c.lock_ok().is_empty() && *n.lock_ok() == 0 && r.cwd_warned.load(Ordering::SeqCst));
        // helper sin `tmux`: wsl.exe, sin home
        let c = Arc::new(Mutex::new(vec![]));
        let fast: FastFn = Box::new(|_| Err(TmuxFail::Old("viejo".into())));
        let r = route(Some(fast), Some("/mnt/c/p\n"), c.clone(), n.clone());
        assert_eq!(r.cwd("s-1"), Some(("/mnt/c/p".into(), String::new())));
        assert_eq!(
            c.lock_ok().as_slice(),
            ["slow -L agm display-message -p -t =s-1: #{pane_current_path}"]
        );
        // sin helper y sin respuesta: None
        assert_eq!(
            route(None, None, Arc::default(), Arc::default()).cwd("s-1"),
            None
        );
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
        *r.down_at.lock_ok() = Some(Instant::now() - FAST_RETRY - Duration::from_millis(1));
        assert!(!r.degraded());
        // error remoto (sesión inexistente): ni degradado ni `wsl.exe`
        let fast: FastFn = Box::new(|_| {
            Err(TmuxFail::Remote(
                Some("failed".into()),
                "can't find session".into(),
            ))
        });
        let r2 = route(Some(fast), Some("0 %2 5  0 10"), calls.clone(), n.clone());
        let before = calls.lock_ok().len();
        assert_eq!(r2.run("s", TmuxOp::Query), None);
        assert_eq!(calls.lock_ok().len(), before);
        // sin helper en absoluto: siempre degradado
        let r3 = route(None, None, calls, n);
        assert!(r3.degraded() && r3.run("s", TmuxOp::Query).is_none());
    }

    // ------------------------------------------------------------------------ story 72: BarCtl
    /// Simula tmux: aplica la orden al estado y lo devuelve (como `tmux_scroll_args` + `display-message`).
    fn apply(s: &mut TmuxScroll, op: TmuxOp) -> TmuxScroll {
        match op {
            TmuxOp::Query | TmuxOp::Cwd | TmuxOp::PasteContext => {}
            TmuxOp::Enter => s.in_mode = true,
            TmuxOp::Goto { n } => {
                s.in_mode = true;
                s.pos = n.min(s.history);
            }
            TmuxOp::Cancel => {
                s.in_mode = false;
                s.pos = 0;
            }
        }
        s.clone()
    }
    /// Envía y confirma todo lo pendiente contra el tmux simulado; devuelve las órdenes enviadas.
    fn pump(c: &mut BarCtl, tm: &mut TmuxScroll, now: Instant) -> Vec<TmuxOp> {
        let mut v = vec![];
        while let Some(op) = c.next(now) {
            v.push(op);
            c.done(Some(apply(tm, op)));
        }
        v
    }
    fn ctl_con(tm: &TmuxScroll) -> BarCtl {
        let mut c = BarCtl::default();
        assert!(c.adopt(tm.clone()));
        c
    }

    #[test]
    fn barctl_sin_historial_o_alternativa_no_hay_barra() {
        let mut c = BarCtl::default();
        assert!(c.metrics().is_none(), "desconocido: sin barra");
        c.adopt(st(false, 0, 0, false, 20));
        assert!(c.metrics().is_none());
        c.adopt(st(false, 500, 0, true, 20));
        assert!(c.metrics().is_none(), "pantalla alternativa");
        // sin barra, ni arrastre ni saltos envían nada
        c.press();
        c.drag_to(3, false);
        c.release(false);
        c.jump(0);
        assert_eq!(c.next(Instant::now()), None);
        c.adopt(st(false, 500, 0, false, 20));
        assert_eq!(
            c.metrics(),
            Some(Metrics {
                content: 520,
                viewport: 20,
                offset: 500
            }),
            "pulgar al fondo"
        );
    }

    /// AC2/AC3 de FR-54: arrastrar navega con `goto-line` (una orden en vuelo, la última gana) y soltar en el fondo cancela
    /// el modo copia; mientras viaja el `cancel` las teclas se retienen y luego se entregan (nunca entrada bloqueada).
    #[test]
    fn barctl_arrastre_y_soltar_en_el_fondo_vuelve_a_la_vista_viva() {
        let t = Instant::now();
        let mut tm = st(false, 1000, 0, false, 20);
        let mut c = ctl_con(&tm);
        // pulsar y soltar sin mover: nada
        c.press();
        c.release(false);
        assert_eq!(c.next(t), None);
        assert!(!c.busy());

        c.press();
        c.drag_to(900, false);
        assert!(c.optimistic_copy(), "banda optimista");
        let first = c.next(t).unwrap();
        assert_eq!(first, TmuxOp::Goto { n: 100 });
        // mientras está en vuelo, más movimientos: solo queda el último
        c.drag_to(800, false);
        c.drag_to(500, false);
        assert_eq!(c.next(t), None, "una sola orden en vuelo");
        assert_eq!(c.metrics().unwrap().offset, 500, "el pulgar sigue al ratón");
        c.done(Some(apply(&mut tm, first)));
        assert_eq!(
            c.metrics().unwrap().offset,
            500,
            "un resultado viejo no mueve el pulgar durante el arrastre"
        );
        assert_eq!(pump(&mut c, &mut tm, t), vec![TmuxOp::Goto { n: 500 }]);
        assert_eq!(tm.pos, 500);
        // al fondo y soltar ⇒ cancel
        c.drag_to(5000, false);
        c.release(false);
        let op = c.next(t).unwrap();
        assert_eq!(op, TmuxOp::Cancel);
        assert!(c.holding(t), "teclas retenidas mientras viaja el cancel");
        assert!(!c.holding(t + HOLD_MAX), "nunca más que el tope");
        c.done(Some(apply(&mut tm, op)));
        assert!(!c.holding(t));
        assert!(!tm.in_mode && !c.busy());
        assert_eq!(c.metrics().unwrap().offset, 1000, "pulgar al fondo");
        // un cancel que no se pudo confirmar también suelta las teclas y deja el estado por consultar
        c.press();
        c.drag_to(10, false);
        pump(&mut c, &mut tm, t);
        c.release(false);
        c.jump(1000);
        let op = c.next(t).unwrap();
        assert_eq!(op, TmuxOp::Cancel);
        c.done(None);
        assert!(!c.holding(t) && c.stale());
    }

    /// Defecto visto en Windows real: con salida continua el historial crece durante el arrastre; soltar con el pulgar al
    /// fondo debe cancelar igual (la posición se guarda desde el fondo) y nunca dejar el modo copia «en el fondo».
    #[test]
    fn barctl_soltar_en_el_fondo_con_historial_creciendo_cancela() {
        let t = Instant::now();
        let mut tm = st(false, 800, 0, false, 37);
        let mut c = ctl_con(&tm);
        c.press();
        c.drag_to(300, false);
        assert_eq!(pump(&mut c, &mut tm, t), vec![TmuxOp::Goto { n: 500 }]);
        // llega salida: tmux conserva el contenido a la vista (pos crece) y el historial también
        c.drag_to(10_000, false);
        let op = c.next(t).unwrap();
        assert_eq!(op, TmuxOp::Goto { n: 0 });
        tm.history += 40;
        c.done(Some(apply(&mut tm, op)));
        assert_eq!(
            c.metrics().unwrap().offset,
            840,
            "el pulgar sigue en el fondo aunque crezca el historial"
        );
        tm.history += 25;
        c.release(false);
        assert_eq!(
            pump(&mut c, &mut tm, t),
            vec![TmuxOp::Cancel],
            "soltar en el fondo = vista viva"
        );
        assert!(!tm.in_mode);
        // también en degradado (sin órdenes durante el arrastre)
        let mut c = ctl_con(&tm);
        c.press();
        c.drag_to(100, true);
        c.drag_to(5000, true);
        tm.history += 300;
        c.adopt(tm.clone()); // no pisa (arrastre en curso)
        c.release(true);
        assert_eq!(c.next(t), None, "sin modo copia y al fondo: nada");
    }

    #[test]
    fn barctl_soltar_arriba_queda_en_modo_copia_como_la_rueda() {
        let t = Instant::now();
        let mut tm = st(false, 300, 0, false, 30);
        let mut c = ctl_con(&tm);
        c.press();
        c.drag_to(100, false);
        c.release(false);
        assert_eq!(pump(&mut c, &mut tm, t), vec![TmuxOp::Goto { n: 200 }]);
        assert!(tm.in_mode && tm.pos == 200);
        assert_eq!(
            c.metrics().unwrap().offset,
            100,
            "posición confirmada por tmux, coincide con la de la rueda"
        );
        // Esc (tecla al panel) ⇒ la consulta diferida de la 52 lo adopta y el pulgar vuelve al fondo
        tm.in_mode = false;
        tm.pos = 0;
        assert!(c.adopt(tm.clone()));
        assert_eq!(c.metrics().unwrap().offset, 300);
        // rueda: movimiento optimista de 5 líneas por muesca, acotado
        c.wheel(2);
        assert_eq!(c.metrics().unwrap().offset, 290);
        c.wheel(-100);
        assert_eq!(c.metrics().unwrap().offset, 300);
        // clic en el canal: una orden; en el fondo sin modo copia no se envía nada
        c.jump(300);
        assert_eq!(c.next(t), None);
        c.jump(0);
        assert_eq!(pump(&mut c, &mut tm, t), vec![TmuxOp::Goto { n: 300 }]);
        c.jump(300);
        assert_eq!(pump(&mut c, &mut tm, t), vec![TmuxOp::Cancel]);
        assert!(!tm.in_mode);
    }

    /// S155: sin helper el arrastre no envía nada hasta soltar y entonces aplica UN `goto-line`.
    #[test]
    fn barctl_degradado_aplica_al_soltar() {
        let t = Instant::now();
        let mut tm = st(false, 1000, 0, false, 20);
        let mut c = ctl_con(&tm);
        c.press();
        for o in (100..900).step_by(37) {
            c.drag_to(o, true);
            assert_eq!(c.next(t), None, "nada durante el arrastre degradado");
        }
        assert_eq!(c.metrics().unwrap().offset, 877, "el pulgar sigue al ratón");
        c.release(true);
        assert_eq!(pump(&mut c, &mut tm, t), vec![TmuxOp::Goto { n: 123 }]);
        // degradado y al fondo estando en modo copia ⇒ un cancel
        c.press();
        c.drag_to(1000, true);
        c.release(true);
        assert_eq!(pump(&mut c, &mut tm, t), vec![TmuxOp::Cancel]);
        // degradado, sin modo copia y al fondo ⇒ nada
        c.press();
        c.drag_to(10, true);
        c.drag_to(1000, true);
        c.release(true);
        assert_eq!(c.next(t), None);
    }

    /// AC5/R37: consultas por salida con 400 ms de silencio y como mucho cada 2 s; en reposo ninguna; «Recuperar» y el
    /// reenganche dejan la barra quieta y al fondo.
    #[test]
    fn barctl_consultas_por_salida_acotadas_y_cero_en_reposo() {
        let t0 = Instant::now();
        let mut tm = st(false, 10, 0, false, 20);
        let mut c = ctl_con(&tm);
        let before = c.sent_ops;
        // reposo: nada que consultar
        for i in 0..1000 {
            assert_eq!(c.output_wait(t0 + Duration::from_millis(i * 16)), None);
        }
        // salida continua durante 10 s (un fotograma cada 16 ms): se simula un temporizador que despierta cuando toca
        let mut now = t0;
        let end = t0 + Duration::from_secs(10);
        let mut fired = 0;
        while now < end {
            c.on_output(now);
            if c.output_wait(now) == Some(Duration::ZERO) {
                c.request_query();
                fired += pump(&mut c, &mut tm, now).len();
            }
            now += Duration::from_millis(16);
        }
        assert!(
            (4..=6).contains(&fired),
            "≤ 1 cada 2 s con salida continua: {fired}"
        );
        // la salida para: UNA consulta tras el silencio (y nunca antes de 2 s desde la última) y luego nada
        let w = c.output_wait(now).unwrap();
        assert!(w <= OUTPUT_EVERY, "{w:?}");
        now += w;
        assert_eq!(c.output_wait(now), Some(Duration::ZERO));
        c.request_query();
        assert_eq!(pump(&mut c, &mut tm, now), vec![TmuxOp::Query]);
        for i in 0..1000 {
            assert_eq!(
                c.output_wait(now + Duration::from_millis(i * 16)),
                None,
                "reposo tras la última consulta"
            );
        }
        assert_eq!(c.sent_ops - before, fired as u64 + 1);
        // una consulta no pisa un arrastre ni una orden pendiente
        c.press();
        c.request_query();
        assert_eq!(c.next(now), None);
        c.drag_to(0, false);
        c.request_query();
        assert_eq!(c.next(now), Some(TmuxOp::Goto { n: 10 }));
        assert!(
            !c.adopt(tm.clone()),
            "la consulta diferida no pisa un arrastre"
        );
        // «Recuperar terminal» en mitad de todo: sin gesto, sin retener teclas, pulgar al fondo
        c.reset();
        c.done(None);
        assert!(!c.dragging() && !c.holding(now) && !c.busy());
        assert_eq!(c.metrics().unwrap().offset, 10);
    }
}
