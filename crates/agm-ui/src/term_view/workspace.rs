//! Direct remote access to this exact terminal. Never enqueue deferred tmux input.
use super::*;
use crate::keys::encode_key;
use agm_core::term::{
    appearance::{Highlight, PaintColors},
    TermState,
};
use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Line},
    term::cell::Flags,
};
use serde_json::{json, Value};

fn screen(state: &TermState, dead: bool) -> Value {
    let term = &state.term;
    let grid = term.grid();
    let columns = grid.columns();
    let rows = grid.screen_lines();
    if columns.saturating_mul(rows) > 24000 {
        return json!({"ok":false,"error":"screen_too_large"});
    }
    let offset = grid.display_offset() as i32;
    let mut colors = PaintColors::new(agm_theme::active(), term.colors(), true);
    // [column, text, foreground RGB integer, background RGB integer, style bits, width]
    let mut lines = Vec::with_capacity(rows);
    let mut plain_text = String::new();
    let rgb = |(r, g, b): (u8, u8, u8)| ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
    for row in 0..rows {
        let mut spans: Vec<(usize, String, u32, u32, u8, usize)> = Vec::new();
        let mut row_text = String::new();
        for col in 0..columns {
            let cell = &grid[Line(row as i32 - offset)][Column(col)];
            let f = cell.flags;
            if f.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let width = if f.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
            let (fg, bg) = colors.cell(cell, Highlight::None);
            let bits = u8::from(f.contains(Flags::BOLD))
                | (u8::from(f.contains(Flags::ITALIC)) << 1)
                | (u8::from(f.intersects(Flags::ALL_UNDERLINES)) << 2)
                | (u8::from(f.contains(Flags::STRIKEOUT)) << 3);
            let mut text = if f.contains(Flags::HIDDEN) {
                " ".into()
            } else {
                cell.c.to_string()
            };
            if !f.contains(Flags::HIDDEN) {
                if let Some(z) = cell.zerowidth() {
                    text.extend(z);
                }
            }
            row_text.push_str(&text);
            match spans.last_mut() {
                Some(last)
                    if last.0 + last.5 == col
                        && (last.2, last.3, last.4) == (rgb(fg), rgb(bg), bits) =>
                {
                    last.1.push_str(&text);
                    last.5 += width;
                }
                _ => spans.push((col, text, rgb(fg), rgb(bg), bits, width)),
            }
        }
        plain_text.push_str(row_text.trim_end());
        plain_text.push('\n');
        lines.push(spans);
    }
    let cursor = grid.cursor.point;
    json!({"ok":true,"text":plain_text,"columns":columns,"rows":rows,"lines":lines,
        "cursor":{"row":cursor.line.0+offset,"column":cursor.column.0,"visible":offset==0 && term.mode().contains(TermMode::SHOW_CURSOR)},
        "alternate":term.mode().contains(TermMode::ALT_SCREEN),"state":if dead{"exited"}else{"live"}})
}

pub(crate) fn remote_key(value: &str) -> Option<Keystroke> {
    let mut key = value;
    let mut modifiers = Modifiers::default();
    loop {
        if let Some(rest) = key.strip_prefix("ctrl-") {
            if modifiers.control {
                return None;
            }
            modifiers.control = true;
            key = rest;
        } else if let Some(rest) = key.strip_prefix("alt-") {
            if modifiers.alt {
                return None;
            }
            modifiers.alt = true;
            key = rest;
        } else if let Some(rest) = key.strip_prefix("shift-") {
            if modifiers.shift {
                return None;
            }
            modifiers.shift = true;
            key = rest;
        } else {
            break;
        }
    }
    let special = matches!(
        key,
        "enter"
            | "escape"
            | "tab"
            | "backspace"
            | "up"
            | "down"
            | "left"
            | "right"
            | "home"
            | "end"
            | "pageup"
            | "pagedown"
            | "delete"
            | "insert"
            | "f1"
            | "f2"
            | "f3"
            | "f4"
            | "f5"
            | "f6"
            | "f7"
            | "f8"
            | "f9"
            | "f10"
            | "f11"
            | "f12"
    );
    if !special && !(modifiers.control && key.len() == 1 && key.as_bytes()[0].is_ascii_lowercase())
    {
        return None;
    }
    Some(Keystroke {
        modifiers,
        key: key.into(),
        key_char: None,
    })
}
fn remote_bytes(request: &Value, mode: TermMode) -> Option<Vec<u8>> {
    match (request.get("text"), request.get("key")) {
        (Some(Value::String(text)), None)
            if !text.is_empty() && text.len() <= 4096 && !text.chars().any(char::is_control) =>
        {
            Some(text.as_bytes().to_vec())
        }
        (None, Some(Value::String(key))) => remote_key(key).and_then(|k| encode_key(&k, mode)),
        _ => None,
    }
}
impl TermView {
    pub(crate) fn workspace_generation(&self) -> u64 {
        self.workspace_generation
    }
    pub(crate) fn workspace_present(&self) -> bool {
        self.slot.lock_ok().is_some()
    }
    pub(crate) fn workspace_state(&self) -> &'static str {
        if self.client_exited || self.watch.dead || self.ended.is_some() {
            "exited"
        } else {
            "live"
        }
    }
    pub(crate) fn workspace_screen(&self) -> Value {
        self.with_session(|s| screen(&s.term.lock_ok(), self.workspace_state() == "exited"))
            .unwrap_or_else(|| json!({"ok":false,"error":"stale_terminal"}))
    }
    pub(crate) fn workspace_input(
        &mut self,
        request: &Value,
        connection: std::sync::Weak<()>,
        cx: &mut Context<Self>,
    ) -> Task<Value> {
        let error = |e| Task::ready(json!({"ok":false,"error":e}));
        if !self.session_alive() {
            return error("stale_terminal");
        }
        if self.gate.blocked()
            || self.pending_paste.is_some()
            || self.ctx_menu.is_some()
            || self.copy_mode
            || self.recovering
            || self.ctrl_v_busy
            || self.leaving_copy.get()
            || self.bar.borrow().busy()
            || self.search_focused()
            || !self.held.borrow().is_empty()
        {
            return error("terminal_busy");
        }
        let Some(bytes) = remote_bytes(request, self.mode()) else {
            return error("invalid_input");
        };
        let lease = agm_core::pty::InputLease::new(
            connection,
            Instant::now() + std::time::Duration::from_millis(500),
        );
        if !lease.valid() {
            return error("stale_session");
        }
        let (sender, receiver) = futures::channel::oneshot::channel();
        let guard = lease.clone();
        if self.with_session(|session| {
            session.try_write_remote(
                &bytes,
                guard,
                Box::new(move |ok| {
                    let _ = sender.send(ok);
                }),
            )
        }) != Some(true)
        {
            return error("terminal_backpressure");
        }
        let enter = bytes.contains(&b'\r');
        let generation = self.workspace_generation;
        cx.spawn(async move |this, cx| {
            let timer = cx
                .background_executor()
                .timer(std::time::Duration::from_millis(500));
            let acknowledged = matches!(
                futures::future::select(Box::pin(receiver), Box::pin(timer)).await,
                futures::future::Either::Left((Ok(true), _))
            );
            if !acknowledged || !lease.valid() {
                return json!({"ok":false,"error":"input_unconfirmed"});
            }
            this.update(cx, |view, cx| {
                if view.workspace_generation != generation || !view.session_alive() {
                    return json!({"ok":false,"error":"input_unconfirmed"});
                }
                if enter {
                    if let Some(resolver) = &view.resolver {
                        resolver.invalidate_cwd();
                    }
                    if let Some(tx) = &view.input_tx {
                        let _ = tx.unbounded_send(Msg::Input);
                    }
                }
                view.scroll_bottom();
                cx.notify();
                json!({"ok":true,"state":"sent"})
            })
            .unwrap_or_else(|_| json!({"ok":false,"error":"input_unconfirmed"}))
        })
    }
}
#[cfg(test)]
mod tests {
    use super::{encode_key, json, remote_bytes, remote_key, screen, TermMode};
    #[test]
    fn screen_uses_rendered_hidden_and_combining_characters() {
        let mut state = agm_core::term::TermState::new(40, 3, Default::default());
        state.advance("a\x1b[8mhidden\x1b[0m e\u{301}".as_bytes());
        let captured = screen(&state, false);
        let text = captured["text"].as_str().unwrap();
        assert!(!text.contains("hidden"));
        assert!(text.contains("e\u{301}"));
        assert!(captured["cursor"]["visible"].as_bool().unwrap());
        state.advance(b"\x1b[?1049h");
        assert_eq!(screen(&state, false)["alternate"], true);
    }
    #[test]
    fn input_is_bounded_and_cannot_smuggle_raw_controls() {
        for bad in [
            json!({"text":"x\n"}),
            json!({"text":"\x1b[31m"}),
            json!({"text":"\0"}),
            json!({"text":""}),
            json!({"text":"x".repeat(4097)}),
            json!({"text":"x","key":"enter"}),
            json!({"key":"a"}),
            json!({"text":null}),
        ] {
            assert!(remote_bytes(&bad, TermMode::empty()).is_none(), "{bad}");
        }
        assert_eq!(
            remote_bytes(&json!({"text":"你好"}), TermMode::empty()).unwrap(),
            "你好".as_bytes()
        );
        assert_eq!(
            remote_bytes(&json!({"key":"enter"}), TermMode::empty()).unwrap(),
            b"\r"
        );
    }
    #[test]
    fn pty_snapshot_and_special_keys_preserve_exact_destination() {
        use agm_core::{
            pty::{PtyIo, SharedPty},
            session::TermSession,
        };
        use std::sync::{Arc, Mutex};
        #[derive(Default)]
        struct Fake(Mutex<Vec<u8>>);
        impl PtyIo for Fake {
            fn write(&self, b: &[u8]) {
                self.0.lock().unwrap().extend_from_slice(b);
            }
            fn try_write_remote(
                &self,
                bytes: &[u8],
                lease: agm_core::pty::InputLease,
                ack: Box<dyn FnOnce(bool) + Send>,
            ) -> bool {
                if !lease.valid() {
                    return false;
                }
                self.write(bytes);
                ack(true);
                true
            }
            fn resize(&self, _: u16, _: u16) {}
            fn close(&self) {}
            fn exit_code(&self) -> Option<i64> {
                None
            }
        }
        let a = Arc::new(Fake::default());
        let b = Arc::new(Fake::default());
        let pty = a.clone();
        let session = TermSession::open(
            30,
            4,
            Box::new(move |mut data, _| {
                data(b"\x1b[31mCodex\x1b[0m \xe5\xa5\xbd");
                Ok(pty as SharedPty)
            }),
        )
        .unwrap();
        let connection = Arc::new(());
        let lease = agm_core::pty::InputLease::new(
            Arc::downgrade(&connection),
            std::time::Instant::now() + std::time::Duration::from_millis(500),
        );
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(session.try_write_remote(
            &encode_key(&remote_key("ctrl-c").unwrap(), TermMode::empty()).unwrap(),
            lease,
            Box::new(move |ok| tx.send(ok).unwrap())
        ));
        assert!(rx.try_recv().unwrap());
        assert_eq!(*a.0.lock().unwrap(), b"\x03");
        assert!(b.0.lock().unwrap().is_empty());
        let captured = screen(&session.term.lock().unwrap(), false);
        assert!(captured["text"].as_str().unwrap().contains("Codex 好"));
        assert_eq!(captured["columns"], 30);
        assert_eq!(captured["cursor"]["column"], 8);
        assert!(captured["lines"][0].as_array().unwrap().len() > 1);
    }
    #[test]
    fn remote_keys_respect_application_cursor() {
        let k = remote_key("up").unwrap();
        assert_eq!(encode_key(&k, TermMode::APP_CURSOR).unwrap(), b"\x1bOA");
        assert_eq!(encode_key(&k, TermMode::empty()).unwrap(), b"\x1b[A");
        assert_eq!(
            encode_key(&remote_key("ctrl-c").unwrap(), TermMode::empty()).unwrap(),
            b"\x03"
        );
        for bad in ["\x1b", "ctrl-ctrl-c", "v", "platform-x", "ctrl-\n"] {
            assert!(remote_key(bad).is_none());
        }
    }
}
