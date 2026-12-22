//! Modelo puro de la vista «Ajustes» (story 104, FR-83; S215, S274): campos, validación de lo tecleado, edición de texto,
//! selección y avisos de `config.toml`. Sin gpui ni disco: lo guardan `agm_core::settings` y el anfitrión.
use agm_core::settings::{ConfigIssue, SettingValue};
use agm_core::state::Config;
use agm_theme::ThemeId;

/// Máximo de caracteres de un campo de texto (rutas largas de Windows incluidas).
pub const MAX_LEN: usize = 260;

/// Grupo visual del formulario.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Appearance,
    Terminals,
    Editor,
    Tree,
    Notifications,
    Startup,
}

impl Group {
    pub const ALL: [Group; 6] = [
        Group::Appearance,
        Group::Terminals,
        Group::Editor,
        Group::Tree,
        Group::Notifications,
        Group::Startup,
    ];
    pub fn title(self) -> &'static str {
        match self {
            Group::Appearance => "Apariencia",
            Group::Terminals => "Terminales",
            Group::Editor => "Editor",
            Group::Tree => "Árbol de archivos",
            Group::Notifications => "Notificaciones",
            Group::Startup => "Arranque y WSL",
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            Group::Appearance => "El cambio se aplica a toda la ventana al instante.",
            Group::Terminals => "Valores por defecto de las terminales nuevas.",
            Group::Editor => "Cómo se muestran los archivos que abres.",
            Group::Tree => "Qué muestra el árbol; el cambio se aplica al instante.",
            Group::Notifications => "Avisos de Windows cuando una sesión te necesita.",
            Group::Startup => "Se guardan ahora y se usan al abrir la próxima ventana.",
        }
    }
}

/// Un ajuste del formulario. La clave de `config.toml` es [`Field::key`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Theme,
    Cmd,
    Cwd,
    Wrap,
    HideIgnored,
    HiddenPatterns,
    /// Story 124: patrones ocultos del proyecto activo (`[projects."<ruta>"] hidden_patterns`).
    ProjectPatterns,
    Dnd,
    /// Story 158 (FR-112): confirmar el pegado de texto multilínea.
    PasteConfirm,
    Socket,
    Session,
    Distro,
}

/// Cómo se edita un campo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Theme,
    Toggle,
    Text,
}

/// Orden de navegación (de arriba abajo, agrupado).
pub const FIELDS: [Field; 12] = [
    Field::Theme,
    Field::Cmd,
    Field::Cwd,
    Field::PasteConfirm,
    Field::Wrap,
    Field::HideIgnored,
    Field::HiddenPatterns,
    Field::ProjectPatterns,
    Field::Dnd,
    Field::Socket,
    Field::Session,
    Field::Distro,
];

impl Field {
    pub fn key(self) -> &'static str {
        match self {
            Field::Theme => "theme",
            Field::Cmd => "cmd",
            Field::Cwd => "cwd",
            Field::Wrap => "wrap_default_code",
            Field::HideIgnored => "hide_ignored",
            Field::HiddenPatterns => "hidden_patterns",
            // sección `[projects."<ruta>"]`: la clave real de guardado depende del proyecto activo
            Field::ProjectPatterns => "projects",
            Field::Dnd => "dnd",
            Field::PasteConfirm => "paste_confirm",
            Field::Socket => "socket",
            Field::Session => "session",
            Field::Distro => "distro",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Field::Theme => "Tema",
            Field::Cmd => "Comando",
            Field::Cwd => "Carpeta inicial",
            Field::Wrap => "Ajuste de línea en código",
            Field::HideIgnored => "Ocultar ignorados",
            Field::HiddenPatterns => "Patrones ocultos",
            Field::ProjectPatterns => "Patrones de este proyecto",
            Field::Dnd => "No molestar",
            Field::PasteConfirm => "Confirmar pegado multilínea",
            Field::Socket => "Socket de tmux",
            Field::Session => "Sesión de tmux",
            Field::Distro => "Distribución de WSL",
        }
    }
    pub fn help(self) -> String {
        match self {
            Field::Theme => "Elige una vista previa. AGCIA recordará tu elección al reiniciar.",
            Field::Cmd => "Lo que ejecuta una pestaña nueva (por defecto, claude).",
            Field::Cwd => "Carpeta de la primera pestaña cuando no hay estado guardado.",
            // La tecla sale del registro de atajos (QA 104): así no vuelve a desincronizarse.
            Field::Wrap => {
                return format!(
                "Los archivos de código parten ajustados a la línea ({} lo cambia por archivo).",
                agm_core::shortcuts::effective(agm_core::shortcuts::TOGGLE_WRAP)
            )
            }
            Field::HideIgnored => {
                "Oculta en el árbol lo que ignora git (.gitignore, .git/info/exclude). También está el ojo de la cabecera del árbol."
            }
            Field::HiddenPatterns => {
                "Nombres o patrones glob que el árbol no muestra, separados por comas (p. ej. node_modules, *.log)."
            }
            Field::ProjectPatterns => {
                "Además de los globales, solo para el proyecto activo. Vacío = ninguno propio."
            }
            Field::Dnd => "Silencia las notificaciones de Windows de AGCIA.",
            Field::PasteConfirm => {
                "Pide confirmación antes de pegar texto de varias líneas en el terminal (Ctrl+Shift+V pega siempre, también en pantalla completa, y también pide confirmación)."
            }
            Field::Socket => "Servidor tmux dedicado de AGCIA (por defecto, agm).",
            Field::Session => {
                "Nombre de la sesión de la primera pestaña (por defecto, automático)."
            }
            Field::Distro => "Distribución donde corren tmux y el helper (por defecto, Ubuntu).",
        }
        .to_string()
    }
    /// Texto que se muestra cuando el campo no está en `config.toml`.
    pub fn placeholder(self) -> &'static str {
        match self {
            Field::Cmd => "claude",
            Field::Cwd => "sin carpeta inicial",
            Field::HiddenPatterns => "ninguno (p. ej. node_modules, *.log)",
            Field::ProjectPatterns => "ninguno propio (p. ej. dist, *.log)",
            Field::Socket => "agm",
            Field::Session => "automático según el proyecto",
            Field::Distro => "Ubuntu",
            _ => "",
        }
    }
    pub fn kind(self) -> Kind {
        match self {
            Field::Theme => Kind::Theme,
            Field::Wrap | Field::Dnd | Field::HideIgnored | Field::PasteConfirm => Kind::Toggle,
            _ => Kind::Text,
        }
    }
    pub fn group(self) -> Group {
        match self {
            Field::Theme => Group::Appearance,
            Field::Cmd | Field::Cwd | Field::PasteConfirm => Group::Terminals,
            Field::Wrap => Group::Editor,
            Field::HideIgnored | Field::HiddenPatterns | Field::ProjectPatterns => Group::Tree,
            Field::Dnd => Group::Notifications,
            Field::Socket | Field::Session | Field::Distro => Group::Startup,
        }
    }
    /// `true` si el cambio se aplica al instante; `false` = se guarda y rige al abrir la próxima ventana.
    pub fn live(self) -> bool {
        !matches!(
            self,
            Field::Cwd | Field::Socket | Field::Session | Field::Distro
        )
    }
    #[cfg(test)]
    pub fn of_key(key: &str) -> Option<Field> {
        FIELDS.iter().copied().find(|f| f.key() == key)
    }
}

/// Nombre visible de un tema.
pub fn theme_label(id: ThemeId) -> &'static str {
    agm_core::file_menu::theme_label(id).trim_start_matches("Tema: ")
}

/// Story 114: los patrones ocultos tecleados («a, b, *.log») → lista; vacío = sin patrones. Cada uno debe ser un glob
/// válido (el mismo criterio que `config.toml`, story 103); el motivo nombra el primero que no lo es.
pub fn parse_patterns(raw: &str) -> Result<Vec<String>, String> {
    if raw.chars().any(char::is_control) {
        return Err("no admite saltos de línea ni caracteres de control".into());
    }
    let mut out: Vec<String> = Vec::new();
    for p in raw.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        if !agm_core::settings::glob_is_valid(p) {
            return Err(format!("patrón no válido: «{p}»"));
        }
        if !out.iter().any(|x| x == p) {
            out.push(p.to_string());
        }
    }
    if out.len() > MAX_PATTERNS {
        return Err(format!("demasiados patrones (máx. {MAX_PATTERNS})"));
    }
    Ok(out)
}

/// Tope de patrones ocultos (cada uno cuesta una comparación por entrada del árbol).
pub const MAX_PATTERNS: usize = 64;

/// Valida lo tecleado en un campo de texto: devuelve el valor recortado o el motivo (en español) del rechazo.
pub fn validate_text(field: Field, raw: &str) -> Result<String, String> {
    let v = raw.trim();
    if v.is_empty() {
        return Err("no puede estar vacío".into());
    }
    if v.chars().count() > MAX_LEN {
        return Err(format!("demasiado largo (máx. {MAX_LEN} caracteres)"));
    }
    if v.chars().any(char::is_control) {
        return Err("no admite saltos de línea ni caracteres de control".into());
    }
    match field {
        Field::Socket | Field::Session if !agm_core::model::valid_session(v) => {
            Err("solo letras, números, «-» y «_» (sin espacios, «.» ni «:»)".into())
        }
        Field::Cmd if v.starts_with('-') => Err("no puede empezar por «-»".into()),
        _ => Ok(v.to_string()),
    }
}

/// Edición en curso de un campo de texto. `cursor` es un índice en caracteres.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub field: Field,
    pub text: String,
    pub cursor: usize,
}

impl Edit {
    fn byte(&self, chars: usize) -> usize {
        self.text
            .char_indices()
            .nth(chars)
            .map_or(self.text.len(), |(i, _)| i)
    }
    fn len(&self) -> usize {
        self.text.chars().count()
    }
    /// Texto antes y después del cursor.
    pub fn split(&self) -> (&str, &str) {
        self.text.split_at(self.byte(self.cursor))
    }
}

/// Proyecto activo de Ajustes (story 124).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectCtx {
    /// Nombre corto (última carpeta de la ruta).
    pub name: String,
    /// Clave de guardado (`settings::project_setting_key`).
    pub save_key: String,
    /// Clave de búsqueda en `Config::projects` y en el filtro del árbol (`settings::project_fold`).
    pub fold: String,
    /// Ruta del proyecto (ámbito de sus plantillas de prompt, story 156; la biblioteca la normaliza con `project_key`).
    pub path: String,
}

impl ProjectCtx {
    pub fn of(root: &agm_core::tree::Root) -> Self {
        let name = root
            .path()
            .rsplit(['/', '\\'])
            .find(|c| !c.is_empty())
            .unwrap_or("/")
            .to_string();
        ProjectCtx {
            name,
            save_key: agm_core::settings::project_setting_key(root),
            fold: agm_core::settings::project_fold(root),
            path: root.path().to_string(),
        }
    }
}

/// Estado del formulario.
#[derive(Clone, Debug)]
pub struct Settings {
    /// Story 124: proyecto activo (el de la pestaña que abrió Ajustes); `None` = sin proyecto.
    pub project: Option<ProjectCtx>,
    /// Patrones propios del proyecto activo, como texto editable; `None` = ninguno.
    pub project_patterns: Option<String>,
    pub theme: ThemeId,
    pub cmd: Option<String>,
    pub cwd: Option<String>,
    pub socket: Option<String>,
    pub session: Option<String>,
    pub distro: Option<String>,
    pub wrap: bool,
    pub dnd: bool,
    pub paste_confirm: bool,
    /// Story 114: ocultar lo ignorado por git en el árbol (por defecto sí).
    pub hide_ignored: bool,
    /// Story 114: patrones glob ocultos, como el texto que se edita (separados por «, »); `None` = ninguno.
    pub hidden_patterns: Option<String>,
    /// Índice en [`FIELDS`] del campo con el foco.
    pub sel: usize,
    pub edit: Option<Edit>,
    /// Motivo del último rechazo de lo tecleado (se pinta bajo el campo y se borra al cambiar el texto).
    pub error: Option<(Field, String)>,
    /// Avisos de `config.toml` (campo y motivo); se retiran al guardar un valor válido de ese campo.
    pub issues: Vec<ConfigIssue>,
    /// El último guardado no pudo hacerse (archivo con sintaxis rota…): el cambio rige hasta cerrar la app.
    pub save_error: Option<String>,
}

impl Settings {
    pub fn from_config(cfg: &Config, issues: Vec<ConfigIssue>) -> Self {
        Settings {
            project: None,
            project_patterns: None,
            theme: cfg.theme.unwrap_or(ThemeId::Dark),
            cmd: cfg.cmd.clone(),
            cwd: cfg.cwd.clone(),
            socket: cfg.socket.clone(),
            session: cfg.session.clone(),
            distro: cfg.distro.clone(),
            wrap: cfg.wrap_default_code.unwrap_or(false),
            dnd: cfg.dnd.unwrap_or(false),
            paste_confirm: cfg.paste_confirm_on(),
            hide_ignored: cfg.hide_ignored.unwrap_or(true),
            hidden_patterns: cfg
                .hidden_patterns
                .as_ref()
                .filter(|l| !l.is_empty())
                .map(|l| l.join(", ")),
            sel: 0,
            edit: None,
            error: None,
            issues,
            save_error: None,
        }
    }

    /// Vuelve a leer los valores del archivo (al abrir la vista) conservando el foco; descarta cualquier edición.
    pub fn reload(&mut self, cfg: &Config, issues: Vec<ConfigIssue>) {
        let sel = self.sel;
        let project = self.project.take();
        *self = Settings::from_config(cfg, issues);
        self.set_project(project, cfg);
        self.sel = sel.min(FIELDS.len() - 1);
    }

    /// Story 124: fija el proyecto activo y lee sus patrones propios de `cfg`.
    pub fn set_project(&mut self, project: Option<ProjectCtx>, cfg: &Config) {
        self.project_patterns = project
            .as_ref()
            .and_then(|p| cfg.projects.get(&p.fold))
            .filter(|l| !l.is_empty())
            .map(|l| l.join(", "));
        self.project = project;
    }

    pub fn field(&self) -> Field {
        FIELDS[self.sel.min(FIELDS.len() - 1)]
    }

    pub fn text_of(&self, f: Field) -> Option<&str> {
        match f {
            Field::Cmd => self.cmd.as_deref(),
            Field::Cwd => self.cwd.as_deref(),
            Field::Socket => self.socket.as_deref(),
            Field::Session => self.session.as_deref(),
            Field::Distro => self.distro.as_deref(),
            Field::HiddenPatterns => self.hidden_patterns.as_deref(),
            Field::ProjectPatterns => self.project_patterns.as_deref(),
            _ => None,
        }
    }

    fn set_text_opt(&mut self, f: Field, v: Option<String>) {
        match f {
            Field::ProjectPatterns => self.project_patterns = v,
            _ => self.hidden_patterns = v,
        }
    }

    fn set_text(&mut self, f: Field, v: String) {
        let slot = match f {
            Field::Cmd => &mut self.cmd,
            Field::Cwd => &mut self.cwd,
            Field::Socket => &mut self.socket,
            Field::Session => &mut self.session,
            Field::Distro => &mut self.distro,
            Field::HiddenPatterns => &mut self.hidden_patterns,
            Field::ProjectPatterns => &mut self.project_patterns,
            _ => return,
        };
        *slot = Some(v);
    }

    pub fn toggle_of(&self, f: Field) -> bool {
        match f {
            Field::Wrap => self.wrap,
            Field::Dnd => self.dnd,
            Field::PasteConfirm => self.paste_confirm,
            Field::HideIgnored => self.hide_ignored,
            _ => false,
        }
    }

    /// El archivo tiene un aviso para este campo.
    pub fn issue_for(&self, f: Field) -> Option<&ConfigIssue> {
        self.issues.iter().find(|i| {
            i.key == f.key()
                || i.key.starts_with(&format!("{}.", f.key()))
                || i.key.starts_with(&format!("{}[", f.key()))
        })
    }

    fn resolve(&mut self, f: Field) {
        let idx = format!("{}[", f.key());
        self.issues
            .retain(|i| i.key != f.key() && !i.key.starts_with(&idx));
    }

    // ------------------------------------------------------------ navegación
    pub fn move_sel(&mut self, delta: i32) {
        if self.edit.is_some() {
            return;
        }
        let n = FIELDS.len() as i32;
        self.sel = (self.sel as i32 + delta).clamp(0, n - 1) as usize;
        self.error = None;
    }
    pub fn select(&mut self, f: Field) {
        if self.edit.is_some() {
            return;
        }
        if let Some(i) = FIELDS.iter().position(|x| *x == f) {
            self.sel = i;
        }
    }
    pub fn first(&mut self) {
        if self.edit.is_none() {
            self.sel = 0;
        }
    }
    pub fn last(&mut self) {
        if self.edit.is_none() {
            self.sel = FIELDS.len() - 1;
        }
    }

    // ------------------------------------------------------------ edición de texto
    /// Empieza a editar el campo seleccionado si es de texto (parte de su valor actual, o vacío).
    pub fn begin_edit(&mut self) -> bool {
        let f = self.field();
        if f.kind() != Kind::Text || self.edit.is_some() {
            return false;
        }
        if f == Field::ProjectPatterns && self.project.is_none() {
            self.error = Some((f, "no hay un proyecto activo".into()));
            return false;
        }
        let text = self.text_of(f).unwrap_or("").to_string();
        let cursor = text.chars().count();
        self.edit = Some(Edit {
            field: f,
            text,
            cursor,
        });
        self.error = None;
        true
    }
    pub fn cancel_edit(&mut self) -> bool {
        self.error = None;
        self.edit.take().is_some()
    }
    /// Inserta texto en el cursor (los saltos de línea del portapapeles se descartan).
    pub fn insert(&mut self, s: &str) {
        let Some(e) = &mut self.edit else { return };
        let clean: String = s.chars().filter(|c| !c.is_control()).collect();
        let b = e.byte(e.cursor);
        e.text.insert_str(b, &clean);
        e.cursor += clean.chars().count();
        self.error = None;
    }
    pub fn backspace(&mut self) {
        let Some(e) = &mut self.edit else { return };
        if e.cursor > 0 {
            let (a, b) = (e.byte(e.cursor - 1), e.byte(e.cursor));
            e.text.replace_range(a..b, "");
            e.cursor -= 1;
            self.error = None;
        }
    }
    pub fn delete(&mut self) {
        let Some(e) = &mut self.edit else { return };
        if e.cursor < e.len() {
            let (a, b) = (e.byte(e.cursor), e.byte(e.cursor + 1));
            e.text.replace_range(a..b, "");
            self.error = None;
        }
    }
    pub fn cursor_by(&mut self, delta: i32) {
        if let Some(e) = &mut self.edit {
            e.cursor = (e.cursor as i64 + i64::from(delta)).clamp(0, e.len() as i64) as usize;
        }
    }
    pub fn cursor_home(&mut self) {
        if let Some(e) = &mut self.edit {
            e.cursor = 0;
        }
    }
    pub fn cursor_end(&mut self) {
        if let Some(e) = &mut self.edit {
            e.cursor = e.len();
        }
    }

    /// Confirma la edición. `Ok(Some(..))` = valor nuevo a guardar; `Ok(None)` = sin cambios; `Err(motivo)` = se queda
    /// editando y NO se guarda nada (un valor inválido nunca llega al archivo).
    pub fn commit(&mut self) -> Result<Option<(Field, SettingValue)>, String> {
        let Some(e) = self.edit.clone() else {
            return Ok(None);
        };
        if matches!(e.field, Field::HiddenPatterns | Field::ProjectPatterns) {
            return match parse_patterns(&e.text) {
                Err(why) => {
                    self.error = Some((e.field, why.clone()));
                    Err(why)
                }
                Ok(list) => {
                    self.edit = None;
                    self.error = None;
                    let text = (!list.is_empty()).then(|| list.join(", "));
                    if self.text_of(e.field) == text.as_deref() {
                        return Ok(None);
                    }
                    self.set_text_opt(e.field, text);
                    self.resolve(e.field);
                    Ok(Some((e.field, SettingValue::List(list))))
                }
            };
        }
        match validate_text(e.field, &e.text) {
            Err(why) => {
                self.error = Some((e.field, why.clone()));
                Err(why)
            }
            Ok(v) => {
                self.edit = None;
                self.error = None;
                if self.text_of(e.field) == Some(v.as_str()) {
                    return Ok(None);
                }
                self.set_text(e.field, v.clone());
                self.resolve(e.field);
                Ok(Some((e.field, SettingValue::Str(v))))
            }
        }
    }

    // ------------------------------------------------------------ interruptores y tema
    pub fn toggle(&mut self) -> Option<(Field, SettingValue)> {
        let f = self.field();
        if f.kind() != Kind::Toggle {
            return None;
        }
        let v = !self.toggle_of(f);
        match f {
            Field::Wrap => self.wrap = v,
            Field::HideIgnored => self.hide_ignored = v,
            Field::PasteConfirm => self.paste_confirm = v,
            _ => self.dnd = v,
        }
        self.resolve(f);
        Some((f, SettingValue::Bool(v)))
    }

    /// Elige el tema `id`; `None` si ya lo era.
    pub fn set_theme(&mut self, id: ThemeId) -> Option<(Field, SettingValue)> {
        if self.theme == id {
            return None;
        }
        self.theme = id;
        self.resolve(Field::Theme);
        Some((
            Field::Theme,
            SettingValue::Str(agm_core::settings::theme_name(id).to_string()),
        ))
    }

    /// Tema vecino (sin dar la vuelta) con las flechas ←/→.
    pub fn step_theme(&mut self, delta: i32) -> Option<(Field, SettingValue)> {
        let all = ThemeId::ALL;
        let i = all.iter().position(|t| *t == self.theme).unwrap_or(0) as i32;
        let j = (i + delta).clamp(0, all.len() as i32 - 1) as usize;
        self.set_theme(all[j])
    }

    /// Enter/Espacio sobre el campo seleccionado: interruptor, o empezar a editar el texto. Devuelve el cambio a guardar.
    pub fn activate(&mut self) -> Option<(Field, SettingValue)> {
        match self.field().kind() {
            Kind::Toggle => self.toggle(),
            Kind::Text => {
                self.begin_edit();
                None
            }
            Kind::Theme => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// QA 104: la ayuda del ajuste de línea cita la tecla del registro de atajos (no un literal que se desincronice).
    #[test]
    fn ayuda_de_wrap_usa_la_tecla_del_registro() {
        let k = agm_core::shortcuts::effective(agm_core::shortcuts::TOGGLE_WRAP);
        assert!(!k.is_empty());
        assert!(Field::Wrap.help().contains(&k), "{}", Field::Wrap.help());
        assert!(!Field::Wrap.help().contains("Alt+Z "));
    }

    fn s() -> Settings {
        Settings::from_config(&Config::default(), vec![])
    }

    fn goto(s: &mut Settings, f: Field) {
        s.sel = FIELDS.iter().position(|x| *x == f).unwrap();
    }

    #[test]
    fn los_campos_cubren_los_6_de_hoy_el_tema_y_no_molestar_con_claves_unicas() {
        let keys: Vec<_> = FIELDS.iter().map(|f| f.key()).collect();
        for k in [
            "cwd",
            "cmd",
            "socket",
            "session",
            "distro",
            "wrap_default_code",
            "theme",
            "dnd",
        ] {
            assert!(keys.contains(&k), "falta {k}");
        }
        let mut u = keys.clone();
        u.sort();
        u.dedup();
        assert_eq!(u.len(), FIELDS.len());
        // cada campo pertenece a un grupo y aparecen agrupados (contiguos) en orden
        let mut last = 0;
        for f in FIELDS {
            let g = Group::ALL.iter().position(|g| *g == f.group()).unwrap();
            assert!(g >= last, "{f:?} fuera de orden de grupo");
            last = g;
        }
        assert_eq!(Field::of_key("dnd"), Some(Field::Dnd));
        assert_eq!(Field::of_key("font_px"), None);
    }

    #[test]
    fn valores_iniciales_desde_la_config() {
        let cfg = Config {
            cmd: Some("bash".into()),
            theme: Some(ThemeId::VsCode),
            wrap_default_code: Some(true),
            dnd: Some(true),
            ..Default::default()
        };
        let m = Settings::from_config(&cfg, vec![]);
        assert_eq!(m.theme, ThemeId::VsCode);
        assert_eq!(m.text_of(Field::Cmd), Some("bash"));
        assert!(m.wrap && m.dnd);
        assert_eq!(m.text_of(Field::Socket), None);
    }

    #[test]
    fn validacion_de_texto() {
        assert_eq!(validate_text(Field::Cmd, "  bash  "), Ok("bash".into()));
        assert!(validate_text(Field::Cmd, "   ").is_err());
        assert!(validate_text(Field::Cmd, "a\nb").is_err());
        assert!(validate_text(Field::Cmd, "-x").is_err());
        assert!(validate_text(Field::Cwd, &"x".repeat(MAX_LEN + 1)).is_err());
        assert!(validate_text(Field::Cwd, r"C:\Users\ángel\proyecto uno").is_ok());
        assert!(validate_text(Field::Socket, "mi-socket_1").is_ok());
        for bad in ["a b", "a.b", "a:b", "#(rm)", "ñ"] {
            assert!(validate_text(Field::Session, bad).is_err(), "{bad}");
            assert!(validate_text(Field::Socket, bad).is_err(), "{bad}");
        }
        assert!(validate_text(Field::Distro, "Ubuntu 24.04").is_ok());
    }

    #[test]
    fn un_valor_invalido_no_se_guarda_ni_cierra_la_edicion() {
        let mut m = s();
        goto(&mut m, Field::Socket);
        assert!(m.begin_edit());
        m.insert("mal socket");
        let r = m.commit();
        assert!(r.is_err());
        assert!(m.edit.is_some(), "sigue editando");
        assert_eq!(m.text_of(Field::Socket), None, "nada guardado");
        assert!(matches!(&m.error, Some((Field::Socket, _))));
        // corregir y confirmar
        for _ in 0.."mal socket".len() {
            m.backspace();
        }
        assert!(m.error.is_none(), "al teclear se borra el error");
        m.insert("bueno");
        assert_eq!(
            m.commit(),
            Ok(Some((Field::Socket, SettingValue::Str("bueno".into()))))
        );
        assert!(m.edit.is_none());
        assert_eq!(m.text_of(Field::Socket), Some("bueno"));
    }

    #[test]
    fn confirmar_sin_cambios_no_guarda_y_esc_descarta() {
        let mut m = Settings::from_config(
            &Config {
                cmd: Some("bash".into()),
                ..Default::default()
            },
            vec![],
        );
        goto(&mut m, Field::Cmd);
        m.begin_edit();
        assert_eq!(m.commit(), Ok(None));
        m.begin_edit();
        m.insert("x");
        assert!(m.cancel_edit());
        assert_eq!(m.text_of(Field::Cmd), Some("bash"));
        assert!(!m.cancel_edit());
    }

    #[test]
    fn edicion_con_cursor_y_unicode() {
        let mut m = s();
        goto(&mut m, Field::Cwd);
        m.begin_edit();
        m.insert("añb");
        m.cursor_by(-1);
        m.insert("ñ");
        assert_eq!(m.edit.as_ref().unwrap().text, "aññb");
        m.cursor_home();
        m.delete();
        assert_eq!(m.edit.as_ref().unwrap().text, "ññb");
        m.backspace(); // al inicio: nada
        m.cursor_end();
        m.backspace();
        assert_eq!(m.edit.as_ref().unwrap().text, "ññ");
        let (a, b) = m.edit.as_ref().unwrap().split();
        assert_eq!((a, b), ("ññ", ""));
        m.insert("l1\nl2\t");
        assert_eq!(m.edit.as_ref().unwrap().text, "ññl1l2", "sin control");
        m.cursor_by(-100);
        assert_eq!(m.edit.as_ref().unwrap().cursor, 0);
        m.cursor_by(100);
        assert_eq!(m.edit.as_ref().unwrap().cursor, 6);
    }

    #[test]
    fn la_navegacion_se_detiene_en_los_extremos_y_se_bloquea_editando() {
        let mut m = s();
        m.move_sel(-1);
        assert_eq!(m.field(), Field::Theme);
        m.last();
        assert_eq!(m.field(), Field::Distro);
        m.move_sel(1);
        assert_eq!(m.field(), Field::Distro);
        m.first();
        m.move_sel(1);
        assert_eq!(m.field(), Field::Cmd);
        m.begin_edit();
        m.move_sel(1);
        m.last();
        assert_eq!(m.field(), Field::Cmd, "editando no se mueve el foco");
    }

    #[test]
    fn interruptores_y_tema() {
        let mut m = s();
        goto(&mut m, Field::Wrap);
        assert_eq!(m.toggle(), Some((Field::Wrap, SettingValue::Bool(true))));
        assert_eq!(m.toggle(), Some((Field::Wrap, SettingValue::Bool(false))));
        goto(&mut m, Field::Dnd);
        assert_eq!(m.activate(), Some((Field::Dnd, SettingValue::Bool(true))));
        goto(&mut m, Field::Cmd);
        assert_eq!(m.toggle(), None, "un campo de texto no se conmuta");
        assert_eq!(m.activate(), None);
        assert!(m.edit.is_some(), "Enter en un texto empieza a editar");

        let mut m = s();
        assert_eq!(m.set_theme(ThemeId::Dark), None);
        assert_eq!(
            m.step_theme(1),
            Some((Field::Theme, SettingValue::Str("light".into())))
        );
        assert_eq!(
            m.step_theme(1),
            Some((Field::Theme, SettingValue::Str("vscode".into())))
        );
        assert_eq!(
            m.step_theme(1),
            Some((Field::Theme, SettingValue::Str("clay".into())))
        );
        assert_eq!(
            m.step_theme(1),
            Some((Field::Theme, SettingValue::Str("earth".into())))
        );
        assert_eq!(m.theme, ThemeId::Earth);
        for (name, key) in [
            ("Man's Best Friend", "mans-best-friend"),
            ("DATA", "data"),
            ("Canciones de Teselia", "teselia"),
            ("MUSU", "musu"),
        ] {
            assert_eq!(
                m.step_theme(1),
                Some((Field::Theme, SettingValue::Str(key.into())))
            );
            assert_eq!(theme_label(m.theme), name);
            assert_eq!(agm_core::settings::theme_from_name(name), Some(m.theme));
        }
        assert_eq!(m.step_theme(1), None, "no da la vuelta");
        m.step_theme(-(ThemeId::ALL.len() as i32));
        assert_eq!(m.theme, ThemeId::Dark);
        assert_eq!(theme_label(ThemeId::Light), "Claro");
        assert_eq!(theme_label(ThemeId::Clay), "Arcilla");
        assert_eq!(theme_label(ThemeId::Earth), "Tierra");
    }

    #[test]
    fn los_avisos_del_archivo_se_retiran_al_corregir_ese_campo() {
        let (cfg, issues) = agm_core::settings::parse_config("theme = \"x\"\nfont_px = 99\n");
        assert_eq!(issues.len(), 2);
        let mut m = Settings::from_config(&cfg, issues);
        assert!(m.issue_for(Field::Theme).is_some());
        assert!(m.issue_for(Field::Cmd).is_none());
        m.set_theme(ThemeId::Light);
        assert!(m.issue_for(Field::Theme).is_none());
        assert_eq!(m.issues.len(), 1, "el de font_px (sin campo aquí) se queda");
        assert!(Field::of_key("hidden_patterns[1]").is_none());
    }

    #[test]
    fn recargar_conserva_el_foco_y_descarta_la_edicion() {
        let mut m = s();
        goto(&mut m, Field::Socket);
        m.begin_edit();
        m.insert("zz");
        m.reload(
            &Config {
                socket: Some("otro".into()),
                ..Default::default()
            },
            vec![],
        );
        assert!(m.edit.is_none());
        assert_eq!(m.field(), Field::Socket);
        assert_eq!(m.text_of(Field::Socket), Some("otro"));
    }

    #[test]
    fn campos_en_vivo_frente_a_los_de_proximo_arranque() {
        for f in [Field::Theme, Field::Cmd, Field::Wrap, Field::Dnd] {
            assert!(f.live(), "{f:?}");
        }
        for f in [Field::Cwd, Field::Socket, Field::Session, Field::Distro] {
            assert!(!f.live(), "{f:?}");
        }
    }

    /// R3 de la story: lo rechazado nunca llega al archivo; lo aceptado se guarda conservando comentarios y claves ajenas.
    #[test]
    fn guardar_lo_aceptado_conserva_el_archivo_y_lo_rechazado_no_lo_toca() {
        let dir = std::env::temp_dir().join(format!("agm-104-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(agm_core::settings::CONFIG_FILE);
        let original = "# mi config\nfont_px = 14 # zoom\nextra = \"x\"\n";
        std::fs::write(&path, original).unwrap();
        let (cfg, issues) = agm_core::settings::load_config_checked(&dir);
        let mut m = Settings::from_config(&cfg, issues);
        goto(&mut m, Field::Socket);
        m.begin_edit();
        m.insert("no valido!");
        assert!(m.commit().is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        for _ in 0..10 {
            m.backspace();
        }
        m.insert("mi_socket");
        let (f, v) = m.commit().unwrap().unwrap();
        agm_core::settings::save_setting(&dir, f.key(), &v).unwrap();
        let now = std::fs::read_to_string(&path).unwrap();
        assert!(now.contains("# mi config") && now.contains("font_px = 14 # zoom"));
        assert!(now.contains("extra = \"x\"") && now.contains("socket = \"mi_socket\""));
        let (cfg2, issues2) = agm_core::settings::load_config_checked(&dir);
        assert!(issues2.is_empty());
        assert_eq!(cfg2.socket.as_deref(), Some("mi_socket"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn story_158_confirmar_pegado_es_un_interruptor_de_terminales() {
        let mut m = s();
        assert!(
            m.paste_confirm,
            "por defecto se confirma el pegado multilínea"
        );
        assert_eq!(Field::of_key("paste_confirm"), Some(Field::PasteConfirm));
        assert_eq!(Field::PasteConfirm.kind(), Kind::Toggle);
        assert_eq!(Field::PasteConfirm.group(), Group::Terminals);
        goto(&mut m, Field::PasteConfirm);
        let ch = m.toggle().unwrap();
        assert_eq!(ch, (Field::PasteConfirm, SettingValue::Bool(false)));
        assert!(!m.toggle_of(Field::PasteConfirm));
    }

    #[test]
    fn story_114_ocultar_ignorados_y_patrones_en_el_formulario() {
        let mut m = s();
        assert!(m.hide_ignored, "por defecto se ocultan los ignorados");
        assert_eq!(m.text_of(Field::HiddenPatterns), None);
        goto(&mut m, Field::HideIgnored);
        let ch = m.toggle().unwrap();
        assert_eq!(ch, (Field::HideIgnored, SettingValue::Bool(false)));
        assert_eq!(Field::HideIgnored.key(), "hide_ignored");
        // patrones: lista separada por comas, validada con el mismo criterio que config.toml
        goto(&mut m, Field::HiddenPatterns);
        assert!(m.begin_edit());
        m.insert(" node_modules, *.log ,,node_modules");
        let ch = m.commit().unwrap().unwrap();
        assert_eq!(
            ch,
            (
                Field::HiddenPatterns,
                SettingValue::List(vec!["node_modules".into(), "*.log".into()])
            )
        );
        assert_eq!(
            m.text_of(Field::HiddenPatterns),
            Some("node_modules, *.log")
        );
        // inválido: se queda editando y no guarda
        assert!(m.begin_edit());
        m.insert(", {roto");
        let why = m.commit().unwrap_err();
        assert!(why.contains("{roto"), "{why}");
        assert!(m.edit.is_some());
        m.cancel_edit();
        // vaciar = sin patrones
        assert!(m.begin_edit());
        m.edit.as_mut().unwrap().text.clear();
        m.edit.as_mut().unwrap().cursor = 0;
        let ch = m.commit().unwrap().unwrap();
        assert_eq!(ch, (Field::HiddenPatterns, SettingValue::List(vec![])));
        assert_eq!(m.text_of(Field::HiddenPatterns), None);
        assert_eq!(parse_patterns("   ").unwrap(), Vec::<String>::new());
        let muchos = (0..=MAX_PATTERNS)
            .map(|i| format!("p{i}"))
            .collect::<Vec<_>>()
            .join(",");
        assert!(parse_patterns(&muchos).is_err());
    }

    #[test]
    fn story_114_valores_iniciales_y_avisos_de_patrones() {
        let cfg = Config {
            hide_ignored: Some(false),
            hidden_patterns: Some(vec!["a".into(), "b*".into()]),
            ..Default::default()
        };
        let mut m = Settings::from_config(
            &cfg,
            vec![ConfigIssue {
                key: "hidden_patterns[1]".into(),
                reason: "x".into(),
            }],
        );
        assert!(!m.hide_ignored);
        assert_eq!(m.text_of(Field::HiddenPatterns), Some("a, b*"));
        assert!(m.issue_for(Field::HiddenPatterns).is_some());
        goto(&mut m, Field::HiddenPatterns);
        m.begin_edit();
        m.insert(", c");
        m.commit().unwrap();
        assert!(
            m.issue_for(Field::HiddenPatterns).is_none(),
            "guardar uno válido retira el aviso"
        );
    }

    #[test]
    fn story_124_patrones_del_proyecto_activo() {
        let mut cfg = Config::default();
        cfg.projects.insert("/p/a".into(), vec!["*.log".into()]);
        let mut m = Settings::from_config(&cfg, vec![]);
        m.select(Field::ProjectPatterns);
        assert!(!m.begin_edit(), "sin proyecto activo no se edita");
        assert!(m.error.is_some());
        let ctx = ProjectCtx {
            name: "a".into(),
            save_key: "projects:/p/a".into(),
            fold: "/p/a".into(),
            path: "/p/a".into(),
        };
        m.set_project(Some(ctx.clone()), &cfg);
        assert_eq!(m.text_of(Field::ProjectPatterns), Some("*.log"));
        m.error = None;
        assert!(m.begin_edit());
        m.insert(", dist");
        let ch = m.commit().unwrap().unwrap();
        assert_eq!(
            ch,
            (
                Field::ProjectPatterns,
                SettingValue::List(vec!["*.log".into(), "dist".into()])
            )
        );
        assert_eq!(m.hidden_patterns, None, "no toca los globales");
        // inválido: se queda editando
        assert!(m.begin_edit());
        m.insert(", {roto");
        assert!(m.commit().is_err());
        m.cancel_edit();
        // otro proyecto: sin patrones propios
        m.set_project(
            Some(ProjectCtx {
                fold: "/p/b".into(),
                ..ctx
            }),
            &cfg,
        );
        assert_eq!(m.text_of(Field::ProjectPatterns), None);
    }
}
