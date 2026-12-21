//! Stories 111 y 176. Diagnóstico local, sin E/S de WSL en el hilo de interfaz.

mod report;

use super::*;
use agm_core::diag::{self, TextSink, Versions};
use report::Report;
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

#[derive(Default)]
pub(super) struct DiagUi {
    pub guard: Option<ModalGuard>,
    info: Option<(Versions, Report)>,
    busy: bool,
    copy_pending: bool,
    copied: bool,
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

    pub(super) fn diag_agents(&mut self, cx: &mut Context<Self>) {
        if self.cfg.diag.is_none() {
            self.notice = Some("Diagnóstico no disponible".into());
            cx.notify();
            return;
        }
        if self.diag_ui.guard.is_none() {
            self.diag_ui.guard = Some(self.gate.block());
        }
        self.diag_refresh(cx);
        cx.notify();
    }

    pub(super) fn diag_close(&mut self, cx: &mut Context<Self>) {
        self.diag_ui.guard = None;
        self.diag_ui.info = None;
        cx.notify();
    }

    pub(super) fn diag_key(&mut self, key: &Keystroke, cx: &mut Context<Self>) {
        match key.key.as_str() {
            "escape" => self.diag_close(cx),
            "f5" => self.diag_refresh(cx),
            "c" if key.modifiers.control && !key.modifiers.alt => self.diag_copy_info(cx),
            _ => {}
        }
    }

    /// Copia la consulta visible si está abierta. Desde el menú o la paleta se pide una nueva.
    pub(super) fn diag_copy_info(&mut self, cx: &mut Context<Self>) {
        if let Some((v, report)) = &self.diag_ui.info {
            self.diag_write(report.text(v), cx);
            self.diag_ui.copied = true;
            cx.notify();
        } else {
            self.diag_ui.copy_pending = true;
            self.diag_refresh(cx);
        }
    }

    fn diag_refresh(&mut self, cx: &mut Context<Self>) {
        let Some(d) = &self.cfg.diag else { return };
        if self.diag_ui.busy {
            return;
        }
        self.diag_ui.busy = true;
        self.diag_ui.info = None;
        self.diag_ui.copied = false;
        let pending = self
            .panel_driver
            .as_ref()
            .map(PanelDriver::recheck_for_diagnosis);
        cx.notify();
        let gather = d.gather.clone();
        cx.spawn(async move |this, cx| {
            let (mut v, checked) = cx
                .background_executor()
                .spawn(async move {
                    // El driver actualiza también el panel y las colas. Esperar aquí evita copiar la configuración anterior
                    // cuando la consulta del helper termina antes que la lectura de los hooks.
                    let start = std::time::Instant::now();
                    let v = gather();
                    let checked = pending.and_then(|rx| {
                        rx.recv_timeout(diag::INFO_TIMEOUT.saturating_sub(start.elapsed())).ok()
                    });
                    (v, checked)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.diag_ui.busy = false;
                v.theme = Some(theme_name());
                let embedded = this.cfg.helper.as_ref().map(|h| (h.embedded_version.as_str(), h.embedded_sha256));
                let mut report = Report::new(&v, checked.as_ref().unwrap_or(&this.panel_status), embedded);
                if checked.is_none() {
                    report.advice.push("Se muestra la última configuración conocida. Pulsa F5 para volver a comprobar los hooks.".into());
                }
                if std::mem::take(&mut this.diag_ui.copy_pending) {
                    this.diag_write(report.text(&v), cx);
                    this.diag_ui.copied = true;
                    this.notice = Some("Información copiada al portapapeles".to_string());
                }
                if this.diag_ui.guard.is_some() {
                    this.diag_ui.info = Some((v, report));
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn diag_write(&self, text: String, cx: &mut Context<Self>) {
        if let Some(sink) = self.cfg.diag.as_ref().and_then(|d| d.sink.as_ref()) {
            sink.put(&text);
        } else {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
        (self.cfg.log)("diagnóstico: información copiada".to_string());
    }

    pub(super) fn render_diag(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.diag_ui.guard.as_ref()?;
        let t = cx.theme();
        let c = th::color;
        let mut body = div().flex().flex_col().gap(px(t.space.s2));
        if let Some((v, report)) = &self.diag_ui.info {
            let row = |name, config, events, history, last: String| {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .min_h(px(t.heights.session_row))
                    .border_b(px(t.borders.hairline))
                    .border_color(c(t.border.subtle))
                    .child(div().flex_1().text_color(c(t.fg.primary)).child(name))
                    .child(div().flex_1().child(config))
                    .child(
                        div()
                            .flex_1()
                            .when(events == "Activos", |d| d.text_color(c(t.status.ok.fg)))
                            .child(events),
                    )
                    .child(div().flex_1().child(history))
                    .child(div().flex_1().child(last))
            };
            let table = div()
                .w_full()
                .min_w(px(t.widths.palette))
                .child(
                    row(
                        "Agente",
                        "Hooks",
                        "Eventos",
                        "Historial",
                        "Último evento".into(),
                    )
                    .font_weight(th::weight(t.text.md.weight)),
                )
                .children(
                    report
                        .rows
                        .iter()
                        .map(|r| row(r.name, r.config, r.events, r.history, r.last_event.clone())),
                );
            body = body
                .child(format!("AGCIA  {}", v.agcia.as_deref().unwrap_or(diag::ND)))
                .child(format!("Helper incluido  {}", report.included))
                .child(format!("Helper de WSL conectado  {}", v.helper_label()))
                .child(div().id("diag-tabla").overflow_x_scroll().child(table))
                .child(format!("Verificación de PID de Codex  {}", report.pid))
                .children(
                    report
                        .advice
                        .iter()
                        .cloned()
                        .map(|note| div().text_color(c(t.status.warn.fg)).child(note)),
                );
        } else {
            body = body.child("Comprobando el helper y los agentes…");
        }
        let button = |id: &'static str, label: &'static str, enabled| {
            th::control_button_if(id, t, enabled)
                .px(px(t.space.s3))
                .child(label)
        };
        let ready = !self.diag_ui.busy;
        let actions = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .justify_end()
            .gap(px(t.space.s2))
            .child(
                button("diag-comprobar", "Comprobar de nuevo · F5", ready)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.diag_refresh(cx))),
            )
            .child(
                button(
                    "diag-copiar",
                    if self.diag_ui.copied {
                        "Copiado"
                    } else {
                        "Copiar · Ctrl+C"
                    },
                    ready,
                )
                .when(ready, |b| {
                    b.on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.diag_copy_info(cx)))
                }),
            )
            .child(
                button("diag-cerrar", "Cerrar · Esc", true)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.diag_close(cx))),
            );
        let card = th::text(div().id("diag-agentes"), t.text.sm)
            .w_full()
            .max_w(px(t.widths.palette + t.widths.term_list))
            .max_h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(t.space.s3))
            .p(px(t.space.s5))
            .bg(c(t.bg.overlay))
            .text_color(c(t.fg.secondary))
            .border(px(t.borders.hairline))
            .border_color(c(t.border.default))
            .rounded(px(t.radii.lg))
            .shadow(vec![th::shadow(t.elevation.level2)])
            .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
            .child(
                th::text(div(), t.text.lg)
                    .flex_none()
                    .text_color(c(t.fg.primary))
                    .child("Estado de los agentes"),
            )
            .child(body.flex_none())
            .child(actions.flex_none());
        Some(
            div()
                .id("diag-velo")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .p(px(t.space.s4))
                .bg(th::alpha(t.scrim))
                .on_any_mouse_down(cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    this.diag_close(cx);
                    cx.stop_propagation();
                }))
                .child(card)
                .into_any_element(),
        )
    }
}
