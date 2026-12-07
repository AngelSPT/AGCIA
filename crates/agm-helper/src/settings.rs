//! Story 26 (R10): `install-hooks` / `uninstall-hooks` sobre el `settings.json` de Claude.
//! Mezcla idempotente con marca `agm-managed` (en el propio comando, como comentario de shell, para no añadir claves
//! desconocidas a la config de Claude), copia `.agm-bak`, escritura atómica y rechazo claro de ficheros hostiles.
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

fn load(path: &Path, create_ok: bool) -> Result<Loaded, String> {
    let show = path.display();
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if create_ok {
                return Ok(Loaded { root: json!({}), bytes: None });
            }
            return Err(format!("{show} no existe: nada que desinstalar"));
        }
        Err(e) => return Err(format!("{show}: {e}")),
        Ok(m) if m.file_type().is_symlink() => {
            return Err(format!("{show} es un enlace simbólico: no se modifica (apúntalo a un fichero real o usa --settings con la ruta destino)"))
        }
        Ok(m) if !m.is_file() => return Err(format!("{show} no es un fichero regular")),
        Ok(m) if m.permissions().mode() & 0o200 == 0 => return Err(format!("{show} es de solo lectura: no se modifica")),
        Ok(_) => {}
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{show}: {e}"))?;
    let text =
        std::str::from_utf8(&bytes).map_err(|_| format!("{show} no es UTF-8: no se modifica"))?;
    if text.trim().is_empty() {
        return Err(format!(
            "{show} está vacío: no se modifica (bórralo o escribe `{{}}` si quieres que se cree)"
        ));
    }
    let root: Value = serde_json::from_str(text)
        .map_err(|e| format!("{show} no es JSON válido ({e}): no se modifica"))?;
    if !root.is_object() {
        return Err(format!(
            "{show}: la raíz debe ser un objeto JSON: no se modifica"
        ));
    }
    match root.get("hooks") {
        None => {}
        Some(Value::Object(h)) => {
            for ev in EVENTS {
                if h.get(ev).is_some_and(|v| !v.is_array()) {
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

/// Aplica la mezcla en memoria (sin E/S).
fn merged(root: &Value, helper: &str) -> Value {
    let mut root = root.clone();
    let obj = root.as_object_mut().expect("objeto");
    let hooks = obj
        .entry("hooks")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .expect("objeto hooks");
    for ev in EVENTS {
        let arr = hooks
            .entry(ev)
            .or_insert_with(|| Value::Array(vec![]))
            .as_array_mut()
            .expect("lista");
        let ours = json!({"hooks": [{"type": "command", "command": format!("{} hook {ev} {MARK}", shell_quote(helper)), "timeout": TIMEOUT_SECS}]});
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

pub fn install(path: &Path, helper: &str) -> Result<Outcome, String> {
    let l = load(path, true)?;
    let new = merged(&l.root, helper);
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

pub fn uninstall(path: &Path) -> Result<Outcome, String> {
    let l = load(path, false)?;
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
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if create_ok {
                return Ok(Loaded {
                    root: json!({}),
                    bytes: None,
                });
            }
            return Err(format!("{show} no existe: nada que desinstalar"));
        }
        Err(e) => return Err(format!("{show}: {e}")),
        Ok(m) if m.file_type().is_symlink() => {
            return Err(format!("{show} es un enlace simbólico: no se modifica"))
        }
        Ok(m) if !m.is_file() => return Err(format!("{show} no es un fichero regular")),
        Ok(m) if m.permissions().mode() & 0o200 == 0 => {
            return Err(format!("{show} es de solo lectura: no se modifica"))
        }
        Ok(_) => {}
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{show}: {e}"))?;
    let text =
        std::str::from_utf8(&bytes).map_err(|_| format!("{show} no es UTF-8: no se modifica"))?;
    if text.trim().is_empty() {
        return Err(format!("{show} está vacío: no se modifica"));
    }
    let root: Value = serde_json::from_str(text)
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
}
