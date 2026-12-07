//! Tareas por proyecto (story 161, architecture §18.2, FR-110, S335). Núcleo sin UI y sin ejecutar nada.
//!
//! `.agcia/tasks.toml` = `[[task]] name, command, dir?, key?`. [`parse`] valida cada entrada por separado: una inválida se
//! descarta con motivo ([`Issue`]) sin afectar a las demás; un TOML ilegible da 0 tareas y un aviso (AC4).
//!
//! **Qué llega al terminal y cómo (seguridad).** Solo [`run_bytes`]: `text_bytes(command)` + `\r`. El `command` ya se
//! validó (una línea, sin controles C0/DEL/C1, sin formato bidi/ancho cero, ≤ 500 caracteres) y `text_bytes` vuelve a
//! filtrar controles; con bracketed paste va entre `ESC[200~`…`ESC[201~` y el `\r` final va FUERA del pegado, así que
//! solo ejecuta esa línea. El `name` es una etiqueta de UI: jamás entra en los bytes ni en ninguna línea de shell. `dir`
//! (relativo, sin `..`) NO se concatena a un comando: la UI lo usa como directorio de trabajo con [`work_dir`]. Las
//! sugerencias se construyen con nombres validados (`[A-Za-z0-9:_.-]`) y nunca se ejecutan.
//!
//! **Confianza.** `tasks-trust.json` (en la carpeta de estado, patrón de `LibraryStore`): por proyecto, el sha256 del
//! `tasks.toml` y las tareas confirmadas con ese sha. Si el archivo cambia, la confianza anterior deja de valer.
use crate::diag::LockOk;
use crate::settings::project_key;
use crate::shortcuts::{check_dynamic, KeyChord};
use crate::state::{free_bad_path_for, write_atomic};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// Ruta del archivo de tareas relativa a la raíz del proyecto.
pub const TASKS_PATH: &str = ".agcia/tasks.toml";
pub const MAX_NAME: usize = 60;
pub const MAX_COMMAND: usize = 500;
pub const MAX_DIR: usize = 200;
pub const MAX_TASKS: usize = 100;
/// `tasks.toml` más grande que esto no se parsea (aviso, 0 tareas).
pub const MAX_FILE: usize = 64 * 1024;
/// Tope de archivos de origen (package.json, Makefile, Cargo.toml) que se interpretan para sugerir.
pub const MAX_SOURCE: usize = 256 * 1024;
pub const MAX_SUGGESTIONS: usize = 50;
pub const TRUST_VERSION: u32 = 1;
pub const TRUST_FILE: &str = "tasks-trust.json";
pub const MAX_TRUST_FILE: u64 = 1024 * 1024;
const MAX_TRUST_PROJECTS: usize = 500;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    pub name: String,
    pub command: String,
    /// Directorio relativo a la raíz (validado), si lo hay.
    pub dir: Option<String>,
    /// Atajo ya validado.
    pub key: Option<KeyChord>,
}

/// Entrada rechazada (o atajo descartado) y su motivo, en español.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    /// Posición (desde 1) del `[[task]]` en el archivo.
    pub index: usize,
    pub name: Option<String>,
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parsed {
    pub tasks: Vec<Task>,
    pub issues: Vec<Issue>,
    /// Aviso global (TOML inválido, archivo demasiado grande…); con aviso no hay tareas.
    pub warning: Option<String>,
    /// sha256 (hex minúscula) de los bytes leídos: la clave de confianza.
    pub sha256: String,
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Caracteres de control o de formato que pueden ocultar o alterar lo que se ve o se ejecuta (C0, DEL, C1, bidi,
/// ancho cero, separadores de línea/párrafo, BOM).
fn hostile(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
}

pub fn valid_name(n: &str) -> bool {
    let c = n.chars().count();
    (1..=MAX_NAME).contains(&c) && !n.trim().is_empty() && !n.chars().any(hostile)
}

/// Una sola línea sin ningún control (tampoco Tab: en un shell interactivo dispara el autocompletado).
pub fn valid_command(c: &str) -> bool {
    !c.trim().is_empty() && c.chars().count() <= MAX_COMMAND && !c.chars().any(hostile)
}

/// Relativo a la raíz: sin `/` ni `\` iniciales ni en medio (solo `/`), sin unidad `X:`, sin componentes `..`.
pub fn valid_dir(d: &str) -> bool {
    if d.trim().is_empty() || d.chars().count() > MAX_DIR || d.chars().any(hostile) {
        return false;
    }
    if d.starts_with('/') || d.contains('\\') || d.contains(':') {
        return false;
    }
    !d.split('/').any(|p| p == "..")
}

/// Directorio de trabajo de la tarea: la raíz o `raiz/dir` (separador `/`). Es una ruta, nunca una línea de shell.
pub fn work_dir(root: &str, task: &Task) -> String {
    let r = root.trim_end_matches(['/', '\\']);
    let sub = task
        .dir
        .as_deref()
        .map(|d| d.trim_end_matches('/'))
        .filter(|d| *d != "." && !d.is_empty());
    if r.len() == 2 && r.as_bytes()[0].is_ascii_alphabetic() && r.as_bytes()[1] == b':' {
        return match sub {
            Some(d) => format!("{r}/{d}"),
            None => format!("{r}/"),
        };
    }
    let base = if r.is_empty() && !root.is_empty() {
        "/"
    } else {
        r
    };
    match sub {
        Some(d) if base.is_empty() => d.to_string(),
        Some(d) if base == "/" => format!("/{d}"),
        Some(d) => format!("{base}/{d}"),
        None => base.to_string(),
    }
}

/// Bytes a escribir en la PTY para lanzar la tarea: el comando (sin controles) + `\r`. Sin interpolar el nombre.
pub fn run_bytes(task: &Task, bracketed: bool) -> Vec<u8> {
    let mut v = crate::termpaste::text_bytes(&task.command, bracketed);
    v.push(b'\r');
    v
}

/// Interpreta `tasks.toml`. `taken` = chords dinámicos ya usados por otros elementos (otras tareas, etc.).
pub fn parse(bytes: &[u8], taken: &[KeyChord]) -> Parsed {
    let mut out = Parsed {
        sha256: sha256_hex(bytes),
        ..Default::default()
    };
    if bytes.len() > MAX_FILE {
        out.warning = Some(format!(
            "tasks.toml supera {} KiB: se ignora",
            MAX_FILE / 1024
        ));
        return out;
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        out.warning = Some("tasks.toml no es UTF-8: se ignora".into());
        return out;
    };
    let doc: toml::Table = match text.parse() {
        Ok(d) => d,
        Err(_) => {
            out.warning = Some("tasks.toml no es un TOML válido: sin tareas".into());
            return out;
        }
    };
    let Some(list) = doc.get("task") else {
        return out;
    };
    let Some(list) = list.as_array() else {
        out.warning = Some("tasks.toml: «task» debe ser una lista [[task]]".into());
        return out;
    };
    let mut keys: Vec<KeyChord> = taken.to_vec();
    for (i, e) in list.iter().enumerate() {
        let index = i + 1;
        let get = |k: &str| e.get(k).and_then(|v| v.as_str());
        let name = get("name").map(str::to_string);
        let mut bad = |reason: &str| {
            out.issues.push(Issue {
                index,
                name: name.clone(),
                reason: reason.into(),
            })
        };
        if out.tasks.len() >= MAX_TASKS {
            bad(&format!("se admiten como máximo {MAX_TASKS} tareas"));
            continue;
        }
        let Some(n) = get("name")
            .map(|s| s.trim_matches(' '))
            .filter(|n| valid_name(n))
        else {
            bad("nombre vacío, de más de 60 caracteres o con caracteres de control");
            continue;
        };
        if out.tasks.iter().any(|t| t.name == n) {
            bad("nombre repetido");
            continue;
        }
        let Some(cmd) = get("command")
            .map(|s| s.trim_matches(' '))
            .filter(|c| valid_command(c))
        else {
            bad("comando vacío, de más de 500 caracteres, de varias líneas o con caracteres de control");
            continue;
        };
        let dir = match e.get("dir") {
            None => None,
            Some(v) => match v
                .as_str()
                .map(|s| s.trim_matches(' '))
                .filter(|d| valid_dir(d))
            {
                Some(d) => Some(d.to_string()),
                None => {
                    bad("directorio inválido: debe ser relativo a la raíz y sin «..»");
                    continue;
                }
            },
        };
        let mut key = None;
        let mut key_issue = None;
        if let Some(v) = e.get("key") {
            match v.as_str().map(KeyChord::parse) {
                Some(Ok(ch)) => match check_dynamic(&ch, &keys) {
                    Ok(()) => {
                        keys.push(ch.clone());
                        key = Some(ch);
                    }
                    Err(r) => key_issue = Some(r.message(&ch)),
                },
                Some(Err(m)) => key_issue = Some(format!("atajo no válido: {m}")),
                None => key_issue = Some("atajo no válido: debe ser texto".into()),
            }
        }
        if let Some(r) = key_issue {
            // La tarea sigue disponible desde la paleta; solo se descarta su atajo.
            out.issues.push(Issue {
                index,
                name: Some(n.to_string()),
                reason: format!("atajo descartado: {r}"),
            });
        }
        out.tasks.push(Task {
            name: n.to_string(),
            command: cmd.to_string(),
            dir,
            key,
        });
    }
    out
}

// --- Sugerencias (S335): solo datos -------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    PackageJson,
    Makefile,
    Cargo,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub origin: Origin,
    pub name: String,
    pub command: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pm {
    Npm,
    Pnpm,
    Yarn,
}

/// Gestor de paquetes por el lockfile presente en la raíz (`pnpm-lock.yaml`, `yarn.lock`); por defecto `npm`.
pub fn detect_pm(root_files: &[&str]) -> Pm {
    if root_files.contains(&"pnpm-lock.yaml") {
        Pm::Pnpm
    } else if root_files.contains(&"yarn.lock") {
        Pm::Yarn
    } else {
        Pm::Npm
    }
}

/// Identificador seguro para ir tal cual en una línea de shell sin comillas.
fn safe_ident(s: &str) -> bool {
    (1..=MAX_NAME).contains(&s.len())
        && !s.starts_with(['-', '.'])
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '_' | '.' | '-'))
}

/// Scripts de `package.json` (solo sus NOMBRES; el contenido no se lee ni se ejecuta).
pub fn suggest_package_json(json: &str, pm: Pm) -> Vec<Suggestion> {
    if json.len() > MAX_SOURCE {
        return vec![];
    }
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return vec![];
    };
    let Some(s) = v.get("scripts").and_then(|s| s.as_object()) else {
        return vec![];
    };
    let run = match pm {
        Pm::Npm => "npm run",
        Pm::Pnpm => "pnpm run",
        Pm::Yarn => "yarn run",
    };
    s.keys()
        .filter(|k| safe_ident(k))
        .take(MAX_SUGGESTIONS)
        .map(|k| Suggestion {
            origin: Origin::PackageJson,
            name: k.clone(),
            command: format!("{run} {k}"),
        })
        .collect()
}

/// Objetivos explícitos de un Makefile (`nombre:`), sin especiales (`.PHONY`), patrones (`%`) ni asignaciones.
pub fn suggest_makefile(text: &str) -> Vec<Suggestion> {
    if text.len() > MAX_SOURCE {
        return vec![];
    }
    let mut seen = BTreeSet::new();
    let mut out = vec![];
    for line in text.lines() {
        if line.starts_with(['\t', ' ', '#']) {
            continue;
        }
        let Some((head, rest)) = line.split_once(':') else {
            continue;
        };
        if rest.starts_with('=') || head.contains(['=', '%', '$']) {
            continue;
        }
        for t in head.split_whitespace() {
            if safe_ident(t) && seen.insert(t.to_string()) && out.len() < MAX_SUGGESTIONS {
                out.push(Suggestion {
                    origin: Origin::Makefile,
                    name: t.to_string(),
                    command: format!("make {t}"),
                });
            }
        }
    }
    out
}

/// `cargo build/test/run` fijos si `Cargo.toml` es válido y tiene `[package]` (con `run`) o `[workspace]` (sin `run`).
pub fn suggest_cargo(toml_text: &str) -> Vec<Suggestion> {
    if toml_text.len() > MAX_SOURCE {
        return vec![];
    }
    let Ok(t) = toml_text.parse::<toml::Table>() else {
        return vec![];
    };
    let package = t.get("package").is_some_and(toml::Value::is_table);
    if !package && !t.get("workspace").is_some_and(toml::Value::is_table) {
        return vec![];
    }
    let mut v = vec!["build", "test"];
    if package {
        v.push("run");
    }
    v.into_iter()
        .map(|c| Suggestion {
            origin: Origin::Cargo,
            name: format!("cargo {c}"),
            command: format!("cargo {c}"),
        })
        .collect()
}

/// Contenidos ya leídos de la raíz (la lectura la hace quien llama: helper o disco). Nada se ejecuta.
#[derive(Default, Debug)]
pub struct Sources<'a> {
    pub package_json: Option<&'a str>,
    pub makefile: Option<&'a str>,
    pub cargo_toml: Option<&'a str>,
    /// Nombres de archivo de la raíz, para detectar el lockfile.
    pub root_files: &'a [&'a str],
}

pub fn suggest(s: &Sources) -> Vec<Suggestion> {
    let pm = detect_pm(s.root_files);
    let mut v = vec![];
    if let Some(p) = s.package_json {
        v.extend(suggest_package_json(p, pm));
    }
    if let Some(m) = s.makefile {
        v.extend(suggest_makefile(m));
    }
    if let Some(c) = s.cargo_toml {
        v.extend(suggest_cargo(c));
    }
    v.retain(|x| valid_command(&x.command));
    v
}

// --- Confianza ---------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustEntry {
    /// `project_key` de la raíz.
    pub project: String,
    pub sha256: String,
    pub tasks: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrustBook {
    pub entries: Vec<TrustEntry>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum TrustParsed {
    Ok(TrustBook),
    Newer,
    Bad,
}

#[derive(Serialize)]
struct TrustOut<'a> {
    version: u32,
    entries: &'a [TrustEntry],
}

impl TrustBook {
    pub fn parse(bytes: &[u8]) -> TrustParsed {
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(bytes) else {
            return TrustParsed::Bad;
        };
        match v.get("version").and_then(|x| x.as_u64()) {
            Some(n) if n > TRUST_VERSION as u64 => return TrustParsed::Newer,
            Some(_) => {}
            None => return TrustParsed::Bad,
        }
        let mut b = TrustBook::default();
        for e in v
            .get("entries")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default()
        {
            let Ok(mut e) = serde_json::from_value::<TrustEntry>(e) else {
                continue;
            };
            let sha_ok = e.sha256.len() == 64 && e.sha256.chars().all(|c| c.is_ascii_hexdigit());
            if !sha_ok || e.project.is_empty() || b.entries.len() >= MAX_TRUST_PROJECTS {
                continue;
            }
            e.sha256 = e.sha256.to_ascii_lowercase();
            e.tasks.retain(|t| valid_name(t));
            if b.entries.iter().all(|x| x.project != e.project) {
                b.entries.push(e);
            }
        }
        TrustParsed::Ok(b)
    }

    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(&TrustOut {
            version: TRUST_VERSION,
            entries: &self.entries,
        })
        .unwrap_or_default()
    }

    /// ¿Se confirmó esta tarea con exactamente este contenido de `tasks.toml`?
    pub fn is_trusted(&self, project: &str, sha256: &str, task: &str) -> bool {
        let k = project_key(project);
        self.entries
            .iter()
            .any(|e| e.project == k && e.sha256 == sha256 && e.tasks.contains(task))
    }

    /// Confirma `task` para ese sha. Si el proyecto tenía otro sha, su confianza anterior se descarta.
    pub fn trust(&mut self, project: &str, sha256: &str, task: &str) {
        let k = project_key(project);
        match self.entries.iter_mut().find(|e| e.project == k) {
            Some(e) if e.sha256 == sha256 => {
                e.tasks.insert(task.to_string());
            }
            Some(e) => {
                e.sha256 = sha256.to_string();
                e.tasks = BTreeSet::from([task.to_string()]);
            }
            None => {
                if self.entries.len() >= MAX_TRUST_PROJECTS {
                    self.entries.remove(0);
                }
                self.entries.push(TrustEntry {
                    project: k,
                    sha256: sha256.to_string(),
                    tasks: BTreeSet::from([task.to_string()]),
                });
            }
        }
    }

    /// Olvida toda la confianza de un proyecto.
    pub fn revoke(&mut self, project: &str) -> bool {
        let k = project_key(project);
        let n = self.entries.len();
        self.entries.retain(|e| e.project != k);
        self.entries.len() != n
    }
}

enum Msg {
    Save(Vec<u8>),
    Flush(Sender<()>),
}

/// `TrustBook` persistida (hilo de fondo, escritura atómica, orden de escrituras fijado bajo el cerrojo).
pub struct TrustStore {
    dir: PathBuf,
    book: Mutex<TrustBook>,
    read_only: bool,
    warning: Option<String>,
    tx: OnceLock<Sender<Msg>>,
}

impl TrustStore {
    /// Nunca falla. Ilegible o > 1 MiB ⇒ vacío y el original a `.bad`; versión mayor ⇒ vacío, solo lectura, intacto.
    pub fn open(dir: &Path) -> TrustStore {
        let p = dir.join(TRUST_FILE);
        let mut warning = None;
        let read = match std::fs::metadata(&p) {
            Ok(m) if m.len() > MAX_TRUST_FILE => Ok(None),
            _ => std::fs::read(&p).map(Some),
        };
        let to_bad = |w: &mut Option<String>, why: &str| {
            let bad = free_bad_path_for(dir, TRUST_FILE);
            let _ = std::fs::rename(&p, &bad);
            *w = Some(format!("{TRUST_FILE} {why}: copia en {}", bad.display()));
        };
        let (book, read_only) = match read {
            Err(_) => (TrustBook::default(), false),
            Ok(None) => {
                to_bad(&mut warning, "demasiado grande");
                (TrustBook::default(), false)
            }
            Ok(Some(b)) => match TrustBook::parse(&b) {
                TrustParsed::Ok(b) => (b, false),
                TrustParsed::Newer => {
                    warning = Some(format!(
                        "{TRUST_FILE} es de una versión más nueva: solo lectura"
                    ));
                    (TrustBook::default(), true)
                }
                TrustParsed::Bad => {
                    to_bad(&mut warning, "ilegible");
                    (TrustBook::default(), false)
                }
            },
        };
        TrustStore {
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

    pub fn is_trusted(&self, project: &str, sha256: &str, task: &str) -> bool {
        self.book.lock_ok().is_trusted(project, sha256, task)
    }

    /// Confirma una tarea. En solo lectura devuelve `false` y no guarda nada: la UI debe volver a pedir confirmación.
    pub fn trust(&self, project: &str, sha256: &str, task: &str) -> bool {
        self.mutate(|b| b.trust(project, sha256, task))
    }

    pub fn revoke(&self, project: &str) -> bool {
        self.mutate(|b| {
            b.revoke(project);
        })
    }

    fn mutate(&self, f: impl FnOnce(&mut TrustBook)) -> bool {
        if self.read_only {
            return false;
        }
        let mut b = self.book.lock_ok();
        f(&mut b);
        // Con el cerrojo tomado: el orden de la cola es el de las mutaciones.
        self.save(b.to_json());
        true
    }

    fn save(&self, bytes: Vec<u8>) {
        let tx = self.tx.get_or_init(|| {
            let (tx, rx) = channel::<Msg>();
            let dir = self.dir.clone();
            let _ = std::thread::Builder::new()
                .name("agm-tasks-trust".into())
                .spawn(move || {
                    while let Ok(first) = rx.recv() {
                        let mut latest = None;
                        let mut acks: Vec<Sender<()>> = vec![];
                        let mut handle = |m: Msg| match m {
                            Msg::Save(b) => latest = Some(b),
                            Msg::Flush(a) => acks.push(a),
                        };
                        handle(first);
                        while let Ok(m) = rx.try_recv() {
                            handle(m);
                        }
                        if let Some(b) = latest {
                            let _ = write_atomic(&dir, TRUST_FILE, &b);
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

    pub fn flush(&self) {
        if let Some(tx) = self.tx.get() {
            let (a, r) = channel();
            if tx.send(Msg::Flush(a)).is_ok() {
                let _ = r.recv_timeout(Duration::from_secs(5));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("agm-tasks-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn p(s: &str) -> Parsed {
        parse(s.as_bytes(), &[])
    }

    #[test]
    fn valido_parsea_campos() {
        let r = p(r#"
[[task]]
name = "build"
command = "cargo build"
dir = "crates/x"
key = "Ctrl+Shift+F5"
[[task]]
name = "t"
command = "pnpm test"
"#);
        assert!(r.warning.is_none() && r.issues.is_empty());
        assert_eq!(r.tasks.len(), 2);
        assert_eq!(r.tasks[0].dir.as_deref(), Some("crates/x"));
        assert_eq!(r.tasks[0].key, KeyChord::parse("Ctrl+Shift+F5").ok());
        assert_eq!(r.tasks[1].key, None);
        assert_eq!(r.sha256.len(), 64);
    }

    #[test]
    fn toml_invalido_cero_tareas_con_aviso() {
        let r = p("[[task\nname=");
        assert!(r.tasks.is_empty() && r.warning.is_some());
        let r = parse(&[0xff, 0xfe], &[]);
        assert!(r.tasks.is_empty() && r.warning.is_some());
        let r = parse(&vec![b'#'; MAX_FILE + 1], &[]);
        assert!(r.tasks.is_empty() && r.warning.is_some());
        assert!(p("").tasks.is_empty());
        assert!(p("task = 3").warning.is_some());
    }

    #[test]
    fn nombre_hostil_no_interpola_y_multilinea_se_rechaza() {
        let r = p(r#"
[[task]]
name = "a; rm -rf ~"
command = "echo hola"
[[task]]
name = "m"
command = "echo uno\necho dos"
"#);
        assert_eq!(r.tasks.len(), 1);
        assert_eq!(r.issues.len(), 1);
        assert_eq!(r.issues[0].index, 2);
        let b = run_bytes(&r.tasks[0], false);
        assert_eq!(b, b"echo hola\r");
        assert!(!String::from_utf8_lossy(&run_bytes(&r.tasks[0], true)).contains("rm -rf"));
    }

    #[test]
    fn controles_y_formato_rechazados() {
        for c in [
            "echo \\u001b[201~ ls",
            "a\\rb",
            "a\\tb",
            "a\\u007fb",
            "a\\u0085b",
            "a\\u0000b",
            "a\\u202eb",
            "a\\u200bb",
            "   ",
        ] {
            let r = p(&format!("[[task]]\nname='x'\ncommand=\"{c}\"\n"));
            assert!(r.tasks.is_empty(), "{c:?}");
        }
        let largo = "a".repeat(501);
        assert!(p(&format!("[[task]]\nname='x'\ncommand='{largo}'\n"))
            .tasks
            .is_empty());
        let ok = "a".repeat(500);
        assert_eq!(
            p(&format!("[[task]]\nname='x'\ncommand='{ok}'\n"))
                .tasks
                .len(),
            1
        );
    }

    #[test]
    fn run_bytes_bracketed_cierra_antes_del_intro() {
        let t = p("[[task]]\nname='x'\ncommand='ls -l'\n").tasks.remove(0);
        assert_eq!(run_bytes(&t, true), b"\x1b[200~ls -l\x1b[201~\r");
        assert_eq!(run_bytes(&t, false), b"ls -l\r");
    }

    #[test]
    fn nombres_unicos_y_longitud() {
        let r = p("[[task]]\nname='a'\ncommand='x'\n[[task]]\nname='a'\ncommand='y'\n[[task]]\nname=''\ncommand='z'\n");
        assert_eq!(r.tasks.len(), 1);
        assert_eq!(r.issues.len(), 2);
        let n = "n".repeat(61);
        assert!(p(&format!("[[task]]\nname='{n}'\ncommand='x'\n"))
            .tasks
            .is_empty());
        assert!(p("[[task]]\ncommand='x'\n").tasks.is_empty());
        assert!(p("[[task]]\nname='x'\n").tasks.is_empty());
        assert!(p("[[task]]\nname=3\ncommand='x'\n").tasks.is_empty());
    }

    #[test]
    fn dir_relativo_sin_escape() {
        for d in [
            "..", "../x", "a/../b", "/etc", "C:/x", "a\\\\b", "", "a\\u0000",
        ] {
            let r = p(&format!("[[task]]\nname='x'\ncommand='c'\ndir=\"{d}\"\n"));
            assert!(r.tasks.is_empty(), "{d:?}");
        }
        let t = p("[[task]]\nname='x'\ncommand='c'\ndir='sub/dir'\n")
            .tasks
            .remove(0);
        assert_eq!(work_dir("/home/a/", &t), "/home/a/sub/dir");
        let t = p("[[task]]\nname='x'\ncommand='c'\n").tasks.remove(0);
        assert_eq!(work_dir("/home/a", &t), "/home/a");
    }

    #[test]
    fn atajos_rechazados_con_motivo_y_tarea_se_conserva() {
        let r = p(r#"
[[task]]
name = "a"
command = "x"
key = "Ctrl+Alt+1"
[[task]]
name = "b"
command = "x"
key = "Ctrl+Shift+F5"
[[task]]
name = "c"
command = "x"
key = "Ctrl+Shift+F5"
[[task]]
name = "d"
command = "x"
key = "Ctrl+Shift+P"
[[task]]
name = "e"
command = "x"
key = "nada raro"
"#);
        assert_eq!(r.tasks.len(), 5);
        let keys: Vec<bool> = r.tasks.iter().map(|t| t.key.is_some()).collect();
        assert_eq!(keys, [false, true, false, false, false]);
        assert_eq!(r.issues.len(), 4);
        assert!(r.issues.iter().all(|i| i.reason.starts_with("atajo")));
        assert!(r.issues[0].reason.contains("AltGr"));
        // chords ya tomados fuera del archivo
        let t = vec![KeyChord::parse("Ctrl+Shift+F6").unwrap()];
        let r = parse(
            b"[[task]]\nname='a'\ncommand='x'\nkey='Ctrl+Shift+F6'\n",
            &t,
        );
        assert!(r.tasks[0].key.is_none() && r.issues.len() == 1);
    }

    #[test]
    fn tope_de_tareas() {
        let mut s = String::new();
        for i in 0..MAX_TASKS + 5 {
            s += &format!("[[task]]\nname='t{i}'\ncommand='x'\n");
        }
        let r = p(&s);
        assert_eq!(r.tasks.len(), MAX_TASKS);
        assert_eq!(r.issues.len(), 5);
    }

    #[test]
    fn sugerencias_sin_ejecutar() {
        let pj = r#"{"scripts":{"dev":"vite","build:prod":"x","bad name":"x","--evil":"x","a;b":"x","$(x)":"y"}}"#;
        let v = suggest_package_json(pj, Pm::Pnpm);
        let n: Vec<&str> = v.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(n.len(), 2);
        assert!(n.contains(&"dev") && n.contains(&"build:prod"));
        assert!(v.iter().all(|s| s.command.starts_with("pnpm run ")));
        assert!(suggest_package_json("no json", Pm::Npm).is_empty());
        assert!(suggest_package_json("{}", Pm::Npm).is_empty());
        let mk =
            ".PHONY: all\nCC := gcc\nall: a.o\n\tgcc\n%.o: %.c\n\tcc\ntest lint:\n# x: y\nX = a:b\n";
        let v = suggest_makefile(mk);
        let n: Vec<&str> = v.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(n, ["all", "test", "lint"]);
        assert_eq!(v[0].command, "make all");
        let c = suggest_cargo("[package]\nname='x'\n");
        assert_eq!(c.len(), 3);
        let c = suggest_cargo("[workspace]\nmembers=[]\n");
        assert_eq!(c.len(), 2);
        assert!(suggest_cargo("[x]\n").is_empty() && suggest_cargo("]]").is_empty());
        let s = suggest(&Sources {
            package_json: Some(pj),
            makefile: Some(mk),
            cargo_toml: Some("[package]\n"),
            root_files: &["yarn.lock"],
        });
        assert!(s.iter().any(|x| x.command == "yarn run dev"));
        assert_eq!(s.len(), 2 + 3 + 3);
        assert_eq!(detect_pm(&["pnpm-lock.yaml", "yarn.lock"]), Pm::Pnpm);
        assert_eq!(detect_pm(&[]), Pm::Npm);
    }

    #[test]
    fn confianza_por_sha_y_tarea() {
        let mut b = TrustBook::default();
        let sha = sha256_hex(b"uno");
        assert!(!b.is_trusted("/p", &sha, "a"));
        b.trust("/p", &sha, "a");
        assert!(b.is_trusted("/p", &sha, "a"));
        assert!(!b.is_trusted("/p", &sha, "b"));
        assert!(!b.is_trusted("/q", &sha, "a"));
        b.trust("/p", &sha, "b");
        assert!(b.is_trusted("/p", &sha, "a") && b.is_trusted("/p", &sha, "b"));
        // el archivo cambia: nada sigue confiado
        let sha2 = sha256_hex(b"dos");
        assert!(!b.is_trusted("/p", &sha2, "a"));
        b.trust("/p", &sha2, "b");
        assert!(!b.is_trusted("/p", &sha, "a") && b.is_trusted("/p", &sha2, "b"));
        assert!(!b.is_trusted("/p", &sha2, "a"));
        assert!(b.revoke("/p") && !b.revoke("/p"));
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn confianza_clave_de_proyecto_canonica() {
        let mut b = TrustBook::default();
        let sha = sha256_hex(b"x");
        b.trust("//wsl.localhost/Ubuntu/home/a", &sha, "t");
        assert!(b.is_trusted("/home/a", &sha, "t"));
    }

    #[test]
    fn store_persiste_y_recarga() {
        let d = tmp("persist");
        let sha = sha256_hex(b"x");
        {
            let s = TrustStore::open(&d);
            assert!(s.trust("/p", &sha, "a"));
            assert!(s.trust("/p", &sha, "b"));
            s.flush();
        }
        let s = TrustStore::open(&d);
        assert!(s.warning().is_none());
        assert!(s.is_trusted("/p", &sha, "a") && s.is_trusted("/p", &sha, "b"));
        assert!(s.revoke("/p"));
        s.flush();
        assert!(!TrustStore::open(&d).is_trusted("/p", &sha, "a"));
        assert!(!d.join("tasks-trust.json.tmp").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn store_ilegible_a_bad_y_vacio() {
        let d = tmp("bad");
        std::fs::write(d.join(TRUST_FILE), b"{no json").unwrap();
        let s = TrustStore::open(&d);
        assert!(s.warning().is_some() && !s.read_only());
        assert!(!d.join(TRUST_FILE).exists());
        assert!(d.join("tasks-trust.json.bad").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn store_demasiado_grande_a_bad_sin_parsear() {
        let d = tmp("big");
        let f = std::fs::File::create(d.join(TRUST_FILE)).unwrap();
        f.set_len(MAX_TRUST_FILE + 1).unwrap();
        let s = TrustStore::open(&d);
        assert!(s.warning().is_some());
        assert!(d.join("tasks-trust.json.bad").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn store_version_mayor_solo_lectura_sin_escribir() {
        let d = tmp("newer");
        let orig = br#"{"version":99,"entries":[]}"#;
        std::fs::write(d.join(TRUST_FILE), orig).unwrap();
        let s = TrustStore::open(&d);
        assert!(s.read_only() && s.warning().is_some());
        assert!(!s.trust("/p", &sha256_hex(b"x"), "a"));
        s.flush();
        assert_eq!(std::fs::read(d.join(TRUST_FILE)).unwrap(), orig);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn parse_confianza_descarta_entradas_malas() {
        let ok = sha256_hex(b"x");
        let j = format!(
            r#"{{"version":1,"entries":[
            {{"project":"/a","sha256":"{ok}","tasks":["t","bad\u0000"]}},
            {{"project":"/a","sha256":"{ok}","tasks":["dup"]}},
            {{"project":"/b","sha256":"zz","tasks":[]}},
            {{"project":"","sha256":"{ok}","tasks":[]}}]}}"#
        );
        let TrustParsed::Ok(b) = TrustBook::parse(j.as_bytes()) else {
            panic!()
        };
        assert_eq!(b.entries.len(), 1);
        assert_eq!(b.entries[0].tasks.len(), 1);
        assert_eq!(TrustBook::parse(b"[]"), TrustParsed::Bad);
        assert_eq!(TrustBook::parse(br#"{"entries":[]}"#), TrustParsed::Bad);
    }

    #[test]
    fn escrituras_seguidas_quedan_ordenadas() {
        let d = tmp("order");
        let sha = sha256_hex(b"x");
        let s = TrustStore::open(&d);
        for i in 0..30 {
            s.trust("/p", &sha, &format!("t{i:02}"));
        }
        s.flush();
        let r = TrustStore::open(&d);
        assert!(r.is_trusted("/p", &sha, "t29") && r.is_trusted("/p", &sha, "t00"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn qa161_controles_en_extremos_y_work_dir_raices() {
        for raw in [
            "[[task]]\nname='x'\ncommand=\"ls\\n\"\n",
            "[[task]]\nname='x'\ncommand=\"\\tls\"\n",
            "[[task]]\nname=\"x\\n\"\ncommand='ls'\n",
            "[[task]]\nname='x'\ncommand='ls'\ndir=\"sub\\n\"\n",
        ] {
            let r = p(raw);
            assert!(r.tasks.is_empty(), "{raw:?}");
            assert_eq!(r.issues.len(), 1);
        }
        assert!(!valid_dir("   "));
        let sin_dir = p("[[task]]\nname='x'\ncommand='ls'\n").tasks.remove(0);
        assert_eq!(work_dir("/", &sin_dir), "/");
        assert_eq!(work_dir("C:/", &sin_dir), "C:/");
        assert_eq!(work_dir("C:\\", &sin_dir), "C:/");
        assert_eq!(work_dir("", &sin_dir), "");
        let con_dir = p("[[task]]\nname='x'\ncommand='ls'\ndir='sub'\n")
            .tasks
            .remove(0);
        assert_eq!(work_dir("/", &con_dir), "/sub");
        assert_eq!(work_dir("C:\\", &con_dir), "C:/sub");
        assert_eq!(work_dir("", &con_dir), "sub");
        let punto = p("[[task]]\nname='x'\ncommand='ls'\ndir='./'\n")
            .tasks
            .remove(0);
        assert_eq!(work_dir("/home/a/", &punto), "/home/a");
    }

    #[test]
    fn qa161_sugerencias_topes_y_entradas_hostiles() {
        let mut scripts = String::from("{\"scripts\":{");
        for i in 0..MAX_SUGGESTIONS + 10 {
            if i > 0 {
                scripts.push(',');
            }
            scripts.push_str(&format!("\"s{i}\":\"rm -rf /\""));
        }
        scripts.push_str("}}");
        assert_eq!(
            suggest_package_json(&scripts, Pm::Npm).len(),
            MAX_SUGGESTIONS
        );
        let grande = format!("{{\"scripts\":{{\"a\":\"{}\"}}}}", "x".repeat(MAX_SOURCE));
        assert!(suggest_package_json(&grande, Pm::Npm).is_empty());
        assert!(suggest_makefile(&"a: b\n".repeat(MAX_SOURCE / 4 + 1)).is_empty());
        assert!(
            suggest_cargo(&format!("[package]\ndesc='{}'\n", "x".repeat(MAX_SOURCE))).is_empty()
        );
        assert!(suggest_cargo("package = true\n").is_empty());

        let mk = "build:: dep\n\t$(evil)\nFOO ?= a:b\nBAR += c:d\n.hidden: x\n`id`: y\n";
        let m = suggest_makefile(mk);
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].name, "build");
        assert_eq!(m[0].command, "make build");
    }

    #[test]
    fn qa161_confianza_sha_mayusculas_y_eviccion() {
        let ok = sha256_hex(b"x");
        let up = ok.to_ascii_uppercase();
        let j = format!(
            r#"{{"version":1,"entries":[{{"project":"/a","sha256":"{up}","tasks":["t"]}}]}}"#
        );
        let TrustParsed::Ok(mut b) = TrustBook::parse(j.as_bytes()) else {
            panic!()
        };
        assert!(b.is_trusted("/a", &ok, "t"));
        for i in 0..MAX_TRUST_PROJECTS + 5 {
            b.trust(&format!("/p{i}"), &ok, "t");
        }
        assert_eq!(b.entries.len(), MAX_TRUST_PROJECTS);
        assert!(!b.is_trusted("/a", &ok, "t"));
    }
}
