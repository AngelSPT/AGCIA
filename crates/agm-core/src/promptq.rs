//! Cola de prompts por sesión y planificación de envío múltiple (story 164, architecture §18.2, FR-107, S329/S330).
//! Núcleo puro sin UI ni gpui.
//!
//! - Elegibilidad (S329): una sesión puede recibir un prompt inmediato SOLO cuando está en `SessionState::Done` y sin
//!   `pending` (en `WaitingInput` o `WaitingPermission` respondería al diálogo del TUI). Tanto el envío múltiple como
//!   la cola entregan el prompt con Intro ([`send_bytes`]).
//! - FR-118: la cabeza sigue en la cola durante el envío. La reserva se guarda como «Sin confirmar» antes de
//!   tocar la PTY. Solo tras el acuse de escritura se admite evidencia de un turno posterior del mismo agente.
//! - Persistencia atómica en `queues.json`: hasta 20 prompts de 8 KiB por sesión. Tras reiniciar todas las colas
//!   arrancan en pausa. Toda entrega que aún esperaba confirmación requiere revisión manual.
use crate::claude::AgentId;
use crate::diag::LockOk;
use crate::panel::{prompt_hash, SessionState, SessionView, Snapshot, TurnEvidence};
use crate::state::{free_bad_path_for, write_atomic};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Versión del esquema de `queues.json`.
// La versión 1 se sigue leyendo. Un binario anterior debe abrir la v2 en modo de solo lectura para
// que nunca trate un envío sin confirmar como un prompt pendiente.
pub const QUEUES_VERSION: u32 = 2;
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

/// Solo la cabeza puede haberse enviado. Confirmed significa escritura completa en la PTY,
/// todavía a la espera de la señal del agente. Después de reiniciar se pierde esa correlación.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Delivery {
    #[default]
    Pending,
    Unconfirmed,
    Confirmed,
}

/// La evidencia solo vive durante el proceso. En disco queda exclusivamente el prompt de la cola.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Receipt {
    agent: AgentId,
    cwd: String,
    pid: Option<u32>,
    before: TurnEvidence,
    start: Option<TurnEvidence>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionQueue {
    pub items: VecDeque<Item>,
    pub paused: bool,
    pub in_flight: bool,
    delivery: Delivery,
    // Un error mientras esperamos al escritor invalida la correlación incluso si el agente
    // vuelve a Done antes de recibir el acuse. En disco la reserva ya exige revisión al reiniciar.
    interrupted: bool,
    receipt: Option<Receipt>,
}

impl SessionQueue {
    pub fn len(&self) -> usize {
        self.items.len()
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn unconfirmed(&self) -> bool {
        !self.in_flight && self.delivery == Delivery::Unconfirmed
    }

    pub fn delivered(&self) -> bool {
        self.delivery == Delivery::Confirmed
    }

    pub fn can_write(&self, id: u64) -> bool {
        !self.paused && !self.interrupted && self.reserved(id)
    }

    pub fn can_resume(&self) -> bool {
        !self.unconfirmed() && !self.interrupted
    }

    fn reserved(&self, id: u64) -> bool {
        self.in_flight && !self.delivered() && self.items.front().is_some_and(|i| i.id == id)
    }

    fn protected(&self, index: usize) -> bool {
        index == 0 && self.delivery != Delivery::Pending
    }

    fn reset(&mut self, delivery: Delivery) {
        self.delivery = delivery;
        self.interrupted = false;
        self.in_flight = false;
        self.receipt = None;
    }

    fn require_review(&mut self) {
        self.reset(Delivery::Unconfirmed);
        self.paused = true;
    }

    fn interrupt(&mut self) {
        self.paused = true;
        // Si aún no llegó el resultado del escritor, el callback distingue entre cero bytes y entrega dudosa.
        if self.delivered() {
            self.require_review();
        } else if self.in_flight {
            self.interrupted = true;
        }
    }

    fn observe(&mut self, sv: &SessionView) {
        let Some(receipt) = &mut self.receipt else {
            return;
        };
        let event = sv.turn;
        if receipt.agent != sv.agent
            || receipt.cwd != sv.cwd
            || receipt.pid != sv.pid
            || receipt.before.epoch != event.epoch
        {
            self.require_review();
            return;
        }
        // El panel también descarta identificadores ya consumidos, aun con otro número de secuencia.
        if event.seq <= receipt.before.seq
            || event.turn_id.is_some() && event.turn_id == receipt.before.turn_id
            || receipt.start.is_some_and(|s| event.seq <= s.seq)
        {
            return;
        }
        let matches_prompt = event.prompt == Some(prompt_hash(&self.items[0].text));
        if event.started {
            if !matches_prompt
                || receipt.start.is_some()
                || sv.agent == AgentId::Codex && event.turn_id.is_none()
            {
                self.require_review();
            } else {
                receipt.start = Some(event);
            }
            return;
        }
        if !view_eligible(sv) {
            return;
        }
        let verified = match receipt.start {
            Some(start) => {
                // Un Stop puede omitir el texto. Si el inicio tenía ID, el fin debe traer el mismo.
                (event.prompt.is_none() || matches_prompt) && start.turn_id == event.turn_id
            }
            // Codex notify puede emitir únicamente el fin. El identificador nuevo y la huella
            // de la entrada distinguen el turno de un Stop ajeno, repetido o tardío.
            None => sv.agent == AgentId::Codex && event.turn_id.is_some() && matches_prompt,
        };
        if verified {
            self.items.pop_front();
            self.reset(Delivery::Pending);
        } else {
            self.require_review();
        }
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
    Busy,
    Persistence,
    FileFull,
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
        QueueError::ReadOnly => "No se puede modificar queues.json. Revisa el aviso de carga.",
        QueueError::Busy => "La cola tiene envíos pendientes o requiere revisar la entrega",
        QueueError::Persistence => {
            "No se pudo guardar queues.json. Comprueba espacio y permisos. Si otra ventana cambió la cola, vuelve a abrir AGCIA."
        }
        QueueError::FileFull => "Las colas alcanzarían el límite de 8 MiB de queues.json",
    }
}

/// S329: elegible para envío inmediato = `Done` sin `pending`.
pub fn is_eligible(state: SessionState, has_pending: bool) -> bool {
    state == SessionState::Done && !has_pending
}

/// Equivalente sobre una [`SessionView`] (independiente de `agent`).
pub fn view_eligible(view: &SessionView) -> bool {
    is_eligible(view.queue_state(), view.pending.is_some())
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

/// La UI comprueba el agente de cada sesión, incluso dentro de un envío múltiple.
/// Un booleano se conserva para clientes con disponibilidad uniforme.
pub trait QueueHooks {
    fn available(&self, agent: AgentId) -> bool;
}

impl QueueHooks for bool {
    fn available(&self, _: AgentId) -> bool {
        *self
    }
}

impl QueueHooks for &crate::panel_driver::PanelStatus {
    fn available(&self, agent: AgentId) -> bool {
        self.hooks_available(agent)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionStatus<'a> {
    pub session_id: &'a str,
    pub agent: AgentId,
    pub state: SessionState,
    pub has_pending: bool,
}

impl<'a> SessionStatus<'a> {
    pub fn new(
        session_id: &'a str,
        agent: AgentId,
        state: SessionState,
        has_pending: bool,
    ) -> Self {
        Self {
            session_id,
            agent,
            state,
            has_pending,
        }
    }

    pub fn from_view(v: &'a SessionView) -> Self {
        Self {
            session_id: &v.session_id,
            agent: v.agent,
            state: v.queue_state(),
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
/// el agente dispone de hooks (en otro caso pasan a `skipped` con `HooksDisabled`). Deduplica `selected` conservando el orden.
pub fn plan_send<'a, I>(selected: &[&str], states: I, hooks_ok: impl QueueHooks) -> SendPlan
where
    I: IntoIterator<Item = SessionStatus<'a>>,
{
    plan_send_inner(selected, states, hooks_ok, None)
}

/// Igual que [`plan_send`] pero leyendo las sesiones directamente de un [`Snapshot`].
pub fn plan_send_snapshot(
    selected: &[&str],
    snap: &Snapshot,
    hooks_ok: impl QueueHooks,
) -> SendPlan {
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
    hooks_ok: impl QueueHooks,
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
            if !hooks_ok.available(st.agent) {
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
    delivery: Delivery,
    items: &'a VecDeque<Item>,
}

#[derive(Serialize)]
struct OutFile<'a> {
    version: u32,
    sessions: BTreeMap<&'a str, SavedQueueRef<'a>>,
}

#[derive(Deserialize)]
struct RawSavedQueue {
    #[serde(default)]
    delivery: Option<serde_json::Value>,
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
        let version = match obj.get("version").and_then(|x| x.as_u64()) {
            Some(n) if n > QUEUES_VERSION as u64 => return Parsed::Newer,
            Some(n) if n >= 1 => n,
            _ => return Parsed::Bad,
        };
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
                let delivery = match raw_q.delivery {
                    None if version == 1 => Delivery::Pending,
                    Some(v) if v == "pending" => Delivery::Pending,
                    _ => Delivery::Unconfirmed,
                };
                book.queues.insert(
                    sid.clone(),
                    SessionQueue {
                        items,
                        paused: true, // S330: tras reiniciar todas las colas arrancan en pausa
                        delivery,
                        ..Default::default()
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
                        delivery: q.delivery,
                        items: &q.items,
                    },
                )
            })
            .collect();
        serde_json::to_vec(&OutFile {
            version: QUEUES_VERSION,
            sessions,
        })
        .unwrap_or_default()
    }

    /// Texto e identificadores ya validados, a lo sumo dos bytes JSON por byte original.
    /// Cerca del límite se comprueba la serialización real. Se reserva margen para cambiar de
    /// "pending" a "unconfirmed", reanudar y renovar el id tras un intento fallido.
    fn fits(&self) -> bool {
        let margin = self.queues.len() * 25;
        let bound = 64
            + self
                .queues
                .iter()
                .map(|(sid, q)| {
                    96 + 2 * sid.len()
                        + q.items.iter().map(|i| 48 + 2 * i.text.len()).sum::<usize>()
                })
                .sum::<usize>();
        bound + margin <= MAX_FILE as usize || self.to_json().len() + margin <= MAX_FILE as usize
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
            .is_some_and(|q| q.items.is_empty())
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
        let previous_id = self.next_id;
        let id = self.alloc_id();
        let q = self.queues.entry(session_id.to_string()).or_default();
        q.items.push_back(Item { id, text });
        if !self.fits() {
            self.next_id = previous_id;
            self.queues.get_mut(session_id).unwrap().items.pop_back();
            self.prune_if_idle(session_id);
            return Err(QueueError::FileFull);
        }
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
        let Some(index) = q.items.iter().position(|i| i.id == item_id) else {
            return Err(QueueError::NotFound);
        };
        if q.protected(index) {
            return Err(QueueError::Busy);
        }
        let previous = std::mem::replace(&mut q.items[index].text, text);
        if !self.fits() {
            self.queues.get_mut(session_id).unwrap().items[index].text = previous;
            return Err(QueueError::FileFull);
        }
        Ok(())
    }

    pub fn remove_item(&mut self, session_id: &str, item_id: u64) -> bool {
        let Some(q) = self.queues.get_mut(session_id) else {
            return false;
        };
        let Some(pos) = q.items.iter().position(|i| i.id == item_id) else {
            return false;
        };
        self.remove_at(session_id, pos).is_some()
    }

    pub fn remove_at(&mut self, session_id: &str, index: usize) -> Option<Item> {
        let q = self.queues.get_mut(session_id)?;
        if q.protected(index) {
            return None;
        }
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
        if from >= len || to >= len || from == to || q.protected(from) || q.protected(to) {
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
        let keep = usize::from(q.protected(0));
        let had = q.items.len() > keep;
        q.items.truncate(keep);
        self.prune_if_idle(session_id);
        had
    }

    pub fn set_paused(&mut self, session_id: &str, paused: bool) -> bool {
        let Some(q) = self.queues.get_mut(session_id) else {
            return false;
        };
        if q.paused == paused || !paused && !q.can_resume() {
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
                if q.paused && q.can_resume() {
                    q.paused = false;
                    changed = true;
                }
            }
            self.prune_if_idle(&id);
        }
        changed
    }

    /// AC4: al cerrar una sesión, descarta o conserva su cola según la elección del usuario.
    /// Al conservar se desactiva el despacho. Sin sesión ya no se puede verificar el turno.
    pub fn close_session(&mut self, session_id: &str, action: CloseAction) -> bool {
        match action {
            CloseAction::Discard => self.queues.remove(session_id).is_some(),
            CloseAction::Keep => {
                let Some(q) = self.queues.get_mut(session_id) else {
                    return false;
                };
                let changed = q.in_flight || !q.paused;
                q.paused = true;
                if q.in_flight {
                    q.require_review();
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

    /// La vía inmediata usa la misma reserva persistente. Nunca adelanta a otro elemento.
    pub fn begin_immediate(&mut self, sid: &str, text: &str) -> Result<Dispatch, QueueError> {
        if self.queues.contains_key(sid) {
            return Err(QueueError::Busy);
        }
        self.enqueue(sid, text)?;
        self.reserve(sid).ok_or(QueueError::NotFound)
    }

    fn reserve(&mut self, sid: &str) -> Option<Dispatch> {
        let q = self.queues.get_mut(sid)?;
        if q.paused || q.protected(0) {
            return None;
        }
        let item = q.items.front()?.clone();
        q.delivery = Delivery::Unconfirmed;
        q.in_flight = true;
        Some(Dispatch {
            session_id: sid.into(),
            item,
        })
    }

    /// Tras escribir TODOS los bytes se fija la evidencia que ya existía al escribir.
    /// Un evento que ya estaba en ese snapshot nunca puede confirmar la entrega.
    pub fn confirm_dispatch(
        &mut self,
        sid: &str,
        id: u64,
        before: &SessionView,
    ) -> Result<(), QueueError> {
        let q = self
            .queues
            .get_mut(sid)
            .filter(|q| q.reserved(id))
            .ok_or(QueueError::NotFound)?;
        if q.interrupted
            || before.session_id != sid
            || before.external
            || !view_eligible(before)
            || before.agent == AgentId::Codex && before.pid.is_none_or(|pid| pid <= 1)
        {
            q.require_review();
            return Err(QueueError::BadSession);
        }
        q.delivery = Delivery::Confirmed;
        q.receipt = Some(Receipt {
            agent: before.agent,
            pid: before.pid,
            cwd: before.cwd.clone(),
            before: before.turn,
            start: None,
        });
        Ok(())
    }

    /// La PTY no puede descartar una escritura parcial. Tampoco reintentamos automáticamente si se
    /// perdió la evidencia mientras el escritor terminaba.
    pub fn uncertain_dispatch(&mut self, sid: &str, id: u64) -> Result<(), QueueError> {
        let q = self
            .queues
            .get_mut(sid)
            .filter(|q| q.in_flight && q.items.front().is_some_and(|i| i.id == id))
            .ok_or(QueueError::NotFound)?;
        q.require_review();
        Ok(())
    }

    /// Se sabe que la PTY no recibió ningún byte. El elemento nunca dejó de ocupar su plaza.
    /// Renovar el identificador invalida callbacks tardíos del intento que acaba de fallar.
    pub fn abort_dispatch(&mut self, sid: &str, item: Item) -> bool {
        if !self
            .queue(sid)
            .is_some_and(|q| q.reserved(item.id) && q.items.front() == Some(&item))
        {
            return false;
        }
        self.retry_later(sid);
        true
    }

    fn retry_later(&mut self, sid: &str) {
        let id = self.alloc_id();
        let q = self.queues.get_mut(sid).unwrap();
        q.items[0].id = id;
        q.reset(Delivery::Pending);
        q.paused = true;
    }

    /// Decisión explícita del usuario tras revisar una entrega. Ninguna elección reanuda la cola.
    pub fn review(&mut self, sid: &str, id: u64, delivered: bool) -> Result<(), QueueError> {
        let q = self
            .queues
            .get_mut(sid)
            .filter(|q| q.items.front().is_some_and(|i| i.id == id))
            .ok_or(QueueError::NotFound)?;
        if !q.paused || !(q.unconfirmed() || q.delivered()) {
            return Err(QueueError::Busy);
        }
        if delivered {
            q.items.pop_front();
            q.reset(Delivery::Pending);
            self.prune_if_idle(sid);
        } else {
            self.retry_later(sid);
        }
        Ok(())
    }

    /// Tras confirmar en la UI el nuevo destino. Nunca fusiona colas ni convierte una entrega
    /// dudosa en un reintento. El usuario debe reanudar por separado.
    pub fn reassign(&mut self, from: &str, to: &str) -> Result<(), QueueError> {
        if !valid_session_id(to) || from == to {
            return Err(QueueError::BadSession);
        }
        let q = self.queue(from).ok_or(QueueError::NotFound)?;
        if q.protected(0) || self.queues.contains_key(to) {
            return Err(QueueError::Busy);
        }
        let mut moved = self.queues.remove(from).unwrap();
        let was_paused = moved.paused;
        moved.paused = true;
        self.queues.insert(to.into(), moved);
        if !self.fits() {
            let mut original = self.queues.remove(to).unwrap();
            original.paused = was_paused;
            self.queues.insert(from.into(), original);
            return Err(QueueError::FileFull);
        }
        Ok(())
    }

    /// El estado por sí solo permite empezar una cola. Para avanzar es imprescindible la
    /// evidencia de turno en `on_snapshot` o una decisión de revisión explícita.
    pub fn on_state(
        &mut self,
        sid: &str,
        state: SessionState,
        has_pending: bool,
    ) -> Option<Dispatch> {
        if matches!(
            state,
            SessionState::Error | SessionState::Ended | SessionState::Unknown
        ) {
            self.queues.get_mut(sid)?.interrupt();
        }
        if is_eligible(state, has_pending) {
            self.reserve(sid)
        } else {
            None
        }
    }

    /// Acepta solo una vista única del proyecto por sesión. Una desaparición, un error o la
    /// pérdida del enlace impiden tanto consumir un prompt confirmado como despachar el próximo.
    pub fn on_snapshot(&mut self, snap: &Snapshot, hooks_ok: impl QueueHooks) -> Vec<Dispatch> {
        if self.queues.is_empty() {
            return Vec::new();
        }
        let mut seen = HashSet::new();
        let mut ambiguous: HashSet<_> = snap.external.iter().map(|v| &v.session_id).collect();
        let views = snap.projects.iter().flat_map(|p| &p.sessions);
        for v in views.clone() {
            if v.external || !seen.insert(&v.session_id) {
                ambiguous.insert(&v.session_id);
            }
        }
        for (sid, q) in &mut self.queues {
            if !seen.contains(sid) || ambiguous.contains(sid) {
                q.interrupt();
            }
        }
        let mut dispatches = Vec::new();
        for sv in views {
            let sid = &sv.session_id;
            if ambiguous.contains(sid) {
                continue;
            }
            let Some(q) = self.queues.get_mut(sid) else {
                continue;
            };
            if !hooks_ok.available(sv.agent)
                || matches!(
                    sv.queue_state(),
                    SessionState::Unknown | SessionState::Error | SessionState::Ended
                )
            {
                q.interrupt();
                continue;
            }
            q.observe(sv);
            self.prune_if_idle(sid);
            if view_eligible(sv) {
                dispatches.extend(self.reserve(sid));
            }
        }
        dispatches
    }

    /// Planifica un envío múltiple teniendo en cuenta colas existentes, `in_flight` y el tope de 20 elementos.
    pub fn plan_send<'a, I>(
        &self,
        selected: &[&str],
        states: I,
        hooks_ok: impl QueueHooks,
    ) -> SendPlan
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
        hooks_ok: impl QueueHooks,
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

/// [`QueueBook`] persistido en `<state_dir>/queues.json`. Seguro entre hilos.
pub struct QueueStore {
    dir: PathBuf,
    state: Mutex<StoreState>,
    read_only: bool,
    warning: Option<String>,
}

struct StoreState {
    book: QueueBook,
    // Huella de los bytes originales, antes de pausar las sesiones o interpretar un esquema viejo.
    file_hash: Option<[u8; 32]>,
}

struct WriterLock(std::fs::File);

impl Drop for WriterLock {
    fn drop(&mut self) {
        // Un hijo puede conservar una copia del descriptor tras fork y prolongar el bloqueo.
        let _ = self.0.unlock();
    }
}

impl QueueStore {
    fn read_file(dir: &Path) -> std::io::Result<Option<Vec<u8>>> {
        let p = dir.join(FILE);
        if std::fs::metadata(&p)?.len() > MAX_FILE {
            return Ok(None);
        }
        std::fs::read(p).map(Some)
    }

    // El reemplazo atómico cambia el archivo de datos. El bloqueo usa un archivo lateral estable.
    fn lock_writer(dir: &Path) -> Result<WriterLock, QueueError> {
        std::fs::create_dir_all(dir).map_err(|_| QueueError::Persistence)?;
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("queues.lock"))
            .map_err(|_| QueueError::Persistence)?;
        lock.try_lock().map_err(|_| QueueError::Persistence)?;
        Ok(WriterLock(lock))
    }

    fn save(&self, expected: Option<[u8; 32]>, bytes: &[u8]) -> Result<[u8; 32], QueueError> {
        if bytes.len() > MAX_FILE as usize {
            return Err(QueueError::FileFull);
        }
        let _lock = Self::lock_writer(&self.dir)?;
        let current = match Self::read_file(&self.dir) {
            Ok(Some(b)) => Some(Sha256::digest(b).into()),
            Err(e) if e.kind() == ErrorKind::NotFound => None,
            _ => return Err(QueueError::Persistence),
        };
        // Otro proceso puede haber guardado entre la apertura y esta operación.
        if bytes.is_empty() || expected != current {
            return Err(QueueError::Persistence);
        }
        write_atomic(&self.dir, FILE, bytes).map_err(|_| QueueError::Persistence)?;
        Ok(Sha256::digest(bytes).into())
    }

    fn preserve_bad(dir: &Path, reason: &str) -> (Option<String>, bool) {
        let conflict = || {
            (
                Some(format!(
                    "{FILE} cambió o está ocupado. Vuelve a abrir AGCIA."
                )),
                true,
            )
        };
        let Ok(_lock) = Self::lock_writer(dir) else {
            return conflict();
        };
        // Evita apartar un archivo que otra ventana haya reparado durante la lectura.
        match Self::read_file(dir) {
            Ok(None) => {}
            Ok(Some(bytes)) if matches!(QueueBook::parse(&bytes), Parsed::Bad) => {}
            _ => return conflict(),
        }
        let bad = free_bad_path_for(dir, FILE);
        match std::fs::rename(dir.join(FILE), &bad) {
            Ok(()) => (
                Some(format!("{FILE} {reason}. Copia en {}", bad.display())),
                false,
            ),
            Err(e) => (
                Some(format!(
                    "{FILE} {reason}. Solo lectura. No se pudo apartar el archivo ({e})."
                )),
                true,
            ),
        }
    }

    /// Carga `<dir>/queues.json` (nunca falla ni entra en pánico).
    /// - Corrupto o > 8 MiB ⇒ colas vacías con aviso y copia en `.bad`.
    /// - Versión mayor ⇒ colas vacías, `read_only = true`, aviso y archivo intacto.
    /// - Válido ⇒ todas las colas cargadas arrancan **en pausa** (S330).
    pub fn open(dir: &Path) -> QueueStore {
        let mut warning = None;
        let mut file_hash = None;
        let (book, read_only) = match Self::read_file(dir) {
            Err(e) if e.kind() == ErrorKind::NotFound => (QueueBook::default(), false),
            Err(e) => {
                warning = Some(format!("No se pudo leer {FILE}: {e}"));
                (QueueBook::default(), true)
            }
            Ok(None) => {
                let (notice, blocked) = Self::preserve_bad(dir, "demasiado grande");
                warning = notice;
                (QueueBook::default(), blocked)
            }
            Ok(Some(b)) => match QueueBook::parse(&b) {
                Parsed::Ok(book, dropped) => {
                    file_hash = Some(Sha256::digest(&b).into());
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
                    let (notice, blocked) = Self::preserve_bad(dir, "corrupto");
                    warning = notice;
                    (QueueBook::default(), blocked)
                }
            },
        };
        QueueStore {
            dir: dir.to_path_buf(),
            state: Mutex::new(StoreState { book, file_hash }),
            read_only,
            warning,
        }
    }

    pub fn read_only(&self) -> bool {
        self.read_only
    }

    pub fn warning(&self) -> Option<&str> {
        self.warning.as_deref()
    }

    pub fn snapshot(&self) -> QueueBook {
        self.state.lock_ok().book.clone()
    }

    pub fn queue(&self, session_id: &str) -> Option<SessionQueue> {
        self.state.lock_ok().book.queue(session_id).cloned()
    }

    pub fn is_paused(&self, session_id: &str) -> bool {
        self.state.lock_ok().book.is_paused(session_id)
    }

    pub fn is_in_flight(&self, session_id: &str) -> bool {
        self.state.lock_ok().book.is_in_flight(session_id)
    }

    pub fn total_items(&self) -> usize {
        self.state.lock_ok().book.total_items()
    }

    /// Una sola sección crítica abarca reserva, serialización y reemplazo atómico. Ningún
    /// escritor anterior puede sobrescribir un acuse más reciente. No se publica el resultado
    /// hasta que write_atomic haya sincronizado el archivo y completado el reemplazo.
    fn transaction<T>(
        &self,
        change: impl FnOnce(&mut QueueBook) -> Result<T, QueueError>,
        on_failure: impl FnOnce(&mut QueueBook, QueueBook),
    ) -> Result<T, QueueError> {
        if self.read_only {
            return Err(QueueError::ReadOnly);
        }
        let mut state = self.state.lock_ok();
        let mut next = state.book.clone();
        let out = change(&mut next)?;
        if next == state.book {
            return Ok(out);
        }
        match self.save(state.file_hash, &next.to_json()) {
            Ok(hash) => {
                state.book = next;
                state.file_hash = Some(hash);
            }
            Err(e) => {
                on_failure(&mut state.book, next);
                return Err(e);
            }
        }
        Ok(out)
    }

    fn mutate<T>(
        &self,
        change: impl FnOnce(&mut QueueBook) -> Result<T, QueueError>,
    ) -> Result<T, QueueError> {
        self.transaction(change, |_, _| {})
    }

    /// Si falla el guardado de un avance, ningún despacho sale de la transacción. El disco
    /// conserva la reserva previa. En memoria se detienen solo las colas afectadas.
    fn advance<T>(&self, update: impl FnOnce(&mut QueueBook) -> T) -> Result<T, QueueError> {
        self.transaction(
            |b| Ok(update(b)),
            |before, after| {
                for (sid, q) in &mut before.queues {
                    if after.queue(sid) != Some(q) {
                        q.interrupt();
                    }
                }
            },
        )
    }

    /// Barrera para un cierre concurrente. Cada mutación espera su propia escritura.
    pub fn flush(&self) {
        drop(self.state.lock_ok());
    }

    pub fn enqueue(&self, sid: &str, text: &str) -> Result<u64, QueueError> {
        self.mutate(|b| b.enqueue(sid, text))
    }

    pub fn edit_item(&self, sid: &str, id: u64, text: &str) -> Result<(), QueueError> {
        self.mutate(|b| b.edit_item(sid, id, text))
    }

    pub fn remove_item(&self, sid: &str, id: u64) -> Result<bool, QueueError> {
        self.mutate(|b| Ok(b.remove_item(sid, id)))
    }

    pub fn remove_at(&self, sid: &str, index: usize) -> Result<Option<Item>, QueueError> {
        self.mutate(|b| Ok(b.remove_at(sid, index)))
    }

    pub fn move_item(&self, sid: &str, from: usize, to: usize) -> Result<bool, QueueError> {
        self.mutate(|b| Ok(b.move_item(sid, from, to)))
    }

    pub fn move_by_id(&self, sid: &str, id: u64, to: usize) -> Result<bool, QueueError> {
        self.mutate(|b| Ok(b.move_by_id(sid, id, to)))
    }

    pub fn clear_session(&self, sid: &str) -> Result<bool, QueueError> {
        self.mutate(|b| Ok(b.clear_session(sid)))
    }

    pub fn set_paused(&self, sid: &str, paused: bool) -> Result<bool, QueueError> {
        self.mutate(|b| {
            if !paused && b.queue(sid).is_some_and(|q| !q.can_resume()) {
                return Err(QueueError::Busy);
            }
            Ok(b.set_paused(sid, paused))
        })
    }

    pub fn pause_all(&self) -> Result<bool, QueueError> {
        self.mutate(|b| Ok(b.pause_all()))
    }

    pub fn resume_all(&self) -> Result<bool, QueueError> {
        self.mutate(|b| Ok(b.resume_all()))
    }

    pub fn close_session(&self, sid: &str, action: CloseAction) -> Result<bool, QueueError> {
        self.mutate(|b| Ok(b.close_session(sid, action)))
    }

    /// Una pestaña puede contener varias colas. Si falla el guardado, ninguna se descarta.
    pub fn close_sessions(&self, sids: &[String], action: CloseAction) -> Result<(), QueueError> {
        self.mutate(|b| {
            for sid in sids {
                b.close_session(sid, action);
            }
            Ok(())
        })
    }

    pub fn on_state(&self, sid: &str, state: SessionState, pending: bool) -> Option<Dispatch> {
        self.advance(|b| b.on_state(sid, state, pending))
            .ok()
            .flatten()
    }

    pub fn try_on_snapshot(
        &self,
        snap: &Snapshot,
        hooks_ok: impl QueueHooks,
    ) -> Result<Vec<Dispatch>, QueueError> {
        self.advance(|b| b.on_snapshot(snap, hooks_ok))
    }

    pub fn on_snapshot(&self, snap: &Snapshot, hooks_ok: impl QueueHooks) -> Vec<Dispatch> {
        self.try_on_snapshot(snap, hooks_ok).unwrap_or_default()
    }

    pub fn begin_immediate(&self, sid: &str, text: &str) -> Result<Dispatch, QueueError> {
        self.mutate(|b| b.begin_immediate(sid, text))
    }

    pub fn confirm_dispatch(
        &self,
        sid: &str,
        id: u64,
        before: &SessionView,
    ) -> Result<(), QueueError> {
        // Una vista inválida tras el acuse también deja una entrega por revisar. Hay que
        // guardar ese cambio aunque la validación devuelva BadSession al llamante.
        self.transaction(
            |b| Ok(b.confirm_dispatch(sid, id, before)),
            |b, _| {
                let _ = b.uncertain_dispatch(sid, id);
            },
        )?
    }

    // Al fallar el guardado de un resultado del escritor, la copia en disco ya exige revisión.
    // En memoria conservamos el resultado real de la operación, siempre en pausa.
    pub fn uncertain_dispatch(&self, sid: &str, id: u64) -> Result<(), QueueError> {
        self.transaction(|b| b.uncertain_dispatch(sid, id), |b, next| *b = next)
    }

    pub fn abort_dispatch(&self, sid: &str, item: Item) -> Result<bool, QueueError> {
        self.transaction(|b| Ok(b.abort_dispatch(sid, item)), |b, next| *b = next)
    }

    pub fn review(&self, sid: &str, id: u64, delivered: bool) -> Result<(), QueueError> {
        self.mutate(|b| b.review(sid, id, delivered))
    }

    pub fn reassign(&self, from: &str, to: &str) -> Result<(), QueueError> {
        self.mutate(|b| b.reassign(from, to))
    }

    pub fn plan_send<'a, I>(
        &self,
        selected: &[&str],
        states: I,
        hooks_ok: impl QueueHooks,
    ) -> SendPlan
    where
        I: IntoIterator<Item = SessionStatus<'a>>,
    {
        self.state
            .lock_ok()
            .book
            .plan_send(selected, states, hooks_ok)
    }

    pub fn plan_send_snapshot(
        &self,
        selected: &[&str],
        snap: &Snapshot,
        hooks_ok: impl QueueHooks,
    ) -> SendPlan {
        self.state
            .lock_ok()
            .book
            .plan_send_snapshot(selected, snap, hooks_ok)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claude::AgentId;
    use crate::panel::{Pending, ProjectView, Source};

    pub(super) fn sv(id: &str, agent: AgentId, state: SessionState, pending: bool) -> SessionView {
        SessionView {
            session_id: id.into(),
            agent,
            cwd: "/tmp/p".into(),
            name: None,
            state,
            turn: TurnEvidence::default(),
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
    fn fin_visible_codex_mantiene_la_cola_en_espera() {
        use crate::panel::{ProjectRoot, SessionBook};
        use crate::sessions::PaneProc;

        let mut panel = SessionBook::new();
        panel.set_projects(vec![ProjectRoot {
            id: "p".into(),
            path: "/tmp/p".into(),
        }]);
        panel.apply_fg(
            &[PaneProc {
                session: "p-0".into(),
                command: "codex".into(),
            }],
            100,
        );
        panel.set_codex_done(&["p-0".into()], 200);
        let mut snap = panel.snapshot();
        let visible = &snap.projects[0].sessions[0];
        let sid = "fg:codex:p-0";
        assert_eq!(visible.state, SessionState::Done);
        assert!(!view_eligible(visible));
        snap.projects[0]
            .sessions
            .push(sv("cx-hook", AgentId::Codex, SessionState::Done, false));

        let plan = plan_send_snapshot(&[sid, "cx-hook"], &snap, true);
        assert_eq!(plan.now, ["cx-hook"]);
        assert_eq!(plan.queued, [sid]);

        let mut book = QueueBook::new();
        book.enqueue(sid, "pendiente").unwrap();
        book.enqueue("cx-hook", "listo").unwrap();
        let ds = book.on_snapshot(&snap, true);
        assert_eq!(ds.len(), 1);
        assert_eq!(ds[0].session_id, "cx-hook");
        let pending = book.queue(sid).unwrap();
        assert!(!pending.in_flight);
        assert_eq!(pending.items[0].text, "pendiente");
    }

    #[test]
    fn solo_se_planifica_y_despacha_para_el_agente_con_hooks() {
        use crate::panel_driver::{AgentHooks, HooksState, Link, PanelStatus};
        let mut agents = AgentHooks::from_config([
            (AgentId::Claude, HooksState::Installed),
            (AgentId::Codex, HooksState::Missing),
        ]);
        agents.set_support(AgentId::Claude, true);
        agents.set_support(AgentId::Codex, true);
        let status = PanelStatus {
            agents,
            hooks: HooksState::Installed,
            link: Link::Up {
                hooks: true,
                busy: false,
            },
        };
        let mut snap = Snapshot {
            rev: 1,
            projects: vec![ProjectView {
                id: "p".into(),
                state: Some(SessionState::Working),
                since_ms: Some(0),
                sessions: vec![
                    sv("a", AgentId::Claude, SessionState::Working, false),
                    sv("b", AgentId::Codex, SessionState::Working, false),
                ],
            }],
            external: vec![],
        };
        let plan = plan_send_snapshot(&["a", "b"], &snap, &status);
        assert_eq!(plan.queued, ["a"]);
        assert_eq!(
            plan.skipped,
            [Skipped {
                session_id: "b".into(),
                reason: SkipReason::HooksDisabled
            }]
        );
        let mut book = QueueBook::new();
        for session in &mut snap.projects[0].sessions {
            session.state = SessionState::Done;
            book.enqueue(&session.session_id, "pendiente").unwrap();
        }
        let ds = book.on_snapshot(&snap, &status);
        assert_eq!(ds.len(), 1);
        assert_eq!(ds[0].session_id, "a");
        let pending = book.queue("b").unwrap();
        assert!(pending.paused && !pending.in_flight);
        assert_eq!(pending.items[0].text, "pendiente");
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
        book.begin_immediate("s1", "directo").unwrap();
        for i in 0..MAX_ITEMS_PER_SESSION {
            book.enqueue("s3", &format!("p{i}")).unwrap();
        }
        let states = [
            SessionStatus::new("s1", AgentId::Claude, SessionState::Done, false),
            SessionStatus::new("s2", AgentId::Claude, SessionState::Done, false),
            SessionStatus::new("s3", AgentId::Claude, SessionState::Working, false),
            SessionStatus::new("s4", AgentId::Claude, SessionState::WaitingInput, false),
            SessionStatus::new("s5", AgentId::Claude, SessionState::Ended, false),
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

    pub(super) fn snapshot(view: &SessionView) -> Snapshot {
        Snapshot {
            rev: 1,
            projects: vec![ProjectView {
                id: "proyecto".into(),
                state: Some(view.state),
                since_ms: None,
                sessions: vec![view.clone()],
            }],
            external: vec![],
        }
    }

    pub(super) fn turn(view: &mut SessionView, seq: u64, started: bool, prompt: Option<&str>) {
        view.state = if started {
            SessionState::Working
        } else {
            SessionState::Done
        };
        view.turn = TurnEvidence {
            seq,
            started,
            prompt: prompt.map(prompt_hash),
            ..Default::default()
        };
    }

    #[test]
    fn cola_despacha_en_orden_uno_por_transicion_y_se_detiene_al_pausar() {
        let mut book = QueueBook::new();
        let id1 = book.enqueue("s1", "uno").unwrap();
        let id2 = book.enqueue("s1", "dos").unwrap();
        let id3 = book.enqueue("s1", "tres").unwrap();
        let mut view = sv("s1", AgentId::Claude, SessionState::Done, false);
        let first = book.on_snapshot(&snapshot(&view), true);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].item.id, id1);
        assert_eq!(book.queue_len("s1"), 3);
        assert!(book.is_in_flight("s1"));
        assert!(book.on_snapshot(&snapshot(&view), true).is_empty());

        book.confirm_dispatch("s1", id1, &view).unwrap();
        turn(&mut view, 1, true, Some("uno"));
        assert!(book.on_snapshot(&snapshot(&view), true).is_empty());
        assert!(book.on_snapshot(&snapshot(&view), true).is_empty());
        turn(&mut view, 2, false, None);
        let second = book.on_snapshot(&snapshot(&view), true);
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].item.id, id2);

        book.confirm_dispatch("s1", id2, &view).unwrap();
        assert!(book.set_paused("s1", true));
        turn(&mut view, 3, true, Some("dos"));
        assert!(book.on_snapshot(&snapshot(&view), true).is_empty());
        turn(&mut view, 4, false, None);
        assert!(book.on_snapshot(&snapshot(&view), true).is_empty());
        assert_eq!(
            book.items("s1"),
            vec![Item {
                id: id3,
                text: "tres".into()
            }]
        );

        assert!(book.set_paused("s1", false));
        let third = book.on_snapshot(&snapshot(&view), true);
        assert_eq!(third.len(), 1);
        assert_eq!(third[0].item.id, id3);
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
        assert_eq!(book.queue_len("s1"), 2);
        assert!(book.is_paused("s1"));
        // Un Working sin evidencia de turno no libera un despacho.
        assert_eq!(book.on_state("s1", SessionState::Working, false), None);
        assert!(book.is_in_flight("s1"));
        assert_eq!(book.on_state("s1", SessionState::Done, false), None);
    }

    #[test]
    fn abort_dispatch_con_cola_llena_no_duplica_ni_permite_resultados_tardios() {
        let mut book = QueueBook::new();
        for i in 0..MAX_ITEMS_PER_SESSION {
            book.enqueue("s1", &format!("texto {i}")).unwrap();
        }
        let old = book.on_state("s1", SessionState::Done, false).unwrap().item;
        assert!(book.queue("s1").unwrap().can_write(old.id));
        assert_eq!(book.enqueue("s1", "extra"), Err(QueueError::Full));
        assert_eq!(book.begin_immediate("s1", "otro"), Err(QueueError::Busy));
        assert_eq!(
            book.edit_item("s1", old.id, "cambio"),
            Err(QueueError::Busy)
        );
        assert!(!book.move_item("s1", 1, 0));
        assert!(!book.move_item("s1", 0, 1));
        assert!(!book.remove_item("s1", old.id));
        assert!(book.abort_dispatch("s1", old.clone()));
        assert!(book.is_paused("s1"));
        assert!(!book.is_in_flight("s1"));
        assert_eq!(book.queue_len("s1"), MAX_ITEMS_PER_SESSION);
        assert!(book.on_state("s1", SessionState::Done, false).is_none());

        book.set_paused("s1", false);
        let new = book.on_state("s1", SessionState::Done, false).unwrap().item;
        assert_ne!(new.id, old.id);
        assert_eq!(new.text, old.text);
        assert!(!book.abort_dispatch("s1", old.clone()));
        assert!(!book.queue("s1").unwrap().can_write(old.id));
        assert!(book.queue("s1").unwrap().can_write(new.id));
        let view = sv("s1", AgentId::Claude, SessionState::Done, false);
        assert_eq!(
            book.confirm_dispatch("s1", old.id, &view),
            Err(QueueError::NotFound)
        );
        assert_eq!(
            book.uncertain_dispatch("s1", old.id),
            Err(QueueError::NotFound)
        );
        book.confirm_dispatch("s1", new.id, &view).unwrap();
        assert!(!book.abort_dispatch("s1", new));
    }

    #[test]
    fn codex_no_confirma_sin_pid_verificable() {
        for pid in [None, Some(0), Some(1)] {
            let mut before = sv("s", AgentId::Codex, SessionState::Done, false);
            before.pid = pid;
            let mut book = QueueBook::new();
            let d = book.begin_immediate("s", "uno").unwrap();
            assert_eq!(
                book.confirm_dispatch("s", d.item.id, &before),
                Err(QueueError::BadSession)
            );
            assert!(book.queue("s").unwrap().unconfirmed());
        }
    }

    #[test]
    fn interrupcion_antes_del_acuse_impide_consumir_un_done_posterior() {
        let before = sv("s", AgentId::Codex, SessionState::Done, false);
        let mut failure = before.clone();
        failure.state = SessionState::Error;
        let mut done = before.clone();
        turn(&mut done, 7, false, Some("uno"));
        done.turn.turn_id = Some([3; 32]);
        let mut missing = snapshot(&before);
        missing.projects.clear();
        for (interruption, hooks) in [
            (snapshot(&failure), true),
            (missing, true),
            (snapshot(&before), false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let store = QueueStore::open(dir.path());
            let d = store.begin_immediate("s", "uno").unwrap();
            store.enqueue("s", "dos").unwrap();
            assert!(store
                .try_on_snapshot(&interruption, hooks)
                .unwrap()
                .is_empty());
            assert!(!store.resume_all().unwrap());
            assert_eq!(store.set_paused("s", false), Err(QueueError::Busy));
            assert!(store
                .try_on_snapshot(&snapshot(&done), true)
                .unwrap()
                .is_empty());
            // Si no llegó a escribirse, todavía se distingue el rechazo total.
            let mut rejected = store.snapshot();
            assert!(rejected.abort_dispatch("s", d.item.clone()));
            assert!(!rejected.queue("s").unwrap().unconfirmed());
            assert_eq!(
                store.confirm_dispatch("s", d.item.id, &before),
                Err(QueueError::BadSession)
            );
            assert!(store
                .try_on_snapshot(&snapshot(&done), true)
                .unwrap()
                .is_empty());
            for q in [
                store.queue("s").unwrap(),
                QueueStore::open(dir.path()).queue("s").unwrap(),
            ] {
                assert!(q.paused && q.unconfirmed());
                assert_eq!(q.items[0], d.item);
                assert_eq!(q.len(), 2);
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn al_salir_se_desbloquea_aunque_otro_descriptor_siga_abierto() {
        let dir = tempfile::tempdir().unwrap();
        let inherited = {
            let guard = QueueStore::lock_writer(dir.path()).unwrap();
            assert!(QueueStore::lock_writer(dir.path()).is_err());
            guard.0.try_clone().unwrap()
        };
        let _next = QueueStore::lock_writer(dir.path()).unwrap();
        drop(inherited);
    }

    #[test]
    fn dos_ventanas_no_pisan_las_colas_de_la_otra() {
        let dir = tempfile::tempdir().unwrap();
        let open = || QueueStore::open(dir.path());
        let first = open();
        let other = open();
        first.enqueue("a", "uno").unwrap();
        assert_eq!(other.enqueue("b", "dos"), Err(QueueError::Persistence));
        assert!(other.snapshot().is_empty());
        let next = open();
        next.enqueue("b", "dos").unwrap();
        assert_eq!(
            first.begin_immediate("c", "tres"),
            Err(QueueError::Persistence)
        );
        let saved = open();
        assert_eq!(saved.queue("a").unwrap().items[0].text, "uno");
        assert_eq!(saved.queue("b").unwrap().items[0].text, "dos");
        assert!(saved.queue("c").is_none());
    }

    #[test]
    fn dos_almacenes_concurrentes_solo_publican_el_guardado_ganador() {
        let dir = tempfile::tempdir().unwrap();
        let a = QueueStore::open(dir.path());
        let b = QueueStore::open(dir.path());
        let start = std::sync::Barrier::new(2);
        let (a, b) = std::thread::scope(|s| {
            let task = s.spawn(|| {
                start.wait();
                a.enqueue("a", "uno")
            });
            start.wait();
            let b = b.enqueue("b", "dos");
            (task.join().unwrap(), b)
        });
        assert_ne!(a.is_ok(), b.is_ok());
        let saved = QueueStore::open(dir.path());
        assert_eq!(saved.queue("a").is_some(), a.is_ok());
        assert_eq!(saved.queue("b").is_some(), b.is_ok());
    }

    #[test]
    fn cerrar_varias_colas_es_una_sola_operacion() {
        let dir = tempfile::tempdir().unwrap();
        let store = QueueStore::open(dir.path());
        let ids = ["a".to_string(), "b".to_string()];
        for sid in &ids {
            store.enqueue(sid, "texto").unwrap();
        }
        let before = store.snapshot();
        let tmp = dir.path().join(format!("{FILE}.tmp"));
        std::fs::create_dir(&tmp).unwrap();
        for action in [CloseAction::Keep, CloseAction::Discard] {
            assert_eq!(
                store.close_sessions(&ids, action),
                Err(QueueError::Persistence)
            );
            assert_eq!(store.snapshot(), before);
            assert_eq!(QueueStore::open(dir.path()).total_items(), 2);
        }
        std::fs::remove_dir(tmp).unwrap();
        store.close_sessions(&ids, CloseAction::Keep).unwrap();
        assert!(ids.iter().all(|sid| store.is_paused(sid)));
        store.close_sessions(&ids, CloseAction::Discard).unwrap();
        assert_eq!(QueueStore::open(dir.path()).total_items(), 0);
    }

    #[test]
    fn ac4_cerrar_sesion_descarta_o_conserva_cola() {
        let mut book = QueueBook::new();
        book.enqueue("s1", "uno").unwrap();
        book.enqueue("s1", "dos").unwrap();
        book.on_state("s1", SessionState::Done, false).unwrap();
        assert!(book.is_in_flight("s1"));

        // El prompt en curso se conserva para revisión al cerrar.
        book.drop_session("s1", true);
        assert_eq!(book.queue_len("s1"), 2);
        assert!(book.queue("s1").unwrap().unconfirmed());
        assert!(book.is_paused("s1"));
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
        assert!(book.resume_all());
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
            SessionStatus::new("done", AgentId::Claude, SessionState::Done, false),
            SessionStatus::new("done_pend", AgentId::Claude, SessionState::Done, true),
            SessionStatus::new("work", AgentId::Claude, SessionState::Working, false),
            SessionStatus::new(
                "perm",
                AgentId::Claude,
                SessionState::WaitingPermission,
                true,
            ),
            SessionStatus::new("wait", AgentId::Claude, SessionState::WaitingInput, false),
            SessionStatus::new("err", AgentId::Claude, SessionState::Error, false),
            SessionStatus::new("end", AgentId::Claude, SessionState::Ended, false),
            SessionStatus::new("unk", AgentId::Claude, SessionState::Unknown, false),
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

#[cfg(test)]
mod recovery_tests;
