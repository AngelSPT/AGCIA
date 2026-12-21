//! Story 110 (FR-87, S283): banda no modal de «helper ausente/antiguo» con «Instalar/Actualizar», y los comandos de la
//! paleta «Actualizar helper de WSL» / «Instalar hooks de Claude». Nunca hay instalación silenciosa: todo parte de un clic
//! o de un comando, y el trabajo (wsl.exe) corre en un hilo de fondo.

use super::*;
use agm_core::helper_install::{self, HelperState};

/// Lo que aporta la app para instalar el helper (la UI no conoce `wsl.exe` ni los bytes embebidos).
pub struct HelperInstallConfig {
    /// Versión del helper incluido en el exe (para la banda).
    pub embedded_version: String,
    /// Huella del helper incluido, para compararla con la del proceso conectado.
    pub embedded_sha256: &'static str,
    /// Estado del helper instalado (bloqueante: hilo de fondo).
    pub check: Arc<dyn Fn() -> HelperState + Send + Sync>,
    /// Instala/actualiza el embebido y reconecta el pool; `Ok` = línea de versión instalada, `Err` = mensaje accionable.
    pub install: Arc<dyn Fn() -> Result<String, String> + Send + Sync>,
    /// `agm-helper install-hooks`; `Ok` = lo que imprimió, `Err` = mensaje.
    pub hooks: Arc<dyn Fn() -> Result<String, String> + Send + Sync>,
}

/// Estado de la banda (en la vista).
#[derive(Default)]
pub(super) struct HelperUi {
    /// Último estado conocido; `None` = aún sin comprobar.
    pub state: Option<HelperState>,
    pub busy: bool,
    /// Resultado de la última acción (texto, ¿error?).
    pub note: Option<(String, bool)>,
    pub dismissed: bool,
}

impl WorkspaceView {
    /// Tras el primer frame: comprueba en segundo plano si el helper falta o es antiguo.
    pub(super) fn start_helper_check(&mut self, cx: &mut Context<Self>) {
        let Some(h) = &self.cfg.helper else { return };
        let check = h.check.clone();
        cx.spawn(async move |this, cx| {
            let st = cx.background_executor().spawn(async move { check() }).await;
            let _ = this.update(cx, |this, cx| {
                (this.cfg.log)(format!("helper: estado {st:?}"));
                this.helper_ui.state = Some(st);
                cx.notify();
            });
        })
        .detach();
    }

    /// «Instalar»/«Actualizar» (clic en la banda o comando de la paleta).
    pub(super) fn run_helper_install(&mut self, cx: &mut Context<Self>) {
        let Some(h) = &self.cfg.helper else { return };
        if self.helper_ui.busy {
            return;
        }
        self.helper_ui.busy = true;
        self.helper_ui.dismissed = false;
        self.helper_ui.note = None;
        let (install, check) = (h.install.clone(), h.check.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    let r = install();
                    let st = r.as_ref().ok().map(|_| check());
                    (r, st)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.helper_ui.busy = false;
                match r {
                    (Ok(v), st) => {
                        (this.cfg.log)(format!("helper: instalado ({v})"));
                        this.helper_ui.state = Some(st.unwrap_or(HelperState::Ok));
                        this.helper_ui.note = Some((
                            format!("Helper instalado ({v}). AGCIA se reconecta sola al nuevo helper; los hooks se instalan aparte."),
                            false,
                        ));
                    }
                    (Err(e), _) => {
                        (this.cfg.log)(format!("helper: error de instalación: {e}"));
                        this.helper_ui.note = Some((e, true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// «Instalar hooks de Claude».
    pub(super) fn run_install_hooks(&mut self, cx: &mut Context<Self>) {
        let Some(h) = &self.cfg.helper else { return };
        if self.helper_ui.busy {
            return;
        }
        self.helper_ui.busy = true;
        self.helper_ui.dismissed = false;
        let hooks = h.hooks.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let r = cx.background_executor().spawn(async move { hooks() }).await;
            let _ = this.update(cx, |this, cx| {
                this.helper_ui.busy = false;
                this.helper_ui.note = Some(match r {
                    Ok(_) => {
                        if let Some(d) = &this.panel_driver {
                            d.recheck_hooks();
                        }
                        (
                            "Hooks instalados (Claude, Antigravity, Codex, Gemini y OpenCode; copias .agm-bak).".into(),
                            false,
                        )
                    }
                    Err(e) => (e, true),
                });
                (this.cfg.log)("helper: install-hooks terminado".to_string());
                cx.notify();
            });
        })
        .detach();
    }

    /// Volcado del estado de la banda para las pruebas con guion (`helperstate`).
    #[cfg(feature = "test-hooks")]
    pub(super) fn helper_state_dump(&self) -> String {
        let u = &self.helper_ui;
        format!(
            "estado={:?} ocupado={} nota={:?} cerrada={} comandos={}",
            u.state,
            u.busy,
            u.note,
            u.dismissed,
            self.cfg.helper.is_some()
        )
    }

    /// Banda no modal bajo la barra de pestañas; `None` si no hay nada que decir.
    pub(super) fn render_helper_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let h = self.cfg.helper.as_ref()?;
        let ui = &self.helper_ui;
        if ui.dismissed {
            return None;
        }
        let (text, is_err, action) = if ui.busy {
            (
                "Instalando… (WSL puede tardar unos segundos)".to_string(),
                false,
                None,
            )
        } else if let Some((n, e)) = &ui.note {
            (n.clone(), *e, None)
        } else {
            let st = ui.state.as_ref()?;
            let text = helper_install::banner_text(st, &h.embedded_version)?;
            let label = if matches!(st, HelperState::Missing) {
                "Instalar"
            } else {
                "Actualizar"
            };
            (text, false, Some(label))
        };
        let t = cx.theme();
        let c = th::color;
        let (bg, fg) = if is_err {
            (t.status.error.tint, t.status.error.fg)
        } else {
            (t.status.warn.tint, t.status.warn.fg)
        };
        Some(
            th::text(div(), t.text.sm)
                .id("banda-helper")
                .w_full()
                .flex_none()
                .min_h(px(t.heights.tab))
                .px(px(t.space.s3))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(t.space.s3))
                .bg(c(bg))
                .text_color(c(fg))
                .border_b(px(t.borders.hairline))
                .border_color(c(t.border.subtle))
                .child(div().flex_1().child(text))
                .when_some(action, |d, label| {
                    d.child(
                        th::control_button_if("helper-instalar", t, !ui.busy)
                            .px(px(t.space.s3))
                            .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                                this.run_helper_install(cx)
                            }))
                            .child(label),
                    )
                })
                .when(!ui.busy, |d| {
                    d.child(
                        th::control_button("helper-descartar", t)
                            .px(px(t.space.s3))
                            .on_click(cx.listener(|this, _e: &ClickEvent, _w, cx| {
                                this.helper_ui.dismissed = true;
                                cx.notify();
                            }))
                            .child("Cerrar"),
                    )
                })
                .into_any_element(),
        )
    }
}
