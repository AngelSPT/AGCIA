//! Story 149 (v1.9, FR-104/105, S325–S327): `TRANSCRIPT_REQ` -> `TRANSCRIPT_DATA` o `ERROR`. Solo lectura de
//! `~/.claude/projects/**/*.jsonl` (datos sensibles, R100): rutas canonicalizadas y confinadas bajo esa raíz, lecturas de
//! cabeza/cola acotadas, respuesta con números y metadatos (el título solo viaja en memoria hacia la UI), sin contenido en logs ni
//! caché de disco. Parser tolerante (R101): todo `Option`. Cada petición corre en su hilo (≤ `MAX_INFLIGHT`) con tope de tiempo.
use crate::{send, send_error_code, Out};
use agm_proto::*;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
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
fn open_regular(p: &Path) -> Option<(std::fs::File, u64)> {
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

/// Ruta canónica de un transcript: absoluta, sin NUL, `.jsonl`, y bajo alguna de las `roots` (ya canónicas)
/// tras resolver `..` y enlaces.
fn confine_any(roots: &[PathBuf], p: &str) -> Result<PathBuf, String> {
    if !p.starts_with('/') || p.contains('\0') || p.len() > 4096 {
        return Err("ruta no válida (solo POSIX absolutas)".into());
    }
    let c = std::fs::canonicalize(p)
        .map_err(|_| "ruta fuera de raíces de transcripts permitidas".to_string())?;
    if !roots.iter().any(|r| c.starts_with(r))
        || c.extension().and_then(|e| e.to_str()) != Some("jsonl")
    {
        return Err("ruta fuera de raíces de transcripts permitidas".into());
    }
    Ok(c)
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

fn ctx_one(roots: &[PathBuf], path: &str) -> Result<TranscriptCtx, String> {
    let c = confine_any(roots, path)?;
    let mut out = TranscriptCtx {
        path: path.to_string(),
        ..Default::default()
    };
    if let Some(tail) = read_tail(&c, TRANSCRIPT_TAIL_BYTES) {
        (out.tokens, out.model, out.turns, out.ts) = ctx_of(&tail);
    }
    Ok(out)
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

/// Cuenta líneas `user`/`assistant` (Claude) o `USER_INPUT`/`PLANNER_RESPONSE` (Antigravity) leyendo ≤ `TRANSCRIPT_COUNT_MAX_BYTES`. `(n, capped)`.
pub fn count_messages(p: &Path) -> Option<(u64, bool)> {
    let (f, len) = open_regular(p)?;
    let mut r = std::io::BufReader::with_capacity(64 << 10, f.take(TRANSCRIPT_COUNT_MAX_BYTES));
    let mut line = Vec::new();
    let (mut n, mut read) = (0u64, 0u64);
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
        }
    }
    Some((n, len > read))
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
fn project_dir(root: &Path, cwd: &str) -> Option<PathBuf> {
    let direct = root.join(dir_name(cwd));
    if std::fs::symlink_metadata(&direct).is_ok_and(|m| m.is_dir()) {
        return Some(direct);
    }
    for e in std::fs::read_dir(root).ok()?.flatten().take(2000) {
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
    None
}

struct HistEntry {
    id: String,
    mtime: u64,
    size: u64,
    path: PathBuf,
    agent: Option<String>,
    fallback_title: Option<String>,
}

fn norm_cwd(p: &str) -> &str {
    let t = p.trim_end_matches('/');
    if t.is_empty() && p.starts_with('/') {
        "/"
    } else {
        t
    }
}

/// Sesiones de Antigravity para `cwd`, leídas de `$HOME/.gemini/antigravity-cli/{history.jsonl,brain,annotations}`.
fn antigravity_history(agy_dir: &Path, cwd: &str) -> Vec<HistEntry> {
    let want = norm_cwd(cwd);
    let hist = agy_dir.join("history.jsonl");
    let Some((f, len)) = open_regular(&hist) else {
        return vec![];
    };
    const MAX_HIST: u64 = 4 << 20;
    let mut f = f;
    let start = len.saturating_sub(MAX_HIST);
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
        });
    }
    out
}

fn history(
    claude_root: Option<&Path>,
    agy_dir: Option<&Path>,
    req: &TranscriptReq,
) -> Result<TranscriptData, String> {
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
    if let Some(root) = claude_root {
        if let Some(dir) = project_dir(root, cwd) {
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
                    })
                });
            entries.extend(claude_entries);
        }
    }
    if let Some(agy) = agy_dir {
        entries.extend(antigravity_history(agy, cwd));
    }
    entries.sort_by(|a, b| b.mtime.cmp(&a.mtime).then_with(|| a.id.cmp(&b.id)));
    data.truncated = entries.len() > limit;
    entries.truncate(limit);
    for e in entries {
        let title = if e.agent.as_deref() == Some("antigravity") {
            agy_dir
                .and_then(|d| crate::gitagents::agy_annotation_title(d, &e.id))
                .or_else(|| {
                    title_of(
                        read_head(&e.path, TRANSCRIPT_HEAD_BYTES).as_deref(),
                        read_tail(&e.path, TRANSCRIPT_TAIL_BYTES).as_deref(),
                    )
                })
                .or(e.fallback_title)
        } else {
            title_of(
                read_head(&e.path, TRANSCRIPT_HEAD_BYTES).as_deref(),
                read_tail(&e.path, TRANSCRIPT_TAIL_BYTES).as_deref(),
            )
        };
        let (messages, capped) = if req.count.contains(&e.id) {
            count_messages(&e.path).map_or((None, false), |(n, c)| (Some(n), c))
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

/// Resuelve la petición contra las raíces canónicas permitidas. `Err(mensaje)` = `ERROR invalid`.
pub fn handle_roots(
    claude_root: Option<&Path>,
    agy_roots: &[PathBuf],
    agy_dir: Option<&Path>,
    req: &TranscriptReq,
) -> Result<TranscriptData, String> {
    match req.op.as_str() {
        TRANSCRIPT_OP_CTX => {
            if req.paths.len() > TRANSCRIPT_MAX_PATHS {
                return Err(format!(
                    "TRANSCRIPT_REQ: {} rutas (máximo {TRANSCRIPT_MAX_PATHS})",
                    req.paths.len()
                ));
            }
            let mut roots: Vec<PathBuf> = Vec::with_capacity(1 + agy_roots.len());
            if let Some(r) = claude_root {
                roots.push(r.to_path_buf());
            }
            roots.extend(agy_roots.iter().cloned());
            if roots.is_empty() {
                return Err("TRANSCRIPT_REQ: sin raíces de transcripts".into());
            }
            // Valida TODAS antes de leer nada.
            for p in &req.paths {
                confine_any(&roots, p).map_err(|e| format!("TRANSCRIPT_REQ: {e}"))?;
            }
            let ctx = req
                .paths
                .iter()
                .map(|p| ctx_one(&roots, p))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(TranscriptData {
                op: TRANSCRIPT_OP_CTX.into(),
                ctx,
                ..Default::default()
            })
        }
        TRANSCRIPT_OP_HISTORY => {
            history(claude_root, agy_dir, req).map_err(|e| format!("TRANSCRIPT_REQ: {e}"))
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
    let claude_root = projects_root().and_then(|r| std::fs::canonicalize(r).ok());
    let agy_roots = antigravity_brain_roots();
    let agy_dir = antigravity_dir().filter(|d| d.is_dir());
    if claude_root.is_none() && agy_roots.is_empty() && agy_dir.is_none() {
        // Sin ~/.claude/projects ni ~/.gemini/antigravity-cli: `history` no tiene nada que listar; `ctx` no puede validar ninguna ruta.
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
        let _ = tx.send(handle_roots(
            claude_root.as_deref(),
            &agy_roots,
            agy_dir.as_deref(),
            &req,
        ));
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
