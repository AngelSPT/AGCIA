//! Story 150 (FR-109, S325/S334): `CAPTURE_REQ` -> `CAPTURE_DATA` o `ERROR`. Captura el scrollback de la sesión con
//! `tmux -L <socket> capture-pane -p -S -50000 -t =<sesión>:` (argv, nunca shell; socket y sesión validados, salida ≤ 16 MiB,
//! 2 s por orden), busca la consulta LITERAL en el propio helper y devuelve SOLO posiciones (`line`/`col`/`len`): el texto de
//! las líneas nunca sale del helper, no se escribe en disco y no se registra. Como mucho `CAPTURE_MAX_INFLIGHT` a la vez
//! (resto ⇒ `busy`); una petición nueva de la misma sesión cancela (`cancelled`) a la anterior en curso.
use crate::{send, send_error_code, Out};
use agm_git::{exec, ExecError};
use agm_proto::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

static INFLIGHT: AtomicUsize = AtomicUsize::new(0);
static GEN: AtomicU64 = AtomicU64::new(0);
type Key = (String, String);
/// Última generación pedida por (socket, sesión): una captura cuya generación ya no es la vigente se descarta.
static LATEST: Mutex<Option<HashMap<Key, u64>>> = Mutex::new(None);

struct Slot;
impl Slot {
    fn take() -> Option<Slot> {
        if INFLIGHT.fetch_add(1, Ordering::SeqCst) < CAPTURE_MAX_INFLIGHT {
            Some(Slot)
        } else {
            INFLIGHT.fetch_sub(1, Ordering::SeqCst);
            None
        }
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        INFLIGHT.fetch_sub(1, Ordering::SeqCst);
    }
}

fn key(req: &CaptureReq) -> Key {
    (req.socket.clone(), req.session.clone())
}

fn register(req: &CaptureReq) -> u64 {
    let g = GEN.fetch_add(1, Ordering::SeqCst) + 1;
    LATEST
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(key(req), g);
    g
}

fn is_current(req: &CaptureReq, g: u64) -> bool {
    LATEST
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|m| m.get(&key(req)))
        == Some(&g)
}

fn unregister(req: &CaptureReq, g: u64) {
    let mut l = LATEST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(m) = l.as_mut() {
        if m.get(&key(req)) == Some(&g) {
            m.remove(&key(req));
        }
    }
}

fn valid(req: &CaptureReq) -> bool {
    capture_args(&req.socket, &req.session).is_some() && valid_capture_query(&req.query)
}

/// Pliegue de mayúsculas carácter a carácter (1:1, para que `len`/`col` sigan siendo caracteres del original).
fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// Busca `query` (literal) en cada línea de `text`: devuelve `(líneas, coincidencias, truncado)`. No solapa coincidencias de
/// una misma línea; `col`/`len` en caracteres; se detiene al llegar a `max` coincidencias (⇒ truncado). Puro y sin E/S.
pub fn search_lines(
    text: &str,
    query: &str,
    case_sensitive: bool,
    max: usize,
) -> (u32, Vec<CaptureMatch>, bool) {
    let norm = |c: char| if case_sensitive { c } else { fold(c) };
    let q: Vec<char> = query.chars().map(norm).collect();
    let mut matches = Vec::new();
    let mut truncated = false;
    let mut lines = 0u32;
    let mut buf: Vec<char> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        lines = (n as u32).saturating_add(1);
        if truncated || q.is_empty() {
            continue;
        }
        buf.clear();
        buf.extend(line.trim_end_matches('\r').chars().map(norm));
        let mut i = 0;
        while i + q.len() <= buf.len() {
            if buf[i..i + q.len()] == q[..] {
                if matches.len() >= max {
                    truncated = true;
                    break;
                }
                matches.push(CaptureMatch {
                    line: n as u32,
                    col: i as u32,
                    len: q.len() as u32,
                });
                i += q.len();
            } else {
                i += 1;
            }
        }
    }
    (lines, matches, truncated)
}

type TmuxErr = (&'static str, String);

fn tmux_out(bin: &str, args: &[String], cap: usize) -> Result<(Vec<u8>, bool), TmuxErr> {
    let mut cmd = agm_git::proc::command(bin);
    cmd.args(args);
    match exec(cmd, Duration::from_millis(CAPTURE_TIMEOUT_MS), cap) {
        Ok(c) if c.status.success() => Ok((c.stdout, c.truncated)),
        Ok(c) => {
            // Solo el mensaje de error de tmux (no contiene el texto del panel).
            let e: String = String::from_utf8_lossy(&c.stderr)
                .trim()
                .chars()
                .take(200)
                .collect();
            Err(("failed", format!("tmux: {} {e}", c.status)))
        }
        Err(ExecError::Timeout) => Err((
            "timeout",
            format!("tmux no respondió en {CAPTURE_TIMEOUT_MS} ms"),
        )),
        Err(ExecError::NotFound) => Err(("notmux", "tmux no está instalado".into())),
        Err(ExecError::Io(e)) => Err(("failed", format!("tmux: {e}"))),
    }
}

/// Captura + búsqueda con el binario `bin`. Bloqueante.
fn run_bin(bin: &str, req: &CaptureReq) -> Result<CaptureData, TmuxErr> {
    let (Some(args), Some(hargs)) = (
        capture_args(&req.socket, &req.session),
        capture_history_args(&req.socket, &req.session),
    ) else {
        return Err((
            CODE_INVALID,
            "CAPTURE_REQ: socket o sesión no válidos".into(),
        ));
    };
    if !valid_capture_query(&req.query) {
        return Err((CODE_INVALID, "CAPTURE_REQ: consulta no válida".into()));
    }
    let (raw, cut) = tmux_out(bin, &args, CAPTURE_MAX_BYTES)?;
    let (hraw, _) = tmux_out(bin, &hargs, 64)?;
    let history = String::from_utf8_lossy(&hraw)
        .trim()
        .parse::<u32>()
        .unwrap_or(0);
    let mut text = String::from_utf8_lossy(&raw).into_owned();
    if cut {
        // Descarta la línea parcial del final.
        text.truncate(text.rfind('\n').map_or(0, |p| p + 1));
    }
    let (lines, matches, trunc) =
        search_lines(&text, &req.query, req.case_sensitive, CAPTURE_MAX_MATCHES);
    Ok(CaptureData {
        lines,
        history,
        matches,
        truncated: trunc || cut,
    })
}

/// `CAPTURE_REQ`: valida (sin lanzar nada si no es válido), lanza un hilo y responde `CAPTURE_DATA` o `ERROR`
/// (`invalid`, `busy`, `cancelled`, `timeout`, `notmux`, `failed`).
pub fn capture_req(out: &Out, id: u32, payload: &[u8]) {
    let req = match serde_json::from_slice::<CaptureReq>(payload) {
        Ok(r) => r,
        Err(e) => {
            return send_error_code(
                out,
                id,
                format!("CAPTURE_REQ: JSON inválido: {e}"),
                CODE_INVALID,
            )
        }
    };
    if !valid(&req) {
        return send_error_code(
            out,
            id,
            "CAPTURE_REQ: socket, sesión o consulta no válidos".into(),
            CODE_INVALID,
        );
    }
    let Some(slot) = Slot::take() else {
        return send_error_code(out, id, "demasiadas capturas en curso".into(), "busy");
    };
    let g = register(&req);
    let o = out.clone();
    std::thread::spawn(move || {
        let _slot = slot;
        let r = run_bin("tmux", &req);
        let current = is_current(&req, g);
        unregister(&req, g);
        match r {
            _ if !current => {
                send_error_code(&o, id, "captura sustituida por otra".into(), CODE_CANCELLED)
            }
            Ok(d) => send(&o, CAPTURE_DATA, id, &serde_json::to_vec(&d).unwrap()),
            Err((code, m)) => send_error_code(&o, id, m, code),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn fake(d: &std::path::Path, body: &str) -> String {
        let p = d.join("tmux-falso");
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p.to_str().unwrap().into()
    }
    fn req(q: &str) -> CaptureReq {
        CaptureReq {
            socket: "agm-d150-nadie".into(),
            session: "s".into(),
            query: q.into(),
            case_sensitive: false,
        }
    }
    fn cm(line: u32, col: u32, len: u32) -> CaptureMatch {
        CaptureMatch { line, col, len }
    }

    #[test]
    fn busca_literal_con_posiciones_en_caracteres() {
        let t = "hola\nñandú Ñandú ñ\r\nsin\n\naaaa\n";
        let (n, m, tr) = search_lines(t, "ñandú", false, 10);
        assert_eq!(n, 5);
        assert!(!tr);
        assert_eq!(m, vec![cm(1, 0, 5), cm(1, 6, 5)]);
        let (_, m, _) = search_lines(t, "ñandú", true, 10);
        assert_eq!(m.len(), 1);
        // sin solape y literal (los metacaracteres no son regex)
        let (_, m, _) = search_lines(t, "aa", true, 10);
        assert_eq!(m.iter().map(|x| x.col).collect::<Vec<_>>(), vec![0, 2]);
        assert_eq!(search_lines("a.c\nabc", ".", true, 9).1.len(), 1);
    }

    #[test]
    fn tope_de_coincidencias_marca_truncado() {
        let t = "x\n".repeat(6000);
        let (n, m, tr) = search_lines(&t, "x", true, CAPTURE_MAX_MATCHES);
        assert_eq!((n, m.len(), tr), (6000, 5000, true));
        let (_, m, tr) = search_lines(&"x\n".repeat(5000), "x", true, CAPTURE_MAX_MATCHES);
        assert_eq!((m.len(), tr), (5000, false));
    }

    #[test]
    fn cincuenta_mil_lineas_una_coincidencia_sin_texto() {
        let d = tempfile::tempdir().unwrap();
        let mut body = String::new();
        for i in 0..50_000 {
            body.push_str(&format!("relleno {i}\n"));
        }
        let data = d.path().join("salida.txt");
        std::fs::write(&data, body.replace("relleno 10\n", "relleno AGUJA\n")).unwrap();
        let bin = fake(
            d.path(),
            &format!(
                "case \"$3\" in capture-pane) cat {};; display-message) echo 49000;; esac",
                data.display()
            ),
        );
        let r = run_bin(&bin, &req("aguja")).unwrap();
        assert_eq!((r.lines, r.history, r.truncated), (50_000, 49_000, false));
        assert_eq!(r.matches, vec![cm(10, 8, 5)]);
        assert!(!serde_json::to_string(&r).unwrap().contains("relleno"));
    }

    #[test]
    fn salida_cortada_por_tope_es_truncada_y_errores_sin_panico() {
        let d = tempfile::tempdir().unwrap();
        // ~20 MB de salida: supera el tope de 16 MiB.
        let bin = fake(
            d.path(),
            "case \"$3\" in capture-pane) yes 'linea de relleno x' | head -c 20000000;; display-message) echo 1;; esac",
        );
        let r = run_bin(&bin, &req("x")).unwrap();
        assert!(r.truncated);
        let fallo = fake(d.path(), "echo \"can't find session\" >&2; exit 1");
        assert_eq!(run_bin(&fallo, &req("x")).unwrap_err().0, "failed");
        assert_eq!(
            run_bin("/nonexistent/tmux-agm-d150", &req("x"))
                .unwrap_err()
                .0,
            "notmux"
        );
    }

    #[test]
    fn invalidos_no_ejecutan_nada() {
        let d = tempfile::tempdir().unwrap();
        let marca = d.path().join("ejecutado");
        let bin = fake(d.path(), &format!("touch {}", marca.display()));
        for (s, n, q) in [
            ("a;b", "s", "x"),
            ("ok", "$(id)", "x"),
            ("ok", "a:b", "x"),
            ("", "s", "x"),
            ("ok", "s", ""),
            ("ok", "s", "a\nb"),
        ] {
            let r = CaptureReq {
                socket: s.into(),
                session: n.into(),
                query: q.into(),
                case_sensitive: false,
            };
            assert_eq!(run_bin(&bin, &r).unwrap_err().0, CODE_INVALID);
        }
        assert!(!marca.exists());
    }

    #[test]
    fn generacion_vigente_se_sustituye_por_la_misma_sesion() {
        let r = CaptureReq {
            socket: "agm-d150-gen".into(),
            session: "s".into(),
            query: "x".into(),
            case_sensitive: false,
        };
        let g1 = register(&r);
        assert!(is_current(&r, g1));
        let g2 = register(&r);
        assert!(!is_current(&r, g1) && is_current(&r, g2));
        unregister(&r, g1); // una caducada no borra a la vigente
        assert!(is_current(&r, g2));
        unregister(&r, g2);
        assert!(!is_current(&r, g2));
    }
}
