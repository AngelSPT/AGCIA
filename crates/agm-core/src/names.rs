//! Nombres de pestañas y terminales puestos por el usuario (story 115, FR-91, S222). Puro y sin UI.
//!
//! Todo es ETIQUETA: ni el nombre de la pestaña ni el de un terminal ni su número tocan jamás la sesión tmux (AC3, S222).
//! Un terminal se muestra como `<nombre> <número>` («bash 1»); el usuario puede cambiar el nombre, el número o ambos
//! escribiendo en la propia fila («build», «bash 3», «build 2»). Volver al texto por defecto restablece.
use crate::layout::PaneKind;
use crate::state::sanitize_label;

/// Tope del número mostrado de un terminal (3 dígitos).
pub const MAX_NUM: u32 = 999;

fn kind_name(kind: PaneKind) -> &'static str {
    match kind {
        PaneKind::Bash => "bash",
        PaneKind::Claude => "claude",
        PaneKind::Antigravity => "agy",
        PaneKind::Codex => "codex",
        PaneKind::OpenCode => "opencode",
    }
}

/// Título visible de una pestaña: el nombre del usuario o, sin él, el del proyecto.
pub fn tab_title<'a>(project: &'a str, name: Option<&'a str>) -> &'a str {
    name.filter(|n| !n.is_empty()).unwrap_or(project)
}

/// Etiqueta de una fila de la lista de terminales. Sin `label`: tipo + (`num` o sufijo `n` de la sesión `<slug>-<n>` + 1);
/// sin sufijo reconocible se muestra el nombre de la sesión tal cual. Con `label`: ese nombre, seguido de `num` si lo hay.
pub fn pane_label(kind: PaneKind, session: &str, label: Option<&str>, num: Option<u32>) -> String {
    match (label.filter(|l| !l.is_empty()), num) {
        (Some(l), Some(n)) => format!("{l} {n}"),
        (Some(l), None) => l.to_string(),
        (None, Some(n)) => format!("{} {n}", kind_name(kind)),
        (None, None) => match crate::model::parse_session(session) {
            Some((_, n)) => format!("{} {}", kind_name(kind), n + 1),
            None => format!("{} {session}", kind_name(kind)),
        },
    }
}

/// Interpreta lo escrito al editar la fila: `(label, num)` a guardar. El texto por defecto (o uno que coincide con el
/// tipo y el número de la sesión) restablece ambos; un número final («bash 3», «build 2») fija `num`; solo dígitos («7»)
/// renumeran conservando el tipo; el nombre «bash»/«claude» del propio tipo no cuenta como nombre propio.
pub fn parse_pane_edit(kind: PaneKind, session: &str, text: &str) -> (Option<String>, Option<u32>) {
    let Some(t) = sanitize_label(text) else {
        return (None, None);
    };
    if t == pane_label(kind, session, None, None) {
        return (None, None);
    }
    let (name, num) = match t.rsplit_once(char::is_whitespace) {
        Some((head, tail))
            if !head.trim().is_empty()
                && !tail.is_empty()
                && tail.len() <= 3
                && tail.bytes().all(|b| b.is_ascii_digit()) =>
        {
            (head.trim().to_string(), tail.parse::<u32>().ok())
        }
        _ if t.len() <= 3 && t.bytes().all(|b| b.is_ascii_digit()) => {
            (String::new(), t.parse::<u32>().ok())
        }
        _ => (t.clone(), None),
    };
    let num = num.map(|n| n.clamp(1, MAX_NUM));
    let label = if name.is_empty() || name == kind_name(kind) {
        None
    } else {
        Some(name)
    };
    (label, num)
}

#[cfg(test)]
mod tests {
    use super::*;
    use PaneKind::{Bash, Claude};

    #[test]
    fn titulo_de_pestana_usa_el_nombre_o_el_proyecto() {
        assert_eq!(tab_title("agm", None), "agm");
        assert_eq!(tab_title("agm", Some("")), "agm");
        assert_eq!(tab_title("agm", Some("Backend")), "Backend");
    }

    #[test]
    fn etiqueta_por_defecto_numera_desde_1_y_respeta_label_y_num() {
        assert_eq!(pane_label(Bash, "p-0", None, None), "bash 1");
        assert_eq!(pane_label(Claude, "p-1", None, None), "claude 2");
        assert_eq!(pane_label(PaneKind::Codex, "p-2", None, None), "codex 3");
        assert_eq!(
            pane_label(PaneKind::OpenCode, "p-3", None, None),
            "opencode 4"
        );
        assert_eq!(pane_label(Bash, "rara", None, None), "bash rara");
        // renumerar («bash 1 | bash 3»)
        assert_eq!(pane_label(Bash, "p-2", None, Some(1)), "bash 1");
        assert_eq!(pane_label(Bash, "p-0", None, Some(3)), "bash 3");
        assert_eq!(pane_label(Bash, "p-0", Some("build"), None), "build");
        assert_eq!(pane_label(Bash, "p-0", Some("build"), Some(2)), "build 2");
    }

    #[test]
    fn edicion_de_la_fila_nombre_numero_o_restablecer() {
        let e = |t| parse_pane_edit(Bash, "p-0", t);
        assert_eq!(e("bash 1"), (None, None), "el texto por defecto restablece");
        assert_eq!(e("bash 3"), (None, Some(3)), "renumerar");
        assert_eq!(e("7"), (None, Some(7)));
        assert_eq!(e("build"), (Some("build".into()), None));
        assert_eq!(e("build 2"), (Some("build".into()), Some(2)));
        assert_eq!(e("mi servidor web"), (Some("mi servidor web".into()), None));
        assert_eq!(e("  "), (None, None));
        assert_eq!(
            e("x 123456"),
            (Some("x 123456".into()), None),
            "más de 4 dígitos es texto"
        );
        assert_eq!(e("bash"), (None, None));
        // ida y vuelta con la etiqueta
        let (l, n) = e("api 5");
        assert_eq!(pane_label(Bash, "p-0", l.as_deref(), n), "api 5");
        let (l, n) = e("bash 3");
        assert_eq!(pane_label(Bash, "p-0", l.as_deref(), n), "bash 3");
    }
}
