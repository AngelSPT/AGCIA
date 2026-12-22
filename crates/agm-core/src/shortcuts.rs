//! Registro único de atajos de AGCIA (story 67, FR-49, S113/S129, architecture §10.5c).
//!
//! Fuente de verdad de los atajos que AGCIA define: los rótulos de los menús, la paleta y el manual de usuario
//! (`docs/manual-usuario.md`, «Guía de atajos») leen de aquí. Un test (`agm-ui::manual`) exige que cada entrada del registro
//! aparezca en la guía del manual con su tecla, su ámbito y su descripción, y que la guía no liste atajos que no existan.
//! Los atajos de readline/shell que AGCIA no intercepta no entran aquí (el manual los explica aparte, como informativos).

/// Dónde actúa un atajo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Desde cualquier foco (terminal incluido).
    Global,
    /// Solo con el foco fuera del terminal (en el terminal la tecla sigue a readline).
    OutsideTerminal,
    /// Solo con el foco fuera del terminal Y fuera del árbol (story 115: `F2` renombra la pestaña; en el árbol renombra el
    /// archivo y en el terminal llega al programa, p. ej. `mc`).
    OutsideTerminalTree,
    /// Proyecto con varios terminales, desde cualquier foco.
    Terminals,
    /// Con el foco en un terminal.
    Terminal,
    /// Con el foco en el árbol de archivos.
    Tree,
    /// Visor de solo lectura enfocado.
    Viewer,
    /// Visor y editor enfocados.
    ViewerEditor,
    /// Editor (modo edición) enfocado.
    Editor,
    /// Visor de imágenes enfocado (story 74).
    Image,
    /// Paleta abierta.
    Palette,
    /// Menús desplegables «Archivo» y «Ayuda» abiertos.
    Menu,
    /// Vista «Uso de IA y trabajo».
    Usage,
    /// Vista «Panel» de sesiones.
    Panel,
    /// Vista del manual de usuario.
    Manual,
}

impl Scope {
    /// Texto de la columna «Dónde actúa» de la guía del manual.
    pub fn label(self) -> &'static str {
        match self {
            Scope::Global => "Cualquier foco",
            Scope::OutsideTerminal => "Fuera del terminal",
            Scope::OutsideTerminalTree => "Fuera del terminal y del árbol",
            Scope::Terminals => "Varios terminales",
            Scope::Terminal => "Terminal",
            Scope::Tree => "Árbol",
            Scope::Viewer => "Visor",
            Scope::ViewerEditor => "Visor y editor",
            Scope::Editor => "Editor",
            Scope::Image => "Visor de imágenes",
            Scope::Palette => "Paleta",
            Scope::Menu => "Menús",
            Scope::Usage => "Uso de IA",
            Scope::Panel => "Panel",
            Scope::Manual => "Manual",
        }
    }
}

/// Un atajo: identificador estable, tecla tal como se muestra al usuario, ámbito y descripción corta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub id: &'static str,
    pub keys: &'static str,
    pub scope: Scope,
    pub desc: &'static str,
}

// Identificadores que usa el código (rótulos de menús, paleta, banda de modo copia…).
pub const SEARCH_SCROLLBACK: &str = "terminal.search_scrollback";
pub const SESSION_HISTORY: &str = "global.session_history";
pub const PROMPT_TEMPLATES: &str = "global.prompt_templates";
pub const SEND_TO_SESSIONS: &str = "global.send_to_sessions";
pub const FILE_MENU: &str = "global.file_menu";
pub const HELP_MENU: &str = "outside.help_menu_f1";
pub const OPEN_FOLDER: &str = "global.open_folder";
pub const CLAUDE_HERE: &str = "terminals.claude_here";
pub const RECOVER: &str = "terminals.recover";
pub const USAGE: &str = "global.usage";
pub const TOGGLE_WRAP: &str = "viewer.wrap";
pub const TOGGLE_TREE: &str = "global.toggle_tree";
pub const TOGGLE_TREE_OUTSIDE: &str = "outside.toggle_tree";
pub const PROJECT_N: &str = "global.project_n";
pub const FONT_ZOOM_IN: &str = "global.font_zoom_in";
pub const FONT_ZOOM_OUT: &str = "global.font_zoom_out";
pub const FONT_ZOOM_RESET: &str = "global.font_zoom_reset";
pub const IMAGE_ZOOM_IN: &str = "image.zoom_in";
pub const IMAGE_ZOOM_OUT: &str = "image.zoom_out";
pub const IMAGE_FIT: &str = "image.fit";
pub const IMAGE_ACTUAL: &str = "image.actual";
pub const RENAME_TAB: &str = "outside.rename_tab";

macro_rules! sc {
    ($id:expr, $keys:expr, $scope:ident, $desc:expr) => {
        Shortcut {
            id: $id,
            keys: $keys,
            scope: Scope::$scope,
            desc: $desc,
        }
    };
}

/// Todos los atajos, en el orden de la guía del manual.
pub const SHORTCUTS: &[Shortcut] = &[
    // ---- globales
    sc!(FILE_MENU, "Ctrl+Shift+O", Global, "Abrir el menú Archivo"),
    sc!(
        OPEN_FOLDER,
        "Ctrl+Shift+T",
        Global,
        "Abrir una carpeta como pestaña"
    ),
    sc!(
        "global.search_file",
        "Ctrl+Shift+P",
        Global,
        "Abrir la paleta de comandos"
    ),
    sc!(
        TOGGLE_TREE,
        "Ctrl+Shift+B",
        Global,
        "Mostrar u ocultar el árbol (también dentro del terminal)"
    ),
    sc!(
        PROJECT_N,
        "Ctrl+1…9",
        Global,
        "Ir al proyecto (pestaña) N; con menos proyectos no hace nada"
    ),
    // Story 105 (FR-84): zoom de fuente de terminal y editor (8–32 px). `Ctrl+=` también amplía (teclado sin `+` directo).
    sc!(
        FONT_ZOOM_IN,
        "Ctrl++",
        Global,
        "Ampliar la fuente del terminal y del editor (también Ctrl+=)"
    ),
    sc!(
        FONT_ZOOM_OUT,
        "Ctrl+-",
        Global,
        "Reducir la fuente del terminal y del editor"
    ),
    sc!(
        FONT_ZOOM_RESET,
        "Ctrl+0",
        Global,
        "Restablecer la fuente a 13 px"
    ),
    sc!(
        "global.close_tab",
        "Ctrl+Shift+W",
        Global,
        "Cerrar la pestaña y sus terminales"
    ),
    sc!(
        "global.detach_tab",
        "Ctrl+Shift+K",
        Global,
        "Cerrar la pestaña sin terminar sus terminales"
    ),
    sc!("global.next_tab", "Ctrl+AvPág", Global, "Pestaña siguiente"),
    sc!("global.prev_tab", "Ctrl+RePág", Global, "Pestaña anterior"),
    sc!(
        "global.next_tab_tab",
        "Ctrl+Tab",
        Global,
        "Pestaña siguiente (alternativa)"
    ),
    sc!(
        "global.prev_tab_tab",
        "Ctrl+Shift+Tab",
        Global,
        "Pestaña anterior (alternativa)"
    ),
    sc!(
        "global.move_tab",
        "Ctrl+Shift+←/→",
        Global,
        "Mover la pestaña a la izquierda o a la derecha"
    ),
    sc!(
        USAGE,
        "Ctrl+Shift+U",
        Global,
        "Abrir o cerrar Uso de IA y trabajo"
    ),
    // v1.9 (story 148, S324)
    sc!(
        SESSION_HISTORY,
        "Ctrl+Shift+A",
        Global,
        "Abrir el historial de sesiones"
    ),
    sc!(
        PROMPT_TEMPLATES,
        "Ctrl+Shift+I",
        Global,
        "Abrir las plantillas de prompt"
    ),
    sc!(
        SEND_TO_SESSIONS,
        "Ctrl+Shift+Q",
        Global,
        "Enviar un prompt a varias sesiones"
    ),
    sc!(
        "global.system_menu",
        "Alt+Espacio",
        Global,
        "Abrir el menú del sistema de la ventana"
    ),
    sc!(
        "global.scrollbar_jump",
        "Shift+clic en la barra",
        Global,
        "Saltar al punto pulsado de la barra de desplazamiento"
    ),
    // ---- fuera del terminal
    sc!(
        "outside.file_menu",
        "Alt+F",
        OutsideTerminal,
        "Abrir el menú Archivo"
    ),
    sc!(
        "outside.help_menu",
        "Alt+H",
        OutsideTerminal,
        "Abrir el menú Ayuda"
    ),
    sc!(
        TOGGLE_TREE_OUTSIDE,
        "Ctrl+B",
        OutsideTerminal,
        "Mostrar u ocultar el árbol"
    ),
    sc!(HELP_MENU, "F1", OutsideTerminal, "Abrir el menú Ayuda"),
    // Story 115 (FR-91, S222): F2 en el árbol sigue renombrando el archivo (ámbito distinto: `tree.rename`).
    sc!(
        RENAME_TAB,
        "F2",
        OutsideTerminalTree,
        "Renombrar la pestaña del proyecto"
    ),
    sc!(
        "outside.search_file",
        "Ctrl+P",
        OutsideTerminal,
        "Buscar archivo por nombre"
    ),
    sc!(
        "outside.divider",
        "Ctrl+Alt+←/→",
        OutsideTerminal,
        "Mover el divisor del árbol o del visor"
    ),
    sc!(
        "outside.divider_big",
        "Ctrl+Alt+Shift+←/→",
        OutsideTerminal,
        "Mover el divisor a pasos grandes"
    ),
    sc!(
        "outside.search_project",
        "Ctrl+Shift+F",
        OutsideTerminal,
        "Buscar en todo el proyecto"
    ),
    // ---- varios terminales
    sc!(CLAUDE_HERE, "Ctrl+Shift+L", Terminals, "Abrir Claude aquí"),
    sc!(
        "terminals.split_cols",
        "Ctrl+Shift+D",
        Terminals,
        "Dividir en columnas con un shell nuevo"
    ),
    sc!(
        "terminals.split_cols_b",
        "Ctrl+Shift+H",
        Terminals,
        "Dividir en columnas (alternativa)"
    ),
    sc!(
        "terminals.split_rows",
        "Ctrl+Shift+E",
        Terminals,
        "Dividir en filas con un shell nuevo"
    ),
    sc!(
        "terminals.split_rows_n",
        "Ctrl+Shift+J",
        Terminals,
        "Dividir en filas (alternativa)"
    ),
    sc!(
        "terminals.close_pane",
        "Ctrl+Shift+X",
        Terminals,
        "Cerrar el terminal enfocado"
    ),
    sc!(
        "terminals.maximize",
        "Ctrl+Shift+M",
        Terminals,
        "Maximizar o restaurar el terminal"
    ),
    sc!(
        "terminals.next",
        "Ctrl+Shift+AvPág",
        Terminals,
        "Terminal siguiente"
    ),
    sc!(
        "terminals.prev",
        "Ctrl+Shift+RePág",
        Terminals,
        "Terminal anterior"
    ),
    sc!(
        "terminals.focus_dir",
        "Alt+Shift+←/↑/→/↓",
        Terminals,
        "Mover el foco al terminal vecino"
    ),
    sc!(
        RECOVER,
        "Ctrl+Shift+R",
        Terminals,
        "Recuperar el terminal bloqueado"
    ),
    // ---- terminal enfocado
    sc!(
        "terminal.paste",
        "Ctrl+V",
        Terminal,
        "Pegar texto, imagen o archivos"
    ),
    sc!(
        "terminal.paste_always",
        "Ctrl+Shift+V",
        Terminal,
        "Pegar siempre"
    ),
    sc!(
        "terminal.paste_insert",
        "Shift+Insert",
        Terminal,
        "Pegar siempre (alternativa)"
    ),
    sc!(
        "terminal.copy",
        "Ctrl+Shift+C",
        Terminal,
        "Copiar la selección"
    ),
    sc!(
        "terminal.copy_insert",
        "Ctrl+Insert",
        Terminal,
        "Copiar la selección (alternativa)"
    ),
    sc!(
        SEARCH_SCROLLBACK,
        "Ctrl+Shift+F",
        Terminal,
        "Buscar en el historial del terminal"
    ),
    sc!(
        "terminal.history",
        "Shift+RePág/AvPág",
        Terminal,
        "Recorrer el historial del terminal"
    ),
    sc!(
        "terminal.history_ends",
        "Shift+Inicio/Fin",
        Terminal,
        "Ir al principio o al final del historial"
    ),
    sc!(
        "terminal.newline",
        "Shift+Enter",
        Terminal,
        "Salto de línea sin enviar"
    ),
    sc!(
        "terminal.open_link",
        "Ctrl+clic",
        Terminal,
        "Abrir el archivo, la carpeta o el enlace bajo el puntero"
    ),
    sc!(
        "terminal.copy_mode_exit",
        "Esc",
        Terminal,
        "Salir del modo copia de tmux"
    ),
    // ---- árbol
    sc!("tree.move", "↑/↓", Tree, "Mover la selección"),
    sc!("tree.expand", "→", Tree, "Expandir la carpeta"),
    sc!(
        "tree.collapse",
        "←",
        Tree,
        "Colapsar la carpeta o ir a la carpeta padre"
    ),
    sc!(
        "tree.open",
        "Enter",
        Tree,
        "Abrir el archivo o expandir la carpeta"
    ),
    sc!(
        "tree.back",
        "Esc",
        Tree,
        "Devolver el foco al terminal o al visor"
    ),
    sc!(
        "tree.select_all",
        "Ctrl+A",
        Tree,
        "Seleccionar todo el árbol"
    ),
    sc!("tree.extend", "Shift+↑/↓", Tree, "Extender la selección"),
    sc!(
        "tree.toggle",
        "Ctrl+clic",
        Tree,
        "Añadir o quitar un elemento de la selección"
    ),
    sc!(
        "tree.range",
        "Shift+clic",
        Tree,
        "Seleccionar un rango de elementos"
    ),
    sc!(
        "tree.clear",
        "Esc (varios seleccionados)",
        Tree,
        "Quitar la selección múltiple"
    ),
    sc!("tree.copy", "Ctrl+C", Tree, "Copiar la selección"),
    sc!("tree.cut", "Ctrl+X", Tree, "Cortar la selección"),
    sc!("tree.paste", "Ctrl+V", Tree, "Pegar archivos o una captura"),
    sc!("tree.new_file", "Ctrl+N", Tree, "Crear un archivo nuevo"),
    sc!("tree.rename", "F2", Tree, "Renombrar"),
    sc!("tree.delete", "Supr", Tree, "Eliminar con confirmación"),
    sc!("tree.reload", "F5", Tree, "Recargar el árbol"),
    sc!(
        "tree.filter",
        "Escribir",
        Tree,
        "Filtrar el árbol por nombre"
    ),
    sc!(
        "tree.filter_close",
        "Esc (con el filtro abierto)",
        Tree,
        "Cerrar el filtro del árbol"
    ),
    // ---- visor y editor
    sc!(
        TOGGLE_WRAP,
        "Alt+Shift+Z",
        ViewerEditor,
        "Activar o desactivar el ajuste de línea"
    ),
    sc!(
        "viewer.scroll",
        "↑/↓/RePág/AvPág",
        Viewer,
        "Desplazarse por el archivo"
    ),
    sc!(
        "viewer.ends",
        "Ctrl+Inicio/Fin",
        Viewer,
        "Ir al principio o al final del archivo"
    ),
    sc!("viewer.hscroll", "←/→", Viewer, "Desplazar a los lados"),
    sc!("viewer.edit", "Ctrl+E", Viewer, "Pasar a modo edición"),
    sc!("viewer.back", "Esc", Viewer, "Devolver el foco al terminal"),
    sc!("editor.complete", "Ctrl+Espacio", Editor, "Autocompletar"),
    sc!("editor.save", "Ctrl+S", Editor, "Guardar"),
    sc!("editor.compare_disk", "F5", Editor, "Comparar con el disco"),
    sc!(
        "editor.read_only",
        "Ctrl+E",
        Editor,
        "Volver a solo lectura"
    ),
    sc!("editor.undo", "Ctrl+Z", Editor, "Deshacer"),
    sc!("editor.redo", "Ctrl+Y", Editor, "Rehacer"),
    sc!(
        "editor.redo_shift",
        "Ctrl+Shift+Z",
        Editor,
        "Rehacer (alternativa)"
    ),
    sc!("editor.select_all", "Ctrl+A", Editor, "Seleccionar todo"),
    sc!(
        "editor.copy",
        "Ctrl+C",
        Editor,
        "Copiar la selección del editor"
    ),
    sc!(
        "editor.cut",
        "Ctrl+X",
        Editor,
        "Cortar la selección del editor"
    ),
    sc!("editor.paste", "Ctrl+V", Editor, "Pegar texto en el editor"),
    sc!(
        "editor.word",
        "Ctrl+←/→",
        Editor,
        "Mover el cursor por palabras"
    ),
    sc!(
        "editor.select",
        "Shift+flechas",
        Editor,
        "Extender la selección"
    ),
    sc!(
        "editor.ends",
        "Ctrl+Inicio/Fin",
        Editor,
        "Ir al principio o al final del documento"
    ),
    sc!(
        "editor.line_ends",
        "Inicio/Fin",
        Editor,
        "Ir al principio o al final de la línea"
    ),
    sc!(
        "editor.delete_word",
        "Ctrl+Retroceso",
        Editor,
        "Borrar la palabra anterior"
    ),
    sc!(
        "editor.escape",
        "Esc",
        Editor,
        "Quitar la selección o devolver el foco"
    ),
    // ---- editor v1.8 (story 126, S306/S307): búsqueda, archivos, git, Markdown, edición asistida y multicursor
    sc!("editor.find", "Ctrl+F", Editor, "Buscar en el archivo"),
    sc!(
        "editor.replace",
        "Ctrl+H",
        Editor,
        "Buscar y reemplazar en el archivo"
    ),
    sc!(
        "editor.goto",
        "Ctrl+G",
        Editor,
        "Ir a la línea (línea o línea:columna)"
    ),
    sc!(
        "editor.find_next",
        "F3",
        Editor,
        "Ir a la coincidencia siguiente"
    ),
    sc!(
        "editor.find_prev",
        "Shift+F3",
        Editor,
        "Ir a la coincidencia anterior"
    ),
    sc!(
        "editor.close_file",
        "Ctrl+W",
        Editor,
        "Cerrar el archivo activo"
    ),
    sc!(
        "editor.reopen_closed",
        "Alt+Shift+T",
        Editor,
        "Reabrir el último archivo cerrado"
    ),
    sc!(
        "editor.nav_back",
        "Alt+←",
        Editor,
        "Volver a la posición anterior"
    ),
    sc!(
        "editor.nav_forward",
        "Alt+→",
        Editor,
        "Ir a la posición siguiente"
    ),
    sc!(
        "editor.diff_next",
        "Alt+F5",
        Editor,
        "Saltar al siguiente cambio de git"
    ),
    sc!(
        "editor.diff_prev",
        "Alt+Shift+F5",
        Editor,
        "Saltar al cambio de git anterior"
    ),
    sc!(
        "editor.md_preview",
        "Ctrl+Shift+V",
        Editor,
        "Mostrar u ocultar la vista previa de Markdown"
    ),
    sc!(
        "editor.md_split",
        "Alt+Shift+V",
        Editor,
        "Alternar la vista dividida de Markdown"
    ),
    sc!(
        "editor.comment",
        "Ctrl+/",
        Editor,
        "Comentar o descomentar las líneas"
    ),
    // S322 (QA 126): duplicar = Ctrl+Alt+Shift+↑/↓. Alt+Shift+↑/↓ choca con terminals.focus_dir y Ctrl+Alt+↑/↓ lo capturan
    // los drivers Intel (girar pantalla); con Shift queda fuera y es coherente con Ctrl+Alt+Shift+←/→ (divisor).
    sc!(
        "editor.dup_up",
        "Ctrl+Alt+Shift+↑",
        Editor,
        "Duplicar la línea hacia arriba"
    ),
    sc!(
        "editor.dup_down",
        "Ctrl+Alt+Shift+↓",
        Editor,
        "Duplicar la línea hacia abajo"
    ),
    sc!(
        "editor.move_up",
        "Alt+↑",
        Editor,
        "Mover la línea hacia arriba"
    ),
    sc!(
        "editor.move_down",
        "Alt+↓",
        Editor,
        "Mover la línea hacia abajo"
    ),
    sc!(
        "editor.select_next",
        "Ctrl+D",
        Editor,
        "Añadir la siguiente coincidencia a la selección"
    ),
    sc!(
        "editor.select_all_matches",
        "Alt+Shift+L",
        Editor,
        "Seleccionar todas las coincidencias"
    ),
    sc!("editor.add_cursor", "Ctrl+clic", Editor, "Añadir un cursor"),
    sc!(
        "editor.column_select",
        "Alt+Shift+clic",
        Editor,
        "Selección en columna"
    ),
    sc!(
        "editor.single_cursor",
        "Esc (varios cursores)",
        Editor,
        "Quedarse con un solo cursor"
    ),
    // ---- visor de imágenes (story 74): sin modificadores; no hay entrada de texto
    sc!(IMAGE_ZOOM_IN, "+", Image, "Ampliar la imagen"),
    sc!(IMAGE_ZOOM_OUT, "-", Image, "Reducir la imagen"),
    sc!(IMAGE_FIT, "0", Image, "Ajustar la imagen a la vista"),
    sc!(IMAGE_ACTUAL, "1", Image, "Ver la imagen al 100 %"),
    sc!(
        "image.wheel_zoom",
        "Ctrl+rueda",
        Image,
        "Ampliar o reducir alrededor del puntero"
    ),
    sc!(
        "image.hscroll",
        "Shift+rueda",
        Image,
        "Desplazar la imagen a los lados"
    ),
    sc!("image.back", "Esc", Image, "Devolver el foco al terminal"),
    // ---- paleta
    sc!(
        "palette.commands",
        ">",
        Palette,
        "Escribir al inicio para ver los comandos"
    ),
    sc!(
        "palette.move",
        "↑/↓",
        Palette,
        "Mover la selección de la paleta"
    ),
    sc!(
        "palette.pick",
        "Enter",
        Palette,
        "Abrir el archivo o ejecutar el comando"
    ),
    sc!("palette.close", "Esc", Palette, "Cerrar la paleta"),
    // ---- menús
    sc!("menu.move", "↑/↓", Menu, "Moverse por las filas del menú"),
    sc!("menu.activate", "Enter", Menu, "Activar la fila"),
    sc!(
        "menu.pin",
        "Espacio",
        Menu,
        "Fijar o quitar una carpeta favorita"
    ),
    sc!("menu.remove", "Supr", Menu, "Quitar la carpeta de la lista"),
    sc!("menu.close", "Esc", Menu, "Cerrar el menú"),
    // ---- vistas especiales
    sc!(
        "usage.tabs",
        "←/→",
        Usage,
        "Cambiar entre Uso de IA y Trabajo"
    ),
    sc!(
        "usage.back",
        "Esc",
        Usage,
        "Quitar el filtro de agente o volver"
    ),
    sc!(
        "panel.move",
        "↑/↓/Enter",
        Panel,
        "Elegir una sesión e ir a su terminal"
    ),
    sc!(
        "manual.scroll",
        "↑/↓/RePág/AvPág/Inicio/Fin",
        Manual,
        "Desplazarse por el manual"
    ),
    sc!("manual.back", "Esc", Manual, "Cerrar el manual y volver"),
];

/// Tecla del atajo `id` (cadena vacía si no existe; un test garantiza que los ids que usa el código existen).
pub fn keys(id: &str) -> &'static str {
    SHORTCUTS.iter().find(|s| s.id == id).map_or("", |s| s.keys)
}

/// Entrada del registro por id.
pub fn get(id: &str) -> Option<&'static Shortcut> {
    SHORTCUTS.iter().find(|s| s.id == id)
}

/// Chords reservados para funciones futuras: ninguna entrada del registro puede usarlos y AGCIA no los consume (story 106, S221).
/// Vacío desde la story 126: `Ctrl+Shift+F` (antes «mostrar/ocultar el árbol», reservado en la v1.7) ya es la búsqueda global
/// (`outside.search_project`).
pub const RESERVED: &[&str] = &[];

const CTX_TERMINAL: u16 = 1;
const CTX_TREE: u16 = 1 << 1;
const CTX_VIEWER: u16 = 1 << 2;
const CTX_EDITOR: u16 = 1 << 3;
const CTX_IMAGE: u16 = 1 << 4;
const CTX_PALETTE: u16 = 1 << 5;
const CTX_MENU: u16 = 1 << 6;
const CTX_USAGE: u16 = 1 << 7;
const CTX_PANEL: u16 = 1 << 8;
const CTX_MANUAL: u16 = 1 << 9;
const CTX_ALL: u16 = (1 << 10) - 1;

impl Scope {
    /// Contextos de foco en los que actúa el ámbito (máscara de bits). Dos entradas con la misma tecla colisionan si
    /// sus máscaras se solapan.
    fn mask(self) -> u16 {
        match self {
            Scope::Global | Scope::Terminals => CTX_ALL,
            Scope::OutsideTerminal => CTX_ALL & !CTX_TERMINAL,
            Scope::OutsideTerminalTree => CTX_ALL & !CTX_TERMINAL & !CTX_TREE,
            Scope::Terminal => CTX_TERMINAL,
            Scope::Tree => CTX_TREE,
            Scope::Viewer => CTX_VIEWER,
            Scope::ViewerEditor => CTX_VIEWER | CTX_EDITOR,
            Scope::Editor => CTX_EDITOR,
            Scope::Image => CTX_IMAGE,
            Scope::Palette => CTX_PALETTE,
            Scope::Menu => CTX_MENU,
            Scope::Usage => CTX_USAGE,
            Scope::Panel => CTX_PANEL,
            Scope::Manual => CTX_MANUAL,
        }
    }

    /// ¿Comparten algún contexto de foco?
    pub fn overlaps(self, other: Scope) -> bool {
        self.mask() & other.mask() != 0
    }
}

/// Forma canónica de un chord: modificadores en orden `ctrl+alt+shift`, minúsculas. Una cadena del registro puede
/// agrupar varias teclas (`Ctrl+Shift+←/→`, `Ctrl+1…9`): devuelve una forma por tecla. Las descripciones que no son
/// chords (`Shift+clic en la barra`) salen tal cual, en minúsculas.
pub fn canonical(chord: &str) -> Vec<String> {
    let lower = chord.trim().to_lowercase();
    let (mods_part, key_part) = if lower == "+" {
        ("", "+")
    } else if let Some(m) = lower.strip_suffix("++") {
        (m, "+")
    } else {
        match lower.rfind('+') {
            Some(i) => (&lower[..i], &lower[i + 1..]),
            None => ("", lower.as_str()),
        }
    };
    let (mut ctrl, mut alt, mut shift) = (false, false, false);
    let mut other = String::new();
    for t in mods_part
        .split('+')
        .map(str::trim)
        .filter(|t| !t.is_empty())
    {
        match t {
            "ctrl" | "control" => ctrl = true,
            "alt" => alt = true,
            "shift" | "mayús" | "mayus" => shift = true,
            o => {
                other.push_str(o);
                other.push('+');
            }
        }
    }
    let mut prefix = String::new();
    for (on, n) in [(ctrl, "ctrl+"), (alt, "alt+"), (shift, "shift+")] {
        if on {
            prefix.push_str(n);
        }
    }
    prefix.push_str(&other);
    let keys: Vec<String> = if let Some((a, b)) = key_part.split_once('…') {
        match (a.parse::<u8>(), b.parse::<u8>()) {
            (Ok(a), Ok(b)) if a <= b => (a..=b).map(|d| d.to_string()).collect(),
            _ => vec![key_part.to_string()],
        }
    } else if key_part.chars().count() > 1 && key_part.contains('/') {
        key_part.split('/').map(str::to_string).collect()
    } else {
        vec![key_part.to_string()]
    };
    keys.into_iter().map(|k| format!("{prefix}{k}")).collect()
}

/// Atajo que `chord` activa con el foco en `scope` (S287; lo usará Ajustes, story 107, para detectar conflictos).
/// Con `scope = Global` devuelve cualquier entrada con ese chord.
pub fn resolve(chord: &str, scope: Scope) -> Option<&'static Shortcut> {
    let want = canonical(chord);
    let first = want.first()?;
    SHORTCUTS
        .iter()
        .find(|s| s.scope.overlaps(scope) && canonical(s.keys).iter().any(|k| k == first))
}

/// ¿El chord es reservado (ver [`RESERVED`])?
pub fn is_reserved(chord: &str) -> bool {
    let c = canonical(chord);
    RESERVED.iter().any(|r| canonical(r) == c)
}

/// Teclado con AltGr: Windows lo informa como `Ctrl+Alt`. `Ctrl+Alt+<tecla imprimible>` produce un carácter (texto), así que
/// no puede ser un atajo (AC4 de FR-90). `Ctrl+Alt` con flechas, Inicio, F-teclas… sí.
pub fn is_altgr_chord(chord: &str) -> bool {
    canonical(chord).iter().any(|c| {
        let mut it = c.split('+').collect::<Vec<_>>();
        let key = it.pop().unwrap_or("");
        it.contains(&"ctrl")
            && it.contains(&"alt")
            && key.chars().count() == 1
            && key
                .chars()
                .all(|c| c.is_alphanumeric() || c.is_ascii_punctuation())
    })
}

/// ¿La pulsación es texto de AltGr? (`Ctrl+Alt` con un carácter producido: no se interpreta como atajo.)
pub fn is_altgr_text(ctrl: bool, alt: bool, key_char: Option<&str>) -> bool {
    ctrl && alt && key_char.is_some_and(|s| !s.is_empty())
}

// ======================================================================================================================
// Story 107 (FR-90 b, S286/S287; architecture §16): atajos reasignables. `KeyChord` (parse/format), tabla efectiva
// (defecto ⊕ `[keys]` de `config.toml`) y comprobaciones de asignación (reservados, AltGr, conflictos por ámbito).
// ======================================================================================================================

/// Un chord de teclado: modificadores y una tecla con el nombre que usa GPUI (`p`, `f5`, `pageup`, `left`, `+`…).
/// La forma canónica ordena los modificadores `ctrl+alt+shift` (S286), así que `Shift+Ctrl+P` y `Ctrl+Shift+P` son el mismo.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KeyChord {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Tecla Windows: se admite al parsear (el archivo puede traerla) pero nunca es asignable.
    pub win: bool,
    pub key: String,
}

/// (nombre GPUI, nombre en el archivo, nombre en pantalla, alias admitidos al leer).
const NAMED: &[(&str, &str, &str, &[&str])] = &[
    ("enter", "Enter", "Enter", &["intro", "return"]),
    ("escape", "Escape", "Esc", &["esc"]),
    ("tab", "Tab", "Tab", &[]),
    ("space", "Space", "Espacio", &["espacio"]),
    ("backspace", "Backspace", "Retroceso", &["retroceso"]),
    ("delete", "Delete", "Supr", &["supr", "del", "suprimir"]),
    ("insert", "Insert", "Insert", &["ins"]),
    ("home", "Home", "Inicio", &["inicio"]),
    ("end", "End", "Fin", &["fin"]),
    ("pageup", "PageUp", "RePág", &["repág", "repag", "pgup"]),
    ("pagedown", "PageDown", "AvPág", &["avpág", "avpag", "pgdn"]),
    ("up", "Up", "↑", &["↑"]),
    ("down", "Down", "↓", &["↓"]),
    ("left", "Left", "←", &["←"]),
    ("right", "Right", "→", &["→"]),
];

fn fkey_number(l: &str) -> Option<u8> {
    let n = l.strip_prefix('f')?;
    if n.is_empty() || !n.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    n.parse::<u8>().ok().filter(|n| (1..=24).contains(n))
}

impl KeyChord {
    /// Parsea `Ctrl+Shift+P`, `ctrl+alt+left`, `Ctrl++`, `F5`, `Ctrl+AvPág`… Admite nombres de tecla en español e inglés.
    pub fn parse(s: &str) -> Result<KeyChord, String> {
        let s = s.trim();
        if s.is_empty() {
            return Err("vacío".into());
        }
        let (mods_part, key) = if !s.contains('+') {
            ("", s)
        } else if let Some(head) = s.strip_suffix("++") {
            (head, "+")
        } else if s == "+" {
            ("", "+")
        } else {
            match s.rsplit_once('+') {
                Some((m, k)) if !m.is_empty() => (m, k),
                _ => return Err("falta la tecla".into()),
            }
        };
        let key = key.trim();
        let l = key.to_lowercase();
        let mut cs = key.chars();
        let single = matches!((cs.next(), cs.next()), (Some(c), None) if !c.is_control() && !c.is_whitespace());
        let named = NAMED
            .iter()
            .find(|(g, f, d, al)| {
                l == *g
                    || l == f.to_lowercase()
                    || l == d.to_lowercase()
                    || al.contains(&l.as_str())
            })
            .map(|(g, ..)| g.to_string());
        let key = if let Some(n) = fkey_number(&l) {
            format!("f{n}")
        } else if let Some(n) = named {
            n
        } else if single {
            l
        } else {
            return Err(format!("tecla desconocida «{key}»"));
        };
        let mut c = KeyChord {
            ctrl: false,
            alt: false,
            shift: false,
            win: false,
            key,
        };
        if !mods_part.is_empty() {
            for m in mods_part.split('+') {
                let slot = match m.trim().to_lowercase().as_str() {
                    "ctrl" | "control" => &mut c.ctrl,
                    "alt" => &mut c.alt,
                    "shift" | "mayús" | "mayus" => &mut c.shift,
                    "win" | "super" | "cmd" | "meta" => &mut c.win,
                    o => return Err(format!("modificador desconocido «{o}»")),
                };
                if *slot {
                    return Err("modificador repetido".into());
                }
                *slot = true;
            }
        }
        Ok(c)
    }

    /// Chord a partir de una pulsación (nombres de GPUI). `None` si la tecla es solo un modificador.
    pub fn from_keystroke(
        ctrl: bool,
        alt: bool,
        shift: bool,
        platform: bool,
        key: &str,
    ) -> Option<KeyChord> {
        let k = key.to_lowercase();
        if k.is_empty()
            || matches!(
                k.as_str(),
                "shift" | "control" | "ctrl" | "alt" | "platform" | "super" | "win" | "function"
            )
        {
            return None;
        }
        Some(KeyChord {
            ctrl,
            alt,
            shift,
            win: platform,
            key: k,
        })
    }

    fn mods_prefix(&self) -> String {
        let mut p = String::new();
        for (on, n) in [
            (self.win, "Win+"),
            (self.ctrl, "Ctrl+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
        ] {
            if on {
                p.push_str(n);
            }
        }
        p
    }

    /// Nombre de la tecla: columna 1 = archivo (inglés), otra = pantalla (español).
    fn key_name(&self, column: usize) -> String {
        match NAMED.iter().find(|e| e.0 == self.key) {
            Some(e) => if column == 1 { e.1 } else { e.2 }.to_string(),
            None => self.key.to_uppercase(),
        }
    }

    /// Texto para `config.toml` (nombres en inglés: `Ctrl+Shift+PageDown`).
    pub fn to_config(&self) -> String {
        format!("{}{}", self.mods_prefix(), self.key_name(1))
    }

    /// Texto para mostrar al usuario (como el registro: `Ctrl+Shift+AvPág`).
    pub fn display(&self) -> String {
        format!("{}{}", self.mods_prefix(), self.key_name(2))
    }

    /// ¿La tecla produce un carácter (letra, cifra, signo)? Con `Ctrl+Alt` eso es AltGr.
    fn is_text_key(&self) -> bool {
        self.key.chars().count() == 1
    }
}

impl std::fmt::Display for KeyChord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.display())
    }
}

/// Comandos del registro cuyo atajo se puede reasignar: los que atiende `WorkspaceView::on_key` (y el ajuste de línea).
/// Quedan fuera las teclas internas de una vista (árbol, editor, paleta…), las que agrupan varias teclas (`Ctrl+1…9`,
/// `←/→`) y las de símbolo (zoom).
pub const REASSIGNABLE: &[&str] = &[
    FILE_MENU,
    OPEN_FOLDER,
    "global.search_file",
    TOGGLE_TREE,
    "global.close_tab",
    "global.detach_tab",
    "global.next_tab",
    "global.prev_tab",
    "global.next_tab_tab",
    "global.prev_tab_tab",
    USAGE,
    "outside.file_menu",
    "outside.help_menu",
    TOGGLE_TREE_OUTSIDE,
    HELP_MENU,
    RENAME_TAB,
    "outside.search_file",
    CLAUDE_HERE,
    "terminals.split_cols",
    "terminals.split_cols_b",
    "terminals.split_rows",
    "terminals.split_rows_n",
    "terminals.close_pane",
    "terminals.maximize",
    "terminals.next",
    "terminals.prev",
    RECOVER,
    TOGGLE_WRAP,
    // `terminal.search_scrollback` NO es reasignable (QA 148): comparte `Ctrl+Shift+F` con `outside.search_project`, y `remap`
    // no distingue ámbitos: moverlo dejaría `Ctrl+Shift+F` «liberado» (muerto) también fuera del terminal.
    SESSION_HISTORY,
    PROMPT_TEMPLATES,
    SEND_TO_SESSIONS,
];

/// Comandos que dan acceso a Ajustes y a la paleta (R84): se pueden mover a otro chord pero nunca quedarse sin ninguno
/// (no existe «quitar atajo») y «Restablecer» siempre está a mano.
pub const PROTECTED: &[&str] = &[FILE_MENU, "global.search_file"];

/// Alias ocultos que el código sigue atendiendo sin figurar en el registro (QA 106: `Alt+Z` = ajuste de línea mientras el
/// ajuste de línea tenga su chord por defecto). Nadie puede asignarlos a otro comando.
pub const HIDDEN_ALIASES: &[(&str, &str)] = &[("Alt+Z", TOGGLE_WRAP)];

pub fn is_reassignable(id: &str) -> bool {
    REASSIGNABLE.contains(&id)
}

pub fn is_protected(id: &str) -> bool {
    PROTECTED.contains(&id)
}

/// Chords por defecto de una entrada del registro (varios si agrupa teclas; vacío si no es un chord, p. ej. `Ctrl+clic`).
fn default_chords(s: &Shortcut) -> Vec<KeyChord> {
    canonical(s.keys)
        .iter()
        .filter_map(|c| KeyChord::parse(c).ok())
        .collect()
}

/// Por qué no se puede asignar un chord (mensaje en español para Ajustes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reject {
    /// La tecla Windows la reserva el sistema.
    Win,
    /// Reservado (Windows o una función futura de AGCIA).
    Reserved,
    /// `Ctrl+Alt+<carácter>` es AltGr: produce texto.
    AltGr,
    /// Sin Ctrl ni Alt (ni tecla F) robaría el texto que se escribe.
    NeedsModifier,
    /// Tecla que el terminal o readline necesitan (`Ctrl+B`, `Alt+F`, `F5`…) en un ámbito que llega al terminal.
    TerminalKey,
    /// Alias oculto de otro comando (su descripción).
    Alias(&'static str),
    /// Ya lo usa otro comando que actúa en un foco en común.
    Conflict(&'static Shortcut),
    /// Ya lo usa otro chord dinámico (p. ej. otra tarea).
    Taken,
}

impl Reject {
    pub fn message(&self, chord: &KeyChord) -> String {
        match self {
            Reject::Win => format!("{chord}: la tecla Windows está reservada por el sistema"),
            Reject::Reserved => format!("{chord} está reservado y no se puede asignar"),
            Reject::AltGr => format!(
                "{chord} no sirve: Ctrl+Alt con una letra o cifra es AltGr y escribe un carácter"
            ),
            Reject::NeedsModifier => {
                format!("{chord} necesita Ctrl o Alt (o una tecla F): así no se podría escribir")
            }
            Reject::TerminalKey => format!(
                "{chord} lo necesita el terminal (readline, vim…): usa Ctrl+Mayús o Alt+Mayús"
            ),
            Reject::Alias(d) => format!("{chord} ya lo usa «{d}» (alias oculto)"),
            Reject::Taken => format!("{chord} ya está asignado a otro elemento"),
            Reject::Conflict(s) => format!(
                "{chord} ya lo usa «{}» ({}). Cámbialo primero o elige otro atajo",
                s.desc,
                s.scope.label()
            ),
        }
    }
}

/// Valida un chord dinámico (p. ej. el de una tarea, story 148): se trata como un comando `Global` (llega a cualquier foco),
/// así que rechaza Windows/reservados, `Ctrl+Alt+<carácter>` (AltGr), teclas del terminal y cualquier chord por defecto del
/// registro (de cualquier ámbito), y los que ya tienen otros chords dinámicos (`taken`).
pub fn check_dynamic(chord: &KeyChord, taken: &[KeyChord]) -> Result<(), Reject> {
    KeyMap::new().check_static("", chord)?;
    if let Some(s) = SHORTCUTS.iter().find(|s| default_chords(s).contains(chord)) {
        return Err(Reject::Conflict(s));
    }
    if HIDDEN_ALIASES
        .iter()
        .any(|(a, _)| KeyChord::parse(a).as_ref() == Ok(chord))
    {
        return Err(Reject::Reserved);
    }
    if taken.contains(chord) {
        return Err(Reject::Taken);
    }
    Ok(())
}

/// Qué hacer con una pulsación según la tabla efectiva.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Remap {
    /// Sin cambios: la pulsación se trata como siempre.
    Same,
    /// Es el atajo reasignado de un comando: tratarla como su chord por defecto.
    To(KeyChord),
    /// Era el chord por defecto de un comando que se movió: ya no hace nada.
    Freed,
}

/// Tabla efectiva de atajos: los del registro con las reasignaciones de `[keys]` aplicadas (S286). Pura: sin estado global.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyMap {
    over: std::collections::BTreeMap<&'static str, KeyChord>,
}

impl KeyMap {
    /// Tabla sin reasignaciones (los defectos del registro).
    pub fn new() -> Self {
        KeyMap::default()
    }

    /// Construye la tabla desde `[keys]`. Cada entrada inválida (comando desconocido o no reasignable, chord reservado,
    /// AltGr, conflicto…) se descarta y devuelve un aviso `(clave, motivo)`: ese comando conserva su defecto (S286).
    pub fn from_config(
        cfg: &std::collections::BTreeMap<String, String>,
    ) -> (KeyMap, Vec<(String, String)>) {
        let mut map = KeyMap::new();
        let mut issues = Vec::new();
        for (id, text) in cfg {
            let key = format!("keys.{id}");
            let Some(sc) = get(id).filter(|s| is_reassignable(s.id)) else {
                issues.push((key, "comando desconocido o no reasignable".to_string()));
                continue;
            };
            let chord = match KeyChord::parse(text) {
                Ok(c) => c,
                Err(e) => {
                    issues.push((key, format!("atajo no válido «{text}»: {e}")));
                    continue;
                }
            };
            if let Err(r) = map.check_static(sc.id, &chord) {
                issues.push((key, r.message(&chord)));
                continue;
            }
            map.over.insert(sc.id, chord);
        }
        // Conflictos entre reasignaciones (o con un defecto): se resuelven sobre la tabla final para que un intercambio
        // A↔B escrito a mano valga. Cae la reasignación posterior del registro hasta que no quede ninguna.
        while let Some((id, chord, reason)) = map.first_conflict() {
            issues.push((format!("keys.{id}"), reason.message(&chord)));
            map.over.remove(id);
        }
        (map, issues)
    }

    fn first_conflict(&self) -> Option<(&'static str, KeyChord, Reject)> {
        for s in SHORTCUTS {
            let Some(c) = self.over.get(s.id) else {
                continue;
            };
            if let Err(r) = self.check_conflict(s.id, c) {
                return Some((s.id, c.clone(), r));
            }
        }
        None
    }

    /// Chords efectivos de una entrada.
    fn chords_of(&self, s: &Shortcut) -> Vec<KeyChord> {
        match self.over.get(s.id) {
            Some(c) => vec![c.clone()],
            None => default_chords(s),
        }
    }

    /// Texto del atajo del comando `id` tal como se muestra (el reasignado, o el del registro).
    pub fn keys(&self, id: &str) -> String {
        match self.over.get(id) {
            Some(c) => c.display(),
            None => keys(id).to_string(),
        }
    }

    pub fn is_overridden(&self, id: &str) -> bool {
        self.over.contains_key(id)
    }

    /// Reasignaciones vigentes (id → chord) en orden de id.
    pub fn overrides(&self) -> impl Iterator<Item = (&'static str, &KeyChord)> {
        self.over.iter().map(|(k, v)| (*k, v))
    }

    /// ¿La pulsación `pressed` es el chord efectivo de `id`? (Para quien atiende el comando por sí mismo, p. ej. el visor.)
    pub fn is_chord(&self, id: &str, pressed: &KeyChord) -> bool {
        get(id).is_some_and(|s| self.chords_of(s).contains(pressed))
            || (!self.is_overridden(id)
                && HIDDEN_ALIASES
                    .iter()
                    .any(|(a, i)| *i == id && KeyChord::parse(a).as_ref() == Ok(pressed)))
    }

    fn check_conflict(&self, id: &str, chord: &KeyChord) -> Result<(), Reject> {
        let Some(me) = get(id) else {
            return Ok(());
        };
        for (alias, owner) in HIDDEN_ALIASES {
            if *owner != id
                && KeyChord::parse(alias).as_ref() == Ok(chord)
                && get(owner).is_some_and(|o| o.scope.overlaps(me.scope))
            {
                return Err(Reject::Alias(get(owner).map_or("", |o| o.desc)));
            }
        }
        for s in SHORTCUTS {
            if s.id != id && s.scope.overlaps(me.scope) && self.chords_of(s).contains(chord) {
                return Err(Reject::Conflict(s));
            }
        }
        Ok(())
    }

    /// Comprobaciones que no dependen de las demás reasignaciones.
    fn check_static(&self, id: &str, chord: &KeyChord) -> Result<(), Reject> {
        let scope = get(id).map_or(Scope::Global, |s| s.scope);
        if chord.win {
            return Err(Reject::Win);
        }
        if is_reserved(&chord.to_config())
            || SYSTEM_RESERVED
                .iter()
                .any(|r| KeyChord::parse(r).as_ref() == Ok(chord))
        {
            return Err(Reject::Reserved);
        }
        if chord.ctrl && chord.alt && chord.is_text_key() {
            return Err(Reject::AltGr);
        }
        let fkey = fkey_number(&chord.key).is_some();
        if !chord.ctrl && !chord.alt && !fkey {
            return Err(Reject::NeedsModifier);
        }
        // En un ámbito que llega al terminal, lo que el terminal usa sin Mayús (Ctrl+letra, Alt+letra, F1…) no es nuestro.
        if matches!(scope, Scope::Global | Scope::Terminals | Scope::Terminal) {
            let plain_ctrl = chord.ctrl && !chord.alt && !chord.shift && chord.is_text_key();
            let plain_alt = chord.alt && !chord.ctrl && !chord.shift && chord.is_text_key();
            let plain_f = fkey && !chord.ctrl && !chord.alt;
            if plain_ctrl || plain_alt || plain_f {
                return Err(Reject::TerminalKey);
            }
        }
        Ok(())
    }

    /// ¿Se puede asignar `chord` al comando `id`? Comprueba reservados, AltGr, teclas del terminal y conflictos por ámbito.
    pub fn check(&self, id: &str, chord: &KeyChord) -> Result<(), Reject> {
        if !is_reassignable(id) {
            return Err(Reject::Reserved);
        }
        self.check_static(id, chord)?;
        self.check_conflict(id, chord)
    }

    /// Asigna `chord` a `id` (ya comprobado con [`KeyMap::check`]). Si coincide con el defecto, quita la reasignación.
    /// Devuelve el valor a guardar en `[keys]` (`None` = quitar la clave).
    pub fn set(&mut self, id: &str, chord: KeyChord) -> Option<String> {
        let sc = get(id).filter(|s| is_reassignable(s.id))?;
        if default_chords(sc).first() == Some(&chord) {
            self.over.remove(sc.id);
            None
        } else {
            let v = chord.to_config();
            self.over.insert(sc.id, chord);
            Some(v)
        }
    }

    /// Vuelve `id` a su defecto. `true` si estaba reasignado.
    pub fn reset(&mut self, id: &str) -> bool {
        self.over.remove(id).is_some()
    }

    /// Quita todas las reasignaciones; devuelve los ids que lo estaban.
    pub fn reset_all(&mut self) -> Vec<&'static str> {
        let ids = self.over.keys().copied().collect();
        self.over.clear();
        ids
    }

    /// Qué hacer con la pulsación `pressed` (ver [`Remap`]).
    pub fn remap(&self, pressed: &KeyChord) -> Remap {
        if self.over.is_empty() {
            return Remap::Same;
        }
        for (id, c) in &self.over {
            if c == pressed {
                if let Some(d) = get(id).and_then(|s| default_chords(s).into_iter().next()) {
                    return Remap::To(d);
                }
            }
        }
        for id in self.over.keys() {
            if get(id).is_some_and(|s| default_chords(s).contains(pressed)) {
                return Remap::Freed;
            }
        }
        Remap::Same
    }
}

/// Chords del sistema que ninguna aplicación puede quitarle a Windows.
const SYSTEM_RESERVED: &[&str] = &["Alt+F4", "Alt+Tab", "Ctrl+Alt+Delete", "Ctrl+Shift+Escape"];

static ACTIVE: std::sync::RwLock<Option<KeyMap>> = std::sync::RwLock::new(None);

/// Fija la tabla efectiva del proceso (al arrancar y al reasignar desde Ajustes).
pub fn set_active(map: KeyMap) {
    let mut g = ACTIVE.write().unwrap_or_else(|p| p.into_inner());
    *g = if map == KeyMap::new() {
        None
    } else {
        Some(map)
    };
}

/// Copia de la tabla efectiva actual.
pub fn active() -> KeyMap {
    ACTIVE
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .clone()
        .unwrap_or_default()
}

/// Atajo del comando `id` en la tabla efectiva (lo que muestran menús, paleta y ayudas).
pub fn effective(id: &str) -> String {
    match &*ACTIVE.read().unwrap_or_else(|p| p.into_inner()) {
        Some(m) => m.keys(id),
        None => keys(id).to_string(),
    }
}

/// ¿`pressed` es el chord efectivo de `id`?
pub fn is_active_chord(id: &str, pressed: &KeyChord) -> bool {
    match &*ACTIVE.read().unwrap_or_else(|p| p.into_inner()) {
        Some(m) => m.is_chord(id, pressed),
        None => KeyMap::new().is_chord(id, pressed),
    }
}

/// Traduce la pulsación según la tabla efectiva (sin reasignaciones es siempre [`Remap::Same`], sin coste).
pub fn remap_active(pressed: &KeyChord) -> Remap {
    match &*ACTIVE.read().unwrap_or_else(|p| p.into_inner()) {
        Some(m) => m.remap(pressed),
        None => Remap::Same,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn ids_y_pares_tecla_ambito_son_unicos() {
        let mut ids = HashSet::new();
        let mut pairs = HashSet::new();
        for s in SHORTCUTS {
            assert!(ids.insert(s.id), "id repetido: {}", s.id);
            assert!(
                pairs.insert((s.keys, s.scope.label())),
                "tecla repetida en el mismo ámbito: {} ({})",
                s.keys,
                s.scope.label()
            );
            assert!(
                !s.keys.is_empty()
                    && !s.desc.is_empty()
                    && !s.keys.contains('|')
                    && !s.desc.contains('|'),
                "{}",
                s.id
            );
        }
    }

    #[test]
    fn los_ids_que_usa_el_codigo_existen() {
        for id in [
            FILE_MENU,
            HELP_MENU,
            OPEN_FOLDER,
            CLAUDE_HERE,
            RECOVER,
            USAGE,
            TOGGLE_WRAP,
            IMAGE_ZOOM_IN,
            IMAGE_ZOOM_OUT,
            IMAGE_FIT,
            IMAGE_ACTUAL,
        ] {
            assert!(!keys(id).is_empty(), "{id}");
        }
        assert_eq!(keys(RECOVER), "Ctrl+Shift+R");
        assert_eq!(keys(USAGE), "Ctrl+Shift+U");
    }

    #[test]
    fn cero_colisiones_por_ambito() {
        // Dos entradas con la misma tecla no pueden actuar en un mismo contexto de foco (Global/Terminals solapan con todo).
        for (i, a) in SHORTCUTS.iter().enumerate() {
            for b in &SHORTCUTS[i + 1..] {
                if !a.scope.overlaps(b.scope) {
                    continue;
                }
                for ka in canonical(a.keys) {
                    assert!(
                        !canonical(b.keys).contains(&ka),
                        "colisión: {} ({}) y {} ({}) comparten «{ka}»",
                        a.id,
                        a.scope.label(),
                        b.id,
                        b.scope.label()
                    );
                }
            }
        }
    }
    #[test]
    fn atajos_de_v1_8_story_126() {
        let esperados = [
            ("editor.find", "Ctrl+F"),
            ("editor.replace", "Ctrl+H"),
            ("editor.goto", "Ctrl+G"),
            ("editor.find_next", "F3"),
            ("editor.find_prev", "Shift+F3"),
            ("editor.close_file", "Ctrl+W"),
            ("editor.reopen_closed", "Alt+Shift+T"),
            ("editor.nav_back", "Alt+←"),
            ("editor.nav_forward", "Alt+→"),
            ("editor.diff_next", "Alt+F5"),
            ("editor.diff_prev", "Alt+Shift+F5"),
            ("editor.md_preview", "Ctrl+Shift+V"),
            ("editor.md_split", "Alt+Shift+V"),
            ("editor.comment", "Ctrl+/"),
            ("editor.dup_up", "Ctrl+Alt+Shift+↑"),
            ("editor.dup_down", "Ctrl+Alt+Shift+↓"),
            ("editor.move_up", "Alt+↑"),
            ("editor.move_down", "Alt+↓"),
            ("editor.select_next", "Ctrl+D"),
            ("editor.select_all_matches", "Alt+Shift+L"),
            ("editor.add_cursor", "Ctrl+clic"),
            ("editor.column_select", "Alt+Shift+clic"),
            ("outside.search_project", "Ctrl+Shift+F"),
        ];
        for (id, keys) in esperados {
            let s = get(id).unwrap_or_else(|| panic!("falta {id}"));
            assert_eq!(s.keys, keys, "{id}");
            assert!(!s.desc.is_empty());
        }
        assert!(get("editor.single_cursor").is_some());
        // los chords que ya existían siguen siendo suyos
        assert_eq!(
            resolve("Ctrl+Shift+T", Scope::Editor).map(|s| s.id),
            Some(OPEN_FOLDER)
        );
        assert_eq!(
            resolve("Ctrl+Shift+L", Scope::Editor).map(|s| s.id),
            Some(CLAUDE_HERE)
        );
        assert_eq!(
            resolve("Ctrl+Shift+V", Scope::Terminal).map(|s| s.id),
            Some("terminal.paste_always")
        );
        assert_eq!(
            resolve("Ctrl+Shift+V", Scope::Editor).map(|s| s.id),
            Some("editor.md_preview")
        );
        assert_eq!(resolve("Ctrl+W", Scope::Terminal), None);
    }

    #[test]
    fn atajos_de_v1_9_story_148() {
        let esperados = [
            (SEARCH_SCROLLBACK, "Ctrl+Shift+F", Scope::Terminal),
            (SESSION_HISTORY, "Ctrl+Shift+A", Scope::Global),
            (PROMPT_TEMPLATES, "Ctrl+Shift+I", Scope::Global),
            (SEND_TO_SESSIONS, "Ctrl+Shift+Q", Scope::Global),
        ];
        for (id, k, sc) in esperados {
            let s = get(id).unwrap_or_else(|| panic!("falta {id}"));
            assert_eq!((s.keys, s.scope), (k, sc), "{id}");
            assert!(!s.desc.is_empty());
            assert_eq!(is_reassignable(id), id != SEARCH_SCROLLBACK, "{id}");
        }
        // FR-109 AC4: el mismo chord según el foco
        let f = "Ctrl+Shift+F";
        assert_eq!(
            resolve(f, Scope::Terminal).map(|s| s.id),
            Some("terminal.search_scrollback")
        );
        for fuera in [
            Scope::OutsideTerminal,
            Scope::Tree,
            Scope::Editor,
            Scope::Viewer,
        ] {
            assert_eq!(
                resolve(f, fuera).map(|s| s.id),
                Some("outside.search_project"),
                "{fuera:?}"
            );
        }
        assert!(!Scope::Terminal.overlaps(Scope::OutsideTerminal));
        // sin choques con los vecinos
        assert_eq!(
            resolve("Ctrl+Shift+V", Scope::Terminal).map(|s| s.id),
            Some("terminal.paste_always")
        );
        assert_eq!(
            resolve("Ctrl+Shift+A", Scope::Terminal).map(|s| s.id),
            Some(SESSION_HISTORY)
        );
        // reasignar uno de los dos chords de F entre ámbitos disjuntos es válido; pisar el otro no
        let m = KeyMap::new();
        let kc = |s: &str| KeyChord::parse(s).unwrap();
        assert!(matches!(
            m.check(SEND_TO_SESSIONS, &kc("Ctrl+Shift+F")),
            Err(Reject::Conflict(_))
        ));
        // QA 148: la búsqueda en el historial no se reasigna (compartiría `Ctrl+Shift+F` con la búsqueda global)
        assert_eq!(
            m.check(SEARCH_SCROLLBACK, &kc("Ctrl+Shift+K")),
            Err(Reject::Reserved)
        );
    }

    #[test]
    fn check_dynamic_story_148() {
        let kc = |s: &str| KeyChord::parse(s).unwrap();
        assert_eq!(check_dynamic(&kc("Ctrl+Alt+1"), &[]), Err(Reject::AltGr));
        assert!(matches!(
            check_dynamic(&kc("Ctrl+Shift+D"), &[]),
            Err(Reject::Conflict(_))
        ));
        // chord de otro ámbito (terminal) también se rechaza: la tarea es global
        assert!(matches!(
            check_dynamic(&kc("Ctrl+Shift+F"), &[]),
            Err(Reject::Conflict(_))
        ));
        assert!(matches!(
            check_dynamic(&kc("Ctrl+Shift+Q"), &[]),
            Err(Reject::Conflict(_))
        ));
        assert_eq!(check_dynamic(&kc("Ctrl+Shift+F5"), &[]), Ok(()));
        assert_eq!(
            check_dynamic(&kc("Ctrl+Shift+F5"), &[kc("Ctrl+Shift+F5")]),
            Err(Reject::Taken)
        );
        assert_eq!(check_dynamic(&kc("Win+K"), &[]), Err(Reject::Win));
        assert_eq!(check_dynamic(&kc("Ctrl+B"), &[]), Err(Reject::TerminalKey));
        assert_eq!(check_dynamic(&kc("K"), &[]), Err(Reject::NeedsModifier));
        assert_eq!(check_dynamic(&kc("Alt+Z"), &[]), Err(Reject::TerminalKey));
        assert!(!Reject::Taken.message(&kc("Ctrl+Shift+F5")).is_empty());
    }

    #[test]
    fn el_registro_no_usa_chords_reservados_ni_ctrl_alt_imprimible() {
        for s in SHORTCUTS {
            assert!(!is_reserved(s.keys), "{} usa un chord reservado", s.id);
            assert!(
                !is_altgr_chord(s.keys),
                "{}: Ctrl+Alt+tecla imprimible es texto con AltGr",
                s.id
            );
        }
    }

    #[test]
    fn zoom_de_fuente_story_105_sin_colision_con_el_zoom_de_imagen() {
        // global: también con el foco en el terminal y en el visor de imágenes (donde `+`/`-`/`0` sin Ctrl son del zoom de la imagen)
        for scope in [Scope::Terminal, Scope::Tree, Scope::Editor, Scope::Image] {
            assert_eq!(resolve("Ctrl++", scope).map(|s| s.id), Some(FONT_ZOOM_IN));
            assert_eq!(resolve("Ctrl+-", scope).map(|s| s.id), Some(FONT_ZOOM_OUT));
            assert_eq!(
                resolve("Ctrl+0", scope).map(|s| s.id),
                Some(FONT_ZOOM_RESET)
            );
        }
        assert_eq!(
            resolve("+", Scope::Image).map(|s| s.id),
            Some(IMAGE_ZOOM_IN)
        );
        assert_eq!(
            resolve("-", Scope::Image).map(|s| s.id),
            Some(IMAGE_ZOOM_OUT)
        );
        assert_eq!(resolve("0", Scope::Image).map(|s| s.id), Some(IMAGE_FIT));
    }

    #[test]
    fn f2_story_115_renombra_pestana_fuera_del_arbol_y_del_terminal() {
        // en el árbol sigue siendo «Renombrar» del archivo; en el terminal no se intercepta; en visor/editor renombra la pestaña
        assert_eq!(
            resolve("F2", Scope::Tree).map(|s| s.id),
            Some("tree.rename")
        );
        assert_eq!(resolve("F2", Scope::Terminal), None);
        for scope in [Scope::Viewer, Scope::Editor, Scope::Image, Scope::Panel] {
            assert_eq!(resolve("F2", scope).map(|s| s.id), Some(RENAME_TAB));
        }
    }

    #[test]
    fn cambios_de_chord_de_la_story_106() {
        // árbol: Ctrl+B fuera del terminal (R85); dentro, Ctrl+Shift+B; Ctrl+Shift+F ya no
        assert_eq!(
            resolve("Ctrl+B", Scope::Tree).map(|s| s.id),
            Some(TOGGLE_TREE_OUTSIDE)
        );
        assert_eq!(
            resolve("Ctrl+B", Scope::Terminal),
            None,
            "en el terminal Ctrl+B es de readline"
        );
        assert_eq!(
            resolve("Ctrl+Shift+B", Scope::Terminal).map(|s| s.id),
            Some(TOGGLE_TREE)
        );
        // story 126: Ctrl+Shift+F ya no está reservado; es la búsqueda global fuera del terminal
        assert!(!is_reserved("ctrl+shift+f"));
        assert_eq!(
            resolve("Ctrl+Shift+F", Scope::Tree).map(|s| s.id),
            Some("outside.search_project")
        );
        // story 148: dentro del terminal es la búsqueda en el historial
        assert_eq!(
            resolve("Ctrl+Shift+F", Scope::Terminal).map(|s| s.id),
            Some(SEARCH_SCROLLBACK)
        );
        // Ctrl+1…9 globales, en cualquier orden de modificadores
        for d in 1..=9 {
            assert_eq!(
                resolve(&format!("Ctrl+{d}"), Scope::Terminal).map(|s| s.id),
                Some(PROJECT_N)
            );
        }
        // Ctrl+0 ya no está libre: desde la story 105 restablece la fuente (no es «proyecto 10»)
        assert_eq!(
            resolve("Ctrl+0", Scope::Terminal).map(|s| s.id),
            Some(FONT_ZOOM_RESET)
        );
        assert_eq!(
            resolve("shift+ctrl+u", Scope::Panel).map(|s| s.id),
            Some(USAGE)
        );
        // F1: solo fuera del terminal
        assert_eq!(resolve("F1", Scope::Terminal), None);
        assert_eq!(resolve("F1", Scope::Viewer).map(|s| s.id), Some(HELP_MENU));
        // ajuste de línea: Alt+Z (overlay NVIDIA) ya no se anuncia
        assert_eq!(resolve("Alt+Z", Scope::Viewer), None);
        assert_eq!(
            resolve("Alt+Shift+Z", Scope::Editor).map(|s| s.id),
            Some(TOGGLE_WRAP)
        );
        // F5 (story 120) sigue resolviendo en su ámbito
        assert_eq!(
            resolve("F5", Scope::Tree).map(|s| s.id),
            Some("tree.reload")
        );
        assert_eq!(resolve("F5", Scope::Terminal), None);
        assert_eq!(resolve("Ctrl+Espacio", Scope::Terminal), None);
        assert_eq!(
            resolve("Ctrl+Espacio", Scope::Editor).map(|s| s.id),
            Some("editor.complete")
        );
        assert_eq!(
            resolve("F5", Scope::Editor).map(|s| s.id),
            Some("editor.compare_disk")
        );
        // el chord libre de las divisiones alternativas
        assert_eq!(
            resolve("Ctrl+Shift+H", Scope::Terminal).map(|s| s.id),
            Some("terminals.split_cols_b")
        );
        assert_eq!(
            resolve("Ctrl+Shift+J", Scope::Terminal).map(|s| s.id),
            Some("terminals.split_rows_n")
        );
        assert_eq!(resolve("Ctrl+Shift+N", Scope::Terminal), None);
    }

    #[test]
    fn canonical_normaliza_orden_y_expande_grupos() {
        assert_eq!(canonical("Shift+Ctrl+Alt+X"), ["ctrl+alt+shift+x"]);
        assert_eq!(
            canonical("Ctrl+Shift+←/→"),
            ["ctrl+shift+←", "ctrl+shift+→"]
        );
        assert_eq!(canonical("Ctrl+1…3"), ["ctrl+1", "ctrl+2", "ctrl+3"]);
        assert_eq!(canonical("+"), ["+"]);
        assert_eq!(
            canonical("Esc (varios seleccionados)"),
            ["esc (varios seleccionados)"]
        );
    }

    #[test]
    fn altgr_no_dispara_atajos() {
        assert!(is_altgr_chord("Ctrl+Alt+U"));
        assert!(is_altgr_chord("alt+ctrl+7"));
        assert!(
            !is_altgr_chord("Ctrl+Alt+←/→"),
            "las flechas no producen texto"
        );
        assert!(!is_altgr_chord("Ctrl+Shift+U"));
        assert!(is_altgr_text(true, true, Some("ú")));
        assert!(!is_altgr_text(true, true, None));
        assert!(!is_altgr_text(true, false, Some("u")));
    }

    // ---------------------------------------------------------------- story 107: KeyChord y tabla efectiva
    fn kc(s: &str) -> KeyChord {
        KeyChord::parse(s).unwrap_or_else(|e| panic!("{s}: {e}"))
    }

    #[test]
    fn keychord_parse_y_formato_normalizan_el_orden() {
        assert_eq!(kc("Shift+Ctrl+P"), kc("ctrl+shift+p"));
        assert_eq!(kc("shift+alt+ctrl+x").to_config(), "Ctrl+Alt+Shift+X");
        assert_eq!(kc("Ctrl+AvPág").to_config(), "Ctrl+PageDown");
        assert_eq!(kc("Ctrl+PageDown").display(), "Ctrl+AvPág");
        assert_eq!(kc("Ctrl++").key, "+");
        assert_eq!(kc("Ctrl+←").display(), "Ctrl+←");
        assert_eq!(kc("f5").display(), "F5");
        assert_eq!(kc("Ctrl+Mayús+K").to_config(), "Ctrl+Shift+K");
        for s in [
            "",
            "Ctrl+",
            "Ctrl+Ctrl+B",
            "Hyper+B",
            "Ctrl+Shift",
            "F25",
            "Ctrl+AB",
        ] {
            assert!(KeyChord::parse(s).is_err(), "{s:?}");
        }
        // ida y vuelta de todo el registro que son chords
        for s in SHORTCUTS {
            for c in default_chords(s) {
                assert_eq!(KeyChord::parse(&c.to_config()).as_ref(), Ok(&c), "{}", s.id);
                assert_eq!(KeyChord::parse(&c.display()).as_ref(), Ok(&c), "{}", s.id);
            }
        }
    }

    #[test]
    fn los_reasignables_existen_y_tienen_un_chord() {
        for id in REASSIGNABLE {
            let s = get(id).unwrap_or_else(|| panic!("{id} no está en el registro"));
            assert_eq!(
                default_chords(s).len(),
                1,
                "{id}: un solo chord por defecto"
            );
        }
        for id in PROTECTED {
            assert!(is_reassignable(id));
        }
    }

    #[test]
    fn tabla_por_defecto_es_el_registro() {
        let m = KeyMap::new();
        for s in SHORTCUTS {
            assert_eq!(m.keys(s.id), s.keys);
        }
        assert_eq!(m.remap(&kc("Ctrl+Shift+D")), Remap::Same);
    }

    #[test]
    fn reasignar_a_un_chord_libre_remapea_y_libera_el_defecto() {
        let mut m = KeyMap::new();
        let nuevo = kc("Ctrl+Shift+Y");
        assert_eq!(m.check("terminals.split_cols", &nuevo), Ok(()));
        assert_eq!(
            m.set("terminals.split_cols", nuevo.clone()).as_deref(),
            Some("Ctrl+Shift+Y")
        );
        assert_eq!(m.keys("terminals.split_cols"), "Ctrl+Shift+Y");
        assert_eq!(m.remap(&nuevo), Remap::To(kc("Ctrl+Shift+D")));
        assert_eq!(m.remap(&kc("Ctrl+Shift+D")), Remap::Freed);
        assert_eq!(m.remap(&kc("Ctrl+Shift+E")), Remap::Same);
        assert!(m.is_chord("terminals.split_cols", &nuevo));
        assert!(!m.is_chord("terminals.split_cols", &kc("Ctrl+Shift+D")));
        // el chord liberado ya se puede dar a otro comando del mismo ámbito
        assert_eq!(m.check("terminals.split_rows", &kc("Ctrl+Shift+D")), Ok(()));
        // volver al defecto quita la clave
        assert_eq!(m.set("terminals.split_cols", kc("Ctrl+Shift+D")), None);
        assert!(!m.is_overridden("terminals.split_cols"));
    }

    #[test]
    fn conflicto_por_ambito_nombra_el_comando() {
        let m = KeyMap::new();
        match m.check("terminals.split_cols", &kc("Ctrl+Shift+E")) {
            Err(Reject::Conflict(s)) => assert_eq!(s.id, "terminals.split_rows"),
            o => panic!("{o:?}"),
        }
        match m.check("terminals.maximize", &kc("Ctrl+Shift+W")) {
            Err(r @ Reject::Conflict(s)) => {
                assert_eq!(s.id, "global.close_tab");
                assert!(r.message(&kc("Ctrl+Shift+W")).contains(s.desc));
            }
            o => panic!("{o:?}"),
        }
        // también frente a las teclas internas de una vista: Ctrl+S del editor
        assert!(matches!(
            m.check(TOGGLE_TREE_OUTSIDE, &kc("Ctrl+S")),
            Err(Reject::Conflict(_))
        ));
        // F2 de la pestaña no choca con el F2 del árbol (ámbitos sin foco en común) y F5 sí choca con «Recargar»
        assert_eq!(m.check(RENAME_TAB, &kc("F2")), Ok(()));
        assert!(matches!(
            m.check(TOGGLE_TREE_OUTSIDE, &kc("F5")),
            Err(Reject::Conflict(_))
        ));
    }

    #[test]
    fn nunca_reservados_altgr_ni_teclas_del_terminal() {
        let m = KeyMap::new();
        assert_eq!(m.check(USAGE, &kc("Alt+F4")), Err(Reject::Reserved));
        assert_eq!(m.check(USAGE, &kc("Win+U")), Err(Reject::Win));
        assert_eq!(m.check(USAGE, &kc("Ctrl+Alt+U")), Err(Reject::AltGr));
        assert_eq!(m.check(USAGE, &kc("Ctrl+Alt+7")), Err(Reject::AltGr));
        // Ctrl+Alt con una flecha no es texto
        assert_eq!(m.check(USAGE, &kc("Ctrl+Alt+Home")), Ok(()));
        assert_eq!(m.check(USAGE, &kc("U")), Err(Reject::NeedsModifier));
        assert_eq!(m.check(USAGE, &kc("Shift+U")), Err(Reject::NeedsModifier));
        // global: llega al terminal
        assert_eq!(m.check(USAGE, &kc("Ctrl+K")), Err(Reject::TerminalKey));
        assert_eq!(m.check(USAGE, &kc("Alt+K")), Err(Reject::TerminalKey));
        assert_eq!(m.check(USAGE, &kc("F7")), Err(Reject::TerminalKey));
        // fuera del terminal: Ctrl+letra y las F-teclas sí valen
        assert_eq!(m.check(TOGGLE_TREE_OUTSIDE, &kc("Ctrl+K")), Ok(()));
        assert_eq!(m.check(TOGGLE_TREE_OUTSIDE, &kc("F7")), Ok(()));
        // un comando que no es reasignable
        assert!(m.check("editor.save", &kc("Ctrl+K")).is_err());
    }

    #[test]
    fn alt_z_es_un_alias_oculto_del_ajuste_de_linea() {
        let m = KeyMap::new();
        assert!(m.is_chord(TOGGLE_WRAP, &kc("Alt+Z")));
        assert!(m.is_chord(TOGGLE_WRAP, &kc("Alt+Shift+Z")));
        assert!(matches!(
            m.check(TOGGLE_TREE_OUTSIDE, &kc("Alt+Z")),
            Err(Reject::Alias(_))
        ));
        // reasignado el ajuste de línea, Alt+Z deja de actuar
        let mut m2 = KeyMap::new();
        m2.set(TOGGLE_WRAP, kc("Alt+Shift+W"));
        assert!(!m2.is_chord(TOGGLE_WRAP, &kc("Alt+Z")));
        assert!(m2.is_chord(TOGGLE_WRAP, &kc("Alt+Shift+W")));
    }

    fn cfg(pairs: &[(&str, &str)]) -> std::collections::BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn desde_config_aplica_valido_y_avisa_de_lo_invalido() {
        let (m, issues) = KeyMap::from_config(&cfg(&[
            ("terminals.split_cols", "Ctrl+Shift+Y"),
            ("terminals.maximize", "Ctrl+Shift+O"), // conflicto
            ("global.usage", "Ctrl+Alt+U"),         // AltGr
            ("palette", "Ctrl+K"),                  // id desconocido
            ("editor.save", "Ctrl+K"),              // no reasignable
            ("global.close_tab", "Ctrl+Shift+Ñ"),   // válido
        ]));
        assert_eq!(m.keys("terminals.split_cols"), "Ctrl+Shift+Y");
        assert_eq!(
            m.keys("terminals.maximize"),
            "Ctrl+Shift+M",
            "inválido → defecto"
        );
        assert_eq!(m.keys(USAGE), "Ctrl+Shift+U");
        assert_eq!(m.keys("global.close_tab"), "Ctrl+Shift+Ñ");
        let keys: Vec<&str> = issues.iter().map(|(k, _)| k.as_str()).collect();
        for k in [
            "keys.global.usage",
            "keys.palette",
            "keys.editor.save",
            "keys.terminals.maximize",
        ] {
            assert!(keys.contains(&k), "{k} en {keys:?}");
        }
        assert!(!keys.contains(&"keys.terminals.split_cols"));
    }

    #[test]
    fn desde_config_un_intercambio_es_valido_y_un_choque_no() {
        let (m, issues) = KeyMap::from_config(&cfg(&[
            ("terminals.split_cols", "Ctrl+Shift+E"),
            ("terminals.split_rows", "Ctrl+Shift+D"),
        ]));
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(m.keys("terminals.split_cols"), "Ctrl+Shift+E");
        assert_eq!(m.keys("terminals.split_rows"), "Ctrl+Shift+D");
        // dos reasignados al mismo chord: cae uno solo
        let (m, issues) = KeyMap::from_config(&cfg(&[
            ("terminals.split_cols", "Ctrl+Shift+Y"),
            ("terminals.maximize", "Ctrl+Shift+Y"),
        ]));
        assert_eq!(issues.len(), 1, "{issues:?}");
        let quedan = ["terminals.split_cols", "terminals.maximize"]
            .iter()
            .filter(|i| m.is_overridden(i))
            .count();
        assert_eq!(quedan, 1);
    }

    #[test]
    fn cero_colisiones_con_overrides_aplicados() {
        let mut m = KeyMap::new();
        let plan = [
            ("terminals.split_cols", "Ctrl+Shift+Y"),
            ("terminals.split_rows", "Ctrl+Shift+D"), // toma el defecto liberado
            ("terminals.maximize", "Ctrl+Alt+←"),
            ("global.usage", "Ctrl+Shift+G"),
            (TOGGLE_TREE_OUTSIDE, "Ctrl+K"),
            (HELP_MENU, "F7"),
            (RENAME_TAB, "F8"),
        ];
        for (id, c) in plan {
            let c = kc(c);
            let r = m.check(id, &c);
            // Ctrl+Alt+← es del divisor: tiene que avisarse
            if id == "terminals.maximize" {
                assert!(matches!(r, Err(Reject::Conflict(_))), "{r:?}");
                continue;
            }
            assert_eq!(r, Ok(()), "{id} {c}");
            m.set(id, c);
        }
        for (i, a) in SHORTCUTS.iter().enumerate() {
            for b in &SHORTCUTS[i + 1..] {
                if !a.scope.overlaps(b.scope) {
                    continue;
                }
                let (ca, cb) = (m.chords_of(a), m.chords_of(b));
                for x in &ca {
                    assert!(!cb.contains(x), "colisión {} / {}: {x}", a.id, b.id);
                }
            }
        }
        // «Restablecer todo» devuelve el registro por defecto
        assert_eq!(m.reset_all().len(), plan.len() - 1);
        assert_eq!(m, KeyMap::new());
    }

    #[test]
    fn las_alternativas_de_pestanas_se_reasignan_sin_chocar() {
        let mut m = KeyMap::new();
        assert!(matches!(
            m.check("global.next_tab", &kc("Ctrl+Tab")),
            Err(Reject::Conflict(_))
        ));
        assert_eq!(m.check("global.next_tab", &kc("Ctrl+Shift+Down")), Ok(()));
        m.set("global.next_tab", kc("Ctrl+Shift+Down"));
        assert_eq!(m.keys("global.next_tab"), "Ctrl+Shift+↓");
    }
}
