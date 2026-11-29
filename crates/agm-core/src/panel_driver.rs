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
use crate::claude::{parse, AgentSession};
use crate::diag::LockOk;
use crate::monitor::{fetch_agents, Event};
use crate::panel::{ProjectRoot, SessionBook};
use crate::tree::{HelperPool, PoolHook};
pub use agm_proto::Decision;
use agm_proto::HookEvent;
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

/// ¿Están instalados los hooks de AGCIA en `~/.claude/settings.json` de la distro?
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HooksState {
    /// Aún no se comprobó (o la comprobación falló).
    Unknown,
    Installed,
    /// Falta la marca `agm-managed`: el panel ofrece `agm-helper install-hooks`.
    Missing,
}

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
    pub hooks: HooksState,
}

/// Entrega de una decisión de permiso al helper `(gen, seq, decisión, motivo)`; `Ok(true)` = la trama salió.
pub type DecideFn =
    Arc<dyn Fn(usize, u64, Decision, Option<&str>) -> Result<bool, String> + Send + Sync>;

/// Cómo obtiene el driver lo que no es el modelo (sustituible en pruebas).
pub struct DriverConfig {
    pub pool: Arc<HelperPool>,
    pub distro: String,
    /// Reloj en ms de época.
    pub clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    /// `claude agents --json` (bloqueante; corre en un hilo de trabajo).
    pub agents: Arc<dyn Fn() -> Result<Vec<AgentSession>, String> + Send + Sync>,
    /// Comprobación de hooks instalados (bloqueante; hilo de trabajo; una vez al conectar y a petición).
    pub check_hooks: Arc<dyn Fn() -> HooksState + Send + Sync>,
    /// Entrega una decisión de permiso al helper `(gen, seq, decisión, motivo)` (story 30; bloqueante: corre en un hilo de trabajo).
    /// `Ok(true)` = la trama salió; todo lo demás = no se envió nada.
    pub decide: DecideFn,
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
        }
    }
}

/// Comprueba por `wsl.exe` si `settings.json` lleva la marca `agm-managed` (que pone `install-hooks`). Una consulta puntual,
/// con tope de 8 s. Solo con `test-hooks`, `AGM_HOOKS_SETTINGS=<ruta Linux>` apunta a otro fichero (verificación aislada).
pub fn check_hooks_installed(distro: &str) -> HooksState {
    #[cfg_attr(not(feature = "test-hooks"), allow(unused_mut))]
    let mut argv: Vec<String> = [
        "sh",
        "-c",
        "grep -qs agm-managed \"${1:-$HOME/.claude/settings.json}\" && echo si || echo no",
        "sh",
    ]
    .map(String::from)
    .to_vec();
    #[cfg(feature = "test-hooks")]
    if let Ok(p) = std::env::var("AGM_HOOKS_SETTINGS") {
        if p.starts_with('/')
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c))
        {
            argv.push(p);
        }
    }
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    let mut cmd = crate::wsl::exec_command(distro, &refs);
    cmd.stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .stdin(std::process::Stdio::null());
    let Ok(mut c) = cmd.spawn() else {
        return HooksState::Unknown;
    };
    let t0 = Instant::now();
    loop {
        match c.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if t0.elapsed() < Duration::from_secs(8) => {
                std::thread::sleep(Duration::from_millis(20))
            }
            _ => {
                let _ = c.kill();
                let _ = c.wait();
                return HooksState::Unknown;
            }
        }
    }
    let mut out = String::new();
    if let Some(mut o) = c.stdout.take() {
        use std::io::Read;
        let _ = o.read_to_string(&mut out);
    }
    match out.trim() {
        "si" => HooksState::Installed,
        "no" => HooksState::Missing,
        _ => HooksState::Unknown,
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
    HooksChecked(HooksState),
    Projects(Vec<ProjectRoot>),
    Recheck,
    /// Story 45: «Descartar» una fila (acción local; no toca la sesión de `claude`).
    Dismiss(String),
    Visible(bool),
    Refresh,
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
                PoolHook::Event(e, gen) => Msg::Hook(Box::new(e), gen),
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
        let _ = self.tx.send(Msg::Projects(projects));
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

    /// Vuelve a comprobar si los hooks están instalados (tras ejecutar `install-hooks`).
    pub fn recheck_hooks(&self) {
        let _ = self.tx.send(Msg::Recheck);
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
    };
    let (mut fetching, mut ensuring, mut hook_seen) = (false, true, false);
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
    let spawn_check = |tx: &Sender<Msg>| {
        let (f, tx) = (cfg.check_hooks.clone(), tx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::HooksChecked(f()));
        });
    };
    spawn_ensure(&tx);
    spawn_check(&tx);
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
                let parsed = parse(&ev);
                book.apply_hook(&parsed, now);
                if ev.event == "PermissionRequest" {
                    book.tag_pending(&ev.session_id, ev.seq, gen);
                }
                hook_seen = true;
                if status.hooks != HooksState::Installed {
                    status.hooks = HooksState::Installed; // si llegan hooks, están instalados
                    changed_status = true;
                }
            }
            Ok(Msg::Projects(p)) => book.set_projects(p),
            Ok(Msg::Visible(v)) => book.set_panel_visible(v),
            Ok(Msg::Refresh) => book.request_refresh(),
            Ok(Msg::Dismiss(id)) => {
                book.dismiss(&id);
            }
            Ok(Msg::Connected { hooks, busy }) => {
                status.link = Link::Up { hooks, busy };
                reconnect = None;
                book.on_connect();
                changed_status = true;
            }
            Ok(Msg::Ensured(r)) => {
                ensuring = false;
                match r {
                    Ok((hooks, busy)) => {
                        if !matches!(status.link, Link::Up { .. }) {
                            book.on_connect();
                        }
                        status.link = Link::Up { hooks, busy };
                        reconnect = None;
                    }
                    Err(e) => {
                        status.link = Link::Down(e);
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
                status.link = Link::Down("el helper se desconectó".into());
                reconnect = Some((Instant::now() + RECONNECT[0], 1));
                changed_status = true;
            }
            Ok(Msg::Agents(r)) => {
                fetching = false;
                book.apply_agents(&r, now);
            }
            Ok(Msg::HooksChecked(h)) => {
                let h = if hook_seen { HooksState::Installed } else { h };
                if h != HooksState::Unknown && status.hooks != h {
                    status.hooks = h;
                    changed_status = true;
                }
            }
            Ok(Msg::Recheck) => spawn_check(&tx),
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
