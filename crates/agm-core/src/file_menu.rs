//! Modelo puro del menú «Archivo» y de los comandos de la paleta (story 44, FR-29/30/27, architecture §9.3).
//! Sin UI ni disco: filas del desplegable a partir de [`FolderBook`], navegación con teclado y filtro de comandos.
use crate::folders::FolderBook;
use crate::viewer::fold_key;

pub const OPEN_FOLDER: &str = "Abrir carpeta…";
pub const FAVORITES: &str = "Favoritas";
pub const RECENTS: &str = "Recientes";
pub const CLEAR_RECENTS: &str = "Borrar recientes";
pub const NO_FAVORITES: &str = "Sin favoritas";
pub const NO_RECENTS: &str = "Sin recientes";
pub const MISSING: &str = "no existe";
pub const NEW_TERMINAL: &str = "Nuevo terminal";
/// Story 52 (FR-37): acción visible para devolver la entrada a un terminal bloqueado (`Ctrl+Shift+R`).
pub const RECOVER_TERMINAL: &str = "Recuperar terminal";
/// Story 64 (FR-46, S122): abre la vista «Uso de IA y trabajo» (`Ctrl+Shift+U`).
pub const USAGE: &str = "Uso de IA y trabajo";
/// Story 104 (FR-83): abre la vista «Ajustes» (tema y `config.toml`); menú «Archivo» y paleta de comandos.
pub const SETTINGS: &str = "Ajustes";
pub const ANDROID: &str = "Desarrollo Android";
pub const AGCIA_REMOTE: &str = "AGCIA Remote";
/// Story 67 (FR-49): menú «Ayuda» (una sola fila por ahora, S131), rótulos de la barra y comando de ajuste de línea.
pub const FILE_LABEL: &str = "Archivo";
pub const HELP_LABEL: &str = "Ayuda";
pub const MANUAL: &str = "Manual de usuario";
pub const WRAP: &str = "Ajuste de línea";
pub const PIN_FOLDER: &str = "Fijar carpeta como favorita";
pub const UNPIN_FOLDER: &str = "Quitar carpeta como favorita";

/// Una fila del desplegable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Open,
    ClaudeHere,
    AntigravityHere,
    CodexHere,
    OpenCodeHere,
    /// «Recuperar terminal» (story 52): solo con un proyecto activo, como «Abrir Claude aquí».
    Recover,
    /// «Uso de IA y trabajo» (story 64): siempre visible, haya o no proyecto.
    Usage,
    /// «Ajustes» (story 104): siempre visible, haya o no proyecto.
    Settings,
    Android,
    Remote,
    Header(&'static str),
    /// Texto de sección vacía (no seleccionable).
    Empty(&'static str),
    Favorite(String),
    /// `fav` = también está fijada (se pinta ★ en vez de ☆).
    Recent {
        path: String,
        fav: bool,
    },
    ClearRecents,
}

impl Row {
    /// ¿Se puede llegar con las flechas y activar con Enter?
    pub fn selectable(&self) -> bool {
        !matches!(self, Row::Header(_) | Row::Empty(_))
    }
    /// Carpeta de la fila (favorita o reciente).
    pub fn path(&self) -> Option<&str> {
        match self {
            Row::Favorite(p) | Row::Recent { path: p, .. } => Some(p),
            _ => None,
        }
    }
}

/// Filas del menú: «Abrir carpeta…», «Abrir Claude aquí» (solo con un proyecto activo), Favoritas y Recientes con
/// «Borrar recientes» al final de esta última. `lists = false` (sesión efímera, sin almacén): solo las acciones.
pub fn rows(book: &FolderBook, claude_here: bool, lists: bool) -> Vec<Row> {
    let mut v = vec![Row::Open];
    if claude_here {
        v.push(Row::ClaudeHere);
        v.push(Row::AntigravityHere);
        v.push(Row::CodexHere);
        v.push(Row::OpenCodeHere);
        v.push(Row::Recover);
    }
    v.push(Row::Usage);
    v.push(Row::Settings);
    v.push(Row::Android);
    v.push(Row::Remote);
    if !lists {
        return v;
    }
    v.push(Row::Header(FAVORITES));
    if book.favorites.is_empty() {
        v.push(Row::Empty(NO_FAVORITES));
    }
    v.extend(book.favorites.iter().map(|f| Row::Favorite(f.path.clone())));
    v.push(Row::Header(RECENTS));
    if book.recents.is_empty() {
        v.push(Row::Empty(NO_RECENTS));
    }
    v.extend(book.recents.iter().map(|r| Row::Recent {
        path: r.path.clone(),
        fav: book.is_favorite(&r.path),
    }));
    if !book.recents.is_empty() {
        v.push(Row::ClearRecents);
    }
    v
}

/// Todas las carpetas que muestra el menú (favoritas y recientes), sin repetir la grafía: para el lote de existencia.
pub fn paths(rows: &[Row]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for p in rows.iter().filter_map(Row::path) {
        if !out.iter().any(|o| o == p) {
            out.push(p.to_string());
        }
    }
    out
}

/// ¿Es «la misma fila» tras reconstruir el menú? Una reciente sigue siéndolo aunque cambie su ★ (así la selección
/// no salta al fijar/quitar con Espacio).
pub fn same_row(a: &Row, b: &Row) -> bool {
    match (a, b) {
        (Row::Recent { path: x, .. }, Row::Recent { path: y, .. }) => x == y,
        _ => a == b,
    }
}

/// Primera fila seleccionable (la del foco inicial: «Abrir carpeta…»).
pub fn first(rows: &[Row]) -> usize {
    rows.iter().position(Row::selectable).unwrap_or(0)
}

/// Fila seleccionable siguiente (`delta` = 1) o anterior (`-1`); se detiene en los extremos (como la paleta).
pub fn step(rows: &[Row], sel: usize, delta: i32) -> usize {
    let mut i = sel as i64;
    loop {
        i += i64::from(delta);
        if i < 0 || i >= rows.len() as i64 {
            return sel;
        }
        if rows[i as usize].selectable() {
            return i as usize;
        }
    }
}

/// Nombre a mostrar de una carpeta: su último componente (con tildes y espacios); la raíz o el vacío, la ruta entera.
pub fn display_name(path: &str) -> String {
    let t = path.trim_end_matches(['/', '\\']);
    let name = t.rsplit(['/', '\\']).next().unwrap_or("");
    if name.is_empty() || name.ends_with(':') {
        path.to_string()
    } else {
        name.to_string()
    }
}

/// Acción del registro de atajos que la paleta puede ejecutar (story 108, FR-85, S217): una por cada entrada de
/// `shortcuts` con efecto propio (las teclas internas de un ámbito —mover la selección, `Ctrl+C` del árbol…— no son
/// comandos). Un `match` exhaustivo en la UI obliga a ejecutar todas (AC1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    FileMenu,
    OpenFolder,
    SearchFile,
    /// Story 140 (FR-96): panel «Buscar» en todo el proyecto (Ctrl+Shift+F).
    SearchProject,
    ToggleTree,
    CloseTab,
    DetachTab,
    NextTab,
    PrevTab,
    Usage,
    HelpMenu,
    ClaudeHere,
    SplitCols,
    SplitRows,
    ClosePane,
    Maximize,
    NextPane,
    PrevPane,
    Recover,
    ToggleWrap,
    ReloadTree,
    FontZoomIn,
    FontZoomOut,
    FontZoomReset,
    /// Story 115 (FR-91): renombrar la pestaña activa (`F2`).
    RenameTab,
    /// Story 130 (FR-95): buscar, reemplazar e ir a línea en el archivo del editor.
    FindInFile,
    ReplaceInFile,
    GotoLine,
    /// Story 132 (FR-100): comentar o descomentar las líneas de la selección.
    ToggleComment,
    /// Story 134 (FR-101): añadir un cursor en la siguiente coincidencia (Ctrl+D).
    SelectNext,
    /// Story 142 (FR-98): saltar al siguiente / anterior cambio de git del archivo (Alt+F5 / Alt+Mayús+F5).
    NextChange,
    PrevChange,
    /// Story 154 (FR-105): historial de sesiones de Claude del proyecto activo (Ctrl+Shift+A).
    SessionHistory,
    /// Story 165 (FR-107): enviar un prompt a varias sesiones elegidas por casillas (Ctrl+Shift+Q).
    SendToSessions,
}

impl Action {
    pub const ALL: [Action; 34] = [
        Action::ClaudeHere,
        Action::Recover,
        Action::SplitCols,
        Action::SplitRows,
        Action::ClosePane,
        Action::Maximize,
        Action::NextPane,
        Action::PrevPane,
        Action::SearchFile,
        Action::SearchProject,
        Action::ToggleTree,
        Action::ReloadTree,
        Action::ToggleWrap,
        Action::OpenFolder,
        Action::NextTab,
        Action::PrevTab,
        Action::CloseTab,
        Action::DetachTab,
        Action::FileMenu,
        Action::HelpMenu,
        Action::Usage,
        Action::FontZoomIn,
        Action::FontZoomOut,
        Action::FontZoomReset,
        Action::RenameTab,
        Action::FindInFile,
        Action::ReplaceInFile,
        Action::GotoLine,
        Action::ToggleComment,
        Action::SelectNext,
        Action::NextChange,
        Action::PrevChange,
        Action::SessionHistory,
        Action::SendToSessions,
    ];

    /// Id de la entrada del registro `shortcuts` (de ahí salen el atajo mostrado y el ámbito).
    pub fn id(self) -> &'static str {
        use crate::shortcuts as sc;
        match self {
            Action::FileMenu => sc::FILE_MENU,
            Action::OpenFolder => sc::OPEN_FOLDER,
            Action::SearchFile => "outside.search_file",
            Action::SearchProject => "outside.search_project",
            Action::ToggleTree => sc::TOGGLE_TREE,
            Action::CloseTab => "global.close_tab",
            Action::DetachTab => "global.detach_tab",
            Action::NextTab => "global.next_tab",
            Action::PrevTab => "global.prev_tab",
            Action::Usage => sc::USAGE,
            Action::HelpMenu => sc::HELP_MENU,
            Action::ClaudeHere => sc::CLAUDE_HERE,
            Action::SplitCols => "terminals.split_cols",
            Action::SplitRows => "terminals.split_rows",
            Action::ClosePane => "terminals.close_pane",
            Action::Maximize => "terminals.maximize",
            Action::NextPane => "terminals.next",
            Action::PrevPane => "terminals.prev",
            Action::Recover => sc::RECOVER,
            Action::ToggleWrap => sc::TOGGLE_WRAP,
            Action::ReloadTree => "tree.reload",
            Action::FontZoomIn => sc::FONT_ZOOM_IN,
            Action::FontZoomOut => sc::FONT_ZOOM_OUT,
            Action::FontZoomReset => sc::FONT_ZOOM_RESET,
            Action::RenameTab => sc::RENAME_TAB,
            Action::FindInFile => "editor.find",
            Action::ReplaceInFile => "editor.replace",
            Action::GotoLine => "editor.goto",
            Action::ToggleComment => "editor.comment",
            Action::SelectNext => "editor.select_next",
            Action::NextChange => "editor.diff_next",
            Action::PrevChange => "editor.diff_prev",
            Action::SessionHistory => sc::SESSION_HISTORY,
            Action::SendToSessions => sc::SEND_TO_SESSIONS,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Action::FileMenu => "Abrir el menú Archivo",
            Action::OpenFolder => "Abrir una carpeta como pestaña",
            Action::SearchFile => "Buscar archivo por nombre",
            Action::SearchProject => "Buscar en el proyecto",
            Action::ToggleTree => "Mostrar u ocultar el árbol",
            Action::CloseTab => "Cerrar la pestaña",
            Action::DetachTab => "Cerrar la pestaña sin terminar sus terminales",
            Action::NextTab => "Pestaña siguiente",
            Action::PrevTab => "Pestaña anterior",
            Action::Usage => "Abrir o cerrar Uso de IA y trabajo",
            Action::HelpMenu => "Abrir el menú Ayuda",
            Action::ClaudeHere => crate::empty::CLAUDE_HERE,
            Action::SplitCols => "Dividir en columnas",
            Action::SplitRows => "Dividir en filas",
            Action::ClosePane => "Cerrar el terminal enfocado",
            Action::Maximize => "Maximizar o restaurar el terminal",
            Action::NextPane => "Terminal siguiente",
            Action::PrevPane => "Terminal anterior",
            Action::Recover => RECOVER_TERMINAL,
            Action::ToggleWrap => WRAP,
            Action::ReloadTree => "Recargar el árbol",
            Action::FontZoomIn => "Ampliar la fuente",
            Action::FontZoomOut => "Reducir la fuente",
            Action::FontZoomReset => "Restablecer la fuente",
            Action::RenameTab => "Renombrar la pestaña",
            Action::FindInFile => "Buscar en el archivo",
            Action::ReplaceInFile => "Buscar y reemplazar en el archivo",
            Action::GotoLine => "Ir a la línea",
            Action::ToggleComment => "Comentar o descomentar las líneas",
            Action::SelectNext => "Seleccionar siguiente coincidencia",
            Action::NextChange => "Siguiente cambio",
            Action::PrevChange => "Cambio anterior",
            Action::SessionHistory => "Historial de sesiones (reanudar)",
            Action::SendToSessions => "Enviar prompt a varias sesiones…",
        }
    }

    /// ¿Tiene sentido ahora? (R88: la paleta nunca ejecuta algo sin su contexto.)
    pub fn enabled(self, c: &CmdCtx) -> bool {
        match self {
            Action::FileMenu
            | Action::OpenFolder
            | Action::Usage
            | Action::HelpMenu
            | Action::FontZoomIn
            | Action::FontZoomOut
            | Action::FontZoomReset
            | Action::SendToSessions => true,
            Action::SearchFile | Action::ToggleTree | Action::ReloadTree => {
                c.has_project && c.has_tree
            }
            Action::ClaudeHere
            | Action::Recover
            | Action::SplitCols
            | Action::SplitRows
            | Action::ClosePane
            | Action::CloseTab
            | Action::DetachTab
            | Action::RenameTab
            | Action::SessionHistory
            | Action::SearchProject => c.has_project,
            Action::NextTab | Action::PrevTab => c.tabs > 1,
            Action::Maximize => c.has_project && (c.panes > 1 || c.has_viewer),
            Action::NextPane | Action::PrevPane => c.has_project && c.panes > 1,
            Action::ToggleWrap
            | Action::FindInFile
            | Action::ReplaceInFile
            | Action::GotoLine
            | Action::ToggleComment
            | Action::SelectNext
            | Action::NextChange
            | Action::PrevChange => c.has_project && c.has_viewer,
        }
    }
}

/// Contexto con el que se decide qué comandos están disponibles al abrir la paleta (y al ejecutar uno).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CmdCtx {
    /// Pestaña de proyecto activa (no Panel/Manual/Ajustes…).
    pub has_project: bool,
    /// El proyecto tiene modelo de árbol de archivos.
    pub has_tree: bool,
    /// Hay un archivo abierto en el visor.
    pub has_viewer: bool,
    /// Pestañas abiertas.
    pub tabs: usize,
    /// Terminales de la pestaña activa.
    pub panes: usize,
    /// La carpeta activa ya es favorita.
    pub pinned: bool,
    /// Hay carpetas recientes.
    pub has_recents: bool,
    /// La app lleva helper embebido y puede instalarlo (story 110).
    pub has_helper: bool,
    /// «No molestar» está activo (story 112): el rótulo del comando refleja el estado.
    pub dnd: bool,
}

/// Comando de la paleta (fuente `Commands`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    /// Entrada del registro de atajos (story 108).
    Action(Action),
    NewTerminal,
    AntigravityHere,
    CodexHere,
    OpenCodeHere,
    ToggleFavorite,
    ClearRecents,
    /// Story 115 (FR-91): renombrar/renumerar el terminal enfocado (también doble clic en su fila).
    RenameTerminal,
    /// Story 104: «Ajustes» (siempre disponible).
    Settings,
    /// Story 108: «Tema: …» (aplica y guarda como en Ajustes).
    Theme(agm_theme::ThemeId),
    /// Story 110 (FR-87): instala o actualiza el helper de WSL con el embebido (nunca silencioso).
    UpdateHelper,
    /// Story 110: «Instalar hooks» de Claude (`agm-helper install-hooks`; copia `settings.json.agm-bak`).
    InstallHooks,
    /// Story 111 (FR-86): «Diagnóstico» — abre `agm.log` en el editor (solo lectura), abre su carpeta o copia las versiones.
    DiagOpenLog,
    DiagOpenFolder,
    DiagCopyInfo,
    /// Story 176: compilaciones y capacidad efectiva por agente, incluso sin proyecto.
    DiagAgents,
    /// Story 112 (FR-88): alterna «No molestar» (siempre disponible).
    ToggleDnd,
    /// Story 142 (FR-98): «Ver cambios» del archivo abierto (diff unificado de solo lectura contra `HEAD`).
    ViewChanges,
    /// Story 179: revisión del proyecto, incluso sin archivo abierto.
    GitReview,
    /// Story 189: sin carpeta explica cómo abrir el proyecto Android.
    Android,
    /// Story 196: muestra los requisitos del acceso remoto desde Android.
    Remote,
    /// Story 180: recorre permisos, errores y preguntas desde cualquier pestaña.
    NextAttention,
    /// Story 144 (FR-99): muestra u oculta la vista previa de Markdown del archivo abierto.
    MdPreview,
    /// Story 156 (FR-106): inserta la plantilla de prompt n.º `i` (índice en `Library::prompts_for` del proyecto activo).
    Prompt(u16),
    /// Story 162 (FR-110): ejecuta la tarea n.º `i` (índice en las tareas de `.agcia/tasks.toml` del proyecto activo).
    Task(u16),
    /// Story 163 (FR-111): guarda el layout de paneles de la pestaña activa como plantilla.
    SaveLayout,
    /// Story 163 (FR-111): aplica la plantilla de layout n.º `i` (índice en `Library::layouts_for` del proyecto activo).
    ApplyLayout(u16),
}

impl Cmd {
    pub fn enabled(self, c: &CmdCtx) -> bool {
        match self {
            Cmd::Action(a) => a.enabled(c),
            Cmd::NewTerminal
            | Cmd::AntigravityHere
            | Cmd::CodexHere
            | Cmd::OpenCodeHere
            | Cmd::ToggleFavorite
            | Cmd::GitReview
            | Cmd::Task(_)
            | Cmd::ApplyLayout(_) => c.has_project,
            Cmd::ViewChanges | Cmd::MdPreview => c.has_project && c.has_viewer,
            Cmd::RenameTerminal => c.has_project && c.panes > 1,
            // sin terminal activo (Panel, Ajustes, pestaña sin paneles) el comando queda visible pero deshabilitado
            Cmd::Prompt(_) | Cmd::SaveLayout => c.has_project && c.panes >= 1,
            Cmd::ClearRecents => c.has_recents,
            Cmd::Settings
            | Cmd::Android
            | Cmd::Remote
            | Cmd::NextAttention
            | Cmd::Theme(_)
            | Cmd::ToggleDnd
            | Cmd::DiagOpenLog
            | Cmd::DiagOpenFolder
            | Cmd::DiagAgents
            | Cmd::DiagCopyInfo => true,
            Cmd::UpdateHelper | Cmd::InstallHooks => c.has_helper,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CmdItem {
    pub cmd: Cmd,
    pub label: String,
    /// Atajo del comando (de la tabla efectiva de `shortcuts`, con las reasignaciones de la story 107; vacío si no tiene).
    pub hint: String,
    /// Deshabilitado = visible pero sin efecto (AC3).
    pub enabled: bool,
}

/// Rótulos del comando «No molestar» (story 112): acción que hará según el estado.
pub const DND_ON: &str = "Activar No molestar (silenciar avisos de Windows)";
pub const DND_OFF: &str = "Desactivar No molestar (volver a recibir avisos)";

/// Rótulo del comando «Renombrar terminal» (story 115).
pub const RENAME_TERMINAL: &str = "Renombrar el terminal enfocado";
/// Story 142 (FR-98): comando de la paleta sin atajo propio.
pub const VIEW_CHANGES: &str = "Ver cambios del archivo (diff)";
pub const GIT_REVIEW: &str = "Revisar cambios Git del proyecto";
pub const NEXT_ATTENTION: &str = "Ir a la siguiente sesión que requiere atención";
/// Story 144 (FR-99): comando de la paleta; su atajo (Ctrl+Shift+V en el editor) es `editor.md_preview`.
pub const MD_PREVIEW: &str = "Vista previa de Markdown";

/// Rótulos de los comandos del helper (story 110).
pub const UPDATE_HELPER: &str = "Actualizar helper de WSL";
pub const INSTALL_HOOKS_CMD: &str =
    "Instalar hooks (Claude, Antigravity, Codex, Gemini y OpenCode)";
/// Rótulos de «Diagnóstico» (story 111): menú Ayuda y paleta.
pub const DIAG_OPEN_LOG: &str = "Diagnóstico: abrir log";
pub const DIAG_OPEN_FOLDER: &str = "Diagnóstico: abrir carpeta del log";
pub const DIAG_COPY_INFO: &str = "Diagnóstico: copiar información";
pub const DIAG_AGENTS: &str = "Diagnóstico: estado de los agentes";

/// Prefijo de los comandos de plantilla de prompt (story 156): «plantilla: <nombre>».
pub const PROMPT_PREFIX: &str = "plantilla: ";
/// Prefijo de los comandos de tarea por proyecto (story 162, FR-110): «tarea: <nombre>».
pub const TASK_PREFIX: &str = "tarea: ";
/// Story 163 (FR-111): guardar y aplicar plantillas de layout.
pub const SAVE_LAYOUT: &str = "Guardar layout como plantilla";
pub const LAYOUT_PREFIX: &str = "Aplicar plantilla de layout: ";

/// Comandos de plantilla de prompt (story 156), uno por nombre y en el mismo orden que `Library::prompts_for`: `Cmd::Prompt(i)`.
/// Se acotan a `u16::MAX` (el tope de la biblioteca es 500).
pub fn prompt_commands(names: &[String], ctx: &CmdCtx) -> Vec<CmdItem> {
    names
        .iter()
        .take(usize::from(u16::MAX))
        .enumerate()
        .map(|(i, n)| {
            let cmd = Cmd::Prompt(i as u16);
            CmdItem {
                cmd,
                label: format!("{PROMPT_PREFIX}{n}"),
                hint: String::new(),
                enabled: cmd.enabled(ctx),
            }
        })
        .collect()
}

/// Comandos de tarea por proyecto (story 162, FR-110), uno por tarea y en el mismo orden que `tasks.toml`: `Cmd::Task(i)`.
pub fn task_commands(tasks: &[crate::tasks::Task], ctx: &CmdCtx) -> Vec<CmdItem> {
    tasks
        .iter()
        .take(usize::from(u16::MAX))
        .enumerate()
        .map(|(i, t)| {
            let cmd = Cmd::Task(i as u16);
            CmdItem {
                cmd,
                label: format!("{TASK_PREFIX}{}", t.name),
                hint: t.key.as_ref().map(|k| k.display()).unwrap_or_default(),
                enabled: cmd.enabled(ctx),
            }
        })
        .collect()
}

/// Comandos de plantilla de layout (story 163, FR-111), uno por nombre y en el mismo orden que `Library::layouts_for`:
/// `Cmd::ApplyLayout(i)`.
pub fn layout_commands(names: &[String], ctx: &CmdCtx) -> Vec<CmdItem> {
    names
        .iter()
        .take(usize::from(u16::MAX))
        .enumerate()
        .map(|(i, n)| {
            let cmd = Cmd::ApplyLayout(i as u16);
            CmdItem {
                cmd,
                label: format!("{LAYOUT_PREFIX}{n}"),
                hint: String::new(),
                enabled: cmd.enabled(ctx),
            }
        })
        .collect()
}

/// Rótulo de «Tema: …» (story 108).
pub fn theme_label(id: agm_theme::ThemeId) -> &'static str {
    match id {
        agm_theme::ThemeId::Light => "Tema: Claro",
        agm_theme::ThemeId::VsCode => "Tema: VS Code",
        agm_theme::ThemeId::Clay => "Tema: Arcilla",
        agm_theme::ThemeId::Earth => "Tema: Tierra",
        agm_theme::ThemeId::MansBestFriend => "Tema: Man's Best Friend",
        agm_theme::ThemeId::Data => "Tema: DATA",
        agm_theme::ThemeId::Teselia => "Tema: Canciones de Teselia",
        agm_theme::ThemeId::Musu => "Tema: MUSU",
        _ => "Tema: Oscuro",
    }
}

/// Todos los comandos: los del registro con acción, los de proyecto y los temas. Cada uno con su `enabled` según `ctx`.
pub fn commands(ctx: &CmdCtx) -> Vec<CmdItem> {
    use crate::shortcuts as sc;
    let item = |cmd: Cmd, label: &str, hint: String| CmdItem {
        cmd,
        label: label.to_string(),
        hint,
        enabled: cmd.enabled(ctx),
    };
    let mut v: Vec<CmdItem> = Action::ALL
        .iter()
        .map(|a| item(Cmd::Action(*a), a.label(), sc::effective(a.id())))
        .collect();
    v.push(item(Cmd::NewTerminal, NEW_TERMINAL, String::new()));
    v.push(item(
        Cmd::AntigravityHere,
        crate::empty::ANTIGRAVITY_HERE,
        String::new(),
    ));
    v.push(item(
        Cmd::CodexHere,
        crate::empty::CODEX_HERE,
        String::new(),
    ));
    v.push(item(
        Cmd::OpenCodeHere,
        crate::empty::OPENCODE_HERE,
        String::new(),
    ));
    v.push(item(
        Cmd::ToggleFavorite,
        if ctx.pinned { UNPIN_FOLDER } else { PIN_FOLDER },
        String::new(),
    ));
    v.push(item(Cmd::ClearRecents, CLEAR_RECENTS, String::new()));
    v.push(item(Cmd::RenameTerminal, RENAME_TERMINAL, String::new()));
    v.push(item(Cmd::SaveLayout, SAVE_LAYOUT, String::new()));
    v.push(item(Cmd::ViewChanges, VIEW_CHANGES, String::new()));
    v.push(item(Cmd::GitReview, GIT_REVIEW, String::new()));
    v.push(item(Cmd::Android, ANDROID, String::new()));
    v.push(item(Cmd::Remote, AGCIA_REMOTE, String::new()));
    v.push(item(Cmd::NextAttention, NEXT_ATTENTION, String::new()));
    v.push(item(
        Cmd::MdPreview,
        MD_PREVIEW,
        sc::effective("editor.md_preview"),
    ));
    v.push(item(Cmd::Settings, SETTINGS, String::new()));
    v.push(item(Cmd::UpdateHelper, UPDATE_HELPER, String::new()));
    v.push(item(Cmd::InstallHooks, INSTALL_HOOKS_CMD, String::new()));
    v.push(item(Cmd::DiagOpenLog, DIAG_OPEN_LOG, String::new()));
    v.push(item(Cmd::DiagOpenFolder, DIAG_OPEN_FOLDER, String::new()));
    v.push(item(Cmd::DiagAgents, DIAG_AGENTS, String::new()));
    v.push(item(Cmd::DiagCopyInfo, DIAG_COPY_INFO, String::new()));
    v.push(item(
        Cmd::ToggleDnd,
        if ctx.dnd { DND_OFF } else { DND_ON },
        String::new(),
    ));
    for id in agm_theme::ThemeId::ALL {
        v.push(item(Cmd::Theme(id), theme_label(id), String::new()));
    }
    v
}

/// ¿La consulta de la paleta pide comandos (empieza por `>`)?
pub fn is_command_query(q: &str) -> bool {
    q.starts_with('>')
}

/// Puntuación difusa pura: `None` si las letras de `query` no aparecen en orden en `label` (sin distinguir mayúsculas ni
/// acentos; los espacios de la consulta no cuentan). Más alta = mejor: bonus por letras consecutivas, por inicio de
/// palabra y por empezar la etiqueta; penaliza lo que se salta antes de la primera letra.
pub fn fuzzy_score(label: &str, query: &str) -> Option<i32> {
    let q = fold_key(query, true);
    if q.is_empty() {
        return Some(0);
    }
    let l = fold_key(label, false);
    let (mut qi, mut score, mut prev_match, mut first) = (0usize, 0i32, false, None);
    for (i, ch) in l.iter().enumerate() {
        if qi < q.len() && *ch == q[qi] {
            score += 1;
            if prev_match {
                score += 8;
            }
            if i == 0 || !l[i - 1].is_alphanumeric() {
                score += 10;
            }
            first.get_or_insert(i);
            prev_match = true;
            qi += 1;
        } else {
            prev_match = false;
        }
    }
    if qi < q.len() {
        return None;
    }
    Some(score - first.unwrap_or(0).min(20) as i32)
}

/// Índices de los comandos que casan con la consulta (sin el `>` inicial), de mejor a peor puntuación; los habilitados
/// primero. Consulta vacía = todos en su orden. Sin tope: la paleta desplaza la lista.
pub fn filter(items: &[CmdItem], query: &str) -> Vec<usize> {
    let q = query.strip_prefix('>').unwrap_or(query);
    let mut v: Vec<(usize, i32)> = items
        .iter()
        .enumerate()
        .filter_map(|(i, it)| fuzzy_score(&it.label, q).map(|s| (i, s)))
        .collect();
    v.sort_by_key(|(i, s)| {
        (
            !items[*i].enabled,
            std::cmp::Reverse(*s),
            // empate: la etiqueta más corta primero (solo con consulta; vacía conserva el orden del registro)
            if q.is_empty() {
                0
            } else {
                items[*i].label.chars().count()
            },
            *i,
        )
    });
    v.into_iter().map(|(i, _)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> FolderBook {
        let mut b = FolderBook::default();
        b.touch("/home/u/a", 1);
        b.touch("/home/u/b", 2);
        b.pin("/home/u/a");
        b.pin("/home/u/fija");
        b
    }

    #[test]
    fn comandos_de_plantilla_story_156() {
        let names = vec!["Revisar".to_string(), "Explicar".to_string()];
        let con = CmdCtx {
            has_project: true,
            panes: 1,
            ..Default::default()
        };
        let v = prompt_commands(&names, &con);
        assert_eq!(v.len(), 2);
        assert_eq!(v[1].cmd, Cmd::Prompt(1));
        assert_eq!(v[1].label, "plantilla: Explicar");
        assert!(v.iter().all(|i| i.enabled));
        // sin terminal activo (Panel/Ajustes/sin paneles): deshabilitados
        for sin in [
            CmdCtx::default(),
            CmdCtx {
                has_project: true,
                panes: 0,
                ..Default::default()
            },
        ] {
            assert!(prompt_commands(&names, &sin).iter().all(|i| !i.enabled));
        }
        // la consulta «plantilla:» filtra solo estas entradas
        let f = filter(&v, "plantilla: expl");
        assert_eq!(f, vec![1]);
    }

    #[test]
    fn comandos_de_tarea_story_162() {
        let p = crate::tasks::parse(
            b"[[task]]\nname='dev'\ncommand='pnpm dev'\nkey='Ctrl+Shift+F5'\n[[task]]\nname='test'\ncommand='pnpm test'\n",
            &[],
        );
        let con = CmdCtx {
            has_project: true,
            ..Default::default()
        };
        let v = task_commands(&p.tasks, &con);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].cmd, Cmd::Task(0));
        assert_eq!(v[0].label, "tarea: dev");
        assert_eq!(v[0].hint, "Ctrl+Shift+F5");
        assert_eq!(v[1].cmd, Cmd::Task(1));
        assert_eq!(v[1].label, "tarea: test");
        assert_eq!(v[1].hint, "");
        assert!(v.iter().all(|i| i.enabled));
        assert!(task_commands(&p.tasks, &CmdCtx::default())
            .iter()
            .all(|i| !i.enabled));
        let f = filter(&v, "tarea: dev");
        assert_eq!(f, vec![0]);
    }

    #[test]
    fn comandos_de_layout_story_163() {
        let con = CmdCtx {
            has_project: true,
            panes: 1,
            ..Default::default()
        };
        let all = commands(&con);
        let save = find(&all, Cmd::SaveLayout);
        assert_eq!(save.label, SAVE_LAYOUT);
        assert!(save.enabled);
        assert!(!find(&commands(&CmdCtx::default()), Cmd::SaveLayout).enabled);
        assert!(
            !find(
                &commands(&CmdCtx {
                    has_project: true,
                    panes: 0,
                    ..Default::default()
                }),
                Cmd::SaveLayout
            )
            .enabled
        );

        let names = vec!["Dev 2x1".to_string(), "Solo bash".to_string()];
        let v = layout_commands(&names, &con);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].cmd, Cmd::ApplyLayout(0));
        assert_eq!(v[0].label, "Aplicar plantilla de layout: Dev 2x1");
        assert_eq!(v[1].cmd, Cmd::ApplyLayout(1));
        assert!(v.iter().all(|i| i.enabled));
        assert!(layout_commands(&names, &CmdCtx::default())
            .iter()
            .all(|i| !i.enabled));
        assert_eq!(filter(&v, "layout dev"), vec![0]);
        assert_eq!(filter(&v, "aplicar solo"), vec![1]);
    }

    #[test]
    fn filas_del_menu_en_orden_y_con_secciones() {
        let r = rows(&book(), true, true);
        assert_eq!(r[0], Row::Open);
        assert_eq!(r[1], Row::ClaudeHere);
        assert_eq!(r[2], Row::AntigravityHere);
        assert_eq!(r[3], Row::CodexHere);
        assert_eq!(r[4], Row::OpenCodeHere);
        assert_eq!(r[5], Row::Recover);
        assert_eq!(r[6], Row::Usage);
        assert_eq!(r[7], Row::Settings);
        assert_eq!(r[8], Row::Android);
        assert_eq!(r[9], Row::Remote);
        assert_eq!(r[10], Row::Header(FAVORITES));
        assert_eq!(r[11], Row::Favorite("/home/u/a".into()));
        assert_eq!(r[12], Row::Favorite("/home/u/fija".into()));
        assert_eq!(r[13], Row::Header(RECENTS));
        // MRU: b primero; a es favorita
        assert_eq!(
            r[14],
            Row::Recent {
                path: "/home/u/b".into(),
                fav: false
            }
        );
        assert_eq!(
            r[15],
            Row::Recent {
                path: "/home/u/a".into(),
                fav: true
            }
        );
        assert_eq!(r[16], Row::ClearRecents);
        assert_eq!(r.len(), 17);
        // sin proyecto activo no hay «Abrir <agente> aquí»
        assert!(!rows(&book(), false, true).contains(&Row::ClaudeHere));
        assert!(!rows(&book(), false, true).contains(&Row::AntigravityHere));
        assert!(!rows(&book(), false, true).contains(&Row::CodexHere));
        assert!(!rows(&book(), false, true).contains(&Row::OpenCodeHere));
        assert!(!rows(&book(), false, true).contains(&Row::Recover));
        // «Uso de IA y trabajo» (story 64) no depende de ningún proyecto
        assert!(rows(&book(), false, true).contains(&Row::Usage));
        // «Ajustes» (story 104) tampoco
        assert!(rows(&book(), false, true).contains(&Row::Settings));
    }

    #[test]
    fn sin_almacen_solo_hay_acciones() {
        assert_eq!(
            rows(&book(), true, false),
            vec![
                Row::Open,
                Row::ClaudeHere,
                Row::AntigravityHere,
                Row::CodexHere,
                Row::OpenCodeHere,
                Row::Recover,
                Row::Usage,
                Row::Settings,
                Row::Android,
                Row::Remote,
            ]
        );
    }

    #[test]
    fn una_reciente_sigue_siendo_la_misma_fila_al_cambiar_su_estrella() {
        let a = Row::Recent {
            path: "/x".into(),
            fav: false,
        };
        assert!(same_row(
            &a,
            &Row::Recent {
                path: "/x".into(),
                fav: true
            }
        ));
        assert!(!same_row(
            &a,
            &Row::Recent {
                path: "/y".into(),
                fav: false
            }
        ));
        assert!(!same_row(&Row::Favorite("/x".into()), &a));
    }

    #[test]
    fn secciones_vacias_y_sin_borrar_recientes() {
        let r = rows(&FolderBook::default(), false, true);
        assert_eq!(
            r,
            vec![
                Row::Open,
                Row::Usage,
                Row::Settings,
                Row::Android,
                Row::Remote,
                Row::Header(FAVORITES),
                Row::Empty(NO_FAVORITES),
                Row::Header(RECENTS),
                Row::Empty(NO_RECENTS)
            ]
        );
        assert_eq!(r.iter().filter(|x| x.selectable()).count(), 5);
    }

    #[test]
    fn la_navegacion_salta_cabeceras_y_se_detiene_en_los_extremos() {
        let r = rows(&book(), true, true);
        assert_eq!(first(&r), 0);
        assert_eq!(step(&r, 0, 1), 1);
        assert_eq!(step(&r, 9, 1), 11, "salta la cabecera «Favoritas»");
        assert_eq!(step(&r, 12, 1), 14, "salta la cabecera «Recientes»");
        assert_eq!(step(&r, 16, 1), 16, "no da la vuelta");
        assert_eq!(step(&r, 11, -1), 9);
        assert_eq!(step(&r, 0, -1), 0);
        let v = rows(&FolderBook::default(), false, true);
        assert_eq!(
            step(&v, 4, 1),
            4,
            "«AGCIA Remote» es la última acción de este menú"
        );
    }

    #[test]
    fn nombre_a_mostrar_es_el_ultimo_componente() {
        assert_eq!(display_name("/home/u/mi proyecto"), "mi proyecto");
        assert_eq!(display_name(r"C:\Users\angel\canción\"), "canción");
        assert_eq!(display_name(r"\\wsl.localhost\Ubuntu\home\u\p"), "p");
        assert_eq!(display_name("/"), "/");
        assert_eq!(display_name(r"C:\"), r"C:\");
    }

    #[test]
    fn rutas_del_lote_sin_repetidos() {
        let mut b = book();
        b.touch("/home/u/a", 5);
        let p = paths(&rows(&b, false, true));
        assert_eq!(
            p,
            vec![
                "/home/u/a".to_string(),
                "/home/u/fija".to_string(),
                "/home/u/b".to_string()
            ]
        );
    }

    fn full() -> CmdCtx {
        CmdCtx {
            has_project: true,
            has_tree: true,
            has_viewer: true,
            tabs: 3,
            panes: 2,
            pinned: false,
            has_recents: true,
            has_helper: true,
            dnd: false,
        }
    }

    fn find(v: &[CmdItem], c: Cmd) -> &CmdItem {
        v.iter().find(|i| i.cmd == c).expect("comando")
    }

    #[test]
    fn todo_el_registro_con_accion_esta_en_la_paleta_con_su_atajo_y_es_ejecutable() {
        // AC1: cada `Action` apunta a una entrada real del registro, con su atajo, y aparece habilitada con contexto completo.
        let v = commands(&full());
        let mut ids = std::collections::HashSet::new();
        for a in Action::ALL {
            let sc =
                crate::shortcuts::get(a.id()).unwrap_or_else(|| panic!("{} no existe", a.id()));
            assert!(ids.insert(a.id()), "id repetido {}", a.id());
            let it = find(&v, Cmd::Action(a));
            assert_eq!(it.hint, sc.keys, "{a:?}");
            assert!(it.enabled, "{a:?} deshabilitada con contexto completo");
            assert!(!it.label.is_empty());
        }
        assert_eq!(ids.len(), Action::ALL.len());
        // tras la 105: el zoom de fuente también es comando
        for z in [
            crate::shortcuts::FONT_ZOOM_IN,
            crate::shortcuts::FONT_ZOOM_OUT,
            crate::shortcuts::FONT_ZOOM_RESET,
        ] {
            assert!(ids.contains(z), "{z} sin comando");
        }
        let n_actions = v.iter().filter(|i| matches!(i.cmd, Cmd::Action(_))).count();
        assert_eq!(n_actions, Action::ALL.len());
        assert!(
            v.iter().all(|i| i.enabled),
            "con todo el contexto no hay deshabilitados"
        );
    }

    #[test]
    fn buscar_en_el_proyecto_es_comando_con_su_atajo_y_pide_proyecto() {
        // Story 140: «Buscar en el proyecto» (Ctrl+Shift+F) solo con una pestaña de proyecto activa.
        let it = find(&commands(&full()), Cmd::Action(Action::SearchProject)).clone();
        assert_eq!(it.label, "Buscar en el proyecto");
        assert_eq!(it.hint, "Ctrl+Shift+F");
        assert!(it.enabled);
        let sin = CmdCtx::default();
        assert!(!find(&commands(&sin), Cmd::Action(Action::SearchProject)).enabled);
    }

    #[test]
    fn la_paleta_ofrece_todos_los_temas_y_son_siempre_ejecutables() {
        // AC2
        let v = commands(&CmdCtx::default());
        let r: Vec<&str> = filter(&v, "tema")
            .into_iter()
            .map(|i| v[i].label.as_str())
            .collect();
        let n = agm_theme::ThemeId::ALL.len();
        assert!(r.len() >= n, "{r:?}");
        let r = &r[..n];
        for l in [
            "Tema: Oscuro",
            "Tema: Claro",
            "Tema: VS Code",
            "Tema: Arcilla",
            "Tema: Tierra",
            "Tema: Man's Best Friend",
            "Tema: DATA",
            "Tema: Canciones de Teselia",
            "Tema: MUSU",
        ] {
            assert!(r.contains(&l), "{l}");
        }
        for id in agm_theme::ThemeId::ALL {
            assert!(find(&v, Cmd::Theme(id)).enabled);
        }
    }

    #[test]
    fn siguiente_sesion_se_encuentra_desde_panel_y_proyecto() {
        for ctx in [CmdCtx::default(), full()] {
            let items = commands(&ctx);
            let found = &items[filter(&items, "siguiente sesi")[0]];
            assert_eq!(found.cmd, Cmd::NextAttention);
            assert_eq!(found.label, NEXT_ATTENTION);
            assert!(found.enabled);
        }
    }

    #[test]
    fn android_disponible_con_y_sin_proyecto() {
        for ctx in [CmdCtx::default(), full()] {
            let items = commands(&ctx);
            let android = &items[filter(&items, "android")[0]];
            assert_eq!(android.cmd, Cmd::Android);
            assert!(android.enabled);
        }
    }

    #[test]
    fn remote_se_abre_desde_archivo_y_la_paleta() {
        for (ctx, has_project) in [(CmdCtx::default(), false), (full(), true)] {
            assert!(rows(&book(), has_project, true).contains(&Row::Remote));
            let items = commands(&ctx);
            let remote = &items[filter(&items, "agcia remote")[0]];
            assert_eq!(remote.cmd, Cmd::Remote);
            assert_eq!(remote.label, AGCIA_REMOTE);
            assert!(remote.enabled);
        }
    }

    #[test]
    fn revisar_cambios_git_solo_requiere_proyecto() {
        let ctx = CmdCtx {
            has_project: true,
            ..CmdCtx::default()
        };
        let v = commands(&ctx);
        assert_eq!(find(&v, Cmd::GitReview).label, GIT_REVIEW);
        assert!(find(&v, Cmd::GitReview).enabled);
        assert!(!find(&v, Cmd::ViewChanges).enabled);
        assert!(!find(&commands(&CmdCtx::default()), Cmd::GitReview).enabled);
    }

    #[test]
    fn ver_cambios_requiere_visor_y_esta_en_la_paleta() {
        let c = CmdCtx {
            has_project: true,
            has_viewer: true,
            ..CmdCtx::default()
        };
        assert!(find(&commands(&c), Cmd::ViewChanges).enabled);
        assert_eq!(find(&commands(&c), Cmd::ViewChanges).label, VIEW_CHANGES);
        assert!(!find(&commands(&CmdCtx::default()), Cmd::ViewChanges).enabled);
        for a in [Action::NextChange, Action::PrevChange] {
            assert!(!a.enabled(&CmdCtx::default()) && a.enabled(&c));
        }
    }

    #[test]
    fn vista_previa_md_requiere_visor_y_esta_en_la_paleta() {
        let c = CmdCtx {
            has_project: true,
            has_viewer: true,
            ..CmdCtx::default()
        };
        let all = commands(&c);
        let it = find(&all, Cmd::MdPreview);
        assert!(it.enabled);
        assert_eq!(it.label, MD_PREVIEW);
        assert!(!find(&commands(&CmdCtx::default()), Cmd::MdPreview).enabled);
    }

    #[test]
    fn los_de_contexto_no_disponible_salen_deshabilitados_pero_visibles() {
        // AC3 y R88: sin contexto, todo lo que necesita proyecto/visor/varios terminales está deshabilitado y nada se oculta.
        let none = commands(&CmdCtx::default());
        assert_eq!(none.len(), commands(&full()).len(), "se muestran todos");
        for it in &none {
            let always = matches!(
                it.cmd,
                Cmd::Settings
                    | Cmd::Android
                    | Cmd::Remote
                    | Cmd::NextAttention
                    | Cmd::ToggleDnd
                    | Cmd::DiagOpenLog
                    | Cmd::DiagOpenFolder
                    | Cmd::DiagAgents
                    | Cmd::DiagCopyInfo
                    | Cmd::Theme(_)
                    | Cmd::Action(
                        Action::FileMenu
                            | Action::OpenFolder
                            | Action::Usage
                            | Action::HelpMenu
                            | Action::FontZoomIn
                            | Action::FontZoomOut
                            | Action::FontZoomReset
                            | Action::SendToSessions
                    )
            );
            assert_eq!(it.enabled, always, "{}", it.label);
            // `enabled` del ítem coincide con la regla pura que usa la UI para volver a comprobar al ejecutar
            assert_eq!(it.cmd.enabled(&CmdCtx::default()), it.enabled);
        }
        let c = CmdCtx {
            has_viewer: false,
            panes: 1,
            ..full()
        };
        let v = commands(&c);
        assert!(!find(&v, Cmd::Action(Action::ToggleWrap)).enabled);
        assert!(!find(&v, Cmd::Action(Action::Maximize)).enabled);
        assert!(find(&v, Cmd::Action(Action::SplitCols)).enabled);
        let c_viewer_only = CmdCtx {
            has_viewer: true,
            panes: 1,
            ..full()
        };
        assert!(find(&commands(&c_viewer_only), Cmd::Action(Action::Maximize)).enabled);
        let c = CmdCtx {
            has_recents: false,
            pinned: true,
            ..full()
        };
        let v = commands(&c);
        assert!(!find(&v, Cmd::ClearRecents).enabled);
        assert_eq!(find(&v, Cmd::ToggleFavorite).label, UNPIN_FOLDER);
        assert_eq!(
            find(&commands(&full()), Cmd::ToggleFavorite).label,
            PIN_FOLDER
        );
        assert_eq!(find(&commands(&full()), Cmd::ToggleDnd).label, DND_ON);
        let c = CmdCtx {
            dnd: true,
            ..full()
        };
        assert_eq!(find(&commands(&c), Cmd::ToggleDnd).label, DND_OFF);
        // los deshabilitados van detrás de los habilitados al listar
        let order = filter(&none, "");
        let first_off = order.iter().position(|i| !none[*i].enabled).unwrap();
        assert!(order[first_off..].iter().all(|i| !none[*i].enabled));
    }

    #[test]
    fn el_menu_ayuda_tiene_su_rotulo_su_unica_fila_y_sus_atajos_registrados() {
        use crate::shortcuts::{self as sc, Scope};
        assert_eq!(
            (FILE_LABEL, HELP_LABEL, MANUAL),
            ("Archivo", "Ayuda", "Manual de usuario")
        );
        // F1 y Alt+H solo fuera del terminal (S127; story 106: F1 ya no se consume dentro del terminal, S221)
        assert_eq!(
            sc::get(sc::HELP_MENU).map(|s| (s.keys, s.scope)),
            Some(("F1", Scope::OutsideTerminal))
        );
        assert_eq!(
            sc::get("outside.help_menu").map(|s| (s.keys, s.scope)),
            Some(("Alt+H", Scope::OutsideTerminal))
        );
        assert_eq!(
            sc::get("outside.file_menu").map(|s| (s.keys, s.scope)),
            Some(("Alt+F", Scope::OutsideTerminal))
        );
    }

    #[test]
    fn el_filtro_de_comandos_ignora_acentos_y_mayusculas_y_ordena_por_puntuacion() {
        let c = commands(&full());
        let label = |v: &[usize], k: usize| c[v[k]].label.clone();
        assert_eq!(filter(&c, ">").len(), c.len(), "consulta vacía = todos");
        assert_eq!(filter(&c, "").len(), c.len(), "sin «>» también");
        assert_eq!(label(&filter(&c, ">ajust"), 0), "Ajustes");
        assert_eq!(label(&filter(&c, "claude"), 0), "Abrir Claude aquí");
        assert_eq!(label(&filter(&c, "codex"), 0), "Abrir Codex aquí");
        assert_eq!(label(&filter(&c, "opencode"), 0), "Abrir OpenCode aquí");
        assert!(!find(&commands(&CmdCtx::default()), Cmd::CodexHere).enabled);
        assert!(!find(&commands(&CmdCtx::default()), Cmd::OpenCodeHere).enabled);
        assert_eq!(
            label(&filter(&c, ">ABRIR CLAUDE AQUI"), 0),
            "Abrir Claude aquí"
        );
        assert_eq!(label(&filter(&c, ">recup"), 0), "Recuperar terminal");
        assert_eq!(label(&filter(&c, "oscuro"), 0), "Tema: Oscuro");
        assert_eq!(label(&filter(&c, "vscode"), 0), "Tema: VS Code");
        assert_eq!(label(&filter(&c, "ajlin"), 0), "Ajuste de línea");
        assert!(filter(&c, ">zzz").is_empty());
        assert!(is_command_query(">x") && !is_command_query("x>"));
        assert!(fuzzy_score("Tema: Claro", "tema") > fuzzy_score("Abrir Claude aquí", "tema"));
        assert!(fuzzy_score("Pestaña siguiente", "psig") > Some(0));
        assert_eq!(fuzzy_score("abc", "abd"), None);
        assert_eq!(fuzzy_score("x", ""), Some(0));
    }

    #[test]
    fn abrir_y_filtrar_200_comandos_cuesta_menos_de_50_ms() {
        // AC4 (test puro de `filter`): 200 comandos, varias consultas.
        let many: Vec<CmdItem> = (0..200)
            .map(|i| CmdItem {
                cmd: Cmd::NewTerminal,
                label: format!("Comando número {i} de la paleta con texto largo"),
                hint: String::new(),
                enabled: i % 3 != 0,
            })
            .collect();
        let t = std::time::Instant::now();
        for q in ["", ">", "com", "cmn 1", "paleta largo", "zzz", "número 19"] {
            let _ = filter(&many, q);
        }
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        assert!(ms < 50.0, "7 filtros de 200 comandos: {ms:.2} ms");
        assert_eq!(filter(&many, ">").len(), 200);
    }
}
