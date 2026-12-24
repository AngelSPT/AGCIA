//! Controles del panel y pintura del QR temporal en píxeles físicos.
use super::*;
use crate::scrollbar::scrollbar;
use agm_proto::remote::Activity;
use agm_theme::{StatusColor, Theme};
use state::Qr;
mod space;

impl WorkspaceView {
    pub(in crate::tabs) fn with_remote_panel(
        &mut self,
        body: Div,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(panel) = &mut self.remote else {
            return body;
        };
        if std::mem::take(&mut panel.focus_pending) {
            panel.focus.focus(window, cx);
        }
        let t = cx.theme();
        let viewport = f32::from(window.viewport_size().width);
        let split = viewport >= t.widths.card_max + t.widths.card_min;
        let width = viewport.min(t.widths.card_max);
        let inset = (t.space.s4 + t.space.s3 + t.borders.hairline) * 2.0;
        let qr_size = px(t.widths.card_min.min(width - inset)).max(Pixels::ZERO);
        let now = Instant::now();
        let dock = self.render_remote(qr_size, now, cx);
        if split {
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(div().flex().flex_1().min_w_0().min_h_0().child(body))
                .child(dock.flex_none().w(px(width)))
        } else {
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(dock.flex_1())
        }
    }

    fn render_remote(
        &self,
        qr_size: Pixels,
        now: Instant,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let panel = self.remote.as_ref().expect("panel visible");
        let t = cx.theme();
        let c = th::color;
        let button =
            |id, label, action, enabled| self.remote_button(id, label, action, enabled, cx);
        let phase = &panel.access.phase;
        let (status, color) = status(phase, t);
        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(t.space.s2))
            .px(px(t.space.s4))
            .py(px(t.space.s3))
            .border_b(px(t.borders.hairline))
            .border_color(c(t.border.default))
            .child(th::text(div(), t.text.md).child(file_menu::AGCIA_REMOTE))
            .child(button("remote-close", "Cerrar · Esc", Action::Close, true));

        let mut content = div()
            .flex()
            .flex_col()
            .gap(px(t.space.s3))
            .p(px(t.space.s4));
        if panel.workspace {
            content = self.workspace_content(content, panel, qr_size, cx);
        } else if let Some(project) = &panel.project {
            if matches!(phase, Phase::Setup) {
                content = content.child(button(
                    "remote-mode",
                    "Volver a Espacio de trabajo",
                    Action::Mode,
                    true,
                ));
            }
            let mut scope = card(t)
                .child(section("Proyecto", t))
                .child(value("Distribución WSL", &project.distro, t))
                .child(value("Carpeta", &project.path, t));
            if let Discovery::Loaded(network) = &panel.discovery {
                scope = scope.child(value("Origen HTTPS", &network.origin, t));
                if let Some(phone) = panel.selection.and_then(|i| network.phones.get(i)) {
                    scope = scope.child(value("Teléfono Android", &phone.name, t));
                }
            }
            let deferred_scope = if matches!(phase, Phase::Scan(_)) {
                Some(scope)
            } else {
                content = content.child(scope);
                None
            };
            content = match phase {
                Phase::Setup => content.children(self.render_remote_setup(panel, cx)),
                Phase::ConfirmForget => content.child(
                    card(t)
                        .child(section("¿Olvidar el teléfono guardado?", t))
                        .child(note(format!(
                            "Se eliminará la única autorización del usuario de WSL en {} aunque corresponda a otro teléfono o proyecto. Para volver a vincularlo necesitarás otro QR.",
                            project.distro), t))
                        .child(buttons(t)
                            .child(button("remote-cancel-forget", "Cancelar", Action::CancelForget, true))
                            .child(button("remote-forget", "Confirmar olvido", Action::Forget, true))),
                ),
                Phase::Forgetting => content.child(note("Eliminando la autorización local…", t)),
                Phase::Preparing => content.child(note(
                    "Comprobando el teléfono y preparando el origen privado en Tailscale.",
                    t,
                )),
                Phase::Ready => content.child(
                    card(t)
                        .when(panel.access.limits.remember, |d| d
                            .child(section("Si ya recordaste este teléfono", t))
                            .child(note("Para reactivar, usa el mismo teléfono, proyecto, origen HTTPS y permisos de envío, decisiones y respuesta final. El plazo original se conserva.", t))
                            .child(button("remote-resume", "Reactivar sin QR", Action::Resume, true).self_start()))
                        .child(section("Comprueba el origen en Android", t))
                        .child(note(
                            "En AGCIA · Codex piloto, introduce el origen HTTPS exacto y pulsa «Comprobar antes de generar el QR». Si Desktop aparece en espera, pulsa «Escanear QR» en Android y genera el código aquí.",
                            t,
                        ))
                        .child(button("remote-invite", "HTTPS comprobado · Generar QR", Action::Invite, true).self_start()),
                ),
                Phase::Resuming => content.child(note("Verificando la autorización guardada…", t)),
                Phase::Generating => content.child(note("Generando la invitación de un uso…", t)),
                Phase::Scan(qr) if panel.access.remaining(now).is_some_and(|s| s > 0) => {
                    content.child(
                        card(t)
                            .child(section("Escanea en AGCIA · Codex piloto", t))
                            .child(note("El código se oculta al recibir la solicitud.", t))
                            .child(div().self_center().child(qr_canvas(qr.clone(), qr_size)))
                            .child(invitation(panel, t)),
                    )
                }
                Phase::Scan(_) => content.child(note("La invitación ha vencido.", t)),
                Phase::Verify { checked } => {
                    let active = panel.access.remaining(now).is_some_and(|s| s > 0);
                    content.child(
                        card(t)
                            .border_l(px(t.borders.marker))
                            .border_color(c(t.status.waiting.fg))
                            .child(section("Cotejo en Android", t))
                            .child(note(
                                "Compara el ID, el proyecto, las huellas completas y los permisos con los datos que muestra AGCIA Remote en el teléfono.",
                                t,
                            ))
                            .child(request(panel, t))
                            .child(self.remote_button(
                                "remote-checked",
                                check(*checked, "He cotejado todos los datos"),
                                Action::Check,
                                active,
                                cx,
                            ).self_start())
                            .child(
                                buttons(t)
                                    .child(button("remote-approve", "Autorizar vínculo", Action::Approve, *checked && active))
                                    .child(button("remote-reject", "Rechazar", Action::Revoke, true)),
                            ),
                    )
                }
                Phase::Approving => content.child(note("Confirmando el consentimiento local…", t)),
                Phase::Approved => content.child(
                    card(t)
                        .child(section("Confirma en Android", t))
                        .child(note("Pulsa «Confirmar después de aprobar en el PC» en el teléfono.", t))
                        .child(request(panel, t)),
                ),
                Phase::Linked | Phase::Dormant => content.child(
                    card(t)
                        .when(matches!(phase, Phase::Dormant), |d| d.child(note(
                            "Sin sesión interactiva. Desbloquea el teléfono y vuelve a conectar desde AGCIA Remote.", t)))
                        .when_some(panel.access.remembered_until, |d, until| {
                            d.child(value("Teléfono recordado · tiempo restante", &countdown(until, now), t))
                        })
                        .when_some(panel.access.watch_until.filter(|until| *until > now), |d, until| {
                            d.child(value("Seguimiento del estado del turno · tiempo restante", &countdown(until, now), t))
                        })
                        .child(button("remote-revoke", if panel.access.remembered_until.is_some() {
                            "Revocar y olvidar"
                        } else {
                            "Revocar vínculo"
                        }, Action::Revoke, true).self_start())
                        .child(section("Permisos del vínculo", t))
                        .child(request(panel, t)),
                ),
                Phase::Revoking => content.child(note("Retirando el acceso y cerrando el servicio privado…", t)),
                Phase::Stopping => content.child(note("Cerrando el servicio privado…", t)),
                Phase::End(end) => content.child(
                    card(t)
                        .when_some(error(end), |d, e| d.child(note(e, t)))
                        .child(button("remote-reset", "Nueva conexión", Action::Reset, true).self_start()),
                ),
            };
            if let Some(scope) = deferred_scope {
                content = content.child(scope);
            }
            if !matches!(
                phase,
                Phase::Setup
                    | Phase::ConfirmForget
                    | Phase::Forgetting
                    | Phase::End(_)
                    | Phase::Revoking
                    | Phase::Stopping
            ) {
                let limits = panel.access.limits;
                let mut permissions = "Solo lectura";
                if limits.submit || limits.decide {
                    permissions = "Lectura";
                }
                let mut detail = permissions.to_string();
                if limits.submit {
                    detail.push_str(" · Envío de instrucciones");
                }
                if limits.share_answer && panel.access.request.is_none() {
                    detail.push_str(" · Respuesta final de Codex si se solicita envío");
                }
                if limits.decide {
                    detail.push_str(" · Decisiones de Codex");
                }
                content = content.child(card(t).child(value("Permisos máximos", &detail, t)));
            }
            if !panel.access.activity.is_empty() {
                content = content.child(activity(panel, now, t));
            }
        } else {
            content = content.child(card(t).child(note(
                "Abre una carpeta de WSL y selecciona su pestaña para conectar un teléfono.",
                t,
            )));
        }

        let footer = if panel.workspace {
            self.workspace_footer(cx)
        } else {
            div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(t.space.s2))
            .px(px(t.space.s4))
            .py(px(t.space.s3))
            .border_t(px(t.borders.hairline))
            .border_color(c(t.border.default))
            .child(
                buttons(t)
                    .items_center()
                    .justify_between()
                    .child(
                        th::text(div(), t.text.sm)
                            .px(px(t.space.s2))
                            .py(px(t.space.s1))
                            .rounded(px(t.radii.sm))
                            .bg(c(color.tint))
                            .text_color(c(color.fg))
                            .child(status),
                    )
                    .when_some(panel.access.remaining(now), |d, seconds| {
                        let timer = if matches!(phase, Phase::Linked) { "Sesión" } else { "Caduca en" };
                        d.child(th::text(div(), t.text.sm).child(format!(
                            "{timer} {}:{:02}",
                            seconds / 60,
                            seconds % 60,
                        )))
                    })
                    .when(
                        panel.session.is_some()
                            && !matches!(phase, Phase::Revoking | Phase::Stopping),
                        |d| {
                            let label = if matches!(phase, Phase::Preparing) {
                                "Cancelar"
                            } else {
                                "Detener"
                            };
                            d.child(button("remote-stop", label, Action::Stop, true))
                        },
                    ),
            )
            .child(note(
                if panel.access.limits.remember {
                    "Detener, cerrar o cambiar de pestaña termina el acceso y el seguimiento. La autorización guardada se conserva hasta que venza o se revoque."
                } else {
                    "Cerrar el panel o la ventana, o cambiar de pestaña, detiene el acceso."
                },
                t,
            ))
        };

        th::text(div(), t.text.base)
            .id("agcia-remote")
            .track_focus(&panel.focus)
            .tab_group()
            .tab_stop(false)
            .flex()
            .flex_col()
            .min_h_0()
            .border_l(px(t.borders.hairline))
            .border_color(c(t.border.default))
            .bg(c(t.bg.surface))
            .child(header)
            .child(
                div()
                    .relative()
                    .min_h_0()
                    .flex_1()
                    .bg(c(t.bg.base))
                    .child(
                        div()
                            .id("remote-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&panel.scroll)
                            .child(content),
                    )
                    .child(scrollbar(
                        panel.bar.get_or_init(|| ScrollbarState::new(cx)),
                        panel.scroll.clone(),
                        gpui::Axis::Vertical,
                    )),
            )
            .child(footer)
    }

    fn phone_picker(&self, panel: &Panel, cx: &Context<Self>) -> Div {
        let t = cx.theme();
        let button =
            |id, label, action, enabled| self.remote_button(id, label, action, enabled, cx);
        let discover = button(
            "remote-discover",
            SharedString::from(match panel.discovery {
                Discovery::Idle => "Buscar Android",
                Discovery::Loading => "Buscando Android…",
                _ => "Volver a buscar",
            }),
            Action::Discover,
            !matches!(panel.discovery, Discovery::Loading),
        )
        .self_start();
        let phones = card(t).child(section("Teléfonos en Tailscale", t));
        let phones = match &panel.discovery {
            Discovery::Idle => phones
                .child(note("Conecta Tailscale en el PC y en Android.", t))
                .child(discover),
            Discovery::Loading => phones
                .child(note("Consultando los dispositivos Android conectados…", t))
                .child(discover),
            Discovery::Failed(e) => phones
                .child(note(e.clone(), t).text_color(th::color(t.status.error.fg)))
                .child(discover),
            Discovery::Loaded(network) => phones
                .child(note("Selecciona el Android de tu red privada.", t))
                .children(network.phones.iter().enumerate().map(|(i, phone)| {
                    self.remote_button(
                        ("remote-phone", i),
                        check(panel.selection == Some(i), &phone.name),
                        Action::Phone(i),
                        true,
                        cx,
                    )
                    .justify_start()
                }))
                .child(discover),
        };
        phones
    }

    fn render_remote_setup(&self, panel: &Panel, cx: &Context<Self>) -> [Div; 3] {
        let t = cx.theme();
        let button =
            |id, label, action, enabled| self.remote_button(id, label, action, enabled, cx);
        let phones = self.phone_picker(panel, cx);
        let limits = panel.access.limits;
        let ready = matches!(panel.discovery, Discovery::Loaded(_)) && panel.selection.is_some();
        let permissions = card(t)
            .child(section("Permisos máximos", t))
            .child(note("Lectura de sesiones del proyecto · siempre activa", t))
            .child(
                button(
                    "remote-submit",
                    check(limits.submit, "Envío de instrucciones"),
                    Action::ToggleSubmit,
                    true,
                )
                .self_start(),
            )
            .child(
                button(
                    "remote-share-answer",
                    check(limits.share_answer, "Compartir respuesta final de Codex"),
                    Action::ToggleShareAnswer,
                    limits.submit,
                )
                .self_start(),
            )
            .child(note(
                "Requiere envío. El teléfono podrá leer la última respuesta del hilo temporal. Puede incluir información privada.",
                t,
            ))
            .child(
                button(
                    "remote-decide",
                    check(limits.decide, "Decisiones de Codex"),
                    Action::ToggleDecide,
                    true,
                )
                .self_start(),
            )
            .child(note(
                "El teléfono podrá aprobar una vez o denegar la solicitud vigente de Codex.",
                t,
            ))
            .child(
                button(
                    "remote-remember",
                    check(limits.remember, "Recordar teléfono hasta 8 h"),
                    Action::ToggleRemember,
                    limits.submit,
                )
                .self_start(),
            )
            .child(note(
                "Requiere envío y confirmación en Android. Permite reconectar sin QR en sesiones de hasta 5 min y seguir el estado de un turno hasta 2 h.",
                t,
            ))
            .child(
                button(
                    "remote-start",
                    "Activar HTTPS privado".into(),
                    Action::Start,
                    ready,
                )
                .self_start()
                .when(ready, |b| b.border_color(th::color(t.focus))),
            );
        let forget = card(t)
            .child(section("Autorización guardada en WSL", t))
            .child(note("Solo se recuerda un teléfono por usuario de la distribución. Para cambiarlo, olvida el anterior. Puedes hacerlo sin red y sin el teléfono.", t))
            .child(button("remote-ask-forget", "Olvidar teléfono…".into(), Action::AskForget, true).self_start());
        [phones, permissions, forget]
    }

    fn remote_button(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        action: Action,
        enabled: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let t = cx.theme();
        let ring = vec![th::ring(th::color(t.focus), t.borders.marker)];
        th::text(th::control_button_if(id, t, enabled), t.text.sm)
            .px(px(t.space.s3))
            .py(px(t.space.s1))
            .text_left()
            .child(label.into())
            .when(enabled, |b| {
                b.tab_index(0)
                    .focus_visible(move |s| s.shadow(ring))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.remote_action(action, cx);
                    }))
            })
    }
}

fn check(checked: bool, label: &str) -> SharedString {
    let glyph = if checked { "☑" } else { "☐" };
    format!("{glyph}  {label}").into()
}

fn countdown(until: Instant, now: Instant) -> String {
    let remaining = until.saturating_duration_since(now);
    let seconds = remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0);
    format!(
        "{}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

fn status(phase: &Phase, t: &Theme) -> (&'static str, StatusColor) {
    match phase {
        Phase::Setup => ("Apagado", t.status.info),
        Phase::ConfirmForget => ("Confirmación pendiente", t.status.waiting),
        Phase::Forgetting => ("Olvidando teléfono", t.status.working),
        Phase::Preparing => ("Preparando HTTPS", t.status.working),
        Phase::Ready => ("HTTPS preparado", t.status.info),
        Phase::Resuming => ("Reactivando", t.status.working),
        Phase::Generating => ("Generando QR", t.status.working),
        Phase::Scan(_) => ("Invitación disponible", t.status.info),
        Phase::Verify { .. } => ("Solicitud pendiente", t.status.waiting),
        Phase::Approving => ("Autorizando", t.status.working),
        Phase::Approved => ("Esperando a Android", t.status.waiting),
        Phase::Linked => ("Vinculado", t.status.ok),
        Phase::Dormant => ("Esperando reconexión", t.status.waiting),
        Phase::Revoking => ("Revocando", t.status.working),
        Phase::Stopping => ("Deteniendo", t.status.working),
        Phase::End(End::Cancelled) => ("Preparación cancelada", t.status.info),
        Phase::End(End::Stopped) => ("Detenido", t.status.info),
        Phase::End(End::Forgotten) => ("Sin teléfono guardado", t.status.info),
        Phase::End(End::Rejected) => ("Solicitud rechazada", t.status.info),
        Phase::End(End::Revoked) => ("Vínculo revocado", t.status.info),
        Phase::End(End::Expired) => ("Acceso vencido", t.status.warn),
        Phase::End(End::Failed(_)) => ("Error · acceso cerrado", t.status.error),
    }
}

fn error(end: &End) -> Option<String> {
    match end {
        End::Failed(e) => Some(e.clone()),
        _ => None,
    }
}

fn card(t: &Theme) -> Div {
    div()
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(t.space.s2))
        .p(px(t.space.s3))
        .rounded(px(t.radii.md))
        .border(px(t.borders.hairline))
        .border_color(th::color(t.border.default))
        .bg(th::color(t.bg.surface))
}

fn buttons(t: &Theme) -> Div {
    div().flex().flex_wrap().gap(px(t.space.s2))
}

fn section(title: &'static str, t: &Theme) -> Div {
    th::text(div(), t.text.md).child(title)
}

fn note(msg: impl Into<SharedString>, t: &Theme) -> Div {
    th::text(div(), t.text.sm)
        .text_color(th::color(t.fg.secondary))
        .child(msg.into())
}

fn value(label: &'static str, value: &str, t: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .child(note(label, t))
        .child(
            th::text(div(), t.text.sm)
                .font_family(crate::fonts::terminal_family())
                .child(value.to_owned()),
        )
}

fn invitation(panel: &Panel, t: &Theme) -> Div {
    let mut details = div().flex().flex_col().gap(px(t.space.s2));
    if let Some(invite) = &panel.access.invite {
        details = details
            .child(value(
                "ID del proyecto en la invitación",
                &invite.project_id,
                t,
            ))
            .child(value("Huella de la instancia del PC", &invite.server, t));
    }
    details
}

fn request(panel: &Panel, t: &Theme) -> Div {
    let mut details = invitation(panel, t);
    if let Some(request) = &panel.access.request {
        details = details
            .when(!request.id.is_empty(), |d| d.child(value("ID de la solicitud", &request.id, t)))
            .when(panel.access.limits.remember && panel.access.requested_submission() && panel.access.remembered_until.is_none(),
                |d| d.child(note("Vínculo temporal hasta que confirmes en Android que deseas recordar este teléfono por un máximo de 8 h.", t)))
            .child(value(
                "Huella de la clave del dispositivo",
                &request.device,
                t,
            ))
            .child(value("Permisos exactos", &request.permissions, t))
            .child(note(
                if panel.access.shares_answer() {
                    "Este vínculo permite leer la respuesta final de Codex. Puede incluir información privada."
                } else {
                    "La respuesta final de Codex no se comparte con este vínculo."
                },
                t,
            ));
    }
    details
}

fn activity(panel: &Panel, now: Instant, t: &Theme) -> Div {
    card(t)
        .child(section("Actividad reciente", t))
        .children(panel.access.activity.iter().map(|(at, action)| {
            let (label, result) = match action {
                Activity::Read => ("Lectura", "Completada"),
                Activity::Instruction => ("Instrucción", "Aceptada"),
                Activity::Receipt => ("Consulta de recibo", "Completada"),
                Activity::Approvals => ("Consulta de solicitudes", "Completada"),
                Activity::Decision => ("Decisión de Codex", "Registrada"),
                Activity::Rejected => ("Operación", "Rechazada"),
            };
            let age = now.saturating_duration_since(*at).as_secs();
            let when = if age < 60 {
                format!("hace {age} s")
            } else {
                format!("hace {} min", age / 60)
            };
            buttons(t)
                .justify_between()
                .child(th::text(div(), t.text.sm).child(label))
                .child(note(format!("{result} · {when}"), t))
        }))
}

fn qr_canvas(qr: Arc<Qr>, target: Pixels) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            // Un módulo ocupa el mismo número entero de píxeles físicos en ambos ejes.
            let scale = window.scale_factor();
            let device_edge = f32::from(bounds.size.width.min(bounds.size.height)) * scale;
            let module = ((device_edge.floor() - 1.0) / qr.side as f32).floor();
            if module < 1.0 {
                return;
            }
            let edge = module * qr.side as f32;
            let center = (device_edge - edge) / 2.0;
            let x = (f32::from(bounds.origin.x) * scale + center).round();
            let y = (f32::from(bounds.origin.y) * scale + center).round();
            let device = |v| px(v / scale);
            window.paint_quad(fill(
                Bounds::new(
                    point(device(x), device(y)),
                    size(device(edge), device(edge)),
                ),
                white(),
            ));
            for run in &qr.runs {
                window.paint_quad(fill(
                    Bounds::new(
                        point(
                            device(x + run.x as f32 * module),
                            device(y + run.y as f32 * module),
                        ),
                        size(device(run.width as f32 * module), device(module)),
                    ),
                    black(),
                ));
            }
        },
    )
    .size(target)
}
