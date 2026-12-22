//! Núcleo de la configuración (story 103, FR-83; architecture §16.2, S284/S285, R83).
//!
//! - [`load_config_checked`]: lee `config.toml` y valida **campo a campo**; lo válido se aplica y cada campo inválido
//!   genera un [`ConfigIssue`] (nada se ignora en silencio). Sintaxis rota = valores por defecto + aviso con la línea.
//! - [`save_setting`]: guarda UN ajuste con `toml_edit` sobre el texto re-leído del disco (conserva comentarios, orden y
//!   claves desconocidas), con escritura atómica y comprobación de mtime justo antes del rename (R83): si el usuario
//!   editó el archivo a mano entre medias, se vuelve a leer y a aplicar el cambio sobre SU texto; nunca se pisa.
//! - [`ConfigWriter`]: escritor coalescente en segundo plano (misma idea que `state::StateWriter`, 93): la UI encola
//!   ajustes sin E/S y gana el último valor de cada clave.
//! - `[keys]` se parsea aquí (sintaxis); `shortcuts::KeyMap` aplica las reasignaciones (story 107).
use crate::state::Config;
use agm_theme::ThemeId;
use std::path::Path;
use std::time::SystemTime;

/// Nombre del archivo dentro del directorio de estado.
pub const CONFIG_FILE: &str = "config.toml";
/// Rango válido de `font_px` (S288).
pub const FONT_PX_RANGE: std::ops::RangeInclusive<u32> = 8..=32;

/// Un campo inválido de `config.toml`: la clave (`font_px`, `keys.palette`, `hidden_patterns[1]`…) y el motivo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigIssue {
    pub key: String,
    pub reason: String,
}

impl ConfigIssue {
    pub fn new(key: impl Into<String>, reason: impl Into<String>) -> Self {
        ConfigIssue {
            key: key.into(),
            reason: reason.into(),
        }
    }
}

impl std::fmt::Display for ConfigIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // QA 103: los avisos del archivo entero (sintaxis, UTF-8) ya empiezan por «config.toml»; no se repite el prefijo.
        if self.key == CONFIG_FILE {
            f.write_str(&self.reason)
        } else {
            write!(f, "{}: {}", self.key, self.reason)
        }
    }
}

/// Nombre canónico de un tema en `config.toml`.
pub fn theme_name(id: ThemeId) -> &'static str {
    match id {
        ThemeId::Light => "light",
        ThemeId::VsCode => "vscode",
        ThemeId::Clay => "clay",
        ThemeId::Earth => "earth",
        ThemeId::MansBestFriend => "mans-best-friend",
        ThemeId::Data => "data",
        ThemeId::Teselia => "teselia",
        ThemeId::Musu => "musu",
        _ => "dark",
    }
}

/// Tema por nombre (sin distinguir mayúsculas; acepta también el nombre en español).
pub fn theme_from_name(name: &str) -> Option<ThemeId> {
    match name.trim().to_lowercase().as_str() {
        "dark" | "oscuro" => Some(ThemeId::Dark),
        "light" | "claro" => Some(ThemeId::Light),
        "vscode" | "vs code" | "vs-code" => Some(ThemeId::VsCode),
        "clay" | "arcilla" | "beige" => Some(ThemeId::Clay),
        "earth" | "tierra" => Some(ThemeId::Earth),
        "mans-best-friend" | "man's best friend" | "man’s best friend" => {
            Some(ThemeId::MansBestFriend)
        }
        "data" => Some(ThemeId::Data),
        "teselia" | "canciones de teselia" => Some(ThemeId::Teselia),
        "musu" => Some(ThemeId::Musu),
        _ => None,
    }
}

/// `true` si `pat` es un glob válido (sintaxis de `.gitignore`/globset, la de `ignore`) y no está vacío.
pub fn glob_is_valid(pat: &str) -> bool {
    if pat.trim().is_empty() {
        return false;
    }
    ignore::gitignore::GitignoreBuilder::new("/")
        .add_line(None, pat)
        .is_ok()
}

/// `true` si `s` es un atajo parseable por [`KeyChord`](crate::shortcuts::KeyChord): `Mod+Mod+Tecla` con `Ctrl|Alt|Shift|Win`
/// (sin repetir) y una tecla final (un carácter imprimible, `F1`…`F24` o una tecla con nombre). Es solo sintaxis: que se pueda
/// asignar (reservados, AltGr, conflictos) lo decide `shortcuts::KeyMap` (story 107).
pub fn chord_is_valid(s: &str) -> bool {
    crate::shortcuts::KeyChord::parse(s).is_ok()
}

/// Story 124: ruta canónica de un proyecto, estable entre las dos formas de nombrarlo: `\\` → `/`, `\\wsl$\\Distro\\home\\a`
/// y `\\wsl.localhost\\Distro\\…` → `/home/a`, `/mnt/c/x` → `C:/x`, letra de unidad en mayúscula, sin `/` repetidas ni final.
pub fn project_key(path: &str) -> String {
    let mut p = path.trim().replace('\\', "/");
    let low = p.to_ascii_lowercase();
    for pre in ["//wsl.localhost/", "//wsl$/"] {
        if low.starts_with(pre) {
            let rest = &p[pre.len()..];
            p = match rest.find('/') {
                Some(i) => rest[i..].to_string(),
                None => "/".to_string(),
            };
            break;
        }
    }
    if let Some(rest) = p.strip_prefix("/mnt/") {
        let b = rest.as_bytes();
        if !b.is_empty() && b[0].is_ascii_alphabetic() && (b.len() == 1 || b[1] == b'/') {
            p = format!("{}:/{}", (b[0] as char).to_ascii_uppercase(), &rest[1..]);
        }
    }
    let b = p.as_bytes();
    let drive = b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':';
    let (head, tail) = if drive {
        (format!("{}:", (b[0] as char).to_ascii_uppercase()), &p[2..])
    } else {
        (String::new(), &p[..])
    };
    let parts: Vec<&str> = tail.split('/').filter(|c| !c.is_empty()).collect();
    if parts.is_empty() {
        return format!("{head}/");
    }
    format!("{head}/{}", parts.join("/"))
}

/// Clave de búsqueda de un proyecto: las rutas de Windows no distinguen mayúsculas.
pub fn fold_key(canon: &str) -> String {
    let b = canon.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        canon.to_lowercase()
    } else {
        canon.to_string()
    }
}

/// Clave de búsqueda en [`Config::projects`] de una raíz del árbol.
pub fn project_fold(root: &crate::tree::Root) -> String {
    fold_key(&project_key(root.path()))
}

/// Prefijo de las claves de ajuste de proyecto: `projects:<ruta>` = `[projects."<ruta canónica>"].hidden_patterns`.
pub const PROJECT_KEY_PREFIX: &str = "projects:";

/// Clave de ajuste (para `save_setting`/`ConfigWriter`) de los patrones ocultos del proyecto `root`.
pub fn project_setting_key(root: &crate::tree::Root) -> String {
    format!("{PROJECT_KEY_PREFIX}{}", project_key(root.path()))
}

/// Línea (1-based) del byte `offset` en `text`.
fn line_of(text: &str, offset: usize) -> usize {
    let end = offset.min(text.len());
    text.as_bytes()[..end]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
        + 1
}

fn type_name(v: &toml::Value) -> &'static str {
    match v {
        toml::Value::String(_) => "texto",
        toml::Value::Integer(_) => "entero",
        toml::Value::Float(_) => "decimal",
        toml::Value::Boolean(_) => "booleano",
        toml::Value::Datetime(_) => "fecha",
        toml::Value::Array(_) => "lista",
        toml::Value::Table(_) => "tabla",
    }
}

/// Valida `text` (contenido de `config.toml`) campo a campo. Pura: sin E/S.
pub fn parse_config(text: &str) -> (Config, Vec<ConfigIssue>) {
    let mut cfg = Config::default();
    let mut issues = Vec::new();
    let table: toml::Table = match text.parse() {
        Ok(t) => t,
        Err(e) => {
            let at = e
                .span()
                .map(|s| format!("línea {}", line_of(text, s.start)))
                .unwrap_or_else(|| "línea desconocida".into());
            issues.push(ConfigIssue::new(
                CONFIG_FILE,
                format!(
                    "sintaxis inválida ({at}): {}; se usan los valores por defecto",
                    e.message()
                ),
            ));
            return (cfg, issues);
        }
    };
    let mut string = |key: &str, slot: &mut Option<String>| match table.get(key) {
        None => {}
        Some(toml::Value::String(s)) => *slot = Some(s.clone()),
        Some(v) => issues.push(ConfigIssue::new(
            key,
            format!("se esperaba texto, hay {}", type_name(v)),
        )),
    };
    string("cmd", &mut cfg.cmd);
    string("cwd", &mut cfg.cwd);
    string("socket", &mut cfg.socket);
    string("session", &mut cfg.session);
    string("distro", &mut cfg.distro);
    let mut boolean = |key: &str, slot: &mut Option<bool>| match table.get(key) {
        None => {}
        Some(toml::Value::Boolean(b)) => *slot = Some(*b),
        Some(v) => issues.push(ConfigIssue::new(
            key,
            format!("se esperaba true/false, hay {}", type_name(v)),
        )),
    };
    boolean("wrap_default_code", &mut cfg.wrap_default_code);
    boolean("dnd", &mut cfg.dnd);
    boolean("hide_ignored", &mut cfg.hide_ignored);
    // S336: valor inválido => aviso y valor por defecto (`true`, se queda en `None`).
    if let Some(v) = table.get("paste_confirm") {
        match v {
            toml::Value::Boolean(b) => cfg.paste_confirm = Some(*b),
            v => issues.push(ConfigIssue::new(
                "paste_confirm",
                format!(
                    "se esperaba true/false, hay {}; se usa true (confirmar pegados multilínea)",
                    type_name(v)
                ),
            )),
        }
    }

    match table.get("theme") {
        None => {}
        Some(toml::Value::String(s)) => match theme_from_name(s) {
            Some(id) => cfg.theme = Some(id),
            None => {
                cfg.theme = Some(ThemeId::Dark);
                let names = ThemeId::ALL.map(theme_name).join(", ");
                issues.push(ConfigIssue::new(
                    "theme",
                    format!("Tema desconocido \"{s}\". Se usa Oscuro. Valores válidos: {names}."),
                ));
            }
        },
        Some(v) => issues.push(ConfigIssue::new(
            "theme",
            format!("se esperaba texto, hay {}", type_name(v)),
        )),
    }
    match table.get("font_px") {
        None => {}
        Some(toml::Value::Integer(n)) => match u32::try_from(*n) {
            Ok(n) if FONT_PX_RANGE.contains(&n) => cfg.font_px = Some(n),
            _ => issues.push(ConfigIssue::new(
                "font_px",
                format!(
                    "{n} fuera de rango ({}–{})",
                    FONT_PX_RANGE.start(),
                    FONT_PX_RANGE.end()
                ),
            )),
        },
        Some(v) => issues.push(ConfigIssue::new(
            "font_px",
            format!("se esperaba un entero, hay {}", type_name(v)),
        )),
    }
    match table.get("hidden_patterns") {
        None => {}
        Some(toml::Value::Array(items)) => {
            let mut ok = Vec::new();
            for (i, it) in items.iter().enumerate() {
                let key = format!("hidden_patterns[{i}]");
                match it {
                    toml::Value::String(p) if glob_is_valid(p) => ok.push(p.clone()),
                    toml::Value::String(p) => issues.push(ConfigIssue::new(
                        key,
                        format!("patrón glob inválido \"{p}\""),
                    )),
                    v => issues.push(ConfigIssue::new(
                        key,
                        format!("se esperaba texto, hay {}", type_name(v)),
                    )),
                }
            }
            cfg.hidden_patterns = Some(ok);
        }
        Some(v) => issues.push(ConfigIssue::new(
            "hidden_patterns",
            format!("se esperaba una lista de textos, hay {}", type_name(v)),
        )),
    }
    match table.get("projects") {
        None => {}
        Some(toml::Value::Table(t)) => {
            for (raw, v) in t {
                let ikey = format!("projects.\"{raw}\"");
                let toml::Value::Table(pt) = v else {
                    issues.push(ConfigIssue::new(
                        ikey,
                        format!("se esperaba una tabla, hay {}", type_name(v)),
                    ));
                    continue;
                };
                match pt.get("hidden_patterns") {
                    None => {}
                    Some(toml::Value::Array(items)) => {
                        let mut ok = Vec::new();
                        for (i, it) in items.iter().enumerate() {
                            let key = format!("{ikey}.hidden_patterns[{i}]");
                            match it {
                                toml::Value::String(p) if glob_is_valid(p) => ok.push(p.clone()),
                                toml::Value::String(p) => issues.push(ConfigIssue::new(
                                    key,
                                    format!("patrón glob inválido \"{p}\""),
                                )),
                                v => issues.push(ConfigIssue::new(
                                    key,
                                    format!("se esperaba texto, hay {}", type_name(v)),
                                )),
                            }
                        }
                        let slot = cfg.projects.entry(fold_key(&project_key(raw))).or_default();
                        for p in ok {
                            if !slot.contains(&p) {
                                slot.push(p);
                            }
                        }
                    }
                    Some(v) => issues.push(ConfigIssue::new(
                        format!("{ikey}.hidden_patterns"),
                        format!("se esperaba una lista de textos, hay {}", type_name(v)),
                    )),
                }
            }
        }
        Some(v) => issues.push(ConfigIssue::new(
            "projects",
            format!("se esperaba una tabla [projects], hay {}", type_name(v)),
        )),
    }
    match table.get("keys") {
        None => {}
        Some(toml::Value::Table(t)) => {
            for (id, v) in t {
                let key = format!("keys.{id}");
                match v {
                    toml::Value::String(c) if chord_is_valid(c) => {
                        cfg.keys.insert(id.clone(), c.trim().to_string());
                    }
                    toml::Value::String(c) => {
                        issues.push(ConfigIssue::new(key, format!("atajo no válido \"{c}\"")))
                    }
                    v => issues.push(ConfigIssue::new(
                        key,
                        format!("se esperaba texto, hay {}", type_name(v)),
                    )),
                }
            }
        }
        Some(v) => issues.push(ConfigIssue::new(
            "keys",
            format!("se esperaba una tabla [keys], hay {}", type_name(v)),
        )),
    }
    (cfg, issues)
}

/// Carga y valida `config.toml` de `dir`. Ausente = defecto sin avisos; ilegible = defecto + aviso. No entra en pánico.
pub fn load_config_checked(dir: &Path) -> (Config, Vec<ConfigIssue>) {
    match std::fs::read(dir.join(CONFIG_FILE)) {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(t) => parse_config(&t),
            Err(_) => (
                Config::default(),
                vec![ConfigIssue::new(
                    CONFIG_FILE,
                    "no es UTF-8 válido; se usan los valores por defecto",
                )],
            ),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Config::default(), Vec::new()),
        Err(e) => (
            Config::default(),
            vec![ConfigIssue::new(
                CONFIG_FILE,
                format!("no se pudo leer: {e}; se usan los valores por defecto"),
            )],
        ),
    }
}

/// Resumen de una sola línea para el toast (máx. 3 campos y «y N más»).
pub fn issues_summary(issues: &[ConfigIssue]) -> String {
    let mut parts: Vec<String> = issues.iter().take(3).map(|i| i.to_string()).collect();
    if issues.len() > 3 {
        parts.push(format!("y {} más", issues.len() - 3));
    }
    parts.join(" · ")
}

static STARTUP_NOTICE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Deja el aviso de arranque (una vez por arranque, S285) para que la UI lo muestre como toast.
pub fn set_startup_notice(msg: String) {
    *crate::diag::lock_ok(&STARTUP_NOTICE) = Some(msg);
}

/// Consume el aviso de arranque pendiente (solo lo entrega una vez).
pub fn take_startup_notice() -> Option<String> {
    crate::diag::lock_ok(&STARTUP_NOTICE).take()
}

/// Valor de un ajuste a guardar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingValue {
    Str(String),
    Int(i64),
    Bool(bool),
    List(Vec<String>),
    /// Quita la clave del archivo (volver al defecto; story 107: «Restablecer» un atajo).
    Unset,
}

impl SettingValue {
    fn to_item(&self) -> toml_edit::Value {
        match self {
            SettingValue::Str(s) => s.as_str().into(),
            SettingValue::Int(n) => (*n).into(),
            SettingValue::Bool(b) => (*b).into(),
            SettingValue::List(v) => v
                .iter()
                .map(|s| s.as_str())
                .collect::<toml_edit::Array>()
                .into(),
            SettingValue::Unset => false.into(),
        }
    }
}

/// Fallo de [`save_setting`].
#[derive(Debug)]
pub enum SaveError {
    Io(std::io::Error),
    /// El archivo actual no es TOML válido: no se toca (el usuario lo está editando o lo rompió).
    Syntax(String),
    /// La clave choca con un valor que no es tabla (`keys` no es tabla).
    BadKey(String),
    /// El archivo cambió entre la lectura y el guardado en todos los intentos (R83); no se escribió nada.
    Conflict,
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveError::Io(e) => write!(f, "error de E/S: {e}"),
            SaveError::Syntax(m) => write!(
                f,
                "config.toml tiene errores de sintaxis ({m}); no se guarda"
            ),
            SaveError::BadKey(k) => write!(f, "clave incompatible: {k}"),
            SaveError::Conflict => write!(f, "config.toml cambió mientras se guardaba; no se pisó"),
        }
    }
}

impl std::error::Error for SaveError {}

impl From<std::io::Error> for SaveError {
    fn from(e: std::io::Error) -> Self {
        SaveError::Io(e)
    }
}

/// Reintentos al detectar una edición simultánea (cada uno re-lee y re-aplica sobre el texto nuevo).
const MAX_ATTEMPTS: usize = 3;

/// Serializa los guardados del proceso (el temporal `config.toml.tmp` es único).
static SAVE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

type Stamp = Option<(SystemTime, u64)>;

fn stamp(path: &Path) -> Stamp {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// Aplica `key = value` al texto. `key` es `ajuste` o `keys.<id>`; conserva comentarios y claves desconocidas, y el
/// comentario de línea del valor reemplazado.
pub fn apply_setting(text: &str, key: &str, value: &SettingValue) -> Result<String, SaveError> {
    let mut doc: toml_edit::DocumentMut = text
        .parse()
        .map_err(|e: toml_edit::TomlError| SaveError::Syntax(e.message().to_string()))?;
    if let Some(raw) = key.strip_prefix(PROJECT_KEY_PREFIX) {
        return apply_project(&mut doc, raw, value);
    }
    let new = value.to_item();
    // volver al defecto: la clave desaparece; sin tabla `[keys]` no hay nada que quitar (y no se crea una vacía)
    if *value == SettingValue::Unset {
        match key.split_once('.') {
            Some(("keys", id)) if !id.is_empty() => {
                if let Some(t) = doc.get_mut("keys").and_then(|i| i.as_table_mut()) {
                    t.remove(id);
                }
                // QA 107: sin más atajos, `[keys]` vacío se quita (salvo que lleve un comentario propio)
                let vacia = doc.get("keys").and_then(|i| i.as_table()).is_some_and(|t| {
                    t.is_empty()
                        && !t
                            .decor()
                            .prefix()
                            .and_then(|p| p.as_str())
                            .is_some_and(|p| p.contains('#'))
                });
                if vacia {
                    doc.as_table_mut().remove("keys");
                }
            }
            Some(_) => return Err(SaveError::BadKey(key.to_string())),
            None if key.is_empty() => return Err(SaveError::BadKey(key.to_string())),
            None => {
                doc.as_table_mut().remove(key);
            }
        }
        return Ok(doc.to_string());
    }
    let (table, name): (&mut toml_edit::Table, &str) = match key.split_once('.') {
        Some(("keys", id)) if !id.is_empty() => {
            let item = doc
                .entry("keys")
                .or_insert_with(|| toml_edit::Item::Table(toml_edit::Table::new()));
            match item.as_table_mut() {
                Some(t) => (t, id),
                None => return Err(SaveError::BadKey("keys no es una tabla".into())),
            }
        }
        Some(_) => return Err(SaveError::BadKey(key.to_string())),
        None if key.is_empty() => return Err(SaveError::BadKey(key.to_string())),
        None => (doc.as_table_mut(), key),
    };
    let mut new = new;
    if let Some(old) = table.get(name).and_then(|i| i.as_value()) {
        *new.decor_mut() = old.decor().clone();
    }
    table.insert(name, toml_edit::Item::Value(new));
    Ok(doc.to_string())
}

/// Story 124: escribe (o quita) `[projects."<ruta>"].hidden_patterns`. Reutiliza la clave que el archivo ya tenga para el
/// mismo proyecto (otra grafía de la misma ruta) y quita las tablas que se quedan vacías.
fn apply_project(
    doc: &mut toml_edit::DocumentMut,
    raw: &str,
    value: &SettingValue,
) -> Result<String, SaveError> {
    let canon = project_key(raw);
    let fold = fold_key(&canon);
    let remove = match value {
        SettingValue::Unset => true,
        SettingValue::List(l) => l.is_empty(),
        _ => return Err(SaveError::BadKey(format!("{PROJECT_KEY_PREFIX}{raw}"))),
    };
    let existing = match doc.get("projects") {
        None => None,
        Some(i) => match i.as_table() {
            Some(t) => t
                .iter()
                .map(|(k, _)| k.to_string())
                .find(|k| fold_key(&project_key(k)) == fold),
            None => return Err(SaveError::BadKey("projects no es una tabla".into())),
        },
    };
    if remove {
        let Some(k) = existing else {
            return Ok(doc.to_string());
        };
        let projects = doc["projects"].as_table_mut().expect("tabla");
        if let Some(pt) = projects.get_mut(&k).and_then(|i| i.as_table_mut()) {
            pt.remove("hidden_patterns");
            if pt.is_empty() {
                projects.remove(&k);
            }
        }
        if projects.is_empty() {
            doc.as_table_mut().remove("projects");
        }
        return Ok(doc.to_string());
    }
    let projects = doc
        .entry("projects")
        .or_insert_with(|| {
            let mut t = toml_edit::Table::new();
            t.set_implicit(true);
            toml_edit::Item::Table(t)
        })
        .as_table_mut()
        .ok_or_else(|| SaveError::BadKey("projects no es una tabla".into()))?;
    let k = existing.unwrap_or(canon);
    let pt = projects
        .entry(&k)
        .or_insert_with(|| toml_edit::Item::Table(toml_edit::Table::new()))
        .as_table_mut()
        .ok_or_else(|| SaveError::BadKey(format!("projects.{k} no es una tabla")))?;
    let mut new = value.to_item();
    if let Some(old) = pt.get("hidden_patterns").and_then(|i| i.as_value()) {
        *new.decor_mut() = old.decor().clone();
    }
    pt.insert("hidden_patterns", toml_edit::Item::Value(new));
    Ok(doc.to_string())
}

/// Guarda un ajuste en `config.toml` (ver el doc del módulo). Síncrono; la UI usa [`ConfigWriter`].
pub fn save_setting(dir: &Path, key: &str, value: &SettingValue) -> Result<(), SaveError> {
    save_settings_with(dir, &[(key.to_string(), value.clone())], &|| {})
}

/// Núcleo de guardado. `before_commit` se ejecuta tras leer y aplicar, justo antes de la comprobación de mtime (gancho de
/// pruebas para simular la edición manual simultánea).
pub fn save_settings_with(
    dir: &Path,
    changes: &[(String, SettingValue)],
    before_commit: &dyn Fn(),
) -> Result<(), SaveError> {
    let _g = crate::diag::lock_ok(&SAVE_LOCK);
    let path = dir.join(CONFIG_FILE);
    for _ in 0..MAX_ATTEMPTS {
        let before = stamp(&path);
        let mut text = match std::fs::read(&path) {
            Ok(b) => {
                String::from_utf8(b).map_err(|_| SaveError::Syntax("no es UTF-8 válido".into()))?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e.into()),
        };
        // QA 103: toml_edit normaliza a LF y descarta el BOM; se restauran para no alterar el estilo del archivo
        // (Bloc de notas de Windows escribe BOM + CRLF).
        let had_bom = text.starts_with('\u{feff}');
        let had_crlf = text.contains("\r\n");
        for (k, v) in changes {
            text = apply_setting(&text, k, v)?;
        }
        if had_crlf {
            text = text.replace("\r\n", "\n").replace('\n', "\r\n");
        }
        if had_bom && !text.starts_with('\u{feff}') {
            text.insert(0, '\u{feff}');
        }
        before_commit();
        if stamp(&path) != before {
            continue; // el usuario editó a mano: re-leer y re-aplicar sobre su texto
        }
        crate::state::write_atomic(dir, CONFIG_FILE, text.as_bytes())?;
        return Ok(());
    }
    Err(SaveError::Conflict)
}

/// Escritor de `config.toml` en segundo plano con coalescencia: la UI entrega ajustes con [`ConfigWriter::submit`] (sin E/S);
/// un hilo aplica todos los pendientes en una sola lectura-modificación-escritura y, por clave, gana el último valor.
pub struct ConfigWriter {
    inner: std::sync::Arc<CwInner>,
}

struct CwInner {
    dir: std::path::PathBuf,
    slot: std::sync::Mutex<CwSlot>,
    cv: std::sync::Condvar,
    log: Box<dyn Fn(String) + Send + Sync>,
}

#[derive(Default)]
struct CwSlot {
    pending: Vec<(String, SettingValue)>,
    busy: bool,
    closed: bool,
    started: bool,
}

impl ConfigWriter {
    pub fn new(dir: &Path, log: impl Fn(String) + Send + Sync + 'static) -> Self {
        ConfigWriter {
            inner: std::sync::Arc::new(CwInner {
                dir: dir.to_path_buf(),
                slot: Default::default(),
                cv: Default::default(),
                log: Box::new(log),
            }),
        }
    }

    /// Encola un ajuste (sustituye a otro pendiente de la misma clave).
    pub fn submit(&self, key: &str, value: SettingValue) {
        let mut g = crate::diag::lock_ok(&self.inner.slot);
        g.pending.retain(|(k, _)| k != key);
        g.pending.push((key.to_string(), value));
        if !g.started {
            g.started = true;
            let inner = self.inner.clone();
            if std::thread::Builder::new()
                .name("agm-config-writer".into())
                .spawn(move || inner.run())
                .is_err()
            {
                g.started = false;
                let batch = std::mem::take(&mut g.pending);
                drop(g);
                self.inner.write(&batch);
                return;
            }
        }
        drop(g);
        self.inner.cv.notify_all();
    }

    /// Espera (hasta `timeout`) a que no quede nada pendiente. `true` = todo en disco.
    pub fn flush(&self, timeout: std::time::Duration) -> bool {
        let deadline = std::time::Instant::now() + timeout;
        let mut g = crate::diag::lock_ok(&self.inner.slot);
        while !g.pending.is_empty() || g.busy {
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

impl Drop for ConfigWriter {
    fn drop(&mut self) {
        self.flush(crate::state::FLUSH_TIMEOUT);
        crate::diag::lock_ok(&self.inner.slot).closed = true;
        self.inner.cv.notify_all();
    }
}

impl CwInner {
    fn write(&self, batch: &[(String, SettingValue)]) {
        if let Err(e) = save_settings_with(&self.dir, batch, &|| {}) {
            (self.log)(format!("no se pudo guardar config.toml: {e}"));
        }
    }

    fn run(&self) {
        loop {
            let batch = {
                let mut g = crate::diag::lock_ok(&self.slot);
                loop {
                    if !g.pending.is_empty() {
                        g.busy = true;
                        break std::mem::take(&mut g.pending);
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
            self.write(&batch);
            crate::diag::lock_ok(&self.slot).busy = false;
            self.cv.notify_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn tmpdir(n: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("agm-settings-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn keys(issues: &[ConfigIssue]) -> Vec<&str> {
        issues.iter().map(|i| i.key.as_str()).collect()
    }

    #[test]
    fn paste_confirm_por_defecto_valido_e_invalido() {
        let (c, i) = parse_config("cmd = \"bash\"\n");
        assert!(i.is_empty());
        assert_eq!(c.paste_confirm, None);
        assert!(c.paste_confirm_on(), "configs antiguas: confirmar");
        let (c, i) = parse_config("paste_confirm = false\n");
        assert!(i.is_empty());
        assert!(!c.paste_confirm_on());
        let (c, i) = parse_config("paste_confirm = true\n");
        assert!(i.is_empty() && c.paste_confirm_on());
        let (c, i) = parse_config("paste_confirm = \"x\"\n");
        assert_eq!(i.len(), 1);
        assert_eq!(i[0].key, "paste_confirm");
        assert!(c.paste_confirm_on(), "inválido: valor seguro");
    }

    #[test]
    fn valido_completo_sin_avisos() {
        let (c, i) = parse_config(
            "cmd = \"bash\"\ntheme = \"light\"\nfont_px = 8\ndnd = false\nhide_ignored = true\n\
             wrap_default_code = true\nhidden_patterns = [\"*.log\", \"node_modules\"]\n\
             [keys]\npalette = \"Ctrl+Shift+P\"\nzoom_in = \"Ctrl++\"\n",
        );
        assert!(i.is_empty(), "{i:?}");
        assert_eq!(c.cmd.as_deref(), Some("bash"));
        assert_eq!(c.theme, Some(ThemeId::Light));
        assert_eq!(c.font_px, Some(8));
        assert_eq!(c.dnd, Some(false));
        assert_eq!(c.hide_ignored, Some(true));
        assert_eq!(c.wrap_default_code, Some(true));
        assert_eq!(c.hidden_patterns.as_deref().unwrap().len(), 2);
        assert_eq!(c.keys["palette"], "Ctrl+Shift+P");
        assert_eq!(c.keys.len(), 2);
    }

    #[test]
    fn v16_sigue_cargando_identico() {
        let (c, i) = parse_config("cmd = \"bash\"\ndesconocida = 3\ndistro = \"Debian\"\n");
        assert!(i.is_empty());
        assert_eq!(
            c,
            Config {
                cmd: Some("bash".into()),
                distro: Some("Debian".into()),
                ..Config::default()
            }
        );
        assert_eq!(parse_config("").0, Config::default());
    }

    #[test]
    fn tema_desconocido_es_oscuro_con_aviso() {
        let (c, i) = parse_config("theme = \"x\"\nfont_px = 12\n");
        assert_eq!(c.theme, Some(ThemeId::Dark));
        assert_eq!(c.font_px, Some(12), "lo demás se aplica");
        assert_eq!(keys(&i), ["theme"]);
        assert!(i[0].reason.contains("\"x\""));
        for id in ThemeId::ALL {
            assert!(i[0].reason.contains(theme_name(id)));
        }
        assert_eq!(
            parse_config("theme = \"VSCode\"").0.theme,
            Some(ThemeId::VsCode)
        );
        assert_eq!(
            parse_config("theme = \"claro\"").0.theme,
            Some(ThemeId::Light)
        );
        for alias in ["clay", "arcilla", "beige"] {
            assert_eq!(
                parse_config(&format!("theme = \"{alias}\"")).0.theme,
                Some(ThemeId::Clay)
            );
        }
        for alias in ["earth", "tierra", "EARTH", "Tierra"] {
            assert_eq!(
                parse_config(&format!("theme = \"{alias}\"")).0.theme,
                Some(ThemeId::Earth)
            );
        }
    }

    #[test]
    fn nombres_de_tema_ida_y_vuelta() {
        for id in ThemeId::ALL {
            assert_eq!(theme_from_name(theme_name(id)), Some(id));
        }
    }

    #[test]
    fn font_px_rango_y_tipo() {
        for (src, ok) in [
            ("font_px = 8", Some(8)),
            ("font_px = 32", Some(32)),
            ("font_px = 7", None),
            ("font_px = 33", None),
            ("font_px = 99", None),
            ("font_px = -1", None),
            ("font_px = 12.5", None),
            ("font_px = \"14\"", None),
            ("font_px = true", None),
        ] {
            let (c, i) = parse_config(src);
            assert_eq!(c.font_px, ok, "{src}");
            assert_eq!(i.is_empty(), ok.is_some(), "{src}: {i:?}");
        }
    }

    #[test]
    fn campo_invalido_no_impide_los_demas() {
        let (c, i) = parse_config("font_px = 99\ncmd = \"bash\"\ndnd = false\ntheme = \"dark\"\n");
        assert_eq!(c.font_px, None);
        assert_eq!(c.cmd.as_deref(), Some("bash"));
        assert_eq!(c.dnd, Some(false));
        assert_eq!(keys(&i), ["font_px"]);
        assert!(i[0].reason.contains("8–32"));
    }

    #[test]
    fn tipos_erroneos_por_campo() {
        let (c, i) = parse_config(
            "cmd = 3\ncwd = true\nsocket = []\nsession = 1.5\ndistro = {a=1}\nwrap_default_code = \"si\"\n\
             dnd = 1\nhide_ignored = \"no\"\ntheme = 4\nhidden_patterns = \"x\"\nkeys = 3\n",
        );
        assert_eq!(c, Config::default());
        assert_eq!(
            keys(&i),
            [
                "cmd",
                "cwd",
                "socket",
                "session",
                "distro",
                "wrap_default_code",
                "dnd",
                "hide_ignored",
                "theme",
                "hidden_patterns",
                "keys"
            ]
        );
    }

    #[test]
    fn glob_invalido_se_descarta_solo_ese() {
        let (c, i) = parse_config("hidden_patterns = [\"*.log\", \"{a\", \"\", 3, \"ok\"]");
        assert_eq!(c.hidden_patterns.unwrap(), ["*.log", "ok"]);
        assert_eq!(
            keys(&i),
            [
                "hidden_patterns[1]",
                "hidden_patterns[2]",
                "hidden_patterns[3]"
            ]
        );
    }

    #[test]
    fn atajos_parseables_y_no() {
        for ok in [
            "Ctrl+B",
            "ctrl+shift+p",
            "F5",
            "Alt+F4",
            "Ctrl+1",
            "Ctrl++",
            "Enter",
            "Ctrl+Alt+Left",
            "Win+E",
            "Ctrl+,",
            "Shift+F24",
        ] {
            assert!(chord_is_valid(ok), "{ok}");
        }
        for bad in [
            "",
            " ",
            "Ctrl+",
            "Ctrl+Ctrl+B",
            "Hyper+B",
            "Ctrl+Shift",
            "F25",
            "F0",
            "Ctrl+Fx",
            "Ctrl+AB",
            "+B",
            "Ctrl++B",
            "Ctrl+ +",
        ] {
            assert!(!chord_is_valid(bad), "{bad:?}");
        }
        let (c, i) = parse_config("[keys]\nok = \"Ctrl+B\"\nmal = \"Ctrl+\"\nnum = 3\n");
        assert_eq!(c.keys.keys().collect::<Vec<_>>(), ["ok"]);
        assert_eq!(keys(&i), ["keys.mal", "keys.num"]);
    }

    #[test]
    fn sintaxis_rota_da_defecto_y_linea() {
        let (c, i) = parse_config("cmd = \"bash\"\n\nfont_px = = 3\n");
        assert_eq!(c, Config::default());
        assert_eq!(i.len(), 1);
        assert_eq!(i[0].key, CONFIG_FILE);
        assert!(i[0].reason.contains("línea 3"), "{}", i[0].reason);
        let (c, i) = parse_config("= roto [[");
        assert_eq!(c, Config::default());
        assert!(i[0].reason.contains("línea 1"));
    }

    #[test]
    fn entradas_hostiles_no_entran_en_panico() {
        for s in [
            "\0",
            "\u{feff}",
            "[[[[",
            "a = \"",
            "a.b.c = 1\n[a]\nb = 2",
            "keys.x = 1",
            "[keys]\n[keys]",
        ] {
            let _ = parse_config(s);
        }
        let d = tmpdir("hostil");
        std::fs::write(d.join(CONFIG_FILE), [0xff, 0xfe, 0x00]).unwrap();
        let (c, i) = load_config_checked(&d);
        assert_eq!(c, Config::default());
        assert!(i[0].reason.contains("UTF-8"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn ausente_sin_avisos_y_load_config_delega() {
        let d = tmpdir("ausente");
        let (c, i) = load_config_checked(&d);
        assert_eq!(c, Config::default());
        assert!(i.is_empty());
        std::fs::write(d.join(CONFIG_FILE), "font_px = 99\ncmd = \"zsh\"\n").unwrap();
        assert_eq!(crate::state::load_config(&d).cmd.as_deref(), Some("zsh"));
        assert_eq!(load_config_checked(&d).1.len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn resumen_acota_a_tres() {
        let mk = |n: usize| {
            (0..n)
                .map(|k| ConfigIssue::new(format!("k{k}"), "mal"))
                .collect::<Vec<_>>()
        };
        assert_eq!(issues_summary(&mk(2)), "k0: mal · k1: mal");
        assert!(issues_summary(&mk(5)).ends_with("y 2 más"));
    }

    #[test]
    fn aviso_de_arranque_se_entrega_una_vez() {
        set_startup_notice("x".into());
        assert_eq!(take_startup_notice().as_deref(), Some("x"));
        assert_eq!(take_startup_notice(), None);
    }

    const CON_COMENTARIOS: &str = "# mi config\ncmd = \"bash\" # shell\ntheme = \"dark\" # tema\ndesconocida = 3\n\n[otra]\nx = 1 # nota\n";

    #[test]
    fn guardar_conserva_comentarios_y_claves_desconocidas() {
        let d = tmpdir("conserva");
        std::fs::write(d.join(CONFIG_FILE), CON_COMENTARIOS).unwrap();
        save_setting(&d, "theme", &SettingValue::Str("light".into())).unwrap();
        let t = std::fs::read_to_string(d.join(CONFIG_FILE)).unwrap();
        assert!(t.contains("# mi config"), "{t}");
        assert!(t.contains("cmd = \"bash\" # shell"), "{t}");
        assert!(t.contains("theme = \"light\" # tema"), "{t}");
        assert!(t.contains("desconocida = 3"), "{t}");
        assert!(t.contains("[otra]\nx = 1 # nota"), "{t}");
        assert_eq!(load_config_checked(&d).0.theme, Some(ThemeId::Light));
        assert!(!d.join("config.toml.tmp").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn story_107_keys_con_id_con_puntos_y_restablecer_conserva_comentarios() {
        let d = tmpdir("keys107");
        std::fs::write(
            d.join(CONFIG_FILE),
            "# mi config\n# atajos\n[keys]\n\"global.usage\" = \"Ctrl+Shift+G\" # uso\n\"global.close_tab\" = \"Ctrl+Shift+Q\" # cerrar\n",
        )
        .unwrap();
        save_setting(
            &d,
            "keys.terminals.split_cols",
            &SettingValue::Str("Ctrl+Shift+Y".into()),
        )
        .unwrap();
        let (c, i) = load_config_checked(&d);
        assert!(i.is_empty(), "{i:?}");
        assert_eq!(c.keys["terminals.split_cols"], "Ctrl+Shift+Y");
        assert_eq!(c.keys["global.usage"], "Ctrl+Shift+G");
        // restablecer uno: la clave desaparece y lo demás (comentarios incluidos) se queda
        save_setting(&d, "keys.global.usage", &SettingValue::Unset).unwrap();
        let t = std::fs::read_to_string(d.join(CONFIG_FILE)).unwrap();
        assert!(t.contains("# mi config") && t.contains("# atajos"), "{t}");
        assert!(!t.contains("global.usage"), "{t}");
        let (c, _) = load_config_checked(&d);
        assert_eq!(c.keys.len(), 2, "{:?}", c.keys);
        assert!(
            t.contains("\"global.close_tab\" = \"Ctrl+Shift+Q\" # cerrar"),
            "{t}"
        );
        // con comentario propio en `[keys]` la tabla se conserva; sin él, vacía desaparece
        save_setting(&d, "keys.terminals.split_cols", &SettingValue::Unset).unwrap();
        save_setting(&d, "keys.global.close_tab", &SettingValue::Unset).unwrap();
        let t = std::fs::read_to_string(d.join(CONFIG_FILE)).unwrap();
        assert!(t.contains("# atajos"), "{t}");
        let sin = tmpdir("keys107c");
        save_setting(&sin, "theme", &SettingValue::Str("dark".into())).unwrap();
        save_setting(
            &sin,
            "keys.global.usage",
            &SettingValue::Str("Ctrl+Shift+G".into()),
        )
        .unwrap();
        save_setting(&sin, "keys.global.usage", &SettingValue::Unset).unwrap();
        let t = std::fs::read_to_string(sin.join(CONFIG_FILE)).unwrap();
        assert!(!t.contains("[keys]") && t.contains("theme"), "{t}");
        let _ = std::fs::remove_dir_all(&sin);
        // quitar lo que no existe no crea nada
        let vacio = tmpdir("keys107b");
        save_setting(&vacio, "keys.global.usage", &SettingValue::Unset).unwrap();
        assert!(
            !vacio.join(CONFIG_FILE).exists()
                || !std::fs::read_to_string(vacio.join(CONFIG_FILE))
                    .unwrap()
                    .contains("[keys]")
        );
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&vacio);
    }

    #[test]
    fn guardar_crea_archivo_y_todos_los_tipos() {
        let d = tmpdir("tipos");
        save_setting(&d, "font_px", &SettingValue::Int(14)).unwrap();
        save_setting(&d, "dnd", &SettingValue::Bool(false)).unwrap();
        save_setting(
            &d,
            "hidden_patterns",
            &SettingValue::List(vec!["*.log".into(), "tmp".into()]),
        )
        .unwrap();
        save_setting(&d, "keys.palette", &SettingValue::Str("Ctrl+K".into())).unwrap();
        save_setting(&d, "keys.zoom", &SettingValue::Str("Ctrl++".into())).unwrap();
        let (c, i) = load_config_checked(&d);
        assert!(i.is_empty(), "{i:?}");
        assert_eq!(c.font_px, Some(14));
        assert_eq!(c.dnd, Some(false));
        assert_eq!(c.hidden_patterns.unwrap(), ["*.log", "tmp"]);
        assert_eq!(c.keys["palette"], "Ctrl+K");
        assert_eq!(c.keys["zoom"], "Ctrl++");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn guardar_claves_invalidas_y_sintaxis_rota_no_tocan_el_archivo() {
        let d = tmpdir("rota");
        std::fs::write(d.join(CONFIG_FILE), "= roto [[").unwrap();
        let e = save_setting(&d, "theme", &SettingValue::Str("light".into())).unwrap_err();
        assert!(matches!(e, SaveError::Syntax(_)), "{e}");
        assert_eq!(
            std::fs::read_to_string(d.join(CONFIG_FILE)).unwrap(),
            "= roto [["
        );
        std::fs::write(d.join(CONFIG_FILE), "keys = 3\n").unwrap();
        assert!(matches!(
            save_setting(&d, "keys.a", &SettingValue::Str("F1".into())),
            Err(SaveError::BadKey(_))
        ));
        assert!(matches!(
            save_setting(&d, "a.b.c", &SettingValue::Bool(true)),
            Err(SaveError::BadKey(_))
        ));
        assert!(matches!(
            save_setting(&d, "", &SettingValue::Bool(true)),
            Err(SaveError::BadKey(_))
        ));
        assert_eq!(
            std::fs::read_to_string(d.join(CONFIG_FILE)).unwrap(),
            "keys = 3\n"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn dos_guardados_seguidos_gana_el_ultimo() {
        let d = tmpdir("dos");
        std::fs::write(d.join(CONFIG_FILE), CON_COMENTARIOS).unwrap();
        save_setting(&d, "theme", &SettingValue::Str("light".into())).unwrap();
        save_setting(&d, "theme", &SettingValue::Str("vscode".into())).unwrap();
        assert_eq!(load_config_checked(&d).0.theme, Some(ThemeId::VsCode));
        let t = std::fs::read_to_string(d.join(CONFIG_FILE)).unwrap();
        assert_eq!(t.matches("theme").count(), 1, "{t}");
        assert!(t.contains("# mi config"));
        let _ = std::fs::remove_dir_all(&d);
    }

    fn bump_mtime(p: &Path) {
        let f = std::fs::OpenOptions::new().write(true).open(p).unwrap();
        f.set_modified(SystemTime::now() + std::time::Duration::from_secs(5))
            .unwrap();
    }

    #[test]
    fn carrera_de_mtime_no_pisa_la_edicion_manual() {
        let d = tmpdir("carrera");
        std::fs::write(d.join(CONFIG_FILE), "theme = \"dark\"\n").unwrap();
        let n = Cell::new(0);
        let p = d.join(CONFIG_FILE);
        // El «usuario» edita a mano entre la lectura y el guardado (una sola vez).
        save_settings_with(&d, &[("font_px".into(), SettingValue::Int(20))], &|| {
            if n.get() == 0 {
                std::fs::write(&p, "theme = \"dark\"\n# mi nota manual\nmanual = 1\n").unwrap();
                bump_mtime(&p);
            }
            n.set(n.get() + 1);
        })
        .unwrap();
        assert_eq!(n.get(), 2, "un reintento");
        let t = std::fs::read_to_string(&p).unwrap();
        assert!(
            t.contains("# mi nota manual") && t.contains("manual = 1"),
            "{t}"
        );
        assert_eq!(load_config_checked(&d).0.font_px, Some(20));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn carrera_persistente_da_conflicto_sin_escribir() {
        let d = tmpdir("carrera2");
        let p = d.join(CONFIG_FILE);
        std::fs::write(&p, "a = 0\n").unwrap();
        let n = Cell::new(0u32);
        let r = save_settings_with(&d, &[("font_px".into(), SettingValue::Int(20))], &|| {
            n.set(n.get() + 1);
            std::fs::write(&p, format!("a = {}\n", n.get())).unwrap();
            bump_mtime(&p);
            let f = std::fs::OpenOptions::new().write(true).open(&p).unwrap();
            f.set_modified(
                SystemTime::now() + std::time::Duration::from_secs(10 + u64::from(n.get())),
            )
            .unwrap();
        });
        assert!(matches!(r, Err(SaveError::Conflict)));
        assert_eq!(n.get() as usize, MAX_ATTEMPTS);
        assert_eq!(
            std::fs::read_to_string(&p).unwrap(),
            format!("a = {}\n", MAX_ATTEMPTS)
        );
        assert!(!d.join("config.toml.tmp").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn escritor_coalescente_gana_el_ultimo_y_flush() {
        let d = tmpdir("writer");
        std::fs::write(d.join(CONFIG_FILE), CON_COMENTARIOS).unwrap();
        let w = ConfigWriter::new(&d, |m| panic!("{m}"));
        for n in 8..=32 {
            w.submit("font_px", SettingValue::Int(n));
        }
        w.submit("theme", SettingValue::Str("light".into()));
        assert!(w.flush(std::time::Duration::from_secs(5)));
        let (c, i) = load_config_checked(&d);
        assert!(i.is_empty());
        assert_eq!(c.font_px, Some(32));
        assert_eq!(c.theme, Some(ThemeId::Light));
        assert!(std::fs::read_to_string(d.join(CONFIG_FILE))
            .unwrap()
            .contains("desconocida = 3"));
        drop(w);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn escritor_registra_el_fallo() {
        let d = tmpdir("writer-err");
        std::fs::write(d.join(CONFIG_FILE), "= roto").unwrap();
        let logs = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let l2 = logs.clone();
        let w = ConfigWriter::new(&d, move |m| l2.lock().unwrap().push(m));
        w.submit("dnd", SettingValue::Bool(true));
        assert!(w.flush(std::time::Duration::from_secs(5)));
        assert!(logs.lock().unwrap()[0].contains("sintaxis"));
        assert_eq!(
            std::fs::read_to_string(d.join(CONFIG_FILE)).unwrap(),
            "= roto"
        );
        drop(w);
        let _ = std::fs::remove_dir_all(&d);
    }

    // ---- QA 103 ----
    #[test]
    fn qa_v16_real_con_comentarios_y_bom_y_crlf_sin_avisos() {
        let v16 = "# AGCIA\r\ncmd = \"bash\"\r\ncwd = \"/home/x\"\r\nsocket = \"agm\"\r\nsession = \"s\"\r\ndistro = \"Ubuntu\"\r\nwrap_default_code = true\r\n";
        let (c, i) = parse_config(v16);
        assert!(i.is_empty(), "{i:?}");
        assert_eq!(c.wrap_default_code, Some(true));
        // BOM (Bloc de notas de Windows lo añade): debe cargar igual que antes y sin avisos.
        let (c2, i2) = parse_config(&format!("\u{feff}{v16}"));
        assert!(i2.is_empty(), "BOM: {i2:?}");
        assert_eq!(c2, c);
    }

    #[test]
    fn qa_guardar_con_bom_y_crlf_conserva_todo() {
        let d = tmpdir("qa-bom");
        let orig = "\u{feff}# c\r\ncmd = \"bash\"\r\ndesconocida = 3\r\n";
        std::fs::write(d.join(CONFIG_FILE), orig).unwrap();
        save_setting(&d, "theme", &SettingValue::Str("vscode".into())).unwrap();
        let t = std::fs::read_to_string(d.join(CONFIG_FILE)).unwrap();
        assert!(
            t.contains("# c") && t.contains("desconocida = 3") && t.contains("vscode"),
            "{t:?}"
        );
        assert!(
            t.contains("\r\ncmd") && t.starts_with('\u{feff}'),
            "BOM/CRLF conservados: {t:?}"
        );
        assert!(
            !t.replace("\r\n", "").contains('\n'),
            "sin LF sueltos: {t:?}"
        );
        let (_, i) = parse_config(&t);
        assert!(i.is_empty(), "{i:?}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn qa_solo_lectura_da_error_sin_panico() {
        use std::os::unix::fs::PermissionsExt;
        let d = tmpdir("qa-ro");
        std::fs::write(d.join(CONFIG_FILE), "cmd = \"x\"\n").unwrap();
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o500)).unwrap();
        let r = save_setting(&d, "theme", &SettingValue::Str("dark".into()));
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700)).unwrap();
        if unsafe { libc_geteuid() } != 0 {
            assert!(matches!(r, Err(SaveError::Io(_))), "{r:?}");
        }
        assert_eq!(
            std::fs::read_to_string(d.join(CONFIG_FILE)).unwrap(),
            "cmd = \"x\"\n"
        );
        let _ = std::fs::remove_dir_all(&d);
    }
    #[cfg(unix)]
    unsafe fn libc_geteuid() -> u32 {
        std::fs::metadata("/proc/self")
            .map(|m| std::os::unix::fs::MetadataExt::uid(&m))
            .unwrap_or(1000)
    }

    #[cfg(windows)]
    #[test]
    fn qa_windows_archivo_de_solo_lectura_da_error_sin_panico() {
        let d = tmpdir("qa-win-ro");
        let f = d.join(CONFIG_FILE);
        std::fs::write(&f, "cmd = \"x\"\n").unwrap();
        let mut perm = std::fs::metadata(&f).unwrap().permissions();
        perm.set_readonly(true);
        std::fs::set_permissions(&f, perm).unwrap();
        let r = save_setting(&d, "theme", &SettingValue::Str("dark".into()));
        let mut perm = std::fs::metadata(&f).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(false);
        std::fs::set_permissions(&f, perm).unwrap();
        println!("resultado solo lectura: {r:?}");
        match r {
            Err(e) => assert!(!e.to_string().is_empty()),
            Ok(()) => {
                panic!("el guardado sobre un archivo de solo lectura no debería pasar en silencio")
            }
        }
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "cmd = \"x\"\n");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Manual (QA 103): `AGM_QA_UNC_DIR=\\wsl.localhost\Ubuntu\...` con `--ignored`.
    #[test]
    #[ignore]
    fn qa_ruta_unc() {
        let Some(d) = std::env::var_os("AGM_QA_UNC_DIR") else {
            return;
        };
        let d = std::path::PathBuf::from(d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(CONFIG_FILE), "# c\r\ndesconocida = 3\r\n").unwrap();
        save_setting(&d, "theme", &SettingValue::Str("light".into())).unwrap();
        save_setting(&d, "font_px", &SettingValue::Int(14)).unwrap();
        let t = std::fs::read_to_string(d.join(CONFIG_FILE)).unwrap();
        println!("{t:?}");
        assert!(t.contains("# c") && t.contains("desconocida = 3") && t.contains("light"));
        assert!(load_config_checked(&d).1.is_empty());
    }

    // ---- story 124: patrones por proyecto
    #[test]
    fn clave_de_proyecto_estable() {
        assert_eq!(project_key("c:\\Users\\a\\p\\"), "C:/Users/a/p");
        assert_eq!(project_key("/mnt/c/Users/a/p"), "C:/Users/a/p");
        assert_eq!(project_key("\\\\wsl$\\Ubuntu\\home\\a\\p"), "/home/a/p");
        assert_eq!(project_key("\\\\wsl.localhost\\Ubuntu\\home\\a"), "/home/a");
        assert_eq!(project_key("/home//a/p/"), "/home/a/p");
        assert_eq!(project_key("C:"), "C:/");
        assert_eq!(project_key("/"), "/");
        assert_eq!(project_key("/mnt/data/x"), "/mnt/data/x");
        assert_eq!(fold_key("C:/Users/A"), "c:/users/a");
        assert_eq!(fold_key("/Home/A"), "/Home/A");
    }

    #[test]
    fn parse_proyectos_valida_campo_a_campo() {
        let (c, i) = parse_config(
            "[projects.\"C:/Mi Proyecto\"]\nhidden_patterns = [\"*.log\", \"{a\", 3]\n\
             [projects.\"/home/a/p\"]\nhidden_patterns = \"x\"\n[projects.otro]\nx = 1\n",
        );
        assert_eq!(c.projects["c:/mi proyecto"], ["*.log"]);
        let keys: Vec<_> = i.iter().map(|i| i.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "projects.\"/home/a/p\".hidden_patterns",
                "projects.\"C:/Mi Proyecto\".hidden_patterns[1]",
                "projects.\"C:/Mi Proyecto\".hidden_patterns[2]"
            ]
        );
        let (_, i) = parse_config("projects = 3");
        assert_eq!(i[0].key, "projects");
    }

    #[test]
    fn guardar_patrones_de_proyecto_conserva_comentarios_y_entrecomilla() {
        let base = "# mi config\ndnd = true # silencio\n";
        let k = "projects:/home/a/mi \"proyecto\" [x]";
        let out = apply_setting(base, k, &SettingValue::List(vec!["*.log".into()])).unwrap();
        assert!(out.contains("# mi config") && out.contains("dnd = true # silencio"));
        let (c, i) = parse_config(&out);
        assert!(i.is_empty(), "{i:?}\n{out}");
        assert_eq!(c.projects["/home/a/mi \"proyecto\" [x]"], ["*.log"]);
        // otra grafía de la misma ruta reutiliza la clave y no duplica
        let k2 = "projects:C:\\Users\\a\\p";
        let o1 = apply_setting("", k2, &SettingValue::List(vec!["a".into()])).unwrap();
        let o2 = apply_setting(
            &o1,
            "projects:/mnt/c/users/a/p",
            &SettingValue::List(vec!["b".into()]),
        )
        .unwrap();
        assert_eq!(o2.matches("[projects.").count(), 1, "{o2}");
        assert_eq!(parse_config(&o2).0.projects["c:/users/a/p"], ["b"]);
        // quitar: lista vacía o Unset limpia las tablas vacías
        let o3 = apply_setting(&o2, k2, &SettingValue::List(vec![])).unwrap();
        assert!(!o3.contains("projects"), "{o3}");
        assert_eq!(apply_setting(&o2, k2, &SettingValue::Unset).unwrap(), o3);
        assert!(apply_setting("projects = 3", k2, &SettingValue::List(vec!["a".into()])).is_err());
    }

    // ---- QA 124: normalización con grafías mixtas, acentos, espacios y comillas
    #[test]
    fn qa124_las_grafias_de_un_mismo_proyecto_convergen() {
        let wsl = [
            "/home/ángel/Mi Proyecto",
            "\\\\wsl$\\Ubuntu\\home\\ángel\\Mi Proyecto",
            "\\\\wsl.localhost\\Ubuntu\\home\\ángel\\Mi Proyecto\\",
            "\\\\WSL.LOCALHOST\\Ubuntu\\home\\ángel\\Mi Proyecto",
            "//wsl$/Ubuntu/home/ángel/Mi Proyecto/",
        ];
        for p in wsl {
            assert_eq!(project_key(p), "/home/ángel/Mi Proyecto", "{p}");
        }
        assert_eq!(project_key("\\\\wsl$\\Ubuntu"), "/");
        let win = [
            "C:\\Users\\Ángel\\Mi Proyecto",
            "c:\\users\\Ángel\\Mi Proyecto\\",
            "/mnt/c/Users/Ángel/Mi Proyecto",
            "C:/Users/Ángel/Mi Proyecto",
        ];
        let f: Vec<_> = win.iter().map(|p| fold_key(&project_key(p))).collect();
        assert!(f.windows(2).all(|w| w[0] == w[1]), "{f:?}");
        // las rutas WSL SÍ distinguen mayúsculas; dos proyectos distintos no se mezclan
        assert_ne!(
            fold_key(&project_key("/home/a/P")),
            fold_key(&project_key("/home/a/p"))
        );
        assert_ne!(
            fold_key(&project_key("/mnt/c/a")),
            fold_key(&project_key("/mnt/d/a"))
        );
    }

    #[test]
    fn qa124_dos_proyectos_no_comparten_y_la_clave_rara_no_rompe_el_archivo() {
        let ka = "projects:\\\\wsl$\\Ubuntu\\home\\ángel\\pa \"x\" 'y' [z] \\w";
        let kb = "projects:C:\\Users\\a\\b";
        let o = apply_setting("", ka, &SettingValue::List(vec!["*.log".into()])).unwrap();
        let o = apply_setting(&o, kb, &SettingValue::List(vec!["*.tmp".into()])).unwrap();
        let (c, i) = parse_config(&o);
        assert!(i.is_empty(), "{i:?}\n{o}");
        assert_eq!(c.projects.len(), 2, "{o}");
        assert_eq!(c.projects["/home/ángel/pa \"x\" 'y' [z] /w"], ["*.log"]);
        assert_eq!(c.projects["c:/users/a/b"], ["*.tmp"]);
        // quitar uno deja el otro y el archivo sigue siendo válido
        let o2 = apply_setting(&o, ka, &SettingValue::Unset).unwrap();
        let (c2, i2) = parse_config(&o2);
        assert!(i2.is_empty(), "{o2}");
        assert_eq!(c2.projects.len(), 1);
        assert!(c2.projects.contains_key("c:/users/a/b"));
    }

    #[test]
    fn qa124_patron_invalido_por_proyecto_avisa_y_conserva_los_validos() {
        let (c, i) =
            parse_config("[projects.\"/home/a/p\"]\nhidden_patterns = [\"{ab\", \"*.log\"]\n");
        assert_eq!(c.projects["/home/a/p"], ["*.log"]);
        assert_eq!(i.len(), 1);
        assert_eq!(i[0].key, "projects.\"/home/a/p\".hidden_patterns[0]");
        // dos grafías de la misma ruta en el archivo se fusionan sin duplicar
        let (c, _) = parse_config(
            "[projects.\"/mnt/c/x\"]\nhidden_patterns=[\"a\"]\n[projects.\"C:\\\\x\"]\nhidden_patterns=[\"a\",\"b\"]\n",
        );
        assert_eq!(c.projects["c:/x"], ["a", "b"]);
    }
}
