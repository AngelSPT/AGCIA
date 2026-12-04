//! Story 159 (v1.9, FR-109, S334): modelo puro de la búsqueda en el scrollback del terminal (tmux).
//!
//! El helper (`CAPTURE_REQ`, story 150) captura `capture-pane -S -50000` y busca ahí; devuelve solo posiciones
//! (`CaptureMatch{line,col,len}`), nunca texto. Este módulo no hace E/S ni usa gpui ni temporizadores: el llamante (UI, story
//! 160) pide `poll(now)` / `next_wake(now)` y programa, como mucho, UN despertar puntual; en reposo no hay nada pendiente.
//!
//! - **Debounce** ([`DEBOUNCE`]): teclear no lanza una captura por pulsación; la petición sale al callar [`DEBOUNCE`].
//! - **Reintento tras `busy`** ([`RETRY_DELAYS`]): el helper admite 2 capturas en vuelo y una obsoleta sigue ocupando hueco
//!   hasta terminar (≤ ~4 s); `busy` se reintenta con retardo creciente (≈ 5 s en total) antes de rendirse. `cancelled` (otra
//!   petición de la misma sesión la sustituyó), `timeout`, `notmux` y `failed` no se reintentan.
//! - **Caracteres, no celdas**: `col`/`len` vienen en caracteres Unicode; [`cells_for`] los convierte a celdas con el texto.
//! - **Recaptura**: si `history_size` cambió desde la captura, las líneas ya no cuadran: [`SearchModel::step`] pide recaptura
//!   antes de saltar y, al llegar, completa el salto.
//! - Sin feature `capture` en el helper ⇒ [`Fail::Outdated`] («actualiza el helper»); no hay modo degradado por `wsl.exe`.
//!
//! Orden de coincidencias: `line` 0 = la línea más antigua capturada. «Siguiente» va hacia el fondo (más reciente), «anterior»
//! hacia arriba, con vuelta circular. Tras una búsqueda, la coincidencia actual es la última (la más cercana al fondo).
use crate::tmuxscroll::goto_line_for;
use crate::tree::TmuxFail;
use agm_proto::{CaptureData, CaptureMatch, CaptureReq, CAPTURE_QUERY_MAX};
use std::time::{Duration, Instant};
use unicode_width::UnicodeWidthChar;

/// Silencio al teclear antes de lanzar la captura.
pub const DEBOUNCE: Duration = Duration::from_millis(250);
/// Esperas antes de cada reintento tras `busy` (suman ≈ 5,25 s, más que los ~4 s que tarda en liberarse una captura obsoleta).
pub const RETRY_DELAYS: [Duration; 5] = [
    Duration::from_millis(250),
    Duration::from_millis(500),
    Duration::from_millis(1000),
    Duration::from_millis(1500),
    Duration::from_millis(2000),
];
/// Texto de «sin coincidencias» (AC5).
pub const NO_RESULTS: &str = "sin resultados";
/// Texto cuando el helper no declara `capture`.
pub const HELPER_OUTDATED: &str = "actualiza el helper para buscar en el historial";

/// Por qué falló una captura.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fail {
    /// El helper no declara `capture` (no se envió nada).
    Outdated,
    /// 2 capturas en vuelo: se reintenta sola.
    Busy,
    /// Sustituida por otra petición de la misma sesión.
    Cancelled,
    Timeout,
    /// La sesión no está bajo tmux (o no existe).
    NoTmux,
    Invalid,
    /// Cualquier otro error del helper.
    Failed(String),
    /// Sin helper o sin respuesta.
    Down(String),
}

/// Traduce el error del pool a [`Fail`].
pub fn classify(e: &TmuxFail) -> Fail {
    match e {
        TmuxFail::Old(_) => Fail::Outdated,
        TmuxFail::Down(m) => Fail::Down(m.clone()),
        TmuxFail::Remote(code, m) => match code.as_deref() {
            Some("busy") => Fail::Busy,
            Some("cancelled") => Fail::Cancelled,
            Some("timeout") => Fail::Timeout,
            Some("notmux") => Fail::NoTmux,
            Some("invalid") => Fail::Invalid,
            _ => Fail::Failed(m.clone()),
        },
    }
}

impl Fail {
    /// Solo `busy` se reintenta.
    pub fn retryable(&self) -> bool {
        matches!(self, Fail::Busy)
    }
    /// Texto accionable para la barra de búsqueda.
    pub fn message(&self) -> String {
        match self {
            Fail::Outdated => HELPER_OUTDATED.into(),
            Fail::Busy => "el helper está ocupado; vuelve a intentarlo".into(),
            Fail::Cancelled => "búsqueda cancelada".into(),
            Fail::Timeout => "la captura del historial tardó demasiado".into(),
            Fail::NoTmux => "esta sesión no usa tmux: no hay historial que buscar".into(),
            Fail::Invalid => "consulta no válida".into(),
            Fail::Failed(m) => format!("no se pudo buscar: {m}"),
            Fail::Down(m) => format!("sin helper: {m}"),
        }
    }
}

/// Petición que el llamante ejecuta en un hilo de fondo (`HelperPool::capture`) y cuyo resultado devuelve con [`SearchModel::apply`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// Identifica la petición: una respuesta con otro `seq` es obsoleta y se ignora.
    pub seq: u64,
    pub query: String,
    pub case_sensitive: bool,
}

impl Request {
    pub fn to_proto(&self, socket: &str, session: &str) -> CaptureReq {
        CaptureReq {
            socket: socket.into(),
            session: session.into(),
            query: self.query.clone(),
            case_sensitive: self.case_sensitive,
        }
    }
}

/// Sentido del salto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    /// Hacia el fondo (más reciente).
    Next,
    /// Hacia arriba (más antiguo).
    Prev,
}

/// Vista actual del panel tmux (`#{history_size}`, `#{scroll_position}`, `#{pane_height}`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct View {
    pub history: u32,
    pub pos: u32,
    pub height: u32,
}

/// Dónde dejar la vista para ver una coincidencia.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    /// Primera línea visible contada desde arriba (`history − pos`).
    pub offset: u32,
    /// `N` de `goto-line` (= `scroll_position` resultante): `goto_line_for(history, offset)`.
    pub goto_line: u32,
    /// Fila (0 = arriba) del panel donde queda la línea de la coincidencia.
    pub row: u32,
}

/// Fila visible (0 = arriba) de la línea de `m` con la vista `history/pos/height`, o `None` si queda fuera (S334:
/// `offset = history − pos`).
pub fn visible_row(m: &CaptureMatch, history: u32, pos: u32, height: u32) -> Option<u32> {
    let offset = history.saturating_sub(pos.min(history));
    let row = m.line.checked_sub(offset)?;
    (row < height).then_some(row)
}

/// Posición que deja `m` visible. Si ya lo está, la vista no se mueve; si no, se centra (acotado al historial).
pub fn target_for(m: &CaptureMatch, v: &View) -> Target {
    let height = v.height.max(1);
    if let Some(row) = visible_row(m, v.history, v.pos, height) {
        return Target {
            offset: v.history.saturating_sub(v.pos.min(v.history)),
            goto_line: v.pos.min(v.history),
            row,
        };
    }
    let offset = m.line.saturating_sub(height / 2).min(v.history);
    Target {
        offset,
        goto_line: goto_line_for(v.history, offset),
        row: m.line.saturating_sub(offset).min(height - 1),
    }
}

/// Columna y ancho en CELDAS de una coincidencia (`col`/`len` en caracteres) sobre el texto de su línea. Los caracteres
/// anchos (CJK, emoji) cuentan 2 y los combinantes 0; fuera del texto se acota.
pub fn cells_for(text: &str, m: &CaptureMatch) -> (u32, u32) {
    let w = |c: char| c.width().unwrap_or(0) as u32;
    let mut chars = text.chars();
    let start: u32 = chars.by_ref().take(m.col as usize).map(w).sum();
    let width: u32 = chars.take(m.len as usize).map(w).sum();
    (start, width)
}

/// Resultado de [`SearchModel::step`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Sin consulta (o la búsqueda falló).
    Idle,
    /// Aún se busca (debounce, en vuelo o a la espera de reintento): reintentar al llegar el resultado.
    Pending,
    /// Sin coincidencias.
    NoMatches,
    /// `history_size` cambió: lanzar esta captura; al aplicarla el salto se completa ([`Applied::Moved`]).
    Recapture(Request),
    /// Ir a la coincidencia `index` (0-based) de `total`.
    Jump {
        index: usize,
        total: usize,
        target: Target,
    },
}

/// Resultado de [`SearchModel::apply`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Applied {
    /// Respuesta de una petición sustituida: ignorada.
    Stale,
    /// Resultados aplicados (puede ser 0: «sin resultados»). Con coincidencias, [`SearchModel::jump_current`] da el salto.
    Ok { total: usize },
    /// Recaptura pedida por [`SearchModel::step`] completada: saltar a esta coincidencia.
    Moved {
        index: usize,
        total: usize,
        target: Target,
    },
    /// `busy`: se reintentará tras esta espera (consultar `poll`/`next_wake`).
    Retry(Duration),
    /// Fallo definitivo (el texto sale de [`SearchModel::status_text`]).
    Failed(Fail),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Phase {
    Idle,
    Debouncing { due: Instant },
    Retrying { at: Instant },
    Searching,
    Done,
    Failed(Fail),
}

/// Salto diferido hasta que llegue la recaptura.
#[derive(Debug, Clone, Copy)]
struct Pending {
    dir: Dir,
    view: View,
    anchor: Option<u32>,
}

/// Estado de la búsqueda de una pestaña.
#[derive(Debug, Clone)]
pub struct SearchModel {
    query: String,
    case_sensitive: bool,
    phase: Phase,
    seq: u64,
    attempts: usize,
    matches: Vec<CaptureMatch>,
    cur: Option<usize>,
    history: u32,
    lines: u32,
    truncated: bool,
    pending: Option<Pending>,
    trimmed: bool,
}

impl Default for SearchModel {
    fn default() -> Self {
        Self::new()
    }
}

/// Consulta aceptable para el helper: sin caracteres de control y ≤ 256 bytes (corta en frontera de carácter).
fn sanitize(q: &str) -> String {
    let mut out = String::new();
    for c in q.chars().filter(|c| !c.is_control()) {
        if out.len() + c.len_utf8() > CAPTURE_QUERY_MAX {
            break;
        }
        out.push(c);
    }
    out
}

impl SearchModel {
    pub fn new() -> Self {
        Self {
            query: String::new(),
            case_sensitive: false,
            phase: Phase::Idle,
            seq: 0,
            attempts: 0,
            matches: Vec::new(),
            cur: None,
            history: 0,
            lines: 0,
            truncated: false,
            pending: None,
            trimmed: false,
        }
    }
    /// QA 159: la consulta tecleada se recortó (controles quitados o > 256 bytes): la UI puede avisarlo.
    pub fn query_trimmed(&self) -> bool {
        self.trimmed
    }
    /// QA 159: relanza la búsqueda actual (p. ej. tras un fallo: `set_query` con el mismo texto no hace nada).
    pub fn retry(&mut self, now: Instant) {
        if !self.query.is_empty() {
            self.restart(now);
        }
    }
    pub fn query(&self) -> &str {
        &self.query
    }
    pub fn case_sensitive(&self) -> bool {
        self.case_sensitive
    }
    pub fn matches(&self) -> &[CaptureMatch] {
        &self.matches
    }
    /// `history_size` de la última captura.
    pub fn captured_history(&self) -> u32 {
        self.history
    }
    /// Líneas de la última captura.
    pub fn captured_lines(&self) -> u32 {
        self.lines
    }
    /// Índice (0-based) de la coincidencia actual.
    pub fn current(&self) -> Option<usize> {
        self.cur
    }
    pub fn current_match(&self) -> Option<&CaptureMatch> {
        self.cur.and_then(|i| self.matches.get(i))
    }
    /// Hay una petición por lanzar o en curso.
    pub fn busy(&self) -> bool {
        matches!(
            self.phase,
            Phase::Debouncing { .. } | Phase::Retrying { .. } | Phase::Searching
        )
    }
    /// ¿Hay que pedir recaptura antes de saltar? (`history_size` vivo distinto del capturado).
    pub fn stale(&self, live_history: u32) -> bool {
        self.phase == Phase::Done && live_history != self.history
    }

    /// Cambia el texto buscado. Vacío (o solo control) ⇒ limpia todo, sin captura. Igual al actual ⇒ no hace nada.
    pub fn set_query(&mut self, q: &str, now: Instant) {
        let clean = sanitize(q);
        self.trimmed = clean != q;
        let q = clean;
        if q == self.query {
            return;
        }
        self.query = q;
        self.restart(now);
    }
    pub fn set_case_sensitive(&mut self, on: bool, now: Instant) {
        if on == self.case_sensitive {
            return;
        }
        self.case_sensitive = on;
        self.restart(now);
    }
    /// Cierra la búsqueda: libera coincidencias y descarta lo que viniera en vuelo.
    pub fn clear(&mut self) {
        self.query.clear();
        self.reset_results();
        self.seq += 1;
        self.phase = Phase::Idle;
    }
    fn reset_results(&mut self) {
        self.matches = Vec::new();
        self.cur = None;
        self.truncated = false;
        self.pending = None;
        self.attempts = 0;
    }
    fn restart(&mut self, now: Instant) {
        self.reset_results();
        self.seq += 1; // lo que viniera en vuelo queda obsoleto
        self.phase = if self.query.is_empty() {
            Phase::Idle
        } else {
            Phase::Debouncing {
                due: now + DEBOUNCE,
            }
        };
    }

    /// Si toca lanzar una captura (debounce vencido o reintento tras `busy` vencido), la devuelve y pasa a «buscando».
    pub fn poll(&mut self, now: Instant) -> Option<Request> {
        let due = match self.phase {
            Phase::Debouncing { due } => due,
            Phase::Retrying { at } => at,
            _ => return None,
        };
        (now >= due).then(|| self.launch())
    }
    fn launch(&mut self) -> Request {
        self.seq += 1;
        self.phase = Phase::Searching;
        Request {
            seq: self.seq,
            query: self.query.clone(),
            case_sensitive: self.case_sensitive,
        }
    }
    /// Tiempo hasta el próximo `poll` útil: `None` en reposo (nada que programar).
    pub fn next_wake(&self, now: Instant) -> Option<Duration> {
        match self.phase {
            Phase::Debouncing { due } | Phase::Retrying { at: due } => {
                Some(due.saturating_duration_since(now))
            }
            _ => None,
        }
    }

    /// Aplica el resultado de la petición `seq`. Una respuesta obsoleta (otro `seq`) se ignora.
    pub fn apply(&mut self, seq: u64, res: Result<CaptureData, Fail>, now: Instant) -> Applied {
        if seq != self.seq || self.phase != Phase::Searching {
            return Applied::Stale;
        }
        match res {
            Ok(d) => {
                let anchor = self
                    .pending
                    .and_then(|p| p.anchor)
                    .or_else(|| self.current_match().map(|m| m.line));
                self.matches = d.matches;
                self.history = d.history;
                self.lines = d.lines;
                self.truncated = d.truncated;
                self.attempts = 0;
                self.phase = Phase::Done;
                let total = self.matches.len();
                if total == 0 {
                    self.cur = None;
                    self.pending = None;
                    return Applied::Ok { total };
                }
                match self.pending.take() {
                    Some(p) => {
                        self.cur = Some(self.nearest(anchor.unwrap_or(0)));
                        let (index, target) = self.advance(p.dir, &p.view);
                        Applied::Moved {
                            index,
                            total,
                            target,
                        }
                    }
                    None => {
                        // Sin ancla previa: la última (la más cercana al fondo). Con ancla: la más cercana a ella.
                        self.cur = Some(match anchor {
                            Some(a) => self.nearest(a),
                            None => total - 1,
                        });
                        Applied::Ok { total }
                    }
                }
            }
            Err(f) if f.retryable() && self.attempts < RETRY_DELAYS.len() => {
                let wait = RETRY_DELAYS[self.attempts];
                self.attempts += 1;
                self.phase = Phase::Retrying { at: now + wait };
                Applied::Retry(wait)
            }
            Err(f) => {
                self.pending = None;
                self.phase = Phase::Failed(f.clone());
                Applied::Failed(f)
            }
        }
    }

    fn nearest(&self, line: u32) -> usize {
        self.matches
            .iter()
            .enumerate()
            .min_by_key(|(_, m)| m.line.abs_diff(line))
            .map_or(0, |(i, _)| i)
    }
    fn advance(&mut self, dir: Dir, v: &View) -> (usize, Target) {
        let n = self.matches.len();
        let i = match (self.cur, dir) {
            (None, Dir::Next) => 0,
            (None, Dir::Prev) => n - 1,
            (Some(i), Dir::Next) => (i + 1) % n,
            (Some(i), Dir::Prev) => (i + n - 1) % n,
        };
        self.cur = Some(i);
        (i, target_for(&self.matches[i], v))
    }

    /// Salta a la coincidencia siguiente/anterior con vuelta circular. Con `history_size` distinto del capturado pide recaptura
    /// antes (S334); no mueve nada hasta que llegue ([`Applied::Moved`]).
    pub fn step(&mut self, dir: Dir, v: &View) -> Step {
        match &self.phase {
            Phase::Idle | Phase::Failed(_) => return Step::Idle,
            Phase::Debouncing { .. } | Phase::Retrying { .. } | Phase::Searching => {
                return Step::Pending
            }
            Phase::Done => {}
        }
        if v.history != self.history {
            self.pending = Some(Pending {
                dir,
                view: *v,
                anchor: self.current_match().map(|m| m.line),
            });
            self.attempts = 0;
            return Step::Recapture(self.launch());
        }
        if self.matches.is_empty() {
            return Step::NoMatches;
        }
        let (index, target) = self.advance(dir, v);
        Step::Jump {
            index,
            total: self.matches.len(),
            target,
        }
    }

    /// Salto a la coincidencia actual (p. ej. tras la primera búsqueda): `None` si no hay.
    pub fn jump_current(&self, v: &View) -> Option<(usize, Target)> {
        let i = self.cur?;
        Some((i, target_for(self.matches.get(i)?, v)))
    }

    /// Texto de estado para la barra: «», «buscando…», «sin resultados», «3/12» (`+` si hubo truncado) o el error.
    pub fn status_text(&self) -> String {
        match &self.phase {
            Phase::Idle => String::new(),
            Phase::Debouncing { .. } | Phase::Retrying { .. } | Phase::Searching => {
                "buscando…".into()
            }
            Phase::Failed(f) => f.message(),
            Phase::Done if self.matches.is_empty() => NO_RESULTS.into(),
            Phase::Done => format!(
                "{}/{}{}",
                self.cur.map_or(0, |i| i + 1),
                self.matches.len(),
                if self.truncated { "+" } else { "" }
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(line: u32) -> CaptureMatch {
        CaptureMatch {
            line,
            col: 0,
            len: 1,
        }
    }
    fn data(lines: &[u32], history: u32) -> CaptureData {
        CaptureData {
            lines: history + 24,
            history,
            matches: lines.iter().map(|l| m(*l)).collect(),
            truncated: false,
        }
    }
    fn view(history: u32, pos: u32) -> View {
        View {
            history,
            pos,
            height: 24,
        }
    }
    /// Modelo con búsqueda ya resuelta.
    fn done(lines: &[u32], history: u32) -> (SearchModel, Instant) {
        let t0 = Instant::now();
        let mut s = SearchModel::new();
        s.set_query("x", t0);
        let t1 = t0 + DEBOUNCE;
        let r = s.poll(t1).unwrap();
        assert_eq!(
            s.apply(r.seq, Ok(data(lines, history)), t1),
            Applied::Ok { total: lines.len() }
        );
        (s, t1)
    }

    #[test]
    fn next_y_prev_recorren_con_vuelta_circular_y_goto_line_correcto() {
        let (mut s, _) = done(&[10, 5000, 9000], 10_000);
        // tras buscar, la actual es la última (más cercana al fondo)
        assert_eq!(s.current(), Some(2));
        let v = view(10_000, 0);
        let mut vistos = vec![];
        for _ in 0..4 {
            match s.step(Dir::Next, &v) {
                Step::Jump {
                    index,
                    total,
                    target,
                } => {
                    assert_eq!(total, 3);
                    assert_eq!(target.goto_line, goto_line_for(10_000, target.offset));
                    vistos.push(index);
                }
                o => panic!("{o:?}"),
            }
        }
        assert_eq!(vistos, [0, 1, 2, 0]);
        let mut atras = vec![];
        for _ in 0..4 {
            if let Step::Jump { index, .. } = s.step(Dir::Prev, &v) {
                atras.push(index);
            }
        }
        assert_eq!(atras, [2, 1, 0, 2]);
        // coincidencia en 5000: centrada (offset 5000-12), goto-line = 10000-4988
        let Step::Jump { target, .. } = s.step(Dir::Prev, &v) else {
            panic!()
        };
        assert_eq!(s.current(), Some(1));
        assert_eq!(
            target,
            Target {
                offset: 4988,
                goto_line: 5012,
                row: 12
            }
        );
    }

    #[test]
    fn coincidencia_a_10000_lineas_del_fondo_queda_visible() {
        let hist = 50_000;
        let (mut s, _) = done(&[hist - 10_000], hist);
        let v = view(hist, 0);
        let Step::Jump { target, .. } = s.step(Dir::Next, &v) else {
            panic!()
        };
        // la posición calculada deja la línea dentro del panel
        let row = visible_row(&m(hist - 10_000), hist, target.goto_line, 24);
        assert_eq!(row, Some(target.row));
        assert_eq!(target.goto_line, 10_000 + 12);
    }

    #[test]
    fn visible_row_usa_offset_history_menos_pos() {
        let c = m(990);
        assert_eq!(visible_row(&c, 1000, 0, 24), None); // offset 1000 > 990
        assert_eq!(visible_row(&c, 1000, 10, 24), Some(0)); // offset 990
        assert_eq!(visible_row(&m(1013), 1000, 0, 24), Some(13));
        assert_eq!(visible_row(&m(1024), 1000, 0, 24), None);
        assert_eq!(visible_row(&c, 1000, 5000, 24), None); // pos > history se acota
                                                           // ya visible: la vista no se mueve
        let t = target_for(&m(995), &view(1000, 10));
        assert_eq!((t.offset, t.goto_line, t.row), (990, 10, 5));
        // línea en la pantalla viva: pos 0
        let t = target_for(&m(1005), &view(1000, 400));
        assert_eq!((t.offset, t.goto_line), (993, 7));
        let t = target_for(&m(1005), &view(1000, 0));
        assert_eq!((t.goto_line, t.row), (0, 5));
        // línea 0 con historial grande: arriba del todo
        let t = target_for(&m(0), &view(1000, 0));
        assert_eq!((t.offset, t.goto_line, t.row), (0, 1000, 0));
    }

    #[test]
    fn cambio_de_history_pide_recaptura_y_completa_el_salto() {
        let (mut s, t) = done(&[10, 20], 100);
        let Step::Recapture(r) = s.step(Dir::Prev, &view(130, 0)) else {
            panic!()
        };
        assert!(s.busy());
        assert_eq!(s.step(Dir::Next, &view(130, 0)), Step::Pending);
        let a = s.apply(r.seq, Ok(data(&[10, 20, 125], 130)), t);
        let Applied::Moved {
            index,
            total,
            target,
        } = a
        else {
            panic!("{a:?}")
        };
        // ancla = línea 20 (la actual era la última): `prev` desde ella ⇒ la línea 10
        assert_eq!((index, total), (0, 3));
        assert_eq!(target.goto_line, goto_line_for(130, target.offset));
        assert_eq!(s.captured_history(), 130);
        // sin cambio ya no hay recaptura
        assert!(matches!(
            s.step(Dir::Next, &view(130, 0)),
            Step::Jump { .. }
        ));
    }

    #[test]
    fn sin_coincidencias_indica_sin_resultados() {
        let (mut s, _) = done(&[], 50);
        assert_eq!(s.status_text(), NO_RESULTS);
        assert_eq!(s.step(Dir::Next, &view(50, 0)), Step::NoMatches);
        assert_eq!(s.current(), None);
        assert!(s.jump_current(&view(50, 0)).is_none());
        // y si el historial cambió, se recaptura incluso sin coincidencias
        assert!(matches!(
            s.step(Dir::Next, &view(60, 0)),
            Step::Recapture(_)
        ));
    }

    #[test]
    fn debounce_una_sola_captura_al_callar_y_sin_despertar_en_reposo() {
        let t0 = Instant::now();
        let mut s = SearchModel::new();
        assert_eq!(s.next_wake(t0), None);
        assert!(s.poll(t0).is_none());
        for (i, q) in ["a", "ab", "abc"].iter().enumerate() {
            let t = t0 + Duration::from_millis(50 * i as u64);
            s.set_query(q, t);
            assert!(s.poll(t).is_none(), "no debe salir por pulsación");
        }
        let last = t0 + Duration::from_millis(100);
        assert_eq!(s.next_wake(last), Some(DEBOUNCE));
        assert!(s.poll(last + DEBOUNCE - Duration::from_millis(1)).is_none());
        let r = s.poll(last + DEBOUNCE).unwrap();
        assert_eq!(r.query, "abc");
        assert!(s.poll(last + DEBOUNCE * 4).is_none(), "una sola petición");
        assert_eq!(s.next_wake(last), None);
        // mismo texto: nada nuevo
        s.apply(r.seq, Ok(data(&[1], 5)), last);
        s.set_query("abc", last);
        assert_eq!(s.next_wake(last), None);
    }

    #[test]
    fn respuesta_obsoleta_se_ignora() {
        let t0 = Instant::now();
        let mut s = SearchModel::new();
        s.set_query("a", t0);
        let r1 = s.poll(t0 + DEBOUNCE).unwrap();
        s.set_query("ab", t0 + DEBOUNCE);
        assert_eq!(s.apply(r1.seq, Ok(data(&[1], 5)), t0), Applied::Stale);
        assert!(s.matches().is_empty());
        let r2 = s.poll(t0 + DEBOUNCE * 2).unwrap();
        assert_ne!(r1.seq, r2.seq);
        assert_eq!(s.apply(r1.seq, Ok(data(&[1], 5)), t0), Applied::Stale);
        assert!(matches!(
            s.apply(r2.seq, Ok(data(&[2], 5)), t0),
            Applied::Ok { total: 1 }
        ));
        // vaciar el texto limpia
        s.set_query("", t0);
        assert_eq!(s.status_text(), "");
        assert!(s.matches().is_empty());
    }

    #[test]
    fn busy_se_reintenta_con_espera_creciente_y_luego_se_rinde() {
        let t0 = Instant::now();
        let mut s = SearchModel::new();
        s.set_query("x", t0);
        let mut t = t0 + DEBOUNCE;
        let mut r = s.poll(t).unwrap();
        let mut esperas = vec![];
        loop {
            match s.apply(r.seq, Err(Fail::Busy), t) {
                Applied::Retry(w) => {
                    esperas.push(w);
                    assert_eq!(s.status_text(), "buscando…");
                    assert!(s.poll(t).is_none());
                    assert_eq!(s.next_wake(t), Some(w));
                    t += w;
                    r = s.poll(t).expect("reintento");
                    assert_eq!(r.query, "x");
                }
                Applied::Failed(Fail::Busy) => break,
                o => panic!("{o:?}"),
            }
        }
        assert_eq!(esperas, RETRY_DELAYS);
        assert!(esperas.iter().sum::<Duration>() > Duration::from_secs(4));
        assert!(s.status_text().contains("ocupado"));
        assert_eq!(s.next_wake(t), None);
        // un busy intermedio seguido de éxito
        let mut s = SearchModel::new();
        s.set_query("x", t0);
        let r = s.poll(t0 + DEBOUNCE).unwrap();
        assert!(matches!(
            s.apply(r.seq, Err(Fail::Busy), t0),
            Applied::Retry(_)
        ));
        let r = s.poll(t0 + DEBOUNCE + RETRY_DELAYS[0]).unwrap();
        assert!(matches!(
            s.apply(r.seq, Ok(data(&[3], 9)), t0),
            Applied::Ok { total: 1 }
        ));
        assert_eq!(s.status_text(), "1/1");
    }

    #[test]
    fn otros_errores_no_se_reintentan_y_son_accionables() {
        for (code, esperado) in [
            ("cancelled", "cancelada"),
            ("timeout", "tardó"),
            ("notmux", "tmux"),
            ("failed", "no se pudo"),
        ] {
            let t0 = Instant::now();
            let mut s = SearchModel::new();
            s.set_query("x", t0);
            let r = s.poll(t0 + DEBOUNCE).unwrap();
            let f = classify(&TmuxFail::Remote(Some(code.into()), "m".into()));
            assert!(!f.retryable());
            assert!(matches!(s.apply(r.seq, Err(f), t0), Applied::Failed(_)));
            assert!(
                s.status_text().contains(esperado),
                "{code}: {}",
                s.status_text()
            );
            assert_eq!(s.next_wake(t0), None);
            assert_eq!(s.step(Dir::Next, &view(1, 0)), Step::Idle);
        }
    }

    #[test]
    fn helper_antiguo_da_error_accionable_sin_panico() {
        let f = classify(&TmuxFail::Old("v0".into()));
        assert_eq!(f, Fail::Outdated);
        assert!(f.message().contains("actualiza el helper"));
        assert_eq!(
            classify(&TmuxFail::Remote(Some("busy".into()), "x".into())),
            Fail::Busy
        );
        assert_eq!(
            classify(&TmuxFail::Remote(None, "x".into())),
            Fail::Failed("x".into())
        );
        assert!(matches!(
            classify(&TmuxFail::Down("d".into())),
            Fail::Down(_)
        ));
    }

    #[test]
    fn consulta_se_sanea_y_mayusculas_reinician() {
        let t0 = Instant::now();
        let mut s = SearchModel::new();
        s.set_query("a\nb\u{0}c", t0);
        assert_eq!(s.query(), "abc");
        s.set_query(&"ñ".repeat(300), t0);
        assert!(s.query().len() <= CAPTURE_QUERY_MAX && s.query().chars().all(|c| c == 'ñ'));
        s.set_query("\n", t0);
        assert_eq!(s.next_wake(t0), None, "solo control = vacía");
        s.set_query("x", t0);
        let r = s.poll(t0 + DEBOUNCE).unwrap();
        assert!(!r.case_sensitive);
        s.apply(r.seq, Ok(data(&[1], 5)), t0);
        s.set_case_sensitive(true, t0);
        assert!(s.next_wake(t0).is_some() && s.matches().is_empty());
        let r = s.poll(t0 + DEBOUNCE).unwrap();
        assert!(r.case_sensitive);
        let p = r.to_proto("agm", "p-1");
        assert_eq!(
            (
                p.socket.as_str(),
                p.session.as_str(),
                p.query.as_str(),
                p.case_sensitive
            ),
            ("agm", "p-1", "x", true)
        );
    }

    #[test]
    fn truncado_se_marca_y_col_len_son_caracteres_no_celdas() {
        let t = Instant::now();
        let mut s = SearchModel::new();
        s.set_query("y", t);
        let r = s.poll(t + DEBOUNCE).unwrap();
        let mut d = data(&[1, 2], 5);
        d.truncated = true;
        s.apply(r.seq, Ok(d), t);
        assert_eq!(s.status_text(), "2/2+");
        let cm = |col, len| CaptureMatch { line: 0, col, len };
        // «日本xy»: col 2 (caracteres) = celda 4; ancho de «x» = 1; de «日本» = 4
        let txt = "日本xy";
        assert_eq!(cells_for(txt, &cm(2, 1)), (4, 1));
        assert_eq!(cells_for(txt, &cm(0, 2)), (0, 4));
        assert_eq!(cells_for("e\u{301}x", &cm(2, 1)), (1, 1));
        assert_eq!(cells_for("ab", &cm(9, 3)), (2, 0));
    }

    #[test]
    fn qa159_cells_for_casos_limite_sin_panico() {
        let cm = |col, len| CaptureMatch { line: 0, col, len };
        // ZWJ: cada componente suma su ancho (el ZWJ 0); no hay pánico
        let fam = "a👨\u{200d}👩b";
        assert_eq!(cells_for(fam, &cm(1, 3)), (1, 4));
        assert_eq!(cells_for(fam, &cm(4, 1)), (5, 1));
        // tabulador (control ⇒ ancho 0), vacío y col/len extremos
        assert_eq!(cells_for("a\tb", &cm(2, 1)), (1, 1));
        assert_eq!(cells_for("", &cm(0, 0)), (0, 0));
        assert_eq!(cells_for("ab", &cm(u32::MAX, u32::MAX)), (2, 0));
        assert_eq!(cells_for("日日", &cm(0, u32::MAX)), (0, 4));
    }

    #[test]
    fn qa159_view_alto_1_historial_vacio_y_ultima_linea() {
        let mm = |line| CaptureMatch {
            line,
            col: 0,
            len: 1,
        };
        let vw = |history, pos, height| View {
            history,
            pos,
            height,
        };
        let t = target_for(&mm(500), &vw(1000, 0, 1));
        assert_eq!((t.offset, t.goto_line, t.row), (500, 500, 0));
        let t = target_for(&mm(3), &vw(10, 0, 0));
        assert_eq!(t.row, 0);
        let t = target_for(&mm(7), &vw(0, 0, 24));
        assert_eq!((t.offset, t.goto_line, t.row), (0, 0, 7));
        let t = target_for(&mm(1000 + 23), &vw(1000, 0, 24));
        assert_eq!((t.goto_line, t.row), (0, 23));
        assert_eq!(visible_row(&mm(995), 1000, 5, 24), Some(0));
        assert_eq!(visible_row(&mm(994), 1000, 5, 24), None);
        assert_eq!(visible_row(&mm(1018), 1000, 5, 24), Some(23));
        assert_eq!(visible_row(&mm(1019), 1000, 5, 24), None);
        assert_eq!(visible_row(&mm(0), 10, 99, 24), Some(0));
        let t = target_for(&mm(0), &vw(1000, 0, 24));
        assert_eq!((t.offset, t.goto_line, t.row), (0, 1000, 0));
    }

    #[test]
    fn qa159_consulta_recortada_se_avisa_y_retry_relanza_tras_fallo() {
        let t0 = Instant::now();
        let mut s = SearchModel::new();
        s.set_query("ab", t0);
        assert!(!s.query_trimmed());
        s.set_query("a\u{7}b", t0);
        assert!(s.query_trimmed());
        s.set_query(&"x".repeat(300), t0);
        assert!(s.query_trimmed());
        assert_eq!(s.query().len(), 256);
        s.set_query("q", t0);
        let mut now = t0 + DEBOUNCE;
        let mut r = s.poll(now).unwrap();
        for _ in 0..RETRY_DELAYS.len() {
            let Applied::Retry(w) = s.apply(r.seq, Err(Fail::Busy), now) else {
                panic!()
            };
            now += w;
            r = s.poll(now).unwrap();
        }
        assert_eq!(
            s.apply(r.seq, Err(Fail::Busy), now),
            Applied::Failed(Fail::Busy)
        );
        s.set_query("q", now);
        assert_eq!(s.next_wake(now), None);
        s.retry(now);
        assert!(s.poll(now + DEBOUNCE).is_some());
    }

    #[test]
    fn step_en_pending_e_idle() {
        let mut s = SearchModel::new();
        assert_eq!(s.step(Dir::Next, &view(1, 0)), Step::Idle);
        s.set_query("x", Instant::now());
        assert_eq!(s.step(Dir::Next, &view(1, 0)), Step::Pending);
        s.clear();
        assert_eq!(s.step(Dir::Next, &view(1, 0)), Step::Idle);
        assert_eq!(s.status_text(), "");
    }
}
