//! Diálogo de comando de Codex CLI 0.179.0. La rejilla solo aporta una pista.
//! Con tmux se comprueba también el proceso actual, incluso al arrancar desde Bash.
use super::{AgentId, Context, LockOk, TermEvent, TermView};
use agm_core::term::TermState;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Approval {
    #[default]
    Absent,
    Checking,
    OtherProcess,
    Visible,
}

fn candidate(state: &TermState) -> bool {
    let grid = state.term.grid();
    let rows = grid.screen_lines();
    // Camino habitual de cada Wake: mirar solo el inicio de las últimas filas, sin asignar.
    if grid.display_offset() != 0
        || grid.columns() < 12
        || !(rows.saturating_sub(5)..rows).any(|row| {
            let line = &grid[Line(row as i32)];
            (0..=4).any(|start| {
                "Press "
                    .chars()
                    .enumerate()
                    .all(|(i, c)| line[Column(start + i)].c == c)
            })
        })
    {
        return false;
    }
    // El pie puede ocupar varias líneas. No buscar en el historial ni aceptar
    // un ejemplo citado en una conversación que ya volvió al cuadro de entrada.
    let text = state.bottom_text(rows.min(80));
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let Some(body) = compact.strip_suffix("Pressentertoconfirmoresctocancel") else {
        return false;
    };
    let Some((_, dialog)) = body.rsplit_once("Wouldyouliketorunthefollowingcommand?") else {
        return false;
    };
    let Some((before, options)) = dialog.rsplit_once("1.Yes,proceed(y)") else {
        return false;
    };
    // En paneles bajos Codex recorta la tercera opción y conserva el pie.
    let negative = "No,andtellCodexwhattododifferently(esc)";
    let persistent = "2.Yes,anddon'taskagain";
    let selected = dialog.contains("›1.") || options.contains("›2.") || options.contains("›3.");
    selected
        && before.contains('$')
        && (options.ends_with(negative) || (rows <= 16 && options.contains(persistent)))
}

impl TermView {
    pub(crate) fn codex_approval(&self) -> bool {
        self.approval == Approval::Visible
    }

    pub(crate) fn codex_approval_pending(&self) -> bool {
        matches!(self.approval, Approval::Checking | Approval::Visible)
    }

    fn has_command_dialog(&self) -> bool {
        !self.client_exited
            && self.ended.is_none()
            && !self.watch.dead
            && (self.tmux.is_some() || self.launch_agent == Some(AgentId::Codex))
            && self
                .with_session(|s| candidate(&s.term.lock_ok()))
                .unwrap_or(false)
    }

    pub(super) fn clear_codex_approval(&mut self, cx: &mut Context<Self>) {
        if self.approval == Approval::Checking {
            self.approval_seq = self.approval_seq.wrapping_add(1);
        }
        if std::mem::take(&mut self.approval) == Approval::Visible {
            cx.emit(TermEvent::CodexApprovalChanged);
        }
    }

    pub(super) fn check_codex_approval(&mut self, cx: &mut Context<Self>) {
        if !self.has_command_dialog() {
            self.clear_codex_approval(cx);
            return;
        }
        if self.approval != Approval::Absent {
            return;
        }
        let Some(ops) = &self.tmux else {
            self.approval = Approval::Visible;
            cx.emit(TermEvent::CodexApprovalChanged);
            return;
        };
        self.approval = Approval::Checking;
        let seq = self.approval_seq;
        let query = ops.paste_context.clone();
        cx.spawn(async move |this, cx| {
            let context = cx.background_executor().spawn(async move { query() }).await;
            let _ = this.update(cx, |v, cx| {
                if v.approval_seq != seq || v.approval != Approval::Checking {
                    return;
                }
                if !v.has_command_dialog() || context.is_none() {
                    v.approval = Approval::Absent;
                } else if context
                    .is_some_and(|c| agm_core::agents::fg_agent(&c.command) == Some(AgentId::Codex))
                {
                    v.approval = Approval::Visible;
                    cx.emit(TermEvent::CodexApprovalChanged);
                } else {
                    v.approval = Approval::OtherProcess;
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{candidate, TermState};

    const WIDE: &str = "  Would you like to run the following command?\n\n  Environment: local\n\n  Reason: ¿Permites ejecutar este comando de prueba?\n\n  $ echo prueba\n\n\n› 1. Yes, proceed (y)\n  2. Yes, and don't ask again for commands that start with `echo prueba` (p)\n  3. No, and tell Codex what to do differently (esc)\n\n  Press enter to confirm or esc to cancel\n";
    fn screen(text: &str, cols: u16, rows: u16) -> TermState {
        let mut state = TermState::new(cols, rows, Default::default());
        for part in text.replace('\n', "\r\n").as_bytes().chunks(7) {
            state.advance(part);
        }
        state
    }

    #[test]
    fn codex_fragmentado_cambia_seleccion_y_se_retira_al_responder() {
        let mut state = screen(&format!("\x1b[10;1H{WIDE}"), 105, 24);
        assert!(candidate(&state));
        state.advance(b"\x1b[2J\x1b[H");
        assert!(!candidate(&state));
        let moved = WIDE.replace("› 1.", "  1.").replace("  3.", "› 3.");
        assert!(candidate(&screen(&moved, 85, 15)));
    }

    #[test]
    fn codex_dividido_y_sin_opcion_persistente() {
        let narrow = "  Would you like to run the\n  following command?\n\n  Reason: prueba\n  $ echo prueba\n\n› 1. Yes, proceed (y)\n  2. No, and tell Codex what to do\n     differently (esc)\n\n  Press enter to confirm or esc to\n  cancel\n";
        assert!(candidate(&screen(narrow, 38, 13)));
        let short = "  Would you like to run the following command?\n\n  Environment: local\n\n  Reason: ¿Permites ejecutar este comando de prueba?\n\n  $ echo prueba\n\n  1. Yes, proceed (y)\n› 2. Yes, and don't ask again for commands that start with `echo\n     prueba` (p)\n  Press enter to confirm or esc to cancel\n";
        assert!(candidate(&screen(short, 65, 13)));
    }

    #[test]
    fn ignora_texto_citado_parcial_y_otros_dialogos() {
        for text in [
            WIDE.replace(
                "run the following command",
                "send input to the existing terminal",
            ),
            WIDE.replace("›", " "),
            WIDE.replace("$ echo prueba", ""),
            WIDE.replace("cancel", ""),
            format!("{WIDE}› nueva pregunta"),
            WIDE.replace("Yes, proceed", "Yes, allow"),
        ] {
            assert!(!candidate(&screen(&text, 100, 16)));
        }
    }
}
