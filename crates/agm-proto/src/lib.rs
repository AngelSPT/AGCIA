//! Tramas y tipos del protocolo app<->helper v1 (compartido, sin I/O de red/ficheros).
//! Trama: `u8 tipo | u32 LE id | u32 LE longitud | payload` (cabecera de 9 bytes).
//! Limitación v1: los nombres no UTF-8 se transmiten con `to_string_lossy` (U+FFFD).
//! Los tipos desconocidos se descartan (`Msg::Unknown`), nunca son error.
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};

pub mod remote;

pub const HEX_PREFIX: &str = "hex:";

/// Valor con el que se guarda una carpeta en la opción tmux `@agm_cwd`. `tmux set-option` altera `$` (lo escapa:
/// `a$b` queda `a\$b`, comprobado) y el formato de `list-sessions` usa `|` como separador, así que una ruta con
/// `$`, `|` o caracteres de control se guarda como `hex:<utf-8 en hexadecimal>`; el resto, tal cual.
pub fn encode_cwd(p: &str) -> String {
    if p.chars().any(|c| c == '$' || c == '|' || c.is_control()) {
        format!(
            "{HEX_PREFIX}{}",
            p.bytes().map(|b| format!("{b:02x}")).collect::<String>()
        )
    } else {
        p.to_string()
    }
}

/// Versión del protocolo; un `HelloOk` con otra versión => la app ignora el helper.
pub const PROTO_VERSION: u32 = 1;
pub const HEADER_LEN: usize = 9;
/// Límite defensivo de payload (64 MiB).
pub const MAX_PAYLOAD: usize = 64 << 20;

pub const LIST_TREE: u8 = 0x05;
pub const WATCH: u8 = 0x06;
pub const UNWATCH: u8 = 0x07;
pub const HELLO: u8 = 0x08;
/// Story 14: lee un fichero (hasta `max` bytes). Aditivo: un helper anterior descarta el tipo sin responder.
pub const READ_FILE: u8 = 0x0A;
/// Story 33: escribe un fichero de forma atómica (`u32 LE hlen | JSON WriteFileReq | bytes`) -> `WRITE_OK` o `ERROR`
/// (`code`: `conflict`, `perm`, `io`). Aditivo: un helper anterior descarta el tipo; la app lo evita sin la feature.
pub const WRITE_FILE: u8 = 0x0B;
/// Story 26: decisión de la app para un `PermissionRequest` pendiente (`HookDecision`, JSON). Sin respuesta.
pub const HOOK_DECISION: u8 = 0x09;
/// Story 27: estado de git de una carpeta (`GitStatusReq`, JSON) -> `GIT_INFO` o `ERROR` (`code:"norepo"`, ...).
pub const GIT_STATUS: u8 = 0x0C;
/// Story 27: listado de agentes de Claude (vacío) -> `AGENTS_DATA` (stdout crudo de `claude agents --json`) o `ERROR`.
pub const AGENTS_LIST: u8 = 0x0D;
/// Story 46: operación de archivo (`FsOpReq`, JSON) -> varios `FS_RESULT` (progreso) y uno final (`done`). Aditivo: la
/// app solo lo envía si el `HelloOk` declara `fsops`; un helper anterior descartaría el tipo sin responder.
pub const FS_OP: u8 = 0x0E;
/// Story 46: cancela la operación `FsCancel::id` (JSON). Sin respuesta propia: la operación termina con `cancelled`.
pub const FS_CANCEL: u8 = 0x0F;
/// Story 63 (FR-46): pide las métricas de uso de IA (`UsageReq`, JSON) -> varios `USAGE_PROGRESS` (solo si hay que
/// indexar) y un `USAGE_DATA` final con el mismo id, o `ERROR` (`code:"cancelled"`). Aditivo: la app solo lo envía si
/// el `HelloOk` declara `usage`; un helper anterior descartaría el tipo sin responder.
pub const USAGE_REQ: u8 = 0x10;
/// Story 63: cancela la petición de uso `UsageCancel::id` (JSON). Sin respuesta propia: la petición termina con `ERROR cancelled`.
pub const USAGE_CANCEL: u8 = 0x11;
pub const TREE_BATCH: u8 = 0x84;
pub const TREE_DONE: u8 = 0x85;
pub const FS_EVENT: u8 = 0x86;
pub const HELLO_OK: u8 = 0x87;
/// Story 26: evento de hook de Claude recibido por el socket del helper (`HookEvent`, JSON).
pub const HOOK_EVENT: u8 = 0x88;
/// Story 27: respuesta a `GIT_STATUS` (`GitInfo`, JSON).
pub const GIT_INFO: u8 = 0x8C;
/// Story 27: respuesta a `AGENTS_LIST`: stdout crudo de `claude agents --json` (lo interpreta `agm-core::claude`).
pub const AGENTS_DATA: u8 = 0x8D;
/// Story 46: respuesta/progreso de `FS_OP` (`FsResult`, JSON, mismo id que la petición).
pub const FS_RESULT: u8 = 0x8E;
/// Story 63: respuesta final a `USAGE_REQ` (`UsageData`, JSON).
pub const USAGE_DATA: u8 = 0x90;
/// Story 63: progreso de la indexación de `USAGE_REQ` (`UsageProgress`, JSON, ≤ 5/s).
pub const USAGE_PROGRESS: u8 = 0x91;
/// Story 71 (FR-54, S155): orden/consulta del scrollback de tmux (`TmuxReq`, JSON) -> `TMUX_STATE` o `ERROR`. Aditivo: la
/// app solo lo envía si el `HelloOk` declara `tmux`; un helper anterior descartaría el tipo sin responder.
pub const TMUX_REQ: u8 = 0x12;
/// Story 71: respuesta a `TMUX_REQ` (`TmuxState`, JSON, mismo id): estado del panel TRAS la orden.
pub const TMUX_STATE: u8 = 0x92;
/// Story 81 (v1.5, FR-65, S192): existencia/tipo de rutas POSIX absolutas por lote (`StatReq`, JSON) -> `STAT_DATA` o
/// `ERROR`. Aditivo: la app solo lo envía si el `HelloOk` declara `stat`; un helper anterior descartaría el tipo sin responder.
pub const STAT_REQ: u8 = 0x13;
/// Story 81: respuesta a `STAT_REQ` (`StatData`, JSON, mismo id): un `StatItem` por ruta, en el mismo orden.
pub const STAT_DATA: u8 = 0x93;
/// Story 135 (v1.8, FR-96, S312): búsqueda global de texto bajo una carpeta (`SearchReq`, JSON) -> varios `SEARCH_DATA` con el
/// mismo id (lotes; el último trae `done`) o `ERROR`. Aditivo: la app solo lo envía si el `HelloOk` declara `search`; un helper
/// anterior descartaría el tipo sin responder.
pub const SEARCH_REQ: u8 = 0x14;
/// Story 135: cancela la búsqueda `SearchCancel::id` (JSON). Sin respuesta propia: la búsqueda termina con `done` + `cancelled`.
pub const SEARCH_CANCEL: u8 = 0x15;
/// Story 135: lote de resultados (o cierre) de `SEARCH_REQ` (`SearchData`, JSON, mismo id).
pub const SEARCH_DATA: u8 = 0x94;
/// Story 141 (v1.8, FR-98, S312): contenido de `HEAD:<ruta>` de un archivo (`GitShowReq`, JSON) -> `GIT_SHOW_DATA` o `ERROR`. Aditivo:
/// la app solo lo envía si el `HelloOk` declara `git_show`; un helper anterior descartaría el tipo sin responder.
pub const GIT_SHOW_REQ: u8 = 0x16;
/// Story 141: respuesta a `GIT_SHOW_REQ` (`GitShowData`, JSON, mismo id).
pub const GIT_SHOW_DATA: u8 = 0x96;
/// Story 149 (v1.9, FR-104/105, S325): consulta de solo lectura de transcripts de Claude (`TranscriptReq`, JSON; `op` = `ctx` |
/// `history`) -> `TRANSCRIPT_DATA` o `ERROR`. Aditivo: la app solo lo envía si el `HelloOk` declara `transcripts`; un helper
/// anterior responde `ERROR invalid`/descarta el tipo y la app degrada a «n/d».
pub const TRANSCRIPT_REQ: u8 = 0x17;
/// Story 149: respuesta a `TRANSCRIPT_REQ` (`TranscriptData`, JSON, mismo id). Solo números y metadatos (el título de una
/// sesión viaja solo en memoria hacia la UI).
pub const TRANSCRIPT_DATA: u8 = 0x97;
/// Story 150 (v1.9, FR-109, S325/S334): captura el scrollback de una sesión de tmux y busca en él (`CaptureReq`, JSON) ->
/// `CAPTURE_DATA` o `ERROR`. Aditivo: la app solo lo envía si el `HelloOk` declara `capture`.
pub const CAPTURE_REQ: u8 = 0x18;
/// Story 150: respuesta a `CAPTURE_REQ` (`CaptureData`, JSON, mismo id). Solo posiciones: nunca el texto de las líneas.
pub const CAPTURE_DATA: u8 = 0x98;
/// Diagnóstico a petición (story 176). Cuerpo vacío, solo si el helper anuncia `helper_build`.
pub const HELPER_BUILD_REQ: u8 = 0x19;
/// SHA-256 del ejecutable conectado (32 bytes binarios). No depende de la ruta del helper instalado.
pub const HELPER_BUILD_DATA: u8 = 0x99;
/// Respuesta a `READ_FILE`: `u8 flags (bit0 = truncado) | u64 LE tamaño total | bytes`.
pub const FILE_DATA: u8 = 0x89;
/// Story 33: respuesta a `WRITE_FILE` (`WriteOk`, JSON).
pub const WRITE_OK: u8 = 0x8B;
/// Error de una petición (mismo id que la petición): ruta inexistente, no vigilable, etc.
pub const ERROR: u8 = 0x8F;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub ty: u8,
    pub id: u32,
    pub payload: Vec<u8>,
}

impl Frame {
    pub fn new(ty: u8, id: u32, payload: Vec<u8>) -> Self {
        Self { ty, id, payload }
    }
    pub fn json<T: Serialize>(ty: u8, id: u32, v: &T) -> Self {
        Self::new(ty, id, serde_json::to_vec(v).expect("serializar JSON"))
    }
    pub fn encode(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(HEADER_LEN + self.payload.len());
        b.push(self.ty);
        b.extend_from_slice(&self.id.to_le_bytes());
        b.extend_from_slice(&(self.payload.len() as u32).to_le_bytes());
        b.extend_from_slice(&self.payload);
        b
    }
    /// Lee una trama; `Ok(None)` en EOF limpio (antes de la cabecera).
    pub fn read_from<R: Read>(r: &mut R) -> io::Result<Option<Frame>> {
        let mut h = [0u8; HEADER_LEN];
        match r.read_exact(&mut h) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
            Err(e) => return Err(e),
        }
        let id = u32::from_le_bytes(h[1..5].try_into().unwrap());
        let len = u32::from_le_bytes(h[5..9].try_into().unwrap()) as usize;
        if len > MAX_PAYLOAD {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "trama demasiado grande",
            ));
        }
        let mut payload = vec![0u8; len];
        r.read_exact(&mut payload)?;
        Ok(Some(Frame {
            ty: h[0],
            id,
            payload,
        }))
    }
    pub fn write_to<W: Write>(&self, w: &mut W) -> io::Result<()> {
        w.write_all(&self.encode())?;
        w.flush()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Hello {
    pub proto: u32,
    pub app: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HelloOk {
    pub proto: u32,
    pub helper_version: String,
    /// Capacidades aditivas del helper (p. ej. `read_file`). Ausente en helpers anteriores a la story 14.
    #[serde(default)]
    pub features: Vec<String>,
}
/// Capacidad: el helper entiende `READ_FILE`.
pub const FEATURE_READ_FILE: &str = "read_file";
/// Capacidad: el helper entiende `WRITE_FILE` (story 33).
pub const FEATURE_WRITE_FILE: &str = "write_file";
/// `ErrorMsg::code` de `WRITE_FILE`: el fichero cambió (o apareció/desapareció) desde que se leyó; no se escribió nada.
pub const CODE_CONFLICT: &str = "conflict";
/// `ErrorMsg::code` de `WRITE_FILE`: sin permiso (solo lectura, directorio no escribible, propietario no conservable).
pub const CODE_PERM: &str = "perm";
/// `ErrorMsg::code` de `READ_FILE` (story 34, O5): la ruta no existe (`ENOENT`). Aditivo: un helper antiguo no lo envía.
pub const CODE_NOENT: &str = "noent";
/// `ErrorMsg::code` de `WRITE_FILE`: otro fallo de E/S o ruta/petición no válida; el original queda intacto.
pub const CODE_IO: &str = "io";
/// Capacidad: el helper recibe hooks (`HOOK_EVENT`/`HOOK_DECISION`). Solo la declara el helper que es dueño del socket.
pub const FEATURE_HOOKS: &str = "hooks";
/// Capacidad informativa: este helper NO recibe hooks porque otro ya es el receptor del socket (S34, un único
/// receptor por socket). La app lo avisa; distingue este caso de un helper antiguo (sin ninguna de las dos).
pub const FEATURE_HOOKS_BUSY: &str = "hooks_busy";
/// Capacidad: el helper entiende `GIT_STATUS` (story 27).
pub const FEATURE_GIT: &str = "git";
/// Capacidad: el helper entiende `AGENTS_LIST` (story 27).
pub const FEATURE_AGENTS: &str = "agents";
/// Capacidad: el helper entiende `FS_OP`/`FS_CANCEL` (story 46).
pub const FEATURE_FSOPS: &str = "fsops";
/// Capacidad: el helper entiende `USAGE_REQ`/`USAGE_CANCEL` (story 63, FR-46).
pub const FEATURE_USAGE: &str = "usage";
/// Capacidad: el helper entiende `TMUX_REQ` (story 71, FR-54).
pub const FEATURE_TMUX: &str = "tmux";
/// Capacidad: el helper entiende `STAT_REQ` (story 81, FR-65).
pub const FEATURE_STAT: &str = "stat";
/// Capacidad: el helper entiende `SEARCH_REQ`/`SEARCH_CANCEL` (story 135, FR-96).
pub const FEATURE_SEARCH: &str = "search";
/// Capacidad: el helper entiende `GIT_SHOW_REQ` (story 141, FR-98).
pub const FEATURE_GIT_SHOW: &str = "git_show";
/// Capacidad: el helper entiende `TRANSCRIPT_REQ` (story 149, FR-104/105).
pub const FEATURE_TRANSCRIPTS: &str = "transcripts";
/// Capacidad: el helper entiende `CAPTURE_REQ` (story 150, FR-109).
pub const FEATURE_CAPTURE: &str = "capture";
/// Capacidad: `ListTreeReq.max_depth` limita el recorrido (story 88, FR-72).
pub const FEATURE_TREE_DEPTH: &str = "tree_depth";
/// Capacidad: `ListTreeReq.show_ignored`/`WatchReq.show_ignored` y el bit 1 (ignorado) de `TreeEntry` (story 113, FR-89 a).
pub const FEATURE_TREE_IGNORED: &str = "tree_ignored";
/// Capacidad: soporte de Antigravity (hooks `--agent antigravity`, descubrimiento de sesiones, transcripts y uso).
pub const FEATURE_ANTIGRAVITY: &str = "antigravity";
/// Story 176. Los adaptadores disponibles son independientes del receptor activo (`hooks` o `hooks_busy`)
/// y de la configuración de cada proveedor. Los historiales requieren además `transcripts`.
pub const FEATURE_CLAUDE_EVENTS: &str = "claude_events";
pub const FEATURE_CLAUDE_HISTORY: &str = "claude_history";
pub const FEATURE_ANTIGRAVITY_EVENTS: &str = "antigravity_events";
pub const FEATURE_ANTIGRAVITY_HISTORY: &str = "antigravity_history";
pub const FEATURE_GEMINI_EVENTS: &str = "gemini_events";
pub const FEATURE_CODEX_EVENTS: &str = "codex_events";
pub const FEATURE_CODEX_HISTORY: &str = "codex_history";
/// `notify` de Codex puede identificar el proceso padre verificado (story 172).
pub const FEATURE_CODEX_NOTIFY_PID: &str = "codex_notify_pid";
pub const FEATURE_OPENCODE_EVENTS: &str = "opencode_events";
pub const FEATURE_OPENCODE_HISTORY: &str = "opencode_history";
pub const FEATURE_HELPER_BUILD: &str = "helper_build";
/// `ErrorMsg::code` de `USAGE_REQ` cancelada con `USAGE_CANCEL` (o por cierre).
pub const CODE_CANCELLED: &str = "cancelled";
/// Tope de rutas que devuelve `GIT_INFO` (architecture §4); si hay más, `truncated = true`.
pub const GIT_MAX_FILES: usize = 2000;
/// `ErrorMsg::code` de `GIT_STATUS` cuando la carpeta no es un repositorio.
pub const CODE_NOREPO: &str = "norepo";
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ListTreeReq {
    pub path: String,
    #[serde(default = "yes")]
    pub hidden: bool,
    #[serde(default = "batch_default")]
    pub batch: u32,
    /// Story 88 (FR-72): profundidad máxima del recorrido (1 = solo los hijos directos de `path`). Omitido = sin límite.
    /// Aditivo: un helper antiguo lo ignora (y devolvería el árbol entero), por eso la app solo lo envía con `FEATURE_TREE_DEPTH`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_depth: Option<u32>,
    /// Story 113 (FR-89 a): `Some(true)` = no aplicar `.gitignore` y marcar cada entrada ignorada (bit 1). Omitido o
    /// `false` = comportamiento de siempre. Aditivo: la app solo lo envía con `FEATURE_TREE_IGNORED`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_ignored: Option<bool>,
}
fn yes() -> bool {
    true
}
fn batch_default() -> u32 {
    4000
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WatchReq {
    pub path: String,
    /// Story 113: con `Some(true)` los eventos de entradas ignoradas (en carpetas vigiladas) no se descartan.
    /// Aditivo (se omite si no se pide); la app solo lo envía con `FEATURE_TREE_IGNORED`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_ignored: Option<bool>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReadFileReq {
    pub path: String,
    /// Máximo de bytes a devolver (el resto se trunca y se avisa).
    pub max: u64,
}

/// Cabecera JSON de `WRITE_FILE` (los bytes del fichero van detrás, sin codificar).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WriteFileReq {
    /// Ruta absoluta en el sistema del helper. Si es un symlink se escribe su destino y el enlace se conserva.
    pub path: String,
    /// SHA-256 (hex minúscula) del contenido que la app leyó. Si el del disco difiere => `conflict`. Sin él, el
    /// fichero NO debe existir (si existe => `conflict`): nunca se pisa a ciegas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect_sha256: Option<String>,
    /// Crear el fichero si no existe (el directorio padre debe existir).
    #[serde(default)]
    pub create: bool,
    /// Los bytes se escriben tal cual (sin tocar finales de línea). Debe ser `true`; con `false` el helper responde `io`.
    #[serde(default = "yes")]
    pub eol_agnostic: bool,
}

/// Cuerpo de `WRITE_OK`: tamaño y SHA-256 (hex) de lo que quedó en disco.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WriteOk {
    pub size: u64,
    pub sha256: String,
}

/// Cuerpo de `WRITE_FILE`: `u32 LE hlen | JSON | bytes`.
pub fn encode_write_file(req: &WriteFileReq, data: &[u8]) -> Vec<u8> {
    let h = serde_json::to_vec(req).expect("serializar WriteFileReq");
    let mut v = Vec::with_capacity(4 + h.len() + data.len());
    v.extend_from_slice(&(h.len() as u32).to_le_bytes());
    v.extend_from_slice(&h);
    v.extend_from_slice(data);
    v
}

/// Decodifica un `WRITE_FILE`: `Err` con el motivo si está truncado o el JSON no es válido.
pub fn decode_write_file(p: &[u8]) -> Result<(WriteFileReq, &[u8]), String> {
    let hlen = u32::from_le_bytes(
        p.get(..4)
            .ok_or("WRITE_FILE truncado (sin longitud de cabecera)")?
            .try_into()
            .unwrap(),
    ) as usize;
    let end = 4usize
        .checked_add(hlen)
        .filter(|e| *e <= p.len())
        .ok_or("WRITE_FILE truncado (cabecera incompleta)")?;
    let req = serde_json::from_slice::<WriteFileReq>(&p[4..end])
        .map_err(|e| format!("WRITE_FILE: JSON inválido: {e}"))?;
    Ok((req, &p[end..]))
}

/// Cuerpo de `FILE_DATA`.
pub fn encode_file_data(truncated: bool, total: u64, data: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(9 + data.len());
    v.push(truncated as u8);
    v.extend_from_slice(&total.to_le_bytes());
    v.extend_from_slice(data);
    v
}

/// Decodifica un `FILE_DATA` (`None` si está truncado).
pub fn decode_file_data(p: &[u8]) -> Option<(bool, u64, &[u8])> {
    if p.len() < 9 {
        return None;
    }
    Some((
        p[0] & 1 != 0,
        u64::from_le_bytes(p[1..9].try_into().ok()?),
        &p[9..],
    ))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TreeDone {
    pub count: u64,
    pub ms: f64,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FsEvent {
    pub kind: String,
    pub paths: Vec<String>,
}

/// Cuerpo de `HOOK_EVENT` (H->C). `raw` es el JSON que escribió el agente por stdin, con todos sus campos.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HookEvent {
    /// Número de secuencia asignado por el helper (monótono desde 1 en cada proceso del helper).
    pub seq: u64,
    pub event: String,
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub cwd: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript: Option<String>,
    /// Agente emisor (`None` = `"claude"`, `"antigravity"`, `"codex"`, `"gemini"`, `"opencode"`). Aditivo (PROTO_VERSION 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Padre directo del cliente `hook`, verificado por el receptor en Linux. Nunca procede de `raw`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex_pid: Option<u32>,
    pub raw: serde_json::Value,
}

/// Un aviso de Codex puede usar distintas grafías para la misma conversación.
pub const CODEX_SESSION_FIELDS: &[&str] = &[
    "thread-id",
    "thread_id",
    "session-id",
    "session_id",
    "sessionID",
    "conversation_id",
    "conversationId",
];

/// El receptor y la app exigen una identidad explícita en el aviso, coherente con toda la cabecera.
pub fn codex_destination_matches(raw: &serde_json::Value, id: &str, cwd: &str) -> bool {
    let matches = |fields: &[&str], expected: &str| {
        let mut values = fields.iter().filter_map(|k| raw.get(*k)).peekable();
        values.peek().is_some() && values.all(|v| v.as_str() == Some(expected))
    };
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        && cwd.starts_with('/')
        && !cwd.chars().any(char::is_control)
        && matches(CODEX_SESSION_FIELDS, id)
        && matches(&["cwd", "workdir", "directory"], cwd)
}

/// Decisión de la app para un `PermissionRequest` (C->H, `HOOK_DECISION`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HookDecision {
    pub seq: u64,
    pub decision: Decision,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    Allow,
    Deny,
    /// Sin decisión: el hook sale sin salida y `claude` muestra su diálogo.
    Ask,
}

/// Salida que debe imprimir el hook `PermissionRequest` (formato verificado con Claude Code 2.1.329, spike A2).
/// `Ask` no imprime nada. El adaptador de `agm-core::claude` la contrasta con los fixtures reales.
pub fn permission_output(d: &HookDecision) -> Option<String> {
    // Texto construido a mano: el orden de claves no depende de las features de serde_json (p. ej. `preserve_order`).
    let decision = match d.decision {
        Decision::Allow => r#"{"behavior":"allow"}"#.to_string(),
        Decision::Deny => match d.reason.as_deref().filter(|r| !r.is_empty()) {
            Some(r) => format!(
                r#"{{"behavior":"deny","message":{}}}"#,
                serde_json::to_string(r).expect("cadena JSON")
            ),
            None => r#"{"behavior":"deny"}"#.to_string(),
        },
        Decision::Ask => return None,
    };
    Some(format!(
        r#"{{"hookSpecificOutput":{{"hookEventName":"PermissionRequest","decision":{decision}}}}}"#
    ))
}

/// Clave de correlación de un `PermissionRequest` con otros eventos de la misma llamada: `PermissionRequest` NO
/// trae `tool_use_id` (spike A2), así que se usa `session_id` + `tool_name` + `tool_input`.
pub fn correlation_key(raw: &serde_json::Value) -> Option<String> {
    let s = raw.get("session_id")?.as_str()?;
    let n = raw.get("tool_name")?.as_str()?;
    let i = raw.get("tool_input")?;
    Some(format!("{s}\u{0}{n}\u{0}{i}"))
}

/// Operación de `FS_OP`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum FsOpKind {
    /// `src[]` -> dentro del directorio `dst`.
    Copy,
    /// `src[]` -> dentro del directorio `dst` (rename en el mismo FS; si no, copiar + verificar + borrar).
    Move,
    /// Borra `src[]` (Windows local: papelera; helper WSL: definitivo).
    Delete,
    /// Crea la carpeta `dst` (ruta completa; el padre debe existir).
    Mkdir,
    /// Crea el archivo vacío `dst` (ruta completa; el padre debe existir).
    Touch,
    /// Renombra `src[0]` al NOMBRE `dst` (un solo componente) en su misma carpeta.
    Rename,
}

/// Qué hacer si el destino ya existe (S72).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum FsConflict {
    /// No modifica nada y responde `conflict` con la lista de nombres que chocan (la UI pregunta).
    #[default]
    Fail,
    /// «nombre copia», «nombre copia 2»… (pegar).
    Copy,
    /// Sustituye el destino existente (mover tras confirmar).
    Replace,
}

/// Cuerpo de `FS_OP`. Todas las rutas son absolutas, sin `..` ni NUL.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FsOpReq {
    pub op: FsOpKind,
    #[serde(default)]
    pub src: Vec<String>,
    #[serde(default)]
    pub dst: String,
    #[serde(default)]
    pub conflict: FsConflict,
    /// Raíz del proyecto: todo lo que se escribe o borra queda confinado aquí.
    pub root: String,
    /// Raíces extra desde las que se puede COPIAR (proyectos abiertos); además de `/mnt/<unidad>/`.
    #[serde(default)]
    pub allow_src: Vec<String>,
    /// Story 47 (D1): borrar de forma definitiva aunque exista papelera (Windows local). El helper siempre borra
    /// definitivo e ignora el campo. Sin él, un destino sin papelera responde `norecycle` y no toca nada.
    #[serde(default)]
    pub permanent: bool,
    /// Story 77 (FR-62, R45): errores parciales. Con `true` la fase 2 de copiar/mover/borrar sigue con el resto de
    /// elementos cuando uno falla y lo informa en `FsResult.failures` (sin `error`); la cancelación y los conflictos de la
    /// fase 1 siguen deteniendo. Aditivo y sin subir `PROTO_VERSION`: un helper antiguo ignora el campo y se detiene en el
    /// primer error (el cliente degrada a «K de N» con `items`). Defecto `false`: nada cambia para quien no lo envíe.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_going: bool,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct FsProgress {
    /// Entradas (archivos, enlaces, carpetas) ya procesadas.
    pub n: u64,
    pub total: u64,
    pub bytes: u64,
}

/// Un elemento de primer nivel ya procesado (`dst` vacío al borrar).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct FsItem {
    pub src: String,
    pub dst: String,
}

/// Códigos estables de `FsError::code`.
pub const FS_CONFLICT: &str = "conflict";
pub const FS_OUTSIDE: &str = "outside";
pub const FS_INVALID: &str = "invalid";
pub const FS_SAME: &str = "same";
pub const FS_INSIDE: &str = "inside";
pub const FS_NOENT: &str = "noent";
pub const FS_PERM: &str = "perm";
pub const FS_IO: &str = "io";
pub const FS_CANCELLED: &str = "cancelled";
pub const FS_BADNAME: &str = "badname";
pub const FS_UNSUPPORTED: &str = "unsupported";
/// Windows local: la ubicación no tiene papelera (red, UNC `\\wsl.localhost`, extraíble); reenviar con `permanent`.
pub const FS_NORECYCLE: &str = "norecycle";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct FsError {
    pub code: String,
    pub message: String,
    /// `conflict`: nombres de destino que ya existen.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflicts: Vec<String>,
}

/// Story 77: un elemento de primer nivel que falló con `keep_going` (los demás se completaron y no se revierten).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct FsFailure {
    pub src: String,
    pub code: String,
    pub message: String,
}

/// Cuerpo de `FS_RESULT`: `done=false` = progreso (≤ 5/s); `done=true` = final (con `error` si falló o se canceló;
/// `items` lista lo ya hecho aunque haya error).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct FsResult {
    pub done: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<FsProgress>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<FsItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<FsError>,
    /// Story 48: enlaces simbólicos omitidos al copiar hacia una unidad de Windows (`/mnt/<unidad>/…`), que no los admite.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<String>,
    /// Story 77: elementos que fallaron con `FsOpReq.keep_going` (omitido si vacío; un cliente antiguo lo ignora).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failures: Vec<FsFailure>,
}

/// Cuerpo de `FS_CANCEL`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FsCancel {
    pub id: u32,
}

/// Cuerpo de `GIT_STATUS`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GitStatusReq {
    pub root: String,
}

/// Una ruta con cambios: `x` = índice, `y` = árbol de trabajo (códigos de `--porcelain=v2`; `?` = sin seguimiento).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct GitFile {
    pub p: String,
    pub x: String,
    pub y: String,
}

/// Cuerpo de `GIT_INFO`. Todo con `default`: un helper futuro puede añadir campos y uno antiguo omitirlos.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct GitInfo {
    /// Rama actual; `(detached)` si HEAD está suelto.
    pub branch: String,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub staged: u32,
    pub modified: u32,
    pub untracked: u32,
    /// Rutas con conflicto sin resolver (entradas `u`).
    pub conflicted: u32,
    /// Hasta `GIT_MAX_FILES` rutas.
    pub files: Vec<GitFile>,
    /// Había más rutas que `GIT_MAX_FILES` (los contadores sí son completos).
    pub truncated: bool,
    /// Total de rutas con cambios (≥ `files.len()`).
    pub total: u32,
    /// Story 62 (FR-48, aditivo): entradas ignoradas por `.gitignore` (`git status --ignored=matching`), relativas al
    /// proyecto, con `/` final si son carpetas (no se recorre su contenido). Helper antiguo: vacío (sin atenuado).
    pub ignored_dirs: Vec<String>,
}

/// Cuerpo de `USAGE_REQ`: ventana `[since_ms, until_ms)` en ms UNIX (UTC). `since_ms = 0` = desde el principio;
/// `until_ms = 0` = hasta ahora. Los agregados van por hora UTC (la UI aplica el día local); las horas que solapan la
/// ventana se devuelven completas. `range` (`7d`, `30d`, `90d`, `all`) es informativo y se devuelve tal cual.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct UsageReq {
    pub range: String,
    pub since_ms: u64,
    pub until_ms: u64,
    /// Story 65 (tab «Trabajo», aditivo): raíces Linux absolutas de las que se quiere rama y commits del día. Vacío = no se
    /// consulta git. Un helper anterior ignora el campo y devuelve `work_ok = false`.
    pub work_roots: Vec<String>,
    /// Inicio (ms UNIX, UTC) del día local de la UI: los commits «del día» son los posteriores (zona horaria de la UI,
    /// no la del helper).
    pub day_start_ms: u64,
}

/// Cuerpo de `USAGE_CANCEL`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UsageCancel {
    pub id: u32,
}

/// Agregado de una hora UTC (`h` = ms UNIX / 3 600 000) × agente × modelo. `turns` = mensajes `assistant` con `usage`
/// (deduplicados por `message.id`). Entrada total (S121) = `input + cache_create + cache_read`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct UsageBucket {
    pub h: u32,
    pub agent: String,
    pub model: String,
    pub input: u64,
    pub output: u64,
    pub cache_create: u64,
    pub cache_read: u64,
    pub turns: u64,
}

/// Tiempo activo de agente (suma de las sesiones/subagentes, S120) en una hora UTC, en ms.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct UsageActive {
    pub h: u32,
    pub ms: u64,
}

/// Una sesión («tarea», S120): archivo principal, sin texto. `project` = nombre de la carpeta de `~/.claude/projects`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct UsageSession {
    pub project: String,
    pub id: String,
    pub agent: String,
    pub start_ms: u64,
    pub end_ms: u64,
    /// Tiempo activo (hueco máx. 5 min) dentro de la ventana, incluidos sus subagentes.
    pub active_ms: u64,
    pub turns: u64,
}

/// Rama y commits del día de una raíz (story 65, S123): solo recuento y asuntos (son del usuario), nunca contenido.
/// `state`: `ok`, `norepo`, `nogit`, `timeout`, `noroot` o `failed` (los de `ErrorMsg::code`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct WorkRepo {
    pub root: String,
    pub state: String,
    pub branch: String,
    /// HEAD desacoplado (`branch` lleva el hash corto).
    pub detached: bool,
    pub commits: u32,
    /// Asuntos más recientes primero, hasta `WORK_MAX_SUBJECTS`, truncados a `WORK_SUBJECT_CHARS` caracteres.
    pub subjects: Vec<String>,
}
pub const WORK_MAX_SUBJECTS: usize = 50;
pub const WORK_SUBJECT_CHARS: usize = 200;
/// Tope de raíces por petición.
pub const WORK_MAX_ROOTS: usize = 64;

/// Cuerpo de `USAGE_DATA`. Todo con `default` (campos aditivos futuros).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct UsageData {
    pub range: String,
    pub since_ms: u64,
    pub until_ms: u64,
    pub generated_ms: u64,
    pub buckets: Vec<UsageBucket>,
    pub active: Vec<UsageActive>,
    /// Hasta `USAGE_MAX_SESSIONS`, las más recientes primero.
    pub sessions: Vec<UsageSession>,
    pub sessions_truncated: bool,
    /// Sesiones principales con actividad en la ventana (completo aunque `sessions` se trunque).
    pub tasks: u32,
    pub turns: u64,
    /// Suma del tiempo activo de cada sesión/subagente (S120): puede superar el tiempo real si hay concurrencia.
    pub agent_ms: u64,
    /// Tiempo con al menos un agente activo (unión de intervalos).
    pub wall_ms: u64,
    pub max_concurrency: u32,
    /// Otros agentes cuyas carpetas existen (`codex`, `gemini`) aunque no se calculen sus cifras (R29).
    pub detected: Vec<String>,
    /// Archivos de transcripts conocidos / bytes que hubo que leer en ESTA petición / bytes totales de los archivos.
    pub files: u32,
    pub bytes_read: u64,
    pub bytes_total: u64,
    pub index_ms: u64,
    /// Story 65: git de cada raíz de `UsageReq::work_roots` (mismo orden). `work_ok` = el helper entiende `work_roots`.
    pub work: Vec<WorkRepo>,
    pub work_ok: bool,
}

/// Cuerpo de `USAGE_PROGRESS`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct UsageProgress {
    pub files_done: u32,
    pub files_total: u32,
    pub bytes_done: u64,
    pub bytes_total: u64,
}
/// Tope de sesiones en `UsageData::sessions`.
pub const USAGE_MAX_SESSIONS: usize = 2000;

/// Formato de `display-message -p` del estado de scrollback de un panel (story 71, architecture §11.3). Amplía de forma
/// ADITIVA el de la story 52 (`#{pane_in_mode} #{pane_id}`): los dos primeros campos no cambian de sitio.
/// `#{scroll_position}` sale vacío fuera del modo copia.
pub const TMUX_SCROLL_FORMAT: &str =
    "#{pane_in_mode} #{pane_id} #{history_size} #{scroll_position} #{alternate_on} #{pane_height}";
/// Tope de una petición `TMUX_REQ` en el helper (R36): un `tmux` colgado devuelve `ERROR timeout`.
pub const TMUX_TIMEOUT_MS: u64 = 2000;
/// `ErrorMsg::code` de `TMUX_REQ` con socket o sesión no válidos (no se ejecuta nada).
pub const CODE_INVALID: &str = "invalid";

/// `true` si `name` es seguro como nombre de sesión o de socket de tmux: no vacío y solo `[A-Za-z0-9_-]`.
/// tmux expande formatos en algunos argumentos (`#(cmd)`) y no admite `.`/`:` en nombres: todo lo demás se rechaza.
/// Es la regla de `agm_core::model::valid_session` (que la reutiliza) y la que aplica el helper a `TmuxReq`.
pub fn valid_tmux_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

/// Orden de scrollback de `TMUX_REQ` (story 71). Siempre se dirige al panel activo de la sesión exacta (`=<sesión>:`) y
/// nunca envía teclas al programa del panel (solo comandos del modo copia, `send-keys -X`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum TmuxOp {
    /// Solo consulta el estado.
    Query,
    /// `copy-mode -e` (no hace nada si ya está en modo copia).
    Enter,
    /// Entra en modo copia si hace falta y `goto-line n`: deja `#{scroll_position}` = `n` (tmux lo acota al historial).
    Goto { n: u32 },
    /// Sale del modo copia (vista viva); sin efecto si no lo estaba.
    Cancel,
    /// Story 81 (v1.5, S193): solo `#{pane_current_path}` del panel activo (el helper antepone `\t$HOME`, ver [`TmuxState`]).
    /// Un helper anterior rechaza la etiqueta con `ERROR invalid` (JSON inválido).
    Cwd,
    /// Pantalla alterna y programa del panel en una única lectura, al pulsar Ctrl+V.
    PasteContext,
}

/// Cuerpo de `TMUX_REQ`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TmuxReq {
    pub socket: String,
    pub session: String,
    #[serde(flatten)]
    pub op: TmuxOp,
}

/// Cuerpo de `TMUX_STATE`: salida de `display-message -p` con [`TMUX_SCROLL_FORMAT`] tras la orden (la interpreta
/// `agm_core::tmuxscroll::parse_scroll`; campos futuros con `default`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct TmuxState {
    pub out: String,
}

/// Argumentos de `tmux` (sin el ejecutable) para `op` sobre el panel activo de la sesión exacta, en UNA invocación que
/// termina con la consulta del estado ([`TMUX_SCROLL_FORMAT`]). `None` si el socket o la sesión no son válidos
/// ([`valid_tmux_name`]). Argumentos separados (nunca una línea de shell). La comparten el helper y el modo degradado
/// por `wsl.exe` de la app. En tmux un comando que falla corta la cadena: por eso `Cancel` entra antes en modo copia
/// (no-op si ya lo estaba) y así `cancel` nunca falla con «not in a mode».
pub fn tmux_scroll_args(socket: &str, session: &str, op: TmuxOp) -> Option<Vec<String>> {
    if !valid_tmux_name(socket) || !valid_tmux_name(session) {
        return None;
    }
    let t = format!("={session}:");
    let mut v: Vec<String> = vec!["-L".into(), socket.into()];
    let mut cmd = |c: &[&str]| {
        if v.len() > 2 {
            v.push(";".into());
        }
        v.extend(c.iter().map(|s| s.to_string()));
    };
    let goto;
    match op {
        TmuxOp::Query => {}
        TmuxOp::Enter => cmd(&["copy-mode", "-e", "-t", &t]),
        TmuxOp::Goto { n } => {
            goto = n.to_string();
            cmd(&["copy-mode", "-e", "-t", &t]);
            cmd(&["send-keys", "-X", "-t", &t, "goto-line", &goto]);
        }
        TmuxOp::Cancel => {
            cmd(&["copy-mode", "-t", &t]);
            cmd(&["send-keys", "-X", "-t", &t, "cancel"]);
        }
        TmuxOp::PasteContext => {
            cmd(&["display-message", "-p", "-t", &t, TMUX_PASTE_FORMAT]);
            return Some(v);
        }
        // Formato propio (no el de scroll): una sola consulta, sin tocar el modo del panel.
        TmuxOp::Cwd => {
            cmd(&["display-message", "-p", "-t", &t, TMUX_CWD_FORMAT]);
            return Some(v);
        }
    }
    cmd(&["display-message", "-p", "-t", &t, TMUX_SCROLL_FORMAT]);
    Some(v)
}

/// Formato de `TmuxOp::Cwd` (story 81): la ruta actual del panel activo.
pub const TMUX_CWD_FORMAT: &str = "#{pane_current_path}";

pub const TMUX_PASTE_FORMAT: &str = "#{alternate_on}\t#{pane_current_command}";

/// Interpreta la salida de `TmuxOp::Cwd` como `(cwd, home)`: `"<cwd>\t<home>"` (helper) o solo `"<cwd>"` (modo degradado
/// por `wsl.exe`, `home` vacío). `None` si la primera línea no es una ruta POSIX absoluta.
pub fn parse_tmux_cwd(out: &str) -> Option<(String, String)> {
    let line = out.lines().next()?.trim_end_matches('\r');
    let (cwd, home) = match line.rsplit_once('\t') {
        Some((c, h)) => (c, h),
        None => (line, ""),
    };
    if !cwd.starts_with('/') || cwd.contains('\0') {
        return None;
    }
    Some((
        cwd.to_string(),
        if home.starts_with('/') {
            home.to_string()
        } else {
            String::new()
        },
    ))
}

/// Máximo de rutas por `STAT_REQ` y longitud máxima de una (story 81, R52).
pub const STAT_MAX_PATHS: usize = 64;
pub const STAT_MAX_PATH_LEN: usize = 4096;
/// Tope global de una petición `STAT_REQ` en el helper (R52): una E/S colgada (`/mnt/c`) responde `ERROR timeout`.
pub const STAT_TIMEOUT_MS: u64 = 2000;
/// `StatItem::k`: no existe (o no accesible).
pub const STAT_NONE: u8 = 0;
/// `StatItem::k`: archivo regular (siguiendo symlinks).
pub const STAT_FILE: u8 = 1;
/// `StatItem::k`: carpeta.
pub const STAT_DIR: u8 = 2;
/// `StatItem::k`: otro (FIFO, dispositivo, socket).
pub const STAT_OTHER: u8 = 3;

/// Cuerpo de `STAT_REQ`: ≤ [`STAT_MAX_PATHS`] rutas POSIX absolutas.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct StatReq {
    pub paths: Vec<String>,
}

/// Resultado de una ruta: `k` = [`STAT_NONE`]…[`STAT_OTHER`]; `size` en bytes (0 si no existe).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct StatItem {
    pub k: u8,
    pub size: u64,
}

/// Cuerpo de `STAT_DATA`: un [`StatItem`] por ruta de la petición, en el mismo orden.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct StatData {
    pub items: Vec<StatItem>,
}

/// `TranscriptReq::op`: tokens de contexto por transcript.
pub const TRANSCRIPT_OP_CTX: &str = "ctx";
/// `TranscriptReq::op`: lista de sesiones de un proyecto.
pub const TRANSCRIPT_OP_HISTORY: &str = "history";
/// Tope de rutas de un `ctx`.
pub const TRANSCRIPT_MAX_PATHS: usize = 64;
/// Tope de sesiones que devuelve `history`.
pub const TRANSCRIPT_MAX_SESSIONS: usize = 500;
/// Tope de ids de `TranscriptReq::count`.
pub const TRANSCRIPT_MAX_COUNT: usize = 100;
/// Bytes de cola que lee `ctx`/título por transcript.
pub const TRANSCRIPT_TAIL_BYTES: u64 = 256 << 10;
/// Bytes de cabeza que lee el título (primer prompt).
pub const TRANSCRIPT_HEAD_BYTES: u64 = 64 << 10;
/// Tope de bytes leídos por archivo al contar mensajes; al alcanzarlo, `capped`.
pub const TRANSCRIPT_COUNT_MAX_BYTES: u64 = 8 << 20;
/// Longitud máxima (caracteres) del título de una sesión.
pub const TRANSCRIPT_TITLE_MAX: usize = 120;
/// Tiempo máximo (ms) de una petición de transcripts.
pub const TRANSCRIPT_TIMEOUT_MS: u64 = 5000;

/// Cuerpo de `TRANSCRIPT_REQ`. `ctx`: `paths` = rutas POSIX absolutas de `*.jsonl` bajo `~/.claude/projects` (≤ 64; cualquier ruta
/// fuera de esa raíz, tras canonicalizar, ⇒ `ERROR invalid` y no se lee nada). `history`: `cwd` = carpeta del proyecto,
/// `limit` (0/ausente = 500, máx. 500) y `count` = ids de sesión (`[0-9A-Za-z_-]{1,64}`) cuyos mensajes se cuentan.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct TranscriptReq {
    pub op: String,
    pub paths: Vec<String>,
    pub cwd: Option<String>,
    pub limit: Option<u32>,
    pub count: Vec<String>,
}

/// Resultado de `ctx` por ruta (mismo orden que `paths`); `None` = dato ausente o ilegible (la app muestra «n/d»).
/// `tokens` = input + cache_read + cache_creation de la última línea `assistant`; `turns` = líneas `assistant` de la cola leída.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct TranscriptCtx {
    pub path: String,
    pub tokens: Option<u64>,
    pub model: Option<String>,
    pub turns: Option<u32>,
    pub ts: Option<String>,
    /// Ventana de contexto explícita declarada en el transcript (p. ej. Codex `model_context_window`). Aditivo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<u64>,
}

/// Una sesión de `history`. `mtime` = segundos Unix; `messages` solo para los ids pedidos en `count` (`capped` = recuento
/// parcial por el tope de lectura). `agent`: proveedor (`None` = `"claude"`, `"antigravity"`, `"codex"`, `"opencode"`…). Aditivo.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct TranscriptSession {
    pub id: String,
    pub title: Option<String>,
    pub mtime: u64,
    pub size: u64,
    pub messages: Option<u64>,
    pub capped: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}

/// Cuerpo de `TRANSCRIPT_DATA`: `ctx` rellena `ctx`; `history` rellena `sessions` (más recientes primero; `truncated` si había más
/// que el tope).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct TranscriptData {
    pub op: String,
    pub ctx: Vec<TranscriptCtx>,
    pub sessions: Vec<TranscriptSession>,
    pub truncated: bool,
}

/// Líneas de historial que pide `CAPTURE_REQ` a `capture-pane` (`-S -50000`).
pub const CAPTURE_HISTORY_LINES: u32 = 50_000;
/// Tope de la salida de `capture-pane` (bytes); más ⇒ `truncated`.
pub const CAPTURE_MAX_BYTES: usize = 16 << 20;
/// Tope de coincidencias devueltas; más ⇒ `truncated`.
pub const CAPTURE_MAX_MATCHES: usize = 5000;
/// Tope (bytes) de `CaptureReq::query`.
pub const CAPTURE_QUERY_MAX: usize = 256;
/// Tiempo máximo (ms) de cada orden de tmux de una captura.
pub const CAPTURE_TIMEOUT_MS: u64 = 2000;
/// Capturas simultáneas como máximo en el helper (el resto ⇒ `busy`).
pub const CAPTURE_MAX_INFLIGHT: usize = 2;

/// Cuerpo de `CAPTURE_REQ`: `socket` y `session` con la regla de `valid_tmux_name`; `query` literal no vacía (≤ 256 bytes,
/// sin caracteres de control); `case_sensitive` distingue mayúsculas (por defecto no).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct CaptureReq {
    pub socket: String,
    pub session: String,
    pub query: String,
    pub case_sensitive: bool,
}

/// Una coincidencia: `line` = índice de línea desde la más antigua capturada (0 = primera), `col` y `len` en caracteres.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct CaptureMatch {
    pub line: u32,
    pub col: u32,
    pub len: u32,
}

/// Cuerpo de `CAPTURE_DATA`: `lines` = líneas capturadas (historial + pantalla), `history` = `history_size` de tmux,
/// `matches` en orden (≤ 5 000; `truncated` si hubo más o la captura superó el tope de bytes). Sin texto de líneas.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct CaptureData {
    pub lines: u32,
    pub history: u32,
    pub matches: Vec<CaptureMatch>,
    pub truncated: bool,
}

/// Argumentos (argv, nunca shell) de `capture-pane` para la sesión exacta; `None` si socket/sesión no son válidos.
pub fn capture_args(socket: &str, session: &str) -> Option<Vec<String>> {
    if !valid_tmux_name(socket) || !valid_tmux_name(session) {
        return None;
    }
    Some(
        [
            "-L",
            socket,
            "capture-pane",
            "-p",
            "-S",
            &format!("-{CAPTURE_HISTORY_LINES}"),
            "-t",
            &format!("={session}:"),
        ]
        .iter()
        .map(|s| s.to_string())
        .collect(),
    )
}

/// Argumentos de `display-message` que devuelven `#{history_size}` del panel activo de la sesión exacta.
pub fn capture_history_args(socket: &str, session: &str) -> Option<Vec<String>> {
    if !valid_tmux_name(socket) || !valid_tmux_name(session) {
        return None;
    }
    Some(
        [
            "-L",
            socket,
            "display-message",
            "-p",
            "-t",
            &format!("={session}:"),
            "#{history_size}",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect(),
    )
}

/// `true` si `q` es una consulta válida de captura: 1..=256 bytes y sin caracteres de control.
pub fn valid_capture_query(q: &str) -> bool {
    !q.is_empty() && q.len() <= CAPTURE_QUERY_MAX && !q.chars().any(char::is_control)
}

/// Tope de bytes del contenido de `HEAD` que devuelve `GIT_SHOW_DATA` (story 141); más grande ⇒ `found:false` con `truncated`.
pub const GIT_SHOW_MAX_BYTES: usize = 8 << 20;
/// Tiempo máximo (ms) de `git show HEAD:<ruta>` (story 141).
pub const GIT_SHOW_TIMEOUT_MS: u64 = 3000;

/// Cuerpo de `GIT_SHOW_REQ`: `root` = carpeta absoluta POSIX dentro de un repo; `path` = ruta RELATIVA a `root` con `/` (sin `..`
/// ni absolutas: se rechaza con `ERROR code:"badreq"`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct GitShowReq {
    pub root: String,
    pub path: String,
}

/// Cuerpo de `GIT_SHOW_DATA`. `found` = el archivo existe en `HEAD` y es texto de tamaño aceptable (`text` lo trae, tal cual, con su
/// fin de línea). `found == false` = no hay base (fuera de repo, sin git, sin seguimiento, repo sin commits, binario o enorme):
/// NO es error; `binary`/`truncated` explican los dos últimos casos.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct GitShowData {
    pub found: bool,
    pub text: String,
    pub binary: bool,
    pub truncated: bool,
}

/// Tope de resultados de una búsqueda global (S311); superado ⇒ `SearchData::truncated`.
pub const SEARCH_MAX_RESULTS: usize = 5000;
/// Tope de tiempo del recorrido propio (y del `rg`) en el helper (S311); agotado ⇒ `truncated`.
pub const SEARCH_TIMEOUT_MS: u64 = 5000;
/// Longitud máxima (caracteres) del patrón de `SEARCH_REQ`.
pub const SEARCH_MAX_PATTERN: usize = 4096;
/// Máximo de caracteres de `SearchHit::text` (la línea se recorta; las coincidencias más allá no se informan).
pub const SEARCH_MAX_LINE: usize = 1000;
/// `ErrorMsg::code` de un `SEARCH_REQ` inválido (patrón vacío/largo o regex que no compila).
pub const CODE_BADREQ: &str = "badreq";

/// Cuerpo de `SEARCH_REQ`: busca `pattern` en los archivos de texto bajo `root` (ruta POSIX absoluta). Respeta `.gitignore` y
/// excluye `node_modules`/`target`/`.git`; `include`/`exclude` son globs (estilo gitignore) opcionales.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct SearchReq {
    pub root: String,
    pub pattern: String,
    /// `true` = expresión regular (sintaxis del crate `regex`); `false` = texto literal.
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    /// Tope pedido (0 = [`SEARCH_MAX_RESULTS`]); el helper lo acota a ese máximo.
    pub max: u32,
}

/// Una coincidencia: `path` relativo a `SearchReq::root` con `/`; `line` 1-based; `col` y `len` en CARACTERES (0-based el inicio)
/// dentro de `text` (la línea sin salto, recortada a [`SEARCH_MAX_LINE`]).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct SearchHit {
    pub path: String,
    pub line: u32,
    pub col: u32,
    pub len: u32,
    pub text: String,
}

/// Cuerpo de `SEARCH_DATA`: un lote de coincidencias; el último mensaje del id trae `done` (con `truncated` si se alcanzó el tope de
/// resultados o de tiempo, y `cancelled` si terminó por `SEARCH_CANCEL`). `engine` (`rg`/`walk`) solo en el cierre.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct SearchData {
    pub hits: Vec<SearchHit>,
    pub done: bool,
    pub truncated: bool,
    pub cancelled: bool,
    pub engine: String,
}

/// Cuerpo de `SEARCH_CANCEL`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct SearchCancel {
    pub id: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ErrorMsg {
    pub message: String,
    /// Código estable opcional (story 27): `norepo`, `nogit`, `timeout`, `noroot`, `busy`, `failed`, `noclaude`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeEntry {
    pub is_dir: bool,
    /// 0 = hijos directos de la raíz pedida.
    pub depth: u16,
    pub name: String,
    /// Story 113: la entrada está ignorada por `.gitignore`/`.git/info/exclude` (solo con `show_ignored`; bit 1).
    pub ignored: bool,
}

/// Añade una entrada (no ignorada) a un lote: `u8 flags (bit0=dir, bit1=ignorado) | u16 LE profundidad | u16 LE len | nombre`.
pub fn push_entry(buf: &mut Vec<u8>, depth: u16, is_dir: bool, name: &str) {
    push_entry_ign(buf, depth, is_dir, false, name)
}

/// Como [`push_entry`] con el bit 1 (`ignored`). Un decodificador antiguo ignora ese bit (solo lee el bit 0).
pub fn push_entry_ign(buf: &mut Vec<u8>, depth: u16, is_dir: bool, ignored: bool, name: &str) {
    let mut n = name.len().min(u16::MAX as usize);
    while !name.is_char_boundary(n) {
        n -= 1; // no cortar a mitad de un carácter UTF-8
    }
    buf.push(is_dir as u8 | (ignored as u8) << 1);
    buf.extend_from_slice(&depth.to_le_bytes());
    buf.extend_from_slice(&(n as u16).to_le_bytes());
    buf.extend_from_slice(&name.as_bytes()[..n]);
}

/// Decodifica un `TreeBatch`; ignora un resto truncado.
pub fn decode_entries(mut p: &[u8]) -> Vec<TreeEntry> {
    let mut v = Vec::new();
    while p.len() >= 5 {
        let is_dir = p[0] & 1 != 0;
        let depth = u16::from_le_bytes([p[1], p[2]]);
        let n = u16::from_le_bytes([p[3], p[4]]) as usize;
        if p.len() < 5 + n {
            break;
        }
        v.push(TreeEntry {
            is_dir,
            depth,
            ignored: p[0] & 2 != 0,
            name: String::from_utf8_lossy(&p[5..5 + n]).into_owned(),
        });
        p = &p[5 + n..];
    }
    v
}

/// Mensaje helper->app ya interpretado.
#[derive(Debug, Clone, PartialEq)]
pub enum Msg {
    HelloOk(HelloOk),
    TreeBatch {
        id: u32,
        entries: Vec<TreeEntry>,
    },
    TreeDone {
        id: u32,
        done: TreeDone,
    },
    FsEvent {
        id: u32,
        event: FsEvent,
    },
    /// Contenido de un fichero pedido con `READ_FILE`.
    FileData {
        id: u32,
        truncated: bool,
        total: u64,
        data: Vec<u8>,
    },
    /// El helper escribió el fichero de `WRITE_FILE` (story 33).
    WriteOk {
        id: u32,
        ok: WriteOk,
    },
    /// Progreso o final de una operación de archivo (story 46).
    FsResult {
        id: u32,
        res: FsResult,
    },
    /// Evento de hook de Claude (story 26).
    HookEvent(HookEvent),
    /// Estado de git (story 27).
    GitInfo {
        id: u32,
        info: GitInfo,
    },
    /// Stdout crudo de `claude agents --json` (story 27).
    AgentsData {
        id: u32,
        raw: Vec<u8>,
    },
    /// Métricas de uso (story 63).
    UsageData {
        id: u32,
        data: Box<UsageData>,
    },
    /// Progreso de la indexación de uso (story 63).
    UsageProgress {
        id: u32,
        p: UsageProgress,
    },
    /// Estado de scrollback de tmux tras un `TMUX_REQ` (story 71).
    TmuxState {
        id: u32,
        st: TmuxState,
    },
    /// Existencia de rutas tras un `STAT_REQ` (story 81).
    StatData {
        id: u32,
        data: StatData,
    },
    /// Lote de resultados de una búsqueda global (story 135).
    SearchData {
        id: u32,
        data: SearchData,
    },
    /// Contenido de `HEAD:<ruta>` tras un `GIT_SHOW_REQ` (story 141).
    GitShowData {
        id: u32,
        data: GitShowData,
    },
    /// Resultado de un `TRANSCRIPT_REQ` (story 149).
    TranscriptData {
        id: u32,
        data: TranscriptData,
    },
    /// Resultado de un `CAPTURE_REQ` (story 150).
    CaptureData {
        id: u32,
        data: CaptureData,
    },
    /// Huella del propio proceso que contestó al Hello, solo bajo petición.
    HelperBuild {
        id: u32,
        sha256: [u8; 32],
    },
    /// El helper rechazó la petición `id` (`code` = código estable si lo hay).
    Error {
        id: u32,
        message: String,
        code: Option<String>,
    },
    /// Tipo desconocido o payload inválido: se descarta.
    Unknown {
        ty: u8,
    },
}

impl Msg {
    pub fn from_frame(f: &Frame) -> Msg {
        let bad = Msg::Unknown { ty: f.ty };
        match f.ty {
            HELLO_OK => serde_json::from_slice(&f.payload).map_or(bad, Msg::HelloOk),
            TREE_BATCH => Msg::TreeBatch {
                id: f.id,
                entries: decode_entries(&f.payload),
            },
            TREE_DONE => serde_json::from_slice(&f.payload)
                .map_or(bad, |done| Msg::TreeDone { id: f.id, done }),
            FS_EVENT => serde_json::from_slice(&f.payload)
                .map_or(bad, |event| Msg::FsEvent { id: f.id, event }),
            FILE_DATA => {
                decode_file_data(&f.payload).map_or(bad, |(truncated, total, d)| Msg::FileData {
                    id: f.id,
                    truncated,
                    total,
                    data: d.to_vec(),
                })
            }
            WRITE_OK => {
                serde_json::from_slice(&f.payload).map_or(bad, |ok| Msg::WriteOk { id: f.id, ok })
            }
            FS_RESULT => serde_json::from_slice(&f.payload)
                .map_or(bad, |res| Msg::FsResult { id: f.id, res }),
            HOOK_EVENT => serde_json::from_slice(&f.payload).map_or(bad, Msg::HookEvent),
            GIT_INFO => serde_json::from_slice(&f.payload)
                .map_or(bad, |info| Msg::GitInfo { id: f.id, info }),
            AGENTS_DATA => Msg::AgentsData {
                id: f.id,
                raw: f.payload.clone(),
            },
            USAGE_DATA => serde_json::from_slice(&f.payload).map_or(bad, |data| Msg::UsageData {
                id: f.id,
                data: Box::new(data),
            }),
            USAGE_PROGRESS => serde_json::from_slice(&f.payload)
                .map_or(bad, |p| Msg::UsageProgress { id: f.id, p }),
            TMUX_STATE => {
                serde_json::from_slice(&f.payload).map_or(bad, |st| Msg::TmuxState { id: f.id, st })
            }
            STAT_DATA => serde_json::from_slice(&f.payload)
                .map_or(bad, |data| Msg::StatData { id: f.id, data }),
            SEARCH_DATA => serde_json::from_slice(&f.payload)
                .map_or(bad, |data| Msg::SearchData { id: f.id, data }),
            GIT_SHOW_DATA => serde_json::from_slice(&f.payload)
                .map_or(bad, |data| Msg::GitShowData { id: f.id, data }),
            TRANSCRIPT_DATA => serde_json::from_slice(&f.payload)
                .map_or(bad, |data| Msg::TranscriptData { id: f.id, data }),
            CAPTURE_DATA => serde_json::from_slice(&f.payload)
                .map_or(bad, |data| Msg::CaptureData { id: f.id, data }),
            HELPER_BUILD_DATA => <[u8; 32]>::try_from(f.payload.as_slice())
                .map_or(bad, |sha256| Msg::HelperBuild { id: f.id, sha256 }),
            ERROR => serde_json::from_slice::<ErrorMsg>(&f.payload).map_or(bad, |e| Msg::Error {
                id: f.id,
                message: e.message,
                code: e.code,
            }),
            _ => bad,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_roundtrip() {
        let f = Frame::new(HELLO, 7, b"{\"a\":1}".to_vec());
        let b = f.encode();
        assert_eq!(b.len(), HEADER_LEN + 7);
        assert_eq!(&b[1..5], &7u32.to_le_bytes());
        assert_eq!(Frame::read_from(&mut &b[..]).unwrap(), Some(f));
    }
    #[test]
    fn eof_limpio_y_truncado() {
        assert_eq!(Frame::read_from(&mut &b""[..]).unwrap(), None);
        let mut b = Frame::new(1, 1, vec![1, 2, 3]).encode();
        b.pop();
        assert!(Frame::read_from(&mut &b[..]).is_err());
    }
    #[test]
    fn tipo_desconocido_se_descarta() {
        assert_eq!(
            Msg::from_frame(&Frame::new(0xEE, 1, vec![9])),
            Msg::Unknown { ty: 0xEE }
        );
        assert_eq!(
            Msg::from_frame(&Frame::new(HELLO_OK, 0, b"no json".to_vec())),
            Msg::Unknown { ty: HELLO_OK }
        );
    }
    #[test]
    fn usage_tramas_se_interpretan_y_toleran_campos_ausentes() {
        let d = UsageData {
            tasks: 2,
            buckets: vec![UsageBucket {
                h: 5,
                agent: "claude".into(),
                model: "m".into(),
                input: 1,
                ..Default::default()
            }],
            ..Default::default()
        };
        assert_eq!(
            Msg::from_frame(&Frame::json(USAGE_DATA, 3, &d)),
            Msg::UsageData {
                id: 3,
                data: Box::new(d)
            }
        );
        let p = UsageProgress {
            files_done: 1,
            files_total: 4,
            bytes_done: 10,
            bytes_total: 40,
        };
        assert_eq!(
            Msg::from_frame(&Frame::json(USAGE_PROGRESS, 3, &p)),
            Msg::UsageProgress { id: 3, p }
        );
        // un helper futuro puede omitir campos; uno antiguo ignora los desconocidos
        assert_eq!(
            serde_json::from_str::<UsageData>(r#"{"tasks":1,"nuevo":true}"#)
                .unwrap()
                .tasks,
            1
        );
        assert_eq!(
            serde_json::from_str::<UsageReq>("{}").unwrap(),
            UsageReq::default()
        );
    }
    #[test]
    fn diagnostico_176_huella_binaria_estricta() {
        let decode = |bytes| Msg::from_frame(&Frame::new(HELPER_BUILD_DATA, 7, bytes));
        assert_eq!(
            decode(vec![0x32; 32]),
            Msg::HelperBuild {
                id: 7,
                sha256: [0x32; 32]
            }
        );
        for n in [0, 31, 33] {
            assert_eq!(
                decode(vec![0; n]),
                Msg::Unknown {
                    ty: HELPER_BUILD_DATA
                }
            );
        }
        assert_eq!(PROTO_VERSION, 1);
    }

    #[test]
    fn hello_ok_se_interpreta() {
        let f = Frame::json(
            HELLO_OK,
            0,
            &HelloOk {
                proto: 1,
                helper_version: "0.1.0".into(),
                features: vec![],
            },
        );
        assert_eq!(
            Msg::from_frame(&f),
            Msg::HelloOk(HelloOk {
                proto: 1,
                helper_version: "0.1.0".into(),
                features: vec![]
            })
        );
    }
    #[test]
    fn entradas_roundtrip_y_utf8() {
        let mut b = Vec::new();
        push_entry(&mut b, 0, true, "src");
        push_entry(&mut b, 3, false, "ñandú.rs");
        let long = "é".repeat(40000); // 80000 B: se trunca en frontera de carácter
        push_entry(&mut b, 1, false, &long);
        let e = decode_entries(&b);
        assert_eq!(
            e[0],
            TreeEntry {
                is_dir: true,
                depth: 0,
                ignored: false,
                name: "src".into()
            }
        );
        assert_eq!(
            e[1],
            TreeEntry {
                is_dir: false,
                depth: 3,
                ignored: false,
                name: "ñandú.rs".into()
            }
        );
        assert_eq!(e[2].name.len(), 65534);
    }
    #[test]
    fn file_data_roundtrip() {
        let b = encode_file_data(true, 5_000_000, b"hola");
        assert_eq!(decode_file_data(&b), Some((true, 5_000_000, &b"hola"[..])));
        assert_eq!(decode_file_data(&b[..8]), None);
        let m = Msg::from_frame(&Frame::new(FILE_DATA, 3, b));
        assert_eq!(
            m,
            Msg::FileData {
                id: 3,
                truncated: true,
                total: 5_000_000,
                data: b"hola".to_vec()
            }
        );
    }
    #[test]
    fn write_file_roundtrip_y_truncados() {
        let req = WriteFileReq {
            path: "/tmp/a b".into(),
            expect_sha256: Some("ab".repeat(32)),
            create: true,
            eol_agnostic: true,
        };
        let b = encode_write_file(&req, b"hola\r\n\0");
        let (r, d) = decode_write_file(&b).unwrap();
        assert_eq!((r, d), (req, &b"hola\r\n\0"[..]));
        let r2 = WriteFileReq {
            path: "/x".into(),
            expect_sha256: None,
            create: false,
            eol_agnostic: true,
        };
        assert_eq!(
            decode_write_file(&encode_write_file(&r2, b"")).unwrap(),
            (r2, &b""[..])
        );
        // truncados / inválidos / longitud de cabecera absurda
        assert!(decode_write_file(&[1, 0]).is_err());
        assert!(decode_write_file(&b[..10]).is_err());
        assert!(decode_write_file(&[255, 255, 255, 255, 1]).is_err());
        assert!(decode_write_file(&[2, 0, 0, 0, b'{', b'x']).is_err());
        // los campos opcionales son aditivos: sin `create` ni `eol_agnostic` => false / true
        let h = br#"{"path":"a"}"#;
        let mut v = (h.len() as u32).to_le_bytes().to_vec();
        v.extend_from_slice(h);
        let (r3, d3) = decode_write_file(&v).unwrap();
        assert_eq!(
            (
                r3.path.as_str(),
                r3.create,
                r3.eol_agnostic,
                r3.expect_sha256,
                d3.len()
            ),
            ("a", false, true, None, 0)
        );
    }
    #[test]
    fn write_ok_se_interpreta() {
        let ok = WriteOk {
            size: 3,
            sha256: "00".repeat(32),
        };
        assert_eq!(
            Msg::from_frame(&Frame::json(WRITE_OK, 9, &ok)),
            Msg::WriteOk { id: 9, ok }
        );
        assert_eq!(
            Msg::from_frame(&Frame::new(WRITE_OK, 9, b"x".to_vec())),
            Msg::Unknown { ty: WRITE_OK }
        );
    }
    /// Tipos de trama reservados en architecture §4 (hooks, estado) que ninguna constante puede reutilizar.
    const RESERVADOS: [u8; 1] = [0x8A];
    #[test]
    fn tipos_de_trama_sin_duplicados_ni_reservados() {
        let t = [
            ("LIST_TREE", LIST_TREE),
            ("WATCH", WATCH),
            ("UNWATCH", UNWATCH),
            ("HELLO", HELLO),
            ("READ_FILE", READ_FILE),
            ("WRITE_FILE", WRITE_FILE),
            ("HOOK_DECISION", HOOK_DECISION),
            ("GIT_STATUS", GIT_STATUS),
            ("AGENTS_LIST", AGENTS_LIST),
            ("HOOK_EVENT", HOOK_EVENT),
            ("TREE_BATCH", TREE_BATCH),
            ("TREE_DONE", TREE_DONE),
            ("FS_EVENT", FS_EVENT),
            ("HELLO_OK", HELLO_OK),
            ("GIT_INFO", GIT_INFO),
            ("AGENTS_DATA", AGENTS_DATA),
            ("FILE_DATA", FILE_DATA),
            ("WRITE_OK", WRITE_OK),
            ("FS_OP", FS_OP),
            ("FS_CANCEL", FS_CANCEL),
            ("FS_RESULT", FS_RESULT),
            ("USAGE_REQ", USAGE_REQ),
            ("USAGE_CANCEL", USAGE_CANCEL),
            ("USAGE_DATA", USAGE_DATA),
            ("USAGE_PROGRESS", USAGE_PROGRESS),
            ("TMUX_REQ", TMUX_REQ),
            ("TMUX_STATE", TMUX_STATE),
            ("STAT_REQ", STAT_REQ),
            ("STAT_DATA", STAT_DATA),
            ("SEARCH_REQ", SEARCH_REQ),
            ("SEARCH_CANCEL", SEARCH_CANCEL),
            ("SEARCH_DATA", SEARCH_DATA),
            ("GIT_SHOW_REQ", GIT_SHOW_REQ),
            ("GIT_SHOW_DATA", GIT_SHOW_DATA),
            ("TRANSCRIPT_REQ", TRANSCRIPT_REQ),
            ("TRANSCRIPT_DATA", TRANSCRIPT_DATA),
            ("CAPTURE_REQ", CAPTURE_REQ),
            ("CAPTURE_DATA", CAPTURE_DATA),
            ("ERROR", ERROR),
        ];
        for (i, (n, v)) in t.iter().enumerate() {
            assert!(
                !RESERVADOS.contains(v),
                "{n}={v:#04x} reutiliza un tipo reservado (architecture §4)"
            );
            for (m, w) in &t[i + 1..] {
                assert_ne!(v, w, "{n} y {m} comparten tipo {v:#04x}");
            }
            // C->H < 0x80 <= H->C
            assert_eq!(
                *v >= 0x80,
                [
                    "HOOK_EVENT",
                    "TREE_BATCH",
                    "TREE_DONE",
                    "FS_EVENT",
                    "HELLO_OK",
                    "GIT_INFO",
                    "AGENTS_DATA",
                    "FILE_DATA",
                    "WRITE_OK",
                    "FS_RESULT",
                    "USAGE_DATA",
                    "USAGE_PROGRESS",
                    "TMUX_STATE",
                    "STAT_DATA",
                    "SEARCH_DATA",
                    "GIT_SHOW_DATA",
                    "TRANSCRIPT_DATA",
                    "CAPTURE_DATA",
                    "ERROR"
                ]
                .contains(n),
                "{n}: dirección incoherente"
            );
        }
    }
    /// Story 135 (S312): `SEARCH_*` ida y vuelta, JSON tolerante, aditivo (`PROTO_VERSION` intacto) y compatible con un `HelloOk` antiguo.
    #[test]
    fn search_roundtrip_y_aditivo() {
        let req = SearchReq {
            root: "/r".into(),
            pattern: "x".into(),
            include: vec!["*.rs".into()],
            ..Default::default()
        };
        let f = Frame::json(SEARCH_REQ, 7, &req);
        assert_eq!((f.ty, f.id), (SEARCH_REQ, 7));
        assert_eq!(
            serde_json::from_slice::<SearchReq>(&f.payload).unwrap(),
            req
        );
        let data = SearchData {
            hits: vec![SearchHit {
                path: "a.rs".into(),
                line: 3,
                col: 4,
                len: 1,
                text: "let x".into(),
            }],
            done: true,
            truncated: true,
            ..Default::default()
        };
        assert_eq!(
            Msg::from_frame(&Frame::json(SEARCH_DATA, 7, &data)),
            Msg::SearchData { id: 7, data }
        );
        // Campos desconocidos y ausentes: tolerados.
        let t: SearchData = serde_json::from_str(r#"{"done":true,"nuevo":1}"#).unwrap();
        assert!(t.done && t.hits.is_empty() && !t.truncated);
        assert_eq!(
            Msg::from_frame(&Frame::new(SEARCH_DATA, 7, b"x".to_vec())),
            Msg::Unknown { ty: SEARCH_DATA }
        );
        let viejo: HelloOk = serde_json::from_str(
            r#"{"proto":1,"helper_version":"0.9.0","features":["read_file","stat"]}"#,
        )
        .unwrap();
        assert!(!viejo.features.iter().any(|f| f == FEATURE_SEARCH));
        assert_eq!(
            (SEARCH_REQ, SEARCH_CANCEL, SEARCH_DATA, FEATURE_SEARCH),
            (0x14, 0x15, 0x94, "search")
        );
        assert_eq!(
            PROTO_VERSION, 1,
            "la feature search es aditiva: no sube PROTO_VERSION"
        );
    }
    /// Story 141 (S312): `GIT_SHOW_*` ida y vuelta, JSON tolerante, aditivo (`PROTO_VERSION` intacto) y `HelloOk` antiguo sin `git_show`.
    #[test]
    fn git_show_roundtrip_y_aditivo() {
        let req = GitShowReq {
            root: "/r".into(),
            path: "src/a.rs".into(),
        };
        let f = Frame::json(GIT_SHOW_REQ, 5, &req);
        assert_eq!((f.ty, f.id), (GIT_SHOW_REQ, 5));
        assert_eq!(
            serde_json::from_slice::<GitShowReq>(&f.payload).unwrap(),
            req
        );
        let data = GitShowData {
            found: true,
            text: "a\r\nb".into(),
            ..Default::default()
        };
        assert_eq!(
            Msg::from_frame(&Frame::json(GIT_SHOW_DATA, 5, &data)),
            Msg::GitShowData { id: 5, data }
        );
        let t: GitShowData = serde_json::from_str(r#"{"nuevo":1}"#).unwrap();
        assert!(!t.found && t.text.is_empty());
        assert_eq!(
            Msg::from_frame(&Frame::new(GIT_SHOW_DATA, 5, b"x".to_vec())),
            Msg::Unknown { ty: GIT_SHOW_DATA }
        );
        let viejo: HelloOk = serde_json::from_str(
            r#"{"proto":1,"helper_version":"0.9.0","features":["read_file","search"]}"#,
        )
        .unwrap();
        assert!(!viejo.features.iter().any(|f| f == FEATURE_GIT_SHOW));
        assert_eq!(
            (GIT_SHOW_REQ, GIT_SHOW_DATA, FEATURE_GIT_SHOW),
            (0x16, 0x96, "git_show")
        );
        assert_eq!(
            PROTO_VERSION, 1,
            "git_show es aditivo: no sube PROTO_VERSION"
        );
    }
    /// Story 149 (S325): `TRANSCRIPT_*` ida y vuelta, JSON tolerante, aditivo (`PROTO_VERSION` intacto) y `HelloOk` antiguo sin `transcripts`.
    /// Story 150 (S325/S334): `CAPTURE_*` ida y vuelta, aditivo, argv sin shell y validación.
    #[test]
    fn capture_roundtrip_y_aditivo() {
        let req = CaptureReq {
            socket: "agm".into(),
            session: "p-1".into(),
            query: "error".into(),
            case_sensitive: true,
        };
        let f = Frame::json(CAPTURE_REQ, 4, &req);
        assert_eq!((f.ty, f.id), (CAPTURE_REQ, 4));
        assert_eq!(
            serde_json::from_slice::<CaptureReq>(&f.payload).unwrap(),
            req
        );
        let data = CaptureData {
            lines: 10,
            history: 4,
            matches: vec![CaptureMatch {
                line: 1,
                col: 2,
                len: 3,
            }],
            truncated: false,
        };
        assert_eq!(
            Msg::from_frame(&Frame::json(CAPTURE_DATA, 4, &data)),
            Msg::CaptureData { id: 4, data }
        );
        let t: CaptureData = serde_json::from_str(r#"{"nuevo":1}"#).unwrap();
        assert_eq!(t, CaptureData::default());
        let viejo: HelloOk = serde_json::from_str(
            r#"{"proto":1,"helper_version":"0.9.0","features":["transcripts"]}"#,
        )
        .unwrap();
        assert!(!viejo.features.iter().any(|f| f == FEATURE_CAPTURE));
        assert_eq!(
            (CAPTURE_REQ, CAPTURE_DATA, FEATURE_CAPTURE),
            (0x18, 0x98, "capture")
        );
        assert_eq!(
            PROTO_VERSION, 1,
            "capture es aditiva: no sube PROTO_VERSION"
        );
        let a = capture_args("agm", "p-1").unwrap();
        assert_eq!(a[..3], ["-L", "agm", "capture-pane"]);
        assert_eq!(a.last().unwrap(), "=p-1:");
        assert!(a.contains(&"-50000".to_string()));
        for (s, n) in [
            ("a;b", "x"),
            ("ok", "$(id)"),
            ("", "x"),
            ("ok", "a:b"),
            ("ok", "-t"),
        ] {
            // "-t" es un nombre válido pero va precedido de `=` y `-t`: nunca como argumento suelto.
            if n == "-t" {
                assert!(capture_args(s, n).unwrap().contains(&"=-t:".to_string()));
            } else {
                assert!(capture_args(s, n).is_none(), "{s:?} {n:?}");
                assert!(capture_history_args(s, n).is_none());
            }
        }
        assert!(valid_capture_query("a b"));
        assert!(!valid_capture_query(""));
        assert!(!valid_capture_query("a\nb"));
        assert!(!valid_capture_query("a\0b"));
        assert!(!valid_capture_query(&"x".repeat(257)));
    }
    #[test]
    fn transcript_roundtrip_y_aditivo() {
        let req = TranscriptReq {
            op: TRANSCRIPT_OP_CTX.into(),
            paths: vec!["/h/.claude/projects/p/a.jsonl".into()],
            ..Default::default()
        };
        let f = Frame::json(TRANSCRIPT_REQ, 9, &req);
        assert_eq!((f.ty, f.id), (TRANSCRIPT_REQ, 9));
        assert_eq!(
            serde_json::from_slice::<TranscriptReq>(&f.payload).unwrap(),
            req
        );
        let data = TranscriptData {
            op: "ctx".into(),
            ctx: vec![TranscriptCtx {
                path: "x".into(),
                tokens: Some(10),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert_eq!(
            Msg::from_frame(&Frame::json(TRANSCRIPT_DATA, 9, &data)),
            Msg::TranscriptData { id: 9, data }
        );
        let t: TranscriptData = serde_json::from_str(r#"{"nuevo":1}"#).unwrap();
        assert!(t.ctx.is_empty() && t.sessions.is_empty() && !t.truncated);
        assert_eq!(
            Msg::from_frame(&Frame::new(TRANSCRIPT_DATA, 9, b"x".to_vec())),
            Msg::Unknown {
                ty: TRANSCRIPT_DATA
            }
        );
        let viejo: HelloOk = serde_json::from_str(
            r#"{"proto":1,"helper_version":"0.9.0","features":["read_file","git_show"]}"#,
        )
        .unwrap();
        assert!(!viejo.features.iter().any(|f| f == FEATURE_TRANSCRIPTS));
        assert_eq!(
            (TRANSCRIPT_REQ, TRANSCRIPT_DATA, FEATURE_TRANSCRIPTS),
            (0x17, 0x97, "transcripts")
        );
        assert_eq!(
            PROTO_VERSION, 1,
            "transcripts es aditiva: no sube PROTO_VERSION"
        );
    }
    #[test]
    fn fsops_roundtrip_y_defaults() {
        let req: FsOpReq =
            serde_json::from_str(r#"{"op":"move","src":["/a/b"],"dst":"/a/c","root":"/a"}"#)
                .unwrap();
        assert_eq!(req.conflict, FsConflict::Fail);
        assert!(req.allow_src.is_empty());
        let r = FsResult {
            done: true,
            progress: Some(FsProgress {
                n: 1,
                total: 2,
                bytes: 3,
            }),
            items: vec![FsItem {
                src: "a".into(),
                dst: "b".into(),
            }],
            error: Some(FsError {
                code: FS_CONFLICT.into(),
                message: "x".into(),
                conflicts: vec!["y".into()],
            }),
            skipped: vec![],
            failures: vec![],
        };
        let f = Frame::json(FS_RESULT, 9, &r);
        assert_eq!(Msg::from_frame(&f), Msg::FsResult { id: 9, res: r });
        // campos futuros desconocidos se toleran
        let r: FsResult = serde_json::from_str(r#"{"done":false,"futuro":1}"#).unwrap();
        assert!(!r.done && r.items.is_empty());
    }
    #[test]
    fn hook_event_roundtrip_con_campos_desconocidos() {
        let raw = serde_json::json!({"session_id":"s","cwd":"/x","campo_nuevo":{"a":[1,2]},"hook_event_name":"Stop"});
        let ev = HookEvent {
            codex_pid: None,
            seq: 7,
            event: "Stop".into(),
            session_id: "s".into(),
            cwd: "/x".into(),
            transcript: None,
            agent: None,
            raw: raw.clone(),
        };
        let f = Frame::json(HOOK_EVENT, 0, &ev);
        assert_eq!(f.ty, 0x88);
        assert_eq!(Msg::from_frame(&f), Msg::HookEvent(ev));
        // un HookEvent con agent explícito (Antigravity) hace roundtrip
        let ev_agy = HookEvent {
            codex_pid: None,
            seq: 8,
            event: "Stop".into(),
            session_id: "conv-1".into(),
            cwd: "/p".into(),
            transcript: Some("/t.jsonl".into()),
            agent: Some("antigravity".into()),
            raw: raw.clone(),
        };
        let f_agy = Frame::json(HOOK_EVENT, 0, &ev_agy);
        assert_eq!(Msg::from_frame(&f_agy), Msg::HookEvent(ev_agy));
        // un HookEvent con campos extra de un helper futuro sigue interpretándose
        let f = Frame::new(
            HOOK_EVENT,
            0,
            br#"{"seq":1,"event":"X","raw":{},"futuro":true}"#.to_vec(),
        );
        assert!(
            matches!(Msg::from_frame(&f), Msg::HookEvent(e) if e.seq == 1 && e.cwd.is_empty() && e.agent.is_none() && e.codex_pid.is_none())
        );
    }

    #[test]
    fn codex_pid_solo_en_la_cabecera_del_helper_nuevo() {
        let old = br#"{"seq":1,"event":"notify","agent":"codex","raw":{"codex_pid":12,"pid":34}}"#;
        let mut event: HookEvent = serde_json::from_slice(old).unwrap();
        assert_eq!(event.codex_pid, None);
        assert!(serde_json::to_value(&event)
            .unwrap()
            .get("codex_pid")
            .is_none());
        event.codex_pid = Some(56);
        let frame = Frame::json(HOOK_EVENT, 0, &event);
        assert_eq!(Msg::from_frame(&frame), Msg::HookEvent(event));
    }
    #[test]
    fn hook_decision_roundtrip_y_salida() {
        assert_eq!(HOOK_DECISION, 0x09);
        let d = HookDecision {
            seq: 3,
            decision: Decision::Deny,
            reason: Some("no".into()),
        };
        let f = Frame::json(HOOK_DECISION, 0, &d);
        assert_eq!(
            serde_json::from_slice::<HookDecision>(&f.payload).unwrap(),
            d
        );
        let sin_reason: HookDecision =
            serde_json::from_str(r#"{"seq":1,"decision":"allow"}"#).unwrap();
        assert_eq!(sin_reason.reason, None);
        let o: serde_json::Value =
            serde_json::from_str(&permission_output(&sin_reason).unwrap()).unwrap();
        assert_eq!(o["hookSpecificOutput"]["decision"]["behavior"], "allow");
        assert!(permission_output(&HookDecision {
            seq: 1,
            decision: Decision::Ask,
            reason: None
        })
        .is_none());
    }
    #[test]
    fn correlacion_sin_tool_use_id() {
        let a = serde_json::json!({"session_id":"s","tool_name":"Bash","tool_input":{"command":"ls"},"hook_event_name":"PermissionRequest"});
        let b = serde_json::json!({"session_id":"s","tool_name":"Bash","tool_input":{"command":"ls"},"tool_use_id":"t1","hook_event_name":"PostToolUse"});
        let c =
            serde_json::json!({"session_id":"s","tool_name":"Bash","tool_input":{"command":"pwd"}});
        assert_eq!(correlation_key(&a), correlation_key(&b));
        assert_ne!(correlation_key(&a), correlation_key(&c));
        assert_eq!(
            correlation_key(&serde_json::json!({"session_id":"s"})),
            None
        );
    }
    /// Story 71: `TMUX_REQ`/`TMUX_STATE` hacen ida y vuelta; el JSON es plano (`op` como etiqueta) y tolera campos nuevos.
    #[test]
    fn tmux_tramas_ida_y_vuelta() {
        for op in [
            TmuxOp::Query,
            TmuxOp::Enter,
            TmuxOp::Goto { n: 42 },
            TmuxOp::Cancel,
            TmuxOp::Cwd,
            TmuxOp::PasteContext,
        ] {
            let req = TmuxReq {
                socket: "agm".into(),
                session: "p3-1".into(),
                op,
            };
            let f = Frame::json(TMUX_REQ, 9, &req);
            let back = Frame::read_from(&mut &f.encode()[..]).unwrap().unwrap();
            assert_eq!((back.ty, back.id), (TMUX_REQ, 9));
            assert_eq!(
                serde_json::from_slice::<TmuxReq>(&back.payload).unwrap(),
                req
            );
        }
        assert_eq!(
            serde_json::to_string(&TmuxReq {
                socket: "s".into(),
                session: "a".into(),
                op: TmuxOp::Goto { n: 3 }
            })
            .unwrap(),
            r#"{"socket":"s","session":"a","op":"goto","n":3}"#
        );
        let st = TmuxState {
            out: "1 %3 120 7 0 40\n".into(),
        };
        assert_eq!(
            Msg::from_frame(&Frame::json(TMUX_STATE, 4, &st)),
            Msg::TmuxState { id: 4, st }
        );
        assert_eq!(
            serde_json::from_str::<TmuxState>(r#"{"nuevo":1}"#).unwrap(),
            TmuxState::default()
        );
        assert_eq!(
            Msg::from_frame(&Frame::new(TMUX_STATE, 4, b"x".to_vec())),
            Msg::Unknown { ty: TMUX_STATE }
        );
        // op desconocida (cliente futuro): no se interpreta (el helper responde ERROR)
        assert!(
            serde_json::from_str::<TmuxReq>(r#"{"socket":"s","session":"a","op":"borrar"}"#)
                .is_err()
        );
        assert_eq!(
            PROTO_VERSION, 1,
            "la feature tmux es aditiva: no sube PROTO_VERSION"
        );
    }
    /// Story 81 (S193): `TmuxOp::Cwd` es aditivo: JSON plano, un helper anterior lo rechaza como JSON inválido (`ERROR invalid`).
    #[test]
    fn tmux_cwd_aditivo_y_args() {
        let req = TmuxReq {
            socket: "s".into(),
            session: "a".into(),
            op: TmuxOp::Cwd,
        };
        assert_eq!(
            serde_json::to_string(&req).unwrap(),
            r#"{"socket":"s","session":"a","op":"cwd"}"#
        );
        assert_eq!(
            tmux_scroll_args("agm", "p3-1", TmuxOp::Cwd).unwrap(),
            [
                "-L",
                "agm",
                "display-message",
                "-p",
                "-t",
                "=p3-1:",
                "#{pane_current_path}"
            ]
        );
        assert!(
            tmux_scroll_args("a b", "x", TmuxOp::Cwd).is_none()
                && tmux_scroll_args("x", "a;b", TmuxOp::Cwd).is_none()
        );
        // un cliente antiguo (sin `cwd` en su enum) rechazaría la etiqueta como `op` desconocida: lo emula la de arriba
        assert_eq!(
            parse_tmux_cwd("/home/u/p\t/home/u\n"),
            Some(("/home/u/p".into(), "/home/u".into()))
        );
        assert_eq!(
            parse_tmux_cwd("/home/u/p\n"),
            Some(("/home/u/p".into(), String::new()))
        );
        assert_eq!(
            parse_tmux_cwd("/a\tb\t/home/u"),
            Some(("/a\tb".into(), "/home/u".into()))
        );
        for bad in ["", "\n", "rel/ruta\t/home/u", "\t/home/u"] {
            assert_eq!(parse_tmux_cwd(bad), None, "{bad:?}");
        }
    }
    /// Story 81 (S192): `STAT_REQ`/`STAT_DATA` ida y vuelta, JSON tolerante, aditivo (`PROTO_VERSION` intacto) y compatible
    /// con un `HelloOk` anterior (sin `stat`) y con campos futuros.
    #[test]
    fn stat_tramas_ida_y_vuelta_y_compat() {
        let req = StatReq {
            paths: vec!["/a".into(), "/b/c".into()],
        };
        let f = Frame::json(STAT_REQ, 5, &req);
        let back = Frame::read_from(&mut &f.encode()[..]).unwrap().unwrap();
        assert_eq!((back.ty, back.id), (STAT_REQ, 5));
        assert_eq!(
            serde_json::from_slice::<StatReq>(&back.payload).unwrap(),
            req
        );
        let data = StatData {
            items: vec![
                StatItem {
                    k: STAT_FILE,
                    size: 7,
                },
                StatItem {
                    k: STAT_NONE,
                    size: 0,
                },
                StatItem {
                    k: STAT_DIR,
                    size: 4096,
                },
            ],
        };
        assert_eq!(
            Msg::from_frame(&Frame::json(STAT_DATA, 5, &data)),
            Msg::StatData {
                id: 5,
                data: data.clone()
            }
        );
        assert_eq!(
            serde_json::to_string(&data.items[0]).unwrap(),
            r#"{"k":1,"size":7}"#
        );
        assert_eq!(
            serde_json::from_str::<StatData>(r#"{"items":[{"k":2,"nuevo":1}],"x":1}"#)
                .unwrap()
                .items,
            [StatItem {
                k: STAT_DIR,
                size: 0
            }]
        );
        assert_eq!(
            Msg::from_frame(&Frame::new(STAT_DATA, 5, b"x".to_vec())),
            Msg::Unknown { ty: STAT_DATA }
        );
        let viejo: HelloOk = serde_json::from_str(
            r#"{"proto":1,"helper_version":"0.8.0","features":["read_file","tmux"]}"#,
        )
        .unwrap();
        assert!(!viejo.features.iter().any(|f| f == FEATURE_STAT));
        assert_eq!((STAT_REQ, STAT_DATA, FEATURE_STAT), (0x13, 0x93, "stat"));
        assert_eq!(
            PROTO_VERSION, 1,
            "la feature stat es aditiva: no sube PROTO_VERSION"
        );
    }
    /// Story 71 (R36): socket y sesión validados; argv separados; cada orden acaba con la consulta del estado.
    #[test]
    fn tmux_args_validados_y_sin_shell() {
        let f = TMUX_SCROLL_FORMAT;
        assert_eq!(
            tmux_scroll_args("agm", "p3-1", TmuxOp::PasteContext).unwrap(),
            [
                "-L",
                "agm",
                "display-message",
                "-p",
                "-t",
                "=p3-1:",
                "#{alternate_on}\t#{pane_current_command}"
            ]
        );
        assert!(tmux_scroll_args("agm", "a;b", TmuxOp::PasteContext).is_none());
        assert_eq!(
            tmux_scroll_args("agm", "p3-1", TmuxOp::Query).unwrap(),
            ["-L", "agm", "display-message", "-p", "-t", "=p3-1:", f]
        );
        assert_eq!(
            tmux_scroll_args("agm", "a", TmuxOp::Enter).unwrap(),
            [
                "-L",
                "agm",
                "copy-mode",
                "-e",
                "-t",
                "=a:",
                ";",
                "display-message",
                "-p",
                "-t",
                "=a:",
                f
            ]
        );
        assert_eq!(
            tmux_scroll_args("agm", "a", TmuxOp::Goto { n: 17 }).unwrap(),
            [
                "-L",
                "agm",
                "copy-mode",
                "-e",
                "-t",
                "=a:",
                ";",
                "send-keys",
                "-X",
                "-t",
                "=a:",
                "goto-line",
                "17",
                ";",
                "display-message",
                "-p",
                "-t",
                "=a:",
                f
            ]
        );
        assert_eq!(
            tmux_scroll_args("agm", "a", TmuxOp::Cancel).unwrap(),
            [
                "-L",
                "agm",
                "copy-mode",
                "-t",
                "=a:",
                ";",
                "send-keys",
                "-X",
                "-t",
                "=a:",
                "cancel",
                ";",
                "display-message",
                "-p",
                "-t",
                "=a:",
                f
            ]
        );
        for bad in [
            "", "a b", "a;b", "a:b", "a.b", "$(id)", "#(id)", "a\n", "ñ", "a\0", "%1", "=a",
        ] {
            assert!(
                tmux_scroll_args(bad, "ok", TmuxOp::Query).is_none()
                    && tmux_scroll_args("ok", bad, TmuxOp::Query).is_none(),
                "{bad:?}"
            );
        }
        assert!(valid_tmux_name("-") && valid_tmux_name("p_agf-Q_9"));
    }
    #[test]
    fn hello_ok_antiguo_sin_features() {
        let ok: HelloOk =
            serde_json::from_str("{\"proto\":1,\"helper_version\":\"0.1.0\"}").unwrap();
        assert!(ok.features.is_empty());
    }
    #[test]
    fn list_req_defaults() {
        let r: ListTreeReq = serde_json::from_str("{\"path\":\"/x\"}").unwrap();
        assert!(r.hidden);
        assert_eq!(r.batch, 4000);
        assert_eq!(r.max_depth, None);
    }
    /// Story 88 (FR-72): `max_depth` y la feature `tree_depth` son aditivos; `PROTO_VERSION` no sube.
    #[test]
    fn tree_depth_es_aditivo() {
        // sin el campo: se omite al serializar (un helper antiguo recibe exactamente el JSON de siempre)
        let sin = ListTreeReq {
            path: "/x".into(),
            hidden: true,
            batch: 4000,
            max_depth: None,
            show_ignored: None,
        };
        let j = serde_json::to_string(&sin).unwrap();
        assert!(!j.contains("max_depth"), "{j}");
        assert_eq!(serde_json::from_str::<ListTreeReq>(&j).unwrap(), sin);
        let con = ListTreeReq {
            max_depth: Some(1),
            ..sin
        };
        let j = serde_json::to_string(&con).unwrap();
        assert!(j.contains("\"max_depth\":1"), "{j}");
        assert_eq!(
            serde_json::from_str::<ListTreeReq>(&j).unwrap().max_depth,
            Some(1)
        );
        // un helper antiguo ignora el campo desconocido (el struct no usa deny_unknown_fields)
        let r: ListTreeReq =
            serde_json::from_str(r#"{"path":"/x","max_depth":2,"otro":true}"#).unwrap();
        assert_eq!(r.max_depth, Some(2));
        let viejo: HelloOk = serde_json::from_str(
            r#"{"proto":1,"helper_version":"0.9.0","features":["read_file","stat"]}"#,
        )
        .unwrap();
        assert!(!viejo.features.iter().any(|f| f == FEATURE_TREE_DEPTH));
        assert_eq!(FEATURE_TREE_DEPTH, "tree_depth");
        assert_eq!(
            PROTO_VERSION, 1,
            "tree_depth es aditiva: no sube PROTO_VERSION"
        );
    }
    /// Story 113 (FR-89 a): `show_ignored`, el bit 1 de las entradas y la feature `tree_ignored` son aditivos.
    #[test]
    fn tree_ignored_es_aditivo() {
        assert_eq!(FEATURE_TREE_IGNORED, "tree_ignored");
        assert_eq!(
            PROTO_VERSION, 1,
            "tree_ignored es aditiva: no sube PROTO_VERSION"
        );
        // sin pedirlo, el JSON de ListTree/Watch es exactamente el de siempre (un helper antiguo no ve nada nuevo)
        let sin = ListTreeReq {
            path: "/x".into(),
            hidden: true,
            batch: 4000,
            max_depth: None,
            show_ignored: None,
        };
        let j = serde_json::to_string(&sin).unwrap();
        assert!(!j.contains("show_ignored"), "{j}");
        let w = serde_json::to_string(&WatchReq {
            path: "/x".into(),
            show_ignored: None,
        })
        .unwrap();
        assert_eq!(w, r#"{"path":"/x"}"#);
        // un helper nuevo acepta los JSON antiguos (defecto = no mostrar) y un antiguo ignora el campo desconocido
        let r: ListTreeReq = serde_json::from_str(r#"{"path":"/x"}"#).unwrap();
        assert_eq!(r.show_ignored, None);
        let r: WatchReq = serde_json::from_str(r#"{"path":"/x"}"#).unwrap();
        assert_eq!(r.show_ignored, None);
        let con = ListTreeReq {
            show_ignored: Some(true),
            ..sin
        };
        let j = serde_json::to_string(&con).unwrap();
        assert!(j.contains("\"show_ignored\":true"), "{j}");
        assert_eq!(serde_json::from_str::<ListTreeReq>(&j).unwrap(), con);
        let viejo: HelloOk = serde_json::from_str(
            r#"{"proto":1,"helper_version":"0.9.0","features":["tree_depth"]}"#,
        )
        .unwrap();
        assert!(!viejo.features.iter().any(|f| f == FEATURE_TREE_IGNORED));
    }
    /// Story 113: bit 1 = ignorado; el bit 0 sigue siendo `dir` (un decodificador antiguo solo lee el bit 0) y
    /// `push_entry` (sin marca) produce los mismos bytes de siempre.
    #[test]
    fn entradas_ignoradas_bit_1() {
        let mut a = Vec::new();
        push_entry(&mut a, 2, true, "x");
        assert_eq!(a[0], 0b01);
        let mut b = Vec::new();
        push_entry_ign(&mut b, 2, true, false, "x");
        assert_eq!(a, b, "sin marca: idéntico al formato de siempre");
        let mut v = Vec::new();
        push_entry_ign(&mut v, 0, true, true, "target");
        push_entry_ign(&mut v, 1, false, true, "captura-1.png");
        push_entry_ign(&mut v, 1, false, false, "a.rs");
        assert_eq!([v[0], v[11]], [0b11, 0b10]);
        let e = decode_entries(&v);
        assert_eq!(
            e.iter().map(|e| (e.is_dir, e.ignored)).collect::<Vec<_>>(),
            [(true, true), (false, true), (false, false)]
        );
        // un decodificador de v1.6 (solo bit 0) sigue viendo bien dir/no dir
        assert_eq!(v[11] & 1, 0);
    }
    /// Story 27: números de trama de git/agentes fijados por la arquitectura §4 y roundtrip de cada tipo nuevo.
    #[test]
    fn git_y_agentes_roundtrip() {
        assert_eq!(
            (GIT_STATUS, AGENTS_LIST, GIT_INFO, AGENTS_DATA),
            (0x0C, 0x0D, 0x8C, 0x8D)
        );
        let req = GitStatusReq {
            root: "/tmp/a b;$x\nz".into(),
        };
        let f = Frame::json(GIT_STATUS, 4, &req);
        assert_eq!(
            serde_json::from_slice::<GitStatusReq>(&f.payload).unwrap(),
            req
        );
        let info = GitInfo {
            branch: "main".into(),
            upstream: Some("origin/main".into()),
            ahead: 2,
            behind: 1,
            staged: 1,
            modified: 2,
            untracked: 3,
            conflicted: 0,
            files: vec![GitFile {
                p: "a b.rs".into(),
                x: "M".into(),
                y: ".".into(),
            }],
            truncated: true,
            total: 6,
            ignored_dirs: vec!["target/".into(), "x.log".into()],
        };
        let f = Frame::json(GIT_INFO, 4, &info);
        assert_eq!(Msg::from_frame(&f), Msg::GitInfo { id: 4, info });
        // tolerante: un GitInfo mínimo o con campos de un helper futuro sigue interpretándose
        let f = Frame::new(GIT_INFO, 5, br#"{"branch":"x","futuro":1}"#.to_vec());
        assert!(
            matches!(Msg::from_frame(&f), Msg::GitInfo { info, .. } if info.branch == "x" && info.files.is_empty() && info.ignored_dirs.is_empty())
        );
        let f = Frame::new(AGENTS_DATA, 6, b"[]".to_vec());
        assert_eq!(
            Msg::from_frame(&f),
            Msg::AgentsData {
                id: 6,
                raw: b"[]".to_vec()
            }
        );
        assert_eq!(
            Frame::new(AGENTS_LIST, 6, vec![]).encode().len(),
            HEADER_LEN
        );
        let f = Frame::json(
            ERROR,
            7,
            &ErrorMsg {
                message: "no".into(),
                code: Some(CODE_NOREPO.into()),
            },
        );
        assert_eq!(
            Msg::from_frame(&f),
            Msg::Error {
                id: 7,
                message: "no".into(),
                code: Some("norepo".into())
            }
        );
        let f = Frame::new(ERROR, 8, br#"{"message":"viejo"}"#.to_vec());
        assert_eq!(
            Msg::from_frame(&f),
            Msg::Error {
                id: 8,
                message: "viejo".into(),
                code: None
            }
        );
    }
}
