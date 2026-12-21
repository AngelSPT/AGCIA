//! Fin de turno interactivo en la pantalla activa de Codex CLI 0.179.0.
use super::{Context, LockOk, TermEvent, TermView};
use agm_core::term::TermState;
use alacritty_terminal::grid::{Dimensions, Row};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Observation {
    #[default]
    Absent,
    Done,
    /// La consulta encontró otro proceso. Esperar a que cambie la pantalla.
    Rejected,
}

fn starts_with(row: &Row<Cell>, prefix: &str) -> bool {
    prefix.chars().count() <= row.len()
        && row
            .into_iter()
            .map(|c| c.c)
            .zip(prefix.chars())
            .all(|(a, b)| a == b)
}

fn blank(row: &Row<Cell>) -> bool {
    row.into_iter().all(|c| c.c == ' ')
}

fn summary(row: &Row<Cell>, continuation: Option<&Row<Cell>>) -> bool {
    const PREFIX: &str = "  Worked for ";
    if !starts_with(row, PREFIX) {
        return false;
    }
    let Some(end) = continuation
        .unwrap_or(row)
        .into_iter()
        .rposition(|c| c.c != ' ')
    else {
        return false;
    };
    let len = end + 1 + continuation.map_or(0, |_| row.len());
    if !(PREFIX.len() + 1..=PREFIX.len() + 48).contains(&len) {
        return false;
    }
    let text: String = row
        .into_iter()
        .chain(continuation.into_iter().flatten())
        .skip(PREFIX.len())
        .take(len - PREFIX.len())
        .map(|c| c.c)
        .collect();
    let Some((duration, time)) = text.split_once(" • ") else {
        return false;
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let Some((hour, minute)) = time.split_once(':') else {
        return false;
    };
    !duration.trim().is_empty()
        && duration.split_whitespace().all(|part| {
            let Some((number, unit)) = part.split_at_checked(part.len().saturating_sub(1)) else {
                return false;
            };
            matches!(unit, "s" | "m" | "h") && digits(number.strip_prefix('<').unwrap_or(number))
        })
        && hour.len() <= 2
        && digits(hour)
        && minute.len() == 2
        && digits(minute)
}

fn visibly_done(state: &TermState) -> bool {
    let grid = state.term.grid();
    let cursor = grid.cursor.point;
    let bottom = grid.screen_lines() as i32;
    if grid.columns() < 21 || cursor.line.0 < 2 || cursor.line.0 >= bottom - 2 {
        return false;
    }
    // Coordenadas de la pantalla activa, incluso con el historial desplazado.
    let at = |row| &grid[Line(row)];
    let Some(prompt) = ((cursor.line.0 - 24).max(0)..=cursor.line.0)
        .rev()
        .find(|&row| starts_with(at(row), "› "))
    else {
        return false;
    };
    // El prompt va seguido de su pie, que puede ocupar varias filas o cambiar con la configuración.
    // Buscar desde el cursor permite que el borrador ocupe varias filas.
    let footer = (cursor.line.0 + 2..bottom)
        .find(|&row| blank(at(row - 1)) && starts_with(at(row), "  ") && !blank(at(row)));
    // Cualquier texto posterior al resumen, incluida la actividad «Working (… • esc to interrupt)»,
    // impide usar el resumen anterior como evidencia del turno actual.
    let Some(footer) = footer else {
        return false;
    };
    let Some(row) = (0..prompt).rev().find(|&row| !blank(at(row))) else {
        return false;
    };
    let wrapped = row > 0
        && at(row - 1)
            .last()
            .is_some_and(|c| c.flags.contains(Flags::WRAPLINE));
    let head = at(row - i32::from(wrapped));
    summary(head, wrapped.then(|| at(row)))
        && (head[Column(2)].flags.contains(Flags::DIM)
        // ConPTY puede normalizar el estilo tenue. Confirmar también el marcador
        // del cuadro y las indicaciones propias de Codex en el pie.
        || (at(prompt)[Column(0)].flags.contains(Flags::BOLD)
            && !at(prompt).into_iter().any(|c| c.flags.contains(Flags::DIM))
            && (footer..bottom).any(|row| {
                starts_with(at(row), "  ← for agents") || starts_with(at(row), "  ? for shortcuts")
            })))
}

impl TermView {
    pub(crate) fn codex_turn_done(&self) -> bool {
        self.codex_turn == Observation::Done
    }

    pub(crate) fn reject_codex_turn(&mut self) {
        if self.codex_turn_done() {
            self.codex_turn = Observation::Rejected;
        }
    }

    pub(super) fn clear_codex_turn(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.codex_turn) == Observation::Done {
            cx.emit(TermEvent::CodexTurnChanged);
        }
    }

    pub(super) fn check_codex_turn(&mut self, cx: &mut Context<Self>) {
        let done = self.tmux.is_some()
            && !self.copy_mode
            && self.session_alive()
            && self
                .with_session(|s| visibly_done(&s.term.lock_ok()))
                .unwrap_or_default();
        if !done {
            self.clear_codex_turn(cx);
        } else if self.codex_turn == Observation::Absent {
            self.codex_turn = Observation::Done;
            cx.emit(TermEvent::CodexTurnChanged);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{visibly_done, TermState};
    use alacritty_terminal::grid::Scroll;

    fn screen(cols: u16, rows: u16, text: &str, cursor: usize) -> TermState {
        let mut state = TermState::new(cols, rows, Default::default());
        let bytes = format!("{}\x1b[{cursor};3H", text.replace('\n', "\r\n"));
        for fragment in bytes.as_bytes().chunks(7) {
            state.advance(fragment);
        }
        state
    }

    #[test]
    fn reconoce_fin_con_pie_estrecho_y_distinta_duracion() {
        let text = "\x1b[12;1H\x1b[2m  Worked for 1m 20s • 15:50\x1b[0m\n\n\n\n\n\n\n\n\n\x1b[1m›\x1b[0m \x1b[2mAsk Codex to do anythin\x1b[0m\n\n  gpt-5.4 default · /tmp/\n  agm186-lab/project ·\n  hola\n  ← for agents   ⚠ 1 · f2";
        assert!(visibly_done(&screen(26, 26, text, 21)));
        let text = "\x1b[7;1H\x1b[2m  Worked for <1s • 9:51\x1b[0m\n\n\n› borrador propio\n\n  modelo personalizado";
        assert!(visibly_done(&screen(38, 13, text, 10)));
    }

    #[test]
    fn working_mas_reciente_y_dialogo_de_permiso_reemplazan_el_fin() {
        let prompt = "\x1b[1m›\x1b[0m \x1b[2mAsk Codex to do anything\x1b[0m\n\n  gpt-5.4 default · /tmp/\n  ← for agents · ? for shortcuts";
        let ended = "\x1b[2m  Worked for 5s • 15:50\x1b[0m";
        for status in [
            "◦ Working (0s • esc to interrupt)",
            "• Working (1s • esc to interrupt)",
        ] {
            let text = format!("{ended}\n\n{status}\n\n{prompt}");
            assert!(!visibly_done(&screen(60, 10, &text, 5)));
        }
        let permit = format!("{ended}\n\n  Would you like to run the following command?\n\n› 1. Yes, proceed (y)\n  2. No\n\n  Press enter to confirm or esc to cancel");
        assert!(!visibly_done(&screen(60, 10, &permit, 8)));
    }

    #[test]
    fn ignora_citas_fragmentos_e_historial() {
        let prompt = "\x1b[1m›\x1b[0m \x1b[2mAsk Codex to do anything\x1b[0m\n\n  gpt-5.4 default · /tmp/\n  ← for agents · ? for shortcuts";
        for output in [
            "",
            "  Worked for 5s • 15:50",
            "\x1b[2m  Worked for \x1b[0m",
            "\x1b[2m  Worked for 5s\x1b[0m",
            "\x1b[2m  Worked for 5s • 15:50\x1b[0m, dice la documentación",
        ] {
            assert!(!visibly_done(&screen(
                70,
                9,
                &format!("{output}\n\n{prompt}"),
                3
            )));
        }
        let output = format!("\x1b[2m  Worked for 5s • 15:50\x1b[0m\n\n{prompt}");
        let mut state = screen(60, 9, &output, 3);
        assert!(visibly_done(&state));
        state.advance(b"\x1b[9;1H\n\n\n\n\n\n\n\n\n\n");
        state.term.scroll_display(Scroll::Top);
        assert!(!visibly_done(&state));
    }

    #[test]
    fn reconoce_compositor_con_atenuacion_normalizada() {
        let text = "  Worked for 5s • 15:50\n\n\x1b[1m›\x1b[0m Ask Codex to do anything\n\n  gpt-5.4 default · /tmp/\n  ← for agents · ? for shortcuts";
        assert!(visibly_done(&screen(60, 9, text, 3)));
        assert!(!visibly_done(&screen(
            60,
            9,
            &text.replace("← for agents", "Texto sin pista"),
            3
        )));
    }
}
