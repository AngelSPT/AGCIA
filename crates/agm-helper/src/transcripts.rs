//! Story 149 (v1.9, FR-104/105, S325–S327): `TRANSCRIPT_REQ` -> `TRANSCRIPT_DATA` o `ERROR`. Solo lectura de
//! `~/.claude/projects/**/*.jsonl` (datos sensibles, R100): rutas canonicalizadas y confinadas bajo esa raíz, lecturas de
//! cabeza/cola acotadas, respuesta con números y metadatos (el título solo viaja en memoria hacia la UI), sin contenido en logs ni
//! caché de disco. Parser tolerante (R101): todo `Option`. Cada petición corre en su hilo (≤ `MAX_INFLIGHT`) con tope de tiempo.
use crate::{send, send_error_code, Out};
use agm_proto::*;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::Duration;

const MAX_INFLIGHT: usize = 4;
const CODEX_METADATA_BYTES: u64 = TRANSCRIPT_COUNT_MAX_BYTES;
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

/// Raíz de proyectos de Claude: `$HOME/.claude/projects`.
fn projects_root() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(|h| PathBuf::from(h).join(".claude").join("projects"))
}

/// Directorio base de Antigravity CLI: `$HOME/.gemini/antigravity-cli`.
fn antigravity_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(|h| PathBuf::from(h).join(".gemini").join("antigravity-cli"))
}

/// Raíces de transcripts de Antigravity que existan en disco (ya canonicalizadas).
fn antigravity_brain_roots() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) else {
        return vec![];
    };
    let g = PathBuf::from(home).join(".gemini");
    ["antigravity-cli", "antigravity", "antigravity-ide"]
        .into_iter()
        .filter_map(|sub| std::fs::canonicalize(g.join(sub).join("brain")).ok())
        .collect()
}

/// Raíz de sesiones de Codex: `$HOME/.codex/sessions`.
fn codex_sessions_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(|h| PathBuf::from(h).join(".codex").join("sessions"))
}

/// Raíz de almacenamiento de OpenCode: `$HOME/.local/share/opencode/storage`.
fn opencode_storage_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").filter(|h| !h.is_empty()).map(|h| {
        PathBuf::from(h)
            .join(".local")
            .join("share")
            .join("opencode")
            .join("storage")
    })
}

/// Id de sesión seguro para nombre de archivo: `[0-9A-Za-z_-]{1,64}`.
pub fn safe_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Nombre del directorio de proyecto de Claude para un `cwd`: cada carácter no alfanumérico pasa a `-`.
pub fn dir_name(cwd: &str) -> String {
    cwd.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// Abre un fichero regular sin bloquear (`O_NONBLOCK|O_NOCTTY`, sin seguir un symlink final) y comprueba el fd.
pub(crate) fn open_regular(p: &Path) -> Option<(std::fs::File, u64)> {
    const O_NOFOLLOW: i32 = 0o400000;
    const O_NONBLOCK: i32 = 0o4000;
    const O_NOCTTY: i32 = 0o400;
    let f = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(O_NOFOLLOW | O_NONBLOCK | O_NOCTTY)
        .open(p)
        .ok()?;
    let m = f.metadata().ok()?;
    m.is_file().then_some((f, m.len()))
}

/// Ruta canónica de un transcript `.jsonl`: absoluta, sin NUL, `.jsonl`, y bajo alguna de las `roots` (ya canónicas)
/// tras resolver `..` y enlaces.
fn confine_any(roots: &[PathBuf], p: &str) -> Result<PathBuf, String> {
    confine_ext(roots, p, "jsonl")
}

fn confine_ext(roots: &[PathBuf], p: &str, ext: &str) -> Result<PathBuf, String> {
    if !p.starts_with('/') || p.contains('\0') || p.len() > 4096 {
        return Err("ruta no válida (solo POSIX absolutas)".into());
    }
    let c = std::fs::canonicalize(p)
        .map_err(|_| "ruta fuera de raíces de transcripts permitidas".to_string())?;
    if !roots.iter().any(|r| c.starts_with(r))
        || c.extension().and_then(|e| e.to_str()) != Some(ext)
    {
        return Err("ruta fuera de raíces de transcripts permitidas".into());
    }
    Ok(c)
}

/// Lee un fichero regular completo acotado a `max` bytes (`O_NOFOLLOW | O_NONBLOCK | O_NOCTTY`).
fn read_bounded(p: &Path, max: u64) -> Option<(Vec<u8>, u64)> {
    let (f, len) = open_regular(p)?;
    if len > max {
        return None;
    }
    let mut buf = Vec::with_capacity(len as usize);
    f.take(max).read_to_end(&mut buf).ok()?;
    Some((buf, len))
}

/// Lee como mucho `max` bytes finales; descarta la primera línea si no se leyó desde el inicio del archivo.
fn read_tail(p: &Path, max: u64) -> Option<Vec<u8>> {
    let (mut f, len) = open_regular(p)?;
    let start = len.saturating_sub(max);
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::with_capacity(len.min(max) as usize);
    f.take(max).read_to_end(&mut buf).ok()?;
    if start > 0 {
        let cut = memchr::memchr(b'\n', &buf).map_or(buf.len(), |i| i + 1);
        buf.drain(..cut);
    }
    Some(buf)
}

/// Lee como mucho `max` bytes iniciales; descarta la última línea si quedó cortada.
fn read_head(p: &Path, max: u64) -> Option<Vec<u8>> {
    let (f, len) = open_regular(p)?;
    let mut buf = Vec::new();
    f.take(max).read_to_end(&mut buf).ok()?;
    if len > buf.len() as u64 {
        let keep = memchr::memrchr(b'\n', &buf).map_or(0, |i| i + 1);
        buf.truncate(keep);
    }
    Some(buf)
}

fn lines(buf: &[u8]) -> impl DoubleEndedIterator<Item = &[u8]> {
    buf.split(|b| *b == b'\n').filter(|l| !l.is_empty())
}

fn ty_of(v: &serde_json::Value) -> &str {
    v.get("type").and_then(|t| t.as_str()).unwrap_or("")
}

/// Contexto de un transcript a partir de su cola (S326): `(tokens, model, turns, ts)`.
/// Soporta Claude (`type: "assistant"`) y Antigravity (`type: "PLANNER_RESPONSE"`). Todo `None` si no hay turnos.
pub fn ctx_of(tail: &[u8]) -> (Option<u64>, Option<String>, Option<u32>, Option<String>) {
    let mut turns = 0u32;
    let mut last: Option<(serde_json::Value, bool)> = None;
    for l in lines(tail) {
        let maybe_claude = memchr::memmem::find(l, b"assistant").is_some();
        let maybe_agy = memchr::memmem::find(l, b"PLANNER_RESPONSE").is_some();
        if !maybe_claude && !maybe_agy {
            continue;
        }
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(l) else {
            continue;
        };
        match ty_of(&v) {
            "assistant" => {
                turns = turns.saturating_add(1);
                last = Some((v, false));
            }
            "PLANNER_RESPONSE" => {
                turns = turns.saturating_add(1);
                last = Some((v, true));
            }
            _ => {}
        }
    }
    let Some((v, is_agy)) = last else {
        return (None, None, None, None);
    };
    if is_agy {
        let n = |k: &str| v.get(k).and_then(|x| x.as_u64());
        // En Antigravity `input_tokens` es la entrada NO cacheada y `cache_read_tokens` la cacheada.
        let parts = [n("input_tokens"), n("cache_read_tokens")];
        let tokens = parts.iter().any(Option::is_some).then(|| {
            parts
                .iter()
                .flatten()
                .fold(0u64, |a, b| a.saturating_add(*b))
        });
        let model = v
            .get("model")
            .and_then(|m| m.as_str())
            .filter(|m| !m.is_empty() && m.len() <= 100 && m.chars().all(|c| !c.is_control()))
            .map(String::from);
        let ts = v
            .get("created_at")
            .and_then(|t| t.as_str())
            .filter(|t| t.len() <= 40)
            .map(String::from);
        return (tokens, model, Some(turns), ts);
    }
    let msg = v.get("message");
    let usage = msg.and_then(|m| m.get("usage"));
    let n = |k: &str| usage.and_then(|u| u.get(k)).and_then(|x| x.as_u64());
    let parts = [
        n("input_tokens"),
        n("cache_read_input_tokens"),
        n("cache_creation_input_tokens"),
    ];
    let tokens = parts.iter().any(Option::is_some).then(|| {
        parts
            .iter()
            .flatten()
            .fold(0u64, |a, b| a.saturating_add(*b))
    });
    let model = msg
        .and_then(|m| m.get("model"))
        .and_then(|m| m.as_str())
        .filter(|m| m.len() <= 100 && m.chars().all(|c| !c.is_control()))
        .map(String::from);
    let ts = v
        .get("timestamp")
        .and_then(|t| t.as_str())
        .filter(|t| t.len() <= 40)
        .map(String::from);
    (tokens, model, Some(turns), ts)
}

fn valid_model_name(m: &str) -> Option<String> {
    (!m.is_empty() && m.len() <= 100 && m.chars().all(|c| !c.is_control())).then(|| m.to_string())
}

/// Contexto de un rollout de Codex a partir de su cola (y cabecera opcional para el modelo):
/// `(tokens, model, turns, ts, window)`.
pub fn codex_ctx_of(
    tail: &[u8],
    head: Option<&[u8]>,
) -> (
    Option<u64>,
    Option<String>,
    Option<u32>,
    Option<String>,
    Option<u64>,
) {
    let mut model: Option<String> = None;
    let mut window: Option<u64> = None;
    let mut turns: u32 = 0;
    let mut resp_turns: u32 = 0;
    let mut tokens: Option<u64> = None;
    let mut ts: Option<String> = None;

    for l in lines(tail) {
        let is_tc = memchr::memmem::find(l, b"turn_context").is_some();
        let is_tok = memchr::memmem::find(l, b"token_count").is_some();
        let is_resp = memchr::memmem::find(l, b"response_item").is_some();
        if !is_tc && !is_tok && !is_resp {
            continue;
        }
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(l) else {
            continue;
        };
        match ty_of(&v) {
            "turn_context" => {
                if let Some(m) = v
                    .pointer("/payload/model")
                    .and_then(|x| x.as_str())
                    .and_then(valid_model_name)
                {
                    model = Some(m);
                }
                if let Some(w) = v
                    .pointer("/payload/model_context_window")
                    .and_then(|x| x.as_u64())
                    .filter(|&w| w > 0)
                {
                    window = Some(w);
                }
            }
            "event_msg"
                if v.pointer("/payload/type").and_then(|x| x.as_str()) == Some("token_count") =>
            {
                let Some(info) = v.pointer("/payload/info").filter(|i| i.is_object()) else {
                    continue;
                };
                if let Some(w) = info
                    .get("model_context_window")
                    .and_then(|x| x.as_u64())
                    .filter(|&w| w > 0)
                {
                    window = Some(w);
                }
                let last = info.get("last_token_usage").filter(|u| u.is_object());
                let tot = info.get("total_token_usage").filter(|u| u.is_object());
                let t = last
                    .and_then(|u| u.get("input_tokens").or_else(|| u.get("total_tokens")))
                    .and_then(|x| x.as_u64())
                    .or_else(|| {
                        tot.and_then(|u| u.get("input_tokens").or_else(|| u.get("total_tokens")))
                            .and_then(|x| x.as_u64())
                    });
                if t.is_some() {
                    turns = turns.saturating_add(1);
                    tokens = t;
                    ts = v
                        .get("timestamp")
                        .and_then(|x| x.as_str())
                        .filter(|s| s.len() <= 40)
                        .map(String::from);
                }
            }
            "response_item"
                if v.pointer("/payload/type").and_then(|x| x.as_str()) == Some("message")
                    && v.pointer("/payload/role").and_then(|x| x.as_str()) == Some("assistant") =>
            {
                resp_turns = resp_turns.saturating_add(1);
            }
            _ => {}
        }
    }

    if model.is_none() {
        if let Some(h) = head {
            for l in lines(h) {
                if memchr::memmem::find(l, b"turn_context").is_none() {
                    continue;
                }
                if let Ok(v) = serde_json::from_slice::<serde_json::Value>(l) {
                    if ty_of(&v) == "turn_context" {
                        if let Some(m) = v
                            .pointer("/payload/model")
                            .and_then(|x| x.as_str())
                            .and_then(valid_model_name)
                        {
                            model = Some(m);
                        }
                        if window.is_none() {
                            window = v
                                .pointer("/payload/model_context_window")
                                .and_then(|x| x.as_u64())
                                .filter(|&w| w > 0);
                        }
                    }
                }
            }
        }
    }

    let total_turns = if turns > 0 { turns } else { resp_turns };
    let turns_opt = (total_turns > 0).then_some(total_turns);
    (tokens, model, turns_opt, ts, window)
}

fn ctx_one_codex(path: &Path) -> TranscriptCtx {
    let mut out = TranscriptCtx::default();
    if let Some(tail) = read_tail(path, TRANSCRIPT_TAIL_BYTES) {
        let head = read_head(path, TRANSCRIPT_HEAD_BYTES);
        (out.tokens, out.model, out.turns, out.ts, out.window) =
            codex_ctx_of(&tail, head.as_deref());
    }
    out
}

fn ctx_one_opencode(msg_root: &Path, session_id: &str, key: &str) -> TranscriptCtx {
    let mut out = TranscriptCtx {
        path: key.to_string(),
        ..Default::default()
    };
    if !safe_id(session_id) {
        return out;
    }
    let dir = msg_root.join(session_id);
    let Ok(cdir) = std::fs::canonicalize(&dir) else {
        return out;
    };
    if !cdir.starts_with(msg_root) {
        return out;
    }
    let Ok(rd) = std::fs::read_dir(&cdir) else {
        return out;
    };
    let mut turns: u32 = 0;
    let mut best: Option<(u64, String, u64, Option<String>, Option<String>)> = None;
    for e in rd.flatten().take(2000) {
        if !e.file_type().ok().is_some_and(|t| t.is_file()) {
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".json") {
            continue;
        }
        let p = e.path();
        let Some((bytes, _)) = read_bounded(&p, 256 << 10) else {
            continue;
        };
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            continue;
        };
        if v.get("role").and_then(|r| r.as_str()) != Some("assistant") {
            continue;
        }
        turns = turns.saturating_add(1);
        let Some(toks) = v.get("tokens").filter(|t| t.is_object()) else {
            continue;
        };
        let inp = toks.get("input").and_then(|x| x.as_u64());
        let out_t = toks.get("output").and_then(|x| x.as_u64());
        let cr = toks
            .get("cache")
            .and_then(|c| c.get("read"))
            .and_then(|x| x.as_u64());
        let cw = toks
            .get("cache")
            .and_then(|c| c.get("write"))
            .and_then(|x| x.as_u64());
        if inp.is_none() && out_t.is_none() && cr.is_none() && cw.is_none() {
            continue;
        }
        let total_ctx = inp
            .unwrap_or(0)
            .saturating_add(cr.unwrap_or(0))
            .saturating_add(cw.unwrap_or(0));
        let model = v
            .get("modelID")
            .or_else(|| v.pointer("/model/modelID"))
            .and_then(|m| m.as_str())
            .and_then(valid_model_name);
        let ts_ms = v
            .pointer("/time/completed")
            .or_else(|| v.pointer("/time/created"))
            .and_then(|x| x.as_u64())
            .or_else(|| {
                std::fs::metadata(&p)
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as u64)
            })
            .unwrap_or(0);
        let ts = v
            .pointer("/time/completed")
            .or_else(|| v.pointer("/time/created"))
            .and_then(|x| {
                x.as_u64()
                    .map(|n| n.to_string())
                    .or_else(|| x.as_str().map(String::from))
            });
        let replace = match &best {
            None => true,
            Some((bt, bn, _, _, _)) => ts_ms > *bt || (ts_ms == *bt && name > *bn),
        };
        if replace {
            best = Some((ts_ms, name, total_ctx, model, ts));
        }
    }
    if turns > 0 {
        out.turns = Some(turns);
    }
    if let Some((_, _, tokens, model, ts)) = best {
        out.tokens = Some(tokens);
        out.model = model;
        out.ts = ts;
    }
    out
}

/// Texto de un prompt de usuario (`message.content` como cadena o lista de bloques `text`), ya limpio.
fn prompt_text(v: &serde_json::Value) -> Option<String> {
    let c = v.get("message")?.get("content")?;
    let raw = match c {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(a) => a
            .iter()
            .find(|b| b.get("type").and_then(|t| t.as_str()) == Some("text"))?
            .get("text")?
            .as_str()?
            .to_string(),
        _ => return None,
    };
    clean_title(&raw)
}

/// Una sola línea, sin controles, recortada a `TRANSCRIPT_TITLE_MAX` caracteres; vacío ⇒ `None`.
fn clean_title(s: &str) -> Option<String> {
    let one: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let t = one.split_whitespace().collect::<Vec<_>>().join(" ");
    (!t.is_empty()).then(|| t.chars().take(TRANSCRIPT_TITLE_MAX).collect())
}

/// Título: `ai-title` de la cola; si no, el primer prompt de la cabeza (S327).
pub fn title_of(head: Option<&[u8]>, tail: Option<&[u8]>) -> Option<String> {
    if let Some(t) = tail {
        for l in lines(t).rev() {
            if memchr::memmem::find(l, b"ai-title").is_none() {
                continue;
            }
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(l) else {
                continue;
            };
            if ty_of(&v) != "ai-title" {
                continue;
            }
            let s = ["aiTitle", "ai_title", "title"]
                .iter()
                .find_map(|k| v.get(*k).and_then(|x| x.as_str()));
            if let Some(t) = s.and_then(clean_title) {
                return Some(t);
            }
        }
    }
    for l in lines(head?) {
        let maybe_user = memchr::memmem::find(l, b"user").is_some();
        let maybe_agy = memchr::memmem::find(l, b"USER_INPUT").is_some();
        if !maybe_user && !maybe_agy {
            continue;
        }
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(l) else {
            continue;
        };
        match ty_of(&v) {
            "user" => {
                if let Some(t) = prompt_text(&v) {
                    return Some(t);
                }
            }
            "USER_INPUT" => {
                if let Some(t) = v
                    .get("content")
                    .and_then(|c| c.as_str())
                    .and_then(clean_title)
                {
                    return Some(t);
                }
            }
            _ => {}
        }
    }
    None
}

/// Cuenta líneas de mensajes de Claude (`user`/`assistant`), Antigravity (`USER_INPUT`/`PLANNER_RESPONSE`) o
/// Codex (`response_item` user/assistant o `event_msg` `user_message`/`agent_message`) leyendo ≤ `TRANSCRIPT_COUNT_MAX_BYTES`.
pub fn count_messages(p: &Path) -> Option<(u64, bool)> {
    let (f, len) = open_regular(p)?;
    let mut r = std::io::BufReader::with_capacity(64 << 10, f.take(TRANSCRIPT_COUNT_MAX_BYTES));
    let mut line = Vec::new();
    let (mut n, mut codex_resp, mut codex_ev, mut read) = (0u64, 0u64, 0u64, 0u64);
    loop {
        line.clear();
        let got = std::io::BufRead::read_until(&mut r, b'\n', &mut line).ok()?;
        if got == 0 {
            break;
        }
        read += got as u64;
        let head = &line[..line.len().min(512)];
        if memchr::memmem::find(head, br#""type":"user""#).is_some()
            || memchr::memmem::find(head, br#""type":"assistant""#).is_some()
            || memchr::memmem::find(head, br#""type":"USER_INPUT""#).is_some()
            || memchr::memmem::find(head, br#""type":"PLANNER_RESPONSE""#).is_some()
        {
            n += 1;
        } else if memchr::memmem::find(&line, b"\"response_item\"").is_some() {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&line) {
                if ty_of(&v) == "response_item"
                    && v.pointer("/payload/type").and_then(|x| x.as_str()) == Some("message")
                    && matches!(
                        v.pointer("/payload/role").and_then(|x| x.as_str()),
                        Some("user" | "assistant")
                    )
                {
                    codex_resp += 1;
                }
            }
        } else if memchr::memmem::find(&line, b"\"event_msg\"").is_some() {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&line) {
                if ty_of(&v) == "event_msg"
                    && matches!(
                        v.pointer("/payload/type").and_then(|x| x.as_str()),
                        Some("user_message" | "agent_message")
                    )
                {
                    codex_ev += 1;
                }
            }
        }
    }
    let total = if n > 0 {
        n
    } else if codex_resp > 0 {
        codex_resp
    } else {
        codex_ev
    };
    Some((total, len > read))
}

/// Id de sesión de una entrada de directorio: fichero regular (no symlink) `<id>.jsonl` con id seguro.
fn is_session_file(e: &std::fs::DirEntry) -> Option<String> {
    if !e.file_type().ok()?.is_file() {
        return None;
    }
    let name = e.file_name();
    let id = name.to_str()?.strip_suffix(".jsonl")?;
    safe_id(id).then(|| id.to_string())
}

/// Directorio de sesiones de un `cwd`: el nombre derivado si existe; si no, el primer subdirectorio cuyo `cwd` de cabecera coincide.
fn project_dir(root: &Path, cwd: &str, truncated: &mut bool) -> Option<PathBuf> {
    let direct = root.join(dir_name(cwd));
    if std::fs::symlink_metadata(&direct).is_ok_and(|m| m.is_dir()) {
        return Some(direct);
    }
    let mut dirs = std::fs::read_dir(root).ok()?.flatten();
    for e in dirs.by_ref().take(2000) {
        if !e.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(e.path()) else {
            continue;
        };
        let Some(first) = rd.flatten().find(|f| is_session_file(f).is_some()) else {
            continue;
        };
        let Some(head) = read_head(&first.path(), TRANSCRIPT_HEAD_BYTES) else {
            continue;
        };
        let hit = lines(&head).any(|l| {
            memchr::memmem::find(l, b"\"cwd\"").is_some()
                && serde_json::from_slice::<serde_json::Value>(l)
                    .ok()
                    .is_some_and(|v| v.get("cwd").and_then(|c| c.as_str()) == Some(cwd))
        });
        if hit {
            return Some(e.path());
        }
    }
    *truncated |= dirs.next().is_some();
    None
}

struct HistEntry {
    id: String,
    mtime: u64,
    size: u64,
    path: PathBuf,
    agent: Option<String>,
    fallback_title: Option<String>,
    opencode_messages: Option<u64>,
}

pub(crate) fn norm_cwd(p: &str) -> &str {
    let t = p.trim_end_matches('/');
    if t.is_empty() && p.starts_with('/') {
        "/"
    } else {
        t
    }
}

/// Sesiones de Antigravity para `cwd`, leídas de `$HOME/.gemini/antigravity-cli/{history.jsonl,brain,annotations}`.
fn antigravity_history(agy_dir: &Path, cwd: &str, truncated: &mut bool) -> Vec<HistEntry> {
    let want = norm_cwd(cwd);
    let hist = agy_dir.join("history.jsonl");
    let Some((f, len)) = open_regular(&hist) else {
        return vec![];
    };
    const MAX_HIST: u64 = 4 << 20;
    let mut f = f;
    let start = len.saturating_sub(MAX_HIST);
    *truncated |= start > 0;
    if f.seek(SeekFrom::Start(start)).is_err() {
        return vec![];
    }
    let mut buf = Vec::with_capacity(len.min(MAX_HIST) as usize);
    if f.take(MAX_HIST).read_to_end(&mut buf).is_err() {
        return vec![];
    }
    if start > 0 {
        let cut = memchr::memchr(b'\n', &buf).map_or(buf.len(), |i| i + 1);
        buf.drain(..cut);
    }
    // Último `display` y `timestamp` por conversationId cuyo workspace coincide con `cwd`.
    let mut matched: std::collections::HashMap<String, (Option<String>, u64)> =
        std::collections::HashMap::new();
    for line in lines(&buf) {
        if memchr::memmem::find(line, b"conversationId").is_none() {
            continue;
        }
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(line) else {
            continue;
        };
        let Some(ws) = v.get("workspace").and_then(|x| x.as_str()) else {
            continue;
        };
        if norm_cwd(ws) != want {
            continue;
        }
        let Some(id) = v.get("conversationId").and_then(|x| x.as_str()) else {
            continue;
        };
        if !safe_id(id) {
            continue;
        }
        let disp = v
            .get("display")
            .and_then(|x| x.as_str())
            .and_then(clean_title);
        let ts_s = v
            .get("timestamp")
            .and_then(|x| x.as_u64())
            .map_or(0, |ms| ms / 1000);
        let entry = matched.entry(id.to_string()).or_insert((None, 0));
        if entry.0.is_none() {
            entry.0 = disp;
        }
        entry.1 = entry.1.max(ts_s);
    }
    let brain = agy_dir.join("brain");
    let mut out = Vec::new();
    for (id, (disp, ts_s)) in matched {
        let p = brain
            .join(&id)
            .join(".system_generated/logs/transcript.jsonl");
        let Some((f, size)) = open_regular(&p) else {
            continue;
        };
        let mtime = f
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(ts_s, |d| d.as_secs());
        out.push(HistEntry {
            id,
            mtime,
            size,
            path: p,
            agent: Some("antigravity".into()),
            fallback_title: disp,
            opencode_messages: None,
        });
    }
    out
}

/// Visita los archivos regulares sin seguir enlaces. Devuelve si quedó parte
/// del árbol sin leer por profundidad, límite de archivos o error de E/S.
fn walk_confined_files(
    root: &Path,
    depth: usize,
    max_files: usize,
    pred: fn(&str) -> bool,
    mut visit: impl FnMut(PathBuf),
) -> bool {
    fn go(
        root: &Path,
        dir: &Path,
        depth: usize,
        remaining: &mut usize,
        pred: fn(&str) -> bool,
        visit: &mut impl FnMut(PathBuf),
    ) -> bool {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return true;
        };
        let mut truncated = false;
        for e in rd {
            let Ok((e, t)) = e.and_then(|e| e.file_type().map(|t| (e, t))) else {
                truncated = true;
                continue;
            };
            if !(t.is_dir() || t.is_file() && pred(&e.file_name().to_string_lossy())) {
                continue;
            }
            if *remaining == 0 {
                return true;
            }
            let p = e.path();
            if !std::fs::canonicalize(&p).is_ok_and(|c| c.starts_with(root)) {
                truncated = true;
                continue;
            }
            if t.is_dir() {
                truncated |= depth <= 1 || go(root, &p, depth - 1, remaining, pred, visit);
            } else {
                *remaining -= 1;
                visit(p);
            }
        }
        truncated
    }
    let mut remaining = max_files;
    go(root, root, depth, &mut remaining, pred, &mut visit)
}

fn opencode_session_files(root: &Path) -> (Vec<PathBuf>, bool) {
    let mut files = Vec::new();
    let truncated = walk_confined_files(root, 4, 2000, is_json_name, |p| files.push(p));
    files.sort();
    (files, truncated)
}

fn is_codex_rollout_name(name: &str) -> bool {
    name.starts_with("rollout-") && name.ends_with(".jsonl")
}

fn is_json_name(name: &str) -> bool {
    name.ends_with(".json")
}

fn codex_user_text(v: &serde_json::Value) -> Option<String> {
    let is_boilerplate = |s: &str| {
        let t = s.trim_start();
        t.starts_with("<environment_context>")
            || t.starts_with("<user_instructions>")
            || t.starts_with("<permissions instructions>")
    };
    match ty_of(v) {
        "event_msg"
            if v.pointer("/payload/type").and_then(|x| x.as_str()) == Some("user_message") =>
        {
            v.pointer("/payload/message")
                .or_else(|| v.pointer("/payload/text"))
                .and_then(|x| x.as_str())
                .filter(|s| !is_boilerplate(s))
                .and_then(clean_title)
        }
        "response_item"
            if v.pointer("/payload/type").and_then(|x| x.as_str()) == Some("message")
                && v.pointer("/payload/role").and_then(|x| x.as_str()) == Some("user") =>
        {
            let content = v.pointer("/payload/content")?;
            let raw = match content {
                serde_json::Value::String(s) => s.as_str(),
                serde_json::Value::Array(arr) => arr
                    .iter()
                    .filter_map(|item| {
                        let ty = item.get("type").and_then(|x| x.as_str()).unwrap_or("");
                        if ty == "input_text" || ty == "text" {
                            item.get("text").and_then(|x| x.as_str())
                        } else {
                            None
                        }
                    })
                    .find(|s| !is_boilerplate(s))?,
                _ => return None,
            };
            if is_boilerplate(raw) {
                return None;
            }
            clean_title(raw)
        }
        "user" => prompt_text(v),
        _ => None,
    }
}

pub(crate) fn valid_codex_cwd(s: &str) -> bool {
    s.starts_with('/') && s.len() <= 4096 && !s.chars().any(char::is_control)
}

struct CodexHead {
    id: Option<String>,
    cwd: Option<String>,
    started_at: Option<u64>,
}

fn codex_parse_head(head: &[u8]) -> CodexHead {
    let mut out = CodexHead {
        id: None,
        cwd: None,
        started_at: None,
    };
    for l in lines(head) {
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(l) else {
            continue;
        };
        if out.started_at.is_none() {
            out.started_at = v
                .get("timestamp")
                .or_else(|| v.pointer("/payload/timestamp"))
                .and_then(|x| x.as_str())
                .and_then(crate::usage::parse_ts)
                .map(|ms| ms / 1000);
        }
        match ty_of(&v) {
            "session_meta" => {
                if out.id.is_none() {
                    out.id = v
                        .pointer("/payload/id")
                        .and_then(|x| x.as_str())
                        .filter(|s| safe_id(s))
                        .map(String::from);
                }
                if out.cwd.is_none() {
                    out.cwd = v
                        .pointer("/payload/cwd")
                        .and_then(|x| x.as_str())
                        .filter(|s| valid_codex_cwd(s))
                        .map(String::from);
                }
            }
            "turn_context" if out.cwd.is_none() => {
                out.cwd = v
                    .pointer("/payload/cwd")
                    .and_then(|x| x.as_str())
                    .filter(|s| valid_codex_cwd(s))
                    .map(String::from);
            }
            _ => {}
        }
        if out.id.is_none() {
            out.id = v
                .get("session_id")
                .or_else(|| v.get("thread_id"))
                .or_else(|| v.get("id"))
                .and_then(|x| x.as_str())
                .filter(|s| safe_id(s))
                .map(String::from);
        }
        if out.cwd.is_none() {
            out.cwd = v
                .get("cwd")
                .and_then(|x| x.as_str())
                .filter(|s| valid_codex_cwd(s))
                .map(String::from);
        }
        if out.id.is_some() && out.cwd.is_some() && out.started_at.is_some() {
            break;
        }
    }
    out
}

/// Los rollouts pueden completar la carpeta en un `turn_context` posterior.
pub(crate) fn codex_line_cwd(line: &[u8]) -> Option<String> {
    codex_parse_head(line).cwd
}

/// Solo si falta la carpeta, busca el primer `cwd` válido más allá de la
/// cabecera. Respeta el presupuesto del conteo y señala un posible hueco.
fn codex_metadata(p: &Path, need_cwd: bool) -> Option<(CodexHead, bool)> {
    let head = read_head(p, TRANSCRIPT_HEAD_BYTES)?;
    let mut meta = codex_parse_head(&head);
    if !need_cwd || meta.cwd.is_some() {
        return Some((meta, false));
    }
    let (mut f, len) = open_regular(p)?;
    // read_head descarta la última línea incompleta. Retómala desde su inicio.
    let offset = head.len() as u64;
    f.seek(SeekFrom::Start(offset)).ok()?;
    let mut reader = BufReader::new(f.take(CODEX_METADATA_BYTES - offset));
    let mut line = Vec::new();
    while reader.read_until(b'\n', &mut line).ok()? > 0 {
        if memchr::memmem::find(&line, br#""cwd""#).is_some() {
            meta.cwd = codex_line_cwd(&line);
            if meta.cwd.is_some() {
                return Some((meta, false));
            }
        }
        line.clear();
    }
    if len > CODEX_METADATA_BYTES {
        meta.cwd = codex_parse_head(&read_tail(p, TRANSCRIPT_TAIL_BYTES)?).cwd;
        return Some((meta, true));
    }
    Some((meta, false))
}

/// Comprobación rápida de la cabecera en `usage.rs`. El lector incremental
/// de uso también procesa `codex_line_cwd` si la carpeta se declara después.
pub fn codex_head_cwd(p: &Path) -> Option<String> {
    codex_line_cwd(&read_head(p, TRANSCRIPT_HEAD_BYTES)?)
}

fn codex_tail_updated_at(tail: &[u8]) -> Option<u64> {
    for l in lines(tail).rev() {
        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(l) {
            if let Some(ms) = v
                .get("timestamp")
                .and_then(|x| x.as_str())
                .and_then(crate::usage::parse_ts)
            {
                return Some(ms / 1000);
            }
        }
    }
    None
}

fn codex_id_from_filename(p: &Path) -> Option<String> {
    let stem = p.file_stem()?.to_str()?;
    // `rollout-2026-01-01T10-00-00-0194f1c2-0000-7000-8000-000000000001` -> UUID o sufijo
    if let Some(rest) = stem.strip_prefix("rollout-") {
        // Si trae timestamp `YYYY-MM-DDTHH-MM-SS-<id>` (20 chars + `-`)
        if rest.len() > 20 && rest.as_bytes()[19] == b'-' {
            let cand = &rest[20..];
            if safe_id(cand) {
                return Some(cand.to_string());
            }
        }
        if safe_id(rest) {
            return Some(rest.to_string());
        }
    }
    safe_id(stem).then(|| stem.to_string())
}

/// Índice efímero del lote. Solo conserva metadatos de las sesiones del
/// proyecto o de los ID solicitados. Los títulos se leen tras aplicar el límite.
#[derive(Default)]
struct CodexIndex {
    by_id: HashMap<String, CodexRollout>,
    ctx_by_path: HashMap<PathBuf, TranscriptCtx>,
    truncated: bool,
}

struct CodexRollout {
    path: PathBuf,
    mtime: u64,
    size: u64,
}

enum CodexQuery<'a> {
    Project(&'a str),
    Ids(HashSet<&'a str>),
}

impl CodexIndex {
    fn scan(root: &Path, query: CodexQuery<'_>) -> Self {
        let mut index = Self::default();
        index.truncated |=
            walk_confined_files(root, 6, usize::MAX, is_codex_rollout_name, |path| {
                let Some((meta, truncated)) =
                    codex_metadata(&path, matches!(query, CodexQuery::Project(_)))
                else {
                    index.truncated = true;
                    return;
                };
                index.truncated |= truncated;
                let Some(id) = meta.id.or_else(|| codex_id_from_filename(&path)) else {
                    return;
                };
                match &query {
                    CodexQuery::Project(cwd) if meta.cwd.as_deref().map(norm_cwd) != Some(*cwd) => {
                        return
                    }
                    CodexQuery::Ids(ids) if !ids.contains(id.as_str()) => return,
                    _ => {}
                }
                let Some((f, size)) = open_regular(&path) else {
                    index.truncated = true;
                    return;
                };
                let mtime = read_tail(&path, TRANSCRIPT_TAIL_BYTES)
                    .and_then(|t| codex_tail_updated_at(&t))
                    .or(meta.started_at)
                    .or_else(|| {
                        f.metadata()
                            .ok()?
                            .modified()
                            .ok()?
                            .duration_since(std::time::UNIX_EPOCH)
                            .ok()
                            .map(|d| d.as_secs())
                    })
                    .unwrap_or(0);
                // Si hay copias, la actividad más reciente gana independientemente del orden del FS.
                if index
                    .by_id
                    .get(&id)
                    .is_none_or(|old| (mtime, &path) > (old.mtime, &old.path))
                {
                    index.by_id.insert(id, CodexRollout { path, mtime, size });
                }
            });
        index
    }

    fn context(&mut self, path: PathBuf, orig: &str) -> TranscriptCtx {
        let mut ctx = self
            .ctx_by_path
            .entry(path)
            .or_insert_with_key(|p| ctx_one_codex(p))
            .clone();
        ctx.path = orig.to_string();
        ctx
    }
}

fn codex_title(path: &Path) -> Option<String> {
    let head = read_head(path, TRANSCRIPT_HEAD_BYTES)?;
    let title = lines(&head).find_map(|line| codex_user_text(&serde_json::from_slice(line).ok()?));
    title
}

fn opencode_ts_secs(v: &serde_json::Value) -> Option<u64> {
    let raw = v
        .pointer("/time/updated")
        .or_else(|| v.pointer("/time/created"))
        .and_then(|x| x.as_u64())?;
    Some(if raw >= 10_000_000_000 {
        raw / 1000
    } else {
        raw
    })
}

fn count_opencode_messages(msg_root: &Path, session_id: &str) -> Option<(u64, bool)> {
    if !safe_id(session_id) {
        return None;
    }
    let dir = std::fs::canonicalize(msg_root.join(session_id)).ok()?;
    if !dir.starts_with(msg_root) {
        return None;
    }
    let rd = std::fs::read_dir(&dir).ok()?;
    let mut n = 0u64;
    let mut capped = false;
    for e in rd.flatten() {
        if !e.file_type().ok().is_some_and(|t| t.is_file()) {
            continue;
        }
        if e.file_name().to_str().is_some_and(is_json_name) {
            if n >= 10_000 {
                capped = true;
                break;
            }
            n += 1;
        }
    }
    Some((n, capped))
}

/// Mapa `session_id -> cwd` leído de `~/.local/share/opencode/storage/session/**/*.json` (para `usage.rs`).
pub fn opencode_session_cwds(storage_root: &Path) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    let Ok(sess_root) = std::fs::canonicalize(storage_root.join("session")) else {
        return map;
    };
    for p in opencode_session_files(&sess_root).0 {
        let Some((bytes, _)) = read_bounded(&p, 256 << 10) else {
            continue;
        };
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            continue;
        };
        let id = v
            .get("id")
            .and_then(|x| x.as_str())
            .or_else(|| p.file_stem().and_then(|s| s.to_str()))
            .filter(|s| safe_id(s));
        let dir = v
            .get("directory")
            .or_else(|| v.get("cwd"))
            .and_then(|x| x.as_str())
            .filter(|s| s.starts_with('/'));
        if let (Some(id), Some(dir)) = (id, dir) {
            map.insert(id.to_string(), dir.to_string());
        }
    }
    map
}

fn opencode_history(
    session_root: &Path,
    msg_root: Option<&Path>,
    cwd: &str,
    count_ids: &[String],
) -> (Vec<HistEntry>, bool) {
    let want = norm_cwd(cwd);
    let (files, truncated) = opencode_session_files(session_root);
    let mut out = Vec::new();
    for p in files {
        let Some((bytes, size)) = read_bounded(&p, 256 << 10) else {
            continue;
        };
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            continue;
        };
        let Some(dir) = v
            .get("directory")
            .or_else(|| v.get("cwd"))
            .and_then(|x| x.as_str())
        else {
            continue;
        };
        if norm_cwd(dir) != want {
            continue;
        }
        let Some(id) = v
            .get("id")
            .and_then(|x| x.as_str())
            .or_else(|| p.file_stem().and_then(|s| s.to_str()))
            .filter(|s| safe_id(s))
            .map(String::from)
        else {
            continue;
        };
        let file_mtime = std::fs::metadata(&p)
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());
        let mtime = opencode_ts_secs(&v).unwrap_or(file_mtime);
        let title = v
            .get("title")
            .and_then(|x| x.as_str())
            .and_then(clean_title);
        let opencode_messages = if count_ids.contains(&id) {
            msg_root.and_then(|mr| count_opencode_messages(mr, &id).map(|(n, _)| n))
        } else {
            None
        };
        out.push(HistEntry {
            id,
            mtime,
            size,
            path: p,
            agent: Some("opencode".into()),
            fallback_title: title,
            opencode_messages,
        });
    }
    (out, truncated)
}

#[derive(Default)]
pub struct Roots {
    pub claude_root: Option<PathBuf>,
    pub agy_roots: Vec<PathBuf>,
    pub agy_dir: Option<PathBuf>,
    pub codex_root: Option<PathBuf>,
    pub opencode_storage: Option<PathBuf>,
    pub opencode_sessions: Option<PathBuf>,
    pub opencode_messages: Option<PathBuf>,
}

impl Roots {
    fn from_env() -> Self {
        let opencode_storage = opencode_storage_dir().and_then(|r| std::fs::canonicalize(r).ok());
        let opencode_sessions = opencode_storage
            .as_ref()
            .and_then(|s| std::fs::canonicalize(s.join("session")).ok());
        let opencode_messages = opencode_storage
            .as_ref()
            .and_then(|s| std::fs::canonicalize(s.join("message")).ok());
        Roots {
            claude_root: projects_root().and_then(|r| std::fs::canonicalize(r).ok()),
            agy_roots: antigravity_brain_roots(),
            agy_dir: antigravity_dir().filter(|d| d.is_dir()),
            codex_root: codex_sessions_dir().and_then(|r| std::fs::canonicalize(r).ok()),
            opencode_storage,
            opencode_sessions,
            opencode_messages,
        }
    }
    fn any(&self) -> bool {
        self.claude_root.is_some()
            || !self.agy_roots.is_empty()
            || self.agy_dir.is_some()
            || self.codex_root.is_some()
            || self.opencode_storage.is_some()
    }
}

fn history_with(roots: &Roots, req: &TranscriptReq) -> Result<TranscriptData, String> {
    let cwd = req.cwd.as_deref().unwrap_or("");
    if !cwd.starts_with('/') || cwd.contains('\0') || cwd.len() > 4096 {
        return Err("cwd no válido (solo POSIX absolutas)".into());
    }
    if req.count.len() > TRANSCRIPT_MAX_COUNT {
        return Err("demasiados ids en count".into());
    }
    if let Some(id) = req.count.iter().find(|i| !safe_id(i)) {
        let id: String = id.chars().take(20).collect();
        return Err(format!("id de sesión no válido: {id}"));
    }
    let limit = match req.limit {
        None | Some(0) => TRANSCRIPT_MAX_SESSIONS,
        Some(n) => (n as usize).min(TRANSCRIPT_MAX_SESSIONS),
    };
    let mut data = TranscriptData {
        op: TRANSCRIPT_OP_HISTORY.into(),
        ..Default::default()
    };
    let mut entries: Vec<HistEntry> = Vec::new();
    if let Some(root) = roots.claude_root.as_deref() {
        if let Some(dir) = project_dir(root, cwd, &mut data.truncated) {
            let claude_entries = std::fs::read_dir(&dir)
                .map_err(|_| "no se pudo listar el proyecto".to_string())?
                .flatten()
                .filter_map(|e| {
                    let id = is_session_file(&e)?;
                    let m = e.metadata().ok()?;
                    let mtime = m
                        .modified()
                        .ok()?
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_secs());
                    let path = dir.join(format!("{id}.jsonl"));
                    Some(HistEntry {
                        id,
                        mtime,
                        size: m.len(),
                        path,
                        agent: None,
                        fallback_title: None,
                        opencode_messages: None,
                    })
                });
            entries.extend(claude_entries);
        }
    }
    if let Some(agy) = roots.agy_dir.as_deref() {
        entries.extend(antigravity_history(agy, cwd, &mut data.truncated));
    }
    if let Some(codex) = roots.codex_root.as_deref() {
        let index = CodexIndex::scan(codex, CodexQuery::Project(norm_cwd(cwd)));
        data.truncated |= index.truncated;
        entries.extend(index.by_id.into_iter().map(|(id, r)| HistEntry {
            id,
            mtime: r.mtime,
            size: r.size,
            path: r.path,
            agent: Some("codex".into()),
            fallback_title: None,
            opencode_messages: None,
        }));
    }
    if let Some(oc_sess) = roots.opencode_sessions.as_deref() {
        let (oc_entries, truncated) =
            opencode_history(oc_sess, roots.opencode_messages.as_deref(), cwd, &req.count);
        entries.extend(oc_entries);
        data.truncated |= truncated;
    }
    entries.sort_by(|a, b| b.mtime.cmp(&a.mtime).then_with(|| a.id.cmp(&b.id)));
    data.truncated |= entries.len() > limit;
    entries.truncate(limit);
    for e in entries {
        let title = match e.agent.as_deref() {
            Some("antigravity") => roots
                .agy_dir
                .as_deref()
                .and_then(|d| crate::gitagents::agy_annotation_title(d, &e.id))
                .or_else(|| {
                    title_of(
                        read_head(&e.path, TRANSCRIPT_HEAD_BYTES).as_deref(),
                        read_tail(&e.path, TRANSCRIPT_TAIL_BYTES).as_deref(),
                    )
                })
                .or(e.fallback_title),
            Some("codex") => codex_title(&e.path),
            Some("opencode") => e.fallback_title,
            _ => title_of(
                read_head(&e.path, TRANSCRIPT_HEAD_BYTES).as_deref(),
                read_tail(&e.path, TRANSCRIPT_TAIL_BYTES).as_deref(),
            ),
        };
        let (messages, capped) = if req.count.contains(&e.id) {
            if e.agent.as_deref() == Some("opencode") {
                (e.opencode_messages, false)
            } else {
                count_messages(&e.path).map_or((None, false), |(n, c)| (Some(n), c))
            }
        } else {
            (None, false)
        };
        data.sessions.push(TranscriptSession {
            id: e.id,
            title,
            mtime: e.mtime,
            size: e.size,
            messages,
            capped,
            agent: e.agent,
        });
    }
    Ok(data)
}

enum CtxTarget {
    Jsonl(PathBuf),
    CodexId(String),
    OpenCodeId(String),
    BareId(String),
}

fn validate_ctx_target(
    roots: &Roots,
    jsonl_roots: &[PathBuf],
    p: &str,
) -> Result<CtxTarget, String> {
    if let Some(id) = p.strip_prefix("codex:") {
        return safe_id(id)
            .then(|| CtxTarget::CodexId(id.to_string()))
            .ok_or_else(|| "id de sesión Codex no válido".into());
    }
    if let Some(id) = p.strip_prefix("opencode:") {
        return safe_id(id)
            .then(|| CtxTarget::OpenCodeId(id.to_string()))
            .ok_or_else(|| "id de sesión OpenCode no válido".into());
    }
    if safe_id(p) {
        return Ok(CtxTarget::BareId(p.to_string()));
    }
    if let Some(oc_storage) = roots.opencode_storage.as_deref() {
        if let Ok(c) = confine_ext(&[oc_storage.to_path_buf()], p, "json") {
            if let Some(mr) = roots.opencode_messages.as_deref() {
                if let Ok(rel) = c.strip_prefix(mr) {
                    if let Some(sid) = rel
                        .components()
                        .next()
                        .and_then(|x| x.as_os_str().to_str())
                        .filter(|s| safe_id(s))
                    {
                        return Ok(CtxTarget::OpenCodeId(sid.to_string()));
                    }
                }
            }
            if let Some(sr) = roots.opencode_sessions.as_deref() {
                if c.starts_with(sr) {
                    let sid = read_bounded(&c, 256 << 10)
                        .and_then(|(b, _)| serde_json::from_slice::<serde_json::Value>(&b).ok())
                        .and_then(|v| v.get("id").and_then(|x| x.as_str()).map(String::from))
                        .or_else(|| c.file_stem().and_then(|s| s.to_str()).map(String::from))
                        .filter(|s| safe_id(s));
                    if let Some(id) = sid {
                        return Ok(CtxTarget::OpenCodeId(id));
                    }
                }
            }
            return Err("ruta fuera de raíces de transcripts permitidas".into());
        }
    }
    if jsonl_roots.is_empty() {
        return Err("ruta fuera de raíces de transcripts permitidas".into());
    }
    confine_any(jsonl_roots, p).map(CtxTarget::Jsonl)
}

fn resolve_ctx_target(
    roots: &Roots,
    codex: &mut CodexIndex,
    target: CtxTarget,
    orig: &str,
) -> TranscriptCtx {
    match target {
        CtxTarget::Jsonl(c) => {
            if roots
                .codex_root
                .as_deref()
                .is_some_and(|cr| c.starts_with(cr))
            {
                return codex.context(c, orig);
            }
            let mut out = TranscriptCtx {
                path: orig.to_string(),
                ..Default::default()
            };
            if let Some(tail) = read_tail(&c, TRANSCRIPT_TAIL_BYTES) {
                (out.tokens, out.model, out.turns, out.ts) = ctx_of(&tail);
            }
            out
        }
        CtxTarget::CodexId(id) => match codex.by_id.get(&id) {
            Some(r) => codex.context(r.path.clone(), orig),
            None => TranscriptCtx {
                path: orig.to_string(),
                ..Default::default()
            },
        },
        CtxTarget::OpenCodeId(id) => roots.opencode_messages.as_deref().map_or_else(
            || TranscriptCtx {
                path: orig.to_string(),
                ..Default::default()
            },
            |mr| ctx_one_opencode(mr, &id, orig),
        ),
        CtxTarget::BareId(id) => {
            if let Some(r) = codex.by_id.get(&id) {
                return codex.context(r.path.clone(), orig);
            }
            if let Some(mr) = roots.opencode_messages.as_deref() {
                let res = ctx_one_opencode(mr, &id, orig);
                if res.turns.is_some() || res.tokens.is_some() {
                    return res;
                }
            }
            TranscriptCtx {
                path: orig.to_string(),
                ..Default::default()
            }
        }
    }
}

/// Resuelve la petición contra las raíces canónicas permitidas. `Err(mensaje)` = `ERROR invalid`.
pub fn handle_all_roots(roots: &Roots, req: &TranscriptReq) -> Result<TranscriptData, String> {
    match req.op.as_str() {
        TRANSCRIPT_OP_CTX => {
            if req.paths.len() > TRANSCRIPT_MAX_PATHS {
                return Err(format!(
                    "TRANSCRIPT_REQ: {} rutas (máximo {TRANSCRIPT_MAX_PATHS})",
                    req.paths.len()
                ));
            }
            let mut jsonl_roots: Vec<PathBuf> = Vec::with_capacity(2 + roots.agy_roots.len());
            if let Some(r) = &roots.claude_root {
                jsonl_roots.push(r.clone());
            }
            jsonl_roots.extend(roots.agy_roots.iter().cloned());
            if let Some(r) = &roots.codex_root {
                jsonl_roots.push(r.clone());
            }
            if jsonl_roots.is_empty() && roots.opencode_storage.is_none() {
                return Err("TRANSCRIPT_REQ: sin raíces de transcripts".into());
            }
            // Valida TODAS antes de leer nada.
            let mut targets = Vec::with_capacity(req.paths.len());
            for p in &req.paths {
                targets.push((
                    p.as_str(),
                    validate_ctx_target(roots, &jsonl_roots, p)
                        .map_err(|e| format!("TRANSCRIPT_REQ: {e}"))?,
                ));
            }
            let ids: HashSet<_> = targets
                .iter()
                .filter_map(|(_, t)| match t {
                    CtxTarget::CodexId(id) | CtxTarget::BareId(id) => Some(id.as_str()),
                    _ => None,
                })
                .collect();
            let mut codex = match roots.codex_root.as_deref() {
                Some(root) if !ids.is_empty() => CodexIndex::scan(root, CodexQuery::Ids(ids)),
                _ => CodexIndex::default(),
            };
            let ctx = targets
                .into_iter()
                .map(|(orig, t)| resolve_ctx_target(roots, &mut codex, t, orig))
                .collect();
            Ok(TranscriptData {
                op: TRANSCRIPT_OP_CTX.into(),
                ctx,
                truncated: codex.truncated,
                ..Default::default()
            })
        }
        TRANSCRIPT_OP_HISTORY => {
            history_with(roots, req).map_err(|e| format!("TRANSCRIPT_REQ: {e}"))
        }
        _ => Err("TRANSCRIPT_REQ: op desconocida".into()),
    }
}

/// `TRANSCRIPT_REQ`: valida, lanza un hilo y responde `TRANSCRIPT_DATA` o `ERROR` (`invalid`, `timeout`, `busy`, `failed`).
pub fn transcript_req(out: &Out, id: u32, payload: &[u8]) {
    let Ok(req) = serde_json::from_slice::<TranscriptReq>(payload) else {
        return send_error_code(
            out,
            id,
            "TRANSCRIPT_REQ: JSON inválido".into(),
            CODE_INVALID,
        );
    };
    if req.op != TRANSCRIPT_OP_CTX && req.op != TRANSCRIPT_OP_HISTORY {
        return send_error_code(
            out,
            id,
            "TRANSCRIPT_REQ: op desconocida".into(),
            CODE_INVALID,
        );
    }
    let roots = Roots::from_env();
    if !roots.any() {
        // Sin raíces de transcripts en HOME: `history` devuelve vacío; `ctx` no puede validar ninguna ruta.
        if req.op == TRANSCRIPT_OP_HISTORY && req.cwd.as_deref().is_some_and(|c| c.starts_with('/'))
        {
            let d = TranscriptData {
                op: TRANSCRIPT_OP_HISTORY.into(),
                ..Default::default()
            };
            return send(out, TRANSCRIPT_DATA, id, &serde_json::to_vec(&d).unwrap());
        }
        return send_error_code(
            out,
            id,
            "TRANSCRIPT_REQ: sin raíces de transcripts".into(),
            CODE_INVALID,
        );
    }
    let Some(slot) = Slot::take() else {
        return send_error_code(
            out,
            id,
            "demasiadas consultas de transcripts en curso".into(),
            "busy",
        );
    };
    let o = out.clone();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _keep = slot;
        let _ = tx.send(handle_all_roots(&roots, &req));
    });
    std::thread::spawn(move || {
        match rx.recv_timeout(Duration::from_millis(TRANSCRIPT_TIMEOUT_MS)) {
            Ok(Ok(d)) => send(&o, TRANSCRIPT_DATA, id, &serde_json::to_vec(&d).unwrap()),
            Ok(Err(m)) => send_error_code(&o, id, m, CODE_INVALID),
            Err(RecvTimeoutError::Timeout) => send_error_code(
                &o,
                id,
                format!("transcripts no terminó en {TRANSCRIPT_TIMEOUT_MS} ms"),
                "timeout",
            ),
            Err(RecvTimeoutError::Disconnected) => send_error_code(
                &o,
                id,
                "transcripts: el hilo de E/S terminó sin resultado".into(),
                "failed",
            ),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put_rollout(path: &Path, id: &str, cwd: &str, updated: &str, tokens: u64) {
        let meta = serde_json::json!({
            "timestamp": "2026-01-01T00:00:00Z",
            "type": "session_meta", "payload": { "id": id, "cwd": cwd }
        });
        let usage = serde_json::json!({
            "timestamp": updated,
            "type": "event_msg",
            "payload": { "type": "token_count", "info": { "last_token_usage": { "input_tokens": tokens } } }
        });
        std::fs::write(path, format!("{meta}\n{usage}\n")).unwrap();
    }

    #[test]
    fn codex_historial_y_lote_tras_mas_de_2000_sesiones_ajenas() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let dir = root.join("2026/12/17");
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..2002 {
            put_rollout(
                &dir.join(format!("rollout-{i}.jsonl")),
                &format!("ajena-{i}"),
                "/work/otro",
                "2026-12-17T17:00:00Z",
                42,
            );
        }
        // Sobrescribe la última entrada del recorrido real sin cambiar el directorio.
        let paths: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        let last = paths.last().unwrap();
        put_rollout(last, "final", "/work/app/", "2026-12-17T16:00:00Z", 12_345);
        let roots = Roots {
            codex_root: Some(root),
            ..Default::default()
        };
        let req = TranscriptReq {
            op: TRANSCRIPT_OP_HISTORY.into(),
            cwd: Some("/work/app".into()),
            limit: Some(1),
            ..Default::default()
        };
        let history = handle_all_roots(&roots, &req).unwrap();
        assert_eq!(history.sessions.len(), 1);
        assert_eq!(history.sessions[0].id, "final");
        assert!(!history.truncated);

        let first_id = paths[0]
            .file_stem()
            .unwrap()
            .to_str()
            .unwrap()
            .strip_prefix("rollout-")
            .unwrap();
        let batch = TranscriptReq {
            op: TRANSCRIPT_OP_CTX.into(),
            paths: vec![
                "codex:final".into(),
                format!("codex:ajena-{first_id}"),
                "codex:ausente".into(),
                "final".into(),
                last.to_str().unwrap().into(),
                "codex:final".into(),
            ],
            ..Default::default()
        };
        let result = handle_all_roots(&roots, &batch).unwrap();
        assert!(!result.truncated);
        assert_eq!(result.ctx.len(), batch.paths.len());
        for (item, key) in result.ctx.iter().zip(batch.paths) {
            assert_eq!(item.path, key);
        }
        assert_eq!(
            result.ctx.iter().map(|c| c.tokens).collect::<Vec<_>>(),
            [
                Some(12_345),
                Some(42),
                None,
                Some(12_345),
                Some(12_345),
                Some(12_345)
            ]
        );

        // El límite se aplica a las sesiones del proyecto por última actividad.
        put_rollout(
            &paths[0],
            "anterior",
            "/work/app",
            "2026-02-01T00:00:00Z",
            10,
        );
        let history = handle_all_roots(&roots, &req).unwrap();
        assert_eq!(history.sessions.len(), 1);
        assert_eq!(history.sessions[0].id, "final");
        assert!(history.truncated);
    }

    #[test]
    fn codex_carpeta_tardia_y_limite_de_metadatos() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let path = root.join("rollout-inicial.jsonl");
        let roots = Roots {
            codex_root: Some(root),
            ..Default::default()
        };
        let req = TranscriptReq {
            op: TRANSCRIPT_OP_HISTORY.into(),
            cwd: Some("/work/app".into()),
            ..Default::default()
        };
        let meta = serde_json::json!({
            "type": "session_meta", "payload": {"id": "sesion", "cwd": "relativo"}
        });
        let turn = serde_json::json!({
            "type": "turn_context", "payload": {"cwd": "/work/app"}
        });
        let padding = " ".repeat(TRANSCRIPT_HEAD_BYTES as usize);
        let tail = " ".repeat(TRANSCRIPT_TAIL_BYTES as usize);
        std::fs::write(&path, format!("{meta}\n{padding}\n{turn}\n{tail}\n")).unwrap();
        assert!(codex_head_cwd(&path).is_none());
        let history = handle_all_roots(&roots, &req).unwrap();
        assert!(!history.truncated);
        assert_eq!(history.sessions[0].id, "sesion");

        // Si falta un tramo entre el presupuesto inicial y la cola, se avisa
        // incluso cuando ninguna de las entradas visibles pertenece al proyecto.
        let padding = " ".repeat(CODEX_METADATA_BYTES as usize);
        std::fs::write(&path, format!("{meta}\n{padding}\n{turn}\n{tail}\n")).unwrap();
        let partial = handle_all_roots(&roots, &req).unwrap();
        assert!(partial.truncated);
        assert!(partial.sessions.is_empty());
    }

    #[test]
    fn codex_indica_recorte_de_origen_sin_perder_resultados() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let deep = root.join("a/b/c/d/e/f");
        std::fs::create_dir_all(&deep).unwrap();
        put_rollout(
            &deep.join("rollout-oculta.jsonl"),
            "oculta",
            "/app",
            "2026-12-17T10:00:00Z",
            2,
        );
        put_rollout(
            &root.join("rollout-visible.jsonl"),
            "visible",
            "/app",
            "2026-12-17T11:00:00Z",
            3,
        );
        let roots = Roots {
            codex_root: Some(root),
            ..Default::default()
        };
        let history = handle_all_roots(
            &roots,
            &TranscriptReq {
                op: TRANSCRIPT_OP_HISTORY.into(),
                cwd: Some("/app".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(history.truncated);
        assert_eq!(history.sessions.len(), 1);
        assert_eq!(history.sessions[0].id, "visible");
        let result = handle_all_roots(
            &roots,
            &TranscriptReq {
                op: TRANSCRIPT_OP_CTX.into(),
                paths: vec!["codex:visible".into(), "codex:oculta".into()],
                ..Default::default()
            },
        )
        .unwrap();
        assert!(result.truncated);
        assert_eq!(result.ctx[0].tokens, Some(3));
        assert_eq!(result.ctx[1].tokens, None);
    }

    #[test]
    fn codex_history_y_context_desde_tempdir() {
        let home = tempfile::tempdir().unwrap();
        let codex_dir = home.path().join(".codex/sessions/2026/02/10");
        std::fs::create_dir_all(&codex_dir).unwrap();

        let sid = "0194f1c2-0000-7000-8000-000000000099";
        let rollout = codex_dir.join(format!("rollout-2026-02-10T10-00-00-{sid}.jsonl"));
        let lines = [
            serde_json::json!({
                "timestamp": "2026-02-10T10:00:00Z",
                "type": "session_meta",
                "payload": {"id": sid, "timestamp": "2026-02-10T10:00:00Z", "cwd": "/work/codex-app"}
            }),
            serde_json::json!({
                "timestamp": "2026-02-10T10:00:01Z",
                "type": "response_item",
                "payload": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "<environment_context>cwd</environment_context>"}]}
            }),
            serde_json::json!({
                "timestamp": "2026-02-10T10:00:02Z",
                "type": "response_item",
                "payload": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "Implementa soporte de OpenCode"}]}
            }),
            serde_json::json!({
                "timestamp": "2026-02-10T10:00:05Z",
                "type": "turn_context",
                "payload": {"cwd": "/work/codex-app", "model": "gpt-5.3-codex"}
            }),
            serde_json::json!({
                "timestamp": "2026-02-10T10:00:10Z",
                "type": "response_item",
                "payload": {"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": "Listo"}]}
            }),
            serde_json::json!({
                "timestamp": "2026-02-10T10:01:00Z",
                "type": "event_msg",
                "payload": {
                    "type": "token_count",
                    "info": {
                        "model_context_window": 400000,
                        "last_token_usage": {"input_tokens": 12000, "cached_input_tokens": 8000, "output_tokens": 500, "total_tokens": 12500},
                        "total_token_usage": {"input_tokens": 12000, "output_tokens": 500, "total_tokens": 12500}
                    }
                }
            }),
        ];
        std::fs::write(
            &rollout,
            lines.iter().map(|v| format!("{v}\n")).collect::<String>(),
        )
        .unwrap();

        // Symlink fuera de ~/.codex/sessions debe ignorarse.
        let outside = tempfile::tempdir().unwrap();
        let evil = outside.path().join("rollout-evil.jsonl");
        std::fs::write(&evil, "{\"type\":\"session_meta\",\"payload\":{\"id\":\"evil\",\"cwd\":\"/work/codex-app\"}}\n").unwrap();
        std::os::unix::fs::symlink(&evil, codex_dir.join("rollout-evil.jsonl")).unwrap();

        let roots = Roots {
            codex_root: Some(std::fs::canonicalize(home.path().join(".codex/sessions")).unwrap()),
            ..Default::default()
        };

        let hist = handle_all_roots(
            &roots,
            &TranscriptReq {
                op: TRANSCRIPT_OP_HISTORY.into(),
                cwd: Some("/work/codex-app".into()),
                count: vec![sid.into()],
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(hist.sessions.len(), 1);
        let s = &hist.sessions[0];
        assert_eq!(s.id, sid);
        assert_eq!(s.agent.as_deref(), Some("codex"));
        assert_eq!(s.title.as_deref(), Some("Implementa soporte de OpenCode"));
        assert_eq!(s.messages, Some(3));
        assert!(s.mtime > 0);

        // Contexto por transcript_path y por session_id (`codex:<id>` y bare id).
        let c = handle_all_roots(
            &roots,
            &TranscriptReq {
                op: TRANSCRIPT_OP_CTX.into(),
                paths: vec![
                    rollout.to_string_lossy().into_owned(),
                    format!("codex:{sid}"),
                    sid.to_string(),
                ],
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(c.ctx.len(), 3);
        for item in &c.ctx {
            assert_eq!(item.tokens, Some(12_000));
            assert_eq!(item.model.as_deref(), Some("gpt-5.3-codex"));
            assert_eq!(item.window, Some(400_000));
            assert_eq!(item.turns, Some(1));
            assert_eq!(item.ts.as_deref(), Some("2026-02-10T10:01:00Z"));
        }
    }

    #[test]
    fn opencode_history_y_context_desde_tempdir() {
        let home = tempfile::tempdir().unwrap();
        let storage = home.path().join(".local/share/opencode/storage");
        let sess_dir = storage.join("session/proj-abc");
        let msg_dir = storage.join("message/ses_oc1");
        std::fs::create_dir_all(&sess_dir).unwrap();
        std::fs::create_dir_all(&msg_dir).unwrap();

        std::fs::write(
            sess_dir.join("ses_oc1.json"),
            serde_json::json!({
                "id": "ses_oc1",
                "directory": "/work/oc-app",
                "title": "Revisar permisos",
                "time": {"created": 1767261600000u64, "updated": 1767261700000u64}
            })
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            sess_dir.join("ses_other.json"),
            serde_json::json!({
                "id": "ses_other",
                "directory": "/work/otro",
                "title": "Otro proyecto",
                "time": {"created": 1767261600000u64}
            })
            .to_string(),
        )
        .unwrap();

        std::fs::write(
            msg_dir.join("msg_001.json"),
            serde_json::json!({
                "id": "msg_001",
                "sessionID": "ses_oc1",
                "role": "user",
                "time": {"created": 1767261601000u64}
            })
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            msg_dir.join("msg_002.json"),
            serde_json::json!({
                "id": "msg_002",
                "sessionID": "ses_oc1",
                "role": "assistant",
                "modelID": "claude-sonnet-4-5",
                "time": {"created": 1767261605000u64, "completed": 1767261610000u64},
                "tokens": {"input": 1200, "output": 300, "cache": {"read": 4000, "write": 500}}
            })
            .to_string(),
        )
        .unwrap();

        let st_canon = std::fs::canonicalize(&storage).unwrap();
        let roots = Roots {
            opencode_storage: Some(st_canon.clone()),
            opencode_sessions: Some(st_canon.join("session")),
            opencode_messages: Some(st_canon.join("message")),
            ..Default::default()
        };

        let hist = handle_all_roots(
            &roots,
            &TranscriptReq {
                op: TRANSCRIPT_OP_HISTORY.into(),
                cwd: Some("/work/oc-app".into()),
                count: vec!["ses_oc1".into()],
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(hist.sessions.len(), 1);
        let s = &hist.sessions[0];
        assert_eq!(s.id, "ses_oc1");
        assert_eq!(s.agent.as_deref(), Some("opencode"));
        assert_eq!(s.title.as_deref(), Some("Revisar permisos"));
        assert_eq!(s.mtime, 1_767_261_700);
        assert_eq!(s.messages, Some(2));

        let c = handle_all_roots(
            &roots,
            &TranscriptReq {
                op: TRANSCRIPT_OP_CTX.into(),
                paths: vec!["opencode:ses_oc1".into()],
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(c.ctx.len(), 1);
        assert_eq!(c.ctx[0].tokens, Some(1200 + 4000 + 500));
        assert_eq!(c.ctx[0].model.as_deref(), Some("claude-sonnet-4-5"));
        assert_eq!(c.ctx[0].turns, Some(1));
    }
}
