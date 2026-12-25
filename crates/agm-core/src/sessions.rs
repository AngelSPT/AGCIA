//! Ciclo de vida de las sesiones tmux al cerrar una pestaña (story 19, FR-25 b) y cancelación del modo copia (FR-25 a).
//!
//! - Cerrar una pestaña mata las sesiones de TODOS sus paneles (`kill-session`, vía `wsl.rs`); cerrar la VENTANA no
//!   mata nada (persistencia). Los nombres pasan por [`valid_session`] y se pasan a tmux como `=<nombre>` por
//!   [`tmux_arg`] (coincidencia exacta; nunca en una línea de shell).
//! - [`KillTracker`] es el conjunto "en vuelo": un nombre cuyo kill no ha terminado no puede reutilizarse (una pestaña o
//!   panel nuevo con ese nombre se engancharía a la sesión moribunda). Si el kill falla o expira, el nombre sigue
//!   reservado hasta reiniciar la app y queda anotado en `pending-kill.json` (carpeta de estado): al arrancar se reintenta
//!   (solo lo anotado por la propia app, nunca "toda sesión sin pestaña": podrían ser del usuario o de `agf`).
//! - [`cancel_copy_mode`]: si un arrastre termina fuera del terminal y tmux sigue en modo copia (`#{pane_in_mode}`=1),
//!   el core lo cancela con `send-keys -X cancel` (no se envían teclas al panel).
use crate::diag::LockOk;
use crate::model::valid_session;
use crate::wsl::{exec_command, tmux_arg};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Tiempo máximo de un `wsl.exe` de kill/cancelación: si se cuelga se mata y el nombre queda reservado (no libre).
pub const KILL_TIMEOUT: Duration = Duration::from_secs(10);
/// Tiempo máximo de la consulta del proceso en primer plano al cerrar una pestaña.
pub const FG_TIMEOUT: Duration = Duration::from_secs(4);
pub const PENDING_FILE: &str = "pending-kill.json";

/// Argumentos tmux (tras `wsl.exe -d <distro> --exec`) de `kill-session`; `None` si el nombre no es válido.
pub fn kill_argv(socket: &str, session: &str) -> Option<Vec<String>> {
    valid_session(session).then(|| {
        [
            "tmux",
            "-L",
            socket,
            "kill-session",
            "-t",
            &tmux_arg(&format!("={session}")),
        ]
        .map(String::from)
        .to_vec()
    })
}

/// `respawn-pane` (SIN `-k`: tmux rechaza relanzar un panel vivo, así que un falso «muerto» no mata nada) del panel activo de la sesión con `bash -lc <línea>` (S47: «Continuar»/«Nueva» sobre un panel muerto).
/// `None` si el nombre no es válido. La línea es texto fijo más el `cmd` del usuario (`recover::launch_line`).
pub fn respawn_argv(socket: &str, session: &str, line: &str) -> Option<Vec<String>> {
    valid_session(session).then(|| {
        [
            "tmux",
            "-L",
            socket,
            "respawn-pane",
            "-t",
            &tmux_arg(&format!("={session}:")),
            "bash",
            "-lc",
            &tmux_arg(line),
        ]
        .map(String::from)
        .to_vec()
    })
}

/// Como [`respawn_argv`], y en la misma invocación renueva la marca única de la línea de «proceso terminado» del panel
/// (`set-option -p remain-on-exit-format`, QA 24 D8): cada lanzamiento tiene la suya.
pub fn respawn_argv_nonce(
    socket: &str,
    session: &str,
    line: &str,
    nonce: &str,
) -> Option<Vec<String>> {
    let mut v = respawn_argv(socket, session, line)?;
    let head: Vec<String> = [
        "tmux",
        "-L",
        socket,
        "set-option",
        "-q",
        "-p",
        "-t",
        &tmux_arg(&format!("={session}:")),
        "remain-on-exit-format",
        &tmux_arg(&crate::empty::dead_format(nonce)),
        ";",
    ]
    .map(String::from)
    .to_vec();
    v.splice(3..3, head[3..].iter().cloned());
    Some(v)
}

/// Consulta puntual `#{pane_dead} #{pane_dead_status}` del panel activo de la sesión: `Some((muerto, código))`. `None` si no
/// se pudo saber.
pub fn pane_is_dead(distro: &str, socket: &str, session: &str) -> Option<(bool, Option<i32>)> {
    if !valid_session(session) {
        return None;
    }
    let argv: Vec<String> = [
        "tmux",
        "-L",
        socket,
        "display-message",
        "-p",
        "-t",
        &tmux_arg(&format!("={session}:")),
        "#{pane_dead} #{pane_dead_status}",
    ]
    .map(String::from)
    .to_vec();
    let (st, out) = run_wsl_out(distro, &argv, FG_TIMEOUT).ok()?;
    let mut it = out.split_whitespace();
    st.success().then(|| {
        (
            it.next() == Some("1"),
            it.next().and_then(|c| c.parse().ok()),
        )
    })
}

/// Relanza el proceso de un panel muerto. `true` si tmux lo aceptó. Bloqueante: llamar desde un hilo de fondo.
pub fn respawn_pane(
    distro: &str,
    socket: &str,
    session: &str,
    line: &str,
    nonce: &str,
    log: &dyn Fn(String),
) -> bool {
    let Some(argv) = respawn_argv_nonce(socket, session, line, nonce) else {
        log(format!(
            "respawn-pane: nombre no válido {session:?}; no se ejecuta nada"
        ));
        return false;
    };
    match run_wsl(distro, &argv, KILL_TIMEOUT) {
        Ok(st) => {
            log(format!("respawn-pane ={session}: {st}"));
            st.success()
        }
        Err(e) => {
            log(format!("respawn-pane ={session}: {e}"));
            false
        }
    }
}

/// `has-session` con coincidencia exacta (sale con 1 si la sesión no existe).
pub fn has_argv(socket: &str, session: &str) -> Option<Vec<String>> {
    valid_session(session).then(|| {
        [
            "tmux",
            "-L",
            socket,
            "has-session",
            "-t",
            &tmux_arg(&format!("={session}")),
        ]
        .map(String::from)
        .to_vec()
    })
}

/// Consulta `#{pane_in_mode} #{pane_id}` del panel activo de la sesión, ampliada de forma ADITIVA (story 71) con el estado de
/// scrollback ([`agm_proto::TMUX_SCROLL_FORMAT`]: historial, posición, pantalla alternativa y alto; lo interpreta
/// [`crate::tmuxscroll::parse_scroll`]). El objetivo es `=<nombre>:` (sesión exacta, ventana actual, panel activo):
/// `=<nombre>` a secas no resuelve un panel.
pub fn probe_mode_argv(socket: &str, session: &str) -> Option<Vec<String>> {
    valid_session(session).then(|| {
        [
            "tmux",
            "-L",
            socket,
            "display-message",
            "-p",
            "-t",
            &tmux_arg(&format!("={session}:")),
            agm_proto::TMUX_SCROLL_FORMAT,
        ]
        .map(String::from)
        .to_vec()
    })
}

/// `send-keys -X cancel` dirigido al panel por su id (`%<n>`, devuelto por tmux, nunca un dato de usuario). No se usa
/// `if-shell`: su comando no hereda el `-t` y se ejecutaría contra otra sesión.
pub fn cancel_argv(socket: &str, pane_id: &str) -> Option<Vec<String>> {
    let ok = pane_id
        .strip_prefix('%')
        .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    ok.then(|| {
        [
            "tmux",
            "-L",
            socket,
            "send-keys",
            "-X",
            "-t",
            pane_id,
            "cancel",
        ]
        .map(String::from)
        .to_vec()
    })
}

/// `send-keys -X cancel` dirigido al panel activo de la sesión exacta (`=<nombre>:`), SIN consulta previa: es la vía rápida de
/// «Recuperar terminal» (una sola invocación de `wsl.exe`). `-X` envía un comando del modo, nunca teclas al programa del panel;
/// con el panel fuera de un modo tmux responde «not in a mode» (código 1) y no hace nada.
pub fn cancel_session_argv(socket: &str, session: &str) -> Option<Vec<String>> {
    valid_session(session).then(|| {
        [
            "tmux",
            "-L",
            socket,
            "send-keys",
            "-X",
            "-t",
            &tmux_arg(&format!("={session}:")),
            "cancel",
        ]
        .map(String::from)
        .to_vec()
    })
}

/// Interpreta la salida de [`probe_mode_argv`]: `Some(pane_id)` si el panel está en modo copia (`#{pane_in_mode}` = 1).
/// Admite el formato de la story 52 (`1 %5`) y el ampliado de la story 71 (`1 %5 120 7 0 40`): solo mira los dos primeros
/// campos.
pub fn parse_probe(out: &str) -> Option<String> {
    let mut it = out.trim().split(' ');
    let (m, id) = (it.next()?, it.next().filter(|s| !s.is_empty())?);
    (m == "1").then(|| id.to_string())
}

/// Ejecuta `wsl.exe -d <distro> --exec <argv>` con tiempo límite. `Err(TimedOut)` si se agota (el proceso se mata).
pub(crate) fn run_wsl(
    distro: &str,
    argv: &[String],
    timeout: Duration,
) -> std::io::Result<std::process::ExitStatus> {
    run_wsl_out(distro, argv, timeout).map(|(st, _)| st)
}

/// Como [`run_wsl`], devolviendo también la salida estándar (pequeña: se lee al terminar).
pub(crate) fn run_wsl_out(
    distro: &str,
    argv: &[String],
    timeout: Duration,
) -> std::io::Result<(std::process::ExitStatus, String)> {
    use std::io::Read;
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    let mut cmd = exec_command(distro, &refs);
    cmd.stdout(std::process::Stdio::piped());
    let mut c = cmd.spawn()?;
    let t0 = Instant::now();
    loop {
        match c.try_wait()? {
            Some(st) => {
                let mut out = String::new();
                if let Some(mut o) = c.stdout.take() {
                    let _ = o.read_to_string(&mut out);
                }
                return Ok((st, out));
            }
            None if t0.elapsed() < timeout => std::thread::sleep(Duration::from_millis(25)),
            None => {
                let _ = c.kill();
                let _ = c.wait();
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    format!("wsl.exe: tiempo agotado ({} s)", timeout.as_secs()),
                ));
            }
        }
    }
}

/// Proceso en primer plano de un panel (`#{pane_current_command}` de tmux).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaneProc {
    pub session: String,
    pub command: String,
}

/// `true` si `cmd` es un intérprete de órdenes (el panel está «en el shell», sin otro programa delante). Acepta el
/// prefijo `-` de los shells de login (`-bash`).
pub fn is_shell(cmd: &str) -> bool {
    matches!(
        cmd.trim().trim_start_matches('-'),
        "bash" | "sh" | "zsh" | "fish" | "dash" | "ksh" | "csh" | "tcsh" | "ash"
    )
}

/// Argumentos tmux (tras `wsl.exe -d <distro> --exec`) que listan nombre de sesión y proceso en primer plano de TODOS los
/// paneles del servidor del socket (una sola llamada para todos los paneles de una pestaña).
pub fn fg_argv(socket: &str) -> Vec<String> {
    [
        "tmux",
        "-L",
        socket,
        "list-panes",
        "-a",
        "-F",
        "#{session_name} #{pane_dead} #{pane_current_command}",
    ]
    .map(String::from)
    .to_vec()
}

/// Interpreta la salida de [`fg_argv`] y se queda con los paneles de `sessions`.
pub fn parse_fg(out: &str, sessions: &[String]) -> Vec<PaneProc> {
    out.lines()
        .filter_map(|l| l.split_once(' '))
        .filter(|(s, _)| sessions.iter().any(|x| x == s))
        // `pane_dead`: un panel muerto (S47, `remain-on-exit`) ya no tiene proceso en primer plano: se cierra sin preguntar.
        .filter_map(|(s, rest)| rest.split_once(' ').map(|(dead, c)| (s, dead, c)))
        .filter(|(_, dead, _)| *dead != "1")
        .map(|(s, _, c)| PaneProc {
            session: s.to_string(),
            command: c.trim().to_string(),
        })
        .collect()
}

/// Procesos en primer plano de los paneles de `sessions` (story 23, S42). Sin servidor tmux no hay paneles: lista
/// vacía. `Err` si `wsl.exe` no responde a tiempo: quien llama decide (la UI pregunta por precaución).
pub fn foreground_commands(
    distro: &str,
    socket: &str,
    sessions: &[String],
    log: &dyn Fn(String),
) -> Result<Vec<PaneProc>, String> {
    match run_wsl_out(distro, &fg_argv(socket), FG_TIMEOUT) {
        Ok((st, out)) if st.success() => Ok(parse_fg(&out, sessions)),
        Ok((st, _)) => {
            log(format!(
                "proceso en primer plano: {st} (sin servidor tmux: no hay paneles vivos)"
            ));
            Ok(Vec::new())
        }
        Err(e) => {
            log(format!("proceso en primer plano: {e}"));
            Err(e.to_string())
        }
    }
}

/// Mata la sesión con `kill-session`. `true` = la sesión ya no existe (se mató, o ya no estaba). `false` = fallo o
/// tiempo agotado (la sesión puede seguir viva). `log` recibe el detalle.
pub fn kill_session(distro: &str, socket: &str, session: &str, log: &dyn Fn(String)) -> bool {
    let (Some(kill), Some(has)) = (kill_argv(socket, session), has_argv(socket, session)) else {
        log(format!(
            "kill-session: nombre no válido {session:?}; no se ejecuta nada"
        ));
        return false;
    };
    match run_wsl(distro, &kill, KILL_TIMEOUT) {
        Ok(st) if st.success() => {
            log(format!("kill-session ={session}: ok"));
            true
        }
        Ok(st) => {
            // p. ej. "can't find session" (ya muerta) o servidor tmux inexistente: has-session sale con 1
            let gone = matches!(run_wsl(distro, &has, KILL_TIMEOUT), Ok(h) if h.code() == Some(1));
            log(format!(
                "kill-session ={session}: {st}; ya no existe: {gone}"
            ));
            gone
        }
        Err(e) => {
            log(format!("kill-session ={session}: {e}"));
            false
        }
    }
}

/// Cancela el modo copia de la sesión SOLO si `#{pane_in_mode}` es 1 (consulta + `send-keys -X cancel`, ver
/// [`probe_mode_argv`]). `true` = la sesión no está en modo copia al terminar (ya no lo estaba, o se canceló).
pub fn cancel_copy_mode(distro: &str, socket: &str, session: &str, log: &dyn Fn(String)) -> bool {
    let Some(probe) = probe_mode_argv(socket, session) else {
        log(format!(
            "cancel modo copia: nombre no válido {session:?}; no se ejecuta nada"
        ));
        return false;
    };
    let out = match run_wsl_out(distro, &probe, KILL_TIMEOUT) {
        Ok((st, out)) if st.success() => out,
        Ok((st, _)) => {
            log(format!("cancel modo copia ={session}: consulta {st}"));
            return false;
        }
        Err(e) => {
            log(format!("cancel modo copia ={session}: {e}"));
            return false;
        }
    };
    let Some(pane) = parse_probe(&out) else {
        log(format!(
            "cancel modo copia ={session}: pane_in_mode=0, nada que cancelar"
        ));
        return true;
    };
    let Some(cancel) = cancel_argv(socket, &pane) else {
        log(format!(
            "cancel modo copia ={session}: id de panel inesperado {pane:?}; no se ejecuta nada"
        ));
        return false;
    };
    match run_wsl(distro, &cancel, KILL_TIMEOUT) {
        Ok(st) => {
            log(format!("cancel modo copia ={session} {pane}: {st}"));
            st.success()
        }
        Err(e) => {
            log(format!("cancel modo copia ={session} {pane}: {e}"));
            false
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Story 52 (FR-37): «Recuperar terminal» e indicador de modo copia.
// ---------------------------------------------------------------------------------------------

/// `list-clients` de la sesión exacta: un `#{client_pid}` por línea (sale con error si la sesión no existe).
pub fn clients_argv(socket: &str, session: &str) -> Option<Vec<String>> {
    valid_session(session).then(|| {
        [
            "tmux",
            "-L",
            socket,
            "list-clients",
            "-t",
            &tmux_arg(&format!("={session}")),
            "-F",
            "#{client_pid}",
        ]
        .map(String::from)
        .to_vec()
    })
}

/// Número de clientes de la salida de [`clients_argv`] (líneas no vacías).
pub fn parse_clients(out: &str) -> usize {
    out.lines().filter(|l| !l.trim().is_empty()).count()
}

/// Estado del cliente tmux de un panel tras [`recover_session`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientState {
    /// Hay `n` clientes adjuntos a la sesión (≥ 1).
    Attached(usize),
    /// La sesión existe y ningún cliente está adjunto (el de la app murió): hay que reenganchar.
    Detached,
    /// La sesión ya no existe en tmux: reenganchar crearía OTRA sesión, así que no se hace.
    SessionGone,
    /// No se pudo saber (`wsl.exe` falló o expiró).
    Unknown,
}

/// Resultado del paso en hilo de fondo de «Recuperar terminal».
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecoverReport {
    /// La sesión no está en modo copia al terminar (ya no lo estaba, o se canceló).
    pub copy_mode_clear: bool,
    pub client: ClientState,
}

/// ¿Debe la app reenganchar el panel (`new -A` a la MISMA sesión)? Sí si su cliente murió (`exited`: evento de salida de la
/// ConPTY) o tmux no ve ningún cliente en la sesión, y la sesión existe. Con la sesión desaparecida o sin saberlo, no.
pub fn needs_reattach(exited: bool, client: ClientState) -> bool {
    match client {
        ClientState::Detached => true,
        ClientState::Attached(_) => exited,
        ClientState::SessionGone | ClientState::Unknown => false,
    }
}

/// `Some(true)` si el panel activo de la sesión está en modo copia (`#{pane_in_mode}`=1); `None` si no se pudo consultar.
/// Consulta puntual para el indicador (nunca periódica).
pub fn probe_copy_mode(distro: &str, socket: &str, session: &str) -> Option<bool> {
    let argv = probe_mode_argv(socket, session)?;
    match run_wsl_out(distro, &argv, KILL_TIMEOUT) {
        Ok((st, out)) if st.success() => Some(parse_probe(&out).is_some()),
        _ => None,
    }
}

/// Cliente(s) tmux de la sesión: `Attached(n)`, `Detached` (existe sin clientes), `SessionGone` o `Unknown`.
pub fn client_state(
    distro: &str,
    socket: &str,
    session: &str,
    log: &dyn Fn(String),
) -> ClientState {
    let Some(argv) = clients_argv(socket, session) else {
        return ClientState::Unknown;
    };
    match run_wsl_out(distro, &argv, KILL_TIMEOUT) {
        Ok((st, out)) if st.success() => match parse_clients(&out) {
            0 => ClientState::Detached,
            n => ClientState::Attached(n),
        },
        Ok(_) => {
            // `list-clients` falla si la sesión no existe (o no hay servidor): se distingue con `has-session`.
            let Some(has) = has_argv(socket, session) else {
                return ClientState::Unknown;
            };
            match run_wsl(distro, &has, KILL_TIMEOUT) {
                Ok(st) if st.success() => ClientState::Unknown,
                Ok(_) => ClientState::SessionGone,
                Err(e) => {
                    log(format!("recuperar ={session}: has-session: {e}"));
                    ClientState::Unknown
                }
            }
        }
        Err(e) => {
            log(format!("recuperar ={session}: list-clients: {e}"));
            ClientState::Unknown
        }
    }
}

/// Paso en hilo de fondo de «Recuperar terminal» (FR-37, §10.1 c): saca la sesión del modo copia ([`cancel_copy_mode`]:
/// consulta + `send-keys -X cancel`, nunca teclas al panel) y comprueba su cliente. NUNCA `kill-session`.
pub fn recover_session(
    distro: &str,
    socket: &str,
    session: &str,
    log: &dyn Fn(String),
) -> RecoverReport {
    // Dos invocaciones de `wsl.exe` en paralelo (cada una tarda ~0,5 s en algunos equipos): la cancelación directa y la
    // comprobación del cliente. Solo si la cancelación directa falla (no estaba en modo copia, o la sesión no existe) se
    // consulta `#{pane_in_mode}` para saber si el panel quedó libre.
    let (client, copy_mode_clear) = std::thread::scope(|sc| {
        let c = sc.spawn(|| client_state(distro, socket, session, &|_| {}));
        let copy =
            match cancel_session_argv(socket, session).map(|a| run_wsl(distro, &a, KILL_TIMEOUT)) {
                Some(Ok(st)) if st.success() => true,
                Some(_) => cancel_copy_mode(distro, socket, session, log),
                None => false,
            };
        (c.join().unwrap_or(ClientState::Unknown), copy)
    });
    log(format!(
        "recuperar ={session}: modo copia libre={copy_mode_clear}, cliente={client:?}"
    ));
    RecoverReport {
        copy_mode_clear,
        client,
    }
}

// ---------------------------------------------------------------------------------------------
// Story 30 (QA 29 D5): casar una sesión de Claude con el panel de tmux donde corre.
// ---------------------------------------------------------------------------------------------

/// Script FIJO (el socket va como argumento posicional, nunca en la línea): pares `<sesión> <pid del proceso del panel>` de todos los
/// paneles del servidor, `---` y la tabla de procesos `<pid> <ppid>`.
const LOCATE_SCRIPT: &str = "tmux -L \"$1\" list-panes -a -F '#{session_name} #{pane_pid}' 2>/dev/null; echo ---; ps -eo pid=,ppid=";

/// Argumentos (tras `wsl.exe -d <distro> --exec`) de la consulta de [`pane_of_pid`]; `None` si el socket no es un nombre válido.
pub fn locate_argv(socket: &str) -> Option<Vec<String>> {
    valid_session(socket).then(|| {
        ["sh", "-c", LOCATE_SCRIPT, "sh", socket]
            .map(String::from)
            .to_vec()
    })
}

/// Con la salida de [`locate_argv`], la sesión tmux cuyo panel es ancestro (o el propio proceso) de `pid`. El `pid` del listado de
/// `claude agents` es el de `claude` (o un descendiente del shell del panel); se sube por `ppid` hasta dar con el `pane_pid` de un panel.
/// `None` si no pertenece a ningún panel de ese servidor (p. ej. una sesión de `claude` en otro terminal).
pub fn pane_of_pid(out: &str, pid: u32) -> Option<String> {
    let (panes, procs) = out.split_once("---")?;
    let panes: Vec<(&str, u32)> = panes
        .lines()
        .filter_map(|l| l.rsplit_once(' '))
        .filter_map(|(s, p)| Some((s, p.trim().parse().ok()?)))
        .collect();
    let ppid: std::collections::HashMap<u32, u32> = procs
        .lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
        })
        .collect();
    let mut cur = pid;
    for _ in 0..64 {
        if let Some((s, _)) = panes.iter().find(|(_, p)| *p == cur) {
            return Some((*s).to_string());
        }
        match ppid.get(&cur) {
            Some(&up) if up != cur && up > 1 => cur = up,
            _ => return None,
        }
    }
    None
}

/// Sesión tmux del panel donde corre el proceso `pid` (una consulta `wsl.exe`, con tope). Bloqueante: llamar desde un hilo de fondo.
pub fn locate_pane(distro: &str, socket: &str, pid: u32) -> Option<String> {
    let argv = locate_argv(socket)?;
    let (st, out) = run_wsl_out(distro, &argv, FG_TIMEOUT).ok()?;
    st.success().then(|| pane_of_pid(&out, pid)).flatten()
}

// Story 172 (FR-117). El único dato que recibe el script es el socket validado.
// Los separadores de tmux son tabuladores literales. `comm` no incluye argumentos ni prompts.
const VERIFY_SCRIPT: &str = concat!(
    "tmux -L \"$1\" list-panes -a -F '",
    "#{session_name}\t#{pane_dead}\t#{pane_in_mode}\t#{pane_current_path}\t#{pane_current_command}\t#{pane_pid}'",
    " && echo --- && ps -eo pid=,ppid=,pgid=,tpgid=,state=,comm= && echo END",
);

fn verify_argv(socket: &str) -> Option<[&str; 5]> {
    valid_session(socket).then_some(["sh", "-c", VERIFY_SCRIPT, "sh", socket])
}

fn normalized_wsl_path(path: &str) -> Option<Vec<&str>> {
    if !path.starts_with('/') || path.contains('\\') || path.chars().any(char::is_control) {
        return None;
    }
    // Resolver «..» de forma léxica no es fiable si hay enlaces simbólicos.
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => return None,
            _ => parts.push(part),
        }
    }
    Some(parts)
}

#[derive(Clone, Copy)]
enum VerifyTarget<'a> {
    Shell(&'a str),
    Agent(u32, crate::claude::AgentId),
}

struct VerifyPane<'a> {
    session: &'a str,
    ready: bool,
    cwd: &'a str,
    command: &'a str,
    pid: u32,
}

struct VerifyProcess<'a> {
    parent: u32,
    group: u32,
    foreground: i32,
    live: bool,
    command: &'a str,
}

/// Identifica el agente por su ejecutable en primer plano, sin inferirlo de la etiqueta.
pub fn command_agent(command: &str) -> Option<crate::claude::AgentId> {
    use crate::claude::AgentId;
    match command.rsplit('/').next()? {
        "claude" => Some(AgentId::Claude),
        "agy" | "antigravity" => Some(AgentId::Antigravity),
        _ => crate::agents::fg_agent(command),
    }
}

fn parse_verification(
    out: &str,
) -> Option<(
    Vec<VerifyPane<'_>>,
    std::collections::HashMap<u32, VerifyProcess<'_>>,
)> {
    let mut lines = out.lines();
    if lines.next_back()? != "END" {
        return None;
    }
    let mut panes = Vec::new();
    for line in lines.by_ref().take_while(|line| *line != "---") {
        let mut fields = line.split('\t');
        let session = fields.next()?;
        let (dead, mode) = (fields.next()?, fields.next()?);
        panes.push(VerifyPane {
            session,
            ready: dead == "0" && mode == "0",
            cwd: fields.next()?,
            command: fields.next()?,
            pid: fields.next()?.parse().ok()?,
        });
        if fields.next().is_some() {
            return None;
        }
    }
    let mut processes = std::collections::HashMap::new();
    for line in lines {
        let mut fields = line.split_ascii_whitespace();
        let pid: u32 = fields.next()?.parse().ok()?;
        let process = VerifyProcess {
            parent: fields.next()?.parse().ok()?,
            group: fields.next()?.parse().ok()?,
            foreground: fields.next()?.parse().ok()?,
            live: matches!(fields.next()?, "S" | "R"),
            // Otros procesos del sistema pueden tener un nombre con espacios.
            command: fields
                .next()
                .filter(|_| fields.next().is_none())
                .unwrap_or(""),
        };
        if processes.insert(pid, process).is_some() {
            return None;
        }
    }
    Some((panes, processes))
}

fn verified_data(out: &str, cwd: &str, target: VerifyTarget<'_>) -> Option<String> {
    let (panes, processes) = parse_verification(out)?;
    // Para un agente la identidad es su PID. Dos sesiones distintas pueden compartir cwd.
    let pane = match target {
        VerifyTarget::Shell(name) => panes.iter().find(|p| p.session == name)?,
        VerifyTarget::Agent(pid, agent) => {
            let process = processes.get(&pid)?;
            if pid <= 1
                || process.group <= 1
                || process.group != u32::try_from(process.foreground).ok()?
            {
                return None;
            }
            let mut current = pid;
            let mut seen = HashSet::new();
            let pane = loop {
                let ancestor = processes.get(&current)?;
                if !seen.insert(current)
                    || !ancestor.live
                    || ancestor.foreground != process.foreground
                {
                    return None;
                }
                if let Some(pane) = panes.iter().find(|p| p.pid == current) {
                    break pane;
                }
                current = ancestor.parent;
            };
            // Un envoltorio Node puede ser el líder del grupo. Debe haber al menos
            // una identificación explícita del proveedor, sin contradicciones.
            let leader = processes.get(&process.group)?;
            let commands = [process.command, leader.command, pane.command];
            if !seen.contains(&process.group)
                || leader.group != process.group
                || (process.command == "node" && pid != process.group)
                || commands.iter().all(|&cmd| cmd == "node")
                || commands
                    .iter()
                    .any(|&cmd| cmd != "node" && command_agent(cmd) != Some(agent))
            {
                return None;
            }
            pane
        }
    };
    if !pane.ready
        || !valid_session(pane.session)
        || pane.pid <= 1
        || normalized_wsl_path(pane.cwd)? != normalized_wsl_path(cwd)?
        // Incluye paneles muertos, en modo copia, en otras carpetas y ventanas enlazadas.
        || panes.iter().filter(|p| p.session == pane.session || p.pid == pane.pid).count() != 1
    {
        return None;
    }
    if let VerifyTarget::Shell(_) = target {
        let shell = processes.get(&pane.pid)?;
        if !shell.live
            || !is_shell(pane.command)
            || pane.command.trim_start_matches('-') != shell.command.trim_start_matches('-')
            || shell.group != pane.pid
            || shell.group != u32::try_from(shell.foreground).ok()?
            // Un shell sin control de trabajos puede compartir el grupo con un programa.
            || processes.values().filter(|p| p.group == shell.group).count() != 1
        {
            return None;
        }
    }
    Some(pane.session.to_string())
}

fn verify_destination(
    distro: &str,
    socket: &str,
    cwd: &str,
    target: VerifyTarget<'_>,
) -> Option<String> {
    let argv = verify_argv(socket)?;
    // La tabla de procesos puede llenar la tubería de Windows antes de que termine wsl.exe.
    // A diferencia de run_wsl_out, exec drena la salida mientras espera, con tope y timeout.
    let out = agm_git::exec(exec_command(distro, &argv), FG_TIMEOUT, 4 * 1024 * 1024).ok()?;
    if !out.status.success() || out.truncated {
        return None;
    }
    verified_data(std::str::from_utf8(&out.stdout).ok()?, cwd, target)
}

/// Comprueba que la sesión tiene un único panel en la carpeta prevista y su shell está libre.
pub fn verified_shell(distro: &str, socket: &str, session: &str, cwd: &str) -> bool {
    valid_session(session)
        && verify_destination(distro, socket, cwd, VerifyTarget::Shell(session)).is_some()
}

/// Devuelve la sesión del agente vivo en primer plano si se puede identificar sin ambigüedad.
pub fn verified_agent_pane(
    distro: &str,
    socket: &str,
    pid: u32,
    cwd: &str,
    agent: crate::claude::AgentId,
) -> Option<String> {
    verify_destination(distro, socket, cwd, VerifyTarget::Agent(pid, agent))
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct PendingEntry {
    socket: String,
    session: String,
}

#[derive(Default)]
struct Inner {
    /// Nombres cuyo kill no ha terminado con éxito (en curso, fallido o heredado de `pending-kill.json`).
    inflight: HashSet<String>,
    /// Lo anotado en disco (todos los sockets: no se pisan las entradas de otro socket).
    pending: Vec<PendingEntry>,
}

/// Conjunto "en vuelo" de sesiones en cierre + su anotación persistente.
pub struct KillTracker {
    socket: String,
    file: Option<PathBuf>,
    inner: Mutex<Inner>,
}

impl KillTracker {
    /// `dir`: carpeta de estado donde anotar los kills pendientes (`None` = sin persistencia). Lo anotado de un arranque
    /// anterior para este `socket` queda reservado hasta que [`retry_pending`] lo resuelva.
    pub fn new(socket: &str, dir: Option<&Path>) -> Arc<Self> {
        let file = dir.map(|d| d.join(PENDING_FILE));
        let pending: Vec<PendingEntry> = file
            .as_ref()
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let inflight = pending
            .iter()
            .filter(|e| e.socket == socket && valid_session(&e.session))
            .map(|e| e.session.clone())
            .collect();
        Arc::new(KillTracker {
            socket: socket.to_string(),
            file,
            inner: Mutex::new(Inner { inflight, pending }),
        })
    }

    /// Nombres que no pueden reutilizarse ahora mismo.
    pub fn reserved(&self) -> Vec<String> {
        self.inner.lock_ok().inflight.iter().cloned().collect()
    }

    pub fn is_reserved(&self, session: &str) -> bool {
        self.inner.lock_ok().inflight.contains(session)
    }

    fn save(&self, g: &Inner) {
        if let Some(f) = &self.file {
            let tmp = f.with_extension("tmp");
            if let Ok(b) = serde_json::to_vec(&g.pending) {
                if std::fs::write(&tmp, b).is_ok() {
                    let _ = std::fs::rename(&tmp, f);
                }
            }
        }
    }

    /// Reserva `session` y la anota. `false` si el nombre no es válido (no se mata nada con él).
    fn begin(&self, session: &str) -> bool {
        if !valid_session(session) {
            return false;
        }
        let mut g = self.inner.lock_ok();
        g.inflight.insert(session.to_string());
        let e = PendingEntry {
            socket: self.socket.clone(),
            session: session.to_string(),
        };
        if !g.pending.contains(&e) {
            g.pending.push(e);
            self.save(&g);
        }
        true
    }

    /// El kill terminó: con éxito se libera el nombre y se borra la anotación; si no, sigue reservado y anotado.
    fn finish(&self, session: &str, gone: bool) {
        if !gone {
            return;
        }
        let mut g = self.inner.lock_ok();
        g.inflight.remove(session);
        let (socket, before) = (self.socket.clone(), g.pending.len());
        g.pending
            .retain(|e| !(e.socket == socket && e.session == session));
        if g.pending.len() != before {
            self.save(&g);
        }
    }

    /// Entradas anotadas para este socket (reintento al arrancar).
    fn pending_for_socket(&self) -> Vec<String> {
        self.inner
            .lock_ok()
            .pending
            .iter()
            .filter(|e| e.socket == self.socket)
            .map(|e| e.session.clone())
            .collect()
    }
}

/// Función que mata una sesión por nombre; `true` = ya no existe.
pub type Killer = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// Resultado de [`close_sessions`].
pub struct Closing {
    /// Un hilo por sesión aceptada (los tests lo esperan; la app los suelta).
    pub handles: Vec<std::thread::JoinHandle<()>>,
    /// Nombres no válidos: no se mata nada con ellos.
    pub rejected: Vec<String>,
}

/// Cierra una pestaña: reserva los nombres (síncrono, ANTES de volver: una pestaña nueva abierta justo después no puede
/// reutilizarlos) y lanza un `kill` por sesión en hilos propios (el hilo de UI no espera a `wsl.exe`).
pub fn close_sessions(
    tracker: &Arc<KillTracker>,
    sessions: Vec<String>,
    killer: Killer,
) -> Closing {
    let mut seen = HashSet::new();
    let (mut handles, mut rejected) = (vec![], vec![]);
    for s in sessions.into_iter().filter(|s| seen.insert(s.clone())) {
        if !tracker.begin(&s) {
            rejected.push(s);
            continue;
        }
        let (t, k) = (tracker.clone(), killer.clone());
        handles.push(std::thread::spawn(move || {
            let gone = k(&s);
            t.finish(&s, gone);
        }));
    }
    Closing { handles, rejected }
}

/// Al arrancar: reintenta los kills anotados y fallidos de una ejecución anterior. `protected`: sesiones de las pestañas y
/// paneles restaurados; una de ellas nunca se mata (se borra la anotación). Devuelve los hilos lanzados.
pub fn retry_pending(
    tracker: &Arc<KillTracker>,
    protected: &[String],
    killer: Killer,
) -> Vec<std::thread::JoinHandle<()>> {
    let mut handles = vec![];
    for s in tracker.pending_for_socket() {
        if protected.contains(&s) || !valid_session(&s) {
            tracker.finish(&s, true); // no es una sesión que matar: se libera el nombre y se borra la anotación
            continue;
        }
        let (t, k) = (tracker.clone(), killer.clone());
        handles.push(std::thread::spawn(move || {
            let gone = k(&s);
            t.finish(&s, gone);
        }));
    }
    handles
}

#[cfg(test)]
mod tests {
    #[test]
    fn shell_o_programa_en_primer_plano() {
        for sh in ["bash", "-bash", "zsh", "sh", "fish"] {
            assert!(super::is_shell(sh), "{sh}");
        }
        for p in [
            "claude", "node", "vim", "2.1.330", "python3", "sleep", "bashful",
        ] {
            assert!(!super::is_shell(p), "{p}");
        }
        let out = "a-0 0 bash\na-1 0 claude\nb-0 0 vim\nraro\nc-0 0 -bash\na-2 1 claude\n";
        let r = super::parse_fg(
            out,
            &["a-0".into(), "a-1".into(), "c-0".into(), "a-2".into()],
        );
        assert_eq!(r.len(), 3, "el panel muerto (a-2) no cuenta");
        assert_eq!(
            r[1],
            super::PaneProc {
                session: "a-1".into(),
                command: "claude".into()
            }
        );
        assert!(super::fg_argv("agm").contains(&"-a".to_string()));
    }

    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn sesion_de_claude_casada_con_su_panel_por_pid() {
        // dos paneles `claude` de una pestaña: `p-0` (shell 100 -> claude 101) y `p-1` (shell 200 -> node 201 -> claude 202)
        let out = "p-0 100\np-1 200\notro-0 300\n---\n    1     0\n  100     1\n  101   100\n  200     1\n  201   200\n  202   201\n  300     1\n  999     1\n";
        assert_eq!(pane_of_pid(out, 101).as_deref(), Some("p-0"));
        assert_eq!(pane_of_pid(out, 202).as_deref(), Some("p-1"));
        assert_eq!(
            pane_of_pid(out, 100).as_deref(),
            Some("p-0"),
            "el propio proceso del panel (claude lanzado con exec)"
        );
        assert_eq!(
            pane_of_pid(out, 999),
            None,
            "claude en otro terminal: no es de ningún panel"
        );
        assert_eq!(pane_of_pid(out, 12345), None);
        assert_eq!(pane_of_pid("sin separador", 101), None);
        // ciclo defensivo en la tabla de procesos
        assert_eq!(pane_of_pid("p-0 5\n---\n7 8\n8 7\n", 7), None);
    }

    #[test]
    fn consulta_de_paneles_solo_con_socket_valido_y_script_fijo() {
        let a = locate_argv("agm").unwrap();
        assert_eq!(&a[..2], ["sh", "-c"]);
        assert_eq!(a.last().unwrap(), "agm");
        assert!(
            !a[2].contains("agm"),
            "el socket va como argumento posicional, nunca dentro del script"
        );
        for h in HOSTILE {
            assert!(locate_argv(h).is_none(), "{h:?}");
        }
    }

    #[test]
    fn verifica_consulta_sin_argumentos_de_procesos_y_con_tabuladores_reales() {
        let argv = verify_argv("agm_172").unwrap();
        assert_eq!(argv, ["sh", "-c", VERIFY_SCRIPT, "sh", "agm_172"]);
        assert!(VERIFY_SCRIPT.contains(
            "list-panes -a -F '#{session_name}\t#{pane_dead}\t#{pane_in_mode}\t#{pane_current_path}\t#{pane_current_command}\t#{pane_pid}'"
        ));
        assert!(VERIFY_SCRIPT.ends_with("ps -eo pid=,ppid=,pgid=,tpgid=,state=,comm= && echo END"));
        assert!(!VERIFY_SCRIPT.contains("agm_172"));
        for socket in HOSTILE {
            assert!(verify_argv(socket).is_none(), "{socket:?}");
        }
    }

    // Salida tmux + ps. Dos conversaciones con el mismo proveedor y cwd, una de
    // ellas bajo Node, un shell en reposo y otro panel muerto en la misma ruta.
    const VERIFY_SAMPLE: &str = concat!(
        "p-0\t0\t0\t/home/á/Mi app\tcodex\t100\n",
        "p-1\t0\t0\t/home/á/Mi app\tnode\t200\n",
        "p-2\t0\t0\t/home/á/Mi app\t-bash\t300\n",
        "otra\t1\t0\t\t\t400\n",
        "---\n",
        "      1       0       1      -1 S init\n",
        "     99       1      99      -1 S tmux: server\n",
        "    100      99     100     101 S bash\n",
        "    101     100     101     101 R codex\n",
        "    200      99     200     201 S bash\n",
        "    201     200     201     201 S node\n",
        "    202     201     201     201 S codex\n",
        "    300      99     300     300 S bash\n",
        "END\n",
    );
    const VERIFY_CWD: &str = "/home/á/Mi app";

    #[test]
    fn verifica_por_pid_dos_conversaciones_con_la_misma_carpeta_y_proveedor() {
        use crate::claude::AgentId::Codex;
        for (pid, session) in [(101, "p-0"), (202, "p-1")] {
            assert_eq!(
                verified_data(
                    VERIFY_SAMPLE,
                    "/home//á/./Mi app/",
                    VerifyTarget::Agent(pid, Codex)
                )
                .as_deref(),
                Some(session)
            );
        }
        for pid in [0, 1, 100, 201, 300, 888] {
            assert_eq!(
                verified_data(VERIFY_SAMPLE, VERIFY_CWD, VerifyTarget::Agent(pid, Codex)),
                None
            );
        }
    }

    #[test]
    fn verifica_proveedor_del_agente_incluso_si_es_el_proceso_del_panel() {
        use crate::claude::AgentId::*;
        for (agent, cmd) in [
            (Claude, "claude"),
            (Codex, "codex-cli"),
            (OpenCode, "opencode"),
            (Antigravity, "agy"),
            (Antigravity, "antigravity"),
            (Gemini, "gemini-cli"),
        ] {
            let out =
                format!("p\t0\t0\t/\t{cmd}\t34\r\n---\r\n  34  12  34  34 S {cmd}\r\nEND\r\n");
            for expected in [Claude, Codex, OpenCode, Antigravity, Gemini] {
                assert_eq!(
                    verified_data(&out, "/", VerifyTarget::Agent(34, expected)).as_deref(),
                    (agent == expected).then_some("p"),
                    "{cmd} / {expected:?}"
                );
            }
            assert_eq!(verified_data(&out, "/", VerifyTarget::Shell("p")), None);
        }
    }

    #[test]
    fn verifica_rechaza_agente_terminado_en_segundo_plano_o_sin_ascendencia() {
        let target = VerifyTarget::Agent(101, crate::claude::AgentId::Codex);
        for (before, after) in [
            ("    101     100     101     101 R codex\n", ""),
            ("101 R codex", "101 Z codex"),
            ("101 R codex", "101 T codex"),
            ("101 R codex", "101 S vim"),
            ("101 R codex", "101 S codex otro"),
            ("101 R codex", "100 R codex"),
            ("101 R codex", " -1 R codex"),
            ("101     100", "101      99"),
            ("101     100", "101     101"),
            ("101 S bash", "100 S bash"),
            ("\tcodex\t100", "\tbash\t100"),
            ("\tcodex\t100", "\tgemini\t100"),
        ] {
            let out = VERIFY_SAMPLE.replace(before, after);
            assert_ne!(out, VERIFY_SAMPLE);
            assert_eq!(
                verified_data(&out, VERIFY_CWD, target),
                None,
                "{before} -> {after}"
            );
        }
    }

    #[test]
    fn verifica_lider_del_grupo_y_ventanas_enlazadas() {
        let target = VerifyTarget::Agent(202, crate::claude::AgentId::Codex);
        for bad in [
            VERIFY_SAMPLE.replace("201 S node", "201 S vim"),
            VERIFY_SAMPLE.replace("201 S node", "201 S gemini"),
            VERIFY_SAMPLE.replace("201     201 S node", "200     201 S node"),
            VERIFY_SAMPLE.replace("201 S codex", "201 S node"),
            format!("enlace\t0\t0\t{VERIFY_CWD}\tnode\t200\n{VERIFY_SAMPLE}"),
        ] {
            assert_eq!(verified_data(&bad, VERIFY_CWD, target), None);
        }
    }

    #[test]
    fn verifica_tarea_exige_shell_seleccionado_y_grupo_libre() {
        let target = VerifyTarget::Shell("p-2");
        assert_eq!(
            verified_data(VERIFY_SAMPLE, VERIFY_CWD, target).as_deref(),
            Some("p-2")
        );
        for session in ["p", "p-0", "p-1", "otra", "ausente"] {
            assert_eq!(
                verified_data(VERIFY_SAMPLE, VERIFY_CWD, VerifyTarget::Shell(session)),
                None
            );
        }
        for (before, after) in [
            ("-bash", "vim"),
            ("300 S bash", "300 S agy"),
            ("300 S bash", "301 S bash"),
            ("300 S bash", "300 T bash"),
            ("END", "    301 300 300 300 S sleep\nEND"),
            ("END", "    300 1 300 300 S bash\nEND"),
        ] {
            let out = VERIFY_SAMPLE.replace(before, after);
            assert_ne!(out, VERIFY_SAMPLE);
            assert_eq!(verified_data(&out, VERIFY_CWD, target), None, "{after}");
        }
    }

    #[test]
    fn verifica_rechaza_panel_ambiguo_muerto_en_modo_copia_o_cwd_distinto() {
        for (session, target) in [
            (
                "p-0",
                VerifyTarget::Agent(101, crate::claude::AgentId::Codex),
            ),
            ("p-2", VerifyTarget::Shell("p-2")),
        ] {
            for cwd in [
                "/home/á/mi app",
                "/home/á/Mi app/sub",
                "/home/á/Mi app ",
                "Mi app",
                "/home/á/Mi app/../Mi app",
            ] {
                assert_eq!(verified_data(VERIFY_SAMPLE, cwd, target), None, "{cwd:?}");
            }
            for bad in [
                VERIFY_SAMPLE.replace(&format!("{session}\t0\t0"), &format!("{session}\t1\t0")),
                VERIFY_SAMPLE.replace(&format!("{session}\t0\t0"), &format!("{session}\t0\t1")),
                VERIFY_SAMPLE.replace("otra\t", &format!("{session}\t")),
                VERIFY_SAMPLE.replace('\t', "\\t"),
                VERIFY_SAMPLE.replace("---\n", ""),
                VERIFY_SAMPLE.replace("END\n", ""),
                format!("{session}\t0\t0\t/otro\tbash\t700\n{VERIFY_SAMPLE}"),
            ] {
                assert_eq!(verified_data(&bad, VERIFY_CWD, target), None);
            }
        }
    }

    const HOSTILE: &[&str] = &[
        "a;b",
        "$(touch /tmp/X)",
        "x y",
        "`id`",
        "a\"b",
        "#(id)-1",
        "p;",
        "",
        "a:b",
        "a.b",
        "ñ",
    ];

    #[test]
    fn recuperar_argv_y_decision_de_reenganche() {
        let c = clients_argv("agm", "p3-1").unwrap();
        assert_eq!(
            &c[3..],
            ["list-clients", "-t", "=p3-1", "-F", "#{client_pid}"]
        );
        assert!(
            clients_argv("agm", "x;kill-server").is_none() && clients_argv("agm", "").is_none()
        );
        let c = cancel_session_argv("agm", "p3-1").unwrap();
        assert_eq!(&c[3..], ["send-keys", "-X", "-t", "=p3-1:", "cancel"]);
        assert!(
            cancel_session_argv("agm", "x;kill-server").is_none()
                && cancel_session_argv("agm", "").is_none()
        );
        assert_eq!(
            (
                parse_clients(""),
                parse_clients("12\n"),
                parse_clients("12\n34\n\n")
            ),
            (0, 1, 2)
        );
        use ClientState::*;
        assert!(needs_reattach(false, Detached) && needs_reattach(true, Detached));
        assert!(
            needs_reattach(true, Attached(1)),
            "salida de la ConPTY aunque tmux aún vea un cliente"
        );
        assert!(!needs_reattach(false, Attached(1)));
        assert!(!needs_reattach(true, SessionGone), "no se crea otra sesión");
        assert!(!needs_reattach(true, Unknown) && !needs_reattach(false, Unknown));
    }

    #[test]
    fn argv_de_kill_y_cancel_solo_con_nombres_validos() {
        assert_eq!(
            kill_argv("agm", "p3-1").unwrap(),
            ["tmux", "-L", "agm", "kill-session", "-t", "=p3-1"]
        );
        assert_eq!(has_argv("agm", "p3-1").unwrap().last().unwrap(), "=p3-1");
        let c = probe_mode_argv("agm", "p3-1").unwrap();
        assert_eq!(&c[3..], ["display-message", "-p", "-t", "=p3-1:", "#{pane_in_mode} #{pane_id} #{history_size} #{scroll_position} #{alternate_on} #{pane_height}"]);
        assert_eq!(
            cancel_argv("agm", "%12").unwrap(),
            [
                "tmux",
                "-L",
                "agm",
                "send-keys",
                "-X",
                "-t",
                "%12",
                "cancel"
            ]
        );
        for h in HOSTILE {
            assert!(
                kill_argv("agm", h).is_none()
                    && has_argv("agm", h).is_none()
                    && probe_mode_argv("agm", h).is_none(),
                "{h:?}"
            );
        }
        for bad in ["", "%", "12", "%1;x", "%1 2", "$(id)", "%-1", "=a-0:"] {
            assert!(cancel_argv("agm", bad).is_none(), "{bad:?}");
        }
        assert_eq!(parse_probe("1 %5\n"), Some("%5".into()));
        assert_eq!(parse_probe("0 %5\n"), None);
        assert_eq!(parse_probe(""), None);
        // story 71: formato ampliado (con y sin `scroll_position`) y salida de tmux sin panel
        assert_eq!(parse_probe("1 %5 120 7 0 40\n"), Some("%5".into()));
        assert_eq!(parse_probe("0 %5 120  0 40\n"), None);
        assert_eq!(parse_probe("1"), None);
        assert_eq!(parse_probe("     \n"), None);
    }

    fn killer_ok(log: Arc<Mutex<Vec<String>>>) -> Killer {
        Arc::new(move |s| {
            log.lock_ok().push(s.to_string());
            true
        })
    }

    #[test]
    fn el_nombre_queda_reservado_mientras_el_kill_esta_en_vuelo() {
        let t = KillTracker::new("dev19-t", None);
        let (go_tx, go_rx) = channel::<()>();
        let (started_tx, started_rx) = channel::<()>();
        let go_rx = Arc::new(Mutex::new(go_rx));
        let started_tx = Mutex::new(started_tx);
        let killer: Killer = Arc::new(move |_| {
            started_tx.lock_ok().send(()).unwrap();
            go_rx.lock_ok().recv().unwrap(); // el kill "sigue en vuelo" hasta que el test lo suelte
            true
        });
        let c = close_sessions(
            &t,
            vec!["p3-0".into(), "p3-1".into(), "p3-2".into()],
            killer,
        );
        // reservado de forma síncrona, antes de que ningún kill termine
        for n in ["p3-0", "p3-1", "p3-2"] {
            assert!(t.is_reserved(n), "{n}");
        }
        // la elección de nombre de una pestaña/panel nuevo salta los reservados
        let res = t.reserved();
        let used: Vec<&str> = res.iter().map(String::as_str).collect();
        assert_eq!(
            crate::model::pick_free_session("p3", "/x", &used, &[]),
            "p3-3"
        );
        for _ in 0..3 {
            started_rx.recv().unwrap();
        }
        for _ in 0..3 {
            go_tx.send(()).unwrap();
        }
        for h in c.handles {
            h.join().unwrap();
        }
        assert!(
            t.reserved().is_empty(),
            "al confirmar el kill el nombre se libera"
        );
        assert_eq!(
            crate::model::pick_free_session("p3", "/x", &[], &[]),
            "p3-0"
        );
    }

    #[test]
    fn nombres_hostiles_o_repetidos_no_se_matan() {
        let t = KillTracker::new("dev19-t", None);
        let log = Arc::new(Mutex::new(vec![]));
        let mut names: Vec<String> = HOSTILE.iter().map(|s| s.to_string()).collect();
        names.extend(["ok-1".into(), "ok-1".into()]);
        let c = close_sessions(&t, names, killer_ok(log.clone()));
        assert_eq!(c.rejected.len(), HOSTILE.len());
        for h in c.handles {
            h.join().unwrap();
        }
        assert_eq!(*log.lock_ok(), vec!["ok-1".to_string()]);
    }

    #[test]
    fn fallo_deja_el_nombre_reservado_y_anotado_y_el_siguiente_arranque_reintenta() {
        let d = tempfile::tempdir().unwrap();
        let t = KillTracker::new("dev19-t", Some(d.path()));
        let fail: Killer = Arc::new(|_| false);
        for h in close_sessions(&t, vec!["a-0".into(), "a-1".into()], fail).handles {
            h.join().unwrap();
        }
        assert!(
            t.is_reserved("a-0") && t.is_reserved("a-1"),
            "un kill fallido no libera el nombre"
        );
        // se anotó en disco
        let on_disk: Vec<PendingEntry> =
            serde_json::from_slice(&std::fs::read(d.path().join(PENDING_FILE)).unwrap()).unwrap();
        assert_eq!(on_disk.len(), 2);
        // "arranque" siguiente: otro socket no se toca; a-1 pertenece a una pestaña restaurada: no se mata
        let other = KillTracker::new("otro-socket", Some(d.path()));
        assert!(other.reserved().is_empty());
        let t2 = KillTracker::new("dev19-t", Some(d.path()));
        assert!(
            t2.is_reserved("a-0") && t2.is_reserved("a-1"),
            "lo pendiente sigue reservado al arrancar"
        );
        let log = Arc::new(Mutex::new(vec![]));
        for h in retry_pending(&t2, &["a-1".to_string()], killer_ok(log.clone())) {
            h.join().unwrap();
        }
        assert_eq!(*log.lock_ok(), vec!["a-0".to_string()], "solo la huérfana");
        assert!(t2.reserved().is_empty());
        let on_disk: Vec<PendingEntry> =
            serde_json::from_slice(&std::fs::read(d.path().join(PENDING_FILE)).unwrap()).unwrap();
        assert!(on_disk.is_empty(), "{on_disk:?}");
    }

    #[test]
    fn fichero_pendiente_corrupto_o_hostil_no_mata_nada() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join(PENDING_FILE), "no es json").unwrap();
        let t = KillTracker::new("dev19-t", Some(d.path()));
        assert!(t.reserved().is_empty());
        std::fs::write(
            d.path().join(PENDING_FILE),
            r#"[{"socket":"dev19-t","session":"a;b"},{"socket":"dev19-t","session":"$(id)"}]"#,
        )
        .unwrap();
        let t = KillTracker::new("dev19-t", Some(d.path()));
        let log = Arc::new(Mutex::new(vec![]));
        for h in retry_pending(&t, &[], killer_ok(log.clone())) {
            h.join().unwrap();
        }
        assert!(log.lock_ok().is_empty());
    }
}
