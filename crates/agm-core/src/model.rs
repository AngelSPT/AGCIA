//! Modelo proyecto/pestaña (story 08, architecture §2): sin UI ni procesos. Una pestaña = una carpeta de
//! proyecto + su sesión tmux `<proyecto>-<n>` (mismo formato que `tmux/agm-session`). Los terminales son
//! siempre WSL+tmux (S19): una carpeta de Windows `C:\x` se abre con cwd `/mnt/c/x`.
use crate::layout::{Layout, PaneKind};
use crate::state::{Config, LayoutState, State, TabState, WindowState, SCHEMA_VERSION};

/// Nombre de proyecto/sesión por defecto cuando no hay carpeta (cwd vacío = home de WSL): compatible con la story 05/07.
/// Nombre VISIBLE de la pestaña cuando la carpeta no da ninguno (raíz o vacía): el del programa (story 23).
pub const DEFAULT_PROJECT: &str = "AGCIA";
/// Nombre INTERNO equivalente para sesiones de tmux (`agm-0`): no se renombra (S30, compatibilidad con `state.json`).
const DEFAULT_SLUG: &str = "agm";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tab {
    pub project: String,
    /// Directorio de trabajo en WSL (`/mnt/c/x`, `/home/u/p`); vacío = home por defecto.
    pub cwd: String,
    /// Lo que eligió el usuario (`C:\x` o ruta Linux), para mostrarlo y restaurarlo tal cual.
    pub origin: String,
    pub session: String,
    pub cmd: String,
    /// Paneles y divisiones (story 10). Solo viaja de `state.json` a la UI al arrancar (ya validado) y de la UI a
    /// `state.json` al guardar; mientras la app corre, el layout vivo es el de la UI.
    pub layout: Option<LayoutState>,
    /// Archivo abierto en el visor (hueco de la story 14).
    pub file: Option<String>,
    /// Proporción visor↔terminal (story 57, S90): fracción del ancho para el visor; `None` = por defecto.
    pub split: Option<f32>,
    /// Story 115 (FR-91, S222): nombre de usuario (solo visual; `None` = `project`) y color (índice en `Theme::tab_colors`).
    pub name: Option<String>,
    pub color: Option<u8>,
    /// Story 136 (FR-97, S314): archivos abiertos de la pestaña (ranuras del visor) y el activo; `None` = solo `file`.
    pub files: Option<crate::openfiles::FilesState>,
    /// Argumentos de este lanzamiento (p. ej. `["--resume", "<id>"]`). Nunca se persistirá el argv.
    /// Tras reiniciar se reconstruyen desde el ID y proveedor propios de cada panel.
    pub first_args: Vec<String>,
}

/// Tope de pestañas desacopladas recordadas.
pub const MAX_DETACHED: usize = 20;

impl Tab {
    pub fn to_state(&self) -> TabState {
        TabState {
            project: self.project.clone(),
            cwd: self.cwd.clone(),
            origin: self.origin.clone(),
            session: self.session.clone(),
            cmd: self.cmd.clone(),
            layout: self.layout.clone(),
            file: self.file.clone(),
            split: self.split,
            name: self.name.clone(),
            color: self.color,
            files: self.files.clone(),
        }
    }
    pub fn from_state(t: &TabState) -> Tab {
        Tab {
            project: t.project.clone(),
            cwd: t.cwd.clone(),
            origin: t.origin.clone(),
            session: t.session.clone(),
            cmd: t.cmd.clone(),
            layout: t.layout.clone(),
            file: t.file.clone(),
            split: t.split,
            name: t.name.clone(),
            color: t.color,
            files: t.files.clone(),
            first_args: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Workspace {
    pub tabs: Vec<Tab>,
    pub active: usize,
    /// El árbol de archivos está oculto (story 10).
    pub tree_hidden: bool,
    /// Ancho del árbol en px lógicos (story 57, S93); `None` = el del tema.
    pub tree_w: Option<f32>,
    /// Tab y rango de la vista «Uso de IA y trabajo» (story 64); `None` = nunca usada.
    pub usage: Option<crate::state::UsagePrefs>,
    /// Tamaño y posición de la ventana (story 10).
    pub window: Option<WindowState>,
    /// «No volver a preguntar» al cerrar una pestaña con un proceso en primer plano (story 23, S42).
    pub skip_close_confirm: bool,
    /// Pestañas cerradas con `Ctrl+Shift+K` (sus sesiones siguen vivas) con su layout: se restauran al reabrir la carpeta.
    pub detached: Vec<TabState>,
}

/// `C:\a\b` / `\\?\C:\a\b` -> `/mnt/c/a/b`; `\\wsl$\Ubuntu\home\u` o `\\wsl.localhost\Ubuntu\home\u` -> `/home/u`.
/// Una ruta Linux (`/…`) se devuelve normalizada; cualquier otra cosa da `None`.
/// `distro` es la de la pestaña: una ruta UNC de OTRA distro (`\\wsl$\Debian\…` con `distro = "Ubuntu"`) da `None`
/// (su ruta Linux no existe en la distro de la pestaña); `""` = distro desconocida (no se comprueba).
pub fn to_wsl(distro: &str, input: &str) -> Option<String> {
    let s = input.trim().trim_start_matches(r"\\?\").replace('\\', "/");
    let s = if input.trim().starts_with(r"\\?\UNC\") {
        format!("//{}", s.trim_start_matches("UNC/"))
    } else {
        s
    };
    let lower = s.to_ascii_lowercase();
    for pre in ["//wsl$/", "//wsl.localhost/"] {
        if lower.starts_with(pre) {
            let rest = &s[pre.len()..]; // "<distro>/ruta"
            let (d, path) = rest.split_once('/').unwrap_or((rest, ""));
            if !distro.is_empty() && !d.eq_ignore_ascii_case(distro) {
                return None;
            }
            return Some(norm_linux(&format!("/{path}")));
        }
    }
    // Story 44 (QA 43 D1): un UNC que no es de WSL (`\\servidor\recurso`) no tiene ruta Linux: se rechaza en vez de
    // convertirlo en `/servidor/recurso` (carpeta inexistente que acabaría en recientes).
    if s.starts_with("//") {
        return None;
    }
    if s.starts_with('/') {
        return Some(norm_linux(&s));
    }
    let (d, rest) = s.split_once(':')?;
    if d.len() != 1
        || !d.chars().all(|c| c.is_ascii_alphabetic())
        || !(rest.is_empty() || rest.starts_with('/'))
    {
        return None;
    }
    Some(norm_linux(&format!(
        "/mnt/{}{}",
        d.to_ascii_lowercase(),
        rest
    )))
}

/// `/mnt/c/a/b` -> `C:\a\b`; otra ruta Linux -> `\\wsl.localhost\<distro>\…`.
pub fn to_windows(wsl: &str, distro: &str) -> String {
    let p = norm_linux(wsl);
    if let Some(r) = p.strip_prefix("/mnt/") {
        let (d, rest) = r.split_once('/').unwrap_or((r, ""));
        if d.len() == 1 && d.chars().all(|c| c.is_ascii_alphabetic()) {
            return format!("{}:\\{}", d.to_ascii_uppercase(), rest.replace('/', "\\"));
        }
    }
    format!(r"\\wsl.localhost\{}{}", distro, p.replace('/', "\\"))
}

/// Quita `//`, `.` y la barra final (salvo la raíz) y resuelve `..` de forma léxica (QA 43 D1: `C:\x\..\y` = `C:\y`;
/// por encima de la raíz se queda en la raíz).
fn norm_linux(p: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for c in p.split('/').filter(|c| !c.is_empty() && *c != ".") {
        if c == ".." {
            parts.pop();
        } else {
            parts.push(c);
        }
    }
    format!("/{}", parts.join("/"))
}

/// Nombre de proyecto para mostrar: el último componente REAL de la ruta (con tildes, espacios…). Vacío = `AGCIA` (nombre visible).
pub fn project_name(cwd: &str) -> String {
    let last = cwd.rsplit('/').find(|c| !c.is_empty()).unwrap_or("");
    if last.is_empty() {
        DEFAULT_PROJECT.into()
    } else {
        last.to_string()
    }
}

/// Transliteración de un carácter latino con diacrítico a ASCII (`ñ` -> `n`); `None` si no la conocemos.
fn translit(c: char) -> Option<&'static str> {
    const T: &[(&str, &str)] = &[
        ("àáâãäåāăą", "a"),
        ("çćčĉċ", "c"),
        ("ďđ", "d"),
        ("èéêëēĕėęě", "e"),
        ("ĝğġģ", "g"),
        ("ĥħ", "h"),
        ("ìíîïĩīĭįı", "i"),
        ("ĵ", "j"),
        ("ķ", "k"),
        ("ĺļľŀł", "l"),
        ("ñńņňŉ", "n"),
        ("òóôõöøōŏő", "o"),
        ("ŕŗř", "r"),
        ("śŝşš", "s"),
        ("ţťŧ", "t"),
        ("ùúûüũūŭůűų", "u"),
        ("ŵ", "w"),
        ("ýÿŷ", "y"),
        ("źżž", "z"),
        ("ß", "ss"),
        ("æ", "ae"),
        ("œ", "oe"),
    ];
    let lower = c.to_lowercase().next()?;
    T.iter().find(|(set, _)| set.contains(lower)).map(|x| x.1)
}

/// Nombre saneado para tmux (solo `[A-Za-z0-9_-]`): transliterado cuando se puede, `_` si no. Un nombre que
/// empiece por `agf` se prefija con `p_` para no confundirse jamás con las sesiones de agf. Es con pérdida
/// (`acción`/`accion`/`accio_n` coinciden): la identidad real sesión<->carpeta la decide `pick_session`.
pub fn session_slug(project: &str) -> String {
    if project == DEFAULT_PROJECT {
        return DEFAULT_SLUG.into();
    }
    let mut n = String::new();
    for c in project.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
            n.push(c);
        } else if let Some(t) = translit(c) {
            if c.is_uppercase() {
                n.push_str(&t.to_uppercase())
            } else {
                n.push_str(t)
            }
        } else {
            n.push('_');
        }
    }
    if n.is_empty() {
        n = DEFAULT_SLUG.into();
    }
    if n.to_ascii_lowercase().starts_with("agf") {
        n = format!("p_{n}");
    }
    n
}

/// `true` si `name` es un nombre de sesión seguro para tmux: no vacío y solo `[A-Za-z0-9_-]` (lo que genera
/// [`session_slug`] + `-<n>`). `new -s` expande formatos de tmux (`#(cmd)` ejecuta `cmd`, `#{host}`…), y tmux no
/// admite `.` ni `:` en nombres, así que todo lo demás se rechaza.
pub fn valid_session(name: &str) -> bool {
    // Misma regla que aplica el helper a `TMUX_REQ` (story 71): una sola fuente.
    agm_proto::valid_tmux_name(name)
}

/// Una sesión viva en tmux y la carpeta a la que pertenece (`@agm_cwd` si existe; si no, `pane_current_path`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveSession {
    pub name: String,
    pub cwd: String,
}

/// Formato de `tmux list-sessions -F` que entiende `parse_live` (campos separados por `|`; `@agm_cwd` puede ir vacío).
pub const LIVE_FORMAT: &str = "#{session_name}|#{@agm_cwd}|#{pane_current_path}";

/// Interpreta la salida de `tmux list-sessions -F LIVE_FORMAT`. El nombre de sesión no puede contener `|`
/// (el saneado lo impide); una ruta con `|` en `@agm_cwd` no coincidirá nunca (fallo seguro: se crea una sesión nueva).
pub fn parse_live(out: &str) -> Vec<LiveSession> {
    out.lines()
        .filter_map(|l| {
            let mut it = l.trim_end_matches('\r').splitn(3, '|');
            let name = it.next()?.to_string();
            let opt = it.next()?;
            let pane = it.next()?;
            (!name.is_empty()).then(|| LiveSession {
                name,
                cwd: norm_linux(&crate::wsl::decode_cwd(if opt.is_empty() {
                    pane
                } else {
                    opt
                })),
            })
        })
        .collect()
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
    listed
        .iter()
        .copied()
        .filter(|s| parse_session(s).is_some())
        .collect()
}

/// Primera sesión `<slug>-<n>` fuera de `used` (sesiones ya abiertas en pestañas o paneles) y reutilizable: o no existe
/// en tmux, o es de ESTA carpeta. Lo usan las pestañas y los paneles nuevos (story 09): cada panel = una sesión propia.
pub fn pick_free_session(slug: &str, cwd: &str, used: &[&str], live: &[LiveSession]) -> String {
    (0u32..)
        .map(|n| session_name(slug, n))
        .find(|s| {
            !used.contains(&s.as_str())
                && live
                    .iter()
                    .find(|l| &l.name == s)
                    .is_none_or(|l| cwd.is_empty() || l.cwd == cwd)
        })
        .unwrap()
}

impl Workspace {
    /// Tras perder tmux, una pestaña desacoplada aún necesita los nombres de sus paneles.
    /// Si otro proyecto homónimo los ocupa, el reenganche posterior descartaría su layout.
    pub fn detached_sessions(&self) -> impl Iterator<Item = &str> {
        self.detached.iter().flat_map(|t| {
            std::iter::once(t.session.as_str()).chain(
                t.layout
                    .iter()
                    .flat_map(|l| l.panes.iter().map(|p| p.session.as_str())),
            )
        })
    }

    /// Primera sesión `<slug>-<n>` que no esté en una pestaña abierta y que sea reutilizable: o no existe en tmux,
    /// o existe y es de ESTA carpeta (misma `cwd`). Una sesión viva de otra carpeta homónima se salta.
    pub fn pick_session(&self, slug: &str, cwd: &str, live: &[LiveSession]) -> String {
        self.pick_session_excluding(slug, cwd, live, &[])
    }

    /// Como [`Workspace::pick_session`], saltando además `extra` (sesiones de paneles de otras pestañas y nombres cuyo
    /// `kill-session` sigue en vuelo, story 19).
    pub fn pick_session_excluding(
        &self,
        slug: &str,
        cwd: &str,
        live: &[LiveSession],
        extra: &[String],
    ) -> String {
        let used: Vec<&str> = self
            .tabs
            .iter()
            .map(|t| t.session.as_str())
            .chain(self.detached_sessions())
            .chain(extra.iter().map(String::as_str))
            .collect();
        pick_free_session(slug, cwd, &used, live)
    }

    /// Abre (o añade) una pestaña para la carpeta `input` (ruta Windows o Linux) y la activa. `live` son las
    /// sesiones vivas de tmux: reabrir una carpeta cuya pestaña se cerró reengancha SU sesión, nunca la de otra.
    pub fn open_folder(
        &mut self,
        input: &str,
        cmd: &str,
        live: &[LiveSession],
    ) -> Result<usize, String> {
        self.open_folder_excluding(input, cmd, live, &[])
    }

    /// Como [`Workspace::open_folder`], sin reutilizar ninguna sesión de `extra` (story 19: nombres con el kill en vuelo).
    pub fn open_folder_excluding(
        &mut self,
        input: &str,
        cmd: &str,
        live: &[LiveSession],
        extra: &[String],
    ) -> Result<usize, String> {
        self.open_folder_in("", input, cmd, live, extra)
    }

    /// Como [`Workspace::open_folder_excluding`] con la distro real: un UNC de OTRA distro se rechaza (story 93, FR-77 AC3)
    /// en vez de abrir esa ruta Linux en la distro predeterminada. `""` = distro desconocida.
    pub fn open_folder_in(
        &mut self,
        distro: &str,
        input: &str,
        cmd: &str,
        live: &[LiveSession],
        extra: &[String],
    ) -> Result<usize, String> {
        let cwd = to_wsl(distro, input).ok_or_else(|| format!("ruta no válida: {input}"))?;
        let project = project_name(&cwd);
        let session = self.pick_session_excluding(&session_slug(&project), &cwd, live, extra);
        self.tabs.push(Tab {
            session,
            project,
            cwd,
            origin: input.trim().to_string(),
            cmd: cmd.to_string(),
            ..Default::default()
        });
        self.active = self.tabs.len() - 1;
        Ok(self.active)
    }

    /// Índice de la pestaña abierta de la misma carpeta que `input` (clave de [`crate::folders::key`]: `C:\x`, `c:\X` y
    /// el UNC de WSL coinciden; en Linux se distingue mayúsculas). Story 43.
    pub fn find_open(&self, input: &str) -> Option<usize> {
        let k = crate::folders::key(input)?;
        self.tabs.iter().position(|t| {
            // El cwd ya está resuelto. Un espacio al final pertenece a la carpeta Linux.
            let key = if t.cwd.trim_end() == t.cwd {
                crate::folders::key(&t.cwd)
            } else {
                crate::folders::key(&format!("{}/.", t.cwd))
            };
            key.as_deref() == Some(&k)
        })
    }

    /// `open_or_focus` (story 43): si ya hay pestaña de esa carpeta la activa y devuelve `(índice, false)`; si no, abre
    /// una con [`Workspace::open_folder_excluding`] y devuelve `(índice, true)`.
    pub fn open_or_focus(
        &mut self,
        input: &str,
        cmd: &str,
        live: &[LiveSession],
        extra: &[String],
    ) -> Result<(usize, bool), String> {
        if let Some(i) = self.find_open(input) {
            self.activate(i);
            return Ok((i, false));
        }
        self.open_folder_excluding(input, cmd, live, extra)
            .map(|i| (i, true))
    }

    /// Cierra la pestaña `i` SIN matar su sesión tmux (devuelve la pestaña para que quien llame decida).
    pub fn close(&mut self, i: usize) -> Option<Tab> {
        if i >= self.tabs.len() {
            return None;
        }
        let t = self.tabs.remove(i);
        if i < self.active || self.active >= self.tabs.len() {
            self.active = self
                .active
                .saturating_sub(1)
                .min(self.tabs.len().saturating_sub(1));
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

    /// `Ctrl+Shift+K`: recuerda la pestaña (con su layout) para restaurarla al reabrir su carpeta. Una entrada previa de la
    /// misma carpeta se sustituye; se guardan como mucho [`MAX_DETACHED`].
    pub fn remember_detached(&mut self, tab: &Tab) {
        self.detached.retain(|d| d.cwd != tab.cwd);
        self.detached.push(tab.to_state());
        let n = self.detached.len().saturating_sub(MAX_DETACHED);
        self.detached.drain(..n);
    }

    /// Saca (y devuelve) la pestaña desacoplada de `cwd`, si la hay.
    pub fn take_detached(&mut self, cwd: &str) -> Option<Tab> {
        let i = self.detached.iter().position(|d| d.cwd == cwd)?;
        Some(Tab::from_state(&self.detached.remove(i)))
    }

    pub fn to_state(&self, socket: &str) -> State {
        State {
            version: SCHEMA_VERSION,
            socket: socket.to_string(),
            tabs: self.tabs.iter().map(Tab::to_state).collect(),
            active: self.active,
            tree_hidden: self.tree_hidden,
            window: self.window,
            skip_close_confirm: self.skip_close_confirm,
            detached: self.detached.clone(),
            tree_w: self.tree_w,
            usage: self.usage.clone(),
            term: None,
        }
    }

    pub fn from_state(s: &State) -> Workspace {
        Self::from_state_checked(s).0
    }

    /// Como [`Workspace::from_state`], y además valida el nombre de sesión de cada pestaña ([`valid_session`]): uno
    /// inválido se descarta y se genera otro con `session_slug`. Devuelve los avisos para el log (nunca falla).
    pub fn from_state_checked(s: &State) -> (Workspace, Vec<String>) {
        let mut tabs: Vec<Tab> = s.tabs.iter().map(Tab::from_state).collect();
        let mut warns = vec![];
        for i in 0..tabs.len() {
            if valid_session(&tabs[i].session) {
                continue;
            }
            let others = Workspace {
                tabs: tabs
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| *j != i)
                    .map(|(_, t)| t.clone())
                    .collect(),
                ..Default::default()
            };
            let new = others.pick_session(&session_slug(&tabs[i].project), &tabs[i].cwd, &[]);
            warns.push(format!(
                "state.json: nombre de sesión no válido {:?}; se descarta y se usa {new}",
                tabs[i].session
            ));
            tabs[i].session = new;
        }
        sanitize_layouts(&mut tabs, &mut warns);
        let active = if s.active < tabs.len() { s.active } else { 0 };
        let window = s.window.filter(|w| {
            (100..=20_000).contains(&w.w)
                && (100..=20_000).contains(&w.h)
                && w.x.abs() < 100_000
                && w.y.abs() < 100_000
        });
        (
            Workspace {
                tabs,
                active,
                tree_hidden: s.tree_hidden,
                tree_w: s.tree_w,
                usage: s.usage.clone(),
                window,
                skip_close_confirm: s.skip_close_confirm,
                detached: s
                    .detached
                    .iter()
                    .take(MAX_DETACHED)
                    .filter(|t| valid_session(&t.session) && !t.cwd.is_empty())
                    .cloned()
                    .collect(),
            },
            warns,
        )
    }
}

/// Valida el layout de cada pestaña al cargar (story 10): un layout incoherente se descarta (un único panel, el de
/// `Tab::session`); cada sesión de panel pasa por [`valid_session`] y no puede repetirse ni coincidir con la de otra
/// pestaña (se genera otra con `session_slug`); el tipo desconocido pasa a `claude`; y `Tab::session` es siempre la de
/// un panel de la pestaña. Nunca falla: deja avisos para el log.
fn sanitize_layouts(tabs: &mut [Tab], warns: &mut Vec<String>) {
    let mut taken: std::collections::HashSet<String> =
        tabs.iter().map(|t| t.session.clone()).collect();
    for t in tabs.iter_mut() {
        let Some(mut l) = t.layout.take() else {
            continue;
        };
        if Layout::import(&l).is_none() {
            warns.push(format!(
                "state.json: layout incoherente en la pestaña {}; se usa un único panel",
                t.project
            ));
            continue;
        }
        let mut local: std::collections::HashSet<String> = std::collections::HashSet::new();
        for p in l.panes.iter_mut() {
            let ok = valid_session(&p.session)
                && !local.contains(&p.session)
                && (p.session == t.session || !taken.contains(&p.session));
            if !ok {
                let used: Vec<&str> = taken
                    .iter()
                    .chain(local.iter())
                    .map(String::as_str)
                    .collect();
                let new = pick_free_session(&session_slug(&t.project), &t.cwd, &used, &[]);
                warns.push(format!(
                    "state.json: sesión de panel no válida o repetida {:?}; se usa {new}",
                    p.session
                ));
                p.session = new;
            }
            match PaneKind::from_name(&p.kind) {
                Some(PaneKind::Bash) => p.conversation_id = None,
                Some(_) => {}
                None => {
                    // Compatibilidad con el tipo por defecto de v1. No transferir el ID de otro proveedor.
                    p.kind = "claude".into();
                    p.conversation_id = None;
                }
            }
            local.insert(p.session.clone());
        }
        taken.extend(local.iter().cloned());
        if !local.contains(&t.session) {
            if let Some(f) = l.panes.iter().find(|p| p.id == l.focus).or(l.panes.first()) {
                t.session = f.session.clone();
            }
        }
        t.layout = Some(l);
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
#[derive(Debug, PartialEq)]
pub struct Launch {
    pub ws: Workspace,
    pub socket: String,
    pub cmd: String,
    pub persist: bool,
    /// Avisos de validación (nombres de sesión descartados) para el log.
    pub warnings: Vec<String>,
    /// Story 94 (FR-71): carpetas de `--open` pendientes de abrir. `resolve_launch` no las valida ni consulta WSL: la UI
    /// las abre (en segundo plano) tras el primer fotograma.
    pub pending_open: Vec<String>,
}

/// Decide con qué pestañas arranca la app. Precedencia: CLI > state.json > config.toml > defecto.
/// Si la CLI trae `--cmd/--cwd/--session`, la pestaña es EFÍMERA (fuera de lo guardado: no se persiste nada
/// en esa ejecución; observación QA 07: un valor de CLI no queda como valor guardado). El socket por CLI
/// también es efímero.
///
/// `has_state`: existe un `state.json` válido. Solo sin él se crea la pestaña por defecto: con `tabs: []`
/// guardado (el usuario cerró la última) se arranca sin pestañas.
pub fn plan_launch(cli: &Cli, state: &State, cfg: &Config, has_state: bool) -> Launch {
    let mut warnings = vec![];
    // Nombre de sesión de CLI/config: si no es válido se descarta (aviso) y se genera con `session_slug`.
    let pick =
        |warnings: &mut Vec<String>, src: &str, v: Option<&String>, project: &str| -> String {
            match v {
                Some(n) if valid_session(n) => n.clone(),
                Some(n) => {
                    let new = session_name(&session_slug(project), 0);
                    warnings.push(format!(
                        "{src}: nombre de sesión no válido {n:?}; se descarta y se usa {new}"
                    ));
                    new
                }
                None => session_name(&session_slug(project), 0),
            }
        };
    let cfg_cmd = cfg.cmd.clone().unwrap_or_else(|| "claude".into());
    let ephemeral =
        cli.cmd.is_some() || cli.cwd.is_some() || cli.session.is_some() || cli.socket.is_some();
    if ephemeral {
        let cmd = cli.cmd.clone().unwrap_or(cfg_cmd);
        let origin = cli
            .cwd
            .clone()
            .or_else(|| cfg.cwd.clone())
            .unwrap_or_default();
        let cwd = if origin.is_empty() {
            String::new()
        } else {
            to_wsl("", &origin).unwrap_or_else(|| origin.clone())
        };
        let project = project_name(&cwd);
        let session = match &cli.session {
            Some(_) => pick(&mut warnings, "--session", cli.session.as_ref(), &project),
            None => pick(&mut warnings, "config.toml", cfg.session.as_ref(), &project),
        };
        let socket = cli
            .socket
            .clone()
            .or_else(|| cfg.socket.clone())
            .unwrap_or_else(|| "agm".into());
        return Launch {
            ws: Workspace {
                tabs: vec![Tab {
                    project,
                    cwd,
                    origin,
                    session,
                    cmd: cmd.clone(),
                    ..Default::default()
                }],
                ..Default::default()
            },
            socket,
            cmd,
            persist: false,
            warnings,
            pending_open: Vec::new(),
        };
    }
    let socket = Some(state.socket.clone())
        .filter(|s| !s.is_empty())
        .or_else(|| cfg.socket.clone())
        .unwrap_or_else(|| "agm".into());
    let (mut ws, st_warns) = Workspace::from_state_checked(state);
    warnings.extend(st_warns);
    if ws.tabs.is_empty() && !has_state {
        let origin = cfg.cwd.clone().unwrap_or_default();
        let cwd = if origin.is_empty() {
            String::new()
        } else {
            to_wsl("", &origin).unwrap_or_else(|| origin.clone())
        };
        let project = project_name(&cwd);
        let session = pick(&mut warnings, "config.toml", cfg.session.as_ref(), &project);
        ws.tabs.push(Tab {
            project,
            cwd,
            origin,
            session,
            cmd: "bash".into(),
            ..Default::default()
        });
        ws.active = 0;
    }
    Launch {
        ws,
        socket,
        cmd: cfg_cmd,
        persist: true,
        warnings,
        pending_open: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    /// Story 153 (S328): `first_args` no se persiste ni sobrevive a `to_state`/`from_state`.
    #[test]
    fn first_args_no_se_persiste() {
        let t = super::Tab {
            first_args: vec!["--resume".into(), "abc".into()],
            ..Default::default()
        };
        let back = super::Tab::from_state(&t.to_state());
        assert!(back.first_args.is_empty());
    }

    #[test]
    fn los_archivos_abiertos_viajan_por_to_state_y_from_state() {
        use crate::openfiles::{FileTab, FilesState};
        let t = super::Tab {
            project: "p".into(),
            session: "p-0".into(),
            file: Some("/x/b.rs".into()),
            files: Some(FilesState {
                tabs: vec![FileTab::new("/x/a.rs"), FileTab::new("/x/b.rs")],
                active: 1,
            }),
            ..Default::default()
        };
        let back = super::Tab::from_state(&t.to_state());
        assert_eq!(back.files, t.files);
        assert_eq!(back.file, t.file);
        let sin = super::Tab::from_state(&super::Tab::default().to_state());
        assert!(sin.files.is_none());
    }

    use super::*;

    #[test]
    fn open_or_focus_activa_la_existente_sin_duplicar() {
        let mut w = Workspace::default();
        assert_eq!(w.open_or_focus(r"C:\Dev\Uno", "c", &[], &[]), Ok((0, true)));
        assert_eq!(w.open_or_focus("/home/u/dos", "c", &[], &[]), Ok((1, true)));
        assert_eq!(w.active, 1);
        // misma carpeta de unidad con otra grafía y por UNC: enfoca, no abre
        for p in [
            r"c:\dev\UNO",
            "/mnt/c/Dev/Uno/",
            r"\\wsl$\Ubuntu\mnt\c\dev\uno",
        ] {
            assert_eq!(w.open_or_focus(p, "c", &[], &[]), Ok((0, false)), "{p}");
            assert_eq!((w.tabs.len(), w.active), (2, 0));
        }
        // en Linux se distingue mayúsculas: otra carpeta
        assert_eq!(w.open_or_focus("/home/u/DOS", "c", &[], &[]), Ok((2, true)));
        assert!(w.open_or_focus("relativa", "c", &[], &[]).is_err());
        assert_eq!(w.tabs.len(), 3);
    }

    #[test]
    fn open_or_focus_distingue_una_carpeta_linux_con_espacio_final() {
        let mut w = Workspace::default();
        let with_space = r"\\wsl.localhost\Ubuntu\home\u\proyecto \";
        assert_eq!(w.open_or_focus(with_space, "c", &[], &[]), Ok((0, true)));
        assert_eq!(
            w.open_or_focus("/home/u/proyecto", "c", &[], &[]),
            Ok((1, true))
        );
        assert_eq!(w.open_or_focus(with_space, "c", &[], &[]), Ok((0, false)));
        assert_eq!(
            w.open_or_focus("/home/u/proyecto", "c", &[], &[]),
            Ok((1, false))
        );
    }

    #[test]
    fn sesion_libre_para_paneles() {
        let live = vec![
            LiveSession {
                name: "p-1".into(),
                cwd: "/otra".into(),
            },
            LiveSession {
                name: "p-2".into(),
                cwd: "/a".into(),
            },
        ];
        // p-0 usada por la pestaña; p-1 es de otra carpeta; p-2 es de esta y se reengancha.
        assert_eq!(pick_free_session("p", "/a", &["p-0"], &live), "p-2");
        assert_eq!(pick_free_session("p", "/a", &["p-0", "p-2"], &live), "p-3");
        assert!(valid_session(&pick_free_session(
            &session_slug("ñ"),
            "/a",
            &[],
            &[]
        )));
        // Nombres de carpeta hostiles (formato tmux, shell): el nombre de la sesión de un panel siempre es válido.
        for p in [
            "#(touch /tmp/x)",
            "#{host}",
            "a$(b)`c`\"d\\",
            "agf-x",
            "",
            "a b;c|d",
        ] {
            let used: Vec<&str> = vec![];
            assert!(
                valid_session(&pick_free_session(&session_slug(p), "/a", &used, &[])),
                "{p}"
            );
        }
    }

    #[test]
    fn rutas_windows_y_wsl() {
        assert_eq!(
            to_wsl("", r"C:\Users\angel\proy x").as_deref(),
            Some("/mnt/c/Users/angel/proy x")
        );
        assert_eq!(to_wsl("", r"\\?\D:\a\b\").as_deref(), Some("/mnt/d/a/b"));
        assert_eq!(to_wsl("", "c:").as_deref(), Some("/mnt/c"));
        // Story 93 (FR-77 AC3): la distro de la pestaña decide qué UNC de WSL es traducible.
        let deb = r"\\wsl.localhost\Debian\home\u\p";
        assert_eq!(to_wsl("Debian", deb).as_deref(), Some("/home/u/p"));
        assert_eq!(to_wsl("debian", deb).as_deref(), Some("/home/u/p"));
        assert_eq!(to_wsl("Ubuntu", deb), None, "otra distro: no se traduce");
        assert_eq!(to_wsl("", deb).as_deref(), Some("/home/u/p"));
        assert_eq!(to_wsl("Ubuntu", r"C:\x").as_deref(), Some("/mnt/c/x"));
        assert_eq!(
            to_wsl("", r"\\wsl.localhost\Ubuntu\home\u\p").as_deref(),
            Some("/home/u/p")
        );
        assert_eq!(
            to_wsl("", r"\\wsl$\Ubuntu\home\u").as_deref(),
            Some("/home/u")
        );
        assert_eq!(to_wsl("", "/home/u//p/./").as_deref(), Some("/home/u/p"));
        assert_eq!(to_wsl("", "relativo/x"), None);
        // QA 43 D1: UNC que no es de WSL ⇒ rechazado; `..` se resuelve.
        assert_eq!(to_wsl("", r"\\servidor\recurso\x"), None);
        assert_eq!(to_wsl("", r"\\?\UNC\servidor\recurso"), None);
        assert_eq!(to_wsl("", r"C:\x\..\y").as_deref(), Some("/mnt/c/y"));
        assert_eq!(to_wsl("", "/a/b/../../../c").as_deref(), Some("/c"));
        assert_eq!(
            to_wsl("", r"\\wsl$\Ubuntu\home\u\..\v").as_deref(),
            Some("/home/v")
        );
        assert_eq!(to_wsl("", r"CC:\x"), None);
        assert_eq!(to_windows("/mnt/c/Users/a", "Ubuntu"), r"C:\Users\a");
        assert_eq!(to_windows("/mnt/c", "Ubuntu"), r"C:\");
        assert_eq!(
            to_windows("/home/u", "Ubuntu"),
            r"\\wsl.localhost\Ubuntu\home\u"
        );
        // ida y vuelta
        assert_eq!(
            to_wsl("", &to_windows("/mnt/e/x/y", "Ubuntu")).as_deref(),
            Some("/mnt/e/x/y")
        );
        assert_eq!(
            to_wsl("", &to_windows("/home/u/p", "Ubuntu")).as_deref(),
            Some("/home/u/p")
        );
    }

    #[test]
    fn nombres_de_proyecto_y_sesion() {
        assert_eq!(project_name("/home/u/mi.proyecto:v2"), "mi.proyecto:v2");
        assert_eq!(project_name("/home/u/ñandú"), "ñandú");
        assert_eq!(project_name(""), "AGCIA");
        assert_eq!(project_name("/"), "AGCIA");
        // lo visible es AGCIA, pero la sesión de tmux sigue siendo `agm-N` (S30)
        assert_eq!(session_slug(&project_name("/")), "agm");
        assert_eq!(session_slug("mi.proyecto:v2"), "mi_proyecto_v2");
        assert_eq!(session_slug("ñandú"), "nandu");
        assert_eq!(session_slug("Acción Ñu"), "Accion_Nu");
        assert_eq!(session_slug("日本"), "__");
        assert_eq!(session_slug("agf-tools"), "p_agf-tools");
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
    fn open_folder_in_rechaza_unc_de_otra_distro() {
        let mut w = Workspace::default();
        let deb = r"\\wsl.localhost\Debian\home\u\p";
        assert!(w.open_folder_in("Ubuntu", deb, "c", &[], &[]).is_err());
        assert!(w.tabs.is_empty(), "no se abre una ruta equivocada");
        let i = w.open_folder_in("debian", deb, "c", &[], &[]).unwrap();
        assert_eq!(w.tabs[i].cwd, "/home/u/p");
    }

    #[test]
    fn tres_carpetas_dos_wsl_una_windows() {
        let mut w = Workspace::default();
        w.open_folder("/home/u/uno", "claude", &[]).unwrap();
        w.open_folder("/home/u/dos", "claude", &[]).unwrap();
        w.open_folder(r"C:\Users\angel\tres", "claude", &[])
            .unwrap();
        assert_eq!(w.tabs.len(), 3);
        assert_eq!(
            w.tabs.iter().map(|t| t.cwd.as_str()).collect::<Vec<_>>(),
            ["/home/u/uno", "/home/u/dos", "/mnt/c/Users/angel/tres"]
        );
        assert_eq!(
            w.tabs
                .iter()
                .map(|t| t.session.as_str())
                .collect::<Vec<_>>(),
            ["uno-0", "dos-0", "tres-0"]
        );
        assert_eq!(w.tabs[2].origin, r"C:\Users\angel\tres");
        assert_eq!(w.active, 2);
        assert!(w.open_folder("relativa", "claude", &[]).is_err());
    }

    #[test]
    fn misma_carpeta_dos_veces_y_reuso_de_sesion() {
        let mut w = Workspace::default();
        w.open_folder("/home/u/p", "c", &[]).unwrap();
        w.open_folder("/home/u/p", "c", &[]).unwrap();
        assert_eq!(w.tabs[1].session, "p-1");
        // cerrar p-0 y reabrir: reengancha p-0 (sigue viva en tmux), no p-2
        let t = w.close(0).unwrap();
        assert_eq!(t.session, "p-0");
        w.open_folder("/home/u/p", "c", &[]).unwrap();
        assert_eq!(w.tabs.last().unwrap().session, "p-0");
    }

    #[test]
    fn abrir_carpeta_salta_sesiones_con_kill_en_vuelo_y_de_paneles_ajenos() {
        let mut w = Workspace::default();
        w.open_folder("/home/u/p", "c", &[]).unwrap(); // p-0
        let live = [
            LiveSession {
                name: "p-0".into(),
                cwd: "/home/u/p".into(),
            },
            LiveSession {
                name: "p-1".into(),
                cwd: "/home/u/p".into(),
            },
        ];
        // p-1 es un panel de la pestaña 0 (viva y de la misma carpeta): sin exclusión se reutilizaría
        assert_eq!(w.pick_session("p", "/home/u/p", &live), "p-1");
        // con `extra` (panel p-1 y p-2 con el kill en vuelo) se salta
        w.open_folder_excluding("/home/u/p", "c", &live, &["p-1".into(), "p-2".into()])
            .unwrap();
        assert_eq!(w.tabs[1].session, "p-3");
    }

    #[test]
    fn reordenar_y_cerrar_mantienen_la_activa() {
        let mut w = Workspace::default();
        for n in ["a", "b", "c", "d"] {
            w.open_folder(&format!("/x/{n}"), "c", &[]).unwrap();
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
        w.open_folder("/home/u/uno", "claude", &[]).unwrap();
        w.open_folder(r"C:\w\dos", "claude", &[]).unwrap();
        w.open_folder("/home/u/tres", "claude", &[]).unwrap();
        w.move_tab(2, 0);
        w.close(1);
        let s = w.to_state("agm");
        let json = serde_json::to_string(&s).unwrap();
        let s2: State = serde_json::from_str(&json).unwrap();
        assert_eq!(Workspace::from_state(&s2), w);
        assert_eq!(s2.socket, "agm");
    }

    /// Story 23 / S43: la pestaña cerrada con Ctrl+Shift+K vuelve con su layout y sus sesiones al reabrir la carpeta.
    #[test]
    fn pestana_desacoplada_se_restaura_con_su_layout() {
        use crate::state::{LayoutState, NodeState, PaneState};
        let mut w = Workspace::default();
        w.open_folder("/home/u/p", "claude", &[]).unwrap();
        let mut t = w.tabs[0].clone();
        t.layout = Some(LayoutState {
            root: NodeState::Split {
                axis: "h".into(),
                ratio: 500_000,
                a: Box::new(NodeState::Leaf { id: 0 }),
                b: Box::new(NodeState::Leaf { id: 1 }),
            },
            focus: 1,
            next: 2,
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
            ],
            maximized: None,
        });
        w.remember_detached(&t);
        w.remember_detached(&t); // misma carpeta: sustituye
        assert_eq!(w.detached.len(), 1);
        // sobrevive a state.json
        let w2 = Workspace::from_state(&w.to_state("agm"));
        assert_eq!(w2.detached.len(), 1);
        let mut w2 = w2;
        let back = w2.take_detached("/home/u/p").expect("restaura");
        assert_eq!(back.layout.as_ref().unwrap().panes.len(), 2);
        assert!(w2.take_detached("/home/u/p").is_none() && w2.detached.is_empty());
        // tope
        for i in 0..MAX_DETACHED + 5 {
            let mut x = t.clone();
            x.cwd = format!("/c/{i}");
            w.remember_detached(&x);
        }
        assert_eq!(w.detached.len(), MAX_DETACHED);
        assert!(
            w.take_detached("/c/0").is_none()
                && w.take_detached(&format!("/c/{}", MAX_DETACHED + 4))
                    .is_some()
        );
    }

    #[test]
    fn plan_de_arranque() {
        let cfg = Config::default();
        // sin nada: una pestaña por defecto agm-0 (compatible con story 05/07)
        let l = plan_launch(&Cli::default(), &State::default(), &cfg, false);
        assert_eq!(
            (l.ws.tabs[0].session.as_str(), l.socket.as_str(), l.persist),
            ("agm-0", "agm", true)
        );
        // estado restaurado manda sobre config
        let mut w = Workspace::default();
        w.open_folder("/home/u/p", "bash", &[]).unwrap();
        let st = w.to_state("sock");
        let cfg2 = Config {
            cwd: Some("/otra".into()),
            socket: Some("cfgsock".into()),
            ..Default::default()
        };
        let l = plan_launch(&Cli::default(), &st, &cfg2, true);
        assert_eq!(
            (l.ws.tabs[0].cwd.as_str(), l.socket.as_str(), l.persist),
            ("/home/u/p", "sock", true)
        );
        // CLI: efímera, no persiste y manda sobre estado
        let cli = Cli {
            session: Some("test-9".into()),
            cmd: Some("bash".into()),
            ..Default::default()
        };
        let l = plan_launch(&cli, &st, &cfg2, true);
        assert_eq!(
            (
                l.ws.tabs[0].session.as_str(),
                l.ws.tabs[0].cmd.as_str(),
                l.persist
            ),
            ("test-9", "bash", false)
        );
        assert_eq!(l.socket, "cfgsock");
        // CLI con carpeta Windows
        let cli = Cli {
            cwd: Some(r"C:\x\y".into()),
            ..Default::default()
        };
        let l = plan_launch(&cli, &State::default(), &cfg, false);
        assert_eq!(
            (l.ws.tabs[0].cwd.as_str(), l.ws.tabs[0].session.as_str()),
            ("/mnt/c/x/y", "y-0")
        );
    }

    fn live(l: &[(&str, &str)]) -> Vec<LiveSession> {
        l.iter()
            .map(|(n, c)| LiveSession {
                name: n.to_string(),
                cwd: c.to_string(),
            })
            .collect()
    }

    #[test]
    fn carpetas_homonimas_no_comparten_sesion() {
        // Repro QA 08: a/proy -> proy-0, b/proy -> proy-1; se cierra proy-1; se reabre a/proy.
        let mut w = Workspace::default();
        let mut lv = Vec::new();
        w.open_folder("/home/u/a/proy", "c", &lv).unwrap();
        lv.push(LiveSession {
            name: "proy-0".into(),
            cwd: "/home/u/a/proy".into(),
        });
        w.open_folder("/home/u/b/proy", "c", &lv).unwrap();
        lv.push(LiveSession {
            name: "proy-1".into(),
            cwd: "/home/u/b/proy".into(),
        });
        assert_eq!(w.tabs[1].session, "proy-1");
        w.close(1); // proy-1 sigue viva en tmux, en b/proy
        w.open_folder("/home/u/a/proy", "c", &lv).unwrap();
        assert_eq!(
            w.tabs[1].session, "proy-2",
            "no debe reenganchar la sesión de b/proy"
        );
        // reabrir b/proy sí reengancha la suya
        w.close(1);
        w.open_folder("/home/u/b/proy", "c", &lv).unwrap();
        assert_eq!(w.tabs[1].session, "proy-1");
        // carpetas distintas cuyo nombre saneado coincide (acción / accion): sesiones distintas
        let mut w = Workspace::default();
        let lv = live(&[("accion-0", "/x/acción")]);
        w.open_folder("/x/accion", "c", &lv).unwrap();
        assert_eq!(w.tabs[0].session, "accion-1");
        assert_eq!(w.tabs[0].project, "accion");
        w.open_folder("/x/acción", "c", &lv).unwrap();
        assert_eq!(
            (w.tabs[1].project.as_str(), w.tabs[1].session.as_str()),
            ("acción", "accion-0")
        );
    }

    #[test]
    fn parseo_de_sesiones_vivas() {
        let out =
            "proy-0|/home/u/a/proy|/home/u/a/proy/src\nviejo-0||/home/u/viejo/\nraro-1|/x/a|/y/b\n";
        assert_eq!(
            parse_live(out),
            live(&[
                ("proy-0", "/home/u/a/proy"),
                ("viejo-0", "/home/u/viejo"),
                ("raro-1", "/x/a")
            ])
        );
    }

    #[test]
    fn cerrar_la_ultima_pestana_se_persiste() {
        let cfg = Config::default();
        let mut w = Workspace::default();
        w.open_folder("/home/u/p", "claude", &[]).unwrap();
        w.close(0);
        let st = w.to_state("agm");
        assert!(st.tabs.is_empty());
        // hay state.json con tabs vacío: se arranca sin pestañas
        let l = plan_launch(&Cli::default(), &st, &cfg, true);
        assert!(l.ws.tabs.is_empty());
        // sin state.json: pestaña por defecto
        assert_eq!(
            plan_launch(&Cli::default(), &State::default(), &cfg, false)
                .ws
                .tabs
                .len(),
            1
        );
    }

    #[test]
    fn nombres_de_sesion_validos_y_saneado_al_cargar() {
        assert!(
            valid_session("p_agf-tools-0")
                && valid_session("A-1")
                && valid_session(&session_name(&session_slug("日本 x.y:z"), 3))
        );
        for bad in [
            "",
            "#(touch x)-0",
            "#{host}",
            "a b",
            "a.b",
            "a:b",
            "a;b",
            "ñ",
            "a\n",
        ] {
            assert!(!valid_session(bad), "{bad:?}");
        }
        // state.json
        let mut st = State::default();
        for s in ["#(touch /tmp/x)-0", "ok-1", "#{host}-0"] {
            st.tabs.push(crate::state::TabState {
                project: "p".into(),
                cwd: "/x".into(),
                origin: "/x".into(),
                session: s.into(),
                cmd: "c".into(),
                ..Default::default()
            });
        }
        let l = plan_launch(&Cli::default(), &st, &Config::default(), true);
        let names: Vec<_> = l.ws.tabs.iter().map(|t| t.session.as_str()).collect();
        assert_eq!(names, ["p-0", "ok-1", "p-1"]);
        assert_eq!(l.warnings.len(), 2);
        // config.toml y --session
        let cfg = Config {
            session: Some("#(touch x)".into()),
            ..Config::default()
        };
        let l = plan_launch(&Cli::default(), &State::default(), &cfg, false);
        assert!(valid_session(&l.ws.tabs[0].session) && l.warnings.len() == 1);
        let cli = Cli {
            session: Some("a:b".into()),
            ..Cli::default()
        };
        let l = plan_launch(&cli, &State::default(), &Config::default(), false);
        assert!(valid_session(&l.ws.tabs[0].session) && l.warnings.len() == 1);
        let cli = Cli {
            session: Some("bueno-7".into()),
            ..Cli::default()
        };
        let l = plan_launch(&cli, &State::default(), &cfg, false);
        assert_eq!(
            (l.ws.tabs[0].session.as_str(), l.warnings.len()),
            ("bueno-7", 0)
        );
    }

    fn lay2(a: &str, b: &str) -> LayoutState {
        use crate::state::{NodeState, PaneState};
        LayoutState {
            root: NodeState::Split {
                axis: "h".into(),
                ratio: 400_000,
                a: Box::new(NodeState::Leaf { id: 0 }),
                b: Box::new(NodeState::Leaf { id: 2 }),
            },
            focus: 2,
            next: 3,
            panes: vec![
                PaneState {
                    id: 0,
                    session: a.into(),
                    kind: "claude".into(),
                    ..Default::default()
                },
                PaneState {
                    id: 2,
                    session: b.into(),
                    kind: "bash".into(),
                    ..Default::default()
                },
            ],
            maximized: None,
        }
    }

    fn st_con(tabs: Vec<(&str, &str, Option<LayoutState>)>) -> State {
        let mut st = State::default();
        for (p, s, l) in tabs {
            st.tabs.push(crate::state::TabState {
                project: p.into(),
                cwd: format!("/{p}"),
                origin: format!("/{p}"),
                session: s.into(),
                cmd: "claude".into(),
                layout: l,
                file: None,
                split: None,
                ..Default::default()
            });
        }
        st
    }

    #[test]
    fn una_carpeta_homonima_no_ocupa_paneles_desacoplados_al_perder_tmux() {
        let mut ws = Workspace::default();
        let mut layout = lay2("p-0", "p-1");
        layout.panes[0].conversation_id = Some("id-A".into());
        let tab = Tab {
            cwd: "/uno/p".into(),
            project: "p".into(),
            session: "p-0".into(),
            layout: Some(layout),
            ..Default::default()
        };
        ws.remember_detached(&tab);
        let index = ws.open_folder("/dos/p", "bash", &[]).unwrap();
        assert_eq!(ws.tabs[index].session, "p-2");
        assert_eq!(ws.take_detached("/uno/p"), Some(tab));
    }

    #[test]
    fn conversaciones_del_mismo_proyecto_sobreviven_reorden_promocion_y_desacople() {
        for (kind, verb) in [
            ("claude", "--resume"),
            ("antigravity", "--resume"),
            ("codex", "resume"),
            ("opencode", "--session"),
        ] {
            let mut layout = lay2("p-0", "p-1");
            for (pane, sid) in layout.panes.iter_mut().zip(["id-A", "id-B"]) {
                pane.kind = kind.into();
                pane.conversation_id = Some(sid.into());
            }
            layout.panes.reverse();
            let state = st_con(vec![("p", "p-1", Some(layout))]);
            let json = serde_json::to_vec(&state).unwrap();
            let (mut ws, warnings) =
                Workspace::from_state_checked(&serde_json::from_slice(&json).unwrap());
            assert!(warnings.is_empty());
            let mut tab = ws.tabs.pop().unwrap();
            let saved = tab.layout.as_ref().unwrap();
            for (pane, (session, sid)) in saved.panes.iter().zip([("p-1", "id-B"), ("p-0", "id-A")])
            {
                assert_eq!(pane.session, session);
                assert_eq!(pane.kind, kind);
                let args = PaneKind::from_name(&pane.kind)
                    .unwrap()
                    .resume_args(pane.conversation_id.as_deref().unwrap())
                    .unwrap();
                assert_eq!(args, [verb, sid]);
            }
            let mut layout = Layout::import(saved).unwrap();
            assert_eq!(layout.close(0), Some(2));
            tab.layout = Some(layout.export(vec![saved.panes[0].clone()]));
            ws.remember_detached(&tab);
            let mut loaded = Workspace::from_state(&ws.to_state("test"));
            let back = loaded.take_detached("/p").unwrap();
            assert_eq!(back, tab);
            assert_eq!(
                back.layout.unwrap().panes[0].conversation_id.as_deref(),
                Some("id-B")
            );
        }
    }

    #[test]
    fn un_proveedor_desconocido_o_shell_no_transfiere_ids_a_claude() {
        let mut layout = lay2("p-0", "p-1");
        layout.panes[0].kind = "desconocido".into();
        for pane in &mut layout.panes {
            pane.conversation_id = Some("id-A".into());
        }
        let ws = Workspace::from_state(&st_con(vec![("p", "p-0", Some(layout))]));
        let panes = &ws.tabs[0].layout.as_ref().unwrap().panes;
        assert!(panes.iter().all(|p| p.conversation_id.is_none()));
    }

    #[test]
    fn layout_valido_se_conserva_y_ida_y_vuelta_con_ventana() {
        let mut st = st_con(vec![
            ("p", "p-0", Some(lay2("p-0", "p-1"))),
            ("q", "q-0", None),
        ]);
        st.tree_hidden = true;
        st.active = 1;
        st.tree_w = Some(300.);
        st.tabs[0].split = Some(0.4);
        st.window = Some(WindowState {
            x: 10,
            y: 20,
            w: 1000,
            h: 700,
            maximized: false,
            phys: false,
        });
        let (ws, warns) = Workspace::from_state_checked(&st);
        assert!(warns.is_empty(), "{warns:?}");
        assert_eq!(
            ws.to_state(""),
            State {
                socket: String::new(),
                ..st.clone()
            }
        );
        assert!(ws.tree_hidden && ws.window == st.window && ws.active == 1);
    }

    #[test]
    fn sesiones_de_panel_se_validan_al_cargar() {
        // inválida, repetida y colisionando con la de otra pestaña
        let st = st_con(vec![
            ("p", "p-0", Some(lay2("p-0", "#(touch /tmp/x)-1"))),
            ("q", "q-0", Some(lay2("q-0", "p-0"))),
        ]);
        let (ws, warns) = Workspace::from_state_checked(&st);
        assert_eq!(warns.len(), 2, "{warns:?}");
        let mut all = vec![];
        for t in &ws.tabs {
            let l = t.layout.as_ref().unwrap();
            for p in &l.panes {
                assert!(valid_session(&p.session), "{:?}", p.session);
                all.push(p.session.clone());
            }
            assert!(l.panes.iter().any(|p| p.session == t.session));
        }
        let n = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), n, "sesiones únicas entre todas las pestañas");
        // tipo desconocido -> claude; layout incoherente -> descartado; Tab::session ausente del layout -> la del foco
        let mut l = lay2("p-0", "p-1");
        l.panes[1].kind = "rm -rf".into();
        let mut l2 = lay2("q-0", "q-1");
        l2.panes.pop();
        let st = st_con(vec![("p", "p-7", Some(l)), ("q", "q-0", Some(l2))]);
        let (ws, warns) = Workspace::from_state_checked(&st);
        assert_eq!(warns.len(), 1);
        assert_eq!(ws.tabs[0].layout.as_ref().unwrap().panes[1].kind, "claude");
        assert_eq!(ws.tabs[0].session, "p-1");
        assert!(ws.tabs[1].layout.is_none());
    }

    #[test]
    fn ventana_absurda_se_descarta() {
        let st = State {
            window: Some(WindowState {
                x: 0,
                y: 0,
                w: 5,
                h: 700,
                maximized: false,
                phys: false,
            }),
            ..State::default()
        };
        assert!(Workspace::from_state_checked(&st).0.window.is_none());
    }

    #[test]
    fn valores_de_cli_no_se_persisten() {
        let l = plan_launch(
            &Cli {
                cmd: Some("bash".into()),
                ..Cli::default()
            },
            &State::default(),
            &Config::default(),
            false,
        );
        assert!(!l.persist);
    }

    #[test]
    fn layout_hostil_deja_un_panel_con_aviso_y_conserva_las_pestanas() {
        let d = std::env::temp_dir().join(format!("agm-model-hostil-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let mut t = r#"{"t":"leaf","id":0}"#.to_string();
        for i in 1..=300 {
            t = format!(
                r#"{{"t":"split","axis":"h","ratio":500000,"a":{t},"b":{{"t":"leaf","id":{i}}}}}"#
            );
        }
        let layout = format!(
            r#"{{"root":{t},"focus":0,"next":301,"panes":[{{"id":0,"session":"a-0","kind":"bash"}}]}}"#
        );
        let json = format!(
            r#"{{"version":3,"active":1,"tabs":[{{"project":"a","session":"a-0","cwd":"/a","origin":"/a","cmd":"claude","layout":{layout}}},{{"project":"b","session":"b-0","cwd":"/b","origin":"/b","cmd":"claude"}}]}}"#
        );
        std::fs::write(crate::state::state_path(&d), json).unwrap();
        let l = crate::state::load(&d);
        let (ws, warns) = Workspace::from_state_checked(&l.state);
        assert_eq!((ws.tabs.len(), ws.active), (2, 1));
        assert!(ws.tabs[0].layout.is_none() && ws.tabs[1].layout.is_none());
        assert_eq!(warns.len(), 1, "{warns:?}");
        assert!(warns[0].contains("layout incoherente"));
    }
    /// Story 40 (FR-27, S58): un estado v1/v3 de antes (sin `kind`, sin `layout`) carga como claude; uno v1.1 mixto conserva
    /// sus tipos y el reguardado no pierde nada (lectores v1 leen el mismo fichero).
    #[test]
    fn fixtures_v1_y_v11_cargan_sin_perdida() {
        let d = std::env::temp_dir().join(format!("agm-model-fx40-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let lay = |p: &str| {
            format!(
                r#"{{"root":{{"t":"split","axis":"h","ratio":500000,"a":{{"t":"leaf","id":0}},"b":{{"t":"leaf","id":1}}}},"focus":0,"next":2,"panes":[{p}]}}"#
            )
        };
        // sin layout / layout con `kind` ausente / v1.1 mixto (shell + claude) / pestaña nueva de shell
        let json = format!(
            r#"{{"version":3,"active":0,"tabs":[
              {{"project":"a","session":"a-0","cwd":"/a","origin":"/a","cmd":"claude"}},
              {{"project":"b","session":"b-0","cwd":"/b","origin":"/b","cmd":"claude","layout":{}}},
              {{"project":"c","session":"c-0","cwd":"/c","origin":"/c","cmd":"bash","layout":{}}},
              {{"project":"d","session":"d-0","cwd":"/d","origin":"/d","cmd":"bash"}}]}}"#,
            lay(r#"{"id":0,"session":"b-0"},{"id":1,"session":"b-1"}"#),
            lay(
                r#"{"id":0,"session":"c-0","kind":"bash"},{"id":1,"session":"c-1","kind":"claude"}"#
            ),
        );
        std::fs::write(crate::state::state_path(&d), json).unwrap();
        let l = crate::state::load(&d);
        let (ws, warns) = Workspace::from_state_checked(&l.state);
        assert!(warns.is_empty(), "{warns:?}");
        assert_eq!(ws.tabs.len(), 4);
        assert!(ws.tabs[0].layout.is_none() && ws.tabs[0].cmd == "claude");
        let kinds = |i: usize| {
            ws.tabs[i]
                .layout
                .as_ref()
                .unwrap()
                .panes
                .iter()
                .map(|p| p.kind.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(kinds(1), ["claude", "claude"]);
        assert_eq!(kinds(2), ["bash", "claude"]);
        assert_eq!(ws.tabs[3].cmd, "bash");
        // reguardar y recargar: idéntico
        crate::state::save(&d, &ws.to_state("agm")).unwrap();
        let (ws2, _) = Workspace::from_state_checked(&crate::state::load(&d).state);
        assert_eq!(
            ws2.tabs
                .iter()
                .map(|t| (t.cmd.clone(), t.layout.clone()))
                .collect::<Vec<_>>(),
            ws.tabs
                .iter()
                .map(|t| (t.cmd.clone(), t.layout.clone()))
                .collect::<Vec<_>>()
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn la_pestana_por_defecto_es_un_shell() {
        let l = plan_launch(
            &Cli::default(),
            &State::default(),
            &Config::default(),
            false,
        );
        assert_eq!(l.ws.tabs[0].cmd, "bash");
        assert_eq!(
            l.cmd, "claude",
            "WorkspaceConfig.cmd sigue siendo el comando de Claude"
        );
    }
}
