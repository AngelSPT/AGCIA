//! Story 135 (FR-96, S311/S312): `SEARCH_REQ` (0x14) -> varios `SEARCH_DATA` (0x94, lotes; el último con `done`) o `ERROR`;
//! `SEARCH_CANCEL` (0x15) detiene la búsqueda `id` (termina con `done` + `cancelled`, sin respuesta propia). Adaptador del
//! protocolo sobre `agm_tree::grep`. Cada búsqueda corre en su hilo (como mucho `MAX_INFLIGHT` a la vez) y nunca es el
//! lector de stdin. `rg` se usa si está en el `PATH` (o en `AGM_RG`; `AGM_NO_RG=1` fuerza el recorrido propio).
use crate::lockok::LockOk;
use crate::{send, send_error_code, Out};
use agm_proto::*;
use agm_tree::grep::{self, GrepOpts};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

const MAX_INFLIGHT: usize = 4;

static ACTIVE: OnceLock<Mutex<HashMap<u32, Arc<AtomicBool>>>> = OnceLock::new();

fn active() -> &'static Mutex<HashMap<u32, Arc<AtomicBool>>> {
    ACTIVE.get_or_init(Default::default)
}

/// Binario `rg` a usar: `AGM_RG` (pruebas) o el primero ejecutable del `PATH`; `None` si no hay o `AGM_NO_RG` está definida.
fn find_rg() -> Option<PathBuf> {
    if std::env::var_os("AGM_NO_RG").is_some() {
        return None;
    }
    if let Some(p) = std::env::var_os("AGM_RG") {
        return Some(PathBuf::from(p));
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join("rg"))
        .find(|p| p.is_file())
}

fn send_data(out: &Out, id: u32, d: &SearchData) {
    send(
        out,
        SEARCH_DATA,
        id,
        &serde_json::to_vec(d).expect("serializar SearchData"),
    );
}

/// `SEARCH_REQ`: valida y lanza la búsqueda en un hilo propio.
pub fn search_req(out: &Out, id: u32, payload: &[u8]) {
    let req = match serde_json::from_slice::<SearchReq>(payload) {
        Ok(r) => r,
        Err(e) => {
            return send_error_code(
                out,
                id,
                format!("SEARCH_REQ: JSON inválido: {e}"),
                CODE_BADREQ,
            )
        }
    };
    if req.pattern.is_empty() || req.pattern.chars().count() > SEARCH_MAX_PATTERN {
        return send_error_code(
            out,
            id,
            "SEARCH_REQ: patrón vacío o demasiado largo".into(),
            CODE_BADREQ,
        );
    }
    if !req.root.starts_with('/') || req.root.contains('\0') {
        return send_error_code(
            out,
            id,
            "SEARCH_REQ: la raíz debe ser una ruta POSIX absoluta".into(),
            CODE_BADREQ,
        );
    }
    let mut o = GrepOpts::new(&req.root, req.pattern);
    o.regex = req.regex;
    o.case_sensitive = req.case_sensitive;
    o.whole_word = req.whole_word;
    o.include = req.include;
    o.exclude = req.exclude;
    o.max_results = match req.max as usize {
        0 => SEARCH_MAX_RESULTS,
        n => n.min(SEARCH_MAX_RESULTS),
    };
    o.timeout = Duration::from_millis(SEARCH_TIMEOUT_MS);
    o.rg = find_rg();
    if let Err(e) = grep::compile(&o) {
        return send_error_code(out, id, format!("patrón inválido: {e}"), CODE_BADREQ);
    }
    if !std::path::Path::new(&req.root).is_dir() {
        return send_error_code(
            out,
            id,
            format!(
                "no es una carpeta: {}",
                req.root.chars().take(200).collect::<String>()
            ),
            CODE_NOENT,
        );
    }
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut a = active().lock_ok();
        if a.contains_key(&id) || a.len() >= MAX_INFLIGHT {
            drop(a);
            return send_error_code(
                out,
                id,
                format!("SEARCH_REQ: id {id} en uso o demasiadas búsquedas en curso"),
                "busy",
            );
        }
        a.insert(id, cancel.clone());
    }
    let out = out.clone();
    std::thread::spawn(move || {
        let end = grep::run(&o, &cancel, &mut |hits| {
            send_data(
                &out,
                id,
                &SearchData {
                    hits,
                    ..Default::default()
                },
            )
        });
        active().lock_ok().remove(&id);
        match end {
            Ok(e) => send_data(
                &out,
                id,
                &SearchData {
                    done: true,
                    truncated: e.truncated,
                    cancelled: e.cancelled,
                    engine: e.engine.into(),
                    ..Default::default()
                },
            ),
            Err(m) => send_error_code(&out, id, m, CODE_IO),
        }
    });
}

/// `SEARCH_CANCEL`: sin respuesta propia; un id desconocido (ya terminada) se ignora.
pub fn search_cancel(payload: &[u8]) {
    if let Ok(c) = serde_json::from_slice::<SearchCancel>(payload) {
        if let Some(f) = active().lock_ok().get(&c.id) {
            f.store(true, Ordering::Relaxed);
        }
    }
}

/// Cierre del helper: cancela lo que quede.
pub fn shutdown() {
    for f in active().lock_ok().values() {
        f.store(true, Ordering::Relaxed);
    }
}
