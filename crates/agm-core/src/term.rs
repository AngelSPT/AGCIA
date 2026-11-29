//! Emulación headless sobre `alacritty_terminal` (Apache-2.0). Los bytes se parsean bajo lock en el hilo lector;
//! `vte` conserva el estado del decodificador UTF-8 entre llamadas, así que los cortes de lectura son seguros.
use crate::pty::SharedPty;
use alacritty_terminal::event::{Event as TermEvent, EventListener, WindowSize};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{Processor, Rgb};
use std::sync::{Arc, Mutex, OnceLock};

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

/// Colores del terminal: salen del tema (`theme.terminal`, story 23/NFR-9); la UI los usa para pintar y el core para
/// responder a OSC 4/10/11.
pub type Rgb3 = (u8, u8, u8);
/// `0xRRGGBB` -> `(r, g, b)`.
pub const fn rgb3(c: u32) -> Rgb3 {
    ((c >> 16) as u8, (c >> 8) as u8, c as u8)
}
/// Primer plano por defecto del terminal.
pub fn def_fg() -> Rgb3 {
    rgb3(agm_theme::dark().terminal.fg)
}
/// Fondo por defecto del terminal.
pub fn def_bg() -> Rgb3 {
    rgb3(agm_theme::dark().terminal.bg)
}
/// Color ANSI `i` (0..=15) del tema.
pub fn ansi(i: usize) -> Rgb3 {
    rgb3(agm_theme::dark().terminal.ansi[i])
}
/// Color de la paleta indexada de 256 (16 ANSI + cubo 6x6x6 + grises).
pub fn indexed(i: usize) -> Rgb3 {
    if i < 16 {
        ansi(i)
    } else if i < 232 {
        let n = i - 16;
        let f = |v: usize| if v == 0 { 0 } else { (55 + v * 40) as u8 };
        (f(n / 36), f((n / 6) % 6), f(n % 6))
    } else {
        let v = (8 + (i - 232) * 10) as u8;
        (v, v, v)
    }
}

type ColorFmt = Arc<dyn Fn(Rgb) -> String + Sync + Send>;
type SizeFmt = Arc<dyn Fn(WindowSize) -> String + Sync + Send>;

/// Eventos del emulador que necesitan el estado de `Term` para responder: el listener los encola (se invoca con el
/// lock de la rejilla tomado) y `TermState::advance` los resuelve al terminar de parsear.
enum Pending {
    Color(usize, ColorFmt),
    Size(SizeFmt),
}

/// Reenvía las respuestas del emulador a la PTY: DSR/CPR/DA1/DA2 (`PtyWrite`, directas), consultas de color OSC 4/10/11/12 y de
/// tamaño CSI 14 t (vía `Pending`), y OSC 52 de escritura (`ClipboardStore`, para que la UI lo copie; tmux con
/// `set-clipboard on` lo emite al copiar). OSC 52 de LECTURA se ignora a propósito (exfiltraría el portapapeles).
#[derive(Clone, Default)]
pub struct Listener {
    pub pty: Arc<OnceLock<SharedPty>>,
    pending: Arc<Mutex<Vec<Pending>>>,
    clipboard: Arc<Mutex<Vec<String>>>,
}
impl EventListener for Listener {
    fn send_event(&self, ev: TermEvent) {
        match ev {
            TermEvent::PtyWrite(s) => {
                if let Some(p) = self.pty.get() {
                    p.write(s.as_bytes());
                }
            }
            TermEvent::ColorRequest(i, f) => {
                self.pending.lock().unwrap().push(Pending::Color(i, f))
            }
            TermEvent::TextAreaSizeRequest(f) => {
                self.pending.lock().unwrap().push(Pending::Size(f))
            }
            TermEvent::ClipboardStore(_, text) => self.clipboard.lock().unwrap().push(text),
            _ => {}
        }
    }
}

pub struct TermState {
    pub term: Term<Listener>,
    parser: Processor,
    listener: Listener,
    /// tamaño de celda en píxeles (lo fija la UI; responde a CSI 14 t)
    cell_px: (u16, u16),
}

impl TermState {
    pub fn new(cols: u16, rows: u16, listener: Listener) -> Self {
        // Sonda: AGM_KITTY=1 activa el protocolo de teclado Kitty en el emulador (ConPTY no lo reenvía, ver docs/compat-tui.md).
        let cfg = Config {
            kitty_keyboard: std::env::var("AGM_KITTY")
                .map(|v| v == "1")
                .unwrap_or(false),
            ..Config::default()
        };
        let term = Term::new(
            cfg,
            &TSize {
                cols: cols as usize,
                rows: rows as usize,
            },
            listener.clone(),
        );
        TermState {
            term,
            parser: Processor::new(),
            listener,
            cell_px: (8, 16),
        }
    }
    pub fn set_cell_px(&mut self, w: u16, h: u16) {
        self.cell_px = (w.max(1), h.max(1));
    }
    pub fn advance(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.term, bytes);
        self.answer_pending();
    }
    fn answer_pending(&mut self) {
        let items: Vec<Pending> = std::mem::take(&mut *self.listener.pending.lock().unwrap());
        for it in items {
            let reply = match it {
                Pending::Color(i, f) => {
                    let (r, g, b) = match self.term.colors()[i] {
                        Some(c) => (c.r, c.g, c.b),
                        None => match i {
                            0..=255 => indexed(i),
                            257 => def_bg(),
                            _ => def_fg(),
                        },
                    };
                    f(Rgb { r, g, b })
                }
                Pending::Size(f) => f(WindowSize {
                    num_lines: self.term.screen_lines() as u16,
                    num_cols: self.term.columns() as u16,
                    cell_width: self.cell_px.0,
                    cell_height: self.cell_px.1,
                }),
            };
            if let Some(p) = self.listener.pty.get() {
                p.write(reply.as_bytes());
            }
        }
    }
    /// Textos que la aplicación pidió copiar al portapapeles (OSC 52), vaciados.
    pub fn take_clipboard(&mut self) -> Vec<String> {
        std::mem::take(&mut *self.listener.clipboard.lock().unwrap())
    }
    /// Vencimiento de la actualización sincronizada (DEC 2026) abierta, si la hay. La UI debe repintar entonces aunque no
    /// llegue más salida.
    pub fn sync_deadline(&self) -> Option<std::time::Instant> {
        self.parser.sync_timeout().sync_timeout()
    }
    /// Cierra una actualización sincronizada (DEC 2026) vencida. Devuelve true si cambió la rejilla.
    pub fn poll_sync(&mut self) -> bool {
        if let Some(dl) = self.sync_deadline() {
            if std::time::Instant::now() >= dl {
                self.parser.stop_sync(&mut self.term);
                self.answer_pending();
                return true;
            }
        }
        false
    }
    pub fn resize(&mut self, cols: u16, rows: u16) {
        let (cols, rows) = (cols.clamp(1, 32767), rows.clamp(1, 32767));
        self.term.resize(TSize {
            cols: cols as usize,
            rows: rows as usize,
        });
    }
    pub fn is_alt_screen(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }
    /// Texto de las últimas `n` filas de la rejilla visible (tmux dibuja ahí la línea de «proceso terminado», S47). Barato:
    /// solo `n` filas, sin asignar la pantalla entera.
    pub fn bottom_text(&self, n: usize) -> String {
        let g = self.term.grid();
        let rows = g.screen_lines();
        let mut out = String::new();
        for l in rows.saturating_sub(n)..rows {
            for c in 0..g.columns() {
                let cell = &g[Point::new(Line(l as i32), Column(c))];
                if !cell
                    .flags
                    .contains(alacritty_terminal::term::cell::Flags::WIDE_CHAR_SPACER)
                {
                    out.push(cell.c);
                }
            }
            out.push('\n');
        }
        out
    }
    /// Texto de la rejilla visible (respeta el desplazamiento por el historial), una línea por fila (sin espacios finales).
    pub fn screen_text(&self) -> String {
        let g = self.term.grid();
        let off = g.display_offset() as i32;
        let mut out = String::new();
        for l in 0..g.screen_lines() {
            let mut row = String::new();
            for c in 0..g.columns() {
                let cell = &g[Point::new(Line(l as i32 - off), Column(c))];
                // los espaciadores de caracteres anchos no aportan texto
                if cell
                    .flags
                    .contains(alacritty_terminal::term::cell::Flags::WIDE_CHAR_SPACER)
                {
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
            assert!(
                s.screen_text().contains("echo ñ😀 ok"),
                "corte en {cut}: {:?}",
                s.screen_text()
            );
        }
    }

    struct Rec(Mutex<Vec<u8>>);
    impl crate::pty::PtyIo for Rec {
        fn write(&self, d: &[u8]) {
            self.0.lock().unwrap().extend_from_slice(d);
        }
        fn resize(&self, _: u16, _: u16) {}
        fn close(&self) {}
        fn exit_code(&self) -> Option<i64> {
            None
        }
    }
    fn st_rec() -> (TermState, Arc<Rec>) {
        let l = Listener::default();
        let rec = Arc::new(Rec(Mutex::new(Vec::new())));
        let _ = l.pty.set(rec.clone());
        (TermState::new(40, 5, l), rec)
    }
    fn sent(r: &Rec) -> String {
        String::from_utf8_lossy(&r.0.lock().unwrap()).into_owned()
    }

    #[test]
    fn responde_da1_da2_dsr_cpr() {
        let (mut s, r) = st_rec();
        s.advance(b"\x1b[c\x1b[>c\x1b[5n\x1b[3;4H\x1b[6n");
        let t = sent(&r);
        assert!(t.contains("\x1b[?6c"), "DA1: {t:?}");
        assert!(t.contains("\x1b[>0;"), "DA2: {t:?}");
        assert!(t.contains("\x1b[0n"), "DSR 5: {t:?}");
        assert!(t.contains("\x1b[3;4R"), "CPR: {t:?}");
    }

    #[test]
    fn responde_osc_colores_y_tamano() {
        let (mut s, r) = st_rec();
        s.set_cell_px(9, 20);
        s.advance(b"\x1b]11;?\x07\x1b]10;?\x1b\\\x1b]4;1;?\x07\x1b[14t\x1b[18t");
        let t = sent(&r);
        // Story 23: las respuestas salen del tema (`theme.terminal`), no de una paleta propia del core.
        let th = agm_theme::dark().terminal;
        let hex = |c: u32| {
            format!(
                "rgb:{0:02x}{0:02x}/{1:02x}{1:02x}/{2:02x}{2:02x}",
                (c >> 16) & 255,
                (c >> 8) & 255,
                c & 255
            )
        };
        assert!(
            t.contains(&format!("\x1b]11;{}\x07", hex(th.bg))),
            "OSC 11: {t:?}"
        );
        assert!(
            t.contains(&format!("\x1b]10;{}\x1b\\", hex(th.fg))),
            "OSC 10: {t:?}"
        );
        assert!(
            t.contains(&format!("\x1b]4;1;{}\x07", hex(th.ansi[1]))),
            "OSC 4: {t:?}"
        );
        assert!(t.contains("\x1b[4;100;360t"), "CSI 14 t: {t:?}");
        assert!(t.contains("\x1b[8;5;40t"), "CSI 18 t: {t:?}");
    }

    #[test]
    fn osc52_escribe_y_no_lee() {
        let (mut s, r) = st_rec();
        s.advance(b"\x1b]52;c;aG9sYQ==\x07\x1b]52;c;?\x07");
        assert_eq!(s.take_clipboard(), vec!["hola".to_string()]);
        assert_eq!(sent(&r), "", "OSC 52 de lectura no debe responder");
    }

    #[test]
    fn dec2026_retiene_y_vence_sin_mas_salida() {
        let mut s = st();
        s.advance(b"base\x1b[?2026hNUEVO");
        assert!(
            s.screen_text().contains("base") && !s.screen_text().contains("NUEVO"),
            "retenido: {:?}",
            s.screen_text()
        );
        let dl = s.sync_deadline().expect("sync abierta");
        assert!(!s.poll_sync());
        std::thread::sleep(
            dl.saturating_duration_since(std::time::Instant::now())
                + std::time::Duration::from_millis(5),
        );
        assert!(s.poll_sync(), "debe cerrarse al vencer el timeout");
        assert!(s.screen_text().contains("NUEVO"));
        assert!(s.sync_deadline().is_none());
        // cierre normal
        s.advance(b"\x1b[?2026hX\x1b[?2026l");
        assert!(s.screen_text().contains("X") && s.sync_deadline().is_none());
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
