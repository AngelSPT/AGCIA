//! Modelo puro del menú «Archivo» y de los comandos de la paleta (story 44, FR-29/30/27, architecture §9.3).
//! Sin UI ni disco: filas del desplegable a partir de [`FolderBook`], navegación con teclado y filtro de comandos.
use crate::folders::FolderBook;
use crate::viewer::fold_key;

/// Filas visibles de la paleta (UX §5): los comandos también caben en ellas.
pub const MAX_COMMANDS: usize = 8;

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
    /// «Recuperar terminal» (story 52): solo con un proyecto activo, como «Abrir Claude aquí».
    Recover,
    /// «Uso de IA y trabajo» (story 64): siempre visible, haya o no proyecto.
    Usage,
    /// «Ajustes» (story 104): siempre visible, haya o no proyecto.
    Settings,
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
        v.push(Row::Recover);
    }
    v.push(Row::Usage);
    v.push(Row::Settings);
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

/// Comando de la paleta (fuente `Commands`, prefijo `>`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    ClaudeHere,
    NewTerminal,
    /// Story 52: «Recuperar terminal».
    RecoverTerminal,
    /// Story 67 (QA 58 S3): «Ajuste de línea» del archivo abierto en el visor (`Alt+Shift+Z`).
    ToggleWrap,
    ToggleFavorite,
    ClearRecents,
    /// Story 104: «Ajustes» (siempre disponible).
    Settings,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CmdItem {
    pub cmd: Cmd,
    pub label: String,
    /// Atajo del comando (del registro `shortcuts`; vacío si no tiene).
    pub hint: &'static str,
}

/// Comandos disponibles: los de proyecto solo con una pestaña activa; «Fijar/Quitar» según su estado actual
/// (`pinned` = la carpeta activa ya es favorita); «Borrar recientes» solo si hay.
pub fn commands(
    has_project: bool,
    pinned: bool,
    has_recents: bool,
    has_viewer: bool,
) -> Vec<CmdItem> {
    use crate::shortcuts as sc;
    let item = |cmd, label: &str, hint| CmdItem {
        cmd,
        label: label.to_string(),
        hint,
    };
    let mut v = vec![];
    if has_project {
        v.push(item(
            Cmd::ClaudeHere,
            crate::empty::CLAUDE_HERE,
            sc::keys(sc::CLAUDE_HERE),
        ));
        v.push(item(Cmd::NewTerminal, NEW_TERMINAL, ""));
        v.push(item(
            Cmd::RecoverTerminal,
            RECOVER_TERMINAL,
            sc::keys(sc::RECOVER),
        ));
        if has_viewer {
            v.push(item(Cmd::ToggleWrap, WRAP, sc::keys(sc::TOGGLE_WRAP)));
        }
        v.push(item(
            Cmd::ToggleFavorite,
            if pinned { UNPIN_FOLDER } else { PIN_FOLDER },
            "",
        ));
    }
    if has_recents {
        v.push(item(Cmd::ClearRecents, CLEAR_RECENTS, ""));
    }
    v.push(item(Cmd::Settings, SETTINGS, ""));
    v
}

/// ¿La consulta de la paleta pide comandos (empieza por `>`)?
pub fn is_command_query(q: &str) -> bool {
    q.starts_with('>')
}

/// Índices (≤ [`MAX_COMMANDS`]) de los comandos cuya etiqueta contiene las letras de la consulta (sin el `>`) en orden,
/// sin distinguir mayúsculas ni acentos. Consulta vacía = todos. Filtro lineal (son 4).
pub fn filter(items: &[CmdItem], query: &str) -> Vec<usize> {
    let q = fold_key(query.trim_start_matches('>'), true);
    items
        .iter()
        .enumerate()
        .filter(|(_, it)| {
            let l = fold_key(&it.label, true);
            let mut it = l.iter();
            q.iter().all(|c| it.any(|x| x == c))
        })
        .map(|(i, _)| i)
        .take(MAX_COMMANDS)
        .collect()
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
    fn filas_del_menu_en_orden_y_con_secciones() {
        let r = rows(&book(), true, true);
        assert_eq!(r[0], Row::Open);
        assert_eq!(r[1], Row::ClaudeHere);
        assert_eq!(r[2], Row::Recover);
        assert_eq!(r[3], Row::Usage);
        assert_eq!(r[4], Row::Settings);
        assert_eq!(r[5], Row::Header(FAVORITES));
        assert_eq!(r[6], Row::Favorite("/home/u/a".into()));
        assert_eq!(r[7], Row::Favorite("/home/u/fija".into()));
        assert_eq!(r[8], Row::Header(RECENTS));
        // MRU: b primero; a es favorita
        assert_eq!(
            r[9],
            Row::Recent {
                path: "/home/u/b".into(),
                fav: false
            }
        );
        assert_eq!(
            r[10],
            Row::Recent {
                path: "/home/u/a".into(),
                fav: true
            }
        );
        assert_eq!(r[11], Row::ClearRecents);
        assert_eq!(r.len(), 12);
        // sin proyecto activo no hay «Abrir Claude aquí»
        assert!(!rows(&book(), false, true).contains(&Row::ClaudeHere));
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
                Row::Recover,
                Row::Usage,
                Row::Settings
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
                Row::Header(FAVORITES),
                Row::Empty(NO_FAVORITES),
                Row::Header(RECENTS),
                Row::Empty(NO_RECENTS)
            ]
        );
        assert_eq!(r.iter().filter(|x| x.selectable()).count(), 3);
    }

    #[test]
    fn la_navegacion_salta_cabeceras_y_se_detiene_en_los_extremos() {
        let r = rows(&book(), true, true);
        assert_eq!(first(&r), 0);
        assert_eq!(step(&r, 0, 1), 1);
        assert_eq!(step(&r, 4, 1), 6, "salta la cabecera «Favoritas»");
        assert_eq!(step(&r, 7, 1), 9, "salta la cabecera «Recientes»");
        assert_eq!(step(&r, 11, 1), 11, "no da la vuelta");
        assert_eq!(step(&r, 6, -1), 4);
        assert_eq!(step(&r, 0, -1), 0);
        let v = rows(&FolderBook::default(), false, true);
        assert_eq!(
            step(&v, 2, 1),
            2,
            "«Abrir carpeta…», «Uso de IA» y «Ajustes»: no da la vuelta"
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

    #[test]
    fn comandos_segun_contexto_y_estado_de_la_favorita() {
        let l = |v: Vec<CmdItem>| v.into_iter().map(|c| c.label).collect::<Vec<_>>();
        assert_eq!(
            l(commands(true, false, true, false)),
            [
                "Abrir Claude aquí",
                "Nuevo terminal",
                "Recuperar terminal",
                "Fijar carpeta como favorita",
                "Borrar recientes",
                "Ajustes"
            ]
        );
        assert_eq!(
            l(commands(true, true, false, false)),
            [
                "Abrir Claude aquí",
                "Nuevo terminal",
                "Recuperar terminal",
                "Quitar carpeta como favorita",
                "Ajustes"
            ]
        );
        // sin proyecto solo queda «Ajustes» (story 104: disponible siempre, también desde la propia vista)
        assert_eq!(l(commands(false, false, false, true)), ["Ajustes"]);
        // QA 58 S3: «Ajuste de línea» solo con un visor abierto, con su atajo del registro
        let w = commands(true, false, false, true);
        let wrap = w
            .iter()
            .find(|c| c.cmd == Cmd::ToggleWrap)
            .expect("comando de ajuste");
        assert_eq!(
            (wrap.label.as_str(), wrap.hint),
            ("Ajuste de línea", "Alt+Shift+Z")
        );
        assert!(!commands(true, false, false, false)
            .iter()
            .any(|c| c.cmd == Cmd::ToggleWrap));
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
    fn el_filtro_de_comandos_ignora_acentos_y_mayusculas_y_respeta_el_tope() {
        let c = commands(true, false, true, false);
        assert_eq!(filter(&c, ">").len(), 6, "consulta vacía = todos");
        assert_eq!(filter(&c, ">ajust"), vec![5]);
        assert_eq!(filter(&c, ">claude"), vec![0]);
        assert_eq!(filter(&c, ">ABRIR CLAUDE AQUI"), vec![0]);
        assert_eq!(filter(&c, ">fav"), vec![3]);
        assert_eq!(filter(&c, ">borr"), vec![4]);
        assert_eq!(filter(&c, ">recup"), vec![2]);
        assert!(filter(&c, ">zzz").is_empty());
        assert!(is_command_query(">x") && !is_command_query("x>"));
        let many: Vec<CmdItem> = (0..20)
            .map(|i| CmdItem {
                cmd: Cmd::NewTerminal,
                label: format!("c{i}"),
                hint: "",
            })
            .collect();
        assert_eq!(filter(&many, ">").len(), MAX_COMMANDS);
    }
}
