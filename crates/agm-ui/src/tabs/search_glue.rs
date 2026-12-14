//! Panel «Buscar» en `WorkspaceView` (story 140, FR-96): abrir/cerrar la vista única, elegir el motor según la raíz de la
//! pestaña activa (helper en WSL, proceso local en Windows) y abrir un resultado en `línea:col` con `open_at` (que usa
//! `CodeView::jump_to`: el salto entra en el historial Atrás/Adelante).

use super::*;
use crate::search_view::Launcher;
use agm_core::gsearch::{LocalSearch, SearchError};
use std::any::Any;

impl WorkspaceView {
    /// Motor de búsqueda de la raíz activa y su ruta como texto (la vista no conoce el sistema de archivos).
    fn search_launcher(&self, root: &Root) -> Launcher {
        match root.clone() {
            Root::Local { path } => Arc::new(move |q, tx| {
                LocalSearch::start(path.clone(), q, tx).map(|h| Box::new(h) as Box<dyn Any + Send>)
            }),
            Root::Wsl { distro, path } => {
                let pool = self.cfg.panel.as_ref().map(|p| p.pool.clone());
                Arc::new(move |q, tx| match &pool {
                    Some(p) => p
                        .search(&distro, &path, q, tx)
                        .map(|h| Box::new(h) as Box<dyn Any + Send>),
                    None => Err(SearchError::Failed("sin helper de WSL".into())),
                })
            }
        }
    }

    /// Abre el panel (Ctrl+Shift+F o la paleta). Con la vista ya abierta no se duplica: solo se enfoca el campo de texto.
    /// `prev` = quién tenía el foco antes (Esc/× lo devuelven ahí).
    pub(super) fn open_search(&mut self, prev: Restore, cx: &mut Context<Self>) {
        if self.confirm.is_some() {
            return;
        }
        let Some(root) = self.active_root() else {
            self.notice = Some("Buscar necesita un proyecto abierto".into());
            cx.notify();
            return;
        };
        self.palette = None; // un solo modal a la vez
        if !self.search_active {
            self.search_prev = prev;
            self.close_usage(cx);
            self.close_manual(false, cx);
            self.close_settings(false, cx);
        }
        let fresh = self.search_root.as_ref() != Some(&root);
        let launcher = self.search_launcher(&root);
        self.search_root = Some(root);
        let view = match self.search.clone() {
            Some(v) => v,
            None => {
                let view = cx.new(SearchView::new);
                self._search_sub =
                    Some(
                        cx.subscribe(&view, |this, _v, ev: &SearchUiEvent, cx| match ev {
                            SearchUiEvent::Close => this.close_search(true, true, cx),
                            SearchUiEvent::Open {
                                rel,
                                line,
                                col,
                                len,
                            } => this.open_search_hit(rel, *line, *col, *len, cx),
                        }),
                    );
                self.search = Some(view.clone());
                view
            }
        };
        view.update(cx, |v, cx| v.set_launcher(Some(launcher), fresh, cx));
        (self.cfg.log)("buscar: abierto".to_string());
        self.search_active = true;
        self.sync_panel_visible(cx);
        self.focus_pending = true;
        self.search_focus_query = true;
        cx.notify();
    }

    /// Cierra el panel. `restore`: devolver el foco a quien lo tenía (Esc, ×); un cambio de pestaña lo decide por sí mismo.
    /// `cancel`: detener la búsqueda en curso (al abrir un resultado sigue, para poder volver a la lista completa).
    pub(super) fn close_search(&mut self, restore: bool, cancel: bool, cx: &mut Context<Self>) {
        if !self.search_active {
            return;
        }
        self.search_active = false;
        if cancel {
            if let Some(v) = self.search.clone() {
                v.update(cx, |v, cx| v.cancel(cx));
            }
        }
        (self.cfg.log)("buscar: cerrado".to_string());
        self.sync_panel_visible(cx);
        self.focus_pending = true;
        if restore {
            let to = self.search_prev;
            self.restore = to;
            self.focus_now(to, cx);
        }
        cx.notify();
    }

    /// Abre un resultado (`rel` relativo a la raíz de la búsqueda; `col` 0-based) en `línea:col` del visor de la pestaña.
    fn open_search_hit(
        &mut self,
        rel: &str,
        line: u32,
        col: u32,
        len: u32,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.search_root.clone() else {
            return;
        };
        let (base, windows) = match &root {
            Root::Local { path } => (path.as_str(), true),
            Root::Wsl { path, .. } => (path.as_str(), false),
        };
        let full = agm_core::searchmodel::full_path(base, rel, windows);
        self.close_search(false, false, cx);
        (self.cfg.log)(format!("buscar: abre {full}:{line}:{}", col + 1));
        self.open_at_marked(root, full, Some((line.max(1), col + 1)), len, cx);
    }
}
