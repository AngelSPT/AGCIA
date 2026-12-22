//! Menú de sugerencias del editor. No roba el foco al manejador de texto de Windows.
use super::*;
use agm_core::completion::{suggest, Source, Suggestions};

pub(super) struct Menu {
    suggestions: Suggestions,
    selected: usize,
    explicit: bool,
}

impl Menu {
    fn valid(&self, st: &EditState) -> bool {
        !st.multi()
            && !st.has_sel()
            && !st.preedit_active()
            && self.suggestions.current(&st.doc, st.cursor)
    }

    fn accept(&self, st: &mut EditState, index: usize) -> bool {
        if !self.valid(st) {
            return false;
        }
        let Some(candidate) = self.suggestions.items.get(index) else {
            return false;
        };
        st.complete_word(self.suggestions.range.clone(), &candidate.word)
            .is_ok()
    }
}

impl CodeView {
    pub(super) fn may_complete(&self) -> bool {
        !self.gate.blocked()
            && self.dialog.is_none()
            && self.diff.pane.is_none()
            && !(self.find.open && self.find.on)
            && self.preview_mode() != mdpreview::Mode::Reading
            && self
                .edit
                .as_ref()
                .is_some_and(|st| !st.multi() && !st.has_sel() && !st.preedit_active())
    }

    pub(super) fn complete(&mut self, explicit: bool, cx: &mut Context<Self>) {
        self.completion = None;
        if !self.may_complete() {
            return;
        }
        let Some(st) = self.edit.as_ref() else { return };
        let siblings = self.files.tabs().iter().filter_map(|tab| {
            let filebar::Parked::Warm(other) = self.parked.get(&tab.path)? else {
                return None;
            };
            let other_st = other.edit.as_ref()?;
            (other.root == self.root && other_st.hl.language == st.hl.language)
                .then_some(&other_st.doc)
        });
        self.completion = suggest(
            &st.doc,
            st.cursor,
            &st.hl.language,
            &self.path,
            explicit,
            siblings,
        )
        .map(|suggestions| Menu {
            suggestions,
            selected: 0,
            explicit,
        });
        if explicit && self.completion.is_none() && self.notice.is_none() {
            self.set_notice("Sin sugerencias para este prefijo".into(), false, cx);
        }
        cx.notify();
    }

    fn accept_candidate(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(menu) = self.completion.take() else {
            return;
        };
        if self.may_complete() && self.edit.as_mut().is_some_and(|st| menu.accept(st, index)) {
            self.last_input.set(Some(Instant::now()));
            self.touched(cx);
        }
        cx.notify();
    }

    pub(super) fn completion_key(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        self.completion_space = false;
        let m = key.modifiers;
        let manual =
            m.control && !m.alt && !m.platform && !m.function && !m.shift && key.key == "space";
        if manual && self.may_complete() {
            self.completion_space = true;
            self.complete(true, cx);
            return true;
        }
        let Some(menu) = self.completion.as_mut() else {
            return false;
        };
        let n = menu.suggestions.items.len();
        let valid = self.edit.as_ref().is_some_and(|st| menu.valid(st));
        let plain = valid && m == Modifiers::default();
        let handled = match key.key.as_str() {
            "up" | "down" if plain => {
                let delta = if key.key == "up" { n - 1 } else { 1 };
                menu.selected = (menu.selected + delta) % n;
                menu.explicit = true;
                true
            }
            "escape" if plain => {
                self.completion = None;
                true
            }
            // Intro conserva el salto de línea si la lista apareció mientras se escribía.
            "tab" | "enter" if plain && (key.key == "tab" || menu.explicit) => {
                let selected = menu.selected;
                self.accept_candidate(selected, cx);
                true
            }
            _ => {
                self.completion = None;
                false
            }
        };
        cx.notify();
        handled
    }

    pub(super) fn completion_view(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.completion.as_ref()?;
        let st = self.edit.as_ref()?;
        if !menu.valid(st) || !self.may_complete() {
            return None;
        }
        let t = cx.theme();
        let c = th::color;
        let (gutter, line_h) = self.metrics();
        let (row, cells) = st.cursor_visual().unwrap_or_else(|| {
            let (line, col) = st.line_col(st.cursor);
            (
                line,
                edit::display_col(&st.doc.line(line).unwrap_or_default(), col),
            )
        });
        let size = self.body_bounds.get().size;
        let (w, h) = (f32::from(size.width), f32::from(size.height));
        let width = (self.cell_w() * 36.).clamp(245., 420.).min(w - t.space.s3);
        let row_h = line_h + t.space.s1;
        if width < 80. || h < row_h {
            return None;
        }
        let x = t.space.s3 + gutter + cells as f32 * self.cell_w() - self.hscroll;
        let y = (t.space.s3
            + row as f32 * line_h
            + f32::from(self.scroll.0.borrow().base_handle.offset().y))
        .clamp(0., (h - line_h).max(0.));
        let below = h - y - line_h;
        let count = menu.suggestions.items.len();
        let border = 2. * t.borders.hairline;
        let above = below < count as f32 * row_h + border && y > below;
        let room = if above { y } else { below };
        let visible = count.min((((room - border) / row_h) as usize).max(1));
        let height = visible as f32 * row_h + border;
        let start = menu.selected.saturating_sub(visible - 1);
        let top = if above { y - height } else { y + line_h };
        let mut card = div()
            .id("editor-completion")
            .absolute()
            .occlude()
            .left(px(x.clamp(0., w - width)))
            .top(px(top.clamp(0., (h - height).max(0.))))
            .w(px(width))
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(c(t.bg.overlay))
            .border(px(t.borders.hairline))
            .border_color(c(t.border.default))
            .rounded(px(t.radii.md))
            .shadow(vec![th::shadow(t.elevation.level2)])
            .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, _, cx| {
                this.completion = None;
                cx.notify();
            }));
        for (i, item) in menu
            .suggestions
            .items
            .iter()
            .enumerate()
            .skip(start)
            .take(visible)
        {
            let source = match item.source {
                Source::Document => "Archivo",
                Source::Member => "Miembro",
                Source::OpenFile => "Pestaña",
                Source::Language => "Código",
            };
            let selected = i == menu.selected;
            let label = if selected { "Tab" } else { source };
            card = card.child(
                div()
                    .id(("completion", i))
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(row_h))
                    .px(px(t.space.s2))
                    .gap(px(t.space.s2))
                    .cursor_pointer()
                    .text_color(c(t.fg.primary))
                    .when(selected, |d| d.bg(c(t.selection)))
                    .when(!selected, |d| d.hover(|d| d.bg(c(t.bg.raised))))
                    .child(div().flex_1().min_w_0().truncate().child(item.word.clone()))
                    .when(width >= 200., |d| {
                        d.child(
                            div()
                                .font_family(crate::fonts::ui_family())
                                .text_color(c(t.fg.secondary))
                                .child(label),
                        )
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.accept_candidate(i, cx);
                        }),
                    ),
            );
        }
        Some(card.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::{suggest, Document, EditState, Menu};

    fn sample() -> (EditState, Menu) {
        let path = "main.py";
        let mut st = EditState::new(Document::new_file(), path).unwrap();
        st.insert("π = 1\npri").unwrap();
        let suggestions = suggest(
            &st.doc,
            st.cursor,
            &st.hl.language,
            path,
            false,
            std::iter::empty(),
        )
        .unwrap();
        (
            st,
            Menu {
                suggestions,
                selected: 0,
                explicit: false,
            },
        )
    }

    #[test]
    fn completion_is_one_undo_step() {
        let (mut st, menu) = sample();
        assert!(menu.accept(&mut st, 0));
        assert_eq!(st.doc.text(), "π = 1\nprint");
        assert_eq!(st.cursor, st.doc.len_chars());
        assert!(st.undo());
        assert_eq!(st.doc.text(), "π = 1\npri");
        assert!(st.redo());
        assert_eq!(st.doc.text(), "π = 1\nprint");
    }

    #[test]
    fn completing_after_dot_keeps_incremental_wrap_and_undo() {
        let (mut st, _) = sample();
        st.insert(&"a\n".repeat(10_000)).unwrap();
        st.insert("obj.").unwrap();
        st.sync_wrap(Some(20));
        let rebuilds = st.wrap_full_rebuilds;
        let at = st.cursor;
        st.complete_word(at..at, "count").unwrap();
        st.sync_wrap(Some(20));
        assert_eq!(st.wrap_full_rebuilds, rebuilds);
        assert!(st.undo());
        assert_eq!(st.cursor, at);
        assert_eq!(st.doc.slice(at - 4..at), "obj.");
    }

    #[test]
    fn never_replace_a_stale_selection_or_ime() {
        let (mut st, menu) = sample();
        st.preedit = "á".into();
        assert!(!menu.accept(&mut st, 0));
        st.preedit.clear();
        st.anchor = 0;
        assert!(!menu.accept(&mut st, 0));
        st.anchor = st.cursor;
        st.add_cursor_at(0);
        assert!(!menu.accept(&mut st, 0));
        st.collapse_cursors();
        st.insert("x").unwrap();
        assert!(!menu.accept(&mut st, 0));
    }
}
