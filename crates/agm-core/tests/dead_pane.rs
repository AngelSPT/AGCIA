//! S47 (story 24, gate con tmux real): un panel cuyo proceso muere conserva su salida y tmux dibuja el código REAL con la marca
//! única del lanzamiento; la app lo reconoce en la rejilla y `respawn-pane` lo relanza en el mismo panel. Un programa vivo que
//! imprima la línea (con otra marca) no es un panel muerto (QA 24 D6/D8). Se omite si no hay tmux.
use agm_core::empty::{dead_format, parse_dead};
use agm_core::term::{Listener, TermState};
use std::process::Command;
use std::time::Duration;

const N: &str = "a1b2c3d4e5f60718";

fn tmux(sock: &str, args: &[&str]) -> String {
    let o = Command::new("tmux")
        .args(["-L", sock, "-f", "/dev/null"])
        .args(args)
        .output()
        .expect("tmux");
    String::from_utf8_lossy(&o.stdout).to_string()
}

fn wait_for(mut f: impl FnMut() -> bool) -> bool {
    // Sondeo con tope de tiempo real (no de iteraciones): tolera máquinas cargadas (50 ejecuciones seguidas).
    let end = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        if f() {
            return true;
        }
        if std::time::Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn have_tmux() -> bool {
    Command::new("tmux").arg("-V").output().is_ok()
}

/// Sesión con la misma secuencia que `tmux_argv_cwd_nonce`: `remain-on-exit` y su formato (con marca) por panel.
/// Story 93 (S258): `remain-on-exit` se fija ANTES de crear la sesión (opciones globales en la misma invocación): si el
/// comando termina antes de que llegue un `set-option` posterior al `new-session`, tmux destruiría el panel (carrera que
/// hacía intermitente el test). Después se repiten por panel, como hace la app.
fn start(sock: &str, s: &str, cmd: &str, nonce: &str) {
    // Un `kill-server` previo puede seguir apagando el servidor anterior: se reintenta (máx. 20 × 100 ms).
    for _ in 0..20 {
        if try_start(sock, s, cmd, nonce) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("tmux new-session no arrancó");
}

fn try_start(sock: &str, s: &str, cmd: &str, nonce: &str) -> bool {
    Command::new("tmux")
        .args(["-L", sock, "-f", "/dev/null"])
        .args([
            "set-option",
            "-g",
            "remain-on-exit",
            "on",
            ";",
            "set-option",
            "-g",
            "remain-on-exit-format",
            &dead_format(nonce),
            ";",
            "new-session",
            "-d",
            "-x",
            "100",
            "-y",
            "12",
            "-s",
            s,
        ])
        .arg(cmd)
        .args([
            ";",
            "set-option",
            "-q",
            "-p",
            "remain-on-exit",
            "on",
            ";",
            "set-option",
            "-q",
            "-p",
            "remain-on-exit-format",
            &dead_format(nonce),
        ])
        .status()
        .unwrap()
        .success()
}

/// Lo que ve la app: la pantalla del panel llega a su emulador.
fn grid(sock: &str, s: &str) -> TermState {
    let screen = tmux(sock, &["capture-pane", "-p", "-t", &format!("={s}:")]);
    let mut t = TermState::new(100, 12, Listener::default());
    t.advance(
        screen
            .trim_end_matches('\n')
            .replace('\n', "\r\n")
            .as_bytes(),
    );
    t
}

#[test]
fn el_panel_muerto_conserva_la_salida_y_el_codigo_real_y_se_relanza() {
    if !have_tmux() {
        return;
    }
    let sock = format!("agmdead{}", std::process::id());
    let s = "dead-0";
    // tmux 3.4 deja a veces (~3 %, ver la última prueba) un panel muerto SIN estado de salida: esa carrera no es lo que se
    // prueba aquí; se repite el lanzamiento (máx. 5) hasta ver el estado real.
    let q = ["list-panes", "-a", "-F", "#{pane_dead} #{pane_dead_status}"];
    let mut got = false;
    for _ in 0..5 {
        let _ = tmux(&sock, &["kill-server"]);
        start(
            &sock,
            s,
            "bash -c 'for i in 1 2 3; do echo linea $i; done; echo ERROR-FINAL; exit 3'",
            N,
        );
        let dead = wait_for(|| tmux(&sock, &q).trim().starts_with('1'));
        if dead && tmux(&sock, &q).trim() == "1 3" {
            got = true;
            break;
        }
    }
    assert!(got, "pane_dead_status real = 3");
    let screen = tmux(&sock, &["capture-pane", "-p", "-t", &format!("={s}:")]);
    assert!(
        screen.contains("ERROR-FINAL"),
        "la salida final se conserva:\n{screen}"
    );
    assert!(
        wait_for(|| parse_dead(&grid(&sock, s).bottom_text(2), N) == Some(Some(3))),
        "la app reconoce la muerte y el código 3"
    );

    // «Continuar»/«Nueva»: `respawn-pane` (sin -k) renovando la marca; la línea con la marca nueva aparece solo si muere de nuevo.
    let n2 = "0f0e0d0c0b0a0908";
    let argv = agm_core::sessions::respawn_argv_nonce(&sock, s, "echo VIVO; sleep 20", n2).unwrap();
    assert!(!argv.contains(&"-k".to_string()));
    let st = Command::new("tmux")
        .args(["-L", &sock, "-f", "/dev/null"])
        .args(&argv[3..])
        .status()
        .unwrap();
    assert!(st.success());
    assert!(
        wait_for(|| tmux(&sock, &["list-panes", "-a", "-F", "#{pane_dead}"]).trim() == "0"),
        "el panel vuelve a estar vivo"
    );
    assert!(wait_for(|| tmux(
        &sock,
        &["capture-pane", "-p", "-t", &format!("={s}:")]
    )
    .contains("VIVO")));
    assert_eq!(
        parse_dead(&grid(&sock, s).bottom_text(2), n2),
        None,
        "tras relanzar desaparece la línea de proceso terminado"
    );
    assert!(
        tmux(
            &sock,
            &[
                "show-options",
                "-p",
                "-t",
                &format!("={s}:"),
                "remain-on-exit-format"
            ]
        )
        .contains(n2),
        "marca renovada"
    );
    let _ = tmux(&sock, &["kill-server"]);
}

/// QA 24 D6/D8: un proceso VIVO que imprime la línea (con marca falsa o antigua, o en spam) no es un panel muerto: la app no
/// reacciona a otra marca y tmux dice `pane_dead=0`; `respawn-pane` sin `-k` no lo mata. Si después muere de verdad, tmux
/// dibuja la línea con la marca REAL y la app la reconoce (con el código real).
#[test]
fn un_proceso_vivo_que_falsifica_la_linea_no_muestra_banda_y_al_morir_de_verdad_si() {
    if !have_tmux() {
        return;
    }
    let sock = format!("agmlive{}", std::process::id());
    let s = "live-0";
    start(
        &sock,
        s,
        "bash -c 'for i in 1 2 3 4 5; do echo \"[agm:falsa] proceso terminado (codigo 9)\"; echo \"[agm] proceso terminado (codigo 9)\"; done; sleep 3; echo ULTIMO; exit 5'",
        N,
    );
    assert!(wait_for(|| tmux(
        &sock,
        &["capture-pane", "-p", "-t", &format!("={s}:")]
    )
    .contains("[agm:falsa]")));
    // Spam con marcas ajenas: la app no reacciona (ni siquiera consulta) y tmux dice «vivo».
    assert_eq!(
        parse_dead(&grid(&sock, s).bottom_text(12), N),
        None,
        "otra marca no cuenta"
    );
    assert_eq!(
        tmux(
            &sock,
            &[
                "display-message",
                "-p",
                "-t",
                &format!("={s}:"),
                "#{pane_dead}"
            ]
        )
        .trim(),
        "0"
    );
    // Un respawn sin `-k` no lo relanza ni lo mata.
    let argv = agm_core::sessions::respawn_argv(&sock, s, "echo NO; sleep 20").unwrap();
    assert!(!argv.contains(&"-k".to_string()));
    let st = Command::new("tmux")
        .args(["-L", &sock, "-f", "/dev/null"])
        .args(&argv[3..])
        .status()
        .unwrap();
    assert!(!st.success(), "tmux rechaza respawnear un panel vivo");
    assert_eq!(
        tmux(&sock, &["list-panes", "-a", "-F", "#{pane_dead}"]).trim(),
        "0",
        "el proceso vivo sigue vivo"
    );
    // Muerte real: aparece la línea con SU marca (nueva aunque la pantalla ya tuviera líneas falsas) y el código 5.
    assert!(
        wait_for(|| tmux(&sock, &["list-panes", "-a", "-F", "#{pane_dead}"]).trim() == "1"),
        "el proceso muere de verdad"
    );
    // Con tmux 3.4 ~3 % de las muertes llegan sin estado ni línea (carrera conocida, ver la última prueba): solo entonces no
    // se exige la banda; con estado real, sí.
    let st = tmux(&sock, &["list-panes", "-a", "-F", "#{pane_dead_status}"]);
    if st.trim() == "5" {
        assert!(
            wait_for(|| parse_dead(&grid(&sock, s).bottom_text(2), N) == Some(Some(5))),
            "la muerte real sí muestra la banda"
        );
        assert!(tmux(&sock, &["capture-pane", "-p", "-t", &format!("={s}:")]).contains("ULTIMO"));
    } else {
        eprintln!("muerte sin estado de salida (carrera conocida de tmux): {st:?}");
    }
    let _ = tmux(&sock, &["kill-server"]);
}

/// Seguimiento QA 36 (banda intermitente): con tmux 3.4 un `exit` deja a veces (~3 %) el panel `pane_dead=1` SIN estado de
/// salida, sin dibujar la línea y sin lanzar hooks; la detección solo por la línea falla en esos casos. La consulta puntual
/// `#{pane_dead}` (la que la app lanza tras enviar una orden, cuando el panel calla) los cubre siempre: 30/30.
#[test]
fn la_consulta_pane_dead_cubre_las_muertes_sin_linea() {
    if !have_tmux() {
        return;
    }
    let sock = format!("agmbad{}", std::process::id());
    let (mut sin_linea, mut sin_consulta) = (0, 0);
    for i in 0..30 {
        let _ = tmux(&sock, &["kill-server"]);
        let s = format!("bad-{i}");
        start(&sock, &s, "bash -lc 'exec bash'", N);
        std::thread::sleep(Duration::from_millis(400));
        tmux(
            &sock,
            &["send-keys", "-t", &format!("={s}:"), "exit", "Enter"],
        );
        let dead = wait_for(|| {
            tmux(
                &sock,
                &[
                    "display-message",
                    "-p",
                    "-t",
                    &format!("={s}:"),
                    "#{pane_dead}",
                ],
            )
            .trim()
                == "1"
        });
        if !dead {
            sin_consulta += 1;
        }
        std::thread::sleep(Duration::from_millis(300));
        if parse_dead(&grid(&sock, &s).bottom_text(2), N).is_none() {
            sin_linea += 1;
        }
    }
    let _ = tmux(&sock, &["kill-server"]);
    eprintln!("muertes sin línea de tmux: {sin_linea}/30 (fallos de la consulta: {sin_consulta})");
    assert_eq!(
        sin_consulta, 0,
        "la consulta #{{pane_dead}} detecta todas las muertes"
    );
}
