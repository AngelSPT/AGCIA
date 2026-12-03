//! Plantillas de prompt en `WorkspaceView` (story 156, FR-106; S329, S332, S336): comandos `plantilla: …` de la paleta,
//! `Ctrl+Shift+I` (selector) e «Insertar» en el terminal activo.
//!
//! - El texto se expande con `agm_core::library::expand` y SIEMPRE se sanea (`agm_core::promptins`) antes de escribirlo; se
//!   escribe por la ruta de pegado del `TermView` (bracketed si la app lo activó), sin Intro final y sin tocar el portapapeles.
//! - Variables sin valor y confirmación de texto multilínea sin bracketed paste: diálogo propio (`PromptAskView`).
use super::*;
use crate::prompt_ask::{AskEvent, PromptAskView};
use agm_core::library::Ctx;
use agm_core::promptins::{Flow, Prepared, Step};

/// Diálogo abierto de una inserción (mantiene cerrado el `InputGate`: el texto va al diálogo, no al terminal).
pub(super) struct AskSlot {
    view: Entity<PromptAskView>,
    _guard: ModalGuard,
    _sub: Subscription,
}

impl WorkspaceView {
    /// Ámbito del proyecto activo para la biblioteca (`None` sin pestaña de proyecto).
    fn prompt_scope(&self) -> Option<String> {
        if self.special() {
            return None;
        }
        self.ws
            .tabs
            .get(self.ws.active)
            .map(|t| t.origin_or_cwd().to_string())
    }

    /// Nombres de las plantillas aplicables (globales + del proyecto), en el orden de `Library::prompts_for`: `Cmd::Prompt(i)`.
    pub(super) fn prompt_names(&self) -> Vec<String> {
        let (Some(lib), scope) = (&self.cfg.library, self.prompt_scope()) else {
            return vec![];
        };
        lib.snapshot()
            .prompts_for(scope.as_deref())
            .iter()
            .map(|p| p.name.clone())
            .collect()
    }

    /// `Ctrl+Shift+I`: el selector es la paleta de comandos con el filtro «plantilla: » (las del proyecto y las globales;
    /// sin terminal activo salen deshabilitadas).
    pub(super) fn open_prompt_picker(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.palette.is_none() {
            self.open_palette_mode(true, window, cx);
        }
        if let Some(p) = &self.palette {
            p.view
                .update(cx, |v, cx| v.commit(file_menu::PROMPT_PREFIX, cx));
        }
    }

    /// Terminal enfocado de la pestaña activa.
    fn focused_term(&self) -> Option<Entity<TermView>> {
        if self.special() {
            return None;
        }
        self.views
            .get(self.ws.active)
            .and_then(|tp| tp.focused())
            .map(|p| p.view.clone())
    }

    /// Valores para expandir: archivo abierto en el editor, selección (editor o, si no, terminal) y nombre del proyecto.
    fn prompt_ctx(&self, term: &Entity<TermView>, cx: &mut Context<Self>) -> Ctx {
        let tab = self.ws.tabs.get(self.ws.active);
        let viewer = tab.and_then(|t| self.viewers.get(&t.session)).cloned();
        let archivo = viewer
            .as_ref()
            .map(|v| v.read(cx).path().to_string())
            .filter(|p| !p.is_empty())
            .or_else(|| tab.and_then(|t| t.file.clone()).filter(|f| !f.is_empty()));
        let seleccion = viewer
            .and_then(|v| v.read(cx).selection_text())
            .or_else(|| term.read(cx).selection_text());
        let proyecto = tab.map(|t| file_menu::display_name(t.origin_or_cwd()));
        Ctx {
            archivo,
            seleccion,
            proyecto,
        }
    }

    /// «Insertar» la plantilla `i` (índice de `prompt_names`) en el terminal activo.
    pub(super) fn insert_prompt(&mut self, i: usize, cx: &mut Context<Self>) {
        let (Some(lib), scope) = (self.cfg.library.clone(), self.prompt_scope()) else {
            return;
        };
        let Some(term) = self.focused_term() else {
            self.notice = Some("Plantillas: no hay un terminal activo donde insertar".into());
            cx.notify();
            return;
        };
        let snap = lib.snapshot();
        let Some(tpl) = snap
            .prompts_for(scope.as_deref())
            .get(i)
            .map(|p| (*p).clone())
        else {
            (self.cfg.log)(format!("plantilla: índice {i} ya no existe; ignorado"));
            return;
        };
        let ctx = self.prompt_ctx(&term, cx);
        let bracketed = term.read(cx).bracketed_paste();
        (self.cfg.log)(format!("plantilla: bracketed_paste={bracketed}"));
        let flow = Flow::new(&tpl.text, ctx, bracketed);
        match flow.step() {
            Step::Insert(p) => self.do_insert(p, cx),
            Step::Empty => {
                self.notice = Some(format!(
                    "La plantilla «{}» no tiene texto que insertar",
                    tpl.name
                ));
                cx.notify();
            }
            first @ (Step::Ask(_) | Step::Confirm(_)) => self.open_ask(&tpl.name, flow, first, cx),
        }
    }

    /// Escribe el texto ya saneado en el terminal activo (por la ruta de pegado, sin Intro) y devuelve el foco al terminal.
    fn do_insert(&mut self, p: Prepared, cx: &mut Context<Self>) {
        let Some(term) = self.focused_term() else {
            return;
        };
        let ok = term.update(cx, |t, cx| t.insert_template(&p.text, cx));
        (self.cfg.log)(format!(
            "plantilla: insertada ({} líneas, {} caracteres, recortada={}, escrita={ok})",
            p.lines(),
            p.text.chars().count(),
            p.truncated
        ));
        if ok && p.truncated {
            self.notice = Some("Plantilla recortada al tope de inserción (32 KiB)".into());
        }
        self.focus_pending = true;
        cx.notify();
    }

    fn open_ask(&mut self, name: &str, flow: Flow, first: Step, cx: &mut Context<Self>) {
        let view = cx.new(|_| PromptAskView::new(name, flow, first));
        let weak = view.downgrade();
        let sink: ModalSink = std::rc::Rc::new(move |t: ModalText<'_>, cx: &mut App| {
            let _ = weak.update(cx, |p, cx| match t {
                ModalText::Commit(s) => p.commit(s, cx),
                ModalText::Preedit(s) => p.preedit(s, cx),
            });
        });
        let guard = self.gate.block_with(sink);
        let sub = cx.subscribe(&view, move |this, _v, ev: &AskEvent, cx| {
            this.ask = None; // suelta su `ModalGuard`: el terminal vuelve a recibir texto
            this.focus_pending = true;
            if let AskEvent::Insert(p) = ev {
                this.do_insert(p.clone(), cx);
            }
            cx.notify();
        });
        self.ask = Some(AskSlot {
            view,
            _guard: guard,
            _sub: sub,
        });
        self.focus_pending = true;
        cx.notify();
    }

    /// Teclas con el diálogo de plantilla abierto (consume todo salvo el texto, que llega por WM_CHAR/IME).
    pub(super) fn ask_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        match self.ask.as_ref().map(|a| a.view.clone()) {
            Some(v) => v.update(cx, |v, cx| v.key(ev, cx)),
            None => false,
        }
    }

    pub(super) fn ask_view(&self) -> Option<Entity<PromptAskView>> {
        self.ask.as_ref().map(|a| a.view.clone())
    }
}
