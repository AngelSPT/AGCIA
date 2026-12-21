//! Story 153 (v1.9, FR-105, S327/S328): modelo puro del historial de sesiones de Claude de una carpeta.
//!
//! El helper (`op:"history"`, story 149) devuelve metadatos (`TranscriptSession`); aquí se filtra por texto y fecha, se ordena
//! por mtime descendente y se decide el estado vacío. Nada de E/S ni de gpui. Privacidad (architecture §18, R100): el título
//! solo vive en memoria; este módulo no registra ni persiste contenido de sesiones.
use agm_proto::{TranscriptReq, TranscriptSession, TRANSCRIPT_MAX_COUNT, TRANSCRIPT_OP_HISTORY};

/// Texto cuando el helper no declara `transcripts` (error no fatal).
pub const HELPER_OUTDATED: &str = "requiere actualizar el helper";

/// `[0-9A-Za-z_-]{1,64}` (R103, FR-47 AC3), sin guion inicial para que un ID no
/// pueda seleccionar otra operación de la CLI (por ejemplo, `codex resume --last`).
pub fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && !id.starts_with('-')
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Argv de reanudación exacta según agente; `None` si el id no es válido o el agente no lo soporta.
pub fn resume_args_for(agent: crate::claude::AgentId, id: &str) -> Option<Vec<String>> {
    use crate::claude::AgentId;
    if !valid_id(id) {
        return None;
    }
    match agent {
        AgentId::Claude | AgentId::Antigravity => {
            Some(vec!["--resume".to_string(), id.to_string()])
        }
        AgentId::Codex => Some(vec!["resume".to_string(), id.to_string()]),
        AgentId::OpenCode => Some(vec!["--session".to_string(), id.to_string()]),
        AgentId::Gemini => None,
    }
}

/// Argv de primer arranque para reanudar (`["--resume", id]`); `None` si el id no es válido (no se genera ninguna línea).
pub fn resume_args(id: &str) -> Option<Vec<String>> {
    resume_args_for(crate::claude::AgentId::Claude, id)
}

/// Petición `history` para `cwd`; `limit` 0 = el del helper (500). Descarta ids de `count` no válidos y limita a 100.
pub fn request(cwd: &str, limit: u32, count: &[String]) -> TranscriptReq {
    TranscriptReq {
        op: TRANSCRIPT_OP_HISTORY.into(),
        cwd: Some(cwd.to_string()),
        limit: (limit > 0).then_some(limit),
        count: count
            .iter()
            .filter(|i| valid_id(i))
            .take(TRANSCRIPT_MAX_COUNT)
            .cloned()
            .collect(),
        ..Default::default()
    }
}

/// Filtro del historial: texto (sin distinguir mayúsculas, sobre título e id) y rango de mtime en segundos Unix (ambos inclusivos).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filter {
    pub text: String,
    pub from: Option<u64>,
    pub to: Option<u64>,
}

impl Filter {
    fn matches(&self, s: &TranscriptSession) -> bool {
        if self.from.is_some_and(|f| s.mtime < f) || self.to.is_some_and(|t| s.mtime > t) {
            return false;
        }
        let q = self.text.trim().to_lowercase();
        q.is_empty()
            || s.id.to_lowercase().contains(&q)
            || s.title
                .as_deref()
                .is_some_and(|t| t.to_lowercase().contains(&q))
            || s.agent
                .as_deref()
                .is_some_and(|a| a.to_lowercase().contains(&q))
    }
}

/// Sesiones que pasan el filtro, por mtime descendente (empate: id ascendente, determinista).
pub fn apply<'a>(sessions: &'a [TranscriptSession], f: &Filter) -> Vec<&'a TranscriptSession> {
    let mut v: Vec<_> = sessions.iter().filter(|s| f.matches(s)).collect();
    v.sort_by(|a, b| b.mtime.cmp(&a.mtime).then_with(|| a.id.cmp(&b.id)));
    v
}

/// Qué muestra la lista (AC4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum View {
    /// La carpeta no tiene sesiones.
    Empty,
    /// Hay sesiones pero el filtro no deja ninguna.
    NoMatches,
    /// Ids a mostrar, en orden.
    Items(Vec<String>),
}

pub fn view(sessions: &[TranscriptSession], f: &Filter) -> View {
    if sessions.is_empty() {
        return View::Empty;
    }
    let v = apply(sessions, f);
    if v.is_empty() {
        View::NoMatches
    } else {
        View::Items(v.into_iter().map(|s| s.id.clone()).collect())
    }
}

/// Respuesta de `history`: sesiones (más recientes primero) y si había más que el tope del helper.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Page {
    pub sessions: Vec<TranscriptSession>,
    pub truncated: bool,
}

/// Por qué no hay lista (story 154): ninguno se reintenta solo; la UI ofrece «Reintentar» a mano.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// Helper sin la feature `transcripts`.
    Outdated,
    /// El helper respondió `busy` (demasiadas consultas a la vez).
    Busy,
    /// Sin helper, caído o sin respuesta a tiempo.
    Down(String),
    /// Cualquier otro error del helper.
    Other(String),
}

impl Failure {
    /// Mensaje accionable en español (helper antiguo o caído => aviso con el siguiente paso).
    pub fn text(&self) -> String {
        match self {
            Failure::Outdated => format!(
                "El historial {HELPER_OUTDATED}: ejecuta «{}» desde la paleta (Ctrl+Mayús+P) y reabre el historial.",
                crate::file_menu::UPDATE_HELPER
            ),
            Failure::Busy => "El helper está ocupado; pulsa «Reintentar» en unos segundos.".into(),
            Failure::Down(m) => {
                format!("No se pudo consultar el helper ({m}); pulsa «Reintentar».")
            }
            Failure::Other(m) => format!("El helper no pudo listar las sesiones ({m})."),
        }
    }
}

/// Traduce el fallo del pool.
pub fn failure_of(e: &crate::tree::TmuxFail) -> Failure {
    use crate::tree::TmuxFail as F;
    match e {
        F::Old(_) => Failure::Outdated,
        F::Down(m) => Failure::Down(m.clone()),
        F::Remote(Some(c), _) if c == "busy" => Failure::Busy,
        F::Remote(_, m) => Failure::Other(m.clone()),
    }
}

/// Copia `messages`/`capped` de `fresh` a las sesiones de `all` con el mismo id; `true` si algo cambió.
pub fn merge_counts(all: &mut [TranscriptSession], fresh: &[TranscriptSession]) -> bool {
    let mut changed = false;
    for f in fresh.iter().filter(|f| f.messages.is_some()) {
        if let Some(s) = all.iter_mut().find(|s| s.id == f.id) {
            if s.messages != f.messages || s.capped != f.capped {
                s.messages = f.messages;
                s.capped = f.capped;
                changed = true;
            }
        }
    }
    changed
}

/// Ids de las primeras `n` filas del filtro que aún no tienen conteo ni se intentaron (conteo perezoso, S327).
pub fn pending_counts(
    all: &[TranscriptSession],
    f: &Filter,
    attempted: &std::collections::HashSet<String>,
    n: usize,
) -> Vec<String> {
    apply(all, f)
        .into_iter()
        .take(n)
        .filter(|s| s.messages.is_none() && valid_id(&s.id) && !attempted.contains(&s.id))
        .map(|s| s.id.clone())
        .collect()
}

/// «12 mensajes» / «más de 300 mensajes» (tope) / `None` si aún no se contó.
pub fn messages_label(s: &TranscriptSession) -> Option<String> {
    s.messages.map(|n| {
        let pre = if s.capped { "más de " } else { "" };
        if n == 1 {
            format!("{pre}1 mensaje")
        } else {
            format!("{pre}{n} mensajes")
        }
    })
}

/// Pide al helper de `distro` las sesiones de `cwd` (bloqueante: SIEMPRE en un hilo de fondo). Con `test-hooks` y
/// `AGM_TEST_HISTORY_SYNTH` devuelve sesiones sintéticas fijas sin tocar el helper ni `~/.claude` (pruebas de QA).
pub fn fetch(
    pool: &crate::tree::HelperPool,
    distro: &str,
    cwd: &str,
    count: &[String],
) -> Result<Page, Failure> {
    #[cfg(feature = "test-hooks")]
    if std::env::var_os("AGM_TEST_HISTORY_SYNTH").is_some() {
        return Ok(synthetic(count));
    }
    pool.transcript_history(distro, cwd, 0, count)
        .map_err(|e| failure_of(&e))
}

/// Sesiones 100 % sintéticas del gancho de pruebas (incluye un id hostil que la UI debe rechazar).
#[cfg(feature = "test-hooks")]
fn synthetic(count: &[String]) -> Page {
    let mut sessions: Vec<TranscriptSession> = (0..12u64)
        .map(|i| TranscriptSession {
            id: format!("synt-{i:04}"),
            title: Some(format!("Sesión sintética {i}")),
            mtime: 1_800_000_000 - i * 3600,
            size: 1000 + i,
            ..Default::default()
        })
        .collect();
    sessions.push(TranscriptSession {
        id: "synt-hostil'; echo pwn".into(),
        title: Some("Id hostil sintético (no reanudable)".into()),
        mtime: 1_700_000_000,
        ..Default::default()
    });
    for s in &mut sessions {
        if count.contains(&s.id) {
            s.messages = Some(7 + s.size % 5);
        }
    }
    Page {
        sessions,
        truncated: false,
    }
}

/// Filas visibles del selector (y tope de filas cuyos mensajes se cuentan de una vez).
pub const ROWS: usize = 8;
/// Filas por las que se pide el conteo (visibles + margen para desplazarse sin esperar).
pub const COUNT_AHEAD: usize = 24;

/// Rango de fechas del selector (Tab lo cambia): filtro por fecha de la S238.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DateRange {
    #[default]
    All,
    Today,
    Week,
    Month,
}

impl DateRange {
    pub fn next(self) -> DateRange {
        match self {
            DateRange::All => DateRange::Today,
            DateRange::Today => DateRange::Week,
            DateRange::Week => DateRange::Month,
            DateRange::Month => DateRange::All,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            DateRange::All => "Todas las fechas",
            DateRange::Today => "Últimas 24 h",
            DateRange::Week => "Últimos 7 días",
            DateRange::Month => "Últimos 30 días",
        }
    }
    /// Límite inferior de `mtime` (segundos Unix) respecto de `now`.
    pub fn from(self, now: u64) -> Option<u64> {
        let d = match self {
            DateRange::All => return None,
            DateRange::Today => 86_400,
            DateRange::Week => 7 * 86_400,
            DateRange::Month => 30 * 86_400,
        };
        Some(now.saturating_sub(d))
    }
}

/// Estado de la carga (una sola petición `history` en vuelo; nunca se reintenta sola).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Load {
    #[default]
    Loading,
    Ready,
    Failed(Failure),
}

/// Modelo puro del selector de historial (story 154): carga, filtro, selección, conteo perezoso y reanudar. Sin gpui ni E/S.
#[derive(Debug, Clone, Default)]
pub struct Model {
    pub load: Load,
    pub sessions: Vec<TranscriptSession>,
    pub truncated: bool,
    pub text: String,
    pub range: DateRange,
    /// Fila seleccionada y primera visible, sobre la lista filtrada.
    pub sel: usize,
    pub top: usize,
    /// Aviso de una acción rechazada (p. ej. id no válido); se limpia al cambiar la consulta.
    pub notice: Option<String>,
    attempted: std::collections::HashSet<String>,
    counting: bool,
}

impl Model {
    pub fn new() -> Model {
        Model::default()
    }

    pub fn loaded(&mut self, page: Page) {
        self.sessions = page.sessions;
        self.truncated = page.truncated;
        self.load = Load::Ready;
        self.sel = 0;
        self.top = 0;
    }

    pub fn failed(&mut self, f: Failure) {
        self.load = Load::Failed(f);
    }

    /// «Reintentar»: vuelve a `Loading` (el llamante lanza la petición una sola vez).
    pub fn retry(&mut self) -> bool {
        if matches!(self.load, Load::Failed(_)) {
            self.load = Load::Loading;
            self.attempted.clear();
            self.counting = false;
            true
        } else {
            false
        }
    }

    pub fn filter(&self, now: u64) -> Filter {
        Filter {
            text: self.text.clone(),
            from: self.range.from(now),
            to: None,
        }
    }

    /// Lista filtrada (mtime descendente).
    pub fn visible(&self, now: u64) -> Vec<&TranscriptSession> {
        apply(&self.sessions, &self.filter(now))
    }

    /// Qué muestra la lista (vacío / sin coincidencias / filas).
    pub fn view(&self, now: u64) -> View {
        view(&self.sessions, &self.filter(now))
    }

    pub fn set_text(&mut self, t: String) {
        self.text = t;
        self.sel = 0;
        self.top = 0;
        self.notice = None;
    }

    pub fn cycle_range(&mut self) {
        self.range = self.range.next();
        self.sel = 0;
        self.top = 0;
        self.notice = None;
    }

    /// Mueve la selección `delta` filas (saturando) y mantiene la fila visible en la ventana de [`ROWS`].
    pub fn move_sel(&mut self, delta: isize, now: u64) {
        let n = self.visible(now).len();
        if n == 0 {
            self.sel = 0;
            self.top = 0;
            return;
        }
        self.sel = (self.sel as isize + delta).clamp(0, n as isize - 1) as usize;
        if self.sel < self.top {
            self.top = self.sel;
        } else if self.sel >= self.top + ROWS {
            self.top = self.sel + 1 - ROWS;
        }
    }

    /// Ids cuyo conteo hay que pedir ahora: ninguno si ya hay una petición en vuelo o nada pendiente. Marca los ids como
    /// intentados (nunca se piden dos veces, aunque falle: sin bucles) y la petición como en vuelo.
    pub fn next_count_request(&mut self, now: u64) -> Option<Vec<String>> {
        if self.counting || self.load != Load::Ready {
            return None;
        }
        let ids = pending_counts(
            &self.sessions,
            &self.filter(now),
            &self.attempted,
            COUNT_AHEAD,
        );
        if ids.is_empty() {
            return None;
        }
        self.attempted.extend(ids.iter().cloned());
        self.counting = true;
        Some(ids)
    }

    /// Llega la respuesta (o el fallo, `None`) del conteo: fusiona y libera la petición. `true` si hay que repintar.
    pub fn counted(&mut self, page: Option<Page>) -> bool {
        self.counting = false;
        page.is_some_and(|p| merge_counts(&mut self.sessions, &p.sessions))
    }

    /// Agente propietario de la fila seleccionada (`Claude` por defecto si no trae `agent`).
    pub fn selected_agent(&self, now: u64) -> crate::claude::AgentId {
        let a = self
            .visible(now)
            .get(self.sel)
            .and_then(|s| s.agent.as_deref());
        crate::claude::AgentId::from_name(a)
    }

    /// Argv de reanudar la fila seleccionada. `Err` = motivo para mostrar (id no válido o lista vacía); nunca genera línea
    /// con un id no válido (FR-105 AC3).
    pub fn resume_selected(&mut self, now: u64) -> Result<(String, Vec<String>), String> {
        let (id, agent) = match self.visible(now).get(self.sel) {
            Some(s) => {
                // El helper antiguo omitía `agent` en las filas de Claude. Un proveedor
                // explícito desconocido nunca debe enviar su ID a Claude por defecto.
                let name = s.agent.as_deref();
                let agent = crate::claude::AgentId::from_name(name);
                if agent == crate::claude::AgentId::Claude
                    && name.is_some_and(|n| !n.trim().eq_ignore_ascii_case("claude"))
                {
                    let msg = "No se reconoce el agente de esta conversación.".to_string();
                    self.notice = Some(msg.clone());
                    return Err(msg);
                }
                (s.id.clone(), agent)
            }
            None => return Err("No hay ninguna sesión seleccionada.".into()),
        };
        if !valid_id(&id) {
            let msg =
                "Esta sesión tiene un identificador no válido y no se puede reanudar.".to_string();
            self.notice = Some(msg.clone());
            return Err(msg);
        }
        match resume_args_for(agent, &id) {
            Some(a) => Ok((id, a)),
            None => {
                let msg = "Este agente no soporta reanudar sesiones por identificador.".to_string();
                self.notice = Some(msg.clone());
                Err(msg)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(n: u64) -> Page {
        Page {
            sessions: ses(n),
            truncated: false,
        }
    }

    #[test]
    fn modelo_carga_filtra_y_reintenta_sin_bucles() {
        let mut m = Model::new();
        assert_eq!(m.load, Load::Loading);
        assert!(!m.retry(), "solo se reintenta tras un fallo");
        m.failed(Failure::Busy);
        assert!(m.retry());
        assert_eq!(m.load, Load::Loading);
        m.loaded(page(200));
        assert_eq!(m.visible(2_000).len(), 200);
        m.set_text("bug".into());
        assert_eq!(m.visible(2_000).len(), 100);
        m.set_text("zzz".into());
        assert_eq!(m.view(2_000), View::NoMatches);
        let vacio = Model {
            load: Load::Ready,
            ..Default::default()
        };
        assert_eq!(vacio.view(2_000), View::Empty);
    }

    #[test]
    fn rango_de_fechas_filtra_por_mtime() {
        let mut m = Model::new();
        m.loaded(Page {
            sessions: vec![
                TranscriptSession {
                    id: "viejo".into(),
                    mtime: 1_000,
                    ..Default::default()
                },
                TranscriptSession {
                    id: "nuevo".into(),
                    mtime: 1_000_000 - 3_600,
                    ..Default::default()
                },
            ],
            truncated: false,
        });
        let now = 1_000_000;
        assert_eq!(m.visible(now).len(), 2);
        m.cycle_range();
        assert_eq!(m.range, DateRange::Today);
        assert_eq!(m.visible(now).len(), 1);
        m.cycle_range();
        m.cycle_range();
        m.cycle_range();
        assert_eq!(m.range, DateRange::All);
        assert_eq!(m.visible(now).len(), 2);
    }

    #[test]
    fn seleccion_y_ventana_de_8_filas() {
        let mut m = Model::new();
        m.loaded(page(30));
        m.move_sel(-1, 0);
        assert_eq!((m.sel, m.top), (0, 0));
        m.move_sel(8, 0);
        assert_eq!((m.sel, m.top), (8, 1));
        m.move_sel(100, 0);
        assert_eq!((m.sel, m.top), (29, 22));
        m.move_sel(-100, 0);
        assert_eq!((m.sel, m.top), (0, 0));
    }

    #[test]
    fn conteo_una_peticion_a_la_vez_y_nunca_repetida() {
        let mut m = Model::new();
        assert!(m.next_count_request(0).is_none(), "sin lista no hay conteo");
        m.loaded(page(200));
        let a = m.next_count_request(0).unwrap();
        assert_eq!(a.len(), COUNT_AHEAD);
        assert!(m.next_count_request(0).is_none(), "una en vuelo");
        // fallo del conteo: se libera pero esos ids NO se piden otra vez
        assert!(!m.counted(None));
        assert!(
            m.next_count_request(0).is_none() || {
                let b = m.next_count_request(0).unwrap();
                b.iter().all(|i| !a.contains(i))
            }
        );
    }

    #[test]
    fn reanudar_tercera_sesion_da_resume_con_su_id_y_el_hostil_se_rechaza() {
        let mut m = Model::new();
        m.loaded(page(10));
        m.move_sel(2, 0);
        let (id, args) = m.resume_selected(0).unwrap();
        assert_eq!(args, ["--resume", id.as_str()]);
        assert_eq!(
            m.visible(0)[2].id,
            id,
            "la 3.ª fila de la lista visible (AC2)"
        );
        assert!(crate::recover::launch_line("claude", false, &args)
            .contains(&format!("claude --resume {id} ||")));
        let mut h = Model::new();
        h.loaded(Page {
            sessions: vec![TranscriptSession {
                id: "x'; rm -rf ~".into(),
                mtime: 1,
                ..Default::default()
            }],
            truncated: false,
        });
        assert!(h.resume_selected(0).is_err());
        assert!(h.notice.is_some());
        assert!(Model::new().resume_selected(0).is_err());
    }

    #[test]
    fn proveedor_desconocido_no_se_reanuda_como_claude() {
        let mut m = Model::new();
        let mut p = page(1);
        p.sessions[0].agent = Some("desconocido".into());
        m.loaded(p);
        assert!(m.resume_selected(0).is_err());
        assert!(m.notice.is_some());
    }

    #[test]
    fn conteo_perezoso_solo_filas_visibles_y_sin_repetir() {
        let mut s = ses(50);
        let none = std::collections::HashSet::new();
        let p = pending_counts(&s, &Filter::default(), &none, 20);
        assert_eq!(p.len(), 20);
        let att: std::collections::HashSet<String> = p.iter().cloned().collect();
        // lo ya intentado no se vuelve a pedir
        assert!(pending_counts(&s, &Filter::default(), &att, 20).is_empty());
        let fresh = vec![TranscriptSession {
            id: p[0].clone(),
            messages: Some(3),
            capped: true,
            ..Default::default()
        }];
        assert!(merge_counts(&mut s, &fresh));
        assert!(!merge_counts(&mut s, &fresh), "idempotente");
        let primera = s.iter().find(|x| x.id == p[0]).unwrap();
        assert_eq!(
            messages_label(primera).as_deref(),
            Some("más de 3 mensajes")
        );
        assert!(!pending_counts(&s, &Filter::default(), &none, 50).contains(&p[0]));
        let uno = TranscriptSession {
            messages: Some(1),
            ..Default::default()
        };
        assert_eq!(messages_label(&uno).as_deref(), Some("1 mensaje"));
        assert_eq!(messages_label(&TranscriptSession::default()), None);
    }

    #[test]
    fn los_fallos_del_helper_son_accionables() {
        use crate::tree::TmuxFail as F;
        assert_eq!(failure_of(&F::Old("x".into())), Failure::Outdated);
        assert!(Failure::Outdated.text().contains("Actualizar helper"));
        assert_eq!(
            failure_of(&F::Remote(Some("busy".into()), "b".into())),
            Failure::Busy
        );
        assert!(matches!(failure_of(&F::Down("m".into())), Failure::Down(_)));
        assert!(Failure::Down("caído".into()).text().contains("Reintentar"));
        assert!(matches!(
            failure_of(&F::Remote(Some("invalid".into()), "m".into())),
            Failure::Other(_)
        ));
    }

    fn ses(n: u64) -> Vec<TranscriptSession> {
        (0..n)
            .map(|i| TranscriptSession {
                id: format!("sess-{i:03}"),
                title: Some(if i % 2 == 0 {
                    format!("Arreglar bug {i}")
                } else {
                    format!("Refactor {i}")
                }),
                mtime: 1_000 + (i * 7919) % 200,
                size: 10,
                ..Default::default()
            })
            .collect()
    }

    fn f(text: &str) -> Filter {
        Filter {
            text: text.into(),
            ..Default::default()
        }
    }

    #[test]
    fn doscientas_sesiones_filtran_y_ordenan() {
        let s = ses(200);
        let todas = apply(&s, &Filter::default());
        assert_eq!(todas.len(), 200);
        assert!(todas.windows(2).all(|w| w[0].mtime >= w[1].mtime));
        let r = apply(&s, &f("  BUG "));
        assert_eq!(r.len(), 100);
        assert!(r.iter().all(|x| x.title.as_ref().unwrap().contains("bug")));
        let rango = Filter {
            from: Some(1_050),
            to: Some(1_100),
            ..Default::default()
        };
        let r = apply(&s, &rango);
        assert!(!r.is_empty() && r.iter().all(|x| (1_050..=1_100).contains(&x.mtime)));
        let mix = Filter {
            text: "refactor".into(),
            ..rango
        };
        let r = apply(&s, &mix);
        assert!(!r.is_empty());
        assert!(r
            .iter()
            .all(|x| x.title.as_ref().unwrap().starts_with("Refactor")));
        let sin = [TranscriptSession {
            id: "abc-9".into(),
            mtime: 5,
            ..Default::default()
        }];
        assert_eq!(apply(&sin, &f("C-9")).len(), 1);
        assert!(apply(&sin, &f("zzz")).is_empty());
    }

    #[test]
    fn empate_de_mtime_es_determinista() {
        let mk = |id: &str| TranscriptSession {
            id: id.into(),
            mtime: 9,
            ..Default::default()
        };
        let s = [mk("b"), mk("a"), mk("c")];
        let ids: Vec<_> = apply(&s, &Filter::default())
            .iter()
            .map(|x| x.id.clone())
            .collect();
        assert_eq!(ids, ["a", "b", "c"]);
    }

    #[test]
    fn estado_vacio_y_sin_coincidencias() {
        assert_eq!(view(&[], &Filter::default()), View::Empty);
        assert_eq!(view(&[], &f("x")), View::Empty);
        let s = ses(3);
        assert_eq!(view(&s, &f("nada")), View::NoMatches);
        assert!(matches!(view(&s, &Filter::default()), View::Items(v) if v.len() == 3));
    }

    #[test]
    fn ids_hostiles_se_rechazan() {
        let largo = "a".repeat(65);
        for bad in [
            "abc'; rm -rf ~",
            "../x",
            "--last",
            "-c",
            "",
            "a b",
            "a/b",
            "a\nb",
            "ñ",
            &largo,
            "$(id)",
            "a;b",
        ] {
            assert!(!valid_id(bad), "{bad:?}");
            assert!(resume_args(bad).is_none(), "{bad:?}");
        }
        let max = "a".repeat(64);
        for ok in ["abc", "A-1_z", &max, "0a1b2c3d-4e5f-6789-abcd-ef0123456789"] {
            assert!(valid_id(ok), "{ok}");
        }
        assert_eq!(resume_args("abc-1").unwrap(), ["--resume", "abc-1"]);
        assert_eq!(
            resume_args_for(crate::claude::AgentId::Antigravity, "abc-1").unwrap(),
            ["--resume", "abc-1"]
        );
        assert_eq!(
            resume_args_for(crate::claude::AgentId::Codex, "abc-1").unwrap(),
            ["resume", "abc-1"]
        );
        assert_eq!(
            resume_args_for(crate::claude::AgentId::OpenCode, "abc-1").unwrap(),
            ["--session", "abc-1"]
        );
        assert_eq!(
            resume_args_for(crate::claude::AgentId::Gemini, "abc-1"),
            None
        );
        assert_eq!(
            resume_args_for(crate::claude::AgentId::Codex, "../bad"),
            None
        );
        // ningún id hostil produce línea de lanzamiento
        let linea =
            resume_args("abc'; rm -rf ~").map(|a| crate::recover::launch_line("claude", false, &a));
        assert!(linea.is_none());
    }

    #[test]
    fn la_peticion_filtra_ids_y_topes() {
        let ids: Vec<String> = (0..150)
            .map(|i| format!("id{i}"))
            .chain(["a'b".into()])
            .collect();
        let r = request("/home/u/p", 0, &ids);
        assert_eq!(r.op, "history");
        assert_eq!(r.cwd.as_deref(), Some("/home/u/p"));
        assert_eq!(r.limit, None);
        assert_eq!(r.count.len(), 100);
        assert!(r.count.iter().all(|i| valid_id(i)));
        assert_eq!(request("/x", 50, &[]).limit, Some(50));
    }
}
