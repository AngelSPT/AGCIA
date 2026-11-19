//! Modelo proyecto/pestaña (story 08, architecture §2): sin UI ni procesos. Una pestaña = una carpeta de
//! proyecto + su sesión tmux `<proyecto>-<n>` (mismo formato que `tmux/agm-session`). Los terminales son
//! siempre WSL+tmux (S19): una carpeta de Windows `C:\x` se abre con cwd `/mnt/c/x`.
use crate::state::{Config, State, TabState, SCHEMA_VERSION};

/// Nombre de proyecto/sesión por defecto cuando no hay carpeta (cwd vacío = home de WSL): compatible con la story 05/07.
pub const DEFAULT_PROJECT: &str = "agm";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    pub project: String,
    /// Directorio de trabajo en WSL (`/mnt/c/x`, `/home/u/p`); vacío = home por defecto.
    pub cwd: String,
    /// Lo que eligió el usuario (`C:\x` o ruta Linux), para mostrarlo y restaurarlo tal cual.
    pub origin: String,
    pub session: String,
    pub cmd: String,
}

impl Tab {
    pub fn to_state(&self) -> TabState {
        TabState { project: self.project.clone(), cwd: self.cwd.clone(), origin: self.origin.clone(), session: self.session.clone(), cmd: self.cmd.clone() }
    }
    pub fn from_state(t: &TabState) -> Tab {
        Tab { project: t.project.clone(), cwd: t.cwd.clone(), origin: t.origin.clone(), session: t.session.clone(), cmd: t.cmd.clone() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Workspace {
    pub tabs: Vec<Tab>,
    pub active: usize,
}

/// `C:\a\b` / `\\?\C:\a\b` -> `/mnt/c/a/b`; `\\wsl$\Ubuntu\home\u` o `\\wsl.localhost\Ubuntu\home\u` -> `/home/u`.
/// Una ruta Linux (`/…`) se devuelve normalizada; cualquier otra cosa da `None`.
pub fn to_wsl(input: &str) -> Option<String> {
    let s = input.trim().trim_start_matches(r"\\?\").replace('\\', "/");
    let s = if input.trim().starts_with(r"\\?\UNC\") { format!("//{}", s.trim_start_matches("UNC/")) } else { s };
    let lower = s.to_ascii_lowercase();
    for pre in ["//wsl$/", "//wsl.localhost/"] {
        if lower.starts_with(pre) {
            let rest = &s[pre.len()..]; // "<distro>/ruta"
            let path = rest.split_once('/').map(|x| x.1).unwrap_or("");
            return Some(norm_linux(&format!("/{path}")));
        }
    }
    if s.starts_with('/') {
        return Some(norm_linux(&s));
    }
    let (d, rest) = s.split_once(':')?;
    if d.len() != 1 || !d.chars().all(|c| c.is_ascii_alphabetic()) || !(rest.is_empty() || rest.starts_with('/')) {
        return None;
    }
    Some(norm_linux(&format!("/mnt/{}{}", d.to_ascii_lowercase(), rest)))
}

/// `/mnt/c/a/b` -> `C:\a\b`; otra ruta Linux -> `\\wsl.localhost\Ubuntu\…`.
pub fn to_windows(wsl: &str) -> String {
    let p = norm_linux(wsl);
    if let Some(r) = p.strip_prefix("/mnt/") {
        let (d, rest) = r.split_once('/').unwrap_or((r, ""));
        if d.len() == 1 && d.chars().all(|c| c.is_ascii_alphabetic()) {
            return format!("{}:\\{}", d.to_ascii_uppercase(), rest.replace('/', "\\"));
        }
    }
    format!(r"\\wsl.localhost\Ubuntu{}", p.replace('/', "\\"))
}

/// Quita `//`, `.` y la barra final (salvo la raíz).
fn norm_linux(p: &str) -> String {
    let parts: Vec<&str> = p.split('/').filter(|c| !c.is_empty() && *c != ".").collect();
    format!("/{}", parts.join("/"))
}

/// Nombre de proyecto: último componente de la ruta, saneado para tmux (sin `.`/`:`/espacios). Un nombre que
/// empiece por `agf` se prefija con `p_` para no confundirse jamás con las sesiones de agf.
pub fn project_name(cwd: &str) -> String {
    let last = cwd.rsplit('/').find(|c| !c.is_empty()).unwrap_or("");
    let mut n: String = last.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect();
    if n.is_empty() || n.chars().all(|c| c == '_') && last.is_empty() {
        n = DEFAULT_PROJECT.into();
    }
    if n.to_ascii_lowercase().starts_with("agf") {
        n = format!("p_{n}");
    }
    n
}

/// `<proyecto>-<n>`.
pub fn session_name(project: &str, n: u32) -> String {
    format!("{project}-{n}")
}

/// Descompone `<proyecto>-<n>`; `None` si no tiene ese formato o es una sesión de agf (`agf*`).
pub fn parse_session(name: &str) -> Option<(&str, u32)> {
    if name.to_ascii_lowercase().starts_with("agf") {
        return None;
    }
    let (p, n) = name.rsplit_once('-')?;
    (!p.is_empty()).then_some(())?;
    Some((p, n.parse().ok()?))
}

/// De un listado de sesiones (`tmux ls`), las que gestiona agm: formato `<proyecto>-<n>` y no `agf*`.
pub fn managed_sessions<'a>(listed: &[&'a str]) -> Vec<&'a str> {
    listed.iter().copied().filter(|s| parse_session(s).is_some()).collect()
}

impl Workspace {
    /// Abre (o añade) una pestaña para la carpeta `input` (ruta Windows o Linux) y la activa. La sesión es la
    /// primera `<proyecto>-<n>` libre entre las pestañas abiertas: reabrir una carpeta cuya pestaña se cerró
    /// reengancha la sesión que sigue viva en tmux.
    pub fn open_folder(&mut self, input: &str, cmd: &str) -> Result<usize, String> {
        let cwd = to_wsl(input).ok_or_else(|| format!("ruta no válida: {input}"))?;
        let project = project_name(&cwd);
        let n = (0u32..).find(|n| !self.tabs.iter().any(|t| t.session == session_name(&project, *n))).unwrap();
        self.tabs.push(Tab { session: session_name(&project, n), project, cwd, origin: input.trim().to_string(), cmd: cmd.to_string() });
        self.active = self.tabs.len() - 1;
        Ok(self.active)
    }

    /// Cierra la pestaña `i` SIN matar su sesión tmux (devuelve la pestaña para que quien llame decida).
    pub fn close(&mut self, i: usize) -> Option<Tab> {
        if i >= self.tabs.len() {
            return None;
        }
        let t = self.tabs.remove(i);
        if i < self.active || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1).min(self.tabs.len().saturating_sub(1));
        }
        Some(t)
    }

    /// Mueve la pestaña `from` a la posición `to`; la pestaña activa sigue siendo la misma.
    pub fn move_tab(&mut self, from: usize, to: usize) {
        if from >= self.tabs.len() || to >= self.tabs.len() || from == to {
            return;
        }
        let t = self.tabs.remove(from);
        self.tabs.insert(to, t);
        self.active = if self.active == from {
            to
        } else if from < self.active && self.active <= to {
            self.active - 1
        } else if to <= self.active && self.active < from {
            self.active + 1
        } else {
            self.active
        };
    }

    pub fn activate(&mut self, i: usize) {
        if i < self.tabs.len() {
            self.active = i;
        }
    }

    pub fn to_state(&self, socket: &str) -> State {
        State { version: SCHEMA_VERSION, socket: socket.to_string(), tabs: self.tabs.iter().map(Tab::to_state).collect(), active: self.active, term: None }
    }

    pub fn from_state(s: &State) -> Workspace {
        let tabs: Vec<Tab> = s.tabs.iter().map(Tab::from_state).collect();
        let active = if s.active < tabs.len() { s.active } else { 0 };
        Workspace { tabs, active }
    }
}

/// Valores de la línea de comandos (todos opcionales).
#[derive(Clone, Debug, Default)]
pub struct Cli {
    pub cmd: Option<String>,
    pub cwd: Option<String>,
    pub socket: Option<String>,
    pub session: Option<String>,
}

/// Plan de arranque: el espacio de trabajo, el socket tmux y si debe persistirse.
#[derive(Debug, PartialEq, Eq)]
pub struct Launch {
    pub ws: Workspace,
    pub socket: String,
    pub cmd: String,
    pub persist: bool,
}

/// Decide con qué pestañas arranca la app. Precedencia: CLI > state.json > config.toml > defecto.
/// Si la CLI trae `--cmd/--cwd/--session`, la pestaña es EFÍMERA (fuera de lo guardado: no se persiste nada
/// en esa ejecución; observación QA 07: un valor de CLI no queda como valor guardado). El socket por CLI
/// también es efímero.
pub fn plan_launch(cli: &Cli, state: &State, cfg: &Config) -> Launch {
    let cfg_cmd = cfg.cmd.clone().unwrap_or_else(|| "claude".into());
    let ephemeral = cli.cmd.is_some() || cli.cwd.is_some() || cli.session.is_some() || cli.socket.is_some();
    if ephemeral {
        let cmd = cli.cmd.clone().unwrap_or(cfg_cmd);
        let origin = cli.cwd.clone().or_else(|| cfg.cwd.clone()).unwrap_or_default();
        let cwd = if origin.is_empty() { String::new() } else { to_wsl(&origin).unwrap_or_else(|| origin.clone()) };
        let project = project_name(&cwd);
        let session = cli.session.clone().or_else(|| cfg.session.clone()).unwrap_or_else(|| session_name(&project, 0));
        let socket = cli.socket.clone().or_else(|| cfg.socket.clone()).unwrap_or_else(|| "agm".into());
        return Launch { ws: Workspace { tabs: vec![Tab { project, cwd, origin, session, cmd: cmd.clone() }], active: 0 }, socket, cmd, persist: false };
    }
    let socket = Some(state.socket.clone()).filter(|s| !s.is_empty()).or_else(|| cfg.socket.clone()).unwrap_or_else(|| "agm".into());
    let mut ws = Workspace::from_state(state);
    if ws.tabs.is_empty() {
        let origin = cfg.cwd.clone().unwrap_or_default();
        let cwd = if origin.is_empty() { String::new() } else { to_wsl(&origin).unwrap_or_else(|| origin.clone()) };
        let project = project_name(&cwd);
        let session = cfg.session.clone().unwrap_or_else(|| session_name(&project, 0));
        ws.tabs.push(Tab { project, cwd, origin, session, cmd: cfg_cmd.clone() });
        ws.active = 0;
    }
    Launch { ws, socket, cmd: cfg_cmd, persist: true }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rutas_windows_y_wsl() {
        assert_eq!(to_wsl(r"C:\Users\angel\proy x").as_deref(), Some("/mnt/c/Users/angel/proy x"));
        assert_eq!(to_wsl(r"\\?\D:\a\b\").as_deref(), Some("/mnt/d/a/b"));
        assert_eq!(to_wsl("c:").as_deref(), Some("/mnt/c"));
        assert_eq!(to_wsl(r"\\wsl.localhost\Ubuntu\home\u\p").as_deref(), Some("/home/u/p"));
        assert_eq!(to_wsl(r"\\wsl$\Ubuntu\home\u").as_deref(), Some("/home/u"));
        assert_eq!(to_wsl("/home/u//p/./").as_deref(), Some("/home/u/p"));
        assert_eq!(to_wsl("relativo/x"), None);
        assert_eq!(to_wsl(r"CC:\x"), None);
        assert_eq!(to_windows("/mnt/c/Users/a"), r"C:\Users\a");
        assert_eq!(to_windows("/mnt/c"), r"C:\");
        assert_eq!(to_windows("/home/u"), r"\\wsl.localhost\Ubuntu\home\u");
        // ida y vuelta
        assert_eq!(to_wsl(&to_windows("/mnt/e/x/y")).as_deref(), Some("/mnt/e/x/y"));
        assert_eq!(to_wsl(&to_windows("/home/u/p")).as_deref(), Some("/home/u/p"));
    }

    #[test]
    fn nombres_de_proyecto_y_sesion() {
        assert_eq!(project_name("/home/u/mi.proyecto:v2"), "mi_proyecto_v2");
        assert_eq!(project_name(""), "agm");
        assert_eq!(project_name("/"), "agm");
        assert_eq!(project_name("/mnt/c/Users/a/agf-tools"), "p_agf-tools");
        assert_eq!(session_name("p", 3), "p-3");
        assert_eq!(parse_session("proy-2"), Some(("proy", 2)));
        assert_eq!(parse_session("mi-proy-10"), Some(("mi-proy", 10)));
        assert_eq!(parse_session("sinnum"), None);
        assert_eq!(parse_session("agf-3"), None);
    }

    #[test]
    fn agf_no_se_lista_como_del_proyecto() {
        let listed = ["agf-1", "agf", "AGF-mio-2", "proy-0", "proy-1", "raro"];
        assert_eq!(managed_sessions(&listed), vec!["proy-0", "proy-1"]);
    }

    #[test]
    fn tres_carpetas_dos_wsl_una_windows() {
        let mut w = Workspace::default();
        w.open_folder("/home/u/uno", "claude").unwrap();
        w.open_folder("/home/u/dos", "claude").unwrap();
        w.open_folder(r"C:\Users\angel\tres", "claude").unwrap();
        assert_eq!(w.tabs.len(), 3);
        assert_eq!(w.tabs.iter().map(|t| t.cwd.as_str()).collect::<Vec<_>>(), ["/home/u/uno", "/home/u/dos", "/mnt/c/Users/angel/tres"]);
        assert_eq!(w.tabs.iter().map(|t| t.session.as_str()).collect::<Vec<_>>(), ["uno-0", "dos-0", "tres-0"]);
        assert_eq!(w.tabs[2].origin, r"C:\Users\angel\tres");
        assert_eq!(w.active, 2);
        assert!(w.open_folder("relativa", "claude").is_err());
    }

    #[test]
    fn misma_carpeta_dos_veces_y_reuso_de_sesion() {
        let mut w = Workspace::default();
        w.open_folder("/home/u/p", "c").unwrap();
        w.open_folder("/home/u/p", "c").unwrap();
        assert_eq!(w.tabs[1].session, "p-1");
        // cerrar p-0 y reabrir: reengancha p-0 (sigue viva en tmux), no p-2
        let t = w.close(0).unwrap();
        assert_eq!(t.session, "p-0");
        w.open_folder("/home/u/p", "c").unwrap();
        assert_eq!(w.tabs.last().unwrap().session, "p-0");
    }

    #[test]
    fn reordenar_y_cerrar_mantienen_la_activa() {
        let mut w = Workspace::default();
        for n in ["a", "b", "c", "d"] {
            w.open_folder(&format!("/x/{n}"), "c").unwrap();
        }
        let names = |w: &Workspace| w.tabs.iter().map(|t| t.project.clone()).collect::<String>();
        w.activate(1); // b
        w.move_tab(1, 3);
        assert_eq!((names(&w).as_str(), w.active), ("acdb", 3));
        w.move_tab(0, 2); // a pasa por encima de la activa? activa=3, no la cruza
        assert_eq!((names(&w).as_str(), w.active), ("cdab", 3));
        w.activate(1); // d
        w.move_tab(3, 0); // b delante de d: d se desplaza a 2
        assert_eq!((names(&w).as_str(), w.active), ("bcda", 2));
        w.move_tab(9, 0);
        assert_eq!(names(&w), "bcda");
        // cerrar antes de la activa la desplaza; cerrar la activa última retrocede
        w.close(0);
        assert_eq!((names(&w).as_str(), w.active), ("cda", 1));
        w.activate(2);
        w.close(2);
        assert_eq!((names(&w).as_str(), w.active), ("cd", 1));
        w.close(0);
        w.close(0);
        assert!(w.tabs.is_empty());
        assert_eq!(w.active, 0);
        assert!(w.close(0).is_none());
    }

    #[test]
    fn estado_ida_y_vuelta_conserva_orden_y_cwd() {
        let mut w = Workspace::default();
        w.open_folder("/home/u/uno", "claude").unwrap();
        w.open_folder(r"C:\w\dos", "claude").unwrap();
        w.open_folder("/home/u/tres", "claude").unwrap();
        w.move_tab(2, 0);
        w.close(1);
        let s = w.to_state("agm");
        let json = serde_json::to_string(&s).unwrap();
        let s2: State = serde_json::from_str(&json).unwrap();
        assert_eq!(Workspace::from_state(&s2), w);
        assert_eq!(s2.socket, "agm");
    }

    #[test]
    fn plan_de_arranque() {
        let cfg = Config::default();
        // sin nada: una pestaña por defecto agm-0 (compatible con story 05/07)
        let l = plan_launch(&Cli::default(), &State::default(), &cfg);
        assert_eq!((l.ws.tabs[0].session.as_str(), l.socket.as_str(), l.persist), ("agm-0", "agm", true));
        // estado restaurado manda sobre config
        let mut w = Workspace::default();
        w.open_folder("/home/u/p", "bash").unwrap();
        let st = w.to_state("sock");
        let cfg2 = Config { cwd: Some("/otra".into()), socket: Some("cfgsock".into()), ..Default::default() };
        let l = plan_launch(&Cli::default(), &st, &cfg2);
        assert_eq!((l.ws.tabs[0].cwd.as_str(), l.socket.as_str(), l.persist), ("/home/u/p", "sock", true));
        // CLI: efímera, no persiste y manda sobre estado
        let cli = Cli { session: Some("test-9".into()), cmd: Some("bash".into()), ..Default::default() };
        let l = plan_launch(&cli, &st, &cfg2);
        assert_eq!((l.ws.tabs[0].session.as_str(), l.ws.tabs[0].cmd.as_str(), l.persist), ("test-9", "bash", false));
        assert_eq!(l.socket, "cfgsock");
        // CLI con carpeta Windows
        let cli = Cli { cwd: Some(r"C:\x\y".into()), ..Default::default() };
        let l = plan_launch(&cli, &State::default(), &cfg);
        assert_eq!((l.ws.tabs[0].cwd.as_str(), l.ws.tabs[0].session.as_str()), ("/mnt/c/x/y", "y-0"));
    }
}
