//! Story 29: el driver del panel con el helper REAL aislado (`XDG_RUNTIME_DIR` propio: nunca toca el `hook.sock` del usuario).
//! `permission_request` -> `Event::Sessions` en < 1 s, reconexión, y NFR-6 (sin vueltas del hilo en reposo).
use agm_core::claude::{AgentId, AgentSession, AgentState};
use agm_core::helper_client::HelperClient;
use agm_core::monitor::Event;
use agm_core::panel::{ProjectRoot, SessionState, Snapshot};
use agm_core::panel_driver::{AgentHooks, DriverConfig, HooksState, Link, PanelDriver};
use agm_core::tree::HelperPool;
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn helper_bin() -> String {
    let bin = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/debug/agm-helper");
    if !std::path::Path::new(bin).exists() {
        let st =
            std::process::Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
                .args(["build", "-p", "agm-helper"])
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .status();
        assert!(
            st.is_ok_and(|s| s.success()),
            "no se pudo compilar agm-helper"
        );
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
    /// Adelanto del reloj del driver (ms): simula el paso del tiempo (caducidad de 55 s) sin esperarlo.
    skew: Arc<std::sync::atomic::AtomicU64>,
}

fn rig(tag: &str, hooks: HooksState) -> Rig {
    rig_ctx(tag, hooks, false).0
}

/// `real_ctx`: el `ctx` del driver va al helper real (HOME temporal propio: `<xdg>/home`); si no, `Unsupported`. Devuelve también
/// el contador de peticiones `ctx` que llegan al cierre.
fn rig_ctx(tag: &str, hooks: HooksState, real_ctx: bool) -> (Rig, Arc<AtomicUsize>) {
    let bin = helper_bin();
    let xdg = std::env::temp_dir().join(format!("agm-drv-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&xdg).unwrap();
    let (x, b) = (xdg.to_str().unwrap().to_string(), bin.clone());
    let home = xdg.join("home");
    std::fs::create_dir_all(home.join(".claude/projects")).unwrap();
    let h = home.to_str().unwrap().to_string();
    let pool = HelperPool::with_spawner(Box::new(move |_| {
        HelperClient::spawn_with(
            "env",
            &[
                &format!("XDG_RUNTIME_DIR={x}"),
                &format!("HOME={h}"),
                "AGM_NO_CLAUDE_VERSION=1",
                &b,
                "--stdio",
            ],
            "t",
        )
    }));
    let agents_calls = Arc::new(AtomicUsize::new(0));
    let agents: Arc<Mutex<Vec<AgentSession>>> = Arc::new(Mutex::new(vec![]));
    let (c2, a2) = (agents_calls.clone(), agents.clone());
    let skew = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let (sk, pool2, pool3) = (skew.clone(), pool.clone(), pool.clone());
    let ctx_calls = Arc::new(AtomicUsize::new(0));
    let cc = ctx_calls.clone();
    let ctx: agm_core::panel_driver::CtxFn = if real_ctx {
        Arc::new(move |paths| {
            cc.fetch_add(1, Ordering::SeqCst);
            agm_core::panel_driver::ctx_fetch(paths, &|ps| pool3.transcript_ctx("x", ps))
        })
    } else {
        Arc::new(|_| Err(agm_core::panel_driver::CtxFail::Unsupported))
    };
    let cfg = DriverConfig {
        pool,
        distro: "x".into(),
        clock: Arc::new(move || agm_core::clock::now_ms() + sk.load(Ordering::SeqCst)),
        agents: Arc::new(move || {
            c2.fetch_add(1, Ordering::SeqCst);
            Ok(a2.lock().unwrap().clone())
        }),
        check_hooks: Arc::new(move || {
            AgentHooks::from_config([
                (AgentId::Claude, hooks),
                (AgentId::Antigravity, HooksState::Missing),
                (AgentId::Codex, HooksState::Missing),
                (AgentId::Gemini, HooksState::Missing),
                (AgentId::OpenCode, HooksState::Missing),
            ])
        }),
        decide: Arc::new(move |gen, seq, d, why| pool2.decide("x", gen, seq, d, why)),
        ctx,
    };
    let (tx, rx) = channel();
    let driver = PanelDriver::spawn(cfg, tx, Arc::new(|| {}));
    (
        Rig {
            xdg,
            bin,
            driver,
            rx,
            agents_calls,
            agents,
            skew,
        },
        ctx_calls,
    )
}

impl Rig {
    fn until<T>(&self, secs: u64, mut f: impl FnMut(&Event) -> Option<T>) -> T {
        let end = Instant::now() + Duration::from_secs(secs);
        loop {
            match self
                .rx
                .recv_timeout(end.saturating_duration_since(Instant::now()))
            {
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
        self.until(10, |e| {
            matches!(e, Event::Panel(s) if matches!(s.link, Link::Up { hooks: true, .. }))
                .then_some(())
        });
    }
    /// Lanza `agm-helper hook <evento>` con el fixture (sesión y cwd forzados) y devuelve el proceso.
    fn hook(&self, event: &str, fixture: &str, sid: &str, cwd: &str) -> std::process::Child {
        let mut raw: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(format!(
                "{}/tests/fixtures/hooks/{fixture}.json",
                env!("CARGO_MANIFEST_DIR")
            ))
            .unwrap(),
        )
        .unwrap();
        raw["session_id"] = sid.into();
        raw["cwd"] = cwd.into();
        let mut c = std::process::Command::new(&self.bin)
            .args(["hook", event])
            .env("XDG_RUNTIME_DIR", &self.xdg)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        c.stdin
            .take()
            .unwrap()
            .write_all(raw.to_string().as_bytes())
            .unwrap();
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
    r.driver.set_projects(vec![ProjectRoot {
        id: "p".into(),
        path: "/tmp/spike18/proj".into(),
    }]);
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
    let mut hook = r.hook(
        "PermissionRequest",
        "PermissionRequest.bash",
        "s1",
        "/tmp/spike18/proj",
    );
    let mut installed = false;
    let snap = r.until(5, |e| match e {
        Event::Panel(s) => {
            installed |= s.hooks == HooksState::Installed;
            None
        }
        Event::Sessions(s) if first_state(s) == Some(SessionState::WaitingPermission) => {
            Some(s.clone())
        }
        _ => None,
    });
    let dt = t0.elapsed();
    eprintln!("LATENCIA permiso (spawn del hook + helper + pool + driver) = {dt:?}");
    assert!(dt < Duration::from_secs(1), "{dt:?}");
    assert_eq!(
        snap.projects[0].sessions[0].pending.as_ref().unwrap().tool,
        "Bash"
    );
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
    r.driver.set_projects(vec![ProjectRoot {
        id: "p".into(),
        path: "/tmp/spike18/proj".into(),
    }]);
    r.up();
    for (ev, fx) in [("UserPromptSubmit", "UserPromptSubmit"), ("Stop", "Stop")] {
        r.hook(ev, fx, "s1", "/tmp/spike18/proj").wait().unwrap();
    }
    r.hook(
        "UserPromptSubmit",
        "UserPromptSubmit",
        "s2",
        "/tmp/otra/carpeta",
    )
    .wait()
    .unwrap();
    let snap = r.until(5, |e| match e {
        Event::Sessions(s)
            if first_state(s) == Some(SessionState::Done) && s.external.len() == 1 =>
        {
            Some(s.clone())
        }
        _ => None,
    });
    assert_eq!(snap.external[0].state, SessionState::Working);
    assert_eq!(snap.live_count(), 2);
    r.hook("SessionEnd", "SessionEnd", "s1", "/tmp/spike18/proj")
        .wait()
        .unwrap();
    let snap = r.until(5, |e| match e {
        Event::Sessions(s) if s.live_count() == 1 => Some(s.clone()),
        _ => None,
    });
    assert_eq!(
        snap.count(SessionState::Ended),
        0,
        "Ended no cuenta en los recuentos"
    );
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
    assert_eq!(
        r.driver.wakeups(),
        w0,
        "sin sesiones el hilo duerme en recv(): 0 vueltas"
    );
    assert_eq!(r.agents_calls.load(Ordering::SeqCst), c0, "y no reconcilia");
    // con una sesión en reposo: el siguiente plazo es a 30 s, no hay vueltas intermedias
    r.hook("SessionStart", "SessionStart", "s1", "/tmp/x")
        .wait()
        .unwrap();
    r.hook("Stop", "Stop", "s1", "/tmp/x").wait().unwrap();
    std::thread::sleep(Duration::from_millis(800));
    let (w1, c1) = (r.driver.wakeups(), r.agents_calls.load(Ordering::SeqCst));
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(
        r.driver.wakeups(),
        w1,
        "con una sesión en reposo no hay vueltas hasta la próxima reconciliación (30 s)"
    );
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
    r.hook("UserPromptSubmit", "UserPromptSubmit", "s1", "/tmp/x")
        .wait()
        .unwrap();
    std::thread::sleep(Duration::from_millis(600));
    let w = r.driver.wakeups();
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(
        (r.driver.wakeups(), r.agents_calls.load(Ordering::SeqCst)),
        (w, c_conn)
    );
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

// ---- story 30: bandeja de permisos con el helper REAL aislado ----

impl Rig {
    /// Lanza un `PermissionRequest` y espera a que el modelo lo muestre; devuelve el proceso del hook y el `seq` pendiente.
    fn pedir(&self, sid: &str, fixture: &str) -> (std::process::Child, u64) {
        let hook = self.hook("PermissionRequest", fixture, sid, "/tmp/spike18/proj");
        let seq = self.until(5, |e| match e {
            Event::Sessions(s) => s
                .projects
                .first()
                .and_then(|p| p.sessions.iter().find(|x| x.session_id == sid))
                .and_then(|x| x.pending.as_ref())
                .map(|p| p.seq),
            _ => None,
        });
        (hook, seq)
    }
    /// Espera una instantánea en la que la sesión cumpla `f`.
    fn sesion(
        &self,
        sid: &str,
        f: impl Fn(&agm_core::panel::SessionView) -> bool,
    ) -> agm_core::panel::SessionView {
        self.until(5, |e| match e {
            Event::Sessions(s) => s
                .projects
                .first()
                .and_then(|p| p.sessions.iter().find(|x| x.session_id == sid && f(x)))
                .cloned(),
            _ => None,
        })
    }
    /// ¿Terminó el hook en `ms`? Si sí, su `(salida estándar, código)`.
    fn salida(child: &mut std::process::Child, ms: u64) -> Option<(String, Option<i32>)> {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            if let Some(st) = child.try_wait().unwrap() {
                let mut out = String::new();
                std::io::Read::read_to_string(child.stdout.as_mut().unwrap(), &mut out).unwrap();
                return Some((out, st.code()));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        None
    }
}

#[test]
#[ignore = "requiere target/debug/agm-helper (Linux/WSL): scripts/check.sh usa --include-ignored"]
fn permitir_y_denegar_desde_la_bandeja_llegan_al_hook_correcto() {
    let r = rig("decide", HooksState::Installed);
    r.driver.set_projects(vec![ProjectRoot {
        id: "p".into(),
        path: "/tmp/spike18/proj".into(),
    }]);
    r.up();
    // dos sesiones pidiendo permiso a la vez: cada decisión llega SOLO a su hook
    let (mut ha, sa) = r.pedir("sa", "PermissionRequest.bash");
    let (mut hb, sb) = r.pedir("sb", "PermissionRequest.write");
    assert_ne!(sa, sb);
    // `seq` de otra sesión: descartado (no responde a nadie)
    r.driver.decide("sa", sb, agm_proto::Decision::Allow);
    assert!(
        Rig::salida(&mut ha, 500).is_none() && Rig::salida(&mut hb, 100).is_none(),
        "una decisión con el seq ajeno no debe responder a nadie"
    );
    r.driver.decide("sb", sb, agm_proto::Decision::Deny);
    let (out, code) = Rig::salida(&mut hb, 3000).expect("el hook de sb debía terminar");
    let j: serde_json::Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(
        (
            code,
            j["hookSpecificOutput"]["decision"]["behavior"].as_str(),
            j["hookSpecificOutput"]["decision"]["message"].as_str()
        ),
        (
            Some(0),
            Some("deny"),
            Some(agm_core::panel_driver::DENY_REASON)
        )
    );
    assert!(
        Rig::salida(&mut ha, 200).is_none(),
        "el hook de sa sigue esperando"
    );
    // la sesión decidida vuelve a Working y sin pendiente; la otra sigue pidiendo
    let v = r.sesion("sb", |x| x.pending.is_none());
    assert_eq!(v.state, SessionState::Working);
    r.driver.decide("sa", sa, agm_proto::Decision::Allow);
    r.driver.decide("sa", sa, agm_proto::Decision::Allow); // doble clic: una sola trama
    let (out, _) = Rig::salida(&mut ha, 3000).expect("el hook de sa debía terminar");
    let j: serde_json::Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(j["hookSpecificOutput"]["decision"]["behavior"], "allow");
    assert!(j["hookSpecificOutput"]["decision"].get("message").is_none());
    assert_eq!(
        r.sesion("sa", |x| x.pending.is_none()).state,
        SessionState::Working
    );
}

#[test]
#[ignore = "requiere target/debug/agm-helper (Linux/WSL): scripts/check.sh usa --include-ignored"]
fn sin_accion_del_usuario_nunca_se_decide_y_caducada_tampoco() {
    let r = rig("nodecide", HooksState::Installed);
    r.driver.set_projects(vec![ProjectRoot {
        id: "p".into(),
        path: "/tmp/spike18/proj".into(),
    }]);
    r.up();
    let (mut h, seq) = r.pedir("s1", "PermissionRequest.bash");
    // nada decide por defecto: ni el paso del tiempo dentro de la ventana ni los eventos de otras sesiones
    r.hook(
        "UserPromptSubmit",
        "UserPromptSubmit",
        "otra",
        "/tmp/spike18/proj",
    )
    .wait()
    .unwrap();
    assert!(
        Rig::salida(&mut h, 600).is_none(),
        "el hook sigue bloqueado: nadie respondió"
    );
    // pasan 56 s (reloj simulado) y llega cualquier mensaje: la petición caduca ("responde en el terminal") y NO se decide
    r.skew.store(56_000, Ordering::SeqCst);
    r.hook(
        "UserPromptSubmit",
        "UserPromptSubmit",
        "otra",
        "/tmp/spike18/proj",
    )
    .wait()
    .unwrap();
    let v = r.sesion("s1", |x| x.pending.as_ref().is_some_and(|p| p.expired));
    assert_eq!(
        v.state,
        SessionState::WaitingPermission,
        "caducar no cambia el estado: el diálogo de claude sigue vivo"
    );
    r.driver.decide("s1", seq, agm_proto::Decision::Allow); // un clic tardío sobre una tarjeta que se actualizó tarde
    assert!(
        Rig::salida(&mut h, 800).is_none(),
        "una petición caducada no se decide"
    );
    let _ = h.kill();
    let _ = h.wait();
}

#[test]
#[ignore = "requiere target/debug/agm-helper (Linux/WSL): scripts/check.sh usa --include-ignored"]
fn respondiendo_en_el_terminal_la_bandeja_retira_la_peticion_y_la_salida_tardia_no_tiene_efecto() {
    let r = rig("tui", HooksState::Installed);
    r.driver.set_projects(vec![ProjectRoot {
        id: "p".into(),
        path: "/tmp/spike18/proj".into(),
    }]);
    r.up();
    let (mut h, seq) = r.pedir("s1", "PermissionRequest.write");
    // el usuario responde en el TUI: claude emite PostToolUse (misma llamada) y el hook sale sin decisión
    let mut post: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(format!(
            "{}/tests/fixtures/hooks/PostToolUse.write.json",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap(),
    )
    .unwrap();
    let req: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(format!(
            "{}/tests/fixtures/hooks/PermissionRequest.write.json",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap(),
    )
    .unwrap();
    post["session_id"] = "s1".into();
    post["cwd"] = "/tmp/spike18/proj".into();
    post["tool_name"] = req["tool_name"].clone();
    post["tool_input"] = req["tool_input"].clone();
    let mut c = std::process::Command::new(&r.bin)
        .args(["hook", "PostToolUse"])
        .env("XDG_RUNTIME_DIR", &r.xdg)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    c.stdin
        .take()
        .unwrap()
        .write_all(post.to_string().as_bytes())
        .unwrap();
    c.wait().unwrap();
    let (out, code) =
        Rig::salida(&mut h, 3000).expect("el hook debía salir al limpiarse la petición");
    assert_eq!(
        (out.trim(), code),
        ("", Some(0)),
        "sale 0 sin salida: claude conserva su respuesta del TUI"
    );
    r.sesion("s1", |x| x.pending.is_none());
    // una decisión tardía (clic sobre una tarjeta aún no repintada) no tiene efecto ni rompe nada
    r.driver.decide("s1", seq, agm_proto::Decision::Allow);
    let (mut h2, seq2) = r.pedir("s1", "PermissionRequest.bash");
    assert_ne!(seq2, seq);
    r.driver.decide("s1", seq2, agm_proto::Decision::Allow);
    assert!(
        Rig::salida(&mut h2, 3000).is_some_and(|(o, _)| o.contains("allow")),
        "el receptor sigue sano"
    );
}

// ---- story 45 (FR-34, S77): sesiones externas operables y sin «Permiso» obsoleto (helper REAL aislado) ----
const EXT: &str = "/tmp/otra/alicia-agent";

impl Rig {
    fn externa(
        &self,
        sid: &str,
        f: impl Fn(&agm_core::panel::SessionView) -> bool,
    ) -> agm_core::panel::SessionView {
        self.until(5, |e| match e {
            Event::Sessions(s) => s
                .external
                .iter()
                .find(|x| x.session_id == sid && f(x))
                .cloned(),
            _ => None,
        })
    }
    /// Espera una instantánea en la que la sesión externa ya no esté.
    fn sin_externa(&self, sid: &str) {
        self.until(5, |e| {
            matches!(e, Event::Sessions(s) if s.external.iter().all(|x| x.session_id != sid))
                .then_some(())
        });
    }
}

#[test]
#[ignore = "requiere target/debug/agm-helper (Linux/WSL): scripts/check.sh usa --include-ignored"]
fn s45_la_bandeja_decide_una_sesion_externa_por_session_id_y_seq() {
    let r = rig("s45dec", HooksState::Installed);
    r.driver.set_projects(vec![ProjectRoot {
        id: "p".into(),
        path: "/tmp/spike18/proj".into(),
    }]);
    r.up();
    let mut h = r.hook("PermissionRequest", "PermissionRequest.bash", "ext", EXT);
    let v = r.externa("ext", |x| x.pending.is_some());
    assert!(v.external && v.state == SessionState::WaitingPermission);
    let seq = v.pending.unwrap().seq;
    r.driver
        .decide("otra-sesion", seq, agm_proto::Decision::Allow); // otra sesión: nada
    assert!(
        Rig::salida(&mut h, 500).is_none(),
        "decidir con otro session_id no responde"
    );
    r.driver.decide("ext", seq, agm_proto::Decision::Deny);
    let (out, code) = Rig::salida(&mut h, 3000).expect("el hook recibe la decisión");
    assert!(
        out.contains("deny") && out.contains(agm_core::panel_driver::DENY_REASON),
        "{out}"
    );
    assert_eq!(code, Some(0));
    r.externa("ext", |x| {
        x.pending.is_none() && x.state == SessionState::Working
    });
}

#[test]
#[ignore = "requiere target/debug/agm-helper (Linux/WSL): scripts/check.sh usa --include-ignored"]
fn s45_permiso_sin_hooks_se_degrada_a_los_120_s_se_descarta_y_el_reposo_no_da_vueltas() {
    let r = rig("s45stale", HooksState::Installed);
    r.driver.set_projects(vec![ProjectRoot {
        id: "p".into(),
        path: "/tmp/spike18/proj".into(),
    }]);
    r.up();
    r.driver.set_panel_visible(true);
    std::thread::sleep(Duration::from_millis(600)); // consulta inmediata al mostrar el Panel
    let mut h = r.hook("PermissionRequest", "PermissionRequest.bash", "ext", EXT);
    r.externa("ext", |x| x.pending.is_some());
    // el listado cree que el diálogo sigue abierto: da igual, el «Permiso» caduca sin hooks nuevos
    r.agents.lock().unwrap().push(AgentSession {
        id: None,
        session_id: Some("ext".into()),
        agent: agm_core::claude::AgentId::Claude,
        pid: Some(7),
        cwd: EXT.into(),
        kind: "interactive".into(),
        name: None,
        state: AgentState::Blocked,
        started_at_ms: None,
        extra: Default::default(),
    });
    r.skew.store(
        agm_core::panel::PERMISSION_STALE_MS + 1_000,
        Ordering::SeqCst,
    );
    r.hook(
        "UserPromptSubmit",
        "UserPromptSubmit",
        "otra",
        "/tmp/spike18/proj",
    )
    .wait()
    .unwrap(); // cualquier mensaje despierta al hilo
    let v = r.externa("ext", |x| x.state == SessionState::Unknown);
    assert!(v.pending.is_none() && v.detail.as_deref() == Some(agm_core::panel::STALE_DETAIL));
    r.driver.refresh(); // el listado sigue diciendo «waiting»: no la repromueve
    std::thread::sleep(Duration::from_millis(500));
    r.externa("ext", |x| x.state == SessionState::Unknown);
    // reposo con el Panel visible y sin sesiones activas: sin vueltas ni consultas (el plazo de 120 s fue un disparo único)
    r.hook("Stop", "Stop", "otra", "/tmp/spike18/proj")
        .wait()
        .unwrap();
    std::thread::sleep(Duration::from_millis(800));
    let (w, c) = (r.driver.wakeups(), r.agents_calls.load(Ordering::SeqCst));
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(
        (r.driver.wakeups(), r.agents_calls.load(Ordering::SeqCst)),
        (w, c),
        "S51/NFR-6: ni vueltas ni consultas"
    );
    // descartar: la fila desaparece; el listado no la devuelve; un hook nuevo sí
    r.driver.dismiss("ext");
    r.sin_externa("ext");
    r.driver.refresh();
    std::thread::sleep(Duration::from_millis(500));
    r.hook("UserPromptSubmit", "UserPromptSubmit", "ext", EXT)
        .wait()
        .unwrap();
    r.externa("ext", |x| x.state == SessionState::Working);
    let _ = h.kill();
    let _ = h.wait();
}

/// S83: con el Panel OCULTO y una sesión en «Permiso», el driver despierta UNA vez a los 120 s (reloj adelantado) sin que llegue ningún
/// mensaje, aplica la degradación y entrega la instantánea; sin sesiones en «Permiso» las vueltas son constantes y no hay consultas.
#[test]
#[ignore = "requiere target/debug/agm-helper (Linux/WSL): scripts/check.sh usa --include-ignored"]
fn s83_panel_oculto_el_disparo_unico_de_120_s_degrada_el_permiso_sin_consultas() {
    let r = rig("s83", HooksState::Installed);
    r.driver.set_projects(vec![ProjectRoot {
        id: "p".into(),
        path: "/tmp/spike18/proj".into(),
    }]);
    r.up();
    std::thread::sleep(Duration::from_millis(800));
    let c0 = r.agents_calls.load(Ordering::SeqCst); // la consulta al conectar
    let mut h = r.hook("PermissionRequest", "PermissionRequest.bash", "ext", EXT);
    r.externa("ext", |x| x.state == SessionState::WaitingPermission);
    // faltan ~0,6 s de reloj para los 120 s; un mensaje cualquiera hace que el hilo recalcule su plazo
    r.skew
        .store(agm_core::panel::PERMISSION_STALE_MS - 600, Ordering::SeqCst);
    r.driver.set_panel_visible(false);
    // SIN más mensajes: el único disparo degrada la sesión y emite la instantánea
    let v = r.externa("ext", |x| x.state == SessionState::Unknown);
    assert_eq!(v.detail.as_deref(), Some(agm_core::panel::STALE_DETAIL));
    assert_eq!(
        r.agents_calls.load(Ordering::SeqCst),
        c0,
        "0 consultas a claude agents"
    );
    std::thread::sleep(Duration::from_millis(500));
    let w = r.driver.wakeups();
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(
        (r.driver.wakeups(), r.agents_calls.load(Ordering::SeqCst)),
        (w, c0),
        "sin sesiones en Permiso: 0 vueltas (S51)"
    );
    let _ = h.kill();
    let _ = h.wait();
}

/// Story 151 (FR-104, S326): `Stop`/`SessionStart` piden `ctx` al helper REAL (HOME temporal, transcripts sintéticos de la 149) y el
/// `Snapshot` trae `ctx_tokens`; una sesión con transcript inexistente (H2: invalida el lote) queda en «n/d» sin tumbar a las demás;
/// sin eventos, 0 peticiones y 0 vueltas del hilo.
#[test]
#[ignore = "requiere target/debug/agm-helper (Linux/WSL): scripts/check.sh usa --include-ignored"]
fn s326_stop_pide_ctx_al_helper_y_sin_eventos_no_pide_nada() {
    let (r, calls) = rig_ctx("ctx", HooksState::Installed, true);
    r.up();
    let dir = r.xdg.join("home/.claude/projects/-work-demo");
    std::fs::create_dir_all(&dir).unwrap();
    let fx = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../agm-helper/tests/fixtures/transcripts"
    );
    let (a, b) = (dir.join("aaa.jsonl"), dir.join("bbb.jsonl"));
    std::fs::copy(format!("{fx}/v1.jsonl"), &a).unwrap();
    std::fs::copy(format!("{fx}/v2.jsonl"), &b).unwrap(); // dos versiones de formato (AC3)
    r.driver.set_projects(vec![ProjectRoot {
        id: "p".into(),
        path: "/work/demo".into(),
    }]);
    let hook = |seq: u64, ev: &str, sid: &str, tp: &std::path::Path| {
        let raw = serde_json::json!({"session_id": sid, "cwd": "/work/demo", "transcript_path": tp,
            "hook_event_name": ev, "model": "claude-x"});
        r.driver.send_hook(agm_proto::HookEvent {
            codex_pid: None,
            seq,
            event: ev.into(),
            session_id: sid.into(),
            cwd: "/work/demo".into(),
            transcript: None,
            agent: None,
            raw,
        });
    };
    let tokens = |s: &Snapshot, sid: &str| {
        s.live()
            .find(|v| v.session_id == sid)
            .map(|v| (v.ctx_tokens, v.ctx_window))
    };
    hook(1, "Stop", "sa", &a);
    r.until(10, |e| match e {
        Event::Sessions(s) => (tokens(s, "sa") == Some((Some(4105), Some(200_000)))).then_some(()),
        _ => None,
    });
    // dos sesiones a la vez: una con transcript v2 y otra con ruta inexistente (lote inválido) -> la buena conserva su dato
    let ghost = dir.join("no-existe.jsonl");
    hook(2, "SessionStart", "sb", &b);
    hook(3, "SessionStart", "sg", &ghost);
    let g = r.until(10, |e| match e {
        Event::Sessions(s) => (tokens(s, "sb") == Some((Some(7), Some(200_000))))
            .then(|| tokens(s, "sg"))
            .flatten(),
        _ => None,
    });
    assert_eq!(
        g,
        (None, None),
        "transcript inexistente = n/d y la sesión sigue viva"
    );
    // reposo: ni peticiones nuevas ni vueltas
    std::thread::sleep(Duration::from_millis(800));
    let (c0, w0) = (calls.load(Ordering::SeqCst), r.driver.wakeups());
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(calls.load(Ordering::SeqCst), c0);
    assert_eq!(r.driver.wakeups(), w0);
}

#[test]
#[ignore = "requiere target/debug/agm-helper (Linux/WSL): scripts/check.sh usa --include-ignored"]
fn codex_y_gemini_en_driver_por_hooks_y_fg_sin_vueltas_en_reposo() {
    let r = rig("ag166", HooksState::Installed);
    r.up();
    r.driver.set_projects(vec![ProjectRoot {
        id: "p-0".into(),
        path: "/work/demo".into(),
    }]);
    r.driver.send_hook(agm_proto::HookEvent {
        codex_pid: None,
        seq: 1,
        event: "notify".into(),
        session_id: "cx-1".into(),
        cwd: "/work/demo".into(),
        transcript: None,
        agent: Some("codex".into()),
        raw: serde_json::json!({
            "type": "turn-started",
            "thread-id": "cx-1",
            "cwd": "/work/demo"
        }),
    });
    r.until(10, |e| match e {
        Event::Sessions(s) => s
            .live()
            .find(|v| v.session_id == "cx-1")
            .is_some_and(|v| {
                v.agent == agm_core::claude::AgentId::Codex && v.state == SessionState::Working
            })
            .then_some(()),
        _ => None,
    });
    let procs = agm_core::sessions::parse_fg("p-0 0 gemini\n", &["p-0".into()]);
    r.driver.apply_fg(procs);
    r.until(10, |e| match e {
        Event::Sessions(s) => s
            .live()
            .find(|v| v.agent == agm_core::claude::AgentId::Gemini)
            .is_some_and(|v| v.state == SessionState::Working)
            .then_some(()),
        _ => None,
    });
    std::thread::sleep(Duration::from_millis(500));
    let w0 = r.driver.wakeups();
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(r.driver.wakeups(), w0);
}

#[test]
#[ignore = "requiere el helper actual en target/debug/agm-helper (Linux/WSL)"]
fn diagnostico_del_driver_separa_configuracion_eventos_y_procesos() {
    let r = rig("ag176", HooksState::Installed);
    let initial = r.until(10, |e| match e {
        Event::Panel(p) if p.hooks_available(AgentId::Claude) => Some(p.clone()),
        _ => None,
    });
    for agent in agm_core::panel_driver::AGENTS {
        assert_eq!(initial.hooks_available(agent), agent == AgentId::Claude);
        assert_eq!(initial.last_event_ms(agent), None);
    }
    r.driver
        .apply_fg(agm_core::sessions::parse_fg("p 0 gemini\n", &["p".into()]));
    r.driver.send_hook(agm_proto::HookEvent {
        agent: Some("desconocido".into()),
        event: "otro".into(),
        seq: 1,
        session_id: "otro".into(),
        cwd: "/demo".into(),
        transcript: None,
        codex_pid: None,
        raw: serde_json::json!({}),
    });
    r.driver.send_hook(agm_proto::HookEvent {
        codex_pid: None,
        seq: 2,
        event: "notify".into(),
        session_id: "sesion-privada".into(),
        cwd: "/ruta-privada".into(),
        transcript: None,
        agent: Some("codex".into()),
        raw: serde_json::json!({
            "type": "turn-started",
            "thread-id": "sesion-privada",
            "cwd": "/ruta-privada",
            "prompt": "mensaje-privado",
        }),
    });
    let after = r.until(5, |e| match e {
        Event::Panel(p) if p.last_event_ms(AgentId::Codex).is_some() => Some(p.clone()),
        _ => None,
    });
    assert_eq!(after.configured(AgentId::Codex), HooksState::Missing);
    assert_eq!(after.last_event_ms(AgentId::Gemini), None);
    assert_eq!(after.last_event_ms(AgentId::Claude), None);
    assert!(!after.hooks_available(AgentId::Gemini));
    assert!(!format!("{after:?}").contains("privad"));
    r.hook("Stop", "Stop", "s1", "/tmp/spike18/proj")
        .wait()
        .unwrap();
    let last = r.until(5, |e| match e {
        Event::Panel(p) if p.last_event_ms(AgentId::Claude).is_some() => Some(p.clone()),
        _ => None,
    });
    assert_eq!(
        after.last_event_ms(AgentId::Codex),
        last.last_event_ms(AgentId::Codex)
    );
    assert_eq!(last.last_event_ms(AgentId::Gemini), None);
    let first = r.driver.recheck_for_diagnosis();
    let second = r.driver.recheck_for_diagnosis();
    for rx in [first, second] {
        assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), last);
    }
}
