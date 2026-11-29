//! Story 81 (v1.5, FR-65, S192): `STAT_REQ` -> `STAT_DATA` o `ERROR`. Existencia y tipo (siguiendo symlinks) de hasta 64 rutas POSIX
//! absolutas. Nunca abre ni lee los archivos (`metadata`). Cada petición corre en su hilo (como mucho `MAX_INFLIGHT` a la vez;
//! el hilo de E/S conserva su plaza hasta terminar, aunque la petición ya haya respondido `timeout`) y se responde en como mucho
//! `STAT_TIMEOUT_MS` en total (R52: `/mnt/c` o un UNC colgado no cuelgan al cliente).
use crate::{send, send_error_code, Out};
use agm_proto::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::Duration;

const MAX_INFLIGHT: usize = 4;
static INFLIGHT: AtomicUsize = AtomicUsize::new(0);

struct Slot;
impl Slot {
    fn take() -> Option<Slot> {
        if INFLIGHT.fetch_add(1, Ordering::SeqCst) < MAX_INFLIGHT {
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

/// Valida el lote: ≤ 64 rutas, todas POSIX absolutas, sin NUL y de longitud acotada.
pub fn validate(req: &StatReq) -> Result<(), String> {
    if req.paths.len() > STAT_MAX_PATHS {
        return Err(format!(
            "STAT_REQ: {} rutas (máximo {STAT_MAX_PATHS})",
            req.paths.len()
        ));
    }
    if let Some(p) = req
        .paths
        .iter()
        .find(|p| !p.starts_with('/') || p.contains('\0') || p.len() > STAT_MAX_PATH_LEN)
    {
        let p: String = p.chars().take(80).collect();
        return Err(format!(
            "STAT_REQ: ruta no válida (solo POSIX absolutas): {p}"
        ));
    }
    Ok(())
}

/// Tipo y tamaño de una ruta (sigue symlinks). Cualquier error (no existe, sin permiso, bucle de symlinks) = no existe.
pub fn stat_one(path: &str) -> StatItem {
    match std::fs::metadata(path) {
        Ok(m) => {
            let t = m.file_type();
            let k = if t.is_dir() {
                STAT_DIR
            } else if t.is_file() {
                STAT_FILE
            } else {
                STAT_OTHER
            };
            StatItem {
                k,
                size: if t.is_file() { m.len() } else { 0 },
            }
        }
        Err(_) => StatItem::default(),
    }
}

/// Resuelve el lote con `f` en un hilo de E/S y espera como mucho `timeout`. `Err(("timeout", …))` si no termina.
/// El hilo de E/S sigue vivo hasta terminar (no se puede cancelar un `stat` colgado): conserva `keep` (la plaza).
pub fn run_with<K: Send + 'static>(
    paths: Vec<String>,
    timeout: Duration,
    keep: K,
    f: impl Fn(&str) -> StatItem + Send + 'static,
) -> Result<StatData, (&'static str, String)> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _keep = keep;
        let items: Vec<StatItem> = paths.iter().map(|p| f(p)).collect();
        let _ = tx.send(items);
    });
    match rx.recv_timeout(timeout) {
        Ok(items) => Ok(StatData { items }),
        Err(RecvTimeoutError::Timeout) => Err((
            "timeout",
            format!("stat no terminó en {} ms", timeout.as_millis()),
        )),
        Err(RecvTimeoutError::Disconnected) => Err((
            "failed",
            "stat: el hilo de E/S terminó sin resultado".into(),
        )),
    }
}

/// `STAT_REQ`: valida, lanza un hilo y responde `STAT_DATA` o `ERROR` (`invalid`, `timeout`, `busy`, `failed`).
pub fn stat_req(out: &Out, id: u32, payload: &[u8]) {
    let req = match serde_json::from_slice::<StatReq>(payload) {
        Ok(r) => r,
        Err(e) => {
            return send_error_code(
                out,
                id,
                format!("STAT_REQ: JSON inválido: {e}"),
                CODE_INVALID,
            )
        }
    };
    if let Err(m) = validate(&req) {
        return send_error_code(out, id, m, CODE_INVALID);
    }
    let Some(slot) = Slot::take() else {
        return send_error_code(
            out,
            id,
            "demasiadas comprobaciones de rutas en curso".into(),
            "busy",
        );
    };
    let o = out.clone();
    // Un hilo responde (espera el tope) y otro hace la E/S: el que cuelga no retiene la respuesta.
    std::thread::spawn(move || {
        match run_with(
            req.paths,
            Duration::from_millis(STAT_TIMEOUT_MS),
            slot,
            stat_one,
        ) {
            Ok(d) => send(&o, STAT_DATA, id, &serde_json::to_vec(&d).unwrap()),
            Err((code, m)) => send_error_code(&o, id, m, code),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn tipos_orden_y_symlinks() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        std::fs::write(r.join("f.txt"), "hola").unwrap();
        std::fs::create_dir(r.join("dir")).unwrap();
        symlink(r.join("f.txt"), r.join("enlace")).unwrap();
        symlink(r.join("dir"), r.join("enlace-dir")).unwrap();
        symlink(r.join("no-existe"), r.join("roto")).unwrap();
        symlink(r.join("bucle"), r.join("bucle")).unwrap();
        // otro: un socket Unix
        let sock = r.join("s.sock");
        let _l = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        let p = |n: &str| r.join(n).to_string_lossy().into_owned();
        let paths = vec![
            p("f.txt"),
            p("dir"),
            p("nada"),
            p("enlace"),
            p("enlace-dir"),
            p("roto"),
            p("bucle"),
            p("s.sock"),
            p("f.txt/dentro"),
        ];
        let st = run_with(paths, Duration::from_secs(2), (), stat_one).unwrap();
        let ks: Vec<u8> = st.items.iter().map(|i| i.k).collect();
        assert_eq!(
            ks,
            [
                STAT_FILE, STAT_DIR, STAT_NONE, STAT_FILE, STAT_DIR, STAT_NONE, STAT_NONE,
                STAT_OTHER, STAT_NONE
            ]
        );
        assert_eq!(st.items[0].size, 4);
        assert_eq!(
            st.items[3].size, 4,
            "el symlink a archivo da el tamaño del destino"
        );
    }

    #[test]
    fn limites_y_rutas_no_absolutas() {
        let ok = StatReq {
            paths: (0..STAT_MAX_PATHS).map(|i| format!("/x/{i}")).collect(),
        };
        assert!(validate(&ok).is_ok());
        let mut mas = ok.clone();
        mas.paths.push("/x".into());
        assert!(validate(&mas).unwrap_err().contains("65"));
        for mala in ["rel/ruta", "./a", "~/a", "C:\\x", "", "/a\0b"] {
            assert!(
                validate(&StatReq {
                    paths: vec!["/ok".into(), mala.into()]
                })
                .is_err(),
                "{mala:?}"
            );
        }
        assert!(validate(&StatReq {
            paths: vec![format!("/{}", "a".repeat(STAT_MAX_PATH_LEN))]
        })
        .is_err());
        assert!(validate(&StatReq::default()).is_ok());
    }

    /// R52: una E/S colgada responde `timeout` en ~el tope y la plaza se libera solo cuando el hilo termina.
    #[test]
    fn io_colgada_responde_timeout_y_conserva_la_plaza() {
        let slot = Slot::take().expect("plaza");
        let t0 = std::time::Instant::now();
        let r = run_with(vec!["/x".into()], Duration::from_millis(200), slot, |_| {
            std::thread::sleep(Duration::from_millis(700));
            StatItem::default()
        });
        let dt = t0.elapsed();
        assert_eq!(r.unwrap_err().0, "timeout");
        assert!(
            dt >= Duration::from_millis(200) && dt < Duration::from_millis(600),
            "{dt:?}"
        );
        assert!(
            INFLIGHT.load(Ordering::SeqCst) >= 1,
            "la plaza sigue ocupada mientras el hilo cuelga"
        );
    }
}
