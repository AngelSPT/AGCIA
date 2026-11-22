//! S47 (story 24, gate con tmux real): un panel cuyo proceso muere conserva su salida y tmux dibuja el código REAL; la app lo
//! reconoce en la rejilla y `respawn-pane -k` lo relanza en el mismo panel. Se omite si no hay tmux.
use agm_core::empty::{parse_dead, DEAD_FORMAT};
use agm_core::term::{Listener, TermState};
use std::process::Command;
use std::time::Duration;

fn tmux(sock: &str, args: &[&str]) -> String {
    let o = Command::new("tmux").args(["-L", sock, "-f", "/dev/null"]).args(args).output().expect("tmux");
    String::from_utf8_lossy(&o.stdout).to_string()
}

fn wait_for(mut f: impl FnMut() -> bool) -> bool {
    for _ in 0..60 {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

#[test]
fn el_panel_muerto_conserva_la_salida_y_el_codigo_real_y_se_relanza() {
    if Command::new("tmux").arg("-V").output().is_err() {
        eprintln!("sin tmux: se omite");
        return;
    }
    let sock = format!("agmdead{}", std::process::id());
    let s = "dead-0";
    // La misma secuencia que `tmux_argv_cwd`: sesión + `remain-on-exit` y su formato por panel.
    let ok = Command::new("tmux")
        .args(["-L", &sock, "-f", "/dev/null", "new-session", "-d", "-x", "100", "-y", "12", "-s", s])
        .arg("bash -c 'for i in 1 2 3; do echo linea $i; done; echo ERROR-FINAL; exit 3'")
        .args([";", "set-option", "-q", "-p", "remain-on-exit", "on", ";", "set-option", "-q", "-p", "remain-on-exit-format", DEAD_FORMAT])
        .status()
        .unwrap()
        .success();
    assert!(ok);
    assert!(wait_for(|| tmux(&sock, &["list-panes", "-a", "-F", "#{pane_dead} #{pane_dead_status}"]).trim() == "1 3"), "pane_dead_status real = 3");

    // Lo que ve la app: la pantalla del panel (incluye la línea de tmux) llega a su emulador.
    let screen = tmux(&sock, &["capture-pane", "-p", "-t", &format!("={s}:")]);
    assert!(screen.contains("ERROR-FINAL"), "la salida final se conserva:\n{screen}");
    let mut t = TermState::new(100, 12, Listener::default());
    t.advance(screen.trim_end_matches('\n').replace('\n', "\r\n").as_bytes());
    assert_eq!(parse_dead(&t.bottom_text(2)), Some(Some(3)), "la app reconoce la muerte y el código 3");

    // «Continuar»/«Nueva»: `respawn-pane -k` en el mismo panel.
    let argv = agm_core::sessions::respawn_argv(&sock, s, "echo VIVO; sleep 20").unwrap();
    let st = Command::new("tmux").args(["-L", &sock, "-f", "/dev/null"]).args(&argv[3..]).status().unwrap();
    assert!(st.success());
    assert!(wait_for(|| tmux(&sock, &["list-panes", "-a", "-F", "#{pane_dead}"]).trim() == "0"), "el panel vuelve a estar vivo");
    assert!(wait_for(|| tmux(&sock, &["capture-pane", "-p", "-t", &format!("={s}:")]).contains("VIVO")));
    let screen = tmux(&sock, &["capture-pane", "-p", "-t", &format!("={s}:")]);
    let mut t = TermState::new(100, 12, Listener::default());
    t.advance(screen.trim_end_matches('\n').replace('\n', "\r\n").as_bytes());
    assert_eq!(parse_dead(&t.bottom_text(2)), None, "tras relanzar desaparece la línea de proceso terminado");
    let _ = tmux(&sock, &["kill-server"]);
}

/// QA 24 D6: un proceso VIVO que imprime la línea de «proceso terminado» NO es un panel muerto: tmux dice `pane_dead=0`
/// (la app confirma con `#{pane_dead}` antes de mostrar la banda) y `respawn-pane` sin `-k` no lo mata.
#[test]
fn un_proceso_vivo_que_imprime_la_linea_no_es_un_panel_muerto_ni_muere() {
    if Command::new("tmux").arg("-V").output().is_err() {
        eprintln!("sin tmux: se omite");
        return;
    }
    let sock = format!("agmlive{}", std::process::id());
    let s = "live-0";
    let ok = Command::new("tmux")
        .args(["-L", &sock, "-f", "/dev/null", "new-session", "-d", "-x", "100", "-y", "12", "-s", s])
        .arg("bash -c 'echo \"[agm] proceso terminado (codigo 3)\"; sleep 30'")
        .args([";", "set-option", "-q", "-p", "remain-on-exit", "on"])
        .status()
        .unwrap()
        .success();
    assert!(ok);
    assert!(wait_for(|| tmux(&sock, &["capture-pane", "-p", "-t", &format!("={s}:")]).contains("proceso terminado")));
    // La rejilla de la app vería la línea...
    let screen = tmux(&sock, &["capture-pane", "-p", "-t", &format!("={s}:")]);
    let mut t = TermState::new(100, 12, Listener::default());
    t.advance(screen.trim_end_matches('\n').replace('\n', "\r\n").as_bytes());
    assert_eq!(parse_dead(&t.bottom_text(12)), Some(Some(3)), "el texto engaña: {screen:?}");
    // ...pero tmux sabe que el panel está vivo (la consulta de confirmación).
    assert_eq!(tmux(&sock, &["display-message", "-p", "-t", &format!("={s}:"), "#{pane_dead}"]).trim(), "0");
    // Y un respawn sin `-k` no lo relanza ni lo mata.
    let argv = agm_core::sessions::respawn_argv(&sock, s, "echo NO; sleep 20").unwrap();
    assert!(!argv.contains(&"-k".to_string()));
    let st = Command::new("tmux").args(["-L", &sock, "-f", "/dev/null"]).args(&argv[3..]).status().unwrap();
    assert!(!st.success(), "tmux rechaza respawnear un panel vivo");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(tmux(&sock, &["list-panes", "-a", "-F", "#{pane_dead}"]).trim(), "0", "el proceso vivo sigue vivo");
    assert!(!tmux(&sock, &["capture-pane", "-p", "-t", &format!("={s}:")]).contains("NO"));
    let _ = tmux(&sock, &["kill-server"]);
}
