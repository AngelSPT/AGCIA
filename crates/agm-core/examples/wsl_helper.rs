//! Prueba real de `HelperClient::spawn_wsl` (ejecutar DESDE WINDOWS con cargo.exe):
//! conecta al helper de WSL, pide un `ListTree`, vigila la ruta, crea un fichero con `wsl.exe touch`
//! y espera el evento. Sale con código != 0 si algo falla.
//!
//! Uso: cargo.exe run --example wsl_helper -- [RUTA_LINUX] [DISTRO]
use agm_core::helper_client::HelperClient;
use agm_proto::Msg;
use std::process::Command;
use std::time::{Duration, Instant};

fn main() {
    let mut a = std::env::args().skip(1);
    let dir = a.next().unwrap_or_else(|| "/tmp".into());
    let distro = a.next();
    let t0 = Instant::now();
    let mut c =
        HelperClient::spawn_wsl(distro.as_deref(), "wsl_helper-example").unwrap_or_else(|e| {
            eprintln!("FALLO spawn_wsl: {e}");
            std::process::exit(1)
        });
    println!(
        "conectado a helper {} en {:?}",
        c.helper_version,
        t0.elapsed()
    );

    let t1 = Instant::now();
    let id = c.list_tree(&dir, true).unwrap();
    loop {
        match c.rx.recv_timeout(Duration::from_secs(10)) {
            Ok(Msg::TreeDone { id: i, done }) if i == id => {
                println!(
                    "ListTree {dir}: {} entradas, {:?} e2e",
                    done.count,
                    t1.elapsed()
                );
                break;
            }
            Ok(Msg::Error { message, .. }) => fail(&format!("ListTree: {message}")),
            Ok(_) => {}
            Err(e) => fail(&format!("sin TreeDone: {e}")),
        }
    }

    let wid = c.watch(&dir).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let name = format!("{dir}/agm-example-{}.tmp", std::process::id());
    let st = Command::new("wsl.exe")
        .args(["--", "touch", &name])
        .status()
        .unwrap();
    assert!(st.success(), "wsl.exe touch falló");
    let t2 = Instant::now();
    let ok = loop {
        match c.rx.recv_timeout(Duration::from_secs(10)) {
            Ok(Msg::FsEvent { id, event })
                if id == wid && event.paths.iter().any(|p| p == &name) =>
            {
                println!(
                    "evento {} {:?} en {:?}",
                    event.kind,
                    event.paths,
                    t2.elapsed()
                );
                break true;
            }
            Ok(_) => {}
            Err(_) => break false,
        }
    };
    let _ = Command::new("wsl.exe")
        .args(["--", "rm", "-f", &name])
        .status();
    if !ok {
        fail("no llegó el evento de Watch");
    }
    println!("OK");
}

fn fail(m: &str) -> ! {
    eprintln!("FALLO: {m}");
    std::process::exit(1)
}
