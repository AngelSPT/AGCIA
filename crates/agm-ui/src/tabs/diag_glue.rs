//! Story 111 (FR-86): «Diagnóstico» del menú Ayuda y de la paleta — abrir el log en el editor (solo lectura), abrir su
//! carpeta y copiar la información de versiones. La consulta a WSL corre siempre en un hilo de fondo (R69).

use super::*;
use agm_core::diag::{self, TextSink, Versions};
use std::path::PathBuf;

/// Lo que aporta la app para el diagnóstico (la UI no conoce `wsl.exe`, el helper ni el sistema de archivos del log).
pub struct DiagConfig {
    /// Ruta de `agm.log` (`None` = sin log a fichero).
    pub log_path: Option<PathBuf>,
    /// Recoge las versiones (AGCIA, helper, tmux, distro, SO). Bloqueante: SIEMPRE en un hilo de fondo; con plazo propio.
    pub gather: Arc<dyn Fn() -> Versions + Send + Sync>,
    /// Abre una carpeta en el Explorador.
    pub open_folder: Arc<dyn Fn(&std::path::Path) -> Result<(), String> + Send + Sync>,
    /// Destino alternativo de «Copiar información» (pruebas: nunca el portapapeles real). `None` = portapapeles del sistema.
    pub sink: Option<Arc<dyn TextSink + Send + Sync>>,
}

/// Nombre del tema activo sin el prefijo «Tema: » del rótulo de la paleta.
fn theme_name() -> String {
    let l = file_menu::theme_label(agm_theme::active_id());
    l.strip_prefix("Tema: ").unwrap_or(l).to_string()
}

impl WorkspaceView {
    /// ¿Es `full` el log de diagnóstico? (el visor lo abre en solo lectura).
    pub(super) fn is_diag_log(&self, full: &str) -> bool {
        self.cfg
            .diag
            .as_ref()
            .and_then(|d| d.log_path.as_ref())
            .is_some_and(|p| p.to_string_lossy() == full)
    }

    /// «Abrir log»: lo muestra en el editor interno (`CodeView` de solo lectura), al final (lo más reciente).
    pub(super) fn diag_open_log(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.cfg.diag.as_ref().and_then(|d| d.log_path.clone()) else {
            self.notice = Some("No hay archivo de log".to_string());
            cx.notify();
            return;
        };
        if self.cfg.tree.is_none() || self.ws.tabs.get(self.ws.active).is_none() {
            self.notice = Some("Abre un proyecto para ver el log en el editor (o usa «Diagnóstico: abrir carpeta del log»)".to_string());
            cx.notify();
            return;
        }
        let dir = p
            .parent()
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_default();
        (self.cfg.log)("diagnóstico: abrir log".to_string());
        self.open_at(
            Root::Local { path: dir },
            p.to_string_lossy().into_owned(),
            Some((u32::MAX, 1)),
            cx,
        );
    }

    /// «Abrir carpeta»: la carpeta del log en el Explorador.
    pub(super) fn diag_open_folder(&mut self, cx: &mut Context<Self>) {
        let Some((d, dir)) = self
            .cfg
            .diag
            .as_ref()
            .and_then(|d| Some((d, d.log_path.as_ref()?.parent()?.to_path_buf())))
        else {
            self.notice = Some("No hay carpeta de log".to_string());
            cx.notify();
            return;
        };
        match (d.open_folder)(&dir) {
            Ok(()) => (self.cfg.log)("diagnóstico: carpeta del log abierta".to_string()),
            Err(e) => {
                (self.cfg.log)(format!("diagnóstico: no se pudo abrir la carpeta: {e}"));
                self.notice = Some(format!("No se pudo abrir la carpeta del log: {e}"));
            }
        }
        cx.notify();
    }

    /// «Copiar información»: recoge versiones en segundo plano (WSL con plazo de 3 s; sin WSL, «n/d») y las copia.
    pub(super) fn diag_copy_info(&mut self, cx: &mut Context<Self>) {
        let Some(d) = &self.cfg.diag else { return };
        if self.diag_busy {
            return;
        }
        self.diag_busy = true;
        let (gather, sink) = (d.gather.clone(), d.sink.clone());
        cx.spawn(async move |this, cx| {
            let mut v = cx
                .background_executor()
                .spawn(async move { gather() })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.diag_busy = false;
                v.theme = Some(theme_name());
                match &sink {
                    Some(s) => {
                        diag::copy_info(&v, &**s);
                    }
                    None => {
                        cx.write_to_clipboard(ClipboardItem::new_string(diag::info_text(&v)));
                    }
                }
                (this.cfg.log)("diagnóstico: información copiada".to_string());
                this.notice = Some("Información copiada al portapapeles".to_string());
                cx.notify();
            });
        })
        .detach();
    }
}
