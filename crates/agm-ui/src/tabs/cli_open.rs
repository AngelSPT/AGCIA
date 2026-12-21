//! Solicitudes de apertura de la CLI (FR-121).

use super::*;
use agm_core::cli_open::OpenPath;

impl WorkspaceView {
    pub(crate) fn open_cli_paths(
        &mut self,
        paths: Vec<OpenPath>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for path in paths {
            if self.gate.blocked() {
                self.cli_open_notice(
                    "Cierra el diálogo antes de abrir rutas desde la CLI".into(),
                    cx,
                );
                return;
            }
            let distro = self.cfg.panel.as_ref().map_or("", |p| p.distro.as_str());
            match path {
                OpenPath::Folder(path) => {
                    if model::to_wsl(distro, &path).is_some() {
                        self.open_or_focus(&path, window, cx);
                    } else {
                        self.cli_open_notice(
                            format!("No se puede abrir {path} en la distro activa"),
                            cx,
                        );
                    }
                }
                OpenPath::File { path, parent } => {
                    if self.cli_file_target(&path).is_some() {
                        self.open_cli_file(&path, true, cx);
                    } else if model::to_wsl(distro, &parent).is_some() {
                        self.open_folder(&parent, window, cx);
                        if let Some(gen) = self.opening_view {
                            self.opening_files.entry(gen).or_default().push(path);
                        }
                    } else {
                        self.cli_open_notice(
                            format!("No se puede abrir {path} en la distro activa"),
                            cx,
                        );
                    }
                }
            }
        }
    }

    pub(super) fn cli_file_target(&self, path: &str) -> Option<(usize, String)> {
        let roots = &self.cfg.tree.as_ref()?.root_for;
        let distro = self.cfg.panel.as_ref().map_or("", |p| p.distro.as_str());
        self.ws
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(index, tab)| {
                let root = roots(tab)?;
                let relative = relative_cli_file(&root, distro, path)?;
                let depth = relative.split('/').count();
                Some((depth, index != self.ws.active, index, root.join(&relative)))
            })
            .min_by_key(|(depth, inactive, _, _)| (*depth, *inactive))
            .map(|(_, _, index, full)| (index, full))
    }

    pub(super) fn open_cli_file(&mut self, path: &str, focus: bool, cx: &mut Context<Self>) {
        let Some((index, full)) = self.cli_file_target(path) else {
            self.cli_open_notice(
                format!("No hay un proyecto disponible para abrir {path}"),
                cx,
            );
            return;
        };
        self.ensure_viewer_at(index, cx);
        let session = self.ws.tabs[index].session.clone();
        // El visor usa la ruta de la ranura como clave. Conserva la escritura original
        // de una ranura Windows existente para recuperar su búfer y sus cambios.
        let full = self
            .viewers
            .get(&session)
            .and_then(|v| {
                let root = (self.cfg.tree.as_ref()?.root_for)(&self.ws.tabs[index])?;
                if !matches!(root, Root::Local { .. }) {
                    return None;
                }
                let state = v.read(cx).files_state();
                let key = model::to_wsl("", &full)?.to_lowercase();
                state.tabs.into_iter().find_map(|file| {
                    let candidate = model::to_wsl("", &file.path)?;
                    (candidate.to_lowercase() == key).then_some(file.path)
                })
            })
            .unwrap_or(full);
        if !self.make_viewer_at(index, full, focus, Some((None, None)), cx) {
            self.cli_open_notice(
                format!("No se puede abrir {path} durante una operación del editor"),
                cx,
            );
            return;
        }
        self.notice = None;
        self.sync_files(&session, cx);
        if focus {
            self.activate(index, cx);
            self.focus_viewer(cx);
        }
        cx.notify();
    }

    pub(super) fn cli_open_notice(&mut self, message: String, cx: &mut Context<Self>) {
        (self.cfg.log)(format!("CLI: {message}"));
        self.notice = Some(message);
        cx.notify();
    }
}

fn relative_cli_file(root: &Root, distro: &str, native: &str) -> Option<String> {
    // /.: mantiene los espacios al final del nombre del archivo durante la conversión.
    let input = format!("{native}/.");
    let (file, base, windows) = match root {
        Root::Wsl { distro, path } => (model::to_wsl(distro, &input)?, path.clone(), false),
        Root::Local { path } => (
            model::to_wsl(distro, &input)?,
            model::to_wsl(distro, path)?,
            true,
        ),
    };
    let mut parts = file.split('/').filter(|s| !s.is_empty());
    for component in base.split('/').filter(|s| !s.is_empty()) {
        let child = parts.next()?;
        if child != component && (!windows || child.to_lowercase() != component.to_lowercase()) {
            return None;
        }
    }
    let relative = parts.collect::<Vec<_>>().join("/");
    (!relative.is_empty()).then_some(relative)
}

#[cfg(test)]
mod tests {
    use super::{relative_cli_file, Root};

    #[test]
    fn cli_windows_file_uses_components_and_ignores_case() {
        let root = Root::Local {
            path: r"C:\Código\app".into(),
        };
        assert_eq!(
            relative_cli_file(&root, "Ubuntu", r"c:\CÓDIGO\APP\src\a b.rs").as_deref(),
            Some("src/a b.rs")
        );
        assert_eq!(
            relative_cli_file(&root, "Ubuntu", r"C:\Código\apps\main.rs"),
            None
        );
    }

    #[test]
    fn cli_wsl_file_respects_distro_and_casing() {
        let root = Root::Wsl {
            distro: "Ubuntu".into(),
            path: "/home/u/app".into(),
        };
        assert_eq!(
            relative_cli_file(&root, "Ubuntu", r"\\wsl$\ubuntu\home\u\app\a b ").as_deref(),
            Some("a b ")
        );
        assert_eq!(
            relative_cli_file(&root, "Ubuntu", r"\\wsl$\Debian\home\u\app\a"),
            None
        );
        assert_eq!(
            relative_cli_file(&root, "Ubuntu", r"\\wsl$\Ubuntu\home\u\App\a"),
            None
        );
    }
}
