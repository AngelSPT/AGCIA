//! Controles del servicio de ventana y distinción explícita del piloto anterior.
use super::super::sharing::{Cmd, State};
use super::*;
use agm_proto::remote::Permissions;

fn grants(p: Permissions) -> String {
    let mut v = vec!["Proyectos abiertos"];
    if p.files {
        v.push("archivos");
    }
    if p.open {
        v.push("abrir proyectos");
    }
    if p.screen {
        v.push("pantallas de terminal");
    }
    if p.input {
        v.push("ejecutar comandos");
    }
    v.join(" · ")
}

impl WorkspaceView {
    pub(in crate::tabs) fn workspace_indicator(&self, cx: &Context<Self>) -> Option<Div> {
        let s = &self.sharing;
        if s.idle() {
            return None;
        }
        let t = cx.theme();
        let color = if s.permissions.input {
            t.status.warn
        } else {
            t.status.working
        };
        let caption = if s.permissions.input {
            "Remote · control de terminal"
        } else {
            "Remote"
        };
        Some(
            th::text(div(), t.text.sm)
                .flex_none()
                .flex()
                .items_center()
                .gap(px(t.space.s3))
                .px(px(t.space.s3))
                .py(px(t.space.s1))
                .bg(th::color(color.tint))
                .text_color(th::color(color.fg))
                .child(div().flex_1().min_w_0().truncate().child(format!(
                    "{caption}   ·   {}   ·   {}",
                    s.phone,
                    s.status()
                )))
                .child(
                    th::control_button("workspace-show", t)
                        .child("Administrar")
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.open_remote(Restore::Terminal, window, cx);
                        })),
                )
                .when(!matches!(s.state, State::Revoking), |d| {
                    d.child(
                        th::control_button("workspace-stop", t)
                            .child("Pausar")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.pause_sharing(cx);
                            })),
                    )
                }),
        )
    }

    fn workspace_button(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        action: Cmd,
        enabled: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let t = cx.theme();
        th::text(th::control_button_if(id, t, enabled), t.text.sm)
            .px(px(t.space.s3))
            .py(px(t.space.s1))
            .text_left()
            .child(label.into())
            .when(enabled, |b| {
                b.tab_index(0)
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.sharing_cmd(action, window, cx)
                    }))
            })
    }

    pub(super) fn workspace_content(
        &self,
        mut content: Div,
        panel: &Panel,
        size: Pixels,
        cx: &Context<Self>,
    ) -> Div {
        let t = cx.theme();
        let s = &self.sharing;
        let p = s.permissions;
        let b = |id, label: &'static str, action, enabled| {
            self.workspace_button(id, label, action, enabled, cx)
        };
        content = content.child(section("Espacio de trabajo", t));
        if let Some(distro) = &s.confirm {
            let message = format!(
                "Se eliminará el teléfono inscrito para este usuario de {distro}, aunque esté desconectado. Volver a vincularlo requerirá otro QR."
            );
            let controls = buttons(t)
                .child(b("space-no", "Cancelar", Cmd::Cancel, true))
                .child(b("space-yes", "Confirmar revocación", Cmd::Revoke, true));
            return content.child(
                card(t)
                    .child(section("¿Revocar el vínculo?", t))
                    .child(note(message, t))
                    .child(controls),
            );
        }
        if let State::Failed(e) = &s.state {
            content = content.child(note(e.clone(), t).text_color(th::color(t.status.error.fg)));
        }
        if s.idle() {
            if let Some(project) = panel.project.as_ref() {
                let description = format!(
                    "Comparte todos los proyectos de esta ventana, incluidos los que abras después. El vínculo se guarda en {} hasta que lo revoques.",
                    project.distro
                );
                content = content.child(note(description, t));
                content = content.child(self.phone_picker(panel, cx));
                if let Discovery::Loaded(n) = &panel.discovery {
                    content = content.child(value("Origen privado", &n.origin, t));
                }
                let hint = "El catálogo de proyectos se comparte siempre. Para recuperar un vínculo, elige sus permisos originales.";
                let mut scope = card(t)
                    .child(section("Acceso desde Android", t))
                    .child(note(hint, t));
                for (id, label, action, checked, enabled) in [
                    (
                        "space-files",
                        "Consultar carpetas y archivos",
                        Cmd::Files,
                        p.files,
                        true,
                    ),
                    (
                        "space-open",
                        "Abrir recientes y favoritos",
                        Cmd::Open,
                        p.open,
                        true,
                    ),
                    (
                        "space-screen",
                        "Ver las terminales y Codex",
                        Cmd::Screen,
                        p.screen,
                        true,
                    ),
                    (
                        "space-input",
                        "Escribir y ejecutar comandos",
                        Cmd::Input,
                        p.input,
                        p.screen,
                    ),
                    (
                        "space-retry",
                        "Reintentar si el PC pierde Tailscale",
                        Cmd::Retry,
                        s.retry,
                        true,
                    ),
                ] {
                    scope = scope.child(
                        self.workspace_button(id, check(checked, label), action, enabled, cx)
                            .justify_start(),
                    );
                }
                if p.files || p.screen {
                    scope=scope.child(note("Los archivos y las terminales pueden mostrar claves, mensajes o datos privados.",t));
                }
                if p.input {
                    let warning = "El teléfono podrá ejecutar comandos con tus permisos en las terminales abiertas, incluso modificar o borrar archivos fuera del proyecto.";
                    scope = scope.child(note(warning, t).text_color(th::color(t.status.warn.fg)));
                }
                content = content
                    .child(scope)
                    .child(b(
                        "space-start",
                        "Activar acceso privado",
                        Cmd::Start,
                        panel.selection.is_some(),
                    ))
                    .child(b(
                        "space-offline",
                        "Revocar vínculo guardado…",
                        Cmd::Ask,
                        true,
                    ));
            } else {
                content=content.child(note("Selecciona un proyecto de WSL para elegir dónde conservar el vínculo. El servicio compartirá también las pestañas locales.",t));
                if !s.distro.is_empty() {
                    content = content.child(b(
                        "space-offline-last",
                        "Revocar vínculo anterior…",
                        Cmd::Ask,
                        true,
                    ));
                }
            }
            return content.child(self.remote_button(
                "remote-mode",
                "Usar piloto temporal de Codex",
                Action::Mode,
                true,
                cx,
            ));
        }
        let now = Instant::now();
        content = match &s.state {
            State::Empty => content.child(b(
                "space-invite",
                "Generar QR de un solo uso",
                Cmd::Invite,
                true,
            )),
            State::Scan(qr, until) if *until > now => {
                let expiry = format!(
                    "El QR vence en {}. El vínculo se conserva hasta revocarlo.",
                    countdown(*until, now)
                );
                let code = div().self_center().child(qr_canvas(qr.clone(), size));
                content.child(
                    card(t)
                        .child(section("Escanea con AGCIA Remote", t))
                        .child(code)
                        .child(note(expiry, t)),
                )
            }
            State::Pending(id, device, until) if *until > now => {
                let check_label = check(s.checked, "Coinciden las huellas y los permisos");
                let consent =
                    self.workspace_button("space-match", check_label, Cmd::Match, true, cx);
                let decisions = buttons(t)
                    .child(b(
                        "space-accept",
                        "Autorizar vínculo",
                        Cmd::Approve,
                        s.checked,
                    ))
                    .child(b("space-reject", "Rechazar y pausar", Cmd::Pause, true));
                content.child(
                    card(t)
                        .child(section("Compara ambas pantallas", t))
                        .child(value("Solicitud", id, t))
                        .child(value("Huella del teléfono", device, t))
                        .child(value("Huella del PC", &s.server, t))
                        .child(note(grants(p), t))
                        .child(consent)
                        .child(decisions),
                )
            }
            State::Scan(..) | State::Pending(..) => content
                .child(note("La invitación ha vencido.", t))
                .child(b("space-renew", "Nuevo QR", Cmd::Invite, true)),
            State::Waiting => {
                let help = "Abre la app con Tailscale activo. Se verificará la clave guardada sin pedir otro QR.";
                content.child(note(help, t))
            }
            State::Retrying => {
                let help = "Se descartó la conexión anterior. Se volverá a comprobar la red privada automáticamente.";
                content.child(note(help, t))
            }
            _ => content,
        };
        let mut info = card(t)
            .child(value("Android", &s.phone, t))
            .child(value("Acceso", &grants(p), t))
            .child(value("HTTPS", &s.origin, t))
            .child(value("Distribución", &s.distro, t));
        if !s.server.is_empty() {
            info = info.child(value("Huella del PC", &s.server, t));
        }
        if !s.device.is_empty() {
            info = info.child(value("Huella del teléfono", &s.device, t));
        }
        if let Some(a) = s.activity {
            info = info.child(value("Última actividad", a, t));
        }
        if let Some(e) = &s.last_error {
            info = info.child(value("Incidencia", e, t));
        }
        content.child(info)
    }

    pub(super) fn workspace_footer(&self, cx: &Context<Self>) -> Div {
        let s = &self.sharing;
        let t = cx.theme();
        let enabled = !s.idle() && !matches!(s.state, State::Revoking);
        let help = if s.idle() {
            "Requiere la APK compatible con Espacio de trabajo. El piloto sigue disponible por separado."
        } else {
            "Cerrar el panel mantiene el acceso. Pausar o salir de Desktop conserva el vínculo."
        };
        let controls = buttons(t)
            .items_center()
            .child(section(s.status(), t))
            .when(enabled, |d| {
                d.child(self.workspace_button("space-pause", "Pausar", Cmd::Pause, true, cx))
            })
            .when(enabled && !s.device.is_empty(), |d| {
                d.child(self.workspace_button("space-revoke", "Revocar…", Cmd::Ask, true, cx))
            });
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(t.space.s2))
            .p(px(t.space.s3))
            .border_t(px(t.borders.hairline))
            .border_color(th::color(t.border.default))
            .child(controls)
            .child(note(help, t))
    }
}
