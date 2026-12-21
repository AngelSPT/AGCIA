//! Paleta de archivos (`Ctrl+Shift+P`, story 14/20): consulta, índice normalizado y resultados.
//!
//! - Texto: la consulta se edita SOLO con el texto que Windows entrega por WM_CHAR/IME (teclas muertas, AltGr,
//!   composición). El terminal sigue enfocado (así no se le envía ESC[O/ESC[I de foco) pero, con la paleta abierta, su
//!   `EntityInputHandler` desvía ese texto a [`PaletteView::commit`]/[`PaletteView::preedit`] vía `InputGate`: ni
//!   llega a la PTY ni se queda como `´a` literal (QA 19). Las teclas de texto del `KeyDown` NO se consumen aquí.
//! - Búsqueda: el índice (claves sin acentos ni mayúsculas) se construye en un hilo de fondo al abrir; cada pulsación
//!   lanza una búsqueda en segundo plano con un número de generación y una pulsación nueva cancela la anterior
//!   (comprobación cada 1024 rutas), sin bloquear el hilo de UI.
use crate::icons;
use crate::theme::{self as th, ActiveTheme};
use agm_core::file_menu::{self, Cmd, CmdItem};
use agm_core::viewer::FuzzyIndex;
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

/// Filas visibles como máximo (UX §5).
pub const PALETTE_ROWS: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaletteEvent {
    /// Esc / Ctrl+P / Ctrl+Shift+P: cerrar sin elegir.
    Close,
    /// Enter sobre un resultado: ruta relativa elegida.
    Pick(String),
    /// Enter sobre un comando (consulta con prefijo `>`, story 44, FR-27/29).
    Command(Cmd),
    /// Enter con `:N` (story 108): ir a la línea N (1-based) del archivo abierto en el visor.
    Line(u32),
}

pub struct PaletteView {
    query: String,
    /// Texto en composición (tecla muerta pendiente / IME): se pinta subrayado y aún no forma parte de la consulta.
    preedit: String,
    files: Arc<Vec<String>>,
    /// `None` mientras se construye en segundo plano.
    index: Option<Arc<FuzzyIndex>>,
    results: Vec<usize>,
    sel: usize,
    /// Generación de la última consulta: una búsqueda en vuelo con otra generación se descarta.
    gen: Arc<AtomicU64>,
    log: Arc<dyn Fn(String)>,
    /// Fuente `Commands` (prefijo `>`): los de la pestaña activa al abrir la paleta. En ese modo `results` indexa aquí.
    commands: Vec<CmdItem>,
    /// Story 108: abierta como «paleta de comandos» (`Ctrl+Shift+P`): lista comandos sin escribir `>`.
    cmd_base: bool,
    /// Hay un archivo abierto en el visor (modo `:` línea disponible).
    has_viewer: bool,
    /// Primera fila visible de la lista de comandos (la lista desplaza; se ven [`PALETTE_ROWS`]).
    top: usize,
    appear: crate::motion::Motion,
}

impl EventEmitter<PaletteEvent> for PaletteView {}

/// `:42` → 42 (entero positivo tras el `:`).
fn line_of(q: &str) -> Option<u32> {
    q.strip_prefix(':')?
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|n| *n > 0)
}

/// Sin caracteres de control (un `\r` pegado o un Tab no deben acabar en la consulta).
fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}

impl PaletteView {
    pub fn new(files: Vec<String>, log: Arc<dyn Fn(String)>, cx: &mut Context<Self>) -> Self {
        let files = Arc::new(files);
        let results: Vec<usize> = (0..files.len().min(PALETTE_ROWS)).collect();
        let (f2, t0) = (files.clone(), Instant::now());
        cx.spawn(async move |this, cx| {
            let idx = cx
                .background_executor()
                .spawn(async move { Arc::new(FuzzyIndex::new(&f2)) })
                .await;
            let ms = t0.elapsed().as_secs_f64() * 1000.;
            let _ = this.update(cx, |p, cx| {
                (p.log)(format!(
                    "paleta: indice de {} rutas listo en {ms:.1} ms",
                    idx.len()
                ));
                p.index = Some(idx);
                p.search(cx);
            });
        })
        .detach();
        PaletteView {
            query: String::new(),
            preedit: String::new(),
            files,
            index: None,
            results,
            sel: 0,
            gen: Arc::new(AtomicU64::new(0)),
            log,
            commands: Vec::new(),
            cmd_base: false,
            has_viewer: false,
            top: 0,
            appear: crate::motion::entrance_motion(cx.theme()),
        }
    }

    /// Fija los comandos de la fuente `Commands` (story 44).
    pub fn set_commands(&mut self, c: Vec<CmdItem>) {
        self.commands = c;
        if self.command_mode() {
            self.results = file_menu::filter(&self.commands, &self.query);
            self.sel = 0;
            self.top = 0;
        }
    }

    /// Actualiza los comandos con la paleta ya abierta (p. ej. tras releer `tasks.toml`), conservando consulta y selección.
    pub fn update_commands(&mut self, c: Vec<CmdItem>, cx: &mut Context<Self>) {
        self.commands = c;
        if self.command_mode() {
            self.results = file_menu::filter(&self.commands, &self.query);
            self.sel = self.sel.min(self.results.len().saturating_sub(1));
            self.ensure_visible();
            cx.notify();
        }
    }

    /// Story 108: abre en modo comandos (sin `>`); `Ctrl+P` lo deja en archivos.
    pub fn set_command_base(&mut self, on: bool) {
        self.cmd_base = on;
        if on {
            self.results = file_menu::filter(&self.commands, &self.query);
            self.sel = 0;
            self.top = 0;
        }
    }

    /// Story 108: ¿hay visor? (habilita `:N`).
    pub fn set_has_viewer(&mut self, on: bool) {
        self.has_viewer = on;
    }

    fn command_mode(&self) -> bool {
        self.cmd_base || file_menu::is_command_query(&self.query)
    }

    /// Modo `:N` (ir a la línea): la consulta empieza por `:` y la paleta no es la de comandos.
    fn line_mode(&self) -> bool {
        !self.cmd_base && self.query.starts_with(':')
    }

    /// Número de línea pedido (`:42`); `None` si falta o no es un entero positivo.
    fn line_target(&self) -> Option<u32> {
        line_of(&self.query)
    }

    /// Mantiene la selección dentro de las [`PALETTE_ROWS`] filas visibles.
    fn ensure_visible(&mut self) {
        if self.sel < self.top {
            self.top = self.sel;
        } else if self.sel >= self.top + PALETTE_ROWS {
            self.top = self.sel + 1 - PALETTE_ROWS;
        }
    }

    /// Comando seleccionado (habilitado o no).
    fn selected_item(&self) -> Option<&CmdItem> {
        self.command_mode()
            .then(|| {
                self.results
                    .get(self.sel)
                    .and_then(|i| self.commands.get(*i))
            })
            .flatten()
    }

    /// Comando seleccionado SOLO si está habilitado (R88: uno deshabilitado nunca se ejecuta).
    pub fn selected_command(&self) -> Option<Cmd> {
        self.selected_item().filter(|c| c.enabled).map(|c| c.cmd)
    }

    #[cfg(feature = "test-hooks")]
    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn selected_path(&self) -> Option<String> {
        self.results
            .get(self.sel)
            .and_then(|i| self.files.get(*i))
            .cloned()
    }

    /// Fija la consulta entera (gancho de pruebas `palette:`) y busca.
    #[cfg(feature = "test-hooks")]
    pub fn set_query(&mut self, q: &str, cx: &mut Context<Self>) {
        self.query = clean(q);
        self.preedit.clear();
        self.search(cx);
    }

    /// Texto confirmado por WM_CHAR/IME (`´`+`a` llega ya como `á`).
    pub fn commit(&mut self, text: &str, cx: &mut Context<Self>) {
        self.preedit.clear();
        let t = clean(text);
        if !t.is_empty() {
            self.query.push_str(&t);
            self.search(cx);
        }
        cx.notify();
    }

    /// Texto en composición (tecla muerta pendiente); `""` lo limpia.
    pub fn preedit(&mut self, text: &str, cx: &mut Context<Self>) {
        self.preedit = clean(text);
        cx.notify();
    }

    /// Lanza la búsqueda en segundo plano; cancela la anterior cambiando de generación.
    fn search(&mut self, cx: &mut Context<Self>) {
        let my = self.gen.fetch_add(1, Ordering::SeqCst) + 1;
        if self.command_mode() {
            // Fuente `Commands`: filtro difuso puro y síncrono (< 50 ms con 200); invalida cualquier búsqueda de archivos.
            self.results = file_menu::filter(&self.commands, &self.query);
            self.sel = 0;
            self.top = 0;
            cx.notify();
            return;
        }
        if self.line_mode() {
            self.results.clear();
            self.sel = 0;
            cx.notify();
            return;
        }
        let Some(idx) = self.index.clone() else {
            return;
        }; // al estar listo el índice se vuelve a buscar
        if self.query.chars().all(char::is_whitespace) {
            self.results = (0..self.files.len().min(PALETTE_ROWS)).collect();
            self.sel = 0;
            cx.notify();
            return;
        }
        let (q, gen, t0) = (self.query.clone(), self.gen.clone(), Instant::now());
        cx.spawn(async move |this, cx| {
            let g2 = gen.clone();
            let r = cx
                .background_executor()
                .spawn(async move {
                    let t = Instant::now();
                    let r = idx.filter(&q, PALETTE_ROWS, &|| g2.load(Ordering::Relaxed) != my);
                    (q, r, t.elapsed().as_secs_f64() * 1000.)
                })
                .await;
            let (q, r, search_ms) = r;
            let Some(r) = r else { return }; // cancelada por una pulsación posterior
            let _ = this.update(cx, |p, cx| {
                if p.gen.load(Ordering::SeqCst) != my {
                    return;
                }
                p.results = r;
                p.sel = 0;
                (p.log)(format!("paleta: '{q}' -> {} resultados; busqueda {search_ms:.2} ms, pulsacion->resultado {:.2} ms", p.results.len(), t0.elapsed().as_secs_f64() * 1000.));
                cx.notify();
            });
        })
        .detach();
    }

    /// Tecla con la paleta abierta. Devuelve `true` si se consume (no debe seguir al terminal ni a los atajos).
    /// Las teclas que producen TEXTO no se consumen: su texto llega por el camino de WM_CHAR/IME.
    pub fn key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let ks = &ev.keystroke;
        let m = &ks.modifiers;
        match ks.key.as_str() {
            "escape" => cx.emit(PaletteEvent::Close),
            // Ctrl+P y Ctrl+Shift+P cierran (alternan) la paleta
            "p" if m.control && !m.alt => cx.emit(PaletteEvent::Close),
            "enter" if self.line_mode() => {
                if let (true, Some(n)) = (self.has_viewer, self.line_target()) {
                    cx.emit(PaletteEvent::Line(n));
                }
            }
            "enter" if self.command_mode() => match (self.selected_command(), self.selected_item())
            {
                (Some(c), _) => cx.emit(PaletteEvent::Command(c)),
                // deshabilitado: visible pero sin efecto; la paleta sigue abierta
                (None, Some(_)) => {}
                (None, None) => cx.emit(PaletteEvent::Close),
            },
            "enter" => match self.selected_path() {
                Some(p) => cx.emit(PaletteEvent::Pick(p)),
                None => cx.emit(PaletteEvent::Close),
            },
            "down" => self.sel = (self.sel + 1).min(self.results.len().saturating_sub(1)),
            "up" => self.sel = self.sel.saturating_sub(1),
            "pagedown" => self.sel = (self.sel + 6).min(self.results.len().saturating_sub(1)),
            "pageup" => self.sel = self.sel.saturating_sub(6),
            "home" if !m.control => self.sel = 0,
            "end" if !m.control => self.sel = self.results.len().saturating_sub(1),
            "backspace" => {
                if self.preedit.is_empty() {
                    if m.control {
                        self.query.clear();
                    } else {
                        self.query.pop();
                    }
                    self.search(cx);
                }
            }
            "v" if m.control && !m.alt => {
                if let Some(t) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    let line = t.lines().next().unwrap_or("").to_string();
                    self.commit(&line, cx);
                }
            }
            _ if crate::keys::is_text_key(ks) => return false,
            _ => {}
        }
        self.ensure_visible();
        cx.notify();
        true
    }
}

/// Rangos de bytes de `text` (que empieza en el carácter `char_off` de la ruta) cuyas letras están en `pos`.
fn match_ranges(text: &str, char_off: usize, pos: &[usize]) -> Vec<std::ops::Range<usize>> {
    text.char_indices()
        .enumerate()
        .filter(|(k, _)| pos.contains(&(char_off + k)))
        .map(|(_, (b, c))| b..b + c.len_utf8())
        .collect()
}

/// Texto con las letras coincidentes en `accent.text` y peso 500 (UX §5).
fn highlighted(text: &str, char_off: usize, pos: &[usize], on: HighlightStyle) -> StyledText {
    let hl: Vec<(std::ops::Range<usize>, HighlightStyle)> = match_ranges(text, char_off, pos)
        .into_iter()
        .map(|r| (r, on))
        .collect();
    StyledText::new(text.to_string()).with_highlights(hl)
}

impl Render for PaletteView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let v = crate::motion::step(&mut self.appear, window);
        let t = cx.theme();
        let c = th::color;
        // Coincidencias: `accent.text` solo en la fila activa; en las demás `fg.primary` (maqueta, S46); ambas en peso 500.
        let style_with = |col: u32| HighlightStyle {
            color: Some(c(col)),
            font_weight: Some(th::weight(t.text.md.weight)),
            ..Default::default()
        };
        let (on_style, off_style) = (style_with(t.accent.text), style_with(t.fg.primary));
        let query = self.query.clone();
        let mut list = div().py(px(t.space.s1)).flex().flex_col();
        let cmd_mode = self.command_mode();
        for (k, i) in self.results.iter().enumerate().filter(|_| !cmd_mode) {
            let path = self.files.get(*i).cloned().unwrap_or_default();
            let (dir, name) = path
                .rsplit_once('/')
                .map_or(("", path.as_str()), |(d, n)| (d, n));
            let on = k == self.sel;
            let hl = if on { on_style } else { off_style };
            let pos = agm_core::viewer::fuzzy_positions(&path, &query);
            let name_off = path.chars().count() - name.chars().count();
            // Fila activa: `selection` + barra de 2 px de acento a la izquierda (UX §5); el relleno compensa la barra.
            list = list.child(
                th::text(div(), t.text.base)
                    .h(px(t.heights.palette_row))
                    .pl(px(if on {
                        t.space.s3 - t.borders.marker
                    } else {
                        t.space.s3
                    }))
                    .pr(px(t.space.s3))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(t.space.s3))
                    .when(on, |d| {
                        d.bg(c(t.selection))
                            .border_l(px(t.borders.marker))
                            .border_color(c(t.accent.base))
                    })
                    .child(
                        div()
                            .flex_none()
                            .whitespace_nowrap()
                            .text_color(c(if on { t.fg.primary } else { t.fg.secondary }))
                            .child(highlighted(name, name_off, &pos, hl)),
                    )
                    .child(
                        div().flex_1().min_w_0().flex().justify_end().child(
                            th::text(div(), t.text.xs)
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .font_family(crate::fonts::terminal_family())
                                .text_color(c(t.fg.muted))
                                .child(highlighted(dir, 0, &pos, hl)),
                        ),
                    ),
            );
        }
        // Fuente `Commands` (prefijo `>`): una fila por comando, con el mismo aspecto que las de archivos.
        let top = self.top.min(self.results.len());
        for (k, i) in self
            .results
            .iter()
            .enumerate()
            .skip(top)
            .take(PALETTE_ROWS)
            .filter(|_| cmd_mode)
        {
            let (label, hint, enabled) = self
                .commands
                .get(*i)
                .map(|c| (c.label.clone(), c.hint.clone(), c.enabled))
                .unwrap_or_default();
            let on = k == self.sel;
            list = list.child(
                th::text(div(), t.text.base)
                    .h(px(t.heights.palette_row))
                    .pl(px(if on {
                        t.space.s3 - t.borders.marker
                    } else {
                        t.space.s3
                    }))
                    .pr(px(t.space.s3))
                    .flex()
                    .flex_row()
                    .items_center()
                    .when(on, |d| {
                        d.bg(c(t.selection))
                            .border_l(px(t.borders.marker))
                            .border_color(c(t.accent.base))
                    })
                    // deshabilitado: atenuado (`fg.muted`), visible pero sin efecto (AC3)
                    .text_color(c(if !enabled {
                        t.fg.muted
                    } else if on {
                        t.fg.primary
                    } else {
                        t.fg.secondary
                    }))
                    .when_some(crate::action_icon::command_icon(&label), |d, icon| {
                        d.gap(px(t.space.s2)).child(crate::action_icon::glyph(icon))
                    })
                    .child(div().flex_1().child(label))
                    // atajo del comando, del registro único `agm_core::shortcuts` (story 67)
                    .when(!hint.is_empty(), |d| {
                        d.child(
                            th::text(div(), t.text.xs)
                                .flex_none()
                                .text_color(c(t.fg.muted))
                                .child(hint),
                        )
                    }),
            );
        }
        if self.results.is_empty() {
            // Sin resultados: mensaje centrado en una fila (UX §5); mientras indexa, otro distinto.
            let line = self.line_target();
            let msg = if self.line_mode() {
                match (self.has_viewer, line) {
                    (false, _) => "Abre un archivo para ir a una línea".to_string(),
                    (true, Some(n)) => format!("Ir a la línea {n}"),
                    (true, None) => "Escribe un número de línea".to_string(),
                }
            } else if cmd_mode || self.index.is_some() {
                "Sin coincidencias".to_string()
            } else {
                "Indexando…".to_string()
            };
            list = list.child(
                th::text(div(), t.text.sm)
                    .h(px(t.heights.palette_row))
                    .px(px(t.space.s3))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(c(t.fg.secondary))
                    .child(msg),
            );
        }
        let shown = if self.query.is_empty() && self.preedit.is_empty() {
            div().text_color(c(t.fg.muted)).child(if self.cmd_base {
                "Escribe un comando…"
            } else {
                "Buscar archivo… (> comandos, : línea)"
            })
        } else {
            div()
                .flex()
                .flex_row()
                .items_center()
                .child(self.query.clone())
                .when(!self.preedit.is_empty(), |d| {
                    d.child(div().underline().child(self.preedit.clone()))
                })
                .child(
                    div()
                        .ml(px(t.borders.hairline))
                        .w(px(t.borders.marker))
                        .h(px(t.text.md.size))
                        .bg(c(t.accent.base)),
                )
        };
        // «N resultados» solo con consulta, índice listo y algún resultado (a la derecha del campo, maqueta); sin ellos
        // basta el mensaje «Sin coincidencias» de la lista.
        let count =
            (self.index.is_some() && !self.query.trim().is_empty() && !self.results.is_empty())
                .then(|| match self.results.len() {
                    1 => "1 resultado".to_string(),
                    n => format!("{n} resultados"),
                });
        let nerd = crate::fonts::nerd_active();
        // Overlay de nivel 2: `bg.overlay` + borde `default` + sombra; sin velo (UX §5).
        div()
            .absolute()
            .top(relative(t.widths.palette_top))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(
                div()
                    .w(px(t.widths.palette))
                    .on_any_mouse_down(|_e, _w, cx| cx.stop_propagation())
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .bg(c(t.bg.overlay))
                    .border(px(t.borders.hairline))
                    .border_color(c(t.border.default))
                    .rounded(px(t.radii.lg))
                    .shadow(vec![th::shadow(t.elevation.level2)])
                    .when(v < 1.0, |d| {
                        d.opacity(v)
                            .mt(px(crate::motion::slide_offset(v, t.space.s2)))
                    })
                    .child(
                        th::text(div(), t.text.md)
                            .h(px(t.heights.palette_field))
                            .flex_none()
                            .px(px(t.space.s4))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(t.space.s2))
                            .border_b(px(t.borders.hairline))
                            .border_color(c(t.border.default))
                            .text_color(c(t.fg.primary))
                            .when(nerd, |d| {
                                d.child(
                                    div()
                                        .w(px(t.widths.icon))
                                        .flex_none()
                                        .font_family(crate::fonts::terminal_family())
                                        .text_size(px(t.text.base.size))
                                        .text_color(c(t.fg.muted))
                                        .child(icons::SEARCH.to_string()),
                                )
                            })
                            .child(div().flex_1().min_w_0().child(shown))
                            .when_some(count, |d, n| {
                                d.child(
                                    th::text(div(), t.text.xs)
                                        .flex_none()
                                        .text_color(c(t.fg.muted))
                                        .child(n),
                                )
                            }),
                    )
                    .child(list)
                    .child(
                        th::text(div(), t.text.xs)
                            .h(px(t.heights.palette_row))
                            .flex_none()
                            .px(px(t.space.s4))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(t.space.s4))
                            .border_t(px(t.borders.hairline))
                            .border_color(c(t.border.default))
                            .text_color(c(t.fg.muted))
                            .child("↑↓ moverse")
                            .child(if cmd_mode {
                                "Enter ejecutar"
                            } else {
                                "Enter abrir"
                            })
                            .child("Esc cerrar"),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{clean, line_of};

    #[test]
    fn los_rangos_de_resaltado_son_bytes_validos() {
        // `canción`: la `ó` ocupa 2 bytes; posiciones en caracteres de la ruta `src/canción.rs` (nombre desde el 4).
        assert_eq!(
            super::match_ranges("canción.rs", 4, &[4, 9]),
            vec![0..1, 5..7]
        );
        assert!(super::match_ranges("a", 0, &[]).is_empty());
    }

    #[test]
    fn el_modo_linea_solo_acepta_enteros_positivos() {
        assert_eq!(line_of(":42"), Some(42));
        assert_eq!(line_of(": 7 "), Some(7));
        assert_eq!(line_of(":0"), None);
        assert_eq!(line_of(":"), None);
        assert_eq!(line_of(":x"), None);
        assert_eq!(line_of("42"), None);
        assert_eq!(line_of(":-3"), None);
    }

    #[test]
    fn la_consulta_no_admite_caracteres_de_control() {
        assert_eq!(clean("á\r\n\tñ\u{1b}"), "áñ");
        assert_eq!(clean("^ê ¨ü"), "^ê ¨ü");
    }
}
