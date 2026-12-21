//! Story 29: driver del modelo del panel (FR-12, architecture §8.2). Conecta el helper con [`SessionBook`] (story 28) en un
//! hilo propio y emite [`Event::Sessions`] (solo cuando algo visible cambió) y [`Event::Panel`] (estado del enlace).
//!
//! ## Política de sondeo «por eventos» (S51) y NFR-6 (sin temporizadores periódicos)
//! Las sesiones se descubren y actualizan con los hooks (un hook de una sesión desconocida la crea). `claude agents --json` solo se pide:
//! al conectar/reconectar el helper; al mostrar la pestaña «Panel» ([`PanelDriver::set_panel_visible`]); con el botón «Actualizar»
//! ([`PanelDriver::refresh`]); y cada 30 s SOLO con el Panel visible Y alguna sesión `Working`/`WaitingPermission`. Con el Panel oculto y
//! en reposo: cero consultas y cero plazos. El hilo duerme en `recv_timeout` con UN plazo puntual ([`SessionBook::next_due`]) o, sin plazo,
//! bloquea en `recv()` (0 vueltas). Las `Ended` se purgan en el siguiente mensaje (sin plazo propio). La reconexión del helper tras una
//! caída reintenta a 1, 5, 15 y 60 s; después espera a que otra parte del pool lo vuelva a lanzar y avise con `Connected`.
//!
//! La reconciliación se hace en un hilo de trabajo aparte (`claude agents --json` puede tardar segundos): el hilo del driver
//! nunca bloquea y un `PermissionRequest` se aplica en cuanto llega (latencia: helper -> pool -> driver -> UI, < 1 s).
//! `wakeups()` cuenta las vueltas del hilo (verificación de NFR-6: en reposo no crece).
use crate::agents::parse;
use crate::claude::{AgentId, AgentSession};
use crate::diag::LockOk;
use crate::monitor::{fetch_agents, Event};
use crate::panel::{CtxSample, ProjectRoot, SessionBook};
use crate::sessions::PaneProc;
use crate::tree::{HelperPool, PoolHook, TmuxFail};
pub use agm_proto::Decision;
use agm_proto::{HookEvent, TranscriptCtx};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Vueltas de TODOS los hilos de driver desde el arranque del proceso (`AGM_STATS`: en reposo no crece).
static TOTAL_WAKEUPS: AtomicU64 = AtomicU64::new(0);
/// Ver [`TOTAL_WAKEUPS`].
pub fn wakeups_total() -> u64 {
    TOTAL_WAKEUPS.load(Ordering::Relaxed)
}

/// Reintentos de reconexión tras una caída del helper.
pub const RECONNECT: [Duration; 4] = [
    Duration::from_secs(1),
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(60),
];

mod hooks;
pub use hooks::{check_hooks_installed, AgentHooks, HooksState, AGENTS};

/// Estado del enlace con el helper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    Connecting,
    /// Helper vivo; `hooks` = es el receptor del socket; `busy` = otra instancia de AGCIA ya lo es (S34).
    Up {
        hooks: bool,
        busy: bool,
    },
    /// Sin helper (no instalado, antiguo, caído): mensaje del origen.
    Down(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelStatus {
    pub link: Link,
    /// Resumen para el aviso general del panel. La cola consulta cada agente por separado.
    pub hooks: HooksState,
    pub agents: AgentHooks,
}

/// Entrega de una decisión de permiso al helper `(gen, seq, decisión, motivo)`; `Ok(true)` = la trama salió.
pub type DecideFn =
    Arc<dyn Fn(usize, u64, Decision, Option<&str>) -> Result<bool, String> + Send + Sync>;

/// Story 151: por qué no hay contexto de un lote de transcripts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CtxFail {
    /// Helper sin la feature `transcripts`: «n/d» y SIN reintentos hasta que cambie el helper (reconexión).
    Unsupported,
    /// Helper caído, timeout o error: «n/d» ahora; el siguiente evento vuelve a pedir.
    Failed,
}

/// `ctx` de varios transcripts, uno por ruta y en el mismo orden (`None` = «n/d»): bloqueante, corre en un hilo de trabajo.
pub type CtxFn =
    Arc<dyn Fn(&[String]) -> Result<Vec<Option<TranscriptCtx>>, CtxFail> + Send + Sync>;

/// Story 151 (QA 149 H2): una ruta inexistente o ilegible hace que el helper invalide TODO el lote (`ERROR invalid`). Para que una
/// sola sesión sin transcript no deje a las demás en «n/d», ante `invalid` con varias rutas se pide cada una por separado (la mala
/// queda en `None`). Con una sola ruta, `invalid` = «n/d» sin más. Helper antiguo = `Unsupported` al primer intento.
pub fn ctx_fetch(
    paths: &[String],
    ask: &dyn Fn(&[String]) -> Result<Vec<TranscriptCtx>, TmuxFail>,
) -> Result<Vec<Option<TranscriptCtx>>, CtxFail> {
    let invalid = |e: &TmuxFail| matches!(e, TmuxFail::Remote(Some(c), _) if c == "invalid");
    match ask(paths) {
        Ok(v) if v.len() == paths.len() => Ok(v.into_iter().map(Some).collect()),
        Ok(_) => Err(CtxFail::Failed),
        Err(TmuxFail::Old(_)) => Err(CtxFail::Unsupported),
        Err(e) if invalid(&e) && paths.len() == 1 => Ok(vec![None]),
        Err(e) if invalid(&e) => Ok(paths
            .iter()
            .map(|p| match ask(std::slice::from_ref(p)) {
                Ok(mut v) if v.len() == 1 => v.pop(),
                _ => None,
            })
            .collect()),
        Err(_) => Err(CtxFail::Failed),
    }
}

/// Cómo obtiene el driver lo que no es el modelo (sustituible en pruebas).
pub struct DriverConfig {
    pub pool: Arc<HelperPool>,
    pub distro: String,
    /// Reloj en ms de época.
    pub clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    /// `claude agents --json` (bloqueante; corre en un hilo de trabajo).
    pub agents: Arc<dyn Fn() -> Result<Vec<AgentSession>, String> + Send + Sync>,
    /// Comprobación de hooks instalados (bloqueante; hilo de trabajo; una vez al conectar y a petición).
    pub check_hooks: Arc<dyn Fn() -> AgentHooks + Send + Sync>,
    /// Entrega una decisión de permiso al helper `(gen, seq, decisión, motivo)` (story 30; bloqueante: corre en un hilo de trabajo).
    /// `Ok(true)` = la trama salió; todo lo demás = no se envió nada.
    pub decide: DecideFn,
    /// Story 151 (FR-104): tokens de contexto por transcript (bloqueante; hilo de trabajo; solo por eventos, nunca por sondeo).
    pub ctx: CtxFn,
}

impl DriverConfig {
    /// Configuración real: reloj del sistema, `AgentsList` del helper y comprobación por `wsl.exe`.
    pub fn real(pool: Arc<HelperPool>, distro: &str) -> Self {
        let (p, d, d2, d3, p3) = (
            pool.clone(),
            distro.to_string(),
            distro.to_string(),
            distro.to_string(),
            pool.clone(),
        );
        let (p4, d4) = (pool.clone(), distro.to_string());
        // Story 152 (QA, solo `test-hooks`): `AGM_TEST_CTX_SYNTH=1` sustituye al helper por datos 100 % sintéticos según el
        // nombre del transcript (`...150k.jsonl`, `...170k.jsonl`, `...nowin.jsonl`, `...nd.jsonl`, `...stale.jsonl`). Nunca lee ficheros.
        #[cfg(feature = "test-hooks")]
        let ctx: CtxFn = if std::env::var_os("AGM_TEST_CTX_SYNTH").is_some() {
            let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            Arc::new(move |paths: &[String]| {
                Ok(paths
                    .iter()
                    .map(|p| {
                        let (tokens, model): (Option<u64>, Option<&str>) =
                            if p.ends_with("150k.jsonl") {
                                (Some(150_000), Some("claude-opus-4-5"))
                            } else if p.ends_with("170k.jsonl") {
                                (Some(170_000), Some("claude-opus-4-5"))
                            } else if p.ends_with("nowin.jsonl") {
                                (Some(22_900), None)
                            } else if p.ends_with("stale.jsonl")
                                && calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0
                            {
                                (Some(170_000), Some("claude-opus-4-5"))
                            } else {
                                return None;
                            };
                        Some(TranscriptCtx {
                            tokens,
                            model: model.map(String::from),
                            ..Default::default()
                        })
                    })
                    .collect())
            })
        } else {
            Arc::new(move |paths| ctx_fetch(paths, &|ps| p4.transcript_ctx(&d4, ps)))
        };
        #[cfg(not(feature = "test-hooks"))]
        let ctx: CtxFn = Arc::new(move |paths| ctx_fetch(paths, &|ps| p4.transcript_ctx(&d4, ps)));
        DriverConfig {
            pool,
            distro: distro.to_string(),
            clock: Arc::new(crate::clock::now_ms),
            agents: Arc::new(move || match fetch_agents(&p, &d) {
                Event::Agents(r) => r,
                _ => Err("respuesta inesperada".into()),
            }),
            check_hooks: Arc::new(move || check_hooks_installed(&d2)),
            decide: Arc::new(move |gen, seq, dec, why| p3.decide(&d3, gen, seq, dec, why)),
            ctx,
        }
    }
}

/// Motivo que Claude recibe como error de la herramienta cuando el usuario deniega desde la bandeja (texto fijo, nunca del usuario).
pub const DENY_REASON: &str = "Denegado desde AGCIA";

enum Msg {
    Hook(Box<HookEvent>, usize),
    /// Acción EXPLÍCITA del usuario en la bandeja (clic en Permitir/Denegar). Único camino por el que sale una decisión.
    Decide {
        session_id: String,
        seq: u64,
        decision: Decision,
    },
    Decided {
        session_id: String,
        seq: u64,
        sent: bool,
    },
    Connected {
        hooks: bool,
        busy: bool,
    },
    Down,
    Ensured(Result<(bool, bool), String>),
    Agents(Result<Vec<AgentSession>, String>),
    /// Story 166: procesos en primer plano de tmux (`codex` / `gemini` sin hooks).
    Fg(Vec<PaneProc>),
    CodexApprovals(Vec<(String, String)>),
    CodexDone(Vec<String>),
    HooksChecked(usize, AgentHooks),
    Projects(Vec<ProjectRoot>, HashMap<String, String>),
    Recheck(Option<Sender<PanelStatus>>),
    /// Story 45: «Descartar» una fila (acción local; no toca la sesión de `claude`).
    Dismiss(String),
    Visible(bool),
    Refresh,
    /// Story 151: respuesta de `ctx` para las sesiones pedidas `(session_id, …)` en ese orden.
    Ctx(Vec<String>, Result<Vec<Option<TranscriptCtx>>, CtxFail>),
    Stop,
}

/// Driver en marcha. Al soltarlo se detiene el hilo.
pub struct PanelDriver {
    tx: Sender<Msg>,
    wakeups: Arc<AtomicU64>,
}

impl PanelDriver {
    /// Pone en marcha el driver: se suscribe a los hooks del pool, asegura el helper y empieza a alimentar el modelo.
    /// `sink` recibe `Event::Sessions` y `Event::Panel`; `notify` se llama (desde otro hilo) tras cada envío.
    pub fn spawn(
        cfg: DriverConfig,
        sink: Sender<Event>,
        notify: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let (tx, rx) = channel::<Msg>();
        let wakeups = Arc::new(AtomicU64::new(0));
        let txh = std::sync::Mutex::new(tx.clone());
        cfg.pool.subscribe_hooks(Arc::new(move |h| {
            let m = match h {
                PoolHook::Event(e, gen) => Msg::Hook(e, gen),
                PoolHook::Connected { hooks, busy } => Msg::Connected { hooks, busy },
                PoolHook::Down => Msg::Down,
            };
            let _ = txh.lock_ok().send(m);
        }));
        let (w, tx2) = (wakeups.clone(), tx.clone());
        std::thread::spawn(move || run(cfg, rx, tx2, sink, notify, w));
        PanelDriver { tx, wakeups }
    }

    /// Fija las raíces de proyecto (pestañas abiertas); se llama en cada cambio de pestañas.
    pub fn set_projects(&self, projects: Vec<ProjectRoot>) {
        self.set_projects_with_panes(projects, HashMap::new());
    }

    /// Fija las raíces y el mapa de sesión tmux a pestaña propietaria.
    pub fn set_projects_with_panes(
        &self,
        projects: Vec<ProjectRoot>,
        pane_projects: HashMap<String, String>,
    ) {
        let _ = self.tx.send(Msg::Projects(projects, pane_projects));
    }

    /// Entrega un evento de hook directamente (puentes y pruebas; el camino normal es el pool).
    pub fn send_hook(&self, ev: HookEvent) {
        let _ = self.tx.send(Msg::Hook(Box::new(ev), 0));
    }

    /// Story 30: responde a la petición `seq` de la sesión `session_id` (Permitir o Denegar). SOLO se llama desde la acción explícita
    /// del usuario en la UI; el driver la descarta si la petición ya no es esa, caducó (55 s), cambió el helper o ya se envió.
    /// `Decision::Ask` no es una respuesta: se ignora.
    pub fn decide(&self, session_id: &str, seq: u64, decision: Decision) {
        if matches!(decision, Decision::Allow | Decision::Deny) {
            let _ = self.tx.send(Msg::Decide {
                session_id: session_id.to_string(),
                seq,
                decision,
            });
        }
    }

    /// Story 45 (S77): oculta la fila de `session_id` hasta que llegue un hook posterior de esa sesión. No envía nada a `claude`.
    pub fn dismiss(&self, session_id: &str) {
        let _ = self.tx.send(Msg::Dismiss(session_id.to_string()));
    }

    /// La pestaña «Panel» pasó a visible/oculta (visible = una consulta inmediata y sondeo de 30 s con sesiones activas).
    pub fn set_panel_visible(&self, visible: bool) {
        let _ = self.tx.send(Msg::Visible(visible));
    }

    /// Botón «Actualizar»: reconcilia ya.
    pub fn refresh(&self) {
        let _ = self.tx.send(Msg::Refresh);
    }

    /// Story 166: actualiza las sesiones sin hooks detectadas por proceso en primer plano (`sessions::parse_fg`).
    pub fn apply_fg(&self, procs: Vec<PaneProc>) {
        let _ = self.tx.send(Msg::Fg(procs));
    }

    /// Actualiza todos los diálogos de permiso Codex visibles: cada par es `(project_id, tmux_session)`.
    pub fn set_codex_approvals(&self, panes: Vec<(String, String)>) {
        let _ = self.tx.send(Msg::CodexApprovals(panes));
    }

    /// Actualiza todas las sesiones tmux con evidencia visible de fin de turno de Codex.
    pub fn set_codex_done(&self, panes: Vec<String>) {
        let _ = self.tx.send(Msg::CodexDone(panes));
    }

    /// Vuelve a comprobar si los hooks están instalados (tras ejecutar `install-hooks`).
    pub fn recheck_hooks(&self) {
        let _ = self.tx.send(Msg::Recheck(None));
    }

    /// Solicita la instantánea al terminar la comprobación, aun si el resultado no cambia.
    /// El diagnóstico puede esperarla en su hilo de trabajo sin bloquear el driver ni la UI.
    pub fn recheck_for_diagnosis(&self) -> std::sync::mpsc::Receiver<PanelStatus> {
        let (tx, rx) = channel();
        let _ = self.tx.send(Msg::Recheck(Some(tx)));
        rx
    }

    /// Vueltas del hilo del driver desde que arrancó (NFR-6: en reposo no crece).
    pub fn wakeups(&self) -> u64 {
        self.wakeups.load(Ordering::Relaxed)
    }
}

impl Drop for PanelDriver {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Stop);
    }
}

fn run(
    cfg: DriverConfig,
    rx: std::sync::mpsc::Receiver<Msg>,
    tx: Sender<Msg>,
    sink: Sender<Event>,
    notify: Arc<dyn Fn() + Send + Sync>,
    wakeups: Arc<AtomicU64>,
) {
    let mut book = SessionBook::new();
    let mut status = PanelStatus {
        link: Link::Connecting,
        hooks: HooksState::Unknown,
        agents: AgentHooks::default(),
    };
    let (mut fetching, mut ensuring) = (false, true);
    // Story 151: como mucho UNA petición `ctx` en vuelo; `ctx_off` = helper sin `transcripts` (sin reintentos hasta reconectar).
    let (mut ctx_inflight, mut ctx_off) = (false, false);
    // `seq` con una decisión ya enviada o en vuelo: un doble clic no manda dos tramas.
    let mut deciding: std::collections::HashSet<u64> = std::collections::HashSet::new();
    let mut reconnect: Option<(Instant, usize)> = None;
    let emit = |ev: Event| -> bool {
        let ok = sink.send(ev).is_ok();
        if ok {
            notify();
        }
        ok
    };
    // Conexión inicial y comprobación de hooks, en hilos de trabajo (wsl.exe puede tardar).
    let spawn_ensure = |tx: &Sender<Msg>| {
        let (pool, distro, tx) = (cfg.pool.clone(), cfg.distro.clone(), tx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Ensured(pool.ensure(&distro)));
        });
    };
    let mut check_id = 0;
    let mut waiting = Vec::<Sender<PanelStatus>>::new();
    let spawn_check = |tx: &Sender<Msg>, id| {
        let (f, tx) = (cfg.check_hooks.clone(), tx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::HooksChecked(id, f()));
        });
    };
    spawn_ensure(&tx);
    spawn_check(&tx, check_id);
    let _ = emit(Event::Panel(status.clone()));
    loop {
        let now = (cfg.clock)();
        // Un único plazo puntual: reconciliación/purga del modelo (solo con sesiones) o el siguiente reintento de conexión.
        let mut wait: Option<Duration> = None;
        // Con el enlace caído o con una reconciliación en vuelo no hay plazo del modelo (el resultado/la reconexión despiertan).
        if matches!(status.link, Link::Up { .. }) && !fetching {
            if let Some(due) = book.next_wake(now) {
                wait = Some(Duration::from_millis(due.saturating_sub(now)));
            }
        }
        if let Some((at, _)) = reconnect {
            let d = at.saturating_duration_since(Instant::now());
            wait = Some(wait.map_or(d, |w| w.min(d)));
        }
        let got = match wait {
            Some(d) => rx.recv_timeout(d),
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        wakeups.fetch_add(1, Ordering::Relaxed);
        TOTAL_WAKEUPS.fetch_add(1, Ordering::Relaxed);
        let now = (cfg.clock)();
        let mut changed_status = false;
        match got {
            Ok(Msg::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                if reconnect.is_some_and(|(at, _)| Instant::now() >= at) && !ensuring {
                    ensuring = true;
                    spawn_ensure(&tx);
                }
            }
            Ok(Msg::Hook(ev, gen)) => {
                // Un evento del helper reemplazado puede seguir en el canal tras la reconexión.
                // `send_hook` usa 0 para las inyecciones directas sin pool.
                if gen != 0 && !cfg.pool.is_current_hook(&cfg.distro, gen) {
                    continue;
                }
                let parsed = parse(&ev);
                book.apply_hook(&parsed, now);
                if ev.event == "PermissionRequest" {
                    book.tag_pending(&ev.session_id, ev.seq, gen);
                }
                // El adaptador tolerante usa Claude como valor por defecto. Un proveedor nuevo
                // y todavía desconocido no demuestra que estén activos los hooks de Claude.
                if parsed.agent != AgentId::Claude
                    || ev
                        .agent
                        .as_deref()
                        .is_none_or(|a| a.trim().eq_ignore_ascii_case("claude"))
                {
                    status.note_event(parsed.agent, now);
                    changed_status = true;
                }
            }
            Ok(Msg::Projects(projects, panes)) => book.set_projects_with_panes(projects, panes),
            Ok(Msg::Visible(v)) => book.set_panel_visible(v),
            Ok(Msg::Refresh) => book.request_refresh(),
            Ok(Msg::Dismiss(id)) => {
                book.dismiss(&id);
            }
            Ok(Msg::Connected { hooks, busy }) => {
                status.connect(hooks, busy, cfg.pool.connected_report(&cfg.distro).as_ref());
                reconnect = None;
                ctx_off = false; // helper nuevo: puede declarar `transcripts`
                book.on_connect();
                changed_status = true;
            }
            Ok(Msg::Ensured(r)) => {
                ensuring = false;
                match r {
                    Ok((hooks, busy)) => {
                        if !matches!(status.link, Link::Up { .. }) {
                            ctx_off = false;
                            book.on_connect();
                        }
                        status.connect(
                            hooks,
                            busy,
                            cfg.pool.connected_report(&cfg.distro).as_ref(),
                        );
                        reconnect = None;
                    }
                    Err(e) => {
                        status.disconnect(e);
                        let n = reconnect.map_or(0, |(_, n)| n);
                        reconnect = RECONNECT.get(n).map(|d| (Instant::now() + *d, n + 1));
                    }
                }
                changed_status = true;
            }
            Ok(Msg::Decide {
                session_id,
                seq,
                decision,
            }) => {
                // Solo la petición vigente de esa sesión, sin caducar, de un helper conocido y no enviada ya.
                let ok = book
                    .pending_of(&session_id)
                    .filter(|p| p.seq == seq && seq != 0 && !p.expired && p.gen != 0)
                    .map(|p| p.gen);
                if let Some(gen) = ok.filter(|_| deciding.insert(seq)) {
                    let (f, tx) = (cfg.decide.clone(), tx.clone());
                    let reason = (decision == Decision::Deny).then_some(DENY_REASON);
                    std::thread::spawn(move || {
                        let sent = matches!(f(gen, seq, decision, reason), Ok(true));
                        let _ = tx.send(Msg::Decided {
                            session_id,
                            seq,
                            sent,
                        });
                    });
                }
            }
            Ok(Msg::Decided {
                session_id,
                seq,
                sent,
            }) => {
                deciding.remove(&seq);
                if sent {
                    book.decision_applied(&session_id, seq, now);
                } else {
                    book.mark_expired(&session_id, seq); // no se envió: «responde en el terminal», nunca se decide por defecto
                }
            }
            Ok(Msg::Down) => {
                book.invalidate_pending();
                status.disconnect("el helper se desconectó".into());
                reconnect = Some((Instant::now() + RECONNECT[0], 1));
                changed_status = true;
            }
            Ok(Msg::Agents(r)) => {
                fetching = false;
                book.apply_agents(&r, now);
            }
            Ok(Msg::Fg(procs)) => {
                book.apply_fg(&procs, now);
            }
            Ok(Msg::CodexApprovals(panes)) => {
                book.set_codex_approvals(&panes, now);
            }
            Ok(Msg::CodexDone(panes)) => {
                book.set_codex_done(&panes, now);
            }
            Ok(Msg::HooksChecked(id, h)) => {
                // Si dos comprobaciones se solapan, solo la más reciente responde al diagnóstico.
                if id == check_id {
                    changed_status = status.checked(h);
                    for reply in waiting.drain(..) {
                        let _ = reply.send(status.clone());
                    }
                }
            }
            Ok(Msg::Recheck(reply)) => {
                waiting.extend(reply);
                check_id = check_id.wrapping_add(1);
                spawn_check(&tx, check_id);
            }
            Ok(Msg::Ctx(ids, r)) => {
                ctx_inflight = false;
                let items: Vec<(String, Option<CtxSample>)> = match r {
                    Ok(v) => ids
                        .into_iter()
                        .zip(v.into_iter().chain(std::iter::repeat(None)))
                        .map(|(id, c)| {
                            (
                                id,
                                c.map(|c| CtxSample {
                                    tokens: c.tokens,
                                    model: c.model,
                                    window: c.window,
                                }),
                            )
                        })
                        .collect(),
                    Err(e) => {
                        ctx_off |= e == CtxFail::Unsupported;
                        ids.into_iter().map(|id| (id, None)).collect()
                    }
                };
                book.apply_ctx(&items);
            }
        }
        // Story 151: el contexto solo se pide tras un evento (`Stop`, `SessionStart`, Panel visible): sin plazo ni sondeo.
        if ctx_off {
            let _ = book.take_ctx_requests(); // helper antiguo: nada que pedir, sin reintentos
        } else if matches!(status.link, Link::Up { .. }) && !ctx_inflight && book.ctx_wanted() {
            let reqs = book.take_ctx_requests();
            if !reqs.is_empty() {
                ctx_inflight = true;
                let (f, tx) = (cfg.ctx.clone(), tx.clone());
                std::thread::spawn(move || {
                    let (ids, paths): (Vec<String>, Vec<String>) = reqs.into_iter().unzip();
                    let r = f(&paths);
                    let _ = tx.send(Msg::Ctx(ids, r));
                });
            }
        }
        if matches!(status.link, Link::Up { .. }) && !fetching && book.reconcile_due(now) {
            fetching = true;
            let (f, tx) = (cfg.agents.clone(), tx.clone());
            std::thread::spawn(move || {
                let _ = tx.send(Msg::Agents(f()));
            });
        }
        book.tick(now);
        if changed_status && !emit(Event::Panel(status.clone())) {
            return;
        }
        if let Some(snap) = book.take_changed() {
            if !emit(Event::Sessions(snap)) {
                return;
            }
        }
    }
}

#[cfg(test)]
mod ctx_tests {
    use super::*;
    use std::cell::RefCell;

    fn tc(p: &str, t: u64) -> TranscriptCtx {
        TranscriptCtx {
            path: p.into(),
            tokens: Some(t),
            ..Default::default()
        }
    }
    fn invalid() -> TmuxFail {
        TmuxFail::Remote(Some("invalid".into()), "ruta".into())
    }
    fn ps(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn lote_correcto_una_sola_peticion() {
        let n = RefCell::new(0);
        let r = ctx_fetch(&ps(&["/a", "/b"]), &|p| {
            *n.borrow_mut() += 1;
            Ok(p.iter().map(|x| tc(x, 1)).collect())
        })
        .unwrap();
        assert_eq!(*n.borrow(), 1);
        assert_eq!(r[1].as_ref().unwrap().path, "/b");
    }

    #[test]
    fn h2_una_ruta_mala_no_invalida_a_las_demas() {
        let r = ctx_fetch(&ps(&["/a", "/mala", "/c"]), &|p| {
            if p.iter().any(|x| x == "/mala") {
                Err(invalid())
            } else {
                Ok(p.iter().map(|x| tc(x, 5)).collect())
            }
        })
        .unwrap();
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].as_ref().unwrap().tokens, Some(5));
        assert!(r[1].is_none());
        assert_eq!(r[2].as_ref().unwrap().tokens, Some(5));
    }

    #[test]
    fn una_sola_ruta_invalida_es_n_d_sin_reintento() {
        let n = RefCell::new(0);
        let r = ctx_fetch(&ps(&["/mala"]), &|_| {
            *n.borrow_mut() += 1;
            Err(invalid())
        })
        .unwrap();
        assert_eq!((*n.borrow(), r), (1, vec![None]));
    }

    #[test]
    fn helper_antiguo_es_unsupported_y_otros_fallos_son_failed() {
        let old = ctx_fetch(&ps(&["/a"]), &|_| Err(TmuxFail::Old("x".into())));
        assert_eq!(old.unwrap_err(), CtxFail::Unsupported);
        let down = ctx_fetch(&ps(&["/a"]), &|_| Err(TmuxFail::Down("x".into())));
        assert_eq!(down.unwrap_err(), CtxFail::Failed);
        let short = ctx_fetch(&ps(&["/a", "/b"]), &|_| Ok(vec![tc("/a", 1)]));
        assert_eq!(short.unwrap_err(), CtxFail::Failed);
    }
}
