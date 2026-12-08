//! Cola de prompts por sesión y planificación de envío múltiple (story 164, architecture §18.2, FR-107, S329/S330).
//! Núcleo puro sin UI ni gpui.
//!
//! - Elegibilidad (S329): una sesión puede recibir un prompt inmediato SOLO cuando está en `SessionState::Done` y sin
//!   `pending` (en `WaitingInput` o `WaitingPermission` respondería al diálogo del TUI). Tanto el envío múltiple como
//!   la cola entregan el prompt con Intro ([`send_bytes`]).
//! - Despacho (S330, R105): como máximo un despacho por transición a `Done`; la sesión queda «en vuelo» (`in_flight`)
//!   hasta observar `SessionState::Working` (evita doble despacho ante hooks duplicados o fuera de orden).
//! - Persistencia (`<state_dir>/queues.json`, patrón `LibraryStore`): escritura atómica (`write_atomic`), ≤ 20 prompts
//!   de ≤ 8 KiB por sesión, clave `session_id` (válida para cualquier `AgentId`: Claude, Antigravity…). Al cargar tras
//!   un reinicio, todas las colas arrancan **en pausa**. Archivo corrupto ⇒ `.bad` + colas vacías con aviso, sin pánico.
use crate::diag::LockOk;
use crate::panel::{SessionState, SessionView, Snapshot};
use crate::state::{free_bad_path_for, write_atomic};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// Versión del esquema de `queues.json`.
pub const QUEUES_VERSION: u32 = 1;
pub const FILE: &str = "queues.json";
/// Tope de prompts en cola por sesión (S330).
pub const MAX_ITEMS_PER_SESSION: usize = 20;
/// Tamaño máximo de un prompt, en bytes (S330: 8 KiB).
pub const MAX_PROMPT_BYTES: usize = 8 * 1024;
/// Tope defensivo de sesiones persistidas.
pub const MAX_SESSIONS: usize = 500;
/// Longitud máxima del `session_id`.
const MAX_SESSION_ID: usize = 256;
/// Tamaño máximo de `queues.json` que se lee en memoria: más grande = ilegible (`.bad`).
pub const MAX_FILE: u64 = 8 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    #[serde(default)]
    pub id: u64,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionQueue {
    pub items: VecDeque<Item>,
    pub paused: bool,
    pub in_flight: bool,
}

impl SessionQueue {
    pub fn len(&self) -> usize {
        self.items.len()
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dispatch {
    pub session_id: String,
    pub item: Item,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseAction {
    Discard,
    Keep,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueError {
    BadSession,
    Empty,
    TooLong,
    BadText,
    Full,
    TooManySessions,
    NotFound,
    BadIndex,
    ReadOnly,
}

pub fn error_msg(e: &QueueError) -> &'static str {
    match e {
        QueueError::BadSession => "Sesión no válida",
        QueueError::Empty => "El prompt está vacío",
        QueueError::TooLong => "El prompt supera los 8 KiB permitidos",
        QueueError::BadText => {
            "Texto no válido (controles no permitidos salvo saltos de línea y tabuladores)"
        }
        QueueError::Full => "La cola de esta sesión alcanzó el máximo de 20 prompts",
        QueueError::TooManySessions => "Demasiadas colas guardadas",
        QueueError::NotFound => "El elemento no existe en la cola",
        QueueError::BadIndex => "Posición fuera de rango",
        QueueError::ReadOnly => "queues.json es de una versión más nueva: solo lectura",
    }
}

/// S329: elegible para envío inmediato = `Done` sin `pending`.
pub fn is_eligible(state: SessionState, has_pending: bool) -> bool {
    state == SessionState::Done && !has_pending
}

/// Equivalente sobre una [`SessionView`] (independiente de `agent`).
pub fn view_eligible(view: &SessionView) -> bool {
    is_eligible(view.state, view.pending.is_some())
}

fn valid_session_id(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= MAX_SESSION_ID && !id.chars().any(char::is_control)
}

/// Valida el texto de un prompt: no vacío, ≤ 8 KiB, sin controles salvo `\n`, `\r`, `\t`.
pub fn validate_text(text: &str) -> Result<String, QueueError> {
    if text.trim().is_empty() {
        return Err(QueueError::Empty);
    }
    if text.len() > MAX_PROMPT_BYTES {
        return Err(QueueError::TooLong);
    }
    if text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err(QueueError::BadText);
    }
    Ok(text.to_string())
}

/// Bytes listos para escribir en la PTY con Intro (`\r`, S329).
/// Sanea secuencias CSI/controles igual que `promptins`, quita saltos finales para no duplicar Intro, respeta el
/// límite de 8 KiB y envuelve en bracketed paste cuando `bracketed` está activo (cerrando `ESC[201~` antes de `\r`).
pub fn send_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let clean = crate::promptins::sanitize(text);
    let mut trimmed = clean.trim_end_matches(['\n', '\r']);
    if trimmed.len() > MAX_PROMPT_BYTES {
        let mut end = MAX_PROMPT_BYTES;
        while !trimmed.is_char_boundary(end) {
            end -= 1;
        }
        trimmed = trimmed[..end].trim_end_matches(['\n', '\r']);
    }
    if trimmed.trim().is_empty() {
        return Vec::new();
    }
    let mut bytes = crate::termpaste::text_bytes(trimmed, bracketed);
    bytes.push(b'\r');
    bytes
}

// --- Planificación de envío múltiple (FR-107, AC1/AC2) ------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionStatus<'a> {
    pub session_id: &'a str,
    pub state: SessionState,
    pub has_pending: bool,
}

impl<'a> SessionStatus<'a> {
    pub fn new(session_id: &'a str, state: SessionState, has_pending: bool) -> Self {
        Self {
            session_id,
            state,
            has_pending,
        }
    }

    pub fn from_view(v: &'a SessionView) -> Self {
        Self {
            session_id: &v.session_id,
            state: v.state,
            has_pending: v.pending.is_some(),
        }
    }
}

impl<'a> From<&'a SessionView> for SessionStatus<'a> {
    fn from(v: &'a SessionView) -> Self {
        Self::from_view(v)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipReason {
    NotFound,
    Ended,
    Error,
    Unknown,
    HasPending,
    HooksDisabled,
    QueueFull,
}

impl SkipReason {
    pub fn label(self) -> &'static str {
        match self {
            SkipReason::NotFound => "sesión no disponible",
            SkipReason::Ended => "sesión cerrada",
            SkipReason::Error => "sesión en error",
            SkipReason::Unknown => "estado desconocido",
            SkipReason::HasPending => "tiene un permiso pendiente",
            SkipReason::HooksDisabled => "cola deshabilitada sin hooks",
            SkipReason::QueueFull => "cola llena (máximo 20)",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    pub session_id: String,
    pub reason: SkipReason,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SendPlan {
    pub now: Vec<String>,
    pub queued: Vec<String>,
    pub skipped: Vec<Skipped>,
}

/// Clasifica las sesiones seleccionadas en entrega inmediata (`now`), en cola (`queued`) u omitidas (`skipped`).
/// Solo `Done` sin `pending` entra en `now`; `Working`/`WaitingPermission`/`WaitingInput` quedan en `queued` si
/// `hooks_ok` es `true` (si es `false`, pasan a `skipped` con `HooksDisabled`). Deduplica `selected` conservando el orden.
pub fn plan_send<'a, I>(selected: &[&str], states: I, hooks_ok: bool) -> SendPlan
where
    I: IntoIterator<Item = SessionStatus<'a>>,
{
    plan_send_inner(selected, states, hooks_ok, None)
}

/// Igual que [`plan_send`] pero leyendo las sesiones directamente de un [`Snapshot`].
pub fn plan_send_snapshot(selected: &[&str], snap: &Snapshot, hooks_ok: bool) -> SendPlan {
    let all = snap
        .projects
        .iter()
        .flat_map(|p| p.sessions.iter())
        .chain(snap.external.iter())
        .map(SessionStatus::from_view);
    plan_send(selected, all, hooks_ok)
}

fn plan_send_inner<'a, I>(
    selected: &[&str],
    states: I,
    hooks_ok: bool,
    book: Option<&QueueBook>,
) -> SendPlan
where
    I: IntoIterator<Item = SessionStatus<'a>>,
{
    let map: HashMap<&str, SessionStatus<'a>> =
        states.into_iter().map(|s| (s.session_id, s)).collect();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut plan = SendPlan::default();

    for &raw_id in selected {
        if !seen.insert(raw_id) {
            continue;
        }
        let Some(st) = map.get(raw_id) else {
            plan.skipped.push(Skipped {
                session_id: raw_id.to_string(),
                reason: SkipReason::NotFound,
            });
            continue;
        };
        let push_queued = |plan: &mut SendPlan| {
            if !hooks_ok {
                plan.skipped.push(Skipped {
                    session_id: raw_id.to_string(),
                    reason: SkipReason::HooksDisabled,
                });
            } else if book.is_some_and(|b| b.queue_len(raw_id) >= MAX_ITEMS_PER_SESSION) {
                plan.skipped.push(Skipped {
                    session_id: raw_id.to_string(),
                    reason: SkipReason::QueueFull,
                });
            } else {
                plan.queued.push(raw_id.to_string());
            }
        };
        match st.state {
            SessionState::Done if st.has_pending => {
                plan.skipped.push(Skipped {
                    session_id: raw_id.to_string(),
                    reason: SkipReason::HasPending,
                });
            }
            SessionState::Done => {
                let busy_in_book =
                    book.is_some_and(|b| b.is_in_flight(raw_id) || b.queue_len(raw_id) > 0);
                if busy_in_book {
                    push_queued(&mut plan);
                } else {
                    plan.now.push(raw_id.to_string());
                }
            }
            SessionState::Working
            | SessionState::WaitingPermission
            | SessionState::WaitingInput => {
                push_queued(&mut plan);
            }
            SessionState::Ended => plan.skipped.push(Skipped {
                session_id: raw_id.to_string(),
                reason: SkipReason::Ended,
            }),
            SessionState::Error => plan.skipped.push(Skipped {
                session_id: raw_id.to_string(),
                reason: SkipReason::Error,
            }),
            SessionState::Unknown => plan.skipped.push(Skipped {
                session_id: raw_id.to_string(),
                reason: SkipReason::Unknown,
            }),
        }
    }

    plan
}

// --- Modelo puro de colas -------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QueueBook {
    queues: BTreeMap<String, SessionQueue>,
    next_id: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Parsed {
    /// Colas válidas (todas en pausa) y número de entradas inválidas/sobrantes descartadas.
    Ok(QueueBook, usize),
    /// `version` mayor que la conocida: se ignora y NO se sobrescribe.
    Newer,
    /// Archivo ilegible.
    Bad,
}

#[derive(Serialize)]
struct SavedQueueRef<'a> {
    paused: bool,
    items: Vec<&'a Item>,
}

#[derive(Serialize)]
struct OutFile<'a> {
    version: u32,
    sessions: BTreeMap<&'a str, SavedQueueRef<'a>>,
}

#[derive(Deserialize)]
struct RawSavedQueue {
    #[serde(default)]
    #[allow(dead_code)]
    paused: bool,
    #[serde(default)]
    items: Vec<serde_json::Value>,
}

fn next_free_id(next_id: &mut u64, used: &HashSet<u64>) -> u64 {
    loop {
        *next_id = next_id.wrapping_add(1).max(1);
        if !used.contains(next_id) {
            return *next_id;
        }
    }
}

impl QueueBook {
    pub fn new() -> Self {
        Self::default()
    }

    /// Interpreta `queues.json`. Tolerante: descarta sesiones/elementos inválidos o por encima del tope contando
    /// `dropped`. **S330**: toda cola cargada arranca en pausa (`paused = true`, `in_flight = false`).
    pub fn parse(bytes: &[u8]) -> Parsed {
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(bytes) else {
            return Parsed::Bad;
        };
        let Some(obj) = v.as_object() else {
            return Parsed::Bad;
        };
        match obj.get("version").and_then(|x| x.as_u64()) {
            Some(n) if n > QUEUES_VERSION as u64 => return Parsed::Newer,
            Some(n) if n >= 1 => {}
            _ => return Parsed::Bad,
        }
        let sessions_val = match obj.get("sessions") {
            None => return Parsed::Ok(QueueBook::default(), 0),
            Some(s) => match s.as_object() {
                Some(map) => map,
                None => return Parsed::Bad,
            },
        };

        let mut book = QueueBook::default();
        let mut dropped = 0usize;
        let mut max_id = 0u64;
        let mut used_ids: HashSet<u64> = HashSet::new();

        for (sid, val) in sessions_val {
            let Ok(raw_q) = serde_json::from_value::<RawSavedQueue>(val.clone()) else {
                dropped += 1;
                continue;
            };
            if !valid_session_id(sid) {
                dropped += raw_q.items.len().max(1);
                continue;
            }
            if book.queues.len() >= MAX_SESSIONS {
                dropped += raw_q.items.len().max(1);
                continue;
            }
            let mut items = VecDeque::new();
            for raw_item in raw_q.items {
                let parsed = serde_json::from_value::<Item>(raw_item).ok();
                let Some(mut item) = parsed else {
                    dropped += 1;
                    continue;
                };
                if validate_text(&item.text).is_err() {
                    dropped += 1;
                    continue;
                }
                if items.len() >= MAX_ITEMS_PER_SESSION {
                    dropped += 1;
                    continue;
                }
                if item.id > 0 && used_ids.insert(item.id) {
                    max_id = max_id.max(item.id);
                } else {
                    item.id = 0; // se asigna tras conocer max_id
                }
                items.push_back(item);
            }
            if !items.is_empty() {
                book.queues.insert(
                    sid.clone(),
                    SessionQueue {
                        items,
                        paused: true, // S330: tras reiniciar todas las colas arrancan en pausa
                        in_flight: false,
                    },
                );
            }
        }

        book.next_id = max_id;
        for q in book.queues.values_mut() {
            for item in &mut q.items {
                if item.id == 0 {
                    item.id = next_free_id(&mut book.next_id, &used_ids);
                    used_ids.insert(item.id);
                }
            }
        }

        Parsed::Ok(book, dropped)
    }

    pub fn to_json(&self) -> Vec<u8> {
        let sessions: BTreeMap<&str, SavedQueueRef<'_>> = self
            .queues
            .iter()
            .filter(|(_, q)| !q.items.is_empty())
            .map(|(id, q)| {
                (
                    id.as_str(),
                    SavedQueueRef {
                        paused: q.paused,
                        items: q.items.iter().collect(),
                    },
                )
            })
            .collect();
        serde_json::to_vec_pretty(&OutFile {
            version: QUEUES_VERSION,
            sessions,
        })
        .unwrap_or_default()
    }

    pub fn queue(&self, session_id: &str) -> Option<&SessionQueue> {
        self.queues.get(session_id)
    }

    pub fn queue_len(&self, session_id: &str) -> usize {
        self.queues.get(session_id).map_or(0, |q| q.items.len())
    }

    pub fn items(&self, session_id: &str) -> Vec<Item> {
        self.queues
            .get(session_id)
            .map(|q| q.items.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn total_items(&self) -> usize {
        self.queues.values().map(|q| q.items.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.total_items() == 0
    }

    pub fn session_ids(&self) -> Vec<String> {
        self.queues
            .iter()
            .filter(|(_, q)| !q.items.is_empty())
            .map(|(id, _)| id.clone())
            .collect()
    }

    pub fn is_paused(&self, session_id: &str) -> bool {
        self.queues.get(session_id).is_some_and(|q| q.paused)
    }

    pub fn is_in_flight(&self, session_id: &str) -> bool {
        self.queues.get(session_id).is_some_and(|q| q.in_flight)
    }

    fn prune_if_idle(&mut self, session_id: &str) {
        if self
            .queues
            .get(session_id)
            .is_some_and(|q| q.items.is_empty() && !q.in_flight && !q.paused)
        {
            self.queues.remove(session_id);
        }
    }

    /// Añade un prompt al final de la cola de `session_id` y devuelve su `id`.
    pub fn enqueue(&mut self, session_id: &str, text: &str) -> Result<u64, QueueError> {
        if !valid_session_id(session_id) {
            return Err(QueueError::BadSession);
        }
        let text = validate_text(text)?;
        let is_new = !self.queues.contains_key(session_id);
        if is_new && self.queues.len() >= MAX_SESSIONS {
            return Err(QueueError::TooManySessions);
        }
        if let Some(q) = self.queues.get(session_id) {
            if q.items.len() >= MAX_ITEMS_PER_SESSION {
                return Err(QueueError::Full);
            }
        }
        let id = self.alloc_id();
        let q = self.queues.entry(session_id.to_string()).or_default();
        q.items.push_back(Item { id, text });
        Ok(id)
    }

    fn alloc_id(&mut self) -> u64 {
        loop {
            self.next_id = self.next_id.wrapping_add(1).max(1);
            let exists = self
                .queues
                .values()
                .any(|q| q.items.iter().any(|i| i.id == self.next_id));
            if !exists {
                return self.next_id;
            }
        }
    }

    pub fn edit_item(
        &mut self,
        session_id: &str,
        item_id: u64,
        new_text: &str,
    ) -> Result<(), QueueError> {
        let text = validate_text(new_text)?;
        let Some(q) = self.queues.get_mut(session_id) else {
            return Err(QueueError::NotFound);
        };
        let Some(item) = q.items.iter_mut().find(|i| i.id == item_id) else {
            return Err(QueueError::NotFound);
        };
        item.text = text;
        Ok(())
    }

    pub fn remove_item(&mut self, session_id: &str, item_id: u64) -> bool {
        let Some(q) = self.queues.get_mut(session_id) else {
            return false;
        };
        let Some(pos) = q.items.iter().position(|i| i.id == item_id) else {
            return false;
        };
        q.items.remove(pos);
        self.prune_if_idle(session_id);
        true
    }

    pub fn remove_at(&mut self, session_id: &str, index: usize) -> Option<Item> {
        let q = self.queues.get_mut(session_id)?;
        let removed = q.items.remove(index)?;
        self.prune_if_idle(session_id);
        Some(removed)
    }

    /// Reordena un elemento de `from` a `to`. Devuelve `true` si cambió la posición.
    pub fn move_item(&mut self, session_id: &str, from: usize, to: usize) -> bool {
        let Some(q) = self.queues.get_mut(session_id) else {
            return false;
        };
        let len = q.items.len();
        if from >= len || to >= len || from == to {
            return false;
        }
        let Some(item) = q.items.remove(from) else {
            return false;
        };
        q.items.insert(to, item);
        true
    }

    pub fn move_by_id(&mut self, session_id: &str, item_id: u64, to: usize) -> bool {
        let Some(from) = self
            .queues
            .get(session_id)
            .and_then(|q| q.items.iter().position(|i| i.id == item_id))
        else {
            return false;
        };
        self.move_item(session_id, from, to)
    }

    pub fn clear_session(&mut self, session_id: &str) -> bool {
        let Some(q) = self.queues.get_mut(session_id) else {
            return false;
        };
        let had = !q.items.is_empty();
        q.items.clear();
        self.prune_if_idle(session_id);
        had
    }

    pub fn set_paused(&mut self, session_id: &str, paused: bool) -> bool {
        let Some(q) = self.queues.get_mut(session_id) else {
            return false;
        };
        if q.paused == paused {
            return false;
        }
        q.paused = paused;
        self.prune_if_idle(session_id);
        true
    }

    pub fn pause_all(&mut self) -> bool {
        let mut changed = false;
        for q in self.queues.values_mut() {
            if !q.items.is_empty() && !q.paused {
                q.paused = true;
                changed = true;
            }
        }
        changed
    }

    pub fn resume_all(&mut self) -> bool {
        let mut changed = false;
        let ids: Vec<String> = self.queues.keys().cloned().collect();
        for id in ids {
            if let Some(q) = self.queues.get_mut(&id) {
                if q.paused {
                    q.paused = false;
                    changed = true;
                }
            }
            self.prune_if_idle(&id);
        }
        changed
    }

    /// AC4: al cerrar una sesión, descarta o conserva su cola según la elección del usuario.
    /// Al conservar, limpia `in_flight` (la sesión ya no tiene turno activo).
    pub fn close_session(&mut self, session_id: &str, action: CloseAction) -> bool {
        match action {
            CloseAction::Discard => self.queues.remove(session_id).is_some(),
            CloseAction::Keep => {
                let Some(q) = self.queues.get_mut(session_id) else {
                    return false;
                };
                let changed = q.in_flight;
                q.in_flight = false;
                if q.items.is_empty() && !q.paused {
                    self.queues.remove(session_id);
                    return true;
                }
                changed
            }
        }
    }

    /// Alias ergonómico para [`close_session`](Self::close_session) (`keep = false` descarta, `keep = true` conserva).
    pub fn drop_session(&mut self, session_id: &str, keep: bool) -> bool {
        self.close_session(
            session_id,
            if keep {
                CloseAction::Keep
            } else {
                CloseAction::Discard
            },
        )
    }

    /// Marca `in_flight = true` tras enviar un prompt inmediato (p. ej. vía `plan_send`) para evitar que un
    /// elemento en cola o un hook duplicado despache en el mismo turno antes de observar `Working`.
    pub fn note_sent(&mut self, session_id: &str) {
        if !valid_session_id(session_id) {
            return;
        }
        if !self.queues.contains_key(session_id) && self.queues.len() >= MAX_SESSIONS {
            return;
        }
        let q = self.queues.entry(session_id.to_string()).or_default();
        q.in_flight = true;
    }

    /// Si la revalidación o escritura en PTY falla antes de entregar un [`Dispatch`], devuelve el elemento al frente
    /// de la cola y libera `in_flight`.
    pub fn abort_dispatch(&mut self, session_id: &str, item: Item) -> bool {
        if !valid_session_id(session_id) {
            return false;
        }
        if !self.queues.contains_key(session_id) && self.queues.len() >= MAX_SESSIONS {
            return false;
        }
        let q = self.queues.entry(session_id.to_string()).or_default();
        q.in_flight = false;
        if q.items.len() >= MAX_ITEMS_PER_SESSION {
            return false;
        }
        q.items.push_front(item);
        true
    }

    /// Evalúa un cambio de estado de `session_id` (S330, R105):
    /// - `Working`: limpia `in_flight`.
    /// - `Done` sin `pending`: despacha el primer elemento si no está en pausa ni `in_flight`, marcando `in_flight = true`.
    /// - Cualquier otro estado (incluidos `WaitingInput`, `WaitingPermission`, `Error`, `Ended`, `Unknown` o `Done` con
    ///   `pending`): no despacha ni limpia `in_flight`.
    pub fn on_state(
        &mut self,
        session_id: &str,
        state: SessionState,
        has_pending: bool,
    ) -> Option<Dispatch> {
        if state == SessionState::Working {
            if let Some(q) = self.queues.get_mut(session_id) {
                q.in_flight = false;
                self.prune_if_idle(session_id);
            }
            return None;
        }
        if !is_eligible(state, has_pending) {
            return None;
        }
        let q = self.queues.get_mut(session_id)?;
        if q.paused || q.in_flight {
            return None;
        }
        let item = q.items.pop_front()?;
        q.in_flight = true;
        Some(Dispatch {
            session_id: session_id.to_string(),
            item,
        })
    }

    /// Evalúa todas las sesiones vivas de un [`Snapshot`] (de cualquier `AgentId`). Si `hooks_ok == false` (AC5), la
    /// cola queda deshabilitada y no despacha nada.
    pub fn on_snapshot(&mut self, snap: &Snapshot, hooks_ok: bool) -> Vec<Dispatch> {
        if !hooks_ok {
            return Vec::new();
        }
        let states: Vec<(String, SessionState, bool)> = snap
            .live()
            .map(|v| (v.session_id.clone(), v.state, v.pending.is_some()))
            .collect();
        states
            .into_iter()
            .filter_map(|(id, st, pend)| self.on_state(&id, st, pend))
            .collect()
    }

    /// Planifica un envío múltiple teniendo en cuenta colas existentes, `in_flight` y el tope de 20 elementos.
    pub fn plan_send<'a, I>(&self, selected: &[&str], states: I, hooks_ok: bool) -> SendPlan
    where
        I: IntoIterator<Item = SessionStatus<'a>>,
    {
        plan_send_inner(selected, states, hooks_ok, Some(self))
    }

    /// Equivalente sobre [`Snapshot`].
    pub fn plan_send_snapshot(
        &self,
        selected: &[&str],
        snap: &Snapshot,
        hooks_ok: bool,
    ) -> SendPlan {
        let all = snap
            .projects
            .iter()
            .flat_map(|p| p.sessions.iter())
            .chain(snap.external.iter())
            .map(SessionStatus::from_view);
        self.plan_send(selected, all, hooks_ok)
    }
}

// --- Almacén persistente (`queues.json`) ----------------------------------------------------------------------

enum Msg {
    Save(Vec<u8>),
    Flush(Sender<()>),
}

/// [`QueueBook`] persistido en `<state_dir>/queues.json` (patrón `LibraryStore`). Seguro entre hilos.
pub struct QueueStore {
    dir: PathBuf,
    book: Mutex<QueueBook>,
    read_only: bool,
    warning: Option<String>,
    tx: OnceLock<Sender<Msg>>,
}

impl QueueStore {
    /// Carga `<dir>/queues.json` (nunca falla ni entra en pánico).
    /// - Corrupto o > 8 MiB ⇒ colas vacías con aviso y copia en `.bad`.
    /// - Versión mayor ⇒ colas vacías, `read_only = true`, aviso y archivo intacto.
    /// - Válido ⇒ todas las colas cargadas arrancan **en pausa** (S330).
    pub fn open(dir: &Path) -> QueueStore {
        let p = dir.join(FILE);
        let mut warning = None;
        let read = match std::fs::metadata(&p) {
            Ok(m) if m.len() > MAX_FILE => Ok(None),
            _ => std::fs::read(&p).map(Some),
        };
        let (book, read_only) = match read {
            Err(e) if e.kind() == ErrorKind::NotFound => (QueueBook::default(), false),
            Err(e) => {
                warning = Some(format!("No se pudo leer {FILE}: {e}"));
                (QueueBook::default(), false)
            }
            Ok(None) => {
                let bad = free_bad_path_for(dir, FILE);
                let _ = std::fs::rename(&p, &bad);
                warning = Some(format!(
                    "{FILE} demasiado grande: copia en {}",
                    bad.display()
                ));
                (QueueBook::default(), false)
            }
            Ok(Some(b)) => match QueueBook::parse(&b) {
                Parsed::Ok(book, dropped) => {
                    if dropped > 0 {
                        warning = Some(format!(
                            "{FILE}: {dropped} elemento(s) inválido(s) descartado(s)"
                        ));
                    }
                    (book, false)
                }
                Parsed::Newer => {
                    warning = Some(format!("{FILE} es de una versión más nueva: solo lectura"));
                    (QueueBook::default(), true)
                }
                Parsed::Bad => {
                    let bad = free_bad_path_for(dir, FILE);
                    let _ = std::fs::rename(&p, &bad);
                    warning = Some(format!("{FILE} corrupto: copia en {}", bad.display()));
                    (QueueBook::default(), false)
                }
            },
        };
        QueueStore {
            dir: dir.to_path_buf(),
            book: Mutex::new(book),
            read_only,
            warning,
            tx: OnceLock::new(),
        }
    }

    pub fn read_only(&self) -> bool {
        self.read_only
    }

    pub fn warning(&self) -> Option<&str> {
        self.warning.as_deref()
    }

    pub fn snapshot(&self) -> QueueBook {
        self.book.lock_ok().clone()
    }

    pub fn queue(&self, session_id: &str) -> Option<SessionQueue> {
        self.book.lock_ok().queue(session_id).cloned()
    }

    pub fn is_paused(&self, session_id: &str) -> bool {
        self.book.lock_ok().is_paused(session_id)
    }

    pub fn is_in_flight(&self, session_id: &str) -> bool {
        self.book.lock_ok().is_in_flight(session_id)
    }

    pub fn total_items(&self) -> usize {
        self.book.lock_ok().total_items()
    }

    fn mutate<T>(
        &self,
        f: impl FnOnce(&mut QueueBook) -> Result<(T, bool), QueueError>,
    ) -> Result<T, QueueError> {
        if self.read_only {
            return Err(QueueError::ReadOnly);
        }
        let (out, bytes) = {
            let mut b = self.book.lock_ok();
            let (out, dirty) = f(&mut b)?;
            (out, dirty.then(|| b.to_json()))
        };
        if let Some(bytes) = bytes {
            self.save(bytes);
        }
        Ok(out)
    }

    fn save(&self, bytes: Vec<u8>) {
        let tx = self.tx.get_or_init(|| {
            let (tx, rx) = channel::<Msg>();
            let dir = self.dir.clone();
            let _ = std::thread::Builder::new()
                .name("agm-promptq".into())
                .spawn(move || {
                    while let Ok(first) = rx.recv() {
                        let mut latest = None;
                        let mut acks: Vec<Sender<()>> = Vec::new();
                        let mut handle = |m: Msg| match m {
                            Msg::Save(b) => latest = Some(b),
                            Msg::Flush(a) => acks.push(a),
                        };
                        handle(first);
                        while let Ok(m) = rx.try_recv() {
                            handle(m);
                        }
                        if let Some(b) = latest {
                            let _ = write_atomic(&dir, FILE, &b);
                        }
                        for a in acks {
                            let _ = a.send(());
                        }
                    }
                });
            tx
        });
        let _ = tx.send(Msg::Save(bytes));
    }

    /// Espera a que terminen los guardados pendientes (pruebas y cierre ordenado).
    pub fn flush(&self) {
        if let Some(tx) = self.tx.get() {
            let (a, r) = channel();
            if tx.send(Msg::Flush(a)).is_ok() {
                let _ = r.recv_timeout(Duration::from_secs(5));
            }
        }
    }

    pub fn enqueue(&self, session_id: &str, text: &str) -> Result<u64, QueueError> {
        self.mutate(|b| b.enqueue(session_id, text).map(|id| (id, true)))
    }

    pub fn edit_item(
        &self,
        session_id: &str,
        item_id: u64,
        new_text: &str,
    ) -> Result<(), QueueError> {
        self.mutate(|b| {
            b.edit_item(session_id, item_id, new_text)
                .map(|()| ((), true))
        })
    }

    pub fn remove_item(&self, session_id: &str, item_id: u64) -> Result<bool, QueueError> {
        self.mutate(|b| {
            let changed = b.remove_item(session_id, item_id);
            Ok((changed, changed))
        })
    }

    pub fn remove_at(&self, session_id: &str, index: usize) -> Result<Option<Item>, QueueError> {
        self.mutate(|b| {
            let removed = b.remove_at(session_id, index);
            let dirty = removed.is_some();
            Ok((removed, dirty))
        })
    }

    pub fn move_item(&self, session_id: &str, from: usize, to: usize) -> Result<bool, QueueError> {
        self.mutate(|b| {
            let changed = b.move_item(session_id, from, to);
            Ok((changed, changed))
        })
    }

    pub fn move_by_id(
        &self,
        session_id: &str,
        item_id: u64,
        to: usize,
    ) -> Result<bool, QueueError> {
        self.mutate(|b| {
            let changed = b.move_by_id(session_id, item_id, to);
            Ok((changed, changed))
        })
    }

    pub fn clear_session(&self, session_id: &str) -> Result<bool, QueueError> {
        self.mutate(|b| {
            let changed = b.clear_session(session_id);
            Ok((changed, changed))
        })
    }

    pub fn set_paused(&self, session_id: &str, paused: bool) -> Result<bool, QueueError> {
        self.mutate(|b| {
            let changed = b.set_paused(session_id, paused);
            Ok((changed, changed))
        })
    }

    pub fn pause_all(&self) -> Result<bool, QueueError> {
        self.mutate(|b| {
            let changed = b.pause_all();
            Ok((changed, changed))
        })
    }

    pub fn resume_all(&self) -> Result<bool, QueueError> {
        self.mutate(|b| {
            let changed = b.resume_all();
            Ok((changed, changed))
        })
    }

    pub fn close_session(&self, session_id: &str, action: CloseAction) -> Result<bool, QueueError> {
        self.mutate(|b| {
            let had_items = b.queue_len(session_id) > 0;
            let changed = b.close_session(session_id, action);
            let dirty = changed && action == CloseAction::Discard && had_items;
            Ok((changed, dirty))
        })
    }

    pub fn on_state(
        &self,
        session_id: &str,
        state: SessionState,
        has_pending: bool,
    ) -> Option<Dispatch> {
        let (d, bytes) = {
            let mut b = self.book.lock_ok();
            let d = b.on_state(session_id, state, has_pending);
            let bytes = d.as_ref().map(|_| b.to_json());
            (d, bytes)
        };
        if let (Some(bytes), false) = (bytes, self.read_only) {
            self.save(bytes);
        }
        d
    }

    pub fn on_snapshot(&self, snap: &Snapshot, hooks_ok: bool) -> Vec<Dispatch> {
        let (ds, bytes) = {
            let mut b = self.book.lock_ok();
            let ds = b.on_snapshot(snap, hooks_ok);
            let bytes = (!ds.is_empty()).then(|| b.to_json());
            (ds, bytes)
        };
        if let (Some(bytes), false) = (bytes, self.read_only) {
            self.save(bytes);
        }
        ds
    }

    pub fn note_sent(&self, session_id: &str) {
        self.book.lock_ok().note_sent(session_id);
    }

    pub fn abort_dispatch(&self, session_id: &str, item: Item) -> Result<bool, QueueError> {
        self.mutate(|b| {
            let ok = b.abort_dispatch(session_id, item);
            Ok((ok, ok))
        })
    }

    pub fn plan_send<'a, I>(&self, selected: &[&str], states: I, hooks_ok: bool) -> SendPlan
    where
        I: IntoIterator<Item = SessionStatus<'a>>,
    {
        self.book.lock_ok().plan_send(selected, states, hooks_ok)
    }

    pub fn plan_send_snapshot(
        &self,
        selected: &[&str],
        snap: &Snapshot,
        hooks_ok: bool,
    ) -> SendPlan {
        self.book
            .lock_ok()
            .plan_send_snapshot(selected, snap, hooks_ok)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claude::AgentId;
    use crate::panel::{Pending, ProjectView, Source};

    fn sv(id: &str, agent: AgentId, state: SessionState, pending: bool) -> SessionView {
        SessionView {
            session_id: id.into(),
            agent,
            cwd: "/tmp/p".into(),
            name: None,
            state,
            since_ms: 100,
            pending: pending.then(|| Pending {
                tool: "Bash".into(),
                summary: "ls".into(),
                requested_ms: 100,
                seq: 1,
                gen: 1,
                expired: false,
            }),
            external: false,
            source: Source::Hooks,
            permission_mode: None,
            detail: None,
            pid: Some(123),
            ctx_tokens: None,
            ctx_window: None,
            ctx_stale: false,
        }
    }

    #[test]
    fn elegibilidad_solo_done_sin_pending() {
        assert!(is_eligible(SessionState::Done, false));
        assert!(!is_eligible(SessionState::Done, true));
        for st in [
            SessionState::Working,
            SessionState::WaitingPermission,
            SessionState::WaitingInput,
            SessionState::Error,
            SessionState::Ended,
            SessionState::Unknown,
        ] {
            assert!(!is_eligible(st, false), "{st:?} no debe ser elegible");
            assert!(!is_eligible(st, true), "{st:?} con pending no elegible");
        }
        assert!(view_eligible(&sv(
            "s1",
            AgentId::Antigravity,
            SessionState::Done,
            false
        )));
        assert!(!view_eligible(&sv(
            "s2",
            AgentId::Claude,
            SessionState::WaitingInput,
            false
        )));
    }

    #[test]
    fn plan_send_entrega_a_done_y_encola_working_multiagente() {
        // 5 sesiones entre proyectos y externas, con Claude y Antigravity; se seleccionan 3.
        let snap = Snapshot {
            rev: 1,
            projects: vec![ProjectView {
                id: "p1".into(),
                state: Some(SessionState::Working),
                since_ms: Some(100),
                sessions: vec![
                    sv("s1", AgentId::Claude, SessionState::Done, false),
                    sv("s2", AgentId::Antigravity, SessionState::Done, false),
                    sv("s3", AgentId::Claude, SessionState::Working, false),
                    sv("s4", AgentId::Antigravity, SessionState::Done, false),
                ],
            }],
            external: vec![sv("s5", AgentId::Claude, SessionState::Error, false)],
        };

        let plan = plan_send_snapshot(&["s1", "s2", "s3"], &snap, true);
        assert_eq!(plan.now, vec!["s1", "s2"]);
        assert_eq!(plan.queued, vec!["s3"]);
        assert!(plan.skipped.is_empty());

        // Errores, cerradas, desconocidas y ausentes se omiten con motivo; sin hooks la cola se deshabilita.
        let plan_no_hooks = plan_send_snapshot(&["s1", "s3", "s5", "missing", "s1"], &snap, false);
        assert_eq!(plan_no_hooks.now, vec!["s1"]);
        assert!(plan_no_hooks.queued.is_empty());
        assert_eq!(
            plan_no_hooks.skipped,
            vec![
                Skipped {
                    session_id: "s3".into(),
                    reason: SkipReason::HooksDisabled,
                },
                Skipped {
                    session_id: "s5".into(),
                    reason: SkipReason::Error,
                },
                Skipped {
                    session_id: "missing".into(),
                    reason: SkipReason::NotFound,
                },
            ]
        );
    }

    #[test]
    fn plan_send_con_libro_respeta_en_vuelo_y_cola_llena() {
        let mut book = QueueBook::new();
        book.note_sent("s1");
        for i in 0..MAX_ITEMS_PER_SESSION {
            book.enqueue("s3", &format!("p{i}")).unwrap();
        }
        let states = [
            SessionStatus::new("s1", SessionState::Done, false),
            SessionStatus::new("s2", SessionState::Done, false),
            SessionStatus::new("s3", SessionState::Working, false),
            SessionStatus::new("s4", SessionState::WaitingInput, false),
            SessionStatus::new("s5", SessionState::Ended, false),
        ];
        let plan = book.plan_send(&["s1", "s2", "s3", "s4", "s5"], states, true);
        assert_eq!(plan.now, vec!["s2"]);
        assert_eq!(plan.queued, vec!["s1", "s4"]);
        assert_eq!(
            plan.skipped,
            vec![
                Skipped {
                    session_id: "s3".into(),
                    reason: SkipReason::QueueFull,
                },
                Skipped {
                    session_id: "s5".into(),
                    reason: SkipReason::Ended,
                },
            ]
        );
    }

    #[test]
    fn cola_despacha_en_orden_uno_por_transicion_y_se_detiene_al_pausar() {
        let mut book = QueueBook::new();
        let id1 = book.enqueue("s1", "uno").unwrap();
        let id2 = book.enqueue("s1", "dos").unwrap();
        let id3 = book.enqueue("s1", "tres").unwrap();

        assert_eq!(book.on_state("s1", SessionState::Working, false), None);

        let d1 = book.on_state("s1", SessionState::Done, false).unwrap();
        assert_eq!(
            d1.item,
            Item {
                id: id1,
                text: "uno".into()
            }
        );
        assert!(book.is_in_flight("s1"));

        // Sin ver Working no vuelve a despachar
        assert_eq!(book.on_state("s1", SessionState::Done, false), None);

        assert_eq!(book.on_state("s1", SessionState::Working, false), None);
        assert!(!book.is_in_flight("s1"));

        let d2 = book.on_state("s1", SessionState::Done, false).unwrap();
        assert_eq!(
            d2.item,
            Item {
                id: id2,
                text: "dos".into()
            }
        );

        // Pausar detiene el siguiente despacho incluso tras pasar por Working -> Done
        assert!(book.set_paused("s1", true));
        assert_eq!(book.on_state("s1", SessionState::Working, false), None);
        assert_eq!(book.on_state("s1", SessionState::Done, false), None);
        assert_eq!(
            book.items("s1"),
            vec![Item {
                id: id3,
                text: "tres".into()
            }]
        );

        // Reanudar permite despachar el tercero
        assert!(book.set_paused("s1", false));
        let d3 = book.on_state("s1", SessionState::Done, false).unwrap();
        assert_eq!(
            d3.item,
            Item {
                id: id3,
                text: "tres".into()
            }
        );
    }

    #[test]
    fn reordenar_editar_y_borrar_funcionan() {
        let mut book = QueueBook::new();
        let a = book.enqueue("s1", "a").unwrap();
        let b = book.enqueue("s1", "b").unwrap();
        let c = book.enqueue("s1", "c").unwrap();

        assert!(book.move_item("s1", 2, 0));
        assert_eq!(
            book.items("s1").iter().map(|i| i.id).collect::<Vec<_>>(),
            vec![c, a, b]
        );
        assert!(!book.move_item("s1", 1, 1));
        assert!(!book.move_item("s1", 0, 99));

        assert!(book.move_by_id("s1", a, 2));
        assert_eq!(
            book.items("s1").iter().map(|i| i.id).collect::<Vec<_>>(),
            vec![c, b, a]
        );

        book.edit_item("s1", b, "b editado").unwrap();
        assert_eq!(book.items("s1")[1].text, "b editado");

        assert!(book.remove_item("s1", c));
        assert_eq!(
            book.items("s1").iter().map(|i| i.id).collect::<Vec<_>>(),
            vec![b, a]
        );
        assert_eq!(book.remove_at("s1", 1).unwrap().id, a);
        assert!(book.clear_session("s1"));
        assert!(book.is_empty());
    }

    #[test]
    fn hooks_duplicados_y_fuera_de_orden_no_producen_doble_despacho() {
        let mut book = QueueBook::new();
        book.enqueue("s1", "p1").unwrap();
        book.enqueue("s1", "p2").unwrap();

        assert_eq!(
            book.on_state("s1", SessionState::Done, false)
                .unwrap()
                .item
                .text,
            "p1"
        );
        // Duplicado Done, WaitingInput, WaitingPermission, Unknown, Error, Done con pending: ninguno limpia in_flight
        for (st, pend) in [
            (SessionState::Done, false),
            (SessionState::WaitingInput, false),
            (SessionState::WaitingPermission, true),
            (SessionState::Unknown, false),
            (SessionState::Error, false),
            (SessionState::Done, true),
            (SessionState::Done, false),
        ] {
            assert_eq!(
                book.on_state("s1", st, pend),
                None,
                "no debe despachar en ({st:?}, {pend})"
            );
        }
        assert!(book.is_in_flight("s1"));
        assert_eq!(book.queue_len("s1"), 1);

        // Solo Working libera in_flight
        assert_eq!(book.on_state("s1", SessionState::Working, false), None);
        assert!(!book.is_in_flight("s1"));
        assert_eq!(
            book.on_state("s1", SessionState::Done, false)
                .unwrap()
                .item
                .text,
            "p2"
        );
    }

    #[test]
    fn abort_dispatch_y_note_sent() {
        let mut book = QueueBook::new();
        book.enqueue("s1", "p1").unwrap();
        book.enqueue("s1", "p2").unwrap();

        let d = book.on_state("s1", SessionState::Done, false).unwrap();
        assert!(book.is_in_flight("s1"));
        assert!(book.abort_dispatch("s1", d.item));
        assert!(!book.is_in_flight("s1"));
        assert_eq!(
            book.items("s1")
                .into_iter()
                .map(|i| i.text)
                .collect::<Vec<_>>(),
            vec!["p1", "p2"]
        );

        // note_sent bloquea el despacho inmediato de la cola hasta Working
        book.note_sent("s1");
        assert_eq!(book.on_state("s1", SessionState::Done, false), None);
        assert_eq!(book.on_state("s1", SessionState::Working, false), None);
        assert_eq!(
            book.on_state("s1", SessionState::Done, false)
                .unwrap()
                .item
                .text,
            "p1"
        );
    }

    #[test]
    fn ac4_cerrar_sesion_descarta_o_conserva_cola() {
        let mut book = QueueBook::new();
        book.enqueue("s1", "uno").unwrap();
        book.enqueue("s1", "dos").unwrap();
        book.on_state("s1", SessionState::Done, false).unwrap();
        assert!(book.is_in_flight("s1"));

        // Conservar: mantiene el restante y limpia in_flight
        book.drop_session("s1", true);
        assert_eq!(book.queue_len("s1"), 1);
        assert!(!book.is_in_flight("s1"));

        // Descartar: borra toda la cola
        assert!(book.drop_session("s1", false));
        assert!(book.queue("s1").is_none());
        assert!(!book.drop_session("s1", false));
    }

    #[test]
    fn limites_y_send_bytes_con_intro() {
        let mut book = QueueBook::new();
        assert_eq!(book.enqueue("", "hola"), Err(QueueError::BadSession));
        assert_eq!(book.enqueue("s1", "   \n "), Err(QueueError::Empty));
        assert_eq!(book.enqueue("s1", "a\x00b"), Err(QueueError::BadText));
        assert_eq!(book.enqueue("s1", "a\x1bb"), Err(QueueError::BadText));
        let max = "a".repeat(MAX_PROMPT_BYTES);
        book.enqueue("s1", &max).unwrap();
        let too_big = "a".repeat(MAX_PROMPT_BYTES + 1);
        assert_eq!(book.enqueue("s1", &too_big), Err(QueueError::TooLong));

        for i in 1..MAX_ITEMS_PER_SESSION {
            book.enqueue("s1", &format!("p{i}")).unwrap();
        }
        assert_eq!(book.enqueue("s1", "extra"), Err(QueueError::Full));

        assert_eq!(send_bytes("hola\n", false), b"hola\r");
        assert_eq!(send_bytes("hola", true), b"\x1b[200~hola\x1b[201~\r");
        assert_eq!(
            send_bytes("l1\r\nl2\x1b[201~!", true),
            b"\x1b[200~l1\rl2!\x1b[201~\r"
        );
    }

    #[test]
    fn persistencia_arranca_en_pausa_tras_reinicio() {
        let dir = tempfile::tempdir().unwrap();
        {
            let store = QueueStore::open(dir.path());
            assert!(store.warning().is_none());
            store.enqueue("claude-1", "primero").unwrap();
            store.enqueue("agy-1", "segundo").unwrap();
            assert!(!store.is_paused("claude-1"));
            store.flush();
        }
        let reopened = QueueStore::open(dir.path());
        assert!(reopened.warning().is_none());
        assert!(reopened.is_paused("claude-1"));
        assert!(reopened.is_paused("agy-1"));
        // En pausa tras reiniciar: ni Done despacha hasta reanudar explícitamente
        assert_eq!(
            reopened.on_state("claude-1", SessionState::Done, false),
            None
        );
        assert!(reopened.set_paused("claude-1", false).unwrap());
        assert_eq!(
            reopened
                .on_state("claude-1", SessionState::Done, false)
                .unwrap()
                .item
                .text,
            "primero"
        );
        reopened.flush();
    }

    #[test]
    fn queues_json_corrupto_da_aviso_y_colas_vacias_sin_panico() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), b"{not valid json!!!").unwrap();

        let store = QueueStore::open(dir.path());
        assert!(!store.read_only());
        assert!(store.warning().is_some());
        assert_eq!(store.total_items(), 0);
        assert!(dir.path().join("queues.json.bad").exists());

        // Versión futura -> solo lectura y archivo original intacto
        let future = br#"{"version":99,"sessions":{"s1":{"paused":false,"items":[{"id":1,"text":"hola"}]}}}"#;
        std::fs::write(dir.path().join(FILE), future).unwrap();
        let ro = QueueStore::open(dir.path());
        assert!(ro.read_only());
        assert!(ro.warning().is_some());
        assert_eq!(ro.enqueue("s1", "otro"), Err(QueueError::ReadOnly));
        assert_eq!(std::fs::read(dir.path().join(FILE)).unwrap(), future);
    }

    #[test]
    fn parse_descarta_invalidas_y_fuerza_pausa() {
        let raw = br#"{
            "version": 1,
            "sessions": {
                "": { "paused": false, "items": [{"id": 1, "text": "x"}] },
                "s1": {
                    "paused": false,
                    "items": [
                        {"id": 0, "text": "valido 1"},
                        {"id": 5, "text": ""},
                        {"id": 5, "text": "valido 2"},
                        {"id": 5, "text": "duplicado id"}
                    ]
                }
            }
        }"#;
        let Parsed::Ok(mut book, dropped) = QueueBook::parse(raw) else {
            panic!("debió parsear");
        };
        assert_eq!(dropped, 2);
        assert!(book.is_paused("s1"));
        let items = book.items("s1");
        assert_eq!(items.len(), 3);
        let ids: HashSet<u64> = items.iter().map(|i| i.id).collect();
        assert_eq!(ids.len(), 3, "ids únicos sin colisión");
        assert!(!ids.contains(&0));
        let new_id = book.enqueue("s1", "nuevo").unwrap();
        assert!(!ids.contains(&new_id));
    }

    #[test]
    fn on_snapshot_multiagente_y_sin_hooks_deshabilitada() {
        let mut book = QueueBook::new();
        book.enqueue("c1", "para claude").unwrap();
        book.enqueue("a1", "para agy").unwrap();
        let snap = Snapshot {
            rev: 1,
            projects: vec![ProjectView {
                id: "p1".into(),
                state: Some(SessionState::Done),
                since_ms: Some(10),
                sessions: vec![
                    sv("c1", AgentId::Claude, SessionState::Done, false),
                    sv("a1", AgentId::Antigravity, SessionState::Done, false),
                ],
            }],
            external: vec![],
        };
        assert!(book.on_snapshot(&snap, false).is_empty());
        let ds = book.on_snapshot(&snap, true);
        assert_eq!(ds.len(), 2);
        assert_eq!(ds[0].item.text, "para claude");
        assert_eq!(ds[1].item.text, "para agy");
    }

    #[test]
    fn qa164_send_bytes_limites_truncado_y_controles() {
        // El Intro \r va siempre fuera del bracketed paste, y los saltos finales no se duplican dentro
        assert_eq!(send_bytes("hola\n\r\n", true), b"\x1b[200~hola\x1b[201~\r");
        assert!(send_bytes("\x1b[31m\x00\x07\x7f\u{9b}  \n", true).is_empty());
        assert!(send_bytes("\x1b[31m", false).is_empty());

        // Secuencias OSC/CSI/C1 no escapan del bracketed paste ni dejan controles
        let out = send_bytes("a\x1b]0;t\x07b\x1b[201~c\u{9b}d", true);
        let body = &out[6..out.len() - 7];
        assert!(!body.contains(&0x1b), "no debe quedar ESC dentro del paste");
        assert_eq!(&out[out.len() - 7..], b"\x1b[201~\r");

        // Truncado a 8 KiB con '\n' en el borde y multibyte: nunca mete '\r' final dentro del paste
        let borde_nl = format!("{}\n\nfin", "a".repeat(MAX_PROMPT_BYTES - 1));
        let trunc = send_bytes(&borde_nl, true);
        assert_eq!(trunc.len(), 6 + (MAX_PROMPT_BYTES - 1) + 7);
        assert_eq!(&trunc[trunc.len() - 8..], b"a\x1b[201~\r");

        let multibyte = "é".repeat(MAX_PROMPT_BYTES);
        let mb_out = send_bytes(&multibyte, false);
        assert!(mb_out.len() <= MAX_PROMPT_BYTES + 1);
        assert!(mb_out.ends_with(b"\r"));
        assert!(std::str::from_utf8(&mb_out[..mb_out.len() - 1]).is_ok());
    }

    #[test]
    fn qa164_queues_json_tamano_limite_y_topes() {
        // > 8 MiB -> renombrado a .bad, aviso y colas vacías sin pánico
        let dir = tempfile::tempdir().unwrap();
        {
            let f = std::fs::File::create(dir.path().join(FILE)).unwrap();
            f.set_len(MAX_FILE + 1).unwrap();
        }
        let store = QueueStore::open(dir.path());
        assert!(store.warning().is_some());
        assert_eq!(store.total_items(), 0);
        assert!(!store.read_only());
        assert!(dir.path().join("queues.json.bad").exists());

        // > 20 elementos por sesión -> recorta a 20 y cuenta dropped
        let items: Vec<String> = (0..25)
            .map(|i| format!(r#"{{"id":{},"text":"p{i}"}}"#, i + 1))
            .collect();
        let over_items = format!(
            r#"{{"version":1,"sessions":{{"s1":{{"paused":false,"items":[{}]}}}}}}"#,
            items.join(",")
        );
        let Parsed::Ok(book, dropped) = QueueBook::parse(over_items.as_bytes()) else {
            panic!("debió parsear");
        };
        assert_eq!(book.queue_len("s1"), MAX_ITEMS_PER_SESSION);
        assert_eq!(dropped, 5);
        assert!(book.is_paused("s1"));

        // > 500 sesiones -> recorta a 500 y cuenta dropped
        let sessions: Vec<String> = (0..505)
            .map(|i| format!(r#""s{i:03}":{{"paused":false,"items":[{{"id":1,"text":"x"}}]}}"#))
            .collect();
        let over_sess = format!(r#"{{"version":1,"sessions":{{{}}}}}"#, sessions.join(","));
        let Parsed::Ok(book2, dropped2) = QueueBook::parse(over_sess.as_bytes()) else {
            panic!("debió parsear");
        };
        assert_eq!(book2.session_ids().len(), MAX_SESSIONS);
        assert_eq!(dropped2, 5);

        // id u64::MAX no provoca pánico por overflow
        let max_id_json =
            br#"{"version":1,"sessions":{"s1":{"paused":false,"items":[{"id":18446744073709551615,"text":"a"},{"id":0,"text":"b"}]}}}"#;
        let Parsed::Ok(mut book3, _) = QueueBook::parse(max_id_json) else {
            panic!("debió parsear");
        };
        let extra = book3.enqueue("s1", "c").unwrap();
        let ids: HashSet<u64> = book3.items("s1").into_iter().map(|i| i.id).collect();
        assert_eq!(ids.len(), 3);
        assert!(!ids.contains(&0));
        assert!(ids.contains(&extra));
    }

    #[test]
    fn qa164_plan_send_todos_los_estados_y_dedup() {
        let states = [
            SessionStatus::new("done", SessionState::Done, false),
            SessionStatus::new("done_pend", SessionState::Done, true),
            SessionStatus::new("work", SessionState::Working, false),
            SessionStatus::new("perm", SessionState::WaitingPermission, true),
            SessionStatus::new("wait", SessionState::WaitingInput, false),
            SessionStatus::new("err", SessionState::Error, false),
            SessionStatus::new("end", SessionState::Ended, false),
            SessionStatus::new("unk", SessionState::Unknown, false),
        ];
        let plan = plan_send(
            &[
                "done",
                "done",
                "done_pend",
                "work",
                "perm",
                "wait",
                "err",
                "end",
                "unk",
                "missing",
            ],
            states,
            true,
        );
        assert_eq!(plan.now, vec!["done"]);
        assert_eq!(plan.queued, vec!["work", "perm", "wait"]);
        assert_eq!(
            plan.skipped,
            vec![
                Skipped {
                    session_id: "done_pend".into(),
                    reason: SkipReason::HasPending,
                },
                Skipped {
                    session_id: "err".into(),
                    reason: SkipReason::Error,
                },
                Skipped {
                    session_id: "end".into(),
                    reason: SkipReason::Ended,
                },
                Skipped {
                    session_id: "unk".into(),
                    reason: SkipReason::Unknown,
                },
                Skipped {
                    session_id: "missing".into(),
                    reason: SkipReason::NotFound,
                },
            ]
        );
    }
}
