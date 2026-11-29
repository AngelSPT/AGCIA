//! QA 24 ronda 2 (seguridad de `respawn-pane`, como la QA de la story 08): ningún nombre de sesión raro llega a tmux y una
//! línea de órdenes que acabe en `;` no se parte en dos órdenes de tmux. Con tmux real; se omite si no hay.
use agm_core::sessions::respawn_argv;
use std::process::Command;
use std::time::Duration;

#[test]
fn los_nombres_de_sesion_raros_no_generan_orden() {
    for s in [
        "",
        "a;b",
        "a b",
        "$(touch x)",
        "`x`",
        "a\"b",
        "=x",
        "x:y",
        "a;",
        "a\nb",
        "a#b",
        "../x",
        "a'b",
    ] {
        assert!(
            respawn_argv("sock", s, "bash").is_none(),
            "nombre {s:?} debe rechazarse"
        );
    }
    assert!(respawn_argv("sock", "proj-0_a", "bash").is_some());
}

#[test]
fn una_linea_que_acaba_en_punto_y_coma_no_parte_la_orden_de_tmux() {
    if Command::new("tmux").arg("-V").output().is_err() {
        eprintln!("sin tmux: se omite");
        return;
    }
    let sock = format!("qa24sec{}", std::process::id());
    let t = |args: &[&str]| {
        let o = Command::new("tmux")
            .args(["-L", &sock, "-f", "/dev/null"])
            .args(args)
            .output()
            .unwrap();
        String::from_utf8_lossy(&o.stdout).to_string()
    };
    assert!(Command::new("tmux")
        .args([
            "-L",
            &sock,
            "-f",
            "/dev/null",
            "new-session",
            "-d",
            "-s",
            "sec-0",
            "-x",
            "80",
            "-y",
            "10",
            "exit 0"
        ])
        .args([";", "set-option", "-q", "-p", "remain-on-exit", "on"])
        .status()
        .unwrap()
        .success());
    for _ in 0..30 {
        if t(&["list-panes", "-a", "-F", "#{pane_dead}"]).trim() == "1" {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // Si el `;` final se interpretara, `kill-server` mataría el servidor tras el respawn.
    let argv = respawn_argv(&sock, "sec-0", "sleep 20; kill-server;").unwrap();
    assert!(
        argv.last().unwrap().ends_with("\\;"),
        "el `;` final va escapado: {:?}",
        argv.last()
    );
    let st = Command::new("tmux")
        .args(["-L", &sock, "-f", "/dev/null"])
        .args(&argv[3..])
        .status()
        .unwrap();
    assert!(st.success());
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        t(&["list-panes", "-a", "-F", "#{pane_dead}"]).trim(),
        "0",
        "el servidor sigue vivo y el panel relanzado"
    );
    let _ = t(&["kill-server"]);
}
