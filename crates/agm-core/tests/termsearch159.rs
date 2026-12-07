//! Story 159 (v1.9, FR-109, S334): `HelperPool::capture` + `SearchModel` con el helper REAL de `target/debug` (lanzado
//! AISLADO con `spawn_isolated`) y tmux REAL en un servidor con socket propio (`agm-d159-t`) bajo `TMUX_TMPDIR` y `HOME`
//! temporales: nunca toca el tmux, el helper ni el estado del usuario.
#![cfg(unix)]
use agm_core::helper_client::HelperClient;
use agm_core::termsearch::{classify, Applied, Dir, Fail, SearchModel, Step, View, DEBOUNCE};
use agm_core::tree::{HelperPool, TmuxFail};
use agm_proto::CaptureReq;
use std::process::Command;
use std::time::Instant;

const SOCK: &str = "agm-d159-t";

struct Srv;
impl Drop for Srv {
    fn drop(&mut self) {
        let _ = Command::new("tmux")
            .args(["-L", SOCK, "kill-server"])
            .output();
    }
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

#[test]
fn captura_y_busqueda_de_extremo_a_extremo_con_helper_y_tmux_reales() {
    if !Command::new("tmux")
        .arg("-V")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        eprintln!("AVISO: sin tmux; se omite");
        return;
    }
    // Un único test en este binario: tocar el entorno del proceso es seguro y lo heredan helper y tmux.
    let d = tempfile::tempdir().unwrap();
    let home = d.path().join("home");
    let tmp = d.path().join("tmux");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&tmp).unwrap();
    std::env::set_var("HOME", &home);
    std::env::set_var("TMUX_TMPDIR", &tmp);
    std::env::remove_var("TMUX");
    let _srv = Srv;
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
            "-x",
            "80",
            "-y",
            "20",
            "sh",
            "-c",
            "i=1; while [ $i -le 300 ]; do echo linea$i; i=$((i+1)); done; sleep 60",
        ])
        .status()
        .unwrap();
    assert!(st.success());
    // esperar a que el panel haya impreso las 300 líneas (historial ≥ 280)
    let t0 = Instant::now();
    loop {
        let o = Command::new("tmux")
            .args([
                "-L",
                SOCK,
                "display-message",
                "-p",
                "-t",
                "=p1:",
                "#{history_size}",
            ])
            .output()
            .unwrap();
        if String::from_utf8_lossy(&o.stdout)
            .trim()
            .parse::<u32>()
            .unwrap_or(0)
            >= 270
        {
            break;
        }
        assert!(t0.elapsed().as_secs() < 10, "tmux no imprimió a tiempo");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let bin = helper_bin();
    let pool = HelperPool::with_spawner(Box::new(move |_| {
        HelperClient::spawn_isolated(&bin, "test159")
    }));

    // Modelo: debounce → petición → pool.capture → apply → siguiente/anterior.
    let mut s = SearchModel::new();
    let now = Instant::now();
    s.set_query("linea15", now);
    assert!(s.poll(now).is_none());
    let r = s.poll(now + DEBOUNCE).unwrap();
    let data = pool
        .capture("test", &r.to_proto(SOCK, "p1"))
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(data.history >= 270, "{data:?}");
    // linea15, linea150..linea159 = 11 coincidencias, en orden creciente de línea
    assert_eq!(data.matches.len(), 11, "{data:?}");
    assert!(data.matches.windows(2).all(|w| w[0].line < w[1].line));
    assert!(data.matches.iter().all(|m| m.col == 0 && m.len == 7));
    assert_eq!(
        s.apply(r.seq, Ok(data.clone()), now),
        Applied::Ok { total: 11 }
    );
    assert_eq!(s.status_text(), "11/11");
    let v = View {
        history: data.history,
        pos: 0,
        height: 20,
    };
    let Step::Jump { index, target, .. } = s.step(Dir::Next, &v) else {
        panic!()
    };
    assert_eq!(index, 0, "vuelta circular");
    assert_eq!(target.goto_line, data.history - target.offset);
    // La línea de la primera coincidencia queda en la fila indicada del panel.
    let l = s.matches()[0].line;
    assert_eq!(l - target.offset, target.row);

    // Sin coincidencias.
    let none = pool
        .capture(
            "test",
            &CaptureReq {
                socket: SOCK.into(),
                session: "p1".into(),
                query: "no-esta-por-ningun-lado".into(),
                case_sensitive: false,
            },
        )
        .unwrap();
    assert!(none.matches.is_empty());

    // Errores clasificados: sesión inexistente y nombre inválido.
    let e = pool
        .capture(
            "test",
            &CaptureReq {
                socket: SOCK.into(),
                session: "no-existe".into(),
                query: "x".into(),
                case_sensitive: false,
            },
        )
        .unwrap_err();
    assert!(matches!(e, TmuxFail::Remote(..)), "{e:?}");
    assert!(!classify(&e).message().is_empty());
    let e = pool
        .capture(
            "test",
            &CaptureReq {
                socket: SOCK.into(),
                session: "a;b".into(),
                query: "x".into(),
                case_sensitive: false,
            },
        )
        .unwrap_err();
    assert_eq!(classify(&e), Fail::Invalid);
}
