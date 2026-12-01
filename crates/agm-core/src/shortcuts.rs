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
    sc!("editor.save", "Ctrl+S", Editor, "Guardar"),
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
/// `Ctrl+Shift+F` fue «mostrar/ocultar el árbol» hasta la v1.6; queda libre para la búsqueda global de la v1.8.
pub const RESERVED: &[&str] = &["Ctrl+Shift+F"];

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
        assert_eq!(resolve("Ctrl+Shift+F", Scope::Global), None);
        assert!(is_reserved("ctrl+shift+f"));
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
}
