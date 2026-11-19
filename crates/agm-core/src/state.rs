//! Estado y config de la app (architecture §2): `state.json` (escritura atómica, versión de esquema,
//! tolerante a campos desconocidos) y `config.toml`. Sin dependencias de UI.
//!
//! Directorio: `AGM_STATE_DIR` si está definida (pruebas); si no `%APPDATA%\agm` (Windows) o `~/.config/agm`.
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Versión actual del esquema de `state.json`. Una versión mayor se trata como ilegible (se aparta como `.bad`).
pub const SCHEMA_VERSION: u32 = 1;

/// Terminal (1 proyecto, 1 terminal en esta etapa): lo necesario para reengancharse a su sesión tmux.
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
    pub term: Option<TermState>,
}

impl Default for State {
    fn default() -> Self {
        State { version: SCHEMA_VERSION, term: None }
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
    pub bad_copy: Option<PathBuf>,
}

/// Carga `state.json`. Nunca falla ni entra en pánico: ausente = vacío; corrupto o de versión futura =
/// vacío y el original se renombra a `state.json.bad` (el siguiente guardado crea uno válido).
pub fn load(dir: &Path) -> Loaded {
    let p = state_path(dir);
    let Ok(bytes) = std::fs::read(&p) else {
        return Loaded { state: State::default(), bad_copy: None };
    };
    match serde_json::from_slice::<State>(&bytes) {
        Ok(s) if s.version <= SCHEMA_VERSION => Loaded { state: s, bad_copy: None },
        _ => {
            let bad = dir.join("state.json.bad");
            let _ = std::fs::remove_file(&bad);
            let bad_copy = std::fs::rename(&p, &bad).ok().map(|_| bad);
            Loaded { state: State::default(), bad_copy }
        }
    }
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
            term: Some(TermState { socket: "agm".into(), session: "p-0".into(), cwd: "/x".into(), cmd: "claude".into() }),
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
        std::fs::write(state_path(&d), r#"{"version":1,"futuro":{"a":1},"term":{"session":"s","extra":true}}"#).unwrap();
        let l = load(&d);
        assert_eq!(l.state.term.unwrap().session, "s");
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
        std::fs::write(state_path(&d), format!(r#"{{"version":{},"term":null}}"#, SCHEMA_VERSION + 1)).unwrap();
        let l = load(&d);
        assert_eq!(l.state, State::default());
        assert!(l.bad_copy.is_some() && d.join("state.json.bad").exists());
    }

    #[test]
    fn corte_durante_escritura_conserva_el_previo() {
        let d = tmpdir("cut");
        save(&d, &sample()).unwrap();
        // Simula un corte: .tmp a medias, rename nunca ocurrió.
        std::fs::write(d.join("state.json.tmp"), br#"{"version":1,"term":{"sess"#).unwrap();
        let l = load(&d);
        assert_eq!(l.state, sample());
        // y un guardado posterior se recupera del .tmp huérfano
        let mut s2 = sample();
        s2.term.as_mut().unwrap().session = "otra".into();
        save(&d, &s2).unwrap();
        assert_eq!(load(&d).state, s2);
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
