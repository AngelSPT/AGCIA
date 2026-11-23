//! Story 29: el driver del panel con el helper REAL aislado (`XDG_RUNTIME_DIR` propio: nunca toca el `hook.sock` del usuario).
//! `permission_request` -> `Event::Sessions` en < 1 s, reconexión, y NFR-6 (sin vueltas del hilo en reposo).
use agm_core::claude::{AgentSession, AgentState};
use agm_core::helper_client::HelperClient;
use agm_core::monitor::Event;
use agm_core::panel::{ProjectRoot, SessionState, Snapshot};
use agm_core::panel_driver::{DriverConfig, HooksState, Link, PanelDriver};
use agm_core::tree::HelperPool;
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn helper_bin() -> String {
    let bin = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/debug/agm-helper");
    if !std::path::Path::new(bin).exists() {
        let st = std::process::Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into())).args(["build", "-p", "agm-helper"]).current_dir(env!("CARGO_MANIFEST_DIR")).status();
        assert!(st.is_ok_and(|s| s.success()), "no se pudo compilar agm-helper");
    }
    bin.to_string()
}

struct Rig {
    xdg: std::path::PathBuf,
    bin: String,
    driver: PanelDriver,
    rx: Receiver<Event>,
    agents_calls: Arc<AtomicUsize>,
    agents: Arc<Mutex<Vec<AgentSession>>>,
}

fn rig(tag: &str, hooks: HooksState) -> Rig {
    let bin = helper_bin();
    let xdg = std::env::temp_dir().join(format!("agm-drv-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&xdg).unwrap();
    let (x, b) = (xdg.to_str().unwrap().to_string(), bin.clone());
    let pool = HelperPool::with_spawner(Box::new(move |_| HelperClient::spawn_with("env", &[&format!("XDG_RUNTIME_DIR={x}"), "AGM_NO_CLAUDE_VERSION=1", &b, "--stdio"], "t")));
    let agents_calls = Arc::new(AtomicUsize::new(0));
    let agents: Arc<Mutex<Vec<AgentSession>>> = Arc::new(Mutex::new(vec![]));
    let (c2, a2) = (agents_calls.clone(), agents.clone());
    let cfg = DriverConfig {
        pool,
        distro: "x".into(),
        clock: Arc::new(agm_core::clock::now_ms),
        agents: Arc::new(move || {
            c2.fetch_add(1, Ordering::SeqCst);
            Ok(a2.lock().unwrap().clone())
        }),
        check_hooks: Arc::new(move || hooks),
    };
    let (tx, rx) = channel();
    let driver = PanelDriver::spawn(cfg, tx, Arc::new(|| {}));
    Rig { xdg, bin, driver, rx, agents_calls, agents }
}

impl Rig {
    fn until<T>(&self, secs: u64, mut f: impl FnMut(&Event) -> Option<T>) -> T {
        let end = Instant::now() + Duration::from_secs(secs);
        loop {
            match self.rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(e) => {
                    if let Some(v) = f(&e) {
                        return v;
                    }
                }
                Err(_) => panic!("tiempo agotado esperando el evento"),
            }
        }
    }
    fn up(&self) {
        self.until(10, |e| matches!(e, Event::Panel(s) if matches!(s.link, Link::Up { hooks: true, .. }))
            .then_some(()));
    }
    /// Lanza `agm-helper hook <evento>` con el fixture (sesión y cwd forzados) y devuelve el proceso.
    fn hook(&self, event: &str, fixture: &str, sid: &str, cwd: &str) -> std::process::Child {
        let mut raw: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(format!("{}/tests/fixtures/hooks/{fixture}.json", env!("CARGO_MANIFEST_DIR"))).unwrap()).unwrap();
        raw["session_id"] = sid.into();
        raw["cwd"] = cwd.into();
        let mut c = std::process::Command::new(&self.bin).args(["hook", event]).env("XDG_RUNTIME_DIR", &self.xdg).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
        c.stdin.take().unwrap().write_all(raw.to_string().as_bytes()).unwrap();
        c
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.xdg);
    }
}

fn first_state(s: &Snapshot) -> Option<SessionState> {
    s.projects.first().and_then(|p| p.state)
}

#[test]
#[ignore = "requiere target/debug/agm-helper (Linux/WSL): scripts/check.sh usa --include-ignored"]
fn permission_request_llega_a_la_tarjeta_en_menos_de_1s_por_el_driver() {
    let r = rig("perm", HooksState::Missing);
    r.driver.set_projects(vec![ProjectRoot { id: "p".into(), path: "/tmp/spike18/proj".into() }]);
    // estado inicial: enlace arriba y hooks marcados como NO instalados hasta que llega uno
    let (mut up, mut missing) = (false, false);
    r.until(10, |e| {
        if let Event::Panel(s) = e {
            up |= matches!(s.link, Link::Up { hooks: true, .. });
            missing |= s.hooks == HooksState::Missing;
        }
        (up && missing).then_some(())
    });
    let t0 = Instant::now();
    let mut hook = r.hook("PermissionRequest", "PermissionRequest.bash", "s1", "/tmp/spike18/proj");
    let mut installed = false;
    let snap = r.until(5, |e| match e {
        Event::Panel(s) => {
            installed |= s.hooks == HooksState::Installed;
            None
        }
        Event::Sessions(s) if first_state(s) == Some(SessionState::WaitingPermission) => Some(s.clone()),
        _ => None,
    });
    let dt = t0.elapsed();
    eprintln!("LATENCIA permiso (spawn del hook + helper + pool + driver) = {dt:?}");
    assert!(dt < Duration::from_secs(1), "{dt:?}");
    assert_eq!(snap.projects[0].sessions[0].pending.as_ref().unwrap().tool, "Bash");
    assert_eq!(snap.live_count(), 1);
    // llegar un hook prueba que están instalados (el aviso puede haber salido ya junto al snapshot)
    while let Ok(e) = r.rx.recv_timeout(Duration::from_millis(300)) {
        installed |= matches!(e, Event::Panel(s) if s.hooks == HooksState::Installed);
    }
    assert!(installed);
    let _ = hook.kill();
    let _ = hook.wait();
}

#[test]
#[ignore = "requiere target/debug/agm-helper (Linux/WSL): scripts/check.sh usa --include-ignored"]
fn ciclo_completo_sesion_externa_y_fin() {
    let r = rig("ciclo", HooksState::Installed);
    r.driver.set_projects(vec![ProjectRoot { id: "p".into(), path: "/tmp/spike18/proj".into() }]);
    r.up();
    for (ev, fx) in [("UserPromptSubmit", "UserPromptSubmit"), ("Stop", "Stop")] {
        r.hook(ev, fx, "s1", "/tmp/spike18/proj").wait().unwrap();
    }
    r.hook("UserPromptSubmit", "UserPromptSubmit", "s2", "/tmp/otra/carpeta").wait().unwrap();
    let snap = r.until(5, |e| match e {
        Event::Sessions(s) if first_state(s) == Some(SessionState::Done) && s.external.len() == 1 => Some(s.clone()),
        _ => None,
    });
    assert_eq!(snap.external[0].state, SessionState::Working);
    assert_eq!(snap.live_count(), 2);
    r.hook("SessionEnd", "SessionEnd", "s1", "/tmp/spike18/proj").wait().unwrap();
    let snap = r.until(5, |e| match e {
        Event::Sessions(s) if s.live_count() == 1 => Some(s.clone()),
        _ => None,
    });
    assert_eq!(snap.count(SessionState::Ended), 0, "Ended no cuenta en los recuentos");
}

/// NFR-6: sin sesiones el hilo del driver no da ninguna vuelta; con sesiones solo las de la reconciliación (30 s / 10 s).
#[test]
#[ignore = "requiere target/debug/agm-helper (Linux/WSL): scripts/check.sh usa --include-ignored"]
fn en_reposo_el_driver_no_da_vueltas() {
    let r = rig("idle", HooksState::Installed);
    r.up();
    std::thread::sleep(Duration::from_millis(800)); // asienta conexión + primera reconciliación (con 0 sesiones)
    let (w0, c0) = (r.driver.wakeups(), r.agents_calls.load(Ordering::SeqCst));
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(r.driver.wakeups(), w0, "sin sesiones el hilo duerme en recv(): 0 vueltas");
    assert_eq!(r.agents_calls.load(Ordering::SeqCst), c0, "y no reconcilia");
    // con una sesión en reposo: el siguiente plazo es a 30 s, no hay vueltas intermedias
    r.hook("SessionStart", "SessionStart", "s1", "/tmp/x").wait().unwrap();
    r.hook("Stop", "Stop", "s1", "/tmp/x").wait().unwrap();
    std::thread::sleep(Duration::from_millis(800));
    let (w1, c1) = (r.driver.wakeups(), r.agents_calls.load(Ordering::SeqCst));
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(r.driver.wakeups(), w1, "con una sesión en reposo no hay vueltas hasta la próxima reconciliación (30 s)");
    assert_eq!(r.agents_calls.load(Ordering::SeqCst), c1);
    let _ = r.agents.lock().unwrap().len();
    let _ = AgentState::Idle;
}

/// S51: consultas al listado solo al conectar, al mostrar el Panel y con «Actualizar»; con el Panel oculto y una sesión trabajando,
/// cero consultas y cero vueltas.
#[test]
#[ignore = "requiere target/debug/agm-helper (Linux/WSL): scripts/check.sh usa --include-ignored"]
fn politica_por_eventos_consultas_solo_en_conexion_panel_y_actualizar() {
    let r = rig("s51", HooksState::Installed);
    r.up();
    std::thread::sleep(Duration::from_millis(800));
    let c_conn = r.agents_calls.load(Ordering::SeqCst);
    assert_eq!(c_conn, 1, "una consulta al conectar");
    // sesión trabajando con el Panel OCULTO: ni consultas ni vueltas
    r.hook("UserPromptSubmit", "UserPromptSubmit", "s1", "/tmp/x").wait().unwrap();
    std::thread::sleep(Duration::from_millis(600));
    let w = r.driver.wakeups();
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!((r.driver.wakeups(), r.agents_calls.load(Ordering::SeqCst)), (w, c_conn));
    // mostrar el Panel: una consulta inmediata
    r.driver.set_panel_visible(true);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(r.agents_calls.load(Ordering::SeqCst), c_conn + 1);
    // «Actualizar»: otra
    r.driver.refresh();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(r.agents_calls.load(Ordering::SeqCst), c_conn + 2);
    // ocultar: vuelve el silencio
    r.driver.set_panel_visible(false);
    std::thread::sleep(Duration::from_millis(300));
    let w = r.driver.wakeups();
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(r.driver.wakeups(), w);
}
