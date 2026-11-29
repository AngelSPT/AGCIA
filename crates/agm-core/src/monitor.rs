//! Story 27: git (FR-11) y agentes de Claude (base de la reconciliación de FR-12) hacia el modelo de la story 28.
//! - [`GitMonitor`]: consulta al abrir la pestaña y, tras los eventos del sistema de ficheros, con debounce de
//!   [`DEBOUNCE`] (ráfagas de `FsEvent` = UNA consulta). Carpetas WSL: `GitStatus` al helper; carpetas Windows: `git`
//!   local si existe, si no «n/d» (S36, `GitState::Unavailable`).
//! - [`fetch_agents`]: `AgentsList` al helper y parseo tolerante con `claude::parse_agents`.
//!
//! La UI no interviene: recibe [`Event`] por canal (el core nunca llama a GPUI).
use crate::claude::{parse_agents, AgentSession, GitState};
use crate::diag::LockOk;
use crate::tree::{HelperPool, Root};
use agm_git::GitFail;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Silencio que se espera tras el último evento antes de consultar git.
pub const DEBOUNCE: Duration = Duration::from_millis(500);
/// Tope de espera si los eventos no paran (un `cargo build` continuo no deja git sin refrescar indefinidamente).
pub const MAX_WAIT: Duration = Duration::from_secs(3);
/// Espera antes de repetir una consulta que falló por algo pasajero (git ocupado o colgado; QA 27, obs. 5).
pub const RETRY_AFTER: Duration = Duration::from_secs(2);
/// Reintentos seguidos como máximo: «n/d» definitivo hasta el siguiente evento.
pub const MAX_RETRIES: u32 = 2;

/// Eventos core -> UI/modelo de esta story.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Estado de git de `root`; solo se emite cuando cambia respecto al anterior.
    Git { root: String, state: GitState },
    /// `PROJECT-STATE.md` de `root` (story 32): `None` = sin archivo o formato no reconocido (sin insignia). Solo se
    /// emite cuando cambia respecto a lo anterior; un proyecto que nunca tuvo `agf` no emite nada.
    Agf {
        root: String,
        state: Option<crate::agf::AgfState>,
    },
    /// Resultado de `claude agents --json`; `Err` = degradación (comando ausente, helper antiguo…), sin error visible.
    Agents(Result<Vec<AgentSession>, String>),
    /// Estado del panel (story 28): instantánea incremental de `panel::SessionBook::take_changed`; la UI no interpreta hooks.
    Sessions(crate::panel::Snapshot),
    /// Estado del enlace con el helper y de los hooks (story 29, `panel_driver`): cambia pocas veces.
    Panel(crate::panel_driver::PanelStatus),
}

pub type Query = dyn Fn() -> GitState + Send + Sync;

enum Cmd {
    Touch,
    Stop,
}

/// Monitor de git de una carpeta. Al soltarlo se detiene el hilo.
pub struct GitMonitor {
    tx: Sender<Cmd>,
}

impl GitMonitor {
    /// Monitor con una consulta arbitraria (tests). Consulta una vez al arrancar.
    pub fn spawn_with(
        root: String,
        query: Arc<Query>,
        sink: Sender<Event>,
        notify: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let (tx, rx) = channel::<Cmd>();
        std::thread::spawn(move || {
            let mut last: Option<GitState> = None;
            let run = |last: &mut Option<GitState>| -> bool {
                let state = query();
                if last.as_ref() == Some(&state) {
                    return true;
                }
                *last = Some(state.clone());
                let ok = sink
                    .send(Event::Git {
                        root: root.clone(),
                        state,
                    })
                    .is_ok();
                if ok {
                    notify();
                }
                ok
            };
            if !run(&mut last) {
                return;
            }
            let mut retries = 0u32;
            loop {
                // Con la última consulta fallida por algo pasajero, el reposo tiene tope: se reintenta solo (sin que
                // llegue un evento) hasta `MAX_RETRIES` veces.
                let wait = match &last {
                    Some(st) if transient(st) && retries < MAX_RETRIES => Some(RETRY_AFTER),
                    _ => None,
                };
                let got = match wait {
                    Some(d) => rx.recv_timeout(d),
                    None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                };
                match got {
                    Ok(Cmd::Touch) => retries = 0,
                    Ok(Cmd::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                    Err(RecvTimeoutError::Timeout) => {
                        retries += 1;
                        if !run(&mut last) {
                            return;
                        }
                        continue;
                    }
                }
                // Debounce con cola: espera a que cesen los eventos (o `MAX_WAIT` desde el primero).
                let (first, mut quiet) = (Instant::now(), Instant::now());
                loop {
                    let due = (quiet + DEBOUNCE).min(first + MAX_WAIT);
                    match rx.recv_timeout(due.saturating_duration_since(Instant::now())) {
                        Ok(Cmd::Touch) => quiet = Instant::now(),
                        Ok(Cmd::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                        Err(RecvTimeoutError::Timeout) => break,
                    }
                }
                if !run(&mut last) {
                    return;
                }
            }
        });
        Self { tx }
    }

    /// Monitor de la carpeta `root` de una pestaña: WSL por el helper compartido, Windows con `git` local.
    pub fn spawn(
        root: &Root,
        pool: Arc<HelperPool>,
        sink: Sender<Event>,
        notify: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let (label, query): (String, Arc<Query>) = match root.clone() {
            Root::Wsl { distro, path } => {
                let p = path.clone();
                (
                    path,
                    Arc::new(move || git_state(pool.git_status(&distro, &p))),
                )
            }
            Root::Local { path } => {
                let p = path.clone();
                (
                    path,
                    Arc::new(move || git_state(agm_git::status(std::path::Path::new(&p)))),
                )
            }
        };
        Self::spawn_with(label, query, sink, notify)
    }

    /// Avisa de un cambio en el sistema de ficheros (barato; se puede llamar por cada `FsEvent`).
    pub fn touch(&self) {
        let _ = self.tx.send(Cmd::Touch);
    }

    /// Cierre que pasar a `tree::spawn_tree_with(.., on_fs)`: cada evento de ficheros llama a [`GitMonitor::touch`].
    pub fn toucher(&self) -> Arc<dyn Fn() + Send + Sync> {
        let tx = std::sync::Mutex::new(self.tx.clone());
        Arc::new(move || {
            let _ = tx.lock_ok().send(Cmd::Touch);
        })
    }
}

impl Drop for GitMonitor {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Stop);
    }
}

/// Prefijo del texto de `Unavailable` cuando el fallo puede ser pasajero (git ocupado, colgado o helper caído):
/// el monitor reintenta. «git no está instalado» y los fallos permanentes no lo llevan.
const TRANSIENT: &str = "pasajero: ";

fn transient(s: &GitState) -> bool {
    matches!(s, GitState::Unavailable(m) if m.starts_with(TRANSIENT))
}

/// `norepo` = «sin git»; cualquier otro fallo = no disponible («n/d»).
pub fn git_state(r: Result<agm_proto::GitInfo, GitFail>) -> GitState {
    match r {
        Ok(i) => GitState::Repo(i),
        Err(GitFail::NoRepo) => GitState::NoRepo,
        Err(e @ (GitFail::Timeout | GitFail::Failed(_))) => {
            GitState::Unavailable(format!("{TRANSIENT}{}", e.message()))
        }
        Err(e) => GitState::Unavailable(e.message()),
    }
}

/// Estado de git de una carpeta de Windows con `git` local (lectura puntual; story 29).
pub fn local_git_state(path: &str) -> GitState {
    git_state(agm_git::status(std::path::Path::new(path)))
}

/// `AgentsList` al helper de `distro` y parseo tolerante. Bloqueante (hasta ~15 s): llamar desde un hilo de fondo.
/// Cualquier fallo es `Event::Agents(Err(..))`: la reconciliación se omite y se degrada a lo que dicen los hooks.
pub fn fetch_agents(pool: &HelperPool, distro: &str) -> Event {
    Event::Agents(pool.agents_list(distro).and_then(|raw| parse_agents(&raw)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn counting() -> (Arc<AtomicUsize>, Arc<Query>) {
        let n = Arc::new(AtomicUsize::new(0));
        let n2 = n.clone();
        // cada consulta devuelve un estado distinto para que cada una emita un evento
        (
            n,
            Arc::new(move || {
                GitState::Unavailable(format!("q{}", n2.fetch_add(1, Ordering::SeqCst)))
            }),
        )
    }

    #[test]
    fn diez_eventos_en_500_ms_son_una_sola_consulta() {
        let (n, q) = counting();
        let (tx, rx) = channel();
        let m = GitMonitor::spawn_with("/r".into(), q, tx, Arc::new(|| {}));
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            Event::Git { .. }
        ));
        assert_eq!(
            n.load(Ordering::SeqCst),
            1,
            "una consulta al abrir la pestaña"
        );
        let t = Instant::now();
        for _ in 0..10 {
            m.touch();
            std::thread::sleep(Duration::from_millis(45));
        }
        assert!(t.elapsed() < Duration::from_millis(500));
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(3)).unwrap(),
            Event::Git { .. }
        ));
        std::thread::sleep(Duration::from_millis(1200)); // sin consultas rezagadas
        assert_eq!(
            n.load(Ordering::SeqCst),
            2,
            "10 FsEvent = 1 consulta (+ la inicial)"
        );
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn la_consulta_espera_al_silencio_y_no_antes() {
        let (n, q) = counting();
        let (tx, rx) = channel();
        let m = GitMonitor::spawn_with("/r".into(), q, tx, Arc::new(|| {}));
        rx.recv_timeout(Duration::from_secs(2)).unwrap();
        m.touch();
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(
            n.load(Ordering::SeqCst),
            1,
            "aún dentro de la ventana de 500 ms"
        );
        rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(n.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn eventos_continuos_no_dejan_a_git_sin_refrescar() {
        let (n, q) = counting();
        let (tx, rx) = channel();
        let m = GitMonitor::spawn_with("/r".into(), q, tx, Arc::new(|| {}));
        rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let t = Instant::now();
        while t.elapsed() < MAX_WAIT + Duration::from_millis(600) {
            m.touch();
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(
            n.load(Ordering::SeqCst) >= 2,
            "MAX_WAIT fuerza una consulta"
        );
    }

    #[test]
    fn solo_se_emite_si_cambia_el_estado() {
        let n = Arc::new(AtomicUsize::new(0));
        let n2 = n.clone();
        let (tx, rx) = channel();
        let m = GitMonitor::spawn_with(
            "/r".into(),
            Arc::new(move || {
                n2.fetch_add(1, Ordering::SeqCst);
                GitState::NoRepo
            }),
            tx,
            Arc::new(|| {}),
        );
        rx.recv_timeout(Duration::from_secs(2)).unwrap();
        m.touch();
        std::thread::sleep(Duration::from_millis(900));
        assert_eq!(n.load(Ordering::SeqCst), 2);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn git_ausente_es_nd_y_norepo_es_sin_git() {
        assert_eq!(git_state(Err(GitFail::NoRepo)), GitState::NoRepo);
        assert!(matches!(
            git_state(Err(GitFail::NoGit)),
            GitState::Unavailable(_)
        ));
        assert!(matches!(
            git_state(Err(GitFail::Timeout)),
            GitState::Unavailable(_)
        ));
    }

    #[test]
    fn carpeta_local_sin_git_ni_repo() {
        let d = tempfile::tempdir().unwrap();
        let st = git_state(agm_git::status(d.path()));
        assert!(
            matches!(st, GitState::NoRepo | GitState::Unavailable(_)),
            "{st:?}"
        );
    }

    #[test]
    fn fallo_pasajero_se_reintenta_solo_y_git_ausente_no() {
        assert!(transient(&git_state(Err(GitFail::Timeout))));
        assert!(!transient(&git_state(Err(GitFail::NoGit))));
        assert!(!transient(&GitState::NoRepo));
        // Dos consultas fallidas seguidas y luego éxito: el monitor reintenta sin que llegue ningún evento.
        let n = Arc::new(AtomicUsize::new(0));
        let n2 = n.clone();
        let (tx, rx) = channel();
        let _m = GitMonitor::spawn_with(
            "/r".into(),
            Arc::new(move || {
                if n2.fetch_add(1, Ordering::SeqCst) < 1 {
                    git_state(Err(GitFail::Timeout))
                } else {
                    GitState::NoRepo
                }
            }),
            tx,
            Arc::new(|| {}),
        );
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(1)).unwrap(),
            Event::Git {
                state: GitState::Unavailable(_),
                ..
            }
        ));
        let t = Instant::now();
        assert!(matches!(
            rx.recv_timeout(RETRY_AFTER + Duration::from_secs(2))
                .unwrap(),
            Event::Git {
                state: GitState::NoRepo,
                ..
            }
        ));
        assert!(t.elapsed() >= RETRY_AFTER - Duration::from_millis(100));
        // Un fallo permanente (git ausente) no genera reintentos.
        let m = Arc::new(AtomicUsize::new(0));
        let m2 = m.clone();
        let (tx, _rx) = channel();
        let _g = GitMonitor::spawn_with(
            "/r".into(),
            Arc::new(move || {
                m2.fetch_add(1, Ordering::SeqCst);
                git_state(Err(GitFail::NoGit))
            }),
            tx,
            Arc::new(|| {}),
        );
        std::thread::sleep(RETRY_AFTER + Duration::from_millis(800));
        assert_eq!(m.load(Ordering::SeqCst), 1);
    }
}
