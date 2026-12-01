//! Bloques de código de `md_view` (story 102, S280): resaltado de `agm_core::viewer` (que ya sale de `theme.syntax` y se
//! reconstruye por generación de tema), cabecera con el lenguaje y botón «Copiar» discreto, desplazamiento horizontal propio.
use super::blocks::framed;
use super::layout::{self, code_lines};
use super::{HScroll, MdView, Opts, NESTED_KEY_BASE};
use crate::theme::{self as th};
use agm_core::viewer::{Highlighter, Span};
use agm_theme::Theme;
use gpui::*;
use std::ops::Range;
use std::rc::Rc;

/// Bloques con más líneas que esto se pintan sin resaltar (coste de syntect acotado).
pub const MAX_HIGHLIGHT_LINES: usize = 3000;
/// Caracteres máximos de una línea de código mostrada (como el visor: protege de minificados).
pub const MAX_CODE_LINE_CHARS: usize = 2000;
/// Ancho de tabulación.
pub const TAB: usize = 4;

/// Nombre de archivo ficticio con el que `viewer::detect_syntax` elige la gramática para un lenguaje de valla.
pub fn lang_path(lang: &str) -> String {
    let l = lang
        .split([',', ' ', '{', '\t'])
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let ext = match l.as_str() {
        "rust" => "rs",
        "python" | "py3" => "py",
        "javascript" | "node" => "js",
        "typescript" => "ts",
        "bash" | "shell" | "zsh" | "console" => "sh",
        "powershell" | "pwsh" => "ps1",
        "yaml" => "yml",
        "markdown" => "md",
        "golang" => "go",
        "c++" | "cplusplus" => "cpp",
        "csharp" | "c#" => "cs",
        "dockerfile" => "Dockerfile",
        "" => "txt",
        other => other,
    };
    format!("bloque.{ext}")
}

/// Expande tabuladores a columnas de [`TAB`] y acota la línea a [`MAX_CODE_LINE_CHARS`] (con `…`).
pub fn display_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut col = 0;
    for ch in line.chars() {
        if col >= MAX_CODE_LINE_CHARS {
            out.push('…');
            break;
        }
        if ch == '\t' {
            let n = TAB - col % TAB;
            out.extend(std::iter::repeat_n(' ', n));
            col += n;
        } else {
            out.push(ch);
            col += 1;
        }
    }
    out
}

/// Tramos `(bytes, color)` que cubren `0..len` completo: los huecos entre `spans` llevan `None` (color por defecto).
/// Defensivo ante rangos solapados, fuera de límite o que parten un carácter.
pub fn segments(line: &str, spans: &[Span]) -> Vec<(usize, Option<u32>)> {
    let mut out: Vec<(usize, Option<u32>)> = Vec::new();
    let mut pos = 0;
    for (r, c) in spans {
        let start = r.start.max(pos);
        let end = r.end.min(line.len());
        if end <= start || !line.is_char_boundary(start) || !line.is_char_boundary(end) {
            continue;
        }
        if start > pos {
            out.push((start - pos, None));
        }
        out.push((end - start, Some(*c)));
        pos = end;
    }
    if pos < line.len() {
        out.push((line.len() - pos, None));
    }
    out
}

/// Resalta todas las líneas (ya expandidas). `None` si el lenguaje no se reconoce (texto plano).
pub fn highlight(lang: &str, lines: &[String]) -> Option<Vec<Vec<Span>>> {
    let first = lines.first().map(String::as_str).unwrap_or("");
    let mut h = Highlighter::new(&lang_path(lang), first);
    if h.language == "Texto" {
        return None;
    }
    Some(lines.iter().map(|l| h.line(l)).collect())
}

/// Texto exacto que copia el botón: el contenido del bloque, sin tocar.
pub fn copy_payload(text: &str) -> &str {
    text
}

impl MdView {
    /// Carga en segundo plano las gramáticas de resaltado (una vez por proceso); al terminar repinta UNA vez.
    pub(super) fn ensure_syntax(&mut self, cx: &mut Context<Self>) {
        use std::sync::atomic::{AtomicBool, Ordering};
        static READY: AtomicBool = AtomicBool::new(false);
        if READY.load(Ordering::Acquire) {
            self.syntax_ready = true;
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .spawn(async {
                    agm_core::viewer::preload();
                })
                .await;
            READY.store(true, Ordering::Release);
            let _ = this.update(cx, |this, cx| {
                this.syntax_ready = true;
                this.hl.clear();
                cx.notify();
            });
        })
        .detach();
    }

    /// Resaltado cacheado del bloque `key` para la generación de tema actual.
    fn highlighted(
        &mut self,
        key: usize,
        lang: &str,
        lines: &[&str],
    ) -> Option<Rc<Vec<Vec<Span>>>> {
        if !self.syntax_ready || lines.len() > MAX_HIGHLIGHT_LINES {
            return None;
        }
        let gen = agm_theme::generation();
        if let Some((g, v)) = self.hl.get(&key) {
            if *g == gen {
                return v.clone();
            }
        }
        let disp: Vec<String> = lines.iter().map(|l| display_line(l)).collect();
        let v = highlight(lang, &disp).map(Rc::new);
        self.hl.insert(key, (gen, v.clone()));
        v
    }

    pub(super) fn hscroll_for(&mut self, key: usize, cx: &App) -> HScroll {
        self.hscroll
            .entry(key)
            .or_insert_with(|| HScroll {
                handle: ScrollHandle::new(),
                bar: crate::scrollbar::ScrollbarState::new(cx),
            })
            .clone()
    }

    fn do_copy(&mut self, text: &str, key: usize, cx: &mut Context<Self>) {
        self.copied = Some(key);
        let text = copy_payload(text).to_string();
        match self.ctx.on_copy.clone() {
            Some(f) => f(&text, cx),
            None => cx.write_to_clipboard(ClipboardItem::new_string(text)),
        }
        cx.notify();
    }

    /// Botón «Copiar»: discreto (texto atenuado, sin fondo hasta pasar el ratón). Tras copiar dice «Copiado» hasta que el
    /// ratón sale de él (sin temporizadores).
    fn copy_button(&self, key: usize, text: &str, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let done = self.copied == Some(key);
        let src: Option<String> = (key >= NESTED_KEY_BASE).then(|| text.to_string());
        let hover_bg = th::color(t.bg.overlay);
        let hover_fg = th::color(t.fg.primary);
        th::text(
            div()
                .id(ElementId::NamedInteger("md-copy".into(), key as u64))
                .px(th::px(t.space.s2))
                .py(th::px(t.space.s1))
                .rounded(th::px(t.radii.sm))
                .cursor_pointer()
                .text_color(th::color(if done { t.accent.text } else { t.fg.muted }))
                .hover(move |s| s.bg(hover_bg).text_color(hover_fg))
                .on_click(cx.listener(move |this, _e, _w, cx| {
                    let txt = match &src {
                        Some(s) => s.clone(),
                        None => match this.doc.blocks.get(key) {
                            Some(agm_md::Block::Code { text, .. }) => text.clone(),
                            _ => return,
                        },
                    };
                    this.do_copy(&txt, key, cx);
                }))
                .on_hover(cx.listener(move |this, hovered: &bool, _w, cx| {
                    if !*hovered && this.copied == Some(key) {
                        this.copied = None;
                        cx.notify();
                    }
                })),
            t.text.xs,
        )
        .child(if done { "Copiado" } else { "Copiar" })
        .into_any_element()
    }

    /// Un trozo `range` (líneas) del bloque de código `key`.
    pub(super) fn render_code(
        &mut self,
        key: usize,
        lang: Option<&str>,
        text: &str,
        range: Range<usize>,
        o: &Opts,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let zt = self.zt.get();
        let t = &*zt;
        let lines = code_lines(text);
        let first = range.start == 0;
        let last = range.end >= lines.len();
        let hl = self.highlighted(key, lang.unwrap_or(""), &lines);
        let cl = layout::code_text(t);
        let mono = crate::fonts::terminal_family();
        let fg = th::color(t.fg.primary);

        let h = self.hscroll_for(key, cx);
        *self.cur_hs.borrow_mut() = Some(h.handle.clone());
        let mut body = div()
            .flex()
            .flex_col()
            .flex_none()
            .min_w_full()
            .px(th::px(t.space.s4));
        if first {
            body = body.pt(th::px(t.space.s3));
        }
        if last {
            body = body.pb(th::px(t.space.s3));
        }
        for i in range.clone() {
            let disp = display_line(lines.get(i).copied().unwrap_or(""));
            let mut line = div().h(th::px(cl.line)).flex_none().whitespace_nowrap();
            if !disp.is_empty() {
                let segs = match hl.as_ref().and_then(|h| h.get(i)) {
                    Some(spans) => segments(&disp, spans),
                    None => vec![(disp.len(), None)],
                };
                let marks = if self.searching() {
                    self.marks(&disp, o)
                } else {
                    Vec::new()
                };
                let cur_start = marks.iter().find(|m| m.1).map(|m| m.0.start);
                let runs: Vec<TextRun> = segs
                    .into_iter()
                    .map(|(len, c)| TextRun {
                        len,
                        font: font(mono),
                        // el color por defecto del resaltador (`terminal.fg`) se lee como `fg.primary` sobre la superficie
                        color: match c {
                            Some(c) if c != t.terminal.fg => th::color(c),
                            _ => fg,
                        },
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    })
                    .collect();
                let runs = super::blocks::apply_marks(runs, &marks, t);
                let st = StyledText::new(SharedString::from(disp)).with_runs(runs);
                let probe = cur_start.map(|b| self.hit_probe(st.layout().clone(), b));
                line = line.child(st).children(probe);
            }
            body = body.child(line);
        }

        *self.cur_hs.borrow_mut() = None;
        let scroller = div()
            .relative()
            .w_full()
            .child(
                div()
                    .id(ElementId::NamedInteger("md-code-x".into(), key as u64))
                    .w_full()
                    .flex()
                    .flex_row()
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .on_scroll(super::shift_wheel(&h))
                    .track_scroll(&h.handle)
                    .child(body),
            )
            .child(crate::scrollbar::scrollbar(
                &h.bar,
                h.handle.clone(),
                Axis::Horizontal,
            ));

        let mut frame = framed(
            div().w_full().bg(th::color(t.bg.surface)).flex().flex_col(),
            first,
            last,
            t,
        )
        .text_color(fg)
        .font_family(mono);
        frame = th::text(frame, cl);
        if first {
            let label = lang
                .map(|l| l.split([',', ' ', '{']).next().unwrap_or("").to_string())
                .unwrap_or_default();
            let header = div()
                .w_full()
                .h(th::px(t.heights.pane_header))
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .pl(th::px(t.space.s4))
                .pr(th::px(t.space.s2))
                .bg(th::color(t.bg.raised))
                .border_b(th::px(t.borders.hairline))
                .border_color(th::color(t.border.default))
                .child(
                    th::text(div(), t.text.xs)
                        .font_family(mono)
                        .text_color(th::color(t.fg.muted))
                        .child(label),
                )
                .child(
                    div()
                        .font_family(crate::fonts::ui_family())
                        .child(self.copy_button(key, text, t, cx)),
                );
            frame = frame.child(header);
        }
        frame.child(scroller).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui::*` trae un atributo `test` propio que taparía al de la librería estándar.
    use std::prelude::v1::test;

    #[test]
    fn lang_path_mapea_lenguajes_de_valla() {
        assert_eq!(lang_path("rust"), "bloque.rs");
        assert_eq!(lang_path("Rust,ignore"), "bloque.rs");
        assert_eq!(lang_path("bash"), "bloque.sh");
        assert_eq!(lang_path("powershell"), "bloque.ps1");
        assert_eq!(lang_path("json"), "bloque.json");
        assert_eq!(lang_path(""), "bloque.txt");
        assert_eq!(lang_path("toml {.x}"), "bloque.toml");
    }

    #[test]
    fn display_line_expande_tabs_y_acota() {
        assert_eq!(display_line("a\tb"), "a   b");
        assert_eq!(display_line("\tx"), "    x");
        assert_eq!(display_line("ab\t"), "ab  ");
        let largo = "x".repeat(MAX_CODE_LINE_CHARS + 50);
        let d = display_line(&largo);
        assert!(d.ends_with('…'));
        assert_eq!(d.chars().count(), MAX_CODE_LINE_CHARS + 1);
    }

    #[test]
    fn segments_cubre_toda_la_linea() {
        let line = "let x = 1;";
        let spans: Vec<Span> = vec![(0..3, 0xAA), (8..9, 0xBB)];
        let s = segments(line, &spans);
        assert_eq!(s.iter().map(|x| x.0).sum::<usize>(), line.len());
        assert_eq!(s, [(3, Some(0xAA)), (5, None), (1, Some(0xBB)), (1, None)]);
        assert_eq!(segments("", &[]), []);
        assert_eq!(segments("ab", &[]), [(2, None)]);
    }

    #[test]
    fn segments_es_defensivo() {
        // solapado, fuera de rango y partiendo un carácter multibyte (ñ = 2 bytes)
        let line = "añb";
        let spans: Vec<Span> = vec![(0..2, 1), (1..3, 2), (2..99, 3), (5..9, 4)];
        let s = segments(line, &spans);
        assert_eq!(s.iter().map(|x| x.0).sum::<usize>(), line.len());
    }

    #[test]
    fn highlight_colorea_rust_y_deja_plano_lo_desconocido() {
        let lines = vec!["fn main() {}".to_string(), "let x = 1;".to_string()];
        let h = highlight("rust", &lines).expect("rust se reconoce");
        assert_eq!(h.len(), 2);
        assert!(h[0].iter().any(|(r, _)| r.start == 0), "{:?}", h[0]);
        // todos los colores salen del resaltador, que parte de los tokens del tema
        assert!(highlight("lenguaje-inventado-xyz", &lines).is_none());
    }

    #[test]
    fn copiar_devuelve_el_texto_exacto() {
        let t = "fn a() {\n\tx;\n}\n\n  fin   ";
        assert_eq!(copy_payload(t), t);
    }
}
