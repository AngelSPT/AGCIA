//! Estado y config de la app (architecture §2): `state.json` (escritura atómica, versión de esquema,
//! tolerante a campos desconocidos) y `config.toml`. Sin dependencias de UI.
//!
//! Directorio: `AGM_STATE_DIR` si está definida (pruebas); si no `%APPDATA%\agm` (Windows) o `~/.config/agm`.
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Versión actual del esquema de `state.json`. Una versión mayor se trata como ilegible (se aparta como `.bad`).
pub const SCHEMA_VERSION: u32 = 3;

/// Un panel de una pestaña (v3): id en el árbol, sesión tmux y proveedor (`kind`) o shell.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PaneState {
    pub id: u32,
    pub session: String,
    pub kind: String,
    /// Story 177: ID exacto elegido en Historial o comprobado para este proceso.
    /// Se guarda junto al proveedor y la sesión tmux, nunca el argv ni el texto de la conversación.
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_conversation_id"
    )]
    pub conversation_id: Option<String>,
    /// Story 115 (FR-91, S222): nombre puesto por el usuario a la fila de la lista de terminales. Solo etiqueta: la sesión
    /// tmux no cambia. Aditivo (`state.json` anteriores cargan igual); un valor inválido se descarta.
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_label"
    )]
    pub label: Option<String>,
    /// Story 115: número mostrado de la fila («bash 1 | bash 3»); `None` = el de la sesión (n + 1). Solo etiqueta.
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_num"
    )]
    pub num: Option<u32>,
}

/// No recortar ni normalizar: solo el identificador original identifica la conversación.
/// Un campo de tipo incorrecto no debe invalidar el layout entero.
fn lenient_conversation_id<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<String>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_str()
        .filter(|id| crate::history::valid_id(id))
        .map(str::to_owned))
}

/// Árbol de divisiones (v3). `axis`: `h` = lado a lado, `v` = apilados. `ratio` en millonésimas (0..=1_000_000):
/// entero para que el estado sea comparable (`Eq`) y la ida y vuelta, exacta.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum NodeState {
    Leaf {
        id: u32,
    },
    Split {
        axis: String,
        #[serde(deserialize_with = "lenient_ratio")]
        ratio: u32,
        a: Box<NodeState>,
        b: Box<NodeState>,
    },
}

/// `ratio` tolerante: cualquier número (negativo, enorme, decimal) se acota a 0..=1_000_000 en vez de invalidar
/// todo el `state.json`.
fn lenient_ratio<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    let v = f64::deserialize(d)?;
    Ok(if v.is_nan() {
        500_000
    } else {
        v.clamp(0., 1_000_000.).round() as u32
    })
}

/// Layout tolerante: se lee como JSON en bruto (sin recursión, así un árbol absurdamente profundo no tumba la
/// carga del resto del estado) y se interpreta aparte. Si no se puede interpretar (profundidad > límite de
/// `serde_json`, tipos erróneos…) queda un layout vacío que `Layout::import` rechaza: esa pestaña acaba con un
/// único panel y un aviso, y el resto del estado se conserva.
fn lenient_layout<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<LayoutState>, D::Error> {
    let raw: Option<Box<serde_json::value::RawValue>> = Option::deserialize(d)?;
    Ok(raw.map(|r| {
        serde_json::from_str::<LayoutState>(r.get()).unwrap_or_else(|_| LayoutState {
            root: NodeState::Leaf { id: 0 },
            focus: 0,
            next: 0,
            panes: vec![],
            maximized: None,
        })
    }))
}

/// `file` tolerante (story 14): un valor que no sea cadena (a mano, de otra versión) se descarta en vez de invalidar
/// todo el `state.json`.
fn lenient_file<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_str().map(String::from).filter(|s| !s.is_empty()))
}

/// Longitud máxima (en caracteres) de un nombre de pestaña o terminal (story 115).
pub const MAX_LABEL_CHARS: usize = 40;

/// Nombre de usuario normalizado (story 115): sin caracteres de control, recortado y acotado a [`MAX_LABEL_CHARS`];
/// vacío = `None` (volver al nombre por defecto).
pub fn sanitize_label(s: &str) -> Option<String> {
    let t: String = s
        .chars()
        .filter(|c| !c.is_control() && !is_format_char(*c))
        .collect();
    let t: String = t.trim().chars().take(MAX_LABEL_CHARS).collect();
    let t = t.trim().to_string();
    (!t.is_empty()).then_some(t)
}

/// Caracteres de formato invisibles (bidi U+202A–202E y U+2066–2069, marcas U+200B–200F, U+2028/2029, U+FEFF, U+061C): pueden
/// invertir o esconder texto de la pestaña.
fn is_format_char(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200B}'..='\u{200F}' | '\u{2028}' | '\u{2029}' | '\u{FEFF}' | '\u{061C}')
}

/// `num` tolerante (story 115): entero acotado a 1..=999; otra cosa se descarta.
fn lenient_num<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<u32>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_u64().map(|x| x.clamp(1, 999) as u32))
}

/// `name`/`label` tolerante (story 115): una cadena se normaliza; cualquier otra cosa se descarta sin invalidar el estado.
fn lenient_label<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_str().and_then(sanitize_label))
}

/// `files` tolerante (story 133): si no parsea como `FilesState`, se descarta (sin lista).
fn lenient_files<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<crate::openfiles::FilesState>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(v).ok())
}

/// Número de colores de pestaña por tema (`Theme::tab_colors`, story 115).
pub const TAB_COLORS: usize = 8;

/// `color` tolerante (story 115): índice 0..8 en `Theme::tab_colors`; otro valor se descarta (sin color).
fn lenient_color<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<u8>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_u64()
        .filter(|x| (*x as usize) < TAB_COLORS)
        .map(|x| x as u8))
}

/// `split` tolerante (story 57): solo se acepta un número finito dentro de (0, 1); otra cosa se descarta.
fn lenient_frac<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<f32>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_f64()
        .filter(|x| x.is_finite() && *x > 0. && *x < 1.)
        .map(|x| x as f32))
}

/// `tree_w` tolerante (story 57): número finito y positivo (px lógicos); la UI lo acota a [160, 50 % de la ventana].
fn lenient_px<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<f32>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_f64()
        .filter(|x| x.is_finite() && *x > 0. && *x < 100_000.)
        .map(|x| x as f32))
}

/// `maximized` tolerante (story 56): solo un entero sin signo; cualquier otra cosa se descarta (no invalida el layout).
fn lenient_id<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<u32>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_u64().and_then(|x| u32::try_from(x).ok()))
}

/// Layout de una pestaña (v3): árbol, panel con foco, contador de ids y los paneles.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutState {
    pub root: NodeState,
    pub focus: u32,
    pub next: u32,
    pub panes: Vec<PaneState>,
    /// Story 56 (FR-36): panel maximizado (zoom de la UI; el árbol no cambia). Aditivo: ausente = ninguno; un id que no
    /// existe o un valor no numérico se ignoran. Sin subir `SCHEMA_VERSION`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_id"
    )]
    pub maximized: Option<u32>,
}

/// Tamaño y posición de la ventana (v3). Con `maximized`, `x/y/w/h` son los de restauración. Con `phys` son píxeles
/// FÍSICOS del escritorio virtual (válidos entre monitores con DPI distinto); sin él (estado escrito antes del fix
/// de la 10) son lógicos con el DPI de la ventana de entonces y se interpretan con el del monitor principal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowState {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub maximized: bool,
    pub phys: bool,
}

/// Pestaña de proyecto (v2+): lo necesario para reabrirla y reengancharse a su sesión tmux.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TabState {
    pub project: String,
    pub cwd: String,
    pub origin: String,
    pub session: String,
    pub cmd: String,
    /// v3: paneles y divisiones. `None` = un único panel (la sesión de la pestaña).
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_layout"
    )]
    pub layout: Option<LayoutState>,
    /// v3: archivo abierto en el visor (hueco que usa la story 14), ruta en el sistema de la pestaña.
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_file"
    )]
    pub file: Option<String>,
    /// Story 57 (S90): proporción visor↔terminal de la pestaña (fracción del ancho para el visor, 0..1). Aditivo:
    /// ausente = proporción por defecto; un valor no numérico o fuera de rango se descarta.
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_frac"
    )]
    pub split: Option<f32>,
    /// Story 115 (FR-91, S222): nombre de la pestaña puesto por el usuario (`None` = el de la carpeta). Solo se muestra: la
    /// sesión tmux y `project` no cambian.
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_label"
    )]
    pub name: Option<String>,
    /// Story 115: color de la pestaña = índice en `Theme::tab_colors` (0..8); `None` = sin color.
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_color"
    )]
    pub color: Option<u8>,
    /// Story 133 (FR-97, S314): archivos abiertos de la pestaña. Aditivo: ausente (state.json antiguo) = sin lista; un valor
    /// malformado se descarta sin invalidar el estado.
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_files"
    )]
    pub files: Option<crate::openfiles::FilesState>,
}

/// Preferencias de la vista «Uso de IA y trabajo» (story 64, S122): tab y rango. Aditivas y tolerantes: un valor no
/// reconocido se descarta (la UI usa el valor por defecto) en lugar de invalidar el `state.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UsagePrefs {
    pub tab: String,
    pub range: String,
}

fn lenient_usage<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<UsagePrefs>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    let get = |k: &str| {
        v.get(k)
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .chars()
            .take(16)
            .collect::<String>()
    };
    Ok(v.is_object().then(|| UsagePrefs {
        tab: get("tab"),
        range: get("range"),
    }))
}

/// Terminal único del formato v1 (story 07); solo se lee, para migrar a `tabs` (v2).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TermState {
    pub socket: String,
    pub session: String,
    pub cwd: String,
    pub cmd: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub version: u32,
    pub socket: String,
    /// Pestañas en orden de aparición.
    pub tabs: Vec<TabState>,
    pub active: usize,
    /// v3: el árbol de archivos está oculto (por defecto visible).
    pub tree_hidden: bool,
    /// v3: tamaño y posición de la ventana.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowState>,
    /// Story 23: «No volver a preguntar» al cerrar una pestaña con un proceso en primer plano. Solo se escribe si es
    /// `true`: un `state.json` del MVP se lee y se vuelve a guardar igual, sin campos nuevos.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub skip_close_confirm: bool,
    /// Story 23 (S43): pestañas cerradas con `Ctrl+Shift+K` (sin terminar sus sesiones), con su layout completo, para
    /// restaurarlas al reabrir la misma carpeta. Solo se escribe si no está vacía.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub detached: Vec<TabState>,
    /// Story 57 (S93): ancho del árbol de archivos en px lógicos, global por ventana. Solo se escribe si se ha
    /// cambiado: un `state.json` anterior se lee y se vuelve a guardar igual.
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_px"
    )]
    pub tree_w: Option<f32>,
    /// Story 64 (S122): tab y rango de la vista «Uso de IA y trabajo». Solo se escribe si el usuario la ha usado.
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_usage"
    )]
    pub usage: Option<UsagePrefs>,
    /// Solo v1: se migra a `tabs` al cargar y no se vuelve a escribir.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub term: Option<TermState>,
}

impl Default for State {
    fn default() -> Self {
        State {
            version: SCHEMA_VERSION,
            socket: String::new(),
            tabs: Vec::new(),
            active: 0,
            tree_hidden: false,
            window: None,
            skip_close_confirm: false,
            detached: Vec::new(),
            tree_w: None,
            usage: None,
            term: None,
        }
    }
}

/// Opciones del usuario (`config.toml`); todo opcional. Se construye con [`crate::settings::load_config_checked`]
/// (validación campo a campo, story 103).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Config {
    pub cmd: Option<String>,
    pub cwd: Option<String>,
    pub socket: Option<String>,
    pub session: Option<String>,
    /// Distro de WSL (por defecto `Ubuntu`).
    pub distro: Option<String>,
    /// Story 58 (FR-43 b): ajuste de línea por defecto también en archivos de código. Los `.md`, `.txt` y sin extensión
    /// siempre parten ajustados; `Alt+Z` lo conmuta por archivo. Ausente = `false`.
    pub wrap_default_code: Option<bool>,
    /// Story 103 (FR-83): tema. `None` = ausente (Oscuro); un nombre desconocido ya llega como `Some(Dark)` con aviso.
    pub theme: Option<agm_theme::ThemeId>,
    /// Tamaño de fuente del terminal, 8–32 px (la aplicación del zoom es la story 105).
    pub font_px: Option<u32>,
    /// Arrastrar y soltar activado.
    pub dnd: Option<bool>,
    /// Ocultar los archivos ignorados en el árbol.
    pub hide_ignored: Option<bool>,
    /// Story 157 (FR-112, S336): pedir confirmación al pegar texto multilínea. Ausente = `true` (valor seguro); un valor
    /// inválido ya llega como `None` con aviso. Úsese [`Config::paste_confirm_on`].
    pub paste_confirm: Option<bool>,
    /// Patrones glob de nombres a ocultar en el árbol (solo los válidos).
    pub hidden_patterns: Option<Vec<String>>,
    /// Story 124: `[projects."<ruta>"] hidden_patterns` — patrones ocultos por proyecto. La clave es la ruta canónica
    /// plegada ([`crate::settings::project_fold`]); solo hay patrones válidos.
    pub projects: std::collections::BTreeMap<String, Vec<String>>,
    /// Sección `[keys]`: id de comando -> atajo (solo los parseables; la reasignación es la story 107).
    pub keys: std::collections::BTreeMap<String, String>,
}

impl Config {
    /// `paste_confirm` efectivo: `true` salvo que el usuario lo desactive explícitamente.
    pub fn paste_confirm_on(&self) -> bool {
        self.paste_confirm.unwrap_or(true)
    }
}

/// Directorio de estado/config.
pub fn state_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("AGM_STATE_DIR").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(d));
    }
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("agm"))
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".config/agm"))
    }
}

pub fn state_path(dir: &Path) -> PathBuf {
    dir.join("state.json")
}

/// Resultado de cargar: el estado y, si el fichero era inservible, dónde quedó la copia `.bad`.
#[derive(Debug)]
pub struct Loaded {
    pub state: State,
    /// Había un `state.json` válido (aunque tenga `tabs` vacío): sin él es el primer arranque.
    pub existed: bool,
    pub bad_copy: Option<PathBuf>,
}

/// Carga `state.json`. Nunca falla ni entra en pánico: ausente = vacío; corrupto o de versión futura =
/// vacío y el original se renombra a `state.json.bad` (el siguiente guardado crea uno válido).
pub fn load(dir: &Path) -> Loaded {
    let p = state_path(dir);
    let Ok(bytes) = std::fs::read(&p) else {
        return Loaded {
            state: State::default(),
            existed: false,
            bad_copy: None,
        };
    };
    match serde_json::from_slice::<State>(&bytes) {
        Ok(s) if s.version <= SCHEMA_VERSION => Loaded {
            state: migrate(s),
            existed: true,
            bad_copy: None,
        },
        _ => {
            let bad = free_bad_path(dir);
            let bad_copy = std::fs::rename(&p, &bad).ok().map(|_| bad);
            Loaded {
                state: State::default(),
                existed: false,
                bad_copy,
            }
        }
    }
}

/// v1 -> v2 -> v3. v1: el terminal único pasa a ser la primera pestaña (y su socket el global). v2 -> v3: sin
/// layout (cada pestaña = un panel), árbol visible y sin posición de ventana: son los valores por defecto.
pub fn migrate(mut s: State) -> State {
    if s.version < 2 {
        if let Some(t) = s.term.take() {
            if s.tabs.is_empty() && !t.session.is_empty() {
                let project = t
                    .session
                    .rsplit_once('-')
                    .map(|x| x.0)
                    .filter(|p| !p.is_empty())
                    .unwrap_or(&t.session)
                    .to_string();
                let origin = t.cwd.clone();
                s.tabs.push(TabState {
                    project,
                    cwd: t.cwd,
                    origin,
                    session: t.session,
                    cmd: t.cmd,
                    ..Default::default()
                });
            }
            if s.socket.is_empty() {
                s.socket = t.socket;
            }
        }
    }
    s.version = SCHEMA_VERSION;
    s.term = None;
    s
}

/// Primer nombre libre para apartar un `state.json` ilegible: `.bad`, `.bad.1`, `.bad.2`… (no se pisa el anterior).
fn free_bad_path(dir: &Path) -> PathBuf {
    free_bad_path_for(dir, "state.json")
}

/// Como [`free_bad_path`] para cualquier fichero de estado (`folders.json`…).
pub fn free_bad_path_for(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(format!("{name}.bad"));
    if !first.exists() {
        return first;
    }
    (1..)
        .map(|i| dir.join(format!("{name}.bad.{i}")))
        .find(|p| !p.exists())
        .unwrap()
}

/// Escritura atómica compartida (`state.json`, `folders.json`): escribe `<nombre>.tmp`, sincroniza a disco y
/// renombra sobre `<nombre>`. Un corte antes del rename deja el fichero previo intacto (nunca truncado).
pub fn write_atomic(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{name}.tmp"));
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, dir.join(name))
}

/// Guarda `state.json` de forma atómica ([`write_atomic`]).
pub fn save(dir: &Path, st: &State) -> std::io::Result<()> {
    let json = serde_json::to_vec_pretty(st).map_err(std::io::Error::other)?;
    write_atomic(dir, "state.json", &json)
}

/// Escritor de `state.json` en segundo plano (story 93, FR-77 AC4/AC5). La UI entrega un [`State`] ya clonado con
/// [`StateWriter::submit`] (sin E/S ni serialización en su hilo); un hilo propio lo serializa y lo escribe de forma
/// atómica ([`save`]). Coalescencia: si llegan varios estados mientras se escribe, solo se escribe el último. Nunca retiene
/// un `Mutex` de UI: solo toca su propio `Mutex` de relevo, y solo para intercambiar el estado pendiente.
pub struct StateWriter {
    inner: std::sync::Arc<WriterInner>,
}

struct WriterInner {
    dir: PathBuf,
    slot: std::sync::Mutex<WriterSlot>,
    cv: std::sync::Condvar,
    log: Box<dyn Fn(String) + Send + Sync>,
}

#[derive(Default)]
struct WriterSlot {
    pending: Option<State>,
    busy: bool,
    closed: bool,
    started: bool,
}

/// Tope de espera del guardado final al cerrar (story 93).
pub const FLUSH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

impl StateWriter {
    pub fn new(dir: &Path, log: impl Fn(String) + Send + Sync + 'static) -> Self {
        StateWriter {
            inner: std::sync::Arc::new(WriterInner {
                dir: dir.to_path_buf(),
                slot: Default::default(),
                cv: Default::default(),
                log: Box::new(log),
            }),
        }
    }

    /// Encola `st` (sustituye a cualquier estado aún no escrito). No bloquea en E/S.
    pub fn submit(&self, st: State) {
        use crate::diag::LockOk;
        let mut g = self.inner.slot.lock_ok();
        g.pending = Some(st);
        if !g.started {
            g.started = true;
            let inner = self.inner.clone();
            if std::thread::Builder::new()
                .name("agm-state-writer".into())
                .spawn(move || inner.run())
                .is_err()
            {
                g.started = false;
                // Sin hilo: último recurso, escribir aquí (nunca perder el estado).
                if let Some(st) = g.pending.take() {
                    drop(g);
                    self.inner.write(&st);
                }
                return;
            }
        }
        drop(g);
        self.inner.cv.notify_all();
    }

    /// Espera (hasta `timeout`) a que no quede nada pendiente ni en escritura. `true` = todo en disco.
    pub fn flush(&self, timeout: std::time::Duration) -> bool {
        use crate::diag::LockOk;
        let deadline = std::time::Instant::now() + timeout;
        let mut g = self.inner.slot.lock_ok();
        while g.pending.is_some() || g.busy {
            let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) else {
                return false;
            };
            g = match self.inner.cv.wait_timeout(g, left) {
                Ok((g, _)) => g,
                Err(p) => p.into_inner().0,
            };
        }
        true
    }
}

impl Drop for StateWriter {
    fn drop(&mut self) {
        use crate::diag::LockOk;
        self.flush(FLUSH_TIMEOUT);
        self.inner.slot.lock_ok().closed = true;
        self.inner.cv.notify_all();
    }
}

impl WriterInner {
    fn write(&self, st: &State) {
        if let Err(e) = save(&self.dir, st) {
            (self.log)(format!("no se pudo guardar state.json: {e}"));
        }
    }

    fn run(&self) {
        use crate::diag::LockOk;
        loop {
            let st = {
                let mut g = self.slot.lock_ok();
                loop {
                    if let Some(st) = g.pending.take() {
                        g.busy = true;
                        break st;
                    }
                    if g.closed {
                        return;
                    }
                    g = match self.cv.wait(g) {
                        Ok(g) => g,
                        Err(p) => p.into_inner(),
                    };
                }
            };
            self.write(&st);
            self.slot.lock_ok().busy = false;
            self.cv.notify_all();
        }
    }
}

/// Carga `config.toml`; ausente o inválido = valores por defecto (no es fatal). Delega en
/// [`crate::settings::load_config_checked`] y descarta los avisos.
pub fn load_config(dir: &Path) -> Config {
    crate::settings::load_config_checked(dir).0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("agm-state-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn writer_coalesce_gana_el_ultimo_y_flush_garantiza_disco() {
        let d = tmpdir("writer");
        let w = StateWriter::new(&d, |_| {});
        for i in 0..200usize {
            w.submit(State {
                active: i,
                ..Default::default()
            });
        }
        assert!(w.flush(FLUSH_TIMEOUT));
        assert_eq!(load(&d).state.active, 199, "gana el último");
        assert!(!d.join("state.json.tmp").exists());
        // cierre inmediato: Drop espera el último estado
        w.submit(State {
            active: 7,
            ..Default::default()
        });
        drop(w);
        assert_eq!(load(&d).state.active, 7);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn submit_de_un_layout_grande_no_hace_io_en_el_hilo_llamador() {
        let d = tmpdir("writer-big");
        let w = StateWriter::new(&d, |_| {});
        let big = State {
            tabs: (0..400)
                .map(|i| TabState {
                    session: format!("s-{i}"),
                    cwd: format!("/home/u/{i}"),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        w.submit(big.clone()); // arranca el hilo (no se mide)
        w.flush(FLUSH_TIMEOUT);
        let t = std::time::Instant::now();
        w.submit(big);
        let el = t.elapsed();
        assert!(el.as_millis() < 16, "submit tardó {el:?}");
        assert!(w.flush(FLUSH_TIMEOUT));
        assert_eq!(load(&d).state.tabs.len(), 400);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn los_desacoplados_sobreviven_al_reinicio_via_escritor() {
        use crate::model::{Tab, Workspace};
        let d = tmpdir("detached");
        let mut w = Workspace::default();
        w.remember_detached(&Tab {
            session: "p-1".into(),
            cwd: "/home/u/p".into(),
            ..Default::default()
        });
        let sw = StateWriter::new(&d, |_| {});
        sw.submit(w.to_state("agm"));
        drop(sw); // cierre: espera con tope
        let mut w2 = Workspace::from_state(&load(&d).state);
        assert_eq!(w2.detached.len(), 1);
        assert!(w2.take_detached("/home/u/p").is_some());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn write_atomic_reemplaza_sin_dejar_temporal_y_conserva_ante_fallo() {
        let d = tmpdir("wa");
        write_atomic(&d, "x.json", b"uno").unwrap();
        write_atomic(&d, "x.json", b"dos").unwrap();
        assert_eq!(std::fs::read(d.join("x.json")).unwrap(), b"dos");
        assert!(!d.join("x.json.tmp").exists());
        std::fs::create_dir(d.join("x.json.tmp")).unwrap(); // el temporal no se puede crear: corte simulado
        assert!(write_atomic(&d, "x.json", b"tres").is_err());
        assert_eq!(std::fs::read(d.join("x.json")).unwrap(), b"dos");
        std::fs::remove_dir_all(&d).ok();
    }

    fn sample() -> State {
        State {
            version: SCHEMA_VERSION,
            socket: "agm".into(),
            tabs: vec![TabState {
                project: "p".into(),
                cwd: "/x".into(),
                origin: "/x".into(),
                session: "p-0".into(),
                cmd: "claude".into(),
                ..Default::default()
            }],
            active: 0,
            tree_hidden: false,
            window: None,
            skip_close_confirm: false,
            detached: Vec::new(),
            tree_w: None,
            usage: None,
            term: None,
        }
    }

    #[test]
    fn story64_usage_es_aditivo_y_tolerante() {
        let s: State = serde_json::from_str(r#"{"version":3}"#).unwrap();
        assert!(s.usage.is_none());
        assert!(
            !serde_json::to_string(&s).unwrap().contains("usage"),
            "un estado sin uso no escribe el campo"
        );
        let s: State = serde_json::from_str(
            r#"{"version":3,"usage":{"tab":"work","range":"90d","futuro":1}}"#,
        )
        .unwrap();
        assert_eq!(
            s.usage,
            Some(UsagePrefs {
                tab: "work".into(),
                range: "90d".into()
            })
        );
        let back: State = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.usage, s.usage);
        // basura: no invalida el estado
        for bad in ["5", "\"x\"", "null", "[1]", r#"{"tab":3,"range":[]}"#] {
            let j = format!(r#"{{"version":3,"tabs":[{{"session":"p-0"}}],"usage":{bad}}}"#);
            let s: State = serde_json::from_str(&j).unwrap_or_else(|e| panic!("{bad}: {e}"));
            assert_eq!(s.tabs.len(), 1, "{bad}");
            if let Some(u) = s.usage {
                assert_eq!((u.tab.as_str(), u.range.as_str()), ("", ""), "{bad}");
            }
        }
    }

    #[test]
    fn story57_split_y_tree_w_son_aditivos_y_tolerantes() {
        // estado v1.1 sin los campos: valores por defecto, y no se escriben al volver a guardar
        let old = r#"{"version":3,"socket":"agm","tabs":[{"project":"p","cwd":"/x","origin":"/x","session":"p-0","cmd":"claude"}],"active":0}"#;
        let s: State = serde_json::from_str(old).unwrap();
        assert_eq!((s.tree_w, s.tabs[0].split), (None, None));
        let out = serde_json::to_string(&s).unwrap();
        assert!(!out.contains("tree_w") && !out.contains("split"), "{out}");
        // ida y vuelta con valores
        let mut s = sample();
        s.tree_w = Some(300.);
        s.tabs[0].split = Some(0.35);
        let back: State = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!((back.tree_w, back.tabs[0].split), (Some(300.), Some(0.35)));
        // valores hostiles: se descartan sin invalidar el fichero
        for bad in [r#""ancho""#, "-5", "0", "1.5", "null", "[1]"] {
            let j = format!(
                r#"{{"version":3,"tree_w":{bad},"tabs":[{{"session":"p-0","split":{bad}}}]}}"#
            );
            let s: State = serde_json::from_str(&j).unwrap();
            assert!(s.tabs[0].split.is_none(), "split {bad}");
            if bad != "1.5" {
                assert!(s.tree_w.is_none(), "tree_w {bad}");
            }
        }
    }

    #[test]
    fn identificador_de_conversacion_aditivo_y_tolerante() {
        let mut pane = serde_json::json!({"id":7,"session":"p-1","kind":"codex"});
        let prev: PaneState = serde_json::from_value(pane.clone()).unwrap();
        assert_eq!(serde_json::to_value(&prev).unwrap(), pane);
        for bad in serde_json::json!([null, 1, [], {}, " ses", "--last", "a;echo", "fg:claude:1"])
            .as_array()
            .unwrap()
        {
            pane["conversation_id"] = bad.clone();
            assert_eq!(
                serde_json::from_value::<PaneState>(pane.clone()).unwrap(),
                prev
            );
        }
    }

    /// Story 115 (FR-91, S222, AC1): `name`/`color` de la pestaña y `label`/`num` del terminal son aditivos y tolerantes.
    #[test]
    fn story115_nombre_color_label_num_ida_y_vuelta_y_carga_cruzada() {
        // estado v1.6 (sin los campos nuevos): carga igual y NO los escribe al volver a guardar
        let old = r#"{"version":3,"socket":"agm","tabs":[{"project":"p","cwd":"/x","origin":"/x","session":"p-0","cmd":"claude","layout":{"root":{"t":"leaf","id":0},"focus":0,"next":1,"panes":[{"id":0,"session":"p-0","kind":"bash"}]}}],"active":0}"#;
        let s: State = serde_json::from_str(old).unwrap();
        let t = &s.tabs[0];
        assert_eq!((t.name.clone(), t.color), (None, None));
        let p = &t.layout.as_ref().unwrap().panes[0];
        assert_eq!((p.label.clone(), p.num), (None, None));
        let out = serde_json::to_string(&s).unwrap();
        for k in ["\"name\"", "\"color\"", "\"label\"", "\"num\""] {
            assert!(!out.contains(k), "{k} en {out}");
        }
        // ida y vuelta por disco con valores
        let d = tmpdir("s115");
        let mut s = sample();
        s.tabs[0].name = Some("Mi proyecto".into());
        s.tabs[0].color = Some(5);
        s.tabs[0].layout = Some(LayoutState {
            root: NodeState::Leaf { id: 0 },
            focus: 0,
            next: 1,
            panes: vec![PaneState {
                id: 0,
                session: "p-0".into(),
                kind: "bash".into(),
                label: Some("build".into()),
                num: Some(3),
                conversation_id: None,
            }],
            maximized: None,
        });
        save(&d, &s).unwrap();
        let l = load(&d);
        assert!(l.bad_copy.is_none());
        assert_eq!(l.state, s);
        // un estado NUEVO leído por código viejo sigue siendo JSON con campos desconocidos (ignorados por serde): el estado
        // viejo ya se probó arriba; aquí, que lo nuevo no rompe `sample()` sin nombre.
        // valores hostiles: se descartan sin invalidar el fichero
        for bad in [r#"5"#, "null", "[1]", r#""""#, r#""   ""#, r#""\u0007""#] {
            let j = format!(r#"{{"version":3,"tabs":[{{"session":"p-0","name":{bad}}}]}}"#);
            let s: State = serde_json::from_str(&j).unwrap();
            assert!(s.tabs[0].name.is_none(), "name {bad}");
        }
        for bad in ["8", "255", "-1", "1.5", r#""rojo""#, "null"] {
            let j = format!(r#"{{"version":3,"tabs":[{{"session":"p-0","color":{bad}}}]}}"#);
            let s: State = serde_json::from_str(&j).unwrap();
            assert!(s.tabs[0].color.is_none(), "color {bad}");
        }
        for ok in [0u8, 7] {
            let j = format!(r#"{{"version":3,"tabs":[{{"session":"p-0","color":{ok}}}]}}"#);
            let s: State = serde_json::from_str(&j).unwrap();
            assert_eq!(s.tabs[0].color, Some(ok));
        }
        // nombre largo se acota
        let largo = "x".repeat(200);
        let j = format!(r#"{{"version":3,"tabs":[{{"session":"p-0","name":"{largo}"}}]}}"#);
        let s: State = serde_json::from_str(&j).unwrap();
        assert_eq!(
            s.tabs[0].name.as_deref().map(|n| n.chars().count()),
            Some(MAX_LABEL_CHARS)
        );
        assert_eq!(sanitize_label("  a\tb  ").as_deref(), Some("ab"));
        // controles bidi y num fuera de rango (QA 115 O2/O3)
        assert_eq!(
            sanitize_label("a\u{202E}b\u{2066}c\u{200F}").as_deref(),
            Some("abc")
        );
        let p: PaneState =
            serde_json::from_str(r#"{"id":0,"session":"p-0","kind":"bash","num":70000}"#).unwrap();
        assert_eq!(p.num, Some(999));
        let p: PaneState =
            serde_json::from_str(r#"{"id":0,"session":"p-0","kind":"bash","num":0}"#).unwrap();
        assert_eq!(p.num, Some(1));
        // pane: label/num hostiles
        let j = r#"{"id":0,"session":"p-0","kind":"bash","label":7,"num":"x"}"#;
        let p: PaneState = serde_json::from_str(j).unwrap();
        assert_eq!((p.label, p.num), (None, None));
    }

    #[test]
    fn ida_y_vuelta() {
        let d = tmpdir("rt");
        save(&d, &sample()).unwrap();
        let l = load(&d);
        assert_eq!(l.state, sample());
        assert!(l.bad_copy.is_none());
        assert!(!d.join("state.json.tmp").exists());
    }

    /// Story 23: un `state.json` del MVP (sin el campo nuevo `skip_close_confirm`) se lee y se vuelve a escribir igual.
    #[test]
    fn el_estado_del_mvp_se_restaura_identico() {
        let raw = include_str!("../../../bench/mvp-state.json").replace("@SOCK@", "agm");
        let d = tmpdir("mvp23");
        std::fs::write(state_path(&d), &raw).unwrap();
        let l = load(&d);
        assert!(l.bad_copy.is_none() && l.existed);
        assert!(!l.state.skip_close_confirm);
        let back = serde_json::to_value(&l.state).unwrap();
        let orig: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(
            back, orig,
            "el estado del MVP debe volver a serializarse sin cambios"
        );
        let mut st = l.state.clone();
        st.skip_close_confirm = true;
        assert_eq!(
            serde_json::to_value(&st).unwrap()["skip_close_confirm"],
            true
        );
    }

    #[test]
    fn ausente_es_vacio() {
        let d = tmpdir("none");
        let l = load(&d);
        assert_eq!(l.state, State::default());
        assert!(l.bad_copy.is_none());
    }

    #[test]
    fn campos_desconocidos_se_toleran() {
        let d = tmpdir("unk");
        std::fs::write(
            state_path(&d),
            r#"{"version":3,"futuro":{"a":1},"tabs":[{"session":"s","extra":true}]}"#,
        )
        .unwrap();
        let l = load(&d);
        assert_eq!(l.state.tabs[0].session, "s");
        assert!(l.bad_copy.is_none());
    }

    #[test]
    fn corrupto_deja_bad_y_estado_vacio() {
        let d = tmpdir("bad");
        std::fs::write(state_path(&d), b"{ esto no es json").unwrap();
        let l = load(&d);
        assert_eq!(l.state, State::default());
        let bad = l.bad_copy.expect("copia .bad");
        assert_eq!(std::fs::read(bad).unwrap(), b"{ esto no es json");
        assert!(!state_path(&d).exists());
        // truncado a medias y binario basura tampoco hacen panic
        std::fs::write(state_path(&d), [0u8, 159, 146, 150]).unwrap();
        assert_eq!(load(&d).state, State::default());
    }

    #[test]
    fn version_futura_deja_bad() {
        let d = tmpdir("fut");
        std::fs::write(
            state_path(&d),
            format!(r#"{{"version":{},"tabs":[]}}"#, SCHEMA_VERSION + 1),
        )
        .unwrap();
        let l = load(&d);
        assert_eq!(l.state, State::default());
        assert!(l.bad_copy.is_some() && d.join("state.json.bad").exists());
    }

    #[test]
    fn corte_durante_escritura_conserva_el_previo() {
        let d = tmpdir("cut");
        save(&d, &sample()).unwrap();
        // Simula un corte: .tmp a medias, rename nunca ocurrió.
        std::fs::write(d.join("state.json.tmp"), br#"{"version":3,"tabs":[{"sess"#).unwrap();
        let l = load(&d);
        assert_eq!(l.state, sample());
        // y un guardado posterior se recupera del .tmp huérfano
        let mut s2 = sample();
        s2.tabs[0].session = "otra".into();
        save(&d, &s2).unwrap();
        assert_eq!(load(&d).state, s2);
    }

    #[test]
    fn migra_v1_a_pestanas() {
        let d = tmpdir("v1");
        std::fs::write(state_path(&d), r#"{"version":1,"term":{"socket":"agm","session":"mi-proy-0","cwd":"/mnt/c/x","cmd":"claude"}}"#).unwrap();
        let l = load(&d);
        assert!(l.bad_copy.is_none());
        assert_eq!(l.state.version, SCHEMA_VERSION);
        assert_eq!(l.state.socket, "agm");
        assert_eq!(l.state.tabs.len(), 1);
        let t = &l.state.tabs[0];
        assert_eq!(
            (
                t.project.as_str(),
                t.session.as_str(),
                t.cwd.as_str(),
                t.cmd.as_str()
            ),
            ("mi-proy", "mi-proy-0", "/mnt/c/x", "claude")
        );
        // al guardar queda en v3 y sin `term`
        save(&d, &l.state).unwrap();
        let txt = std::fs::read_to_string(state_path(&d)).unwrap();
        assert!(
            txt.contains("\"version\": 3") && !txt.contains("\"term\""),
            "{txt}"
        );
        assert_eq!(load(&d).state, l.state);
        // v1 sin term: vacío pero v2
        std::fs::write(state_path(&d), r#"{"version":1,"term":null}"#).unwrap();
        assert_eq!(load(&d).state, State::default());
    }

    fn layout_ejemplo() -> LayoutState {
        LayoutState {
            root: NodeState::Split {
                axis: "h".into(),
                ratio: 423_700,
                a: Box::new(NodeState::Leaf { id: 0 }),
                b: Box::new(NodeState::Split {
                    axis: "v".into(),
                    ratio: 500_000,
                    a: Box::new(NodeState::Leaf { id: 1 }),
                    b: Box::new(NodeState::Leaf { id: 3 }),
                }),
            },
            focus: 3,
            next: 4,
            panes: vec![
                PaneState {
                    id: 0,
                    session: "p-0".into(),
                    kind: "claude".into(),
                    ..Default::default()
                },
                PaneState {
                    id: 1,
                    session: "p-1".into(),
                    kind: "bash".into(),
                    ..Default::default()
                },
                PaneState {
                    id: 3,
                    session: "p-2".into(),
                    kind: "claude".into(),
                    ..Default::default()
                },
            ],
            maximized: None,
        }
    }

    #[test]
    fn v3_ida_y_vuelta_completa() {
        let d = tmpdir("v3");
        let mut s = sample();
        s.tabs[0].layout = Some(layout_ejemplo());
        s.tabs[0].file = Some("/x/src/main.rs".into());
        s.tree_hidden = true;
        s.window = Some(WindowState {
            x: -20,
            y: 30,
            w: 1280,
            h: 720,
            maximized: true,
            phys: false,
        });
        save(&d, &s).unwrap();
        assert_eq!(load(&d).state, s);
    }

    #[test]
    fn file_tolerante_a_tipos_erroneos() {
        let j = |f: &str| {
            format!(r#"{{"version":3,"tabs":[{{"project":"p","session":"s","file":{f}}}]}}"#)
        };
        let d = tempfile::tempdir().unwrap();
        for (f, want) in [
            ("\"/a/b.rs\"", Some("/a/b.rs")),
            ("5", None),
            ("null", None),
            ("{\"x\":1}", None),
            ("\"\"", None),
        ] {
            std::fs::write(state_path(d.path()), j(f)).unwrap();
            let l = load(d.path());
            assert_eq!(l.state.tabs.len(), 1, "{f}");
            assert_eq!(l.state.tabs[0].file.as_deref(), want, "{f}");
            assert!(l.bad_copy.is_none());
        }
    }

    #[test]
    fn migra_v2_a_v3() {
        let d = tmpdir("v2");
        std::fs::write(
            state_path(&d),
            r#"{"version":2,"socket":"agm","tabs":[{"project":"p","cwd":"/x","origin":"C:\\x","session":"p-0","cmd":"claude"},{"project":"q","cwd":"/y","origin":"/y","session":"q-1","cmd":"bash"}],"active":1}"#,
        )
        .unwrap();
        let l = load(&d);
        assert!(l.bad_copy.is_none() && l.existed);
        let s = &l.state;
        assert_eq!(
            (s.version, s.active, s.tabs.len(), s.tree_hidden),
            (SCHEMA_VERSION, 1, 2, false)
        );
        assert!(
            s.window.is_none()
                && s.tabs
                    .iter()
                    .all(|t| t.layout.is_none() && t.file.is_none())
        );
        assert_eq!(
            (s.tabs[0].origin.as_str(), s.tabs[1].session.as_str()),
            ("C:\\x", "q-1")
        );
        save(&d, s).unwrap();
        assert_eq!(load(&d).state, *s);
        assert!(std::fs::read_to_string(state_path(&d))
            .unwrap()
            .contains("\"version\": 3"));
    }

    #[test]
    fn bad_no_se_sobrescribe() {
        let d = tmpdir("bad2");
        for (i, c) in ["uno", "dos", "tres"].iter().enumerate() {
            std::fs::write(state_path(&d), c).unwrap();
            let l = load(&d);
            let want = if i == 0 {
                "state.json.bad".to_string()
            } else {
                format!("state.json.bad.{i}")
            };
            assert_eq!(l.bad_copy.unwrap(), d.join(&want));
        }
        assert_eq!(std::fs::read(d.join("state.json.bad")).unwrap(), b"uno");
        assert_eq!(std::fs::read(d.join("state.json.bad.2")).unwrap(), b"tres");
    }

    #[test]
    fn config_toml() {
        let d = tmpdir("cfg");
        assert_eq!(load_config(&d), Config::default());
        std::fs::write(d.join("config.toml"), "cmd = \"bash\"\ndesconocida = 3\n").unwrap();
        assert_eq!(load_config(&d).cmd.as_deref(), Some("bash"));
        std::fs::write(d.join("config.toml"), "= roto [[").unwrap();
        assert_eq!(load_config(&d), Config::default());
    }

    /// `state.json` con dos pestañas; la primera lleva `layout` (JSON en bruto).
    fn con_layout(layout: &str) -> String {
        format!(
            r#"{{"version":3,"active":1,"tabs":[{{"project":"a","session":"a-0","cwd":"/a","origin":"/a","cmd":"claude","layout":{layout}}},{{"project":"b","session":"b-0","cwd":"/b","origin":"/b","cmd":"claude"}}]}}"#
        )
    }

    fn anidado(n: usize) -> String {
        let mut t = r#"{"t":"leaf","id":0}"#.to_string();
        for i in 1..=n {
            t = format!(
                r#"{{"t":"split","axis":"h","ratio":500000,"a":{t},"b":{{"t":"leaf","id":{i}}}}}"#
            );
        }
        let panes: Vec<String> = (0..=n)
            .map(|i| format!(r#"{{"id":{i},"session":"a-{i}","kind":"bash"}}"#))
            .collect();
        format!(
            r#"{{"root":{t},"focus":0,"next":{},"panes":[{}]}}"#,
            n + 1,
            panes.join(",")
        )
    }

    #[test]
    fn layout_hostil_no_descarta_el_resto_del_estado() {
        let d = tmpdir("hostil");
        let negativo = anidado(1).replace("500000", "-5");
        let decimal = anidado(1).replace("500000", "1e9");
        for (nombre, json) in [
            ("prof64", anidado(64)),
            ("prof200", anidado(200)),
            ("prof5000", anidado(5000)),
            ("ratio-5", negativo),
            ("ratio-1e9", decimal),
            ("tipos", r#"{"root":3}"#.to_string()),
        ] {
            std::fs::write(state_path(&d), con_layout(&json)).unwrap();
            let l = load(&d);
            assert!(
                l.bad_copy.is_none() && l.existed,
                "{nombre}: el estado no debe descartarse"
            );
            assert_eq!(l.state.tabs.len(), 2, "{nombre}: se conservan las pestañas");
            assert_eq!(l.state.active, 1, "{nombre}");
            assert_eq!(l.state.tabs[1].project, "b");
            assert!(
                l.state.tabs[0].layout.is_some(),
                "{nombre}: el layout llega como cadena a validar"
            );
        }
        // ratio negativo/enorme se acota, no invalida el layout
        std::fs::write(
            state_path(&d),
            con_layout(&anidado(1).replace("500000", "-5")),
        )
        .unwrap();
        let l = load(&d);
        let crate::state::NodeState::Split { ratio, .. } =
            &l.state.tabs[0].layout.as_ref().unwrap().root
        else {
            panic!()
        };
        assert_eq!(*ratio, 0);
    }
}
