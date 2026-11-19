//! Emulación headless sobre `alacritty_terminal` (Apache-2.0). Los bytes se parsean bajo lock en el hilo lector;
//! `vte` conserva el estado del decodificador UTF-8 entre llamadas, así que los cortes de lectura son seguros.
use crate::pty::SharedPty;
use alacritty_terminal::event::{Event as TermEvent, EventListener};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::Processor;
use std::sync::{Arc, OnceLock};

pub struct TSize {
    pub cols: usize,
    pub rows: usize,
}
impl Dimensions for TSize {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

/// Reenvía las respuestas del emulador (DSR, consultas de color…) a la PTY.
#[derive(Clone, Default)]
pub struct Listener {
    pub pty: Arc<OnceLock<SharedPty>>,
}
impl EventListener for Listener {
    fn send_event(&self, ev: TermEvent) {
        if let TermEvent::PtyWrite(s) = ev {
            if let Some(p) = self.pty.get() {
                p.write(s.as_bytes());
            }
        }
    }
}

pub struct TermState {
    pub term: Term<Listener>,
    parser: Processor,
}

impl TermState {
    pub fn new(cols: u16, rows: u16, listener: Listener) -> Self {
        let term = Term::new(Config::default(), &TSize { cols: cols as usize, rows: rows as usize }, listener);
        TermState { term, parser: Processor::new() }
    }
    pub fn advance(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.term, bytes);
    }
    /// Cierra una actualización sincronizada (DEC 2026) vencida. Devuelve true si cambió la rejilla.
    pub fn poll_sync(&mut self) -> bool {
        if let Some(dl) = self.parser.sync_timeout().sync_timeout() {
            if std::time::Instant::now() >= dl {
                self.parser.stop_sync(&mut self.term);
                return true;
            }
        }
        false
    }
    pub fn resize(&mut self, cols: u16, rows: u16) {
        let (cols, rows) = (cols.clamp(1, 32767), rows.clamp(1, 32767));
        self.term.resize(TSize { cols: cols as usize, rows: rows as usize });
    }
    pub fn is_alt_screen(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }
    /// Texto de la rejilla visible, una línea por fila (sin espacios finales).
    pub fn screen_text(&self) -> String {
        let g = self.term.grid();
        let mut out = String::new();
        for l in 0..g.screen_lines() {
            let mut row = String::new();
            for c in 0..g.columns() {
                let cell = &g[Point::new(Line(l as i32), Column(c))];
                // los espaciadores de caracteres anchos no aportan texto
                if cell.flags.contains(alacritty_terminal::term::cell::Flags::WIDE_CHAR_SPACER) {
                    continue;
                }
                row.push(cell.c);
            }
            out.push_str(row.trim_end());
            out.push('\n');
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st() -> TermState {
        TermState::new(40, 5, Listener::default())
    }

    #[test]
    fn utf8_cortado_en_cualquier_byte() {
        let data = "echo ñ😀 ok\r\n".as_bytes();
        for cut in 1..data.len() {
            let mut s = st();
            s.advance(&data[..cut]);
            s.advance(&data[cut..]);
            assert!(s.screen_text().contains("echo ñ😀 ok"), "corte en {cut}: {:?}", s.screen_text());
        }
    }

    #[test]
    fn alt_screen_entra_y_sale() {
        let mut s = st();
        s.advance(b"MAIN\r\n\x1b[?1049h\x1b[HALT");
        assert!(s.is_alt_screen());
        assert!(!s.screen_text().contains("MAIN"));
        s.advance(b"\x1b[?1049l");
        assert!(!s.is_alt_screen());
        let t = s.screen_text();
        assert!(t.contains("MAIN") && !t.contains("ALT"), "{t:?}");
    }
}
