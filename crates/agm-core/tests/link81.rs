//! Story 81 (v1.5, FR-65, architecture §13.3, R51/R52/R56): `STAT_REQ`, `TmuxOp::Cwd` y `LinkResolver` con el helper REAL de
//! `target/debug` (lanzado AISLADO con `spawn_isolated`) y tmux REAL en un servidor con socket propio (`agm-d81-t`), nunca el
//! del usuario ni el helper instalado.
//! - `STAT` de archivo, carpeta, inexistente, symlink a archivo, symlink roto y otro (FIFO), en el mismo orden; límites.
//! - `Cwd`: `pane_current_path` + `$HOME` por el pool y por `ScrollRoute`; sesión inexistente.
//! - Resolvedor de extremo a extremo: gana el cwd del panel, luego la raíz; carpeta; inexistente.
//! - Compatibilidad: con `AGM_OLD_HELPER_BIN` (helper anterior a la story 81) `stat` da `Old`, `Cwd` da `invalid`, el respaldo
//!   `READ_FILE{max: 0}` clasifica y el resolvedor cae a la raíz sin `~`. Sin esa variable, el caso se salta CON aviso.
#![cfg(unix)]
use agm_core::helper_client::HelperClient;
use agm_core::linkcheck::{Anchor, HelperBackend, Kind, LinkResolver, Variant, Verdict};
use agm_core::tmuxscroll::{FastFn, ScrollRoute, SlowFn};
use agm_core::tree::{HelperPool, TmuxFail};
use agm_proto::{StatItem, STAT_DIR, STAT_FILE, STAT_NONE, STAT_OTHER};
use std::process::Command;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SOCK: &str = "agm-d81-t";

fn have_tmux() -> bool {
    Command::new("tmux")
        .arg("-V")
        .output()
        .is_ok_and(|o| o.status.success())
}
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
fn pool_with(bin: String) -> Arc<HelperPool> {
    HelperPool::with_spawner(Box::new(move |_| {
        HelperClient::spawn_isolated(&bin, "test81")
    }))
}
fn old_bin() -> Option<String> {
    let b = std::env::var("AGM_OLD_HELPER_BIN")
        .ok()
        .filter(|b| std::path::Path::new(b).exists());
    if b.is_none() {
        eprintln!("AVISO: sin AGM_OLD_HELPER_BIN (helper anterior a la story 81): se omite la compatibilidad con helper antiguo");
    }
    b
}

/// Servidor tmux propio; solo se mata ESTE socket al soltarlo.
struct Srv(&'static str);
impl Drop for Srv {
    fn drop(&mut self) {
        let _ = Command::new("tmux")
            .args(["-L", self.0, "kill-server"])
            .output();
    }
}
/// Segundo servidor propio (los tests corren en paralelo).
const SOCK2: &str = "agm-d81-t2";

fn k(i: &StatItem) -> u8 {
    i.k
}

#[test]
fn stat_tipos_orden_y_limites_con_el_helper_real() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    std::fs::write(r.join("f.txt"), "hola").unwrap();
    std::fs::create_dir(r.join("dir")).unwrap();
    std::os::unix::fs::symlink(r.join("f.txt"), r.join("enlace")).unwrap();
    std::os::unix::fs::symlink(r.join("nada"), r.join("roto")).unwrap();
    assert!(Command::new("mkfifo")
        .arg(r.join("fifo"))
        .status()
        .unwrap()
        .success());
    let p = |n: &str| r.join(n).to_string_lossy().into_owned();
    let pool = pool_with(helper_bin());
    let items = pool
        .stat(
            "test",
            &[
                p("f.txt"),
                p("dir"),
                p("nada"),
                p("enlace"),
                p("roto"),
                p("fifo"),
            ],
        )
        .unwrap();
    assert_eq!(
        items.iter().map(k).collect::<Vec<_>>(),
        [STAT_FILE, STAT_DIR, STAT_NONE, STAT_FILE, STAT_NONE, STAT_OTHER]
    );
    assert_eq!(items[0].size, 4);
    // lote vacío, 64 rutas, 65 rutas (error acotado) y no absolutas
    assert!(pool.stat("test", &[]).unwrap().is_empty());
    assert_eq!(pool.stat("test", &vec![p("f.txt"); 64]).unwrap().len(), 64);
    // El cliente ya rechaza > 64 sin enviar nada; el helper también (comprobado en agm-helper::stat). Rutas no absolutas: el helper.
    let e = pool.stat("test", &["rel/ruta".into()]).unwrap_err();
    assert!(
        matches!(&e, TmuxFail::Remote(Some(c), _) if c == "invalid"),
        "{e:?}"
    );
    // y sigue vivo y responde
    assert_eq!(pool.stat("test", &[p("dir")]).unwrap()[0].k, STAT_DIR);
}

#[test]
fn cwd_del_panel_con_tmux_real_y_resolvedor_de_extremo_a_extremo() {
    if !have_tmux() {
        eprintln!("AVISO: sin tmux; se omite");
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("proyecto");
    let work = d.path().join("trabajo");
    for (dir, f) in [(&root, "src/a.rs"), (&work, "a.rs")] {
        std::fs::create_dir_all(dir.join(f).parent().unwrap()).unwrap();
        std::fs::write(dir.join(f), "x").unwrap();
    }
    std::fs::create_dir_all(root.join("src/modulo")).unwrap();
    let _srv = Srv(SOCK);
    let st = Command::new("tmux")
        .args([
            "-L",
            SOCK,
            "-f",
            "/dev/null",
            "new-session",
            "-d",
            "-s",
            "p1",
            "-c",
            work.to_str().unwrap(),
            "-x",
            "80",
            "-y",
            "20",
            "sleep",
            "60",
        ])
        .status()
        .unwrap();
    assert!(st.success());
    let work_real = std::fs::canonicalize(&work)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let pool = pool_with(helper_bin());
    // pool.cwd: ruta actual del panel + $HOME del entorno del helper
    let (cwd, home) = pool.cwd("test", SOCK, "p1").unwrap();
    assert_eq!(cwd, work_real);
    assert_eq!(home, std::env::var("HOME").unwrap_or_default());
    // sesión inexistente / nombre no válido: error acotado
    assert!(matches!(
        pool.cwd("test", SOCK, "no-existe"),
        Err(TmuxFail::Remote(..))
    ));
    assert!(
        matches!(pool.cwd("test", SOCK, "a;b"), Err(TmuxFail::Remote(Some(c), _)) if c == "invalid")
    );
    // por ScrollRoute (helper) y por el camino degradado local
    let p2 = pool.clone();
    let fast: FastFn = Box::new(move |r| p2.tmux("test", r));
    let slow: SlowFn = Box::new(|a| {
        Command::new("tmux")
            .args(a)
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    });
    let route = ScrollRoute::new(SOCK, Some(fast), slow, Box::new(|_| {}));
    assert_eq!(
        route.cwd_for_session("p1")(),
        Some((work_real.clone(), home.clone()))
    );
    assert_eq!(route.cwd("no-existe"), None);
    let slow: SlowFn = Box::new(|a| {
        Command::new("tmux")
            .args(a)
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    });
    assert_eq!(
        ScrollRoute::new(SOCK, None, slow, Box::new(|_| {})).cwd("p1"),
        Some((work_real.clone(), String::new())),
        "degradado: sin $HOME"
    );

    // resolvedor: `a.rs` existe en el cwd del panel Y en `proyecto/` si lo pedimos como Root; gana el cwd
    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    let cwd_fn = route.cwd_for_session("p1");
    let backend = Arc::new(HelperBackend::new(pool.clone(), "test", Some(cwd_fn)));
    let res = LinkResolver::new(backend, &root.to_string_lossy(), move |s| {
        tx.lock().unwrap().send(s).unwrap()
    });
    let w = |res: &LinkResolver, v: &[Variant]| {
        let t0 = Instant::now();
        assert_eq!(res.lookup(v), Verdict::Pending);
        res.submit(v);
        assert!(
            t0.elapsed() < Duration::from_millis(50),
            "el llamante no espera"
        );
        rx.recv_timeout(Duration::from_secs(5))
            .expect("resultado listo");
        res.lookup(v)
    };
    let a = [
        Variant::new(Anchor::Cwd, "a.rs"),
        Variant::new(Anchor::Root, "a.rs"),
    ];
    assert_eq!(
        w(&res, &a),
        Verdict::Known(Kind::File, 0),
        "el cwd del panel gana a la raíz"
    );
    let b = [
        Variant::new(Anchor::Cwd, "src/a.rs"),
        Variant::new(Anchor::Root, "src/a.rs"),
    ];
    assert_eq!(
        w(&res, &b),
        Verdict::Known(Kind::File, 1),
        "solo existe en la raíz"
    );
    let c = [
        Variant::new(Anchor::Cwd, "src/modulo"),
        Variant::new(Anchor::Root, "src/modulo"),
    ];
    assert_eq!(
        w(&res, &c),
        Verdict::Known(Kind::Dir, 1),
        "una carpeta no se marca como archivo"
    );
    let z = [
        Variant::new(Anchor::Cwd, "nada.rs"),
        Variant::new(Anchor::Root, "nada.rs"),
    ];
    assert_eq!(w(&res, &z), Verdict::Unknown);
}

/// Compatibilidad con un helper ANTERIOR a la story 81 (sin `stat` ni `Cwd`): sin tramas desconocidas, respaldo `READ_FILE`.
#[test]
fn helper_antiguo_sin_stat_ni_cwd() {
    let Some(old) = old_bin() else { return };
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    std::fs::write(r.join("f.txt"), "hola").unwrap();
    std::fs::create_dir(r.join("dir")).unwrap();
    let p = |n: &str| r.join(n).to_string_lossy().into_owned();
    let pool = pool_with(old);
    assert!(
        matches!(pool.stat("test", &[p("f.txt")]), Err(TmuxFail::Old(_))),
        "no se envía STAT_REQ"
    );
    // el respaldo por READ_FILE{max:0}
    let backend = Arc::new(HelperBackend::new(pool.clone(), "test", None));
    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    let res = LinkResolver::new(backend, &r.to_string_lossy(), move |s| {
        tx.lock().unwrap().send(s).unwrap()
    });
    for (rel, want) in [
        ("f.txt", Verdict::Known(Kind::File, 0)),
        ("dir", Verdict::Known(Kind::Dir, 0)),
        ("nada", Verdict::Unknown),
    ] {
        let v = [Variant::new(Anchor::Root, rel)];
        res.submit(&v);
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(res.lookup(&v), want, "{rel}");
    }
    if !have_tmux() {
        return;
    }
    // helper con `tmux` pero sin `Cwd`: `ERROR invalid` (JSON inválido) y el resolvedor usa solo la raíz sin `~`
    let _srv = Srv(SOCK2);
    assert!(Command::new("tmux")
        .args([
            "-L",
            SOCK2,
            "-f",
            "/dev/null",
            "new-session",
            "-d",
            "-s",
            "p1",
            "-x",
            "80",
            "-y",
            "20",
            "sleep",
            "60"
        ])
        .status()
        .unwrap()
        .success());
    let e = pool.cwd("test", SOCK2, "p1").unwrap_err();
    assert!(
        matches!(&e, TmuxFail::Remote(Some(c), _) if c == "invalid"),
        "{e:?}"
    );
    let p2 = pool.clone();
    let fast: FastFn = Box::new(move |r| p2.tmux("test", r));
    let slow: SlowFn = Box::new(|_| panic!("un helper con tmux sin Cwd no va por wsl.exe"));
    let route = ScrollRoute::new(SOCK2, Some(fast), slow, Box::new(|_| {}));
    assert_eq!(route.cwd("p1"), None);
    let backend = Arc::new(HelperBackend::new(
        pool,
        "test",
        Some(route.cwd_for_session("p1")),
    ));
    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    let res = LinkResolver::new(backend, &r.to_string_lossy(), move |s| {
        tx.lock().unwrap().send(s).unwrap()
    });
    let v = [
        Variant::new(Anchor::Cwd, "f.txt"),
        Variant::new(Anchor::Home, "f.txt"),
        Variant::new(Anchor::Root, "f.txt"),
    ];
    res.submit(&v);
    rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(res.lookup(&v), Verdict::Known(Kind::File, 2));
}

/// Cliente ANTIGUO contra el helper NUEVO: un cliente que no conoce `stat`/`Cwd` sigue funcionando (el helper declara una
/// feature más y no cambia nada de lo anterior).
#[test]
fn helper_nuevo_con_cliente_antiguo() {
    let bin = helper_bin();
    let mut c = HelperClient::spawn_isolated(&bin, "t").unwrap();
    assert!(c.has_stat() && c.has_tmux());
    // `READ_FILE` y `TMUX_REQ` de siempre siguen igual
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("g"), "0123").unwrap();
    let id = c
        .read_file(d.path().join("g").to_str().unwrap(), 0)
        .unwrap();
    loop {
        match c.rx.recv_timeout(Duration::from_secs(5)).unwrap() {
            agm_proto::Msg::FileData {
                id: i,
                truncated,
                total,
                data,
            } if i == id => {
                assert_eq!((truncated, total, data.len()), (true, 4, 0));
                break;
            }
            _ => {}
        }
    }
}
