//! Story 26 (R10): `install-hooks` / `uninstall-hooks` sobre `settings.json` de Claude, Antigravity
//! (`~/.gemini/config/hooks.json`), Gemini CLI (`~/.gemini/settings.json`), Codex (`~/.codex/config.toml`)
//! y OpenCode (`~/.config/opencode/plugins/agcia-hooks.js`).
//! Mezcla idempotente con marca `agm-managed`, copia `.agm-bak`, escritura atómica y rechazo claro de ficheros hostiles.
//! No toca los hooks del usuario ni `statusLine`; las claves conservan su orden (`preserve_order`).
use serde_json::{json, Map, Value};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub const MARK: &str = "# agm-managed";
pub const TIMEOUT_SECS: u64 = 60;
/// Eventos que registra AGCIA (architecture §1/§8.2 + `SessionStart`/`PostToolUse` para el estado y la limpieza).
pub const EVENTS: [&str; 9] = [
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PostToolUse",
    "Notification",
    "PermissionRequest",
    "Stop",
    "StopFailure",
    "SessionEnd",
];

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Unchanged,
    Changed { backup: Option<PathBuf> },
}

/// Ruta por defecto: `$CLAUDE_CONFIG_DIR/settings.json` o `$HOME/.claude/settings.json`.
pub fn default_path() -> Result<PathBuf, String> {
    if let Some(d) = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(d).join("settings.json"));
    }
    match std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        Some(h) => Ok(PathBuf::from(h).join(".claude/settings.json")),
        None => Err("no se pudo determinar settings.json (ni CLAUDE_CONFIG_DIR ni HOME)".into()),
    }
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn is_managed(entry: &Value) -> bool {
    entry
        .get("command")
        .and_then(|c| c.as_str())
        .is_some_and(|c| c.contains(MARK))
}
fn group_managed(g: &Value) -> bool {
    g.get("hooks")
        .and_then(|h| h.as_array())
        .is_some_and(|h| h.iter().any(is_managed))
}
fn has_managed(root: &Value) -> bool {
    root.get("hooks")
        .and_then(|h| h.as_object())
        .is_some_and(|h| {
            h.values()
                .filter_map(|a| a.as_array())
                .flatten()
                .any(group_managed)
        })
}

struct Loaded {
    root: Value,
    bytes: Option<Vec<u8>>,
}

fn read_writable_utf8(
    path: &Path,
    create_ok: bool,
    hint_symlink: bool,
) -> Result<Option<(Vec<u8>, String)>, String> {
    let show = path.display();
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if create_ok {
                return Ok(None);
            }
            return Err(format!("{show} no existe: nada que desinstalar"));
        }
        Err(e) => return Err(format!("{show}: {e}")),
        Ok(m) if m.file_type().is_symlink() => {
            return Err(if hint_symlink {
                format!("{show} es un enlace simbólico: no se modifica (apúntalo a un fichero real o usa --settings con la ruta destino)")
            } else {
                format!("{show} es un enlace simbólico: no se modifica")
            });
        }
        Ok(m) if !m.is_file() => return Err(format!("{show} no es un fichero regular")),
        Ok(m) if m.permissions().mode() & 0o200 == 0 => {
            return Err(format!("{show} es de solo lectura: no se modifica"))
        }
        Ok(_) => {}
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{show}: {e}"))?;
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| format!("{show} no es UTF-8: no se modifica"))?
        .to_string();
    Ok(Some((bytes, text)))
}

fn load_json_hooks(
    path: &Path,
    create_ok: bool,
    events: &[&str],
    hint_symlink: bool,
) -> Result<Loaded, String> {
    let show = path.display();
    let Some((bytes, text)) = read_writable_utf8(path, create_ok, hint_symlink)? else {
        return Ok(Loaded {
            root: json!({}),
            bytes: None,
        });
    };
    if text.trim().is_empty() {
        return Err(format!(
            "{show} está vacío: no se modifica (bórralo o escribe `{{}}` si quieres que se cree)"
        ));
    }
    let root: Value = serde_json::from_str(&text)
        .map_err(|e| format!("{show} no es JSON válido ({e}): no se modifica"))?;
    if !root.is_object() {
        return Err(format!(
            "{show}: la raíz debe ser un objeto JSON: no se modifica"
        ));
    }
    match root.get("hooks") {
        None => {}
        Some(Value::Object(h)) => {
            for ev in events {
                if h.get(*ev).is_some_and(|v| !v.is_array()) {
                    return Err(format!(
                        "{show}: `hooks.{ev}` debe ser una lista: no se modifica"
                    ));
                }
            }
        }
        Some(_) => {
            return Err(format!(
                "{show}: `hooks` debe ser un objeto: no se modifica"
            ))
        }
    }
    Ok(Loaded {
        root,
        bytes: Some(bytes),
    })
}

/// Aplica la mezcla en memoria (sin E/S) para `settings.json` estilo Claude / Gemini CLI.
fn merge_json_hooks(
    root: &Value,
    helper: &str,
    events: &[&str],
    agent: Option<&str>,
    timeout: u64,
) -> Value {
    let mut root = root.clone();
    let obj = root.as_object_mut().expect("objeto");
    let hooks = obj
        .entry("hooks")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .expect("objeto hooks");
    let q = shell_quote(helper);
    for ev in events {
        let arr = hooks
            .entry(*ev)
            .or_insert_with(|| Value::Array(vec![]))
            .as_array_mut()
            .expect("lista");
        let cmd = match agent {
            Some(a) => format!("{q} hook --agent {a} {ev} {MARK}"),
            None => format!("{q} hook {ev} {MARK}"),
        };
        let ours = json!({"hooks": [{"type": "command", "command": cmd, "timeout": timeout}]});
        // Sustituye en sitio el primer grupo 100 % nuestro; el resto de entradas gestionadas se retira.
        let pos = arr.iter().position(|g| {
            group_managed(g)
                && g["hooks"]
                    .as_array()
                    .is_some_and(|h| h.iter().all(is_managed))
        });
        let mut seen = false;
        let mut out: Vec<Value> = Vec::with_capacity(arr.len() + 1);
        for (i, g) in arr.drain(..).enumerate() {
            if group_managed(&g) {
                if Some(i) == pos {
                    out.push(ours.clone());
                    seen = true;
                } else {
                    let mut g = g;
                    if let Some(h) = g.get_mut("hooks").and_then(|h| h.as_array_mut()) {
                        h.retain(|e| !is_managed(e));
                        if h.is_empty() {
                            continue;
                        }
                    }
                    out.push(g);
                }
            } else {
                out.push(g);
            }
        }
        if !seen {
            out.push(ours);
        }
        *arr = out;
    }
    root
}

fn unmerged(root: &Value) -> Value {
    let mut root = root.clone();
    let Some(hooks) = root.get_mut("hooks").and_then(|h| h.as_object_mut()) else {
        return root;
    };
    let keys: Vec<String> = hooks.keys().cloned().collect();
    for k in keys {
        let Some(arr) = hooks.get_mut(&k).and_then(|a| a.as_array_mut()) else {
            continue;
        };
        if !arr.iter().any(group_managed) {
            continue;
        }
        let mut out = Vec::new();
        for mut g in arr.drain(..) {
            if group_managed(&g) {
                if let Some(h) = g.get_mut("hooks").and_then(|h| h.as_array_mut()) {
                    h.retain(|e| !is_managed(e));
                    if h.is_empty() {
                        continue;
                    }
                }
            }
            out.push(g);
        }
        if out.is_empty() {
            hooks.remove(&k);
        } else {
            *hooks.get_mut(&k).unwrap() = Value::Array(out);
        }
    }
    if hooks.is_empty() {
        root.as_object_mut().unwrap().remove("hooks");
    }
    root
}

fn bak_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".agm-bak"); // no `.bak`: no pisar una copia del propio usuario
    PathBuf::from(s)
}

/// Escritura atómica: temporal en la misma carpeta + rename; conserva el modo del original.
fn write_atomic(path: &Path, data: &[u8], mode_from: Option<&Path>) -> Result<(), String> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let tmp = dir.join(format!(
        ".{}.agm-tmp-{}",
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        std::process::id()
    ));
    let r = (|| -> std::io::Result<()> {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode_600()
            .open(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        if let Some(m) = mode_from.and_then(|p| std::fs::metadata(p).ok()) {
            std::fs::set_permissions(&tmp, m.permissions())?;
        }
        std::fs::rename(&tmp, path)
    })();
    if let Err(e) = r {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!(
            "no se pudo escribir {}: {e} (el original queda intacto)",
            path.display()
        ));
    }
    Ok(())
}
trait Mode600 {
    fn mode_600(&mut self) -> &mut Self;
}
impl Mode600 for std::fs::OpenOptions {
    fn mode_600(&mut self) -> &mut Self {
        std::os::unix::fs::OpenOptionsExt::mode(self, 0o600)
    }
}

fn pretty(v: &Value) -> Vec<u8> {
    let mut b = serde_json::to_vec_pretty(v).expect("serializar");
    b.push(b'\n');
    b
}

fn install_json_hooks(
    path: &Path,
    helper: &str,
    events: &[&str],
    agent: Option<&str>,
    timeout: u64,
    hint_symlink: bool,
) -> Result<Outcome, String> {
    let l = load_json_hooks(path, true, events, hint_symlink)?;
    let new = merge_json_hooks(&l.root, helper, events, agent, timeout);
    if new == l.root && l.bytes.is_some() {
        return Ok(Outcome::Unchanged);
    }
    if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let mut backup = None;
    if let Some(orig) = &l.bytes {
        let bak = bak_path(path);
        // El .bak guarda el original de verdad: no se pisa si el fichero ya traía hooks nuestros (reinstalación).
        if !has_managed(&l.root) || !bak.exists() {
            write_atomic(&bak, orig, Some(path))?;
            backup = Some(bak);
        }
    }
    write_atomic(path, &pretty(&new), l.bytes.as_ref().map(|_| path))?;
    Ok(Outcome::Changed { backup })
}

fn uninstall_json_hooks(
    path: &Path,
    events: &[&str],
    hint_symlink: bool,
) -> Result<Outcome, String> {
    let l = load_json_hooks(path, false, events, hint_symlink)?;
    if !has_managed(&l.root) {
        return Ok(Outcome::Unchanged);
    }
    let new = unmerged(&l.root);
    // Si el .bak equivale al resultado, se restaura byte a byte (hash idéntico al original).
    let bak = bak_path(path);
    let restored = std::fs::read(&bak)
        .ok()
        .filter(|b| serde_json::from_slice::<Value>(b).ok().as_ref() == Some(&new));
    let data = restored.unwrap_or_else(|| pretty(&new));
    write_atomic(path, &data, Some(path))?;
    Ok(Outcome::Changed { backup: None })
}

pub fn install(path: &Path, helper: &str) -> Result<Outcome, String> {
    install_json_hooks(path, helper, &EVENTS, None, TIMEOUT_SECS, true)
}

pub fn uninstall(path: &Path) -> Result<Outcome, String> {
    uninstall_json_hooks(path, &EVENTS, true)
}

/// Eventos que registra AGCIA para Antigravity en `~/.gemini/config/hooks.json` (solo observación, sin interferir con permisos).
pub const AGY_FLAT_EVENTS: [&str; 4] = ["SessionStart", "PreInvocation", "PostInvocation", "Stop"];
pub const AGY_HOOK_KEY: &str = "agcia";
pub const AGY_TIMEOUT_SECS: u64 = 10;

/// Ruta por defecto de los hooks globales de Antigravity: `$HOME/.gemini/config/hooks.json`.
pub fn default_antigravity_path() -> Result<PathBuf, String> {
    match std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        Some(h) => Ok(PathBuf::from(h).join(".gemini/config/hooks.json")),
        None => Err("no se pudo determinar hooks.json de Antigravity (falta HOME)".into()),
    }
}

/// `true` si existe `$HOME/.gemini` (Antigravity instalado/usado en esta distro).
pub fn antigravity_present() -> bool {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .is_some_and(|h| PathBuf::from(h).join(".gemini").is_dir())
}

fn agy_entry_managed(v: &Value) -> bool {
    if is_managed(v) {
        return true;
    }
    if let Some(a) = v.as_array() {
        return a.iter().any(agy_entry_managed);
    }
    if let Some(o) = v.as_object() {
        return o.values().any(agy_entry_managed);
    }
    false
}

fn load_agy(path: &Path, create_ok: bool) -> Result<Loaded, String> {
    let show = path.display();
    let Some((bytes, text)) = read_writable_utf8(path, create_ok, false)? else {
        return Ok(Loaded {
            root: json!({}),
            bytes: None,
        });
    };
    if text.trim().is_empty() {
        return Err(format!("{show} está vacío: no se modifica"));
    }
    let root: Value = serde_json::from_str(&text)
        .map_err(|e| format!("{show} no es JSON válido ({e}): no se modifica"))?;
    if !root.is_object() {
        return Err(format!(
            "{show}: la raíz debe ser un objeto JSON: no se modifica"
        ));
    }
    Ok(Loaded {
        root,
        bytes: Some(bytes),
    })
}

fn agy_block(helper: &str) -> Value {
    let q = shell_quote(helper);
    let handler = |ev: &str| {
        json!({
            "type": "command",
            "command": format!("{q} hook --agent antigravity {ev} {MARK}"),
            "timeout": AGY_TIMEOUT_SECS,
        })
    };
    let mut m = Map::new();
    for ev in AGY_FLAT_EVENTS {
        m.insert(ev.into(), json!([handler(ev)]));
    }
    m.insert(
        "PostToolUse".into(),
        json!([{"matcher": "*", "hooks": [handler("PostToolUse")]}]),
    );
    Value::Object(m)
}

/// Instala los hooks de AGCIA en `~/.gemini/config/hooks.json` (clave `"agcia"`, idempotente, copia `.agm-bak`).
pub fn install_antigravity(path: &Path, helper: &str) -> Result<Outcome, String> {
    let l = load_agy(path, true)?;
    let mut new = l.root.clone();
    new.as_object_mut()
        .expect("objeto")
        .insert(AGY_HOOK_KEY.into(), agy_block(helper));
    if new == l.root && l.bytes.is_some() {
        return Ok(Outcome::Unchanged);
    }
    if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let mut backup = None;
    if let Some(orig) = &l.bytes {
        let bak = bak_path(path);
        let had = l.root.get(AGY_HOOK_KEY).is_some_and(agy_entry_managed);
        if !had || !bak.exists() {
            write_atomic(&bak, orig, Some(path))?;
            backup = Some(bak);
        }
    }
    write_atomic(path, &pretty(&new), l.bytes.as_ref().map(|_| path))?;
    Ok(Outcome::Changed { backup })
}

/// Quita los hooks de AGCIA de `~/.gemini/config/hooks.json`, conservando los demás hooks del usuario.
pub fn uninstall_antigravity(path: &Path) -> Result<Outcome, String> {
    let l = load_agy(path, false)?;
    if !l.root.get(AGY_HOOK_KEY).is_some_and(agy_entry_managed) {
        return Ok(Outcome::Unchanged);
    }
    let mut new = l.root.clone();
    new.as_object_mut().expect("objeto").remove(AGY_HOOK_KEY);
    let bak = bak_path(path);
    let restored = std::fs::read(&bak)
        .ok()
        .filter(|b| serde_json::from_slice::<Value>(b).ok().as_ref() == Some(&new));
    let data = restored.unwrap_or_else(|| pretty(&new));
    write_atomic(path, &data, Some(path))?;
    Ok(Outcome::Changed { backup: None })
}

/// Eventos de `@google/gemini-cli` que registra AGCIA en `~/.gemini/settings.json` (FR-108, S339).
pub const GEMINI_EVENTS: [&str; 7] = [
    "SessionStart",
    "BeforeAgent",
    "BeforeTool",
    "AfterTool",
    "Notification",
    "AfterAgent",
    "SessionEnd",
];
/// Tiempo límite en milisegundos según el esquema de hooks de Gemini CLI.
pub const GEMINI_TIMEOUT_MS: u64 = 10_000;

/// Ruta por defecto de Gemini CLI: `$HOME/.gemini/settings.json`.
pub fn default_gemini_path() -> Result<PathBuf, String> {
    match std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        Some(h) => Ok(PathBuf::from(h).join(".gemini/settings.json")),
        None => Err("no se pudo determinar settings.json de Gemini (falta HOME)".into()),
    }
}

/// `true` si Gemini CLI parece instalado/configurado bajo `$HOME/.gemini`
/// (existe `settings.json` o ficheros propios de Gemini CLI; no se confunde con Antigravity).
pub fn gemini_present() -> bool {
    let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) else {
        return false;
    };
    let dir = PathBuf::from(home).join(".gemini");
    if !dir.is_dir() {
        return false;
    }
    if std::fs::symlink_metadata(dir.join("settings.json")).is_ok() {
        return true;
    }
    [
        "oauth_creds.json",
        "google_accounts.json",
        "installation_id",
    ]
    .iter()
    .any(|f| dir.join(f).exists())
}

/// Instala los hooks de AGCIA en `~/.gemini/settings.json` (idempotente, copia `.agm-bak`).
pub fn install_gemini(path: &Path, helper: &str) -> Result<Outcome, String> {
    install_json_hooks(
        path,
        helper,
        &GEMINI_EVENTS,
        Some("gemini"),
        GEMINI_TIMEOUT_MS,
        false,
    )
}

/// Quita los hooks de AGCIA de `~/.gemini/settings.json`, conservando los demás hooks y ajustes del usuario.
pub fn uninstall_gemini(path: &Path) -> Result<Outcome, String> {
    uninstall_json_hooks(path, &GEMINI_EVENTS, false)
}

/// Ruta por defecto de Codex: `$HOME/.codex/config.toml`.
pub fn default_codex_path() -> Result<PathBuf, String> {
    match std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        Some(h) => Ok(PathBuf::from(h).join(".codex/config.toml")),
        None => Err("no se pudo determinar config.toml de Codex (falta HOME)".into()),
    }
}

/// `true` si existe `$HOME/.codex` como directorio (o `$HOME/.codex/config.toml`).
pub fn codex_present() -> bool {
    let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) else {
        return false;
    };
    let dir = PathBuf::from(home).join(".codex");
    dir.is_dir() || std::fs::symlink_metadata(dir.join("config.toml")).is_ok()
}

fn codex_notify_array(helper: &str) -> toml_edit::Array {
    let mut arr = toml_edit::Array::new();
    arr.push(helper);
    arr.push("hook");
    arr.push("--agent");
    arr.push("codex");
    arr.push("notify");
    arr.decor_mut().set_suffix(format!(" {MARK}"));
    arr
}

fn codex_notify_strings(item: &toml_edit::Item) -> Option<Vec<&str>> {
    item.as_value()?
        .as_array()?
        .iter()
        .map(|v| v.as_str())
        .collect()
}

fn is_codex_notify_managed(item: &toml_edit::Item) -> bool {
    let Some(s) = codex_notify_strings(item) else {
        return false;
    };
    let is_helper_bin = s.first().is_some_and(|bin| {
        Path::new(bin).file_name().and_then(|n| n.to_str()) == Some("agm-helper")
    });
    is_helper_bin
        && matches!(
            s.get(1..),
            Some(["hook", "--agent", "codex", "notify"] | ["hook", "--agent", "codex"])
        )
}

fn load_codex(
    path: &Path,
    create_ok: bool,
) -> Result<(toml_edit::DocumentMut, Option<Vec<u8>>), String> {
    let show = path.display();
    let Some((bytes, text)) = read_writable_utf8(path, create_ok, false)? else {
        return Ok((toml_edit::DocumentMut::new(), None));
    };
    let doc = text
        .parse::<toml_edit::DocumentMut>()
        .map_err(|e| format!("{show} no es TOML válido ({e}): no se modifica"))?;
    Ok((doc, Some(bytes)))
}

fn toml_value_eq(a: &toml_edit::Value, b: &toml_edit::Value) -> bool {
    use toml_edit::Value as V;
    match (a, b) {
        (V::String(x), V::String(y)) => x.value() == y.value(),
        (V::Integer(x), V::Integer(y)) => x.value() == y.value(),
        (V::Float(x), V::Float(y)) => x.value().to_bits() == y.value().to_bits(),
        (V::Boolean(x), V::Boolean(y)) => x.value() == y.value(),
        (V::Datetime(x), V::Datetime(y)) => x.value().to_string() == y.value().to_string(),
        (V::Array(x), V::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(u, v)| toml_value_eq(u, v))
        }
        (V::InlineTable(x), V::InlineTable(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|yv| toml_value_eq(v, yv)))
        }
        _ => false,
    }
}

fn toml_item_eq(a: &toml_edit::Item, b: &toml_edit::Item) -> bool {
    use toml_edit::Item as I;
    match (a, b) {
        (I::None, I::None) => true,
        (I::Value(x), I::Value(y)) => toml_value_eq(x, y),
        (I::Table(x), I::Table(y)) => toml_table_eq(x, y),
        (I::ArrayOfTables(x), I::ArrayOfTables(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(u, v)| toml_table_eq(u, v))
        }
        _ => false,
    }
}

fn toml_table_eq(a: &toml_edit::Table, b: &toml_edit::Table) -> bool {
    a.len() == b.len()
        && a.iter()
            .all(|(k, v)| b.get(k).is_some_and(|bv| toml_item_eq(v, bv)))
}

/// Instala `notify` de AGCIA en `~/.codex/config.toml` (idempotente, copia `.agm-bak`, no pisa un `notify` ajeno).
pub fn install_codex(path: &Path, helper: &str) -> Result<Outcome, String> {
    let (mut doc, orig_bytes) = load_codex(path, true)?;
    let had_managed = match doc.get("notify") {
        Some(existing) => {
            if !is_codex_notify_managed(existing) {
                return Err(format!(
                    "{}: ya tiene `notify` configurado por el usuario: no se modifica",
                    path.display()
                ));
            }
            if codex_notify_strings(existing)
                .is_some_and(|s| s == [helper, "hook", "--agent", "codex", "notify"])
            {
                return Ok(Outcome::Unchanged);
            }
            true
        }
        None => false,
    };

    let arr = codex_notify_array(helper);
    if had_managed {
        doc["notify"] = toml_edit::value(arr);
    } else {
        doc.insert("notify", toml_edit::value(arr));
        // En TOML toda clave raíz debe ir antes de la primera `[tabla]`.
        doc.as_table_mut().sort_values_by(|_, a, _, b| {
            let a_tab = a.is_table() || a.is_array_of_tables();
            let b_tab = b.is_table() || b.is_array_of_tables();
            a_tab.cmp(&b_tab)
        });
    }

    if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let mut backup = None;
    if let Some(orig) = &orig_bytes {
        let bak = bak_path(path);
        if !had_managed || !bak.exists() {
            write_atomic(&bak, orig, Some(path))?;
            backup = Some(bak);
        }
    }
    let out = doc.to_string();
    write_atomic(path, out.as_bytes(), orig_bytes.as_ref().map(|_| path))?;
    Ok(Outcome::Changed { backup })
}

/// Quita `notify` gestionado por AGCIA de `~/.codex/config.toml`, conservando el resto del archivo o un `notify` ajeno.
pub fn uninstall_codex(path: &Path) -> Result<Outcome, String> {
    let (mut doc, _orig) = load_codex(path, false)?;
    if !doc.get("notify").is_some_and(is_codex_notify_managed) {
        return Ok(Outcome::Unchanged);
    }
    doc.as_table_mut().remove("notify");
    let bak = bak_path(path);
    let restored = std::fs::read(&bak).ok().filter(|b| {
        std::str::from_utf8(b)
            .ok()
            .and_then(|s| s.parse::<toml_edit::DocumentMut>().ok())
            .is_some_and(|bd| toml_table_eq(bd.as_table(), doc.as_table()))
    });
    let data = restored.unwrap_or_else(|| doc.to_string().into_bytes());
    write_atomic(path, &data, Some(path))?;
    Ok(Outcome::Changed { backup: None })
}

pub const OPENCODE_MARK: &str = "// agm-managed";

/// Ruta por defecto del plugin global de OpenCode: `$HOME/.config/opencode/plugins/agcia-hooks.js`.
pub fn default_opencode_path() -> Result<PathBuf, String> {
    match std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        Some(h) => Ok(PathBuf::from(h).join(".config/opencode/plugins/agcia-hooks.js")),
        None => Err("no se pudo determinar plugin de OpenCode (falta HOME)".into()),
    }
}

/// `true` si existe `$HOME/.config/opencode` o `$HOME/.local/share/opencode`.
pub fn opencode_present() -> bool {
    let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) else {
        return false;
    };
    let h = PathBuf::from(home);
    h.join(".config/opencode").is_dir() || h.join(".local/share/opencode").is_dir()
}

fn opencode_plugin_js(helper: &str) -> String {
    let helper_lit = serde_json::to_string(helper).expect("serializar ruta");
    format!(
        r#"{OPENCODE_MARK}
import {{ spawnSync }} from "node:child_process";

const HELPER = {helper_lit};
const EVENTS = new Set([
  "session.created",
  "session.status",
  "session.idle",
  "session.error",
  "permission.asked",
  "permission.updated",
  "permission.replied",
]);

export const AgciaHooks = async () => ({{
  event: async ({{ event }}) => {{
    try {{
      const type = event && typeof event.type === "string" ? event.type : "";
      if (!EVENTS.has(type)) return;
      const payload = JSON.stringify(event);
      if (typeof Bun !== "undefined" && typeof Bun.spawn === "function") {{
        const proc = Bun.spawn([HELPER, "hook", "--agent", "opencode", type], {{
          stdin: new Response(payload),
          stdout: "ignore",
          stderr: "ignore",
        }});
        void proc.exited.catch(() => {{}});
        return;
      }}
      spawnSync(HELPER, ["hook", "--agent", "opencode", type], {{
        input: payload,
        stdio: ["pipe", "ignore", "ignore"],
        timeout: 1500,
        windowsHide: true,
      }});
    }} catch {{
      // No bloquear ni fallar si AGCIA está cerrada.
    }}
  }},
}});
"#
    )
}

/// Instala el plugin global de AGCIA en `~/.config/opencode/plugins/agcia-hooks.js` (idempotente; `.agm-bak` si existía sin marca).
pub fn install_opencode(path: &Path, helper: &str) -> Result<Outcome, String> {
    let existing = read_writable_utf8(path, true, false)?;
    let new_js = opencode_plugin_js(helper);
    if let Some((orig, _)) = &existing {
        if orig == new_js.as_bytes() {
            return Ok(Outcome::Unchanged);
        }
    }
    if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let mut backup = None;
    if let Some((orig, text)) = &existing {
        let had_managed = text.contains(OPENCODE_MARK);
        let bak = bak_path(path);
        if !had_managed {
            write_atomic(&bak, orig, Some(path))?;
            backup = Some(bak);
        }
    }
    write_atomic(path, new_js.as_bytes(), existing.as_ref().map(|_| path))?;
    Ok(Outcome::Changed { backup })
}

/// Desinstala el plugin de OpenCode si lleva la marca `// agm-managed` (restaura `.agm-bak` si existía).
pub fn uninstall_opencode(path: &Path) -> Result<Outcome, String> {
    let Some((_, text)) = read_writable_utf8(path, false, false)? else {
        return Ok(Outcome::Unchanged);
    };
    if !text.contains(OPENCODE_MARK) {
        return Ok(Outcome::Unchanged);
    }
    let bak = bak_path(path);
    if let Ok(orig) = std::fs::read(&bak) {
        write_atomic(path, &orig, Some(path))?;
        let _ = std::fs::remove_file(&bak);
    } else {
        std::fs::remove_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(Outcome::Changed { backup: None })
}

#[cfg(test)]
mod tests {
    use super::*;
    const HELPER: &str = "/home/u/.local/bin/agm-helper";

    fn user_settings() -> String {
        r#"{
    "theme": "dark",
    "statusLine": {"type": "command", "command": "~/bin/status.sh"},
    "hooks": {
        "PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "/usr/bin/mi-hook"}]}],
        "Stop": [{"hooks": []}]
    }
}"#
        .into()
    }
    fn sha(p: &Path) -> Vec<u8> {
        std::fs::read(p).unwrap()
    }
    fn tmp() -> (tempfile::TempDir, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("settings.json");
        (d, p)
    }

    #[test]
    fn idempotente_conserva_usuario_y_desinstala_con_hash_igual() {
        let (_d, p) = tmp();
        std::fs::write(&p, user_settings()).unwrap();
        let orig = sha(&p);
        assert!(matches!(
            install(&p, HELPER).unwrap(),
            Outcome::Changed { backup: Some(_) }
        ));
        let once = sha(&p);
        assert_eq!(install(&p, HELPER).unwrap(), Outcome::Unchanged);
        assert_eq!(sha(&p), once);
        let v: Value = serde_json::from_slice(&once).unwrap();
        // un solo bloque agm-managed por evento
        for ev in EVENTS {
            let n = v["hooks"][ev]
                .as_array()
                .unwrap()
                .iter()
                .filter(|g| group_managed(g))
                .count();
            assert_eq!(n, 1, "{ev}");
        }
        // hooks del usuario y statusLine intactos
        assert_eq!(
            v["hooks"]["PreToolUse"][0]["hooks"][0]["command"],
            "/usr/bin/mi-hook"
        );
        assert_eq!(v["hooks"]["Stop"][0], json!({"hooks": []}));
        assert_eq!(v["statusLine"]["command"], "~/bin/status.sh");
        assert_eq!(
            v["hooks"]["PermissionRequest"][0]["hooks"][0]["timeout"],
            60
        );
        assert!(v["hooks"]["PermissionRequest"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap()
            .ends_with("hook PermissionRequest # agm-managed"));
        assert_eq!(sha(&bak_path(&p)), orig);
        assert_eq!(uninstall(&p).unwrap(), Outcome::Changed { backup: None });
        assert_eq!(
            sha(&p),
            orig,
            "uninstall debe restaurar el contenido original"
        );
        assert_eq!(uninstall(&p).unwrap(), Outcome::Unchanged);
    }

    #[test]
    fn desinstalar_tras_cambios_del_usuario_los_conserva() {
        let (_d, p) = tmp();
        std::fs::write(&p, user_settings()).unwrap();
        install(&p, HELPER).unwrap();
        let mut v: Value = serde_json::from_slice(&sha(&p)).unwrap();
        v["theme"] = "light".into();
        v["hooks"]["Notification"].as_array_mut().unwrap().insert(
            0,
            json!({"hooks": [{"type": "command", "command": "otro"}]}),
        );
        std::fs::write(&p, serde_json::to_vec_pretty(&v).unwrap()).unwrap();
        uninstall(&p).unwrap();
        let v: Value = serde_json::from_slice(&sha(&p)).unwrap();
        assert_eq!(v["theme"], "light");
        assert_eq!(
            v["hooks"]["Notification"],
            json!([{"hooks": [{"type": "command", "command": "otro"}]}])
        );
        assert!(!has_managed(&v));
        assert!(v["hooks"].get("PermissionRequest").is_none());
    }

    #[test]
    fn reinstalar_con_otra_ruta_actualiza_sin_duplicar_ni_pisar_el_bak() {
        let (_d, p) = tmp();
        std::fs::write(&p, user_settings()).unwrap();
        let orig = sha(&p);
        install(&p, HELPER).unwrap();
        install(&p, "/otra/ruta/con espacio/agm-helper").unwrap();
        let v: Value = serde_json::from_slice(&sha(&p)).unwrap();
        assert_eq!(v["hooks"]["Stop"].as_array().unwrap().len(), 2);
        assert_eq!(
            v["hooks"]["Stop"][1]["hooks"][0]["command"],
            "'/otra/ruta/con espacio/agm-helper' hook Stop # agm-managed"
        );
        assert_eq!(sha(&bak_path(&p)), orig);
    }

    #[test]
    fn crea_el_fichero_si_no_existe() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("nuevo/settings.json");
        assert_eq!(
            install(&p, HELPER).unwrap(),
            Outcome::Changed { backup: None }
        );
        assert!(has_managed(&serde_json::from_slice(&sha(&p)).unwrap()));
        assert!(uninstall(&d.path().join("nada.json")).is_err());
    }

    #[test]
    fn hostiles_no_se_corrompen_y_fallan_con_mensaje() {
        let casos: [(&str, &str, &str); 8] = [
            ("vacío", "", "vacío"),
            ("solo espacios", "  \n", "vacío"),
            ("json inválido", "{\"hooks\": ", "JSON válido"),
            ("raíz no objeto", "[1,2]", "objeto"),
            (
                "hooks tipo inesperado",
                r#"{"hooks": []}"#,
                "`hooks` debe ser un objeto",
            ),
            (
                "hooks string",
                r#"{"hooks": "x"}"#,
                "`hooks` debe ser un objeto",
            ),
            (
                "evento no lista",
                r#"{"hooks": {"Stop": {"a": 1}}}"#,
                "debe ser una lista",
            ),
            ("no utf8", "\u{0}", "JSON"),
        ];
        for (n, contenido, msg) in casos {
            let (_d, p) = tmp();
            std::fs::write(&p, contenido).unwrap();
            let e = install(&p, HELPER).unwrap_err();
            assert!(e.contains(msg), "{n}: {e}");
            assert_eq!(
                std::fs::read_to_string(&p).unwrap(),
                contenido,
                "{n}: el original debe quedar intacto"
            );
            assert!(!bak_path(&p).exists(), "{n}: sin .bak si no se modifica");
            assert!(uninstall(&p).is_err(), "{n}");
        }
        let (_d, p) = tmp();
        std::fs::write(&p, [0xff, 0xfe, b'{']).unwrap();
        assert!(install(&p, HELPER).unwrap_err().contains("UTF-8"));
        assert_eq!(std::fs::read(&p).unwrap(), [0xff, 0xfe, b'{']);
    }

    #[test]
    fn symlink_y_solo_lectura_se_rechazan() {
        let (d, p) = tmp();
        let real = d.path().join("real.json");
        std::fs::write(&real, "{}").unwrap();
        std::os::unix::fs::symlink(&real, &p).unwrap();
        let e = install(&p, HELPER).unwrap_err();
        assert!(e.contains("enlace simbólico"), "{e}");
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "{}");
        assert!(std::fs::symlink_metadata(&p)
            .unwrap()
            .file_type()
            .is_symlink());
        // symlink colgante
        let d2 = d.path().join("c.json");
        std::os::unix::fs::symlink(d.path().join("no-existe"), &d2).unwrap();
        assert!(install(&d2, HELPER).is_err());
        assert!(!d.path().join("no-existe").exists());
        // solo lectura
        let (_d3, p3) = tmp();
        std::fs::write(&p3, "{}").unwrap();
        std::fs::set_permissions(&p3, std::fs::Permissions::from_mode(0o444)).unwrap();
        let e = install(&p3, HELPER).unwrap_err();
        assert!(e.contains("solo lectura"), "{e}");
        assert_eq!(std::fs::read_to_string(&p3).unwrap(), "{}");
    }

    #[test]
    fn carpeta_no_escribible_deja_el_original() {
        let (d, p) = tmp();
        std::fs::write(&p, user_settings()).unwrap();
        let orig = sha(&p);
        std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
        let r = install(&p, HELPER);
        std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        // como root la carpeta sí se puede escribir; en cualquier caso, si falla, el original está intacto
        if let Err(e) = r {
            assert_eq!(sha(&p), orig);
            assert!(e.contains("intacto"));
        }
    }

    #[test]
    fn comillas_en_la_ruta_del_helper() {
        assert_eq!(shell_quote("/a b/it's"), "'/a b/it'\\''s'");
    }

    #[test]
    fn antigravity_hooks_instala_conserva_usuario_idempotente_y_desinstala() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("config/hooks.json");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let orig_str = "{\n  \"mi-linter\": {\n    \"PostToolUse\": [{\"matcher\": \"run_command\", \"hooks\": [{\"type\": \"command\", \"command\": \"./lint.sh\"}]}]\n  }\n}\n";
        std::fs::write(&p, orig_str).unwrap();
        let orig = sha(&p);
        assert!(matches!(
            install_antigravity(&p, HELPER).unwrap(),
            Outcome::Changed { backup: Some(_) }
        ));
        let once = sha(&p);
        assert_eq!(install_antigravity(&p, HELPER).unwrap(), Outcome::Unchanged);
        assert_eq!(sha(&p), once);
        let v: Value = serde_json::from_slice(&once).unwrap();
        assert!(v.get("mi-linter").is_some(), "conserva hooks del usuario");
        let ag = &v["agcia"];
        for ev in AGY_FLAT_EVENTS {
            let cmd = ag[ev][0]["command"].as_str().unwrap();
            assert!(
                cmd.contains("--agent antigravity") && cmd.contains(ev) && cmd.ends_with(MARK),
                "{ev}: {cmd}"
            );
        }
        assert_eq!(ag["PostToolUse"][0]["matcher"], "*");
        assert!(ag["PostToolUse"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap()
            .contains("hook --agent antigravity PostToolUse"));
        assert_eq!(
            uninstall_antigravity(&p).unwrap(),
            Outcome::Changed { backup: None }
        );
        assert_eq!(sha(&p), orig, "restaura original byte a byte");
        assert_eq!(uninstall_antigravity(&p).unwrap(), Outcome::Unchanged);
    }

    static HOME_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    struct HomeGuard {
        prev: Option<std::ffi::OsString>,
        _lock: std::sync::MutexGuard<'static, ()>,
    }
    impl HomeGuard {
        fn set(path: &Path) -> Self {
            let lock = HOME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let prev = std::env::var_os("HOME");
            std::env::set_var("HOME", path);
            Self { prev, _lock: lock }
        }
    }
    impl Drop for HomeGuard {
        fn drop(&mut self) {
            match &self.prev {
                Some(v) => std::env::set_var("HOME", v),
                None => std::env::remove_var("HOME"),
            }
        }
    }

    #[test]
    fn gemini_hooks_instala_conserva_usuario_idempotente_y_desinstala() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join(".gemini/settings.json");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let orig_str = r#"{
  "selectedAuthType": "oauth-personal",
  "hooksConfig": { "enabled": true },
  "hooks": {
    "BeforeTool": [{"matcher": "run_shell_command", "hooks": [{"type": "command", "command": "/usr/local/bin/mi-guard.sh"}]}]
  }
}
"#;
        std::fs::write(&p, orig_str).unwrap();
        let orig = sha(&p);
        assert!(matches!(
            install_gemini(&p, HELPER).unwrap(),
            Outcome::Changed { backup: Some(_) }
        ));
        let once = sha(&p);
        assert_eq!(install_gemini(&p, HELPER).unwrap(), Outcome::Unchanged);
        assert_eq!(sha(&p), once);

        let v: Value = serde_json::from_slice(&once).unwrap();
        assert_eq!(v["selectedAuthType"], "oauth-personal");
        assert_eq!(v["hooksConfig"]["enabled"], true);
        assert_eq!(
            v["hooks"]["BeforeTool"][0]["hooks"][0]["command"],
            "/usr/local/bin/mi-guard.sh"
        );
        for ev in GEMINI_EVENTS {
            let arr = v["hooks"][ev].as_array().unwrap();
            let managed: Vec<&Value> = arr.iter().filter(|g| group_managed(g)).collect();
            assert_eq!(managed.len(), 1, "{ev}");
            let h = &managed[0]["hooks"][0];
            assert_eq!(h["type"], "command");
            assert_eq!(h["timeout"], GEMINI_TIMEOUT_MS);
            assert_eq!(
                h["command"],
                format!("'{}' hook --agent gemini {ev} {MARK}", HELPER)
            );
        }
        assert_eq!(sha(&bak_path(&p)), orig);

        // Reinstalar con otra ruta actualiza sin duplicar ni pisar .agm-bak
        install_gemini(&p, "/otro/camino/agm-helper").unwrap();
        let v2: Value = serde_json::from_slice(&sha(&p)).unwrap();
        assert_eq!(v2["hooks"]["BeforeTool"].as_array().unwrap().len(), 2);
        assert_eq!(
            v2["hooks"]["BeforeTool"][1]["hooks"][0]["command"],
            "'/otro/camino/agm-helper' hook --agent gemini BeforeTool # agm-managed"
        );
        assert_eq!(sha(&bak_path(&p)), orig);

        assert_eq!(
            uninstall_gemini(&p).unwrap(),
            Outcome::Changed { backup: None }
        );
        assert_eq!(sha(&p), orig, "restaura el original byte a byte");
        assert_eq!(uninstall_gemini(&p).unwrap(), Outcome::Unchanged);
    }

    #[test]
    fn gemini_rechaza_hostiles_y_no_confunde_antigravity() {
        let d = tempfile::tempdir().unwrap();
        let _g = HomeGuard::set(d.path());
        assert!(!gemini_present());
        assert!(!antigravity_present());

        // Solo `~/.gemini` vacío o con Antigravity (`config/hooks.json`) no activa Gemini CLI.
        std::fs::create_dir_all(d.path().join(".gemini/config")).unwrap();
        std::fs::write(d.path().join(".gemini/config/hooks.json"), "{}").unwrap();
        assert!(antigravity_present());
        assert!(!gemini_present());

        // Con `settings.json` ambos coexisten.
        let gp = d.path().join(".gemini/settings.json");
        std::fs::write(&gp, "{}").unwrap();
        assert!(gemini_present());
        assert!(antigravity_present());

        // Hostiles en Gemini `settings.json`: intacto y sin `.agm-bak`.
        for (nombre, contenido) in [
            ("corrupto", "{\"hooks\":"),
            ("no_objeto", "[]"),
            ("hooks_malo", "{\"hooks\": 42}"),
            ("evento_malo", "{\"hooks\": {\"BeforeTool\": {}}}"),
        ] {
            let p = d.path().join(format!("{nombre}.json"));
            std::fs::write(&p, contenido).unwrap();
            assert!(install_gemini(&p, HELPER).is_err(), "{nombre}");
            assert_eq!(std::fs::read_to_string(&p).unwrap(), contenido);
            assert!(!bak_path(&p).exists());
        }

        // Symlink y solo lectura
        let real = d.path().join("real_gemini.json");
        let sym = d.path().join("sym_gemini.json");
        std::fs::write(&real, "{}").unwrap();
        std::os::unix::fs::symlink(&real, &sym).unwrap();
        assert!(install_gemini(&sym, HELPER)
            .unwrap_err()
            .contains("enlace simbólico"));
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "{}");

        let ro = d.path().join("ro_gemini.json");
        std::fs::write(&ro, "{}").unwrap();
        std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o444)).unwrap();
        assert!(install_gemini(&ro, HELPER)
            .unwrap_err()
            .contains("solo lectura"));
        assert_eq!(std::fs::read_to_string(&ro).unwrap(), "{}");
    }

    #[test]
    fn codex_config_toml_instala_conserva_comentarios_y_tablas_idempotente_y_desinstala() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join(".codex/config.toml");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        // Empieza directamente con tabla para verificar que `notify` se inserta en raíz antes de `[features]`.
        let orig_str = concat!(
            "# Comentario del usuario\n",
            "[features]\n",
            "shell_tool = true\n\n",
            "[projects.\"/tmp/p\"]\n",
            "trust_level = \"trusted\"\n"
        );
        std::fs::write(&p, orig_str).unwrap();
        let orig = sha(&p);

        assert!(matches!(
            install_codex(&p, HELPER).unwrap(),
            Outcome::Changed { backup: Some(_) }
        ));
        let once = sha(&p);
        assert_eq!(install_codex(&p, HELPER).unwrap(), Outcome::Unchanged);
        assert_eq!(sha(&p), once);
        assert_eq!(sha(&bak_path(&p)), orig);

        let text = String::from_utf8(once).unwrap();
        assert!(text.contains("# Comentario del usuario"));
        assert!(text.contains(MARK));
        let doc: toml_edit::DocumentMut = text.parse().unwrap();
        assert_eq!(
            codex_notify_strings(doc.get("notify").expect("notify en raíz")).unwrap(),
            vec![HELPER, "hook", "--agent", "codex", "notify"]
        );
        assert!(
            doc["features"].as_table().unwrap().get("notify").is_none(),
            "no debe caer dentro de [features]:\n{text}"
        );
        assert_eq!(doc["features"]["shell_tool"].as_bool(), Some(true));
        assert_eq!(
            doc["projects"]["/tmp/p"]["trust_level"].as_str(),
            Some("trusted")
        );

        // Reinstalar con otra ruta actualiza in-place sin pisar `.agm-bak`.
        install_codex(&p, "/otra/ruta/agm-helper").unwrap();
        let doc2: toml_edit::DocumentMut = std::fs::read_to_string(&p).unwrap().parse().unwrap();
        assert_eq!(
            codex_notify_strings(doc2.get("notify").unwrap()).unwrap(),
            vec![
                "/otra/ruta/agm-helper",
                "hook",
                "--agent",
                "codex",
                "notify"
            ]
        );
        assert_eq!(sha(&bak_path(&p)), orig);

        // Desinstalar restaura el original byte a byte.
        assert_eq!(
            uninstall_codex(&p).unwrap(),
            Outcome::Changed { backup: None }
        );
        assert_eq!(sha(&p), orig);
        assert_eq!(uninstall_codex(&p).unwrap(), Outcome::Unchanged);
    }

    #[test]
    fn codex_no_pisa_notify_ajeno_ni_archivos_hostiles() {
        let d = tempfile::tempdir().unwrap();
        let _g = HomeGuard::set(d.path());
        assert!(!codex_present());

        std::fs::create_dir_all(d.path().join(".codex")).unwrap();
        assert!(codex_present());

        // `notify` ajeno (array o string): no lo modifica ni crea `.agm-bak`.
        for orig in [
            "model = \"gpt-5\"\nnotify = [\"notify-send\", \"codex\"]\n",
            "notify = \"/usr/local/bin/mi-notify.sh\"\n",
        ] {
            let p = d.path().join(".codex/config.toml");
            let bak = bak_path(&p);
            let _ = std::fs::remove_file(&bak);
            std::fs::write(&p, orig).unwrap();
            let err = install_codex(&p, HELPER).unwrap_err();
            assert!(err.contains("notify"), "{err}");
            assert_eq!(std::fs::read_to_string(&p).unwrap(), orig);
            assert!(!bak.exists());
            assert_eq!(uninstall_codex(&p).unwrap(), Outcome::Unchanged);
            assert_eq!(std::fs::read_to_string(&p).unwrap(), orig);
        }

        // TOML inválido, no-UTF8, symlink, solo lectura
        let bad = d.path().join("bad.toml");
        std::fs::write(&bad, "notify = [\n").unwrap();
        assert!(install_codex(&bad, HELPER).unwrap_err().contains("TOML"));
        assert_eq!(std::fs::read_to_string(&bad).unwrap(), "notify = [\n");
        assert!(!bak_path(&bad).exists());

        let nonutf = d.path().join("bin.toml");
        std::fs::write(&nonutf, [0xff, 0xfe, b'a']).unwrap();
        assert!(install_codex(&nonutf, HELPER)
            .unwrap_err()
            .contains("UTF-8"));
        assert_eq!(std::fs::read(&nonutf).unwrap(), [0xff, 0xfe, b'a']);

        let real = d.path().join("real.toml");
        let sym = d.path().join("sym.toml");
        std::fs::write(&real, "model = \"o3\"\n").unwrap();
        std::os::unix::fs::symlink(&real, &sym).unwrap();
        assert!(install_codex(&sym, HELPER)
            .unwrap_err()
            .contains("enlace simbólico"));

        let ro = d.path().join("ro.toml");
        std::fs::write(&ro, "model = \"o3\"\n").unwrap();
        std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o444)).unwrap();
        assert!(install_codex(&ro, HELPER)
            .unwrap_err()
            .contains("solo lectura"));

        // Desinstalar tras cambios del usuario los conserva intactos.
        let p = d.path().join("editado.toml");
        std::fs::write(&p, "model = \"gpt-5\"\n").unwrap();
        install_codex(&p, HELPER).unwrap();
        let mut edited = std::fs::read_to_string(&p).unwrap();
        edited.push_str("\n# añadido después\nmodel_reasoning_effort = \"high\"\n");
        std::fs::write(&p, edited).unwrap();
        assert_eq!(
            uninstall_codex(&p).unwrap(),
            Outcome::Changed { backup: None }
        );
        let after = std::fs::read_to_string(&p).unwrap();
        assert!(!after.contains("notify"));
        assert!(after.contains("model_reasoning_effort = \"high\""));
        assert!(after.contains("# añadido después"));
    }

    #[test]
    fn opencode_plugin_instala_idempotente_respalda_sin_marca_y_desinstala() {
        let d = tempfile::tempdir().unwrap();
        let _g = HomeGuard::set(d.path());
        assert!(!opencode_present());
        std::fs::create_dir_all(d.path().join(".local/share/opencode")).unwrap();
        assert!(opencode_present());

        let p = default_opencode_path().unwrap();
        assert!(p.ends_with(".config/opencode/plugins/agcia-hooks.js"));

        // Instalación limpia (sin archivo previo): crea padre y escribe plugin ESM sin .agm-bak.
        assert_eq!(
            install_opencode(&p, HELPER).unwrap(),
            Outcome::Changed { backup: None }
        );
        let once = sha(&p);
        let text = String::from_utf8(once.clone()).unwrap();
        assert!(text.starts_with(OPENCODE_MARK));
        for ev in [
            "session.created",
            "session.status",
            "session.idle",
            "session.error",
            "permission.asked",
            "permission.updated",
            "permission.replied",
        ] {
            assert!(text.contains(ev), "falta evento {ev}");
        }
        assert!(text.contains(HELPER));
        assert!(!bak_path(&p).exists());

        // Idempotente.
        assert_eq!(install_opencode(&p, HELPER).unwrap(), Outcome::Unchanged);
        assert_eq!(sha(&p), once);

        // Reinstalar con otra ruta actualiza sin crear .agm-bak.
        assert_eq!(
            install_opencode(&p, "/otro/agm-helper").unwrap(),
            Outcome::Changed { backup: None }
        );
        assert!(String::from_utf8(sha(&p))
            .unwrap()
            .contains("/otro/agm-helper"));

        // Desinstalar borra el plugin si fue creado desde cero.
        assert_eq!(
            uninstall_opencode(&p).unwrap(),
            Outcome::Changed { backup: None }
        );
        assert!(!p.exists());

        // Archivo previo SIN marca: crea `.agm-bak` y lo restaura al desinstalar.
        let custom = "export const Custom = async () => ({});\n";
        std::fs::write(&p, custom).unwrap();
        assert!(matches!(
            install_opencode(&p, HELPER).unwrap(),
            Outcome::Changed { backup: Some(_) }
        ));
        assert_eq!(std::fs::read_to_string(bak_path(&p)).unwrap(), custom);
        assert_eq!(
            uninstall_opencode(&p).unwrap(),
            Outcome::Changed { backup: None }
        );
        assert_eq!(std::fs::read_to_string(&p).unwrap(), custom);
        assert_eq!(uninstall_opencode(&p).unwrap(), Outcome::Unchanged);

        // Hostiles: symlink y solo lectura rechazados.
        let real = d.path().join("real_oc.js");
        let sym = d.path().join("sym_oc.js");
        std::fs::write(&real, "// user").unwrap();
        std::os::unix::fs::symlink(&real, &sym).unwrap();
        assert!(install_opencode(&sym, HELPER)
            .unwrap_err()
            .contains("enlace simbólico"));
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "// user");

        let ro = d.path().join("ro_oc.js");
        std::fs::write(&ro, "// ro").unwrap();
        std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o444)).unwrap();
        assert!(install_opencode(&ro, HELPER)
            .unwrap_err()
            .contains("solo lectura"));
    }
}
