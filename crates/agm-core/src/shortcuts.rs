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
pub const HELP_MENU: &str = "global.help_menu";
pub const OPEN_FOLDER: &str = "global.open_folder";
pub const CLAUDE_HERE: &str = "terminals.claude_here";
pub const RECOVER: &str = "terminals.recover";
pub const USAGE: &str = "global.usage";
pub const TOGGLE_WRAP: &str = "viewer.wrap";
pub const IMAGE_ZOOM_IN: &str = "image.zoom_in";
pub const IMAGE_ZOOM_OUT: &str = "image.zoom_out";
pub const IMAGE_FIT: &str = "image.fit";
pub const IMAGE_ACTUAL: &str = "image.actual";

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
    sc!(HELP_MENU, "F1", Global, "Abrir el menú Ayuda"),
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
        "Buscar archivo por nombre"
    ),
    sc!(
        "global.toggle_tree",
        "Ctrl+Shift+F",
        Global,
        "Mostrar u ocultar el árbol"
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
        "Ctrl+Alt+U",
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
        "Ctrl+Shift+B",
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
        "Ctrl+Shift+N",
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
    // ---- visor y editor
    sc!(
        TOGGLE_WRAP,
        "Alt+Z",
        ViewerEditor,
        "Activar o desactivar el ajuste de línea"
    ),
    sc!(
        "viewer.wrap_shift",
        "Alt+Shift+Z",
        ViewerEditor,
        "Ajuste de línea (alternativa)"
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
        assert_eq!(keys(USAGE), "Ctrl+Alt+U");
    }
}
