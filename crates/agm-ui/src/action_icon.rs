//! Iconos de las barras de acciones. La tinta se hereda del control y su tema.
use crate::theme as th;
use agm_core::{claude::AgentId, layout::PaneKind};
use agm_theme::Theme;
use gpui::*;

/// Geometría en una rejilla de 24 unidades, centrada en un área de clic mayor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Icon {
    Close,
    Plus,
    Minus,
    Folder,
    Expand,
    Collapse,
    Save,
    Eye,
    EyeOff,
    Code,
    Split,
    Edit,
    Check,
    Left,
    Right,
    Up,
    Down,
    Search,
    Refresh,
    Terminal,
    Panel,
    History,
    Git,
    Send,
    Next,
    Settings,
    Book,
    Chart,
    Bell,
    Muted,
    Copy,
    Agent(AgentId),
}

impl From<PaneKind> for Icon {
    fn from(kind: PaneKind) -> Self {
        match kind {
            PaneKind::Bash => Self::Terminal,
            PaneKind::Claude => Self::Agent(AgentId::Claude),
            PaneKind::Codex => Self::Agent(AgentId::Codex),
            PaneKind::Antigravity => Self::Agent(AgentId::Antigravity),
            PaneKind::OpenCode => Self::Agent(AgentId::OpenCode),
        }
    }
}

macro_rules! stroke {
    ($path:literal) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="black" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"><path d=""#,
            $path, r#""/></svg>"#
        ).as_bytes()
    };
}

impl Icon {
    fn svg(self) -> &'static [u8] {
        match self {
            Self::Close => stroke!("M6 6l12 12M6 18L18 6"),
            Self::Folder => stroke!("M3 6q0-2 2-2h5l3 3h6q2 0 2 2v9q0 2-2 2H5q-2 0-2-2ZM3 10h18"),
            Self::Minus => stroke!("M4 12h16"),
            Self::Plus => stroke!("M12 4v16M4 12h16"),
            Self::Expand => stroke!("M4 10V4h6m4 0h6v6m0 4v6h-6m-4 0H4v-6"),
            Self::Collapse => stroke!("M4 9h5V4m6 0v5h5m0 6h-5v5m-6 0v-5H4"),
            Self::Save => stroke!("M5 3h11l5 5v11q0 2-2 2H5q-2 0-2-2V5q0-2 2-2ZM7 3v6h9V3M7 21v-7h10v7"),
            Self::Eye => stroke!("M2 12Q12-3 22 12Q12 27 2 12ZM15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0"),
            Self::EyeOff => stroke!("M3 3l18 18M10.6 10.6a2 2 0 0 0 2.8 2.8M9.9 5.2A11 11 0 0 1 12 5c5.5 0 9.5 7 9.5 7a16 16 0 0 1-3.2 3.8M6.2 6.2C3.8 7.8 2.5 12 2.5 12s4 7 9.5 7a10 10 0 0 0 3-.5"),
            Self::Code => stroke!("M7 6l-5 6 5 6M17 6l5 6-5 6M14 4l-4 16"),
            Self::Split => stroke!("M4 4h16q1 0 1 1v14q0 1-1 1H4q-1 0-1-1V5q0-1 1-1ZM12 4v16"),
            Self::Edit => stroke!("M4 16L16 4q1-1 2 0l2 2q1 1 0 2L8 20l-5 1ZM14 6l4 4"),
            Self::Check => stroke!("M4 12l5 5L20 6"),
            Self::Left => stroke!("M15 5l-7 7 7 7"),
            Self::Right => stroke!("M9 5l7 7-7 7"),
            Self::Up => stroke!("M5 15l7-7 7 7"),
            Self::Down => stroke!("M5 9l7 7 7-7"),
            Self::Search => stroke!("M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0ZM15 15l6 6"),
            Self::Refresh => stroke!("M20 9a8.4 8.4 0 1 0 0 6M20 4v5h-5"),
            Self::Terminal => stroke!("M4 5l7 7-7 7m8 0h8"),
            Self::Panel => stroke!("M3 4h7v9H3ZM14 4h7v5h-7ZM3 17h7v3H3ZM14 13h7v7h-7Z"),
            Self::History => stroke!("M3 4v6h6M3.5 10a8.5 8.5 0 1 1 2 8M12 7v5l3 2"),
            Self::Git => stroke!("M6 3v13M9 19a3 3 0 1 1-6 0 3 3 0 1 1 6 0ZM21 6a3 3 0 1 1-6 0 3 3 0 1 1 6 0ZM18 9q0 8-9 9"),
            Self::Send => stroke!("M3 4l18 8-18 8 3-8ZM6 12h15"),
            Self::Next => stroke!("M3 8h9m-9 5h7m-7 5h6m6-12 6 6-6 6"),
            Self::Settings => stroke!("M3 7h5m4 0h9M3 17h9m4 0h5M8 5h4v4H8ZM12 15h4v4h-4Z"),
            Self::Book => stroke!("M12 6Q7 3 2 5v14q5-2 10 1 5-3 10-1V5q-5-2-10 1v14"),
            Self::Chart => stroke!("M4 4v16h16M9 15v-4m5 4V6m5 9V9"),
            Self::Bell => stroke!("M5 10a7 7 0 0 1 14 0v4l2 3H3l2-3ZM10 20q2 3 4 0"),
            Self::Muted => stroke!("M3 3l18 18M9 4q8-3 10 6v4M5 8v6l-2 3h14m-7 3q2 3 4 0"),
            Self::Copy => stroke!("M9 9h11v12H9ZM5 15H3V3h11v2"),
            Self::Agent(agent) => match agent {
                AgentId::Claude => include_bytes!("../assets/agents/claude.svg"),
                AgentId::Antigravity => include_bytes!("../assets/agents/antigravity.svg"),
                AgentId::Codex => include_bytes!("../assets/agents/codex.svg"),
                AgentId::Gemini => include_bytes!("../assets/agents/gemini.svg"),
                AgentId::OpenCode => include_bytes!("../assets/agents/opencode.svg"),
            },
        }
    }
}

/// El menú y la paleta comparten las etiquetas canónicas de agm-core.
pub(crate) fn command_icon(label: &str) -> Option<Icon> {
    use agm_core::{empty, file_menu as menu};
    Some(match label {
        empty::CLAUDE_HERE => PaneKind::Claude.into(),
        empty::CODEX_HERE => PaneKind::Codex.into(),
        empty::ANTIGRAVITY_HERE => PaneKind::Antigravity.into(),
        empty::OPENCODE_HERE => PaneKind::OpenCode.into(),
        menu::OPEN_FOLDER => Icon::Folder,
        menu::RECOVER_TERMINAL | menu::NEW_TERMINAL => Icon::Terminal,
        menu::USAGE => Icon::Chart,
        menu::SETTINGS => Icon::Settings,
        menu::MANUAL => Icon::Book,
        menu::GIT_REVIEW => Icon::Git,
        menu::MD_PREVIEW => Icon::Eye,
        menu::NEXT_ATTENTION => Icon::Next,
        menu::CLEAR_RECENTS => Icon::Close,
        _ => return None,
    })
}

pub(crate) fn glyph(icon: Icon) -> Div {
    let t = agm_theme::active();
    let size = if let Icon::Agent(_) = icon {
        t.heights.checkbox + t.space.s1
    } else {
        t.space.s4
    };
    // Svg::data de GPUI solo pinta cuando el color se fija en el propio SVG.
    // El lienzo permite usar la tinta calculada del control (hover, foco o deshabilitado)
    // y la misma máscara en el atlas para todos los temas y estados.
    div().flex_none().size(px(size)).child(
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                let color = window.text_style().color;
                let path = SharedString::from(format!("agcia/action/{icon:?}"));
                let _ = window.paint_svg(
                    bounds,
                    path,
                    Some(icon.svg()),
                    Default::default(),
                    color,
                    cx,
                );
            },
        )
        .size_full(),
    )
}

pub(crate) fn button(
    id: impl Into<ElementId>,
    icon: Icon,
    tip: impl Into<String>,
    t: &Theme,
) -> Stateful<Div> {
    button_if(id, icon, tip, t, true)
}

pub(crate) fn button_if(
    id: impl Into<ElementId>,
    icon: Icon,
    tip: impl Into<String>,
    t: &Theme,
    enabled: bool,
) -> Stateful<Div> {
    let tip = tip.into();
    th::control_icon_if(id, t, enabled)
        .tooltip(move |_, cx| cx.new(|_| crate::tabs::DragGhost(tip.clone())).into())
        .child(glyph(icon))
}

#[cfg(test)]
mod tests {
    use super::{command_icon, Icon, PaneKind};
    use agm_core::empty;

    #[test]
    fn la_paleta_y_los_paneles_comparten_la_marca_de_cada_agente() {
        for (kind, label) in [
            (PaneKind::Claude, empty::CLAUDE_HERE),
            (PaneKind::Antigravity, empty::ANTIGRAVITY_HERE),
            (PaneKind::Codex, empty::CODEX_HERE),
            (PaneKind::OpenCode, empty::OPENCODE_HERE),
        ] {
            let icon = Icon::from(kind);
            assert_eq!(command_icon(label), Some(icon));
            assert!(matches!(icon, Icon::Agent(_)));
            let svg = std::str::from_utf8(icon.svg()).unwrap();
            assert!(svg.contains("<path"));
        }
    }
}
