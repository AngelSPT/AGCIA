//! Story 63 (FR-46, architecture §10.5b, S107/S120/S121, R29/R31): indexador de uso de IA a partir de los transcripts
//! de Claude Code (`~/.claude/projects/**/*.jsonl`, subagentes incluidos). Trama `USAGE_REQ` (0x10) -> `USAGE_PROGRESS`
//! (0x91) + `USAGE_DATA` (0x90); `USAGE_CANCEL` (0x11) la cancela.
//!
//! * Caché incremental `~/.cache/agcia/usage-v1.bin` (o `$XDG_CACHE_HOME/agcia/…`): por archivo guarda ruta, tamaño,
//!   mtime, offset ya consumido, agregados por hora UTC × modelo e intervalos de actividad. **Jamás texto de mensajes**:
//!   el esquema solo tiene rutas, nombres de modelo y contadores (test sobre el binario).
//! * Solo se leen los bytes añadidos desde el offset (líneas completas); una última línea sin `\n` (escritura en curso)
//!   no se consume y se vuelve a leer la próxima vez. Streaming por líneas con tope: nunca se carga un archivo entero.
//! * Hilos ≤ 2 con prioridad baja; cancelable. Cerrado = 0 wakeups: nada se vigila ni se programa aquí.
//! * Streaming de Claude: varias líneas `assistant` consecutivas con el mismo `message.id` cuentan UNA vez (se queda la
//!   última, que trae el `output_tokens` final).
//! * Otros agentes tras el trait [`UsageSource`] (R29): Codex se lee con un parser tolerante SIN verificar contra
//!   formatos reales (solo fixture sintético); Gemini/Antigravity solo se detectan. Sin carpetas, degradado silencioso.
use crate::lockok::LockOk;
use crate::{send, send_error_code, Out};
use agm_proto::*;
use memchr::memmem;
use serde::Deserialize;
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// S120: hueco máximo entre mensajes consecutivos de una sesión para contarlo como tiempo de agente.
pub const GAP_MS: u64 = 5 * 60 * 1000;
const HOUR_MS: u64 = 3_600_000;
/// Una línea mayor se salta sin guardarla (blobs de API): las líneas con `usage` son mucho menores.
const MAX_LINE: usize = 16 << 20;
const MAX_THREADS: usize = 2;
const CACHE_MAGIC: &[u8; 8] = b"AGCIAUS1";
const CACHE_VERSION: u64 = 1;

// ---------------------------------------------------------------- estado por archivo (lo que se cachea)

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct Counts {
    input: u64,
    output: u64,
    cache_create: u64,
    cache_read: u64,
    turns: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Contrib {
    h: u32,
    m: u16,
    c: Counts,
}

/// Un turno ya interpretado (sin texto).
pub struct Rec {
    pub ts_ms: u64,
    pub model: String,
    /// Hash de `message.id` (0 = sin id): turnos consecutivos con el mismo id son streaming del mismo mensaje.
    pub id_hash: u64,
    pub input: u64,
    pub output: u64,
    pub cache_create: u64,
    pub cache_read: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileState {
    path: String,
    /// Vacío si se examinó el registro sin encontrar carpeta. v1.9 guardaba «codex»
    /// antes de examinarla, lo que permite reconocer las sesiones por migrar.
    project: String,
    id: String,
    agent: String,
    sub: bool,
    size: u64,
    mtime_ns: u64,
    /// Bytes ya consumidos (siempre en un límite de línea).
    offset: u64,
    /// Huellas de los primeros 256 bytes y de los 64 bytes que preceden a `offset`: si alguna cambia, el archivo se
    /// reescribió (no solo se le añadió) y se reindexa desde 0.
    head: u64,
    tail: u64,
    first_ts: u64,
    last_ts: u64,
    last_id: u64,
    last: Option<Contrib>,
    /// Contexto del parser (Codex: modelo del último `turn_context`; total acumulado para deduplicar).
    ctx_model: String,
    aux: u64,
    models: Vec<String>,
    buckets: BTreeMap<(u32, u16), Counts>,
    /// Intervalos de actividad `(inicio, fin)` en ms: mensajes con hueco ≤ `GAP_MS` quedan en el mismo intervalo.
    ivs: Vec<(u64, u64)>,
}

impl FileState {
    fn model_idx(&mut self, m: &str) -> u16 {
        if let Some(i) = self.models.iter().position(|x| x == m) {
            return i as u16;
        }
        self.models.push(m.to_string());
        (self.models.len() - 1) as u16
    }

    /// Olvida todo lo indexado (conserva la identidad del archivo).
    fn reset_content(&mut self) {
        *self = FileState {
            path: std::mem::take(&mut self.path),
            project: std::mem::take(&mut self.project),
            id: std::mem::take(&mut self.id),
            agent: std::mem::take(&mut self.agent),
            sub: self.sub,
            ..Default::default()
        };
    }

    fn apply(&mut self, r: Rec) {
        if r.id_hash != 0 && r.id_hash == self.last_id {
            if let Some(c) = self.last.take() {
                if let Some(b) = self.buckets.get_mut(&(c.h, c.m)) {
                    b.input = b.input.saturating_sub(c.c.input);
                    b.output = b.output.saturating_sub(c.c.output);
                    b.cache_create = b.cache_create.saturating_sub(c.c.cache_create);
                    b.cache_read = b.cache_read.saturating_sub(c.c.cache_read);
                    b.turns = b.turns.saturating_sub(1);
                }
            }
        }
        let (h, m) = ((r.ts_ms / HOUR_MS) as u32, self.model_idx(&r.model));
        let c = Counts {
            input: r.input,
            output: r.output,
            cache_create: r.cache_create,
            cache_read: r.cache_read,
            turns: 1,
        };
        let b = self.buckets.entry((h, m)).or_default();
        b.input += c.input;
        b.output += c.output;
        b.cache_create += c.cache_create;
        b.cache_read += c.cache_read;
        b.turns += 1;
        self.last_id = r.id_hash;
        self.last = Some(Contrib { h, m, c });
        if self.first_ts == 0 || r.ts_ms < self.first_ts {
            self.first_ts = r.ts_ms;
        }
        self.last_ts = self.last_ts.max(r.ts_ms);
        match self.ivs.last_mut() {
            Some((s, e)) if r.ts_ms >= *s && r.ts_ms <= *e + GAP_MS => *e = (*e).max(r.ts_ms),
            _ => self.ivs.push((r.ts_ms, r.ts_ms)),
        }
    }
}

// ---------------------------------------------------------------- fuentes (R29)

pub struct FileRef {
    pub path: PathBuf,
    /// Una carpeta declarada sustituye la atribución anterior. Si falta, se conserva la conocida.
    pub project: Option<String>,
    pub id: String,
    pub sub: bool,
}

/// Un agente cuyos transcripts se pueden indexar. `detect` solo dice si existe su carpeta (degradado silencioso).
pub trait UsageSource: Sync {
    fn agent(&self) -> &'static str;
    fn detect(&self, home: &Path) -> bool;
    fn files(&self, home: &Path) -> Vec<FileRef>;
    /// `true` si cada archivo es un único objeto JSON (no JSONL por líneas).
    fn whole_file(&self) -> bool {
        false
    }
    /// Interpreta UNA línea completa (o el archivo JSON entero si `whole_file`); `None` = no es un turno con uso. Nunca debe guardar texto.
    fn parse(&self, line: &[u8], st: &mut FileState) -> Option<Rec>;
}

/// Recorre `root` (sin seguir enlaces) hasta `depth` niveles y devuelve los archivos que terminan en `ext` con su ruta relativa.
fn walk_ext(root: &Path, depth: usize, ext: &str) -> Vec<(PathBuf, Vec<String>)> {
    fn go(
        dir: &Path,
        rel: &mut Vec<String>,
        depth: usize,
        ext: &str,
        out: &mut Vec<(PathBuf, Vec<String>)>,
    ) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let Ok(t) = e.file_type() else { continue };
            let name = e.file_name().to_string_lossy().into_owned();
            if t.is_dir() && depth > 1 {
                rel.push(name);
                go(&e.path(), rel, depth - 1, ext, out);
                rel.pop();
            } else if t.is_file() && name.ends_with(ext) {
                let mut r = rel.clone();
                r.push(name);
                out.push((e.path(), r));
            }
        }
    }
    let mut out = vec![];
    go(root, &mut vec![], depth, ext, &mut out);
    out.sort();
    out
}

/// Recorre `root` (sin seguir enlaces) hasta `depth` niveles y devuelve los `.jsonl` con su ruta relativa.
fn walk_jsonl(root: &Path, depth: usize) -> Vec<(PathBuf, Vec<String>)> {
    walk_ext(root, depth, ".jsonl")
}

fn stem(n: &str) -> String {
    n.strip_suffix(".jsonl").unwrap_or(n).to_string()
}

pub struct Claude;

#[derive(Deserialize)]
struct CLine<'a> {
    #[serde(rename = "type", borrow, default)]
    t: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    timestamp: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    message: Option<CMsg<'a>>,
}
#[derive(Deserialize)]
struct CMsg<'a> {
    #[serde(borrow, default)]
    id: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    model: Option<Cow<'a, str>>,
    #[serde(default)]
    usage: Option<CUsage>,
}
#[derive(Deserialize, Default)]
struct CUsage {
    #[serde(default)]
    input_tokens: Option<u64>,
    #[serde(default)]
    output_tokens: Option<u64>,
    #[serde(default)]
    cache_creation_input_tokens: Option<u64>,
    #[serde(default)]
    cache_read_input_tokens: Option<u64>,
}

impl UsageSource for Claude {
    fn agent(&self) -> &'static str {
        "claude"
    }
    fn detect(&self, home: &Path) -> bool {
        home.join(".claude/projects").is_dir()
    }
    fn files(&self, home: &Path) -> Vec<FileRef> {
        walk_jsonl(&home.join(".claude/projects"), 5)
            .into_iter()
            .filter(|(_, r)| r.len() >= 2)
            .map(|(path, r)| {
                // <proyecto>/<sesión>.jsonl (principal) | <proyecto>/<sesión>/subagents/<agente>.jsonl (subagente)
                let sub = r.len() > 2;
                let id = if sub { r[1].clone() } else { stem(&r[1]) };
                FileRef {
                    path,
                    project: Some(r[0].clone()),
                    id,
                    sub,
                }
            })
            .collect()
    }
    fn parse(&self, line: &[u8], _st: &mut FileState) -> Option<Rec> {
        // Filtro barato antes de interpretar el JSON (la mayoría de las líneas no son turnos con uso).
        memmem::find(line, b"\"assistant\"")?;
        memmem::find(line, b"\"usage\"")?;
        let l: CLine = serde_json::from_slice(line).ok()?;
        if l.t.as_deref() != Some("assistant") {
            return None;
        }
        let m = l.message?;
        let u = m.usage?;
        let model = m
            .model
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or("unknown");
        if model == "<synthetic>" {
            return None;
        }
        Some(Rec {
            ts_ms: parse_ts(l.timestamp.as_deref()?)?,
            model: model.to_string(),
            id_hash: m.id.as_deref().map_or(0, fnv),
            input: u.input_tokens.unwrap_or(0),
            output: u.output_tokens.unwrap_or(0),
            cache_create: u.cache_creation_input_tokens.unwrap_or(0),
            cache_read: u.cache_read_input_tokens.unwrap_or(0),
        })
    }
}

/// Codex CLI: `~/.codex/sessions/AAAA/MM/DD/rollout-*.jsonl`. R29: formato NO verificado con datos reales; se leen
/// `turn_context.payload.model` y `event_msg.payload.info.{last,total}_token_usage` de forma tolerante.
pub struct Codex;

#[derive(Deserialize)]
struct XLine<'a> {
    #[serde(rename = "type", borrow, default)]
    t: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    timestamp: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    payload: Option<XPayload<'a>>,
}
#[derive(Deserialize)]
struct XPayload<'a> {
    #[serde(rename = "type", borrow, default)]
    t: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    model: Option<Cow<'a, str>>,
    #[serde(default)]
    info: Option<XInfo>,
}
#[derive(Deserialize)]
struct XInfo {
    #[serde(default)]
    total_token_usage: Option<XUsage>,
    #[serde(default)]
    last_token_usage: Option<XUsage>,
}
#[derive(Deserialize, Default)]
struct XUsage {
    #[serde(default)]
    input_tokens: u64,
    #[serde(default)]
    cached_input_tokens: u64,
    #[serde(default)]
    output_tokens: u64,
    #[serde(default)]
    total_tokens: u64,
}

fn codex_project(cwd: &str) -> String {
    crate::transcripts::dir_name(crate::transcripts::norm_cwd(cwd))
}

fn codex_line_project(line: &[u8]) -> Option<String> {
    memmem::find(line, b"\"cwd\"")?;
    crate::transcripts::codex_line_cwd(line)
        .as_deref()
        .map(codex_project)
}

/// Solo para cachés anteriores sin carpeta en la cabecera. El primer cwd puede
/// estar en cualquier línea ya consumida, incluso fuera de los límites del historial.
/// No se vuelven a procesar contadores. Si se interrumpe, se reintentará al refrescar.
fn legacy_codex_project(path: &Path, st: &FileState, cancel: &AtomicBool) -> Option<String> {
    // La clave de una carpeta POSIX absoluta siempre empieza por «-».
    if st.agent != "codex"
        || st.project.is_empty()
        || st.project.starts_with('-')
        || cancel.load(Ordering::Relaxed)
    {
        return None;
    }
    let (f, _) = crate::transcripts::open_regular(path)?;
    let mut r = BufReader::new(f.take(st.offset));
    let mut line = Vec::new();
    while !cancel.load(Ordering::Relaxed) {
        let (_, complete, over) = read_line(&mut r, &mut line).ok()?;
        if !complete {
            return Some(String::new());
        }
        if !over {
            if let Some(project) = codex_line_project(&line) {
                return Some(project);
            }
        }
    }
    None
}

impl UsageSource for Codex {
    fn agent(&self) -> &'static str {
        "codex"
    }
    fn detect(&self, home: &Path) -> bool {
        home.join(".codex/sessions").is_dir()
    }
    fn files(&self, home: &Path) -> Vec<FileRef> {
        walk_jsonl(&home.join(".codex/sessions"), 5)
            .into_iter()
            .map(|(path, r)| {
                let project = crate::transcripts::codex_head_cwd(&path)
                    .as_deref()
                    .map(codex_project);
                FileRef {
                    path,
                    project,
                    id: stem(r.last().map_or("", String::as_str)),
                    sub: false,
                }
            })
            .collect()
    }
    fn parse(&self, line: &[u8], st: &mut FileState) -> Option<Rec> {
        // Un lote añadido puede dejar el primer cwd fuera de la cabecera y de la cola.
        if st.project.is_empty() {
            if let Some(project) = codex_line_project(line) {
                st.project = project;
            }
        }
        let is_ctx = memmem::find(line, b"turn_context").is_some();
        let is_tok = memmem::find(line, b"token_count").is_some();
        if !is_ctx && !is_tok {
            return None;
        }
        let l: XLine = serde_json::from_slice(line).ok()?;
        let p = l.payload?;
        if l.t.as_deref() == Some("turn_context") {
            if let Some(m) = p.model.as_deref().filter(|m| !m.is_empty()) {
                st.ctx_model = m.to_string();
            }
            return None;
        }
        if l.t.as_deref() != Some("event_msg") || p.t.as_deref() != Some("token_count") {
            return None;
        }
        let info = p.info?;
        // Los `token_count` se repiten sin cambios: solo cuenta si el total acumulado avanzó.
        let total = info
            .total_token_usage
            .as_ref()
            .map_or(0, |u| u.total_tokens);
        if total != 0 {
            if total <= st.aux {
                return None;
            }
            st.aux = total;
        }
        let u = info.last_token_usage?;
        Some(Rec {
            ts_ms: parse_ts(l.timestamp.as_deref()?)?,
            model: if st.ctx_model.is_empty() {
                "codex".into()
            } else {
                st.ctx_model.clone()
            },
            id_hash: 0,
            // En Codex `input_tokens` incluye lo leído de caché: se separa para seguir S121.
            input: u.input_tokens.saturating_sub(u.cached_input_tokens),
            output: u.output_tokens,
            cache_create: 0,
            cache_read: u.cached_input_tokens,
        })
    }
}

/// Antigravity CLI (`~/.gemini/antigravity-cli/brain/<id>/.system_generated/logs/transcript.jsonl`).
/// Solo lee `transcript.jsonl` (nunca `transcript_full.jsonl`, para no duplicar turnos) y jamás guarda texto de mensajes.
pub struct Antigravity;

#[derive(Deserialize)]
struct ALine<'a> {
    #[serde(rename = "type", borrow, default)]
    t: Option<Cow<'a, str>>,
    #[serde(default)]
    step_index: Option<u64>,
    #[serde(borrow, default)]
    created_at: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    model: Option<Cow<'a, str>>,
    #[serde(default)]
    input_tokens: Option<u64>,
    #[serde(default)]
    cache_read_tokens: Option<u64>,
    #[serde(default)]
    output_tokens: Option<u64>,
}

/// Mapea `conversationId -> proyecto codificado` leyendo `~/.gemini/antigravity-cli/history.jsonl`.
fn agy_projects_map(agy_dir: &Path) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(f) = std::fs::File::open(agy_dir.join("history.jsonl")) else {
        return map;
    };
    let mut r = BufReader::with_capacity(64 << 10, f);
    let mut line = Vec::new();
    while r.read_until(b'\n', &mut line).unwrap_or(0) > 0 {
        if line.len() <= MAX_LINE && memmem::find(&line, b"conversationId").is_some() {
            #[derive(Deserialize)]
            struct H<'a> {
                #[serde(rename = "conversationId", borrow, default)]
                id: Option<Cow<'a, str>>,
                #[serde(borrow, default)]
                workspace: Option<Cow<'a, str>>,
            }
            if let Ok(h) = serde_json::from_slice::<H>(&line) {
                if let (Some(id), Some(ws)) = (h.id.as_deref(), h.workspace.as_deref()) {
                    if !id.is_empty() && ws.starts_with('/') {
                        let trimmed = ws.trim_end_matches('/');
                        let enc = crate::transcripts::dir_name(if trimmed.is_empty() {
                            "/"
                        } else {
                            trimmed
                        });
                        map.insert(id.to_string(), enc);
                    }
                }
            }
        }
        line.clear();
    }
    map
}

impl UsageSource for Antigravity {
    fn agent(&self) -> &'static str {
        "antigravity"
    }
    fn detect(&self, home: &Path) -> bool {
        home.join(".gemini/antigravity-cli/brain").is_dir()
    }
    fn files(&self, home: &Path) -> Vec<FileRef> {
        let agy_dir = home.join(".gemini/antigravity-cli");
        let brain = agy_dir.join("brain");
        let Ok(rd) = std::fs::read_dir(&brain) else {
            return vec![];
        };
        let projects = agy_projects_map(&agy_dir);
        let mut out = Vec::new();
        for e in rd.flatten() {
            if !e.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let id = e.file_name().to_string_lossy().into_owned();
            let path = e.path().join(".system_generated/logs/transcript.jsonl");
            if !std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
                continue;
            }
            let project = projects.get(&id).cloned();
            out.push(FileRef {
                path,
                project,
                id,
                sub: false,
            });
        }
        out.sort_by(|a, b| a.path.cmp(&b.path));
        out
    }
    fn parse(&self, line: &[u8], _st: &mut FileState) -> Option<Rec> {
        memmem::find(line, b"\"PLANNER_RESPONSE\"")?;
        let l: ALine = serde_json::from_slice(line).ok()?;
        if l.t.as_deref() != Some("PLANNER_RESPONSE") {
            return None;
        }
        if l.input_tokens.is_none() && l.cache_read_tokens.is_none() && l.output_tokens.is_none() {
            return None;
        }
        let model = l
            .model
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or("gemini");
        Some(Rec {
            ts_ms: parse_ts(l.created_at.as_deref()?)?,
            model: model.to_string(),
            id_hash: l.step_index.map_or(0, |s| fnv(&s.to_string())),
            // En Antigravity `input_tokens` es la entrada no cacheada y `cache_read_tokens` la cacheada (S121).
            input: l.input_tokens.unwrap_or(0),
            output: l.output_tokens.unwrap_or(0),
            cache_create: 0,
            cache_read: l.cache_read_tokens.unwrap_or(0),
        })
    }
}

/// Gemini CLI (`~/.gemini`): solo detección cuando no está cubierto por Antigravity (R29).
pub struct Gemini;
impl UsageSource for Gemini {
    fn agent(&self) -> &'static str {
        "gemini"
    }
    fn detect(&self, home: &Path) -> bool {
        home.join(".gemini").is_dir()
            && (!home.join(".gemini/antigravity-cli/brain").is_dir()
                || home.join(".gemini/tmp").is_dir())
    }
    fn files(&self, _home: &Path) -> Vec<FileRef> {
        vec![]
    }
    fn parse(&self, _line: &[u8], _st: &mut FileState) -> Option<Rec> {
        None
    }
}

/// OpenCode (`~/.local/share/opencode/storage/message/**/*.json`): cada archivo es un mensaje JSON individual.
pub struct OpenCode;

#[derive(Deserialize)]
struct OMsg<'a> {
    #[serde(borrow, default)]
    id: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    role: Option<Cow<'a, str>>,
    #[serde(rename = "modelID", borrow, default)]
    model_id: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    model: Option<OModel<'a>>,
    #[serde(default)]
    time: Option<OTime>,
    #[serde(default)]
    tokens: Option<OTokens>,
}
#[derive(Deserialize)]
struct OModel<'a> {
    #[serde(rename = "modelID", borrow, default)]
    model_id: Option<Cow<'a, str>>,
}
#[derive(Deserialize, Default)]
struct OTime {
    #[serde(default)]
    created: Option<u64>,
    #[serde(default)]
    completed: Option<u64>,
}
#[derive(Deserialize, Default)]
struct OTokens {
    #[serde(default)]
    input: Option<u64>,
    #[serde(default)]
    output: Option<u64>,
    #[serde(default)]
    cache: Option<OCache>,
}
#[derive(Deserialize, Default)]
struct OCache {
    #[serde(default)]
    read: Option<u64>,
    #[serde(default)]
    write: Option<u64>,
}

impl UsageSource for OpenCode {
    fn agent(&self) -> &'static str {
        "opencode"
    }
    fn whole_file(&self) -> bool {
        true
    }
    fn detect(&self, home: &Path) -> bool {
        home.join(".local/share/opencode").is_dir()
    }
    fn files(&self, home: &Path) -> Vec<FileRef> {
        let storage = home.join(".local/share/opencode/storage");
        let cwds = crate::transcripts::opencode_session_cwds(&storage);
        walk_ext(&storage.join("message"), 3, ".json")
            .into_iter()
            .filter(|(_, r)| r.len() >= 2)
            .map(|(path, r)| {
                let id = r[0].clone();
                let project = cwds.get(&id).map(|c| crate::transcripts::dir_name(c));
                FileRef {
                    path,
                    project,
                    id,
                    sub: false,
                }
            })
            .collect()
    }
    fn parse(&self, data: &[u8], _st: &mut FileState) -> Option<Rec> {
        memmem::find(data, b"\"assistant\"")?;
        memmem::find(data, b"\"tokens\"")?;
        let m: OMsg = serde_json::from_slice(data).ok()?;
        if m.role.as_deref() != Some("assistant") {
            return None;
        }
        let t = m.tokens?;
        if t.input.is_none()
            && t.output.is_none()
            && t.cache.as_ref().and_then(|c| c.read).is_none()
            && t.cache.as_ref().and_then(|c| c.write).is_none()
        {
            return None;
        }
        let raw_ts = m.time.as_ref().and_then(|tm| tm.completed.or(tm.created))?;
        let ts_ms = if raw_ts < 10_000_000_000 {
            raw_ts.saturating_mul(1000)
        } else {
            raw_ts
        };
        let model = m
            .model_id
            .as_deref()
            .or_else(|| m.model.as_ref().and_then(|md| md.model_id.as_deref()))
            .filter(|s| !s.is_empty())
            .unwrap_or("opencode");
        let cache = t.cache.unwrap_or_default();
        Some(Rec {
            ts_ms,
            model: model.to_string(),
            id_hash: m.id.as_deref().map_or(0, fnv),
            input: t.input.unwrap_or(0),
            output: t.output.unwrap_or(0),
            cache_create: cache.write.unwrap_or(0),
            cache_read: cache.read.unwrap_or(0),
        })
    }
}

fn sources() -> [&'static dyn UsageSource; 5] {
    [&Claude, &Codex, &Antigravity, &Gemini, &OpenCode]
}

// ---------------------------------------------------------------- utilidades

/// Huella de los (hasta) 64 bytes que preceden a `offset` (0 si `offset` es 0).
fn tail_hash(f: &std::fs::File, offset: u64) -> std::io::Result<u64> {
    use std::os::unix::fs::FileExt;
    let n = offset.min(64) as usize;
    if n == 0 {
        return Ok(0);
    }
    let mut b = [0u8; 64];
    f.read_exact_at(&mut b[..n], offset - n as u64)?;
    Ok(fnv_bytes(&b[..n]))
}

fn fnv(s: &str) -> u64 {
    fnv_bytes(s.as_bytes())
}

fn fnv_bytes(s: &[u8]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in s.iter().copied() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    h.max(1)
}

/// `AAAA-MM-DDTHH:MM:SS[.fff](Z|±hh:mm)` -> ms UNIX; `None` si no se entiende o es anterior a 1970.
pub fn parse_ts(s: &str) -> Option<u64> {
    let b = s.as_bytes();
    if b.len() < 19
        || b[4] != b'-'
        || b[7] != b'-'
        || !(b[10] == b'T' || b[10] == b' ')
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    let n = |r: std::ops::Range<usize>| -> Option<i64> {
        std::str::from_utf8(b.get(r)?).ok()?.parse::<i64>().ok()
    };
    let (y, mo, d, h, mi, se) = (
        n(0..4)?,
        n(5..7)?,
        n(8..10)?,
        n(11..13)?,
        n(14..16)?,
        n(17..19)?,
    );
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 60 {
        return None;
    }
    let mut i = 19;
    let mut ms = 0i64;
    if b.get(i) == Some(&b'.') {
        i += 1;
        let mut scale = 100;
        while let Some(c) = b.get(i).filter(|c| c.is_ascii_digit()) {
            ms += (c - b'0') as i64 * scale;
            scale /= 10;
            i += 1;
        }
    }
    let off = match b.get(i) {
        None | Some(b'Z') => 0,
        Some(&sg @ (b'+' | b'-')) => {
            let hh = n(i + 1..i + 3)?;
            let mm = if b.get(i + 3) == Some(&b':') {
                n(i + 4..i + 6)?
            } else {
                n(i + 3..i + 5).unwrap_or(0)
            };
            (hh * 60 + mm) * if sg == b'+' { 1 } else { -1 }
        }
        _ => return None,
    };
    // días desde 1970-01-01 (algoritmo de Hinnant)
    let (y2, m2) = if mo <= 2 {
        (y - 1, mo + 9)
    } else {
        (y, mo - 3)
    };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * m2 + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let t = ((days * 24 + h) * 60 + mi - off) * 60 + se.min(59);
    u64::try_from(t * 1000 + ms).ok()
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn mtime_ns(m: &std::fs::Metadata) -> u64 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos() as u64)
}

/// Prioridad baja para el hilo actual (nice 10); sin efecto si falla.
fn lower_priority() {
    // SAFETY: `gettid` y `setpriority` son llamadas al sistema sin punteros; un fallo solo devuelve -1.
    unsafe {
        let tid = libc::syscall(libc::SYS_gettid) as libc::id_t;
        libc::setpriority(libc::PRIO_PROCESS, tid, 10);
    }
}

/// Lee una línea (sin el `\n`) en `buf`. Devuelve `(bytes consumidos, terminada en \n, demasiado larga)`; una línea
/// que supera `MAX_LINE` se descarta sin acumularla.
fn read_line<R: BufRead>(r: &mut R, buf: &mut Vec<u8>) -> std::io::Result<(usize, bool, bool)> {
    buf.clear();
    let (mut n, mut over) = (0usize, false);
    loop {
        let a = r.fill_buf()?;
        if a.is_empty() {
            return Ok((n, false, over));
        }
        let (take, done) = match memchr::memchr(b'\n', a) {
            Some(i) => (i, true),
            None => (a.len(), false),
        };
        if !over {
            if buf.len() + take > MAX_LINE {
                over = true;
                buf.clear();
            } else {
                buf.extend_from_slice(&a[..take]);
            }
        }
        let used = take + done as usize;
        r.consume(used);
        n += used;
        if done {
            return Ok((n, true, over));
        }
    }
}

// ---------------------------------------------------------------- indexación

#[derive(Default)]
pub struct Stats {
    pub bytes_read: u64,
    pub files_read: u32,
    pub files_total: u32,
    pub bytes_total: u64,
    pub cancelled: bool,
}

struct Shared<'a> {
    cancel: &'a AtomicBool,
    bytes_done: AtomicU64,
    files_done: AtomicUsize,
    files_total: u32,
    bytes_total: u64,
    last_report: Mutex<Instant>,
    progress: &'a (dyn Fn(UsageProgress) + Sync),
}

impl Shared<'_> {
    fn report(&self, force: bool) {
        let mut l = self.last_report.lock_ok();
        if force || l.elapsed() >= Duration::from_millis(250) {
            *l = Instant::now();
            (self.progress)(UsageProgress {
                files_done: self.files_done.load(Ordering::Relaxed) as u32,
                files_total: self.files_total,
                bytes_done: self.bytes_done.load(Ordering::Relaxed),
                bytes_total: self.bytes_total,
            });
        }
    }
}

struct Work {
    st: FileState,
    src: usize,
    meta_size: u64,
    meta_mtime: u64,
    path: PathBuf,
    new_bytes: u64,
}

/// Lee los bytes añadidos de un archivo y actualiza su estado. Devuelve los bytes leídos.
fn index_file(src: &dyn UsageSource, w: &mut Work, sh: &Shared) -> std::io::Result<u64> {
    let mut f = std::fs::File::open(&w.path)?;
    let st = &mut w.st;
    // huellas (cabecera y cola ya consumida): detectan un archivo reescrito con un tamaño mayor que el cacheado
    let mut head = [0u8; 256];
    let hn = f.read(&mut head)?;
    let hh = if hn == 0 { 0 } else { fnv_bytes(&head[..hn]) };
    if src.whole_file() {
        st.reset_content();
        st.head = hh;
        f.seek(SeekFrom::Start(0))?;
        let mut buf = Vec::new();
        (&mut f).take(MAX_LINE as u64).read_to_end(&mut buf)?;
        let n = buf.len() as u64;
        if let Some(rec) = src.parse(&buf, st) {
            st.apply(rec);
        }
        st.offset = n;
        st.tail = tail_hash(&f, st.offset)?;
        sh.bytes_done.fetch_add(n, Ordering::Relaxed);
        return Ok(n);
    }
    if st.offset > 0 && (st.head != hh || st.tail != tail_hash(&f, st.offset)?) {
        st.reset_content();
    }
    st.head = hh;
    f.seek(SeekFrom::Start(st.offset))?;
    let mut r = BufReader::with_capacity(256 * 1024, f);
    let mut buf = Vec::with_capacity(64 * 1024);
    let mut read = 0u64;
    let mut pending = 0u64; // bytes leídos aún no sumados al progreso
    loop {
        if sh.cancel.load(Ordering::Relaxed) {
            break;
        }
        let (n, complete, over) = read_line(&mut r, &mut buf)?;
        if !complete {
            // fin de archivo (o última línea a medio escribir): no se consume, se releerá la próxima vez
            break;
        }
        read += n as u64;
        pending += n as u64;
        if pending >= (1 << 20) {
            sh.bytes_done.fetch_add(pending, Ordering::Relaxed);
            pending = 0;
            sh.report(false);
        }
        st.offset += n as u64;
        if !over {
            if let Some(rec) = src.parse(&buf, st) {
                st.apply(rec);
            }
        }
    }
    sh.bytes_done.fetch_add(pending, Ordering::Relaxed);
    st.tail = tail_hash(r.get_ref(), st.offset)?;
    Ok(read)
}

/// Estado completo (caché) tras refrescar.
pub struct Cache {
    pub files: Vec<FileState>,
}

/// Refresca la caché: lista los transcripts, lee solo lo añadido (≤ 2 hilos) y guarda la caché. Con `cancel`, termina
/// pronto conservando lo ya indexado (`Stats::cancelled`).
pub fn refresh(
    home: &Path,
    cache_path: &Path,
    cancel: &AtomicBool,
    progress: &(dyn Fn(UsageProgress) + Sync),
) -> (Cache, Stats) {
    let mut cached: HashMap<String, FileState> = load_cache(cache_path)
        .into_iter()
        .map(|s| (s.path.clone(), s))
        .collect();
    let mut work: Vec<Work> = vec![];
    let mut stats = Stats::default();
    let mut projects_changed = false;
    for (si, src) in sources().iter().enumerate() {
        for fr in src.files(home) {
            let Ok(meta) = std::fs::metadata(&fr.path) else {
                continue;
            };
            let key = fr.path.to_string_lossy().into_owned();
            stats.files_total += 1;
            stats.bytes_total += meta.len();
            let mut st = cached.remove(&key).unwrap_or_else(|| FileState {
                path: key.clone(),
                id: fr.id,
                agent: src.agent().into(),
                sub: fr.sub,
                ..Default::default()
            });
            // FR-119. Incluso con el archivo al día, v1.9 pudo guardar «codex» y un
            // índice externo puede completar la carpeta sin tocar el transcript.
            let project = fr
                .project
                .or_else(|| legacy_codex_project(&fr.path, &st, cancel));
            if let Some(project) = project {
                if project != st.project {
                    st.project = project;
                    projects_changed = true;
                }
            }
            let mt = mtime_ns(&meta);
            if meta.len() < st.offset {
                st.reset_content();
            }
            if st.offset == meta.len() && st.mtime_ns == mt && st.size == meta.len() {
                cached.insert(key, st); // al día: no se abre
                continue;
            }
            let new_bytes = meta.len() - st.offset;
            work.push(Work {
                st,
                src: si,
                meta_size: meta.len(),
                meta_mtime: mt,
                path: fr.path,
                new_bytes,
            });
        }
    }
    let content_changed = !work.is_empty();
    let total_bytes: u64 = work.iter().map(|w| w.new_bytes).sum();
    let sh = Shared {
        cancel,
        bytes_done: AtomicU64::new(0),
        files_done: AtomicUsize::new(0),
        files_total: work.len() as u32,
        bytes_total: total_bytes,
        last_report: Mutex::new(Instant::now() - Duration::from_secs(1)),
        progress,
    };
    let bytes_read = AtomicU64::new(0);
    let cells: Vec<Mutex<Work>> = work.into_iter().map(Mutex::new).collect();
    let next = AtomicUsize::new(0);
    if content_changed {
        let srcs = sources();
        std::thread::scope(|sc| {
            for _ in 0..MAX_THREADS.min(cells.len()) {
                sc.spawn(|| {
                    lower_priority();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= cells.len() || cancel.load(Ordering::Relaxed) {
                            break;
                        }
                        let mut w = cells[i].lock_ok();
                        let src = srcs[w.src];
                        match index_file(src, &mut w, &sh) {
                            Ok(n) => {
                                bytes_read.fetch_add(n, Ordering::Relaxed);
                                w.st.size = w.meta_size;
                                w.st.mtime_ns = w.meta_mtime;
                            }
                            Err(e) => eprintln!(
                                "agm-helper: uso: no se pudo leer {}: {e}",
                                w.path.display()
                            ),
                        }
                        sh.files_done.fetch_add(1, Ordering::Relaxed);
                        sh.report(false);
                    }
                });
            }
        });
        sh.report(true);
    }
    stats.bytes_read = bytes_read.load(Ordering::Relaxed);
    stats.files_read = sh.files_done.load(Ordering::Relaxed) as u32;
    stats.cancelled = cancel.load(Ordering::Relaxed);
    let mut files: Vec<FileState> = cells
        .into_iter()
        .map(|m| m.into_inner().unwrap().st)
        .collect();
    // El historial de transcripts borrados se conserva (Claude los limpia pasados unos días; «Todo» sigue sumándolos).
    files.extend(cached.into_values());
    files.sort_by(|a, b| a.path.cmp(&b.path));
    if projects_changed || content_changed {
        if let Err(e) = save_cache(cache_path, &files) {
            eprintln!(
                "agm-helper: uso: no se pudo guardar la caché {}: {e}",
                cache_path.display()
            );
        }
    }
    (Cache { files }, stats)
}

// ---------------------------------------------------------------- caché binaria (sin texto de mensajes)

fn put(v: &mut Vec<u8>, mut x: u64) {
    while x >= 0x80 {
        v.push((x as u8) | 0x80);
        x >>= 7;
    }
    v.push(x as u8);
}
fn put_str(v: &mut Vec<u8>, s: &str) {
    put(v, s.len() as u64);
    v.extend_from_slice(s.as_bytes());
}

struct Rd<'a>(&'a [u8]);
impl Rd<'_> {
    fn u(&mut self) -> Option<u64> {
        let (mut x, mut sh) = (0u64, 0u32);
        loop {
            let (&b, rest) = self.0.split_first()?;
            self.0 = rest;
            x |= ((b & 0x7f) as u64).checked_shl(sh)?;
            if b & 0x80 == 0 {
                return Some(x);
            }
            sh += 7;
            if sh > 63 {
                return None;
            }
        }
    }
    fn s(&mut self) -> Option<String> {
        let n = self.u()? as usize;
        if n > self.0.len() {
            return None;
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        String::from_utf8(a.to_vec()).ok()
    }
}

/// Serializa la caché. Campos de texto: SOLO ruta, proyecto, id de sesión, agente, modelos y modelo de contexto.
fn encode_cache(files: &[FileState]) -> Vec<u8> {
    let mut v = Vec::with_capacity(4096);
    v.extend_from_slice(CACHE_MAGIC);
    put(&mut v, CACHE_VERSION);
    put(&mut v, files.len() as u64);
    for f in files {
        put_str(&mut v, &f.path);
        put_str(&mut v, &f.project);
        put_str(&mut v, &f.id);
        put_str(&mut v, &f.agent);
        for x in [
            f.sub as u64,
            f.size,
            f.mtime_ns,
            f.offset,
            f.head,
            f.tail,
            f.first_ts,
            f.last_ts,
            f.last_id,
            f.aux,
        ] {
            put(&mut v, x);
        }
        put_str(&mut v, &f.ctx_model);
        match f.last {
            Some(c) => {
                put(&mut v, 1);
                for x in [
                    c.h as u64,
                    c.m as u64,
                    c.c.input,
                    c.c.output,
                    c.c.cache_create,
                    c.c.cache_read,
                ] {
                    put(&mut v, x);
                }
            }
            None => put(&mut v, 0),
        }
        put(&mut v, f.models.len() as u64);
        for m in &f.models {
            put_str(&mut v, m);
        }
        put(&mut v, f.buckets.len() as u64);
        for ((h, m), c) in &f.buckets {
            for x in [
                *h as u64,
                *m as u64,
                c.input,
                c.output,
                c.cache_create,
                c.cache_read,
                c.turns,
            ] {
                put(&mut v, x);
            }
        }
        put(&mut v, f.ivs.len() as u64);
        for (s, e) in &f.ivs {
            put(&mut v, *s);
            put(&mut v, *e - *s);
        }
    }
    v
}

fn decode_cache(b: &[u8]) -> Option<Vec<FileState>> {
    let rest = b.strip_prefix(CACHE_MAGIC.as_slice())?;
    let mut r = Rd(rest);
    if r.u()? != CACHE_VERSION {
        return None;
    }
    let n = r.u()? as usize;
    let mut out = Vec::with_capacity(n.min(1 << 16));
    for _ in 0..n {
        let mut f = FileState {
            path: r.s()?,
            project: r.s()?,
            id: r.s()?,
            agent: r.s()?,
            ..Default::default()
        };
        f.sub = r.u()? != 0;
        (
            f.size, f.mtime_ns, f.offset, f.head, f.tail, f.first_ts, f.last_ts, f.last_id, f.aux,
        ) = (
            r.u()?,
            r.u()?,
            r.u()?,
            r.u()?,
            r.u()?,
            r.u()?,
            r.u()?,
            r.u()?,
            r.u()?,
        );
        f.ctx_model = r.s()?;
        if r.u()? == 1 {
            let (h, m) = (r.u()? as u32, r.u()? as u16);
            f.last = Some(Contrib {
                h,
                m,
                c: Counts {
                    input: r.u()?,
                    output: r.u()?,
                    cache_create: r.u()?,
                    cache_read: r.u()?,
                    turns: 1,
                },
            });
        }
        for _ in 0..r.u()? {
            f.models.push(r.s()?);
        }
        for _ in 0..r.u()? {
            let (h, m) = (r.u()? as u32, r.u()? as u16);
            if m as usize >= f.models.len() {
                return None;
            }
            f.buckets.insert(
                (h, m),
                Counts {
                    input: r.u()?,
                    output: r.u()?,
                    cache_create: r.u()?,
                    cache_read: r.u()?,
                    turns: r.u()?,
                },
            );
        }
        for _ in 0..r.u()? {
            let s = r.u()?;
            f.ivs.push((s, s.checked_add(r.u()?)?));
        }
        out.push(f);
    }
    r.0.is_empty().then_some(out)
}

/// Caché ilegible, de otra versión o corrupta => se descarta y se reindexa (nunca es un error).
fn load_cache(p: &Path) -> Vec<FileState> {
    std::fs::read(p)
        .ok()
        .and_then(|b| decode_cache(&b))
        .unwrap_or_default()
}

fn save_cache(p: &Path, files: &[FileState]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    if let Some(d) = p.parent() {
        // qa(63): el directorio propio de la caché se crea 0700 (el resto de la ruta, si falta, también).
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(d)?;
    }
    let tmp = p.with_extension(format!("tmp{}", std::process::id()));
    let open = || {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .custom_flags(libc::O_NOFOLLOW)
            .mode(0o600)
            .open(&tmp)
    };
    let r = (|| {
        // qa(63): `create_new` + `O_NOFOLLOW`: nunca se escribe a través de un enlace simbólico (ni sobre un temporal ajeno);
        // un temporal obsoleto de un cierre brusco se borra y se reintenta una vez.
        let mut f = match open() {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                std::fs::remove_file(&tmp)?;
                open()?
            }
            r => r?,
        };
        f.write_all(&encode_cache(files))?;
        f.flush()?;
        std::fs::rename(&tmp, p)
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

// ---------------------------------------------------------------- agregación

fn merged(ivs: &[(u64, u64)]) -> Vec<(u64, u64)> {
    let mut v = ivs.to_vec();
    v.sort_unstable();
    let mut out: Vec<(u64, u64)> = vec![];
    for (s, e) in v {
        match out.last_mut() {
            Some((_, le)) if s <= *le + GAP_MS => *le = (*le).max(e),
            _ => out.push((s, e)),
        }
    }
    out
}

/// Calcula `UsageData` de la ventana pedida a partir de la caché. La ventana se alinea a horas UTC completas.
pub fn aggregate(files: &[FileState], req: &UsageReq, now: u64) -> UsageData {
    let lo = (req.since_ms / HOUR_MS) * HOUR_MS;
    let until = if req.until_ms == 0 { now } else { req.until_ms };
    let hi = until.div_ceil(HOUR_MS).max(lo / HOUR_MS) * HOUR_MS;
    let (hlo, hhi) = ((lo / HOUR_MS) as u32, (hi / HOUR_MS) as u32);
    let mut d = UsageData {
        range: req.range.clone(),
        since_ms: lo,
        until_ms: hi,
        generated_ms: now,
        ..Default::default()
    };
    let mut buckets: BTreeMap<(u32, String, String), Counts> = BTreeMap::new();
    let mut active: BTreeMap<u32, u64> = BTreeMap::new();
    let mut all_iv: Vec<(u64, u64)> = vec![];
    let mut sess_active: HashMap<(&str, &str), u64> = HashMap::new();
    let mut sessions: Vec<UsageSession> = vec![];
    #[derive(Default)]
    struct OcSess<'a> {
        turns: u64,
        start_ms: u64,
        end_ms: u64,
        ivs: Vec<(u64, u64)>,
        _p: std::marker::PhantomData<&'a str>,
    }
    let mut oc_sessions: HashMap<(&str, &str), OcSess<'_>> = HashMap::new();
    for f in files {
        let project = if f.project.is_empty() {
            &f.agent
        } else {
            &f.project
        };
        let mut turns = 0;
        for ((h, m), c) in f.buckets.range((hlo, 0)..(hhi, 0)) {
            let b = buckets
                .entry((*h, f.agent.clone(), f.models[*m as usize].clone()))
                .or_default();
            b.input += c.input;
            b.output += c.output;
            b.cache_create += c.cache_create;
            b.cache_read += c.cache_read;
            b.turns += c.turns;
            turns += c.turns;
        }
        if f.agent == "opencode" {
            let entry = oc_sessions
                .entry((project.as_str(), f.id.as_str()))
                .or_default();
            entry.turns += turns;
            if f.first_ts > 0 && (entry.start_ms == 0 || f.first_ts < entry.start_ms) {
                entry.start_ms = f.first_ts;
            }
            entry.end_ms = entry.end_ms.max(f.last_ts);
            entry.ivs.extend_from_slice(&f.ivs);
            continue;
        }
        let mut file_active = 0;
        for (s, e) in merged(&f.ivs) {
            let (s, e) = (s.max(lo), e.min(hi));
            if e <= s {
                continue;
            }
            file_active += e - s;
            all_iv.push((s, e));
            let mut t = s;
            while t < e {
                let h = t / HOUR_MS;
                let end = e.min((h + 1) * HOUR_MS);
                *active.entry(h as u32).or_default() += end - t;
                t = end;
            }
        }
        d.turns += turns;
        d.agent_ms += file_active;
        *sess_active.entry((project, &f.id)).or_default() += file_active;
        if !f.sub && turns > 0 {
            sessions.push(UsageSession {
                project: project.clone(),
                id: f.id.clone(),
                agent: f.agent.clone(),
                start_ms: f.first_ts,
                end_ms: f.last_ts,
                active_ms: 0,
                turns,
            });
        }
    }
    for ((proj, id), oc) in oc_sessions {
        let mut file_active = 0;
        for (s, e) in merged(&oc.ivs) {
            let (s, e) = (s.max(lo), e.min(hi));
            if e <= s {
                continue;
            }
            file_active += e - s;
            all_iv.push((s, e));
            let mut t = s;
            while t < e {
                let h = t / HOUR_MS;
                let end = e.min((h + 1) * HOUR_MS);
                *active.entry(h as u32).or_default() += end - t;
                t = end;
            }
        }
        d.turns += oc.turns;
        d.agent_ms += file_active;
        *sess_active.entry((proj, id)).or_default() += file_active;
        if oc.turns > 0 {
            sessions.push(UsageSession {
                project: proj.to_string(),
                id: id.to_string(),
                agent: "opencode".into(),
                start_ms: oc.start_ms,
                end_ms: oc.end_ms,
                active_ms: 0,
                turns: oc.turns,
            });
        }
    }
    for s in &mut sessions {
        s.active_ms = sess_active
            .get(&(s.project.as_str(), s.id.as_str()))
            .copied()
            .unwrap_or(0);
    }
    d.tasks = sessions.len() as u32;
    sessions.sort_by(|a, b| b.end_ms.cmp(&a.end_ms).then_with(|| a.id.cmp(&b.id)));
    d.sessions_truncated = sessions.len() > USAGE_MAX_SESSIONS;
    sessions.truncate(USAGE_MAX_SESSIONS);
    d.sessions = sessions;
    d.buckets = buckets
        .into_iter()
        .map(|((h, agent, model), c)| UsageBucket {
            h,
            agent,
            model,
            input: c.input,
            output: c.output,
            cache_create: c.cache_create,
            cache_read: c.cache_read,
            turns: c.turns,
        })
        .collect();
    d.active = active
        .into_iter()
        .map(|(h, ms)| UsageActive { h, ms })
        .collect();
    // barrido de intervalos: unión (wall) y solape máximo (concurrencia)
    let mut ev: Vec<(u64, i32)> = all_iv
        .iter()
        .flat_map(|&(s, e)| [(s, 1), (e, -1)])
        .collect();
    ev.sort_unstable(); // a igual instante, los fines (-1) antes que los inicios (+1)
    let (mut cur, mut start) = (0i32, 0u64);
    for (t, k) in ev {
        if cur == 0 && k > 0 {
            start = t;
        }
        cur += k;
        d.max_concurrency = d.max_concurrency.max(cur as u32);
        if cur == 0 {
            d.wall_ms += t - start;
        }
    }
    if d.max_concurrency == 0 && d.turns > 0 {
        d.max_concurrency = 1;
    }
    d
}

// ---------------------------------------------------------------- protocolo

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// `$XDG_CACHE_HOME/agcia/usage-v1.bin` o `~/.cache/agcia/usage-v1.bin`.
pub fn cache_path(home: &Path) -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".cache"));
    base.join("agcia/usage-v1.bin")
}

static CANCELS: OnceLock<Mutex<HashMap<u32, Arc<AtomicBool>>>> = OnceLock::new();
/// Una sola indexación a la vez (dos escribirían la misma caché).
static BUSY: Mutex<()> = Mutex::new(());

fn cancels() -> &'static Mutex<HashMap<u32, Arc<AtomicBool>>> {
    CANCELS.get_or_init(Default::default)
}

fn detected(home: &Path) -> Vec<String> {
    sources()
        .iter()
        .filter(|s| s.agent() != "claude" && s.detect(home))
        .map(|s| s.agent().to_string())
        .collect()
}

/// `USAGE_REQ`: calcula en un hilo (el lector de stdin nunca se bloquea).
pub fn usage_req(out: &Out, id: u32, payload: &[u8]) {
    let req = match serde_json::from_slice::<UsageReq>(payload) {
        Ok(r) => r,
        Err(e) => {
            return send_error_code(out, id, format!("USAGE_REQ: JSON inválido: {e}"), CODE_IO)
        }
    };
    let Some(home) = home() else {
        return send_error_code(out, id, "USAGE_REQ: HOME no está definido".into(), CODE_IO);
    };
    let flag = Arc::new(AtomicBool::new(false));
    if cancels().lock_ok().insert(id, flag.clone()).is_some() {
        return send_error_code(
            out,
            id,
            format!("USAGE_REQ: ya hay una petición con el id {id}"),
            CODE_IO,
        );
    }
    let o = out.clone();
    std::thread::spawn(move || {
        let t0 = Instant::now();
        {
            let _g = BUSY.lock().unwrap_or_else(|e| e.into_inner());
            if flag.load(Ordering::Relaxed) {
                send_error_code(&o, id, "cancelada".into(), CODE_CANCELLED);
            } else {
                let o2 = o.clone();
                let (cache, stats) = refresh(&home, &cache_path(&home), &flag, &move |p| {
                    send(
                        &o2,
                        USAGE_PROGRESS,
                        id,
                        &serde_json::to_vec(&p).expect("serializar UsageProgress"),
                    )
                });
                if stats.cancelled {
                    send_error_code(&o, id, "cancelada".into(), CODE_CANCELLED);
                } else {
                    let mut d = aggregate(&cache.files, &req, now_ms());
                    d.detected = detected(&home);
                    // Story 65: git de las raíces pedidas (tab «Trabajo»); lo mismo para helpers sin esto: `work_ok = false`.
                    d.work_ok = true;
                    for r in req.work_roots.iter().take(agm_proto::WORK_MAX_ROOTS) {
                        if flag.load(Ordering::Relaxed) {
                            break;
                        }
                        d.work
                            .push(agm_git::work_repo(Path::new(r), req.day_start_ms / 1000));
                    }
                    (d.files, d.bytes_read, d.bytes_total, d.index_ms) = (
                        stats.files_total,
                        stats.bytes_read,
                        stats.bytes_total,
                        t0.elapsed().as_millis() as u64,
                    );
                    send(
                        &o,
                        USAGE_DATA,
                        id,
                        &serde_json::to_vec(&d).expect("serializar UsageData"),
                    );
                }
            }
        }
        cancels().lock_ok().remove(&id);
    });
}

/// `USAGE_CANCEL`: un id desconocido se ignora.
pub fn usage_cancel(payload: &[u8]) {
    if let Ok(c) = serde_json::from_slice::<UsageCancel>(payload) {
        if let Some(f) = cancels().lock_ok().get(&c.id) {
            f.store(true, Ordering::Relaxed);
        }
    }
}

/// Cierre del helper: cancela lo pendiente y espera ≤ 1 s a que las peticiones terminen (la caché se guarda de forma atómica).
pub fn shutdown() {
    for f in cancels().lock_ok().values() {
        f.store(true, Ordering::Relaxed);
    }
    let t = Instant::now();
    while !cancels().lock_ok().is_empty() && t.elapsed() < Duration::from_secs(1) {
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// `agm-helper --usage [DÍAS]`: diagnóstico por consola (misma caché que el protocolo; `XDG_CACHE_HOME` la redirige).
pub fn cli(args: &[String]) {
    let Some(home) = home() else {
        return eprintln!("agm-helper --usage: HOME no está definido");
    };
    let days: u64 = args.first().and_then(|a| a.parse().ok()).unwrap_or(0);
    let now = now_ms();
    let since = if days == 0 {
        0
    } else {
        now.saturating_sub(days * 24 * HOUR_MS)
    };
    let t0 = Instant::now();
    let cancel = AtomicBool::new(false);
    let (cache, st) = refresh(&home, &cache_path(&home), &cancel, &|_| {});
    let idx = t0.elapsed();
    let d = aggregate(
        &cache.files,
        &UsageReq {
            range: if days == 0 {
                "all".into()
            } else {
                format!("{days}d")
            },
            since_ms: since,
            until_ms: 0,
            ..Default::default()
        },
        now,
    );
    let sum = |f: fn(&UsageBucket) -> u64| d.buckets.iter().map(f).sum::<u64>();
    println!("archivos: {} ({} leídos), bytes totales: {}, bytes leídos: {}, indexación: {:?}, agregación: {:?}", st.files_total, st.files_read, st.bytes_total, st.bytes_read, idx, t0.elapsed() - idx);
    println!("caché: {}", cache_path(&home).display());
    println!(
        "tareas: {}, turnos: {}, entrada: {} (caché leída {}, creada {}), salida: {}",
        d.tasks,
        d.turns,
        sum(|b| b.input + b.cache_create + b.cache_read),
        sum(|b| b.cache_read),
        sum(|b| b.cache_create),
        sum(|b| b.output)
    );
    println!("tiempo de agente: {} min, tiempo real activo: {} min, concurrencia máx.: {}, detectados: {:?}", d.agent_ms / 60000, d.wall_ms / 60000, d.max_concurrency, detected(&home));
}

#[cfg(test)]
#[path = "usage_tests.rs"]
mod tests;
