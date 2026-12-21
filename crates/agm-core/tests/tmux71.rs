//! Story 71 (FR-54, architecture §11.3, R36/R37): scrollback de tmux con tmux REAL y el helper REAL de `target/debug`, en
//! servidores tmux con socket propio (`agm-d71-*`), nunca los del usuario. El helper se lanza AISLADO (`spawn_isolated`).
//! - `Enter`, `Goto{n}` (`scroll_position` = n), `Cancel` y `alternate_on` con una app en pantalla alternativa.
//! - Camino rápido por el helper (feature `tmux`) y su latencia; nombres inválidos rechazados por el helper.
//! - Compatibilidad: un helper SIN la feature (falso, y opcionalmente el binario antiguo de `AGM_OLD_HELPER_BIN`) no recibe
//!   ninguna trama 0x12 y la ruta se degrada con un único aviso; con `wsl.exe` disponible, el degradado real por `wsl.exe`.
//!   Se omite (con aviso) sin `tmux`.
#![cfg(unix)]
use agm_core::helper_client::HelperClient;
use agm_core::tmuxscroll::{parse_scroll, FastFn, ScrollRoute, SlowFn, TmuxOp, TmuxScroll};
use agm_core::tree::{HelperPool, TmuxFail};
use agm_proto::TmuxReq;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn have_tmux() -> bool {
    Command::new("tmux")
        .arg("-V")
        .output()
        .is_ok_and(|o| o.status.success())
}
fn conf_path() -> String {
    std::fs::canonicalize(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tmux/agm.conf"),
    )
    .unwrap()
    .to_string_lossy()
    .into_owned()
}
/// Helper real de target/debug; si falta se compila (nunca se salta en silencio).
fn helper_bin() -> String {
    let bin = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/debug/agm-helper");
    if !std::path::Path::new(bin).exists() {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let st = Command::new(cargo)
            .args(["build", "-p", "agm-helper"])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .status();
        assert!(
            st.is_ok_and(|s| s.success()) && std::path::Path::new(bin).exists(),
            "no se pudo compilar agm-helper"
        );
    }
    bin.to_string()
}

/// Servidor tmux propio; se mata (solo ESTE socket) al soltarlo.
struct Srv {
    sock: String,
}
impl Srv {
    fn new(tag: &str) -> Srv {
        Srv {
            sock: format!("agm-d71-{tag}-{}", std::process::id()),
        }
    }
    fn tmux(&self, args: &[&str]) -> String {
        let o = Command::new("tmux")
            .args(["-L", &self.sock])
            .args(args)
            .output()
            .expect("tmux");
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    }
    /// Sesión de 80×20 que ejecuta `line` con `bash -c`.
    fn session(&self, name: &str, line: &str) {
        let st = Command::new("tmux")
            .args([
                "-L",
                &self.sock,
                "-f",
                &conf_path(),
                "new-session",
                "-d",
                "-s",
                name,
                "-x",
                "80",
                "-y",
                "20",
                "bash",
                "-c",
                line,
            ])
            .status()
            .unwrap();
        assert!(st.success(), "new-session {name}");
    }
    fn wait(&self, what: &str, mut f: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(8);
        while Instant::now() < end {
            if f() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("tiempo agotado esperando: {what}");
    }
    fn query(&self, s: &str) -> Option<TmuxScroll> {
        parse_scroll(&self.tmux(&[
            "display-message",
            "-p",
            "-t",
            &format!("={s}:"),
            agm_proto::TMUX_SCROLL_FORMAT,
        ]))
    }
    /// Orden degradada local (el mismo argv que la app pasa a `wsl.exe --exec tmux`).
    fn slow(&self) -> SlowFn {
        Box::new(|args: &[String]| {
            Command::new("tmux")
                .args(args)
                .output()
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        })
    }
}
impl Drop for Srv {
    fn drop(&mut self) {
        let _ = Command::new("tmux")
            .args(["-L", &self.sock, "kill-server"])
            .output();
    }
}

fn pool_real() -> Arc<HelperPool> {
    let bin = helper_bin();
    HelperPool::with_spawner(Box::new(move |_| {
        HelperClient::spawn_isolated(&bin, "test71")
    }))
}
fn fast(pool: Arc<HelperPool>) -> FastFn {
    Box::new(move |r: &TmuxReq| pool.tmux("test", r))
}
type Notice = Box<dyn Fn(&str) + Send + Sync>;
fn notices() -> (Arc<Mutex<Vec<String>>>, Notice) {
    let n = Arc::new(Mutex::new(vec![]));
    let n2 = n.clone();
    (
        n,
        Box::new(move |s: &str| n2.lock().unwrap().push(s.to_string())),
    )
}

/// Sesión con historial (300 líneas en 20 filas) y otra en pantalla alternativa.
fn setup(srv: &Srv) {
    srv.session("hist", "seq 1 300; exec sleep 600");
    srv.session(
        "alt",
        "printf '\\033[?1049h'; echo en-alternativa; exec sleep 600",
    );
    srv.session("vacia", "exec sleep 600");
    srv.wait("historial", || {
        srv.query("hist").is_some_and(|s| s.history >= 280)
    });
    srv.wait("pantalla alternativa", || {
        srv.query("alt").is_some_and(|s| s.alt)
    });
}

/// Recorre Enter/Goto/Cancel/Query sobre una ruta y comprueba el estado DEVUELTO y el real de tmux.
fn exercise(srv: &Srv, r: &ScrollRoute) {
    let q = r.run("hist", TmuxOp::Query).expect("query");
    assert!(!q.in_mode && q.has_bar() && q.at_bottom(), "{q:?}");
    let m = q.metrics();
    assert_eq!(
        (m.viewport, m.offset, m.content),
        (20, q.history, q.history + 20),
        "fondo = offset máximo"
    );

    let e = r.run("hist", TmuxOp::Enter).expect("enter");
    assert!(e.in_mode && e.pos == 0, "{e:?}");
    assert!(srv.query("hist").unwrap().in_mode);

    let g = r.run("hist", TmuxOp::Goto { n: 57 }).expect("goto");
    assert!(g.in_mode && g.pos == 57, "{g:?}");
    assert_eq!(
        srv.query("hist").unwrap().pos,
        57,
        "scroll_position real = n"
    );
    assert_eq!(g.metrics().offset, g.history - 57);
    // goto_line_for(offset) lleva al extremo superior y de vuelta
    let top = r
        .run(
            "hist",
            TmuxOp::Goto {
                n: g.goto_line_for(0),
            },
        )
        .unwrap();
    assert_eq!(
        (top.pos, top.metrics().offset),
        (top.history, 0),
        "extremo superior"
    );
    // n mayor que el historial: tmux lo acota
    assert_eq!(
        r.run("hist", TmuxOp::Goto { n: 1_000_000 }).unwrap().pos,
        top.history
    );

    let c = r.run("hist", TmuxOp::Cancel).expect("cancel");
    assert!(!c.in_mode && c.at_bottom(), "{c:?}");
    assert!(!srv.query("hist").unwrap().in_mode, "sale del modo copia");
    // Cancel sin modo copia: no falla ni entra en él
    let c2 = r.run("hist", TmuxOp::Cancel).expect("cancel sin modo");
    assert!(!c2.in_mode);
    // Goto entra solo en modo copia si hace falta
    assert_eq!(r.run("hist", TmuxOp::Goto { n: 3 }).unwrap().pos, 3);
    assert!(!r.run("hist", TmuxOp::Cancel).unwrap().in_mode);

    let a = r.run("alt", TmuxOp::Query).expect("alt");
    assert!(
        a.alt && !a.has_bar(),
        "pantalla alternativa sin barra: {a:?}"
    );
    let v = r.run("vacia", TmuxOp::Query).expect("vacía");
    assert!(
        v.history == 0 && !v.has_bar(),
        "sin historial sin barra: {v:?}"
    );
    // sesión inexistente y nombres hostiles: «desconocido», sin pánico
    assert_eq!(r.run("no-existe", TmuxOp::Query), None);
    assert_eq!(r.run("no-existe", TmuxOp::Cancel), None);
    assert_eq!(r.run("a;kill-server", TmuxOp::Query), None);
    assert!(srv.query("hist").is_some(), "el servidor sigue vivo");
}

#[test]
fn helper_con_feature_tmux_camino_rapido() {
    if !have_tmux() {
        eprintln!("tmux no disponible: se omite");
        return;
    }
    let srv = Srv::new("rapido");
    setup(&srv);
    let pool = pool_real();
    let (n, notice) = notices();
    let r = ScrollRoute::new(
        &srv.sock,
        Some(fast(pool.clone())),
        Box::new(|_: &[String]| panic!("no debe degradarse")),
        notice,
    );
    exercise(&srv, &r);
    // FR-123: el mismo helper distingue dos sesiones sin tocar el modo ni escribir en ellas.
    let normal = r.paste_for_session("hist")().expect("contexto normal");
    let alt = r.paste_for_session("alt")().expect("contexto alterno");
    assert!(!normal.alt && alt.alt);
    assert_eq!(alt.command, "sleep");
    assert!(!agm_core::termpaste::paste_for_agent(
        Some(&alt),
        agm_core::termpaste::launch_agent("codex"),
    ));
    assert!(!r.degraded());
    assert!(n.lock().unwrap().is_empty(), "sin aviso con helper nuevo");

    // El helper rechaza socket/sesión no válidos sin ejecutar nada (la app ya los filtra; aquí se envían crudos).
    for (s, ses) in [
        (srv.sock.as_str(), "a;b"),
        ("x y", "hist"),
        (srv.sock.as_str(), "#(touch agm-d71-pwn)"),
    ] {
        match pool.tmux(
            "test",
            &TmuxReq {
                socket: s.into(),
                session: ses.into(),
                op: TmuxOp::Query,
            },
        ) {
            Err(TmuxFail::Remote(Some(c), _)) => assert_eq!(c, agm_proto::CODE_INVALID),
            o => panic!("{s:?} {ses:?}: {o:?}"),
        }
    }
    assert!(!std::path::Path::new("agm-d71-pwn").exists());

    // Latencia del camino rápido (R36/R37: ≪ 100 ms). Informativo, con tope holgado.
    let mut ms: Vec<f64> = (0..30)
        .map(|i| {
            let t = Instant::now();
            let op = if i % 2 == 0 {
                TmuxOp::Query
            } else {
                TmuxOp::Goto { n: i }
            };
            r.run("hist", op).expect("op");
            t.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    r.run("hist", TmuxOp::Cancel);
    ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let (p50, max) = (ms[ms.len() / 2], ms[ms.len() - 1]);
    println!("latencia helper WSL local: p50 {p50:.2} ms, max {max:.2} ms (n=30)");
    assert!(p50 < 50.0, "p50 {p50} ms");
    assert_eq!(pool.spawned(), 1, "un solo helper");
}

/// Helper falso que responde `HelloOk` SIN `tmux` (como uno anterior a la story 71) y luego descarta todo.
fn old_helper_pool() -> Arc<HelperPool> {
    let json = r#"{"proto":1,"helper_version":"0.0.70","features":["read_file","write_file","fsops","git","agents","usage"]}"#;
    let mut frame = vec![agm_proto::HELLO_OK];
    frame.extend_from_slice(&0u32.to_le_bytes());
    frame.extend_from_slice(&(json.len() as u32).to_le_bytes());
    frame.extend_from_slice(json.as_bytes());
    let esc: String = frame.iter().map(|b| format!("\\{b:03o}")).collect();
    let script = format!("printf '{esc}'; exec cat >/dev/null");
    HelperPool::with_spawner(Box::new(move |_| {
        HelperClient::spawn_with("sh", &["-c", &script], "test71")
    }))
}

#[test]
fn helper_sin_feature_degrada_con_un_solo_aviso() {
    if !have_tmux() {
        eprintln!("tmux no disponible: se omite");
        return;
    }
    let srv = Srv::new("viejo");
    setup(&srv);
    let pool = old_helper_pool();
    // el cliente nunca emite 0x12 a un helper sin la feature
    assert!(matches!(
        pool.tmux(
            "test",
            &TmuxReq {
                socket: srv.sock.clone(),
                session: "hist".into(),
                op: TmuxOp::Query
            }
        ),
        Err(TmuxFail::Old(_))
    ));
    let (n, notice) = notices();
    let r = ScrollRoute::new(&srv.sock, Some(fast(pool.clone())), srv.slow(), notice);
    exercise(&srv, &r);
    assert!(r.degraded());
    assert_eq!(
        n.lock().unwrap().as_slice(),
        [agm_core::tmuxscroll::DEGRADED_NOTICE],
        "aviso único"
    );
    assert_eq!(pool.spawned(), 1);
}

/// Binario de un helper ANTERIOR a la story 71 (p. ej. compilado de `master`), si se indica con `AGM_OLD_HELPER_BIN`: su
/// `HelloOk` no declara `tmux`, la ruta se degrada y una trama 0x12 cruda no lo rompe (la descarta y sigue respondiendo).
#[test]
fn helper_antiguo_real_si_se_indica() {
    let Ok(old) = std::env::var("AGM_OLD_HELPER_BIN") else {
        eprintln!(
            "AGM_OLD_HELPER_BIN sin definir: se omite (compatibilidad con helper antiguo real)"
        );
        return;
    };
    if !have_tmux() {
        return;
    }
    let srv = Srv::new("antiguo");
    setup(&srv);
    let mut c = HelperClient::spawn_isolated(&old, "test71").expect("helper antiguo");
    assert!(!c.has_tmux(), "el helper antiguo no declara tmux");
    assert!(
        c.tmux(&TmuxReq {
            socket: srv.sock.clone(),
            session: "hist".into(),
            op: TmuxOp::Query
        })
        .is_err(),
        "sin feature no se envía nada"
    );
    drop(c);
    // trama 0x12 cruda contra el helper antiguo: la descarta y atiende la siguiente petición
    let _ = std::fs::create_dir_all(
        std::env::temp_dir().join(format!("agm-d71-iso-{}", std::process::id())),
    );
    let mut child = Command::new("env")
        .args([
            "AGM_NO_CLAUDE_VERSION=1",
            &format!(
                "XDG_RUNTIME_DIR={}",
                std::env::temp_dir()
                    .join(format!("agm-d71-iso-{}", std::process::id()))
                    .display()
            ),
            &old,
            "--stdio",
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let (mut w, mut rd) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
    agm_proto::Frame::json(
        agm_proto::TMUX_REQ,
        5,
        &TmuxReq {
            socket: srv.sock.clone(),
            session: "hist".into(),
            op: TmuxOp::Query,
        },
    )
    .write_to(&mut w)
    .unwrap();
    agm_proto::Frame::json(
        agm_proto::HELLO,
        6,
        &agm_proto::Hello {
            proto: 1,
            app: "t".into(),
        },
    )
    .write_to(&mut w)
    .unwrap();
    let f = agm_proto::Frame::read_from(&mut rd).unwrap().unwrap();
    assert_eq!(
        (f.ty, f.id),
        (agm_proto::HELLO_OK, 6),
        "la 0x12 se descartó sin respuesta y el helper sigue vivo"
    );
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(
        std::env::temp_dir().join(format!("agm-d71-iso-{}", std::process::id())),
    );
    let pool = HelperPool::with_spawner(Box::new(move |_| {
        HelperClient::spawn_isolated(&old, "test71")
    }));
    let (n, notice) = notices();
    let r = ScrollRoute::new(&srv.sock, Some(fast(pool)), srv.slow(), notice);
    exercise(&srv, &r);
    assert_eq!(n.lock().unwrap().len(), 1);
}

/// Degradado REAL por `wsl.exe -d <distro> --exec tmux …` (la ruta de producción sin helper). Se omite sin `wsl.exe`.
#[test]
fn degradado_real_por_wsl_exe() {
    let distro = std::env::var("WSL_DISTRO_NAME").unwrap_or_else(|_| "Ubuntu".into());
    let has_wsl = Command::new("wsl.exe")
        .args(["-d", &distro, "--exec", "true"])
        .output()
        .is_ok_and(|o| o.status.success());
    if !have_tmux() || !has_wsl {
        eprintln!("sin tmux o sin wsl.exe: se omite el degradado real");
        return;
    }
    let srv = Srv::new("wslexe");
    setup(&srv);
    let (n, notice) = notices();
    let r = ScrollRoute::wsl(old_helper_pool(), &distro, &srv.sock, notice);
    let t = Instant::now();
    let q = r.run("hist", TmuxOp::Query).expect("query por wsl.exe");
    let first = t.elapsed();
    assert!(q.has_bar());
    let g = r
        .run("hist", TmuxOp::Goto { n: 12 })
        .expect("goto por wsl.exe");
    assert_eq!((g.pos, srv.query("hist").unwrap().pos), (12, 12));
    assert!(!r.run("hist", TmuxOp::Cancel).unwrap().in_mode);
    println!(
        "degradado wsl.exe: primera consulta {:.0} ms",
        first.as_secs_f64() * 1000.0
    );
    assert_eq!(n.lock().unwrap().len(), 1, "aviso único");
}
