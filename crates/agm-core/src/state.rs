//! Estado y config de la app (architecture §2): `state.json` (escritura atómica, versión de esquema,
//! tolerante a campos desconocidos) y `config.toml`. Sin dependencias de UI.
//!
//! Directorio: `AGM_STATE_DIR` si está definida (pruebas); si no `%APPDATA%\agm` (Windows) o `~/.config/agm`.
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Versión actual del esquema de `state.json`. Una versión mayor se trata como ilegible (se aparta como `.bad`).
pub const SCHEMA_VERSION: u32 = 2;

/// Pestaña de proyecto (v2): lo necesario para reabrirla y reengancharse a su sesión tmux.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TabState {
    pub project: String,
    pub cwd: String,
    pub origin: String,
    pub session: String,
    pub cmd: String,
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub version: u32,
    pub socket: String,
    /// Pestañas en orden de aparición.
    pub tabs: Vec<TabState>,
    pub active: usize,
    /// Solo v1: se migra a `tabs` al cargar y no se vuelve a escribir.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub term: Option<TermState>,
}

impl Default for State {
    fn default() -> Self {
        State { version: SCHEMA_VERSION, socket: String::new(), tabs: Vec::new(), active: 0, term: None }
    }
}

/// Opciones del usuario (`config.toml`); todo opcional.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Config {
    pub cmd: Option<String>,
    pub cwd: Option<String>,
    pub socket: Option<String>,
    pub session: Option<String>,
    /// Distro de WSL (por defecto `Ubuntu`).
    pub distro: Option<String>,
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
        return Loaded { state: State::default(), existed: false, bad_copy: None };
    };
    match serde_json::from_slice::<State>(&bytes) {
        Ok(s) if s.version <= SCHEMA_VERSION => Loaded { state: migrate(s), existed: true, bad_copy: None },
        _ => {
            let bad = free_bad_path(dir);
            let bad_copy = std::fs::rename(&p, &bad).ok().map(|_| bad);
            Loaded { state: State::default(), existed: false, bad_copy }
        }
    }
}

/// v1 -> v2: el terminal único pasa a ser la primera pestaña (y su socket el global).
pub fn migrate(mut s: State) -> State {
    if s.version < 2 {
        if let Some(t) = s.term.take() {
            if s.tabs.is_empty() && !t.session.is_empty() {
                let project = t.session.rsplit_once('-').map(|x| x.0).filter(|p| !p.is_empty()).unwrap_or(&t.session).to_string();
                let origin = t.cwd.clone();
                s.tabs.push(TabState { project, cwd: t.cwd, origin, session: t.session, cmd: t.cmd });
            }
            if s.socket.is_empty() {
                s.socket = t.socket;
            }
        }
        s.version = SCHEMA_VERSION;
    }
    s.term = None;
    s
}

/// Primer nombre libre para apartar un `state.json` ilegible: `.bad`, `.bad.1`, `.bad.2`… (no se pisa el anterior).
fn free_bad_path(dir: &Path) -> PathBuf {
    let first = dir.join("state.json.bad");
    if !first.exists() {
        return first;
    }
    (1..).map(|i| dir.join(format!("state.json.bad.{i}"))).find(|p| !p.exists()).unwrap()
}

/// Guarda de forma atómica: escribe `state.json.tmp`, sincroniza a disco y renombra sobre `state.json`.
/// Un corte antes del rename deja el `state.json` previo intacto.
pub fn save(dir: &Path, st: &State) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let json = serde_json::to_vec_pretty(st).map_err(std::io::Error::other)?;
    let tmp = dir.join("state.json.tmp");
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(&json)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, state_path(dir))
}

/// Carga `config.toml`; ausente o inválido = valores por defecto (no es fatal).
pub fn load_config(dir: &Path) -> Config {
    std::fs::read_to_string(dir.join("config.toml")).ok().and_then(|s| toml::from_str(&s).ok()).unwrap_or_default()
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

    fn sample() -> State {
        State {
            version: SCHEMA_VERSION,
            socket: "agm".into(),
            tabs: vec![TabState { project: "p".into(), cwd: "/x".into(), origin: "/x".into(), session: "p-0".into(), cmd: "claude".into() }],
            active: 0,
            term: None,
        }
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
        std::fs::write(state_path(&d), r#"{"version":2,"futuro":{"a":1},"tabs":[{"session":"s","extra":true}]}"#).unwrap();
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
        std::fs::write(state_path(&d), format!(r#"{{"version":{},"tabs":[]}}"#, SCHEMA_VERSION + 1)).unwrap();
        let l = load(&d);
        assert_eq!(l.state, State::default());
        assert!(l.bad_copy.is_some() && d.join("state.json.bad").exists());
    }

    #[test]
    fn corte_durante_escritura_conserva_el_previo() {
        let d = tmpdir("cut");
        save(&d, &sample()).unwrap();
        // Simula un corte: .tmp a medias, rename nunca ocurrió.
        std::fs::write(d.join("state.json.tmp"), br#"{"version":2,"tabs":[{"sess"#).unwrap();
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
        assert_eq!((t.project.as_str(), t.session.as_str(), t.cwd.as_str(), t.cmd.as_str()), ("mi-proy", "mi-proy-0", "/mnt/c/x", "claude"));
        // al guardar queda en v2 y sin `term`
        save(&d, &l.state).unwrap();
        let txt = std::fs::read_to_string(state_path(&d)).unwrap();
        assert!(txt.contains("\"version\": 2") && !txt.contains("\"term\""), "{txt}");
        assert_eq!(load(&d).state, l.state);
        // v1 sin term: vacío pero v2
        std::fs::write(state_path(&d), r#"{"version":1,"term":null}"#).unwrap();
        assert_eq!(load(&d).state, State::default());
    }

    #[test]
    fn bad_no_se_sobrescribe() {
        let d = tmpdir("bad2");
        for (i, c) in ["uno", "dos", "tres"].iter().enumerate() {
            std::fs::write(state_path(&d), c).unwrap();
            let l = load(&d);
            let want = if i == 0 { "state.json.bad".to_string() } else { format!("state.json.bad.{i}") };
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
}
