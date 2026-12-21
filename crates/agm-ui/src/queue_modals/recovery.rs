//! Revisión manual compartida entre la cola de una sesión y las colas sin sesión abierta.
use super::*;

pub(super) fn reviewable(q: &SessionQueue) -> bool {
    q.unconfirmed() || (q.paused && q.delivered())
}

pub(super) fn review_prompt<V: 'static>(
    q: &SessionQueue,
    t: &Theme,
    cx: &Context<V>,
    resolve: impl Fn(&mut V, u64, bool, &mut Context<V>) + Copy + 'static,
) -> Option<Div> {
    let item = q.items.front().filter(|_| reviewable(q))?;
    let id = item.id;
    let button = |label: &'static str, received| {
        th::text(th::control_button(label, t), t.text.xs)
            .h(px(t.heights.button))
            .px(px(t.space.s2))
            .child(label)
            .on_click(cx.listener(move |v, _: &ClickEvent, _, cx| resolve(v, id, received, cx)))
    };
    Some(
        div().flex().flex_col().gap(px(t.space.s2))
            .child(th::text(div(), t.text.sm)
                .text_color(th::color(t.status.warn.fg))
                .child("Sin confirmar · Comprueba si este prompt llegó a la conversación antes de reintentarlo."))
            .child(th::text(div(), t.text.sm)
                .id("cola-revision")
                .max_h(px(t.heights.menu_max / 3.0))
                .overflow_y_scroll()
                .p(px(t.space.s2))
                .bg(th::color(t.bg.base))
                .text_color(th::color(t.fg.primary))
                .child(item.text.clone()))
            .child(div().flex().items_center().gap(px(t.space.s2))
                .child(button("Dejar pendiente", false))
                .child(button("Marcar recibido", true))
                .child(th::text(div(), t.text.xs).text_color(th::color(t.fg.muted))
                    .child("La cola seguirá en pausa."))),
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Recovery {
    List,
    Choose(String),
    Checking(String, PromptDestination),
    Confirm(String, Box<VerifiedTarget>),
    Done(String),
}

fn orphan(sid: &str, targets: &[SendTarget]) -> bool {
    !targets.iter().any(|t| t.dest.session_id == sid)
}

fn available(t: &SendTarget) -> bool {
    t.queue_len == 0 && !t.in_flight
}

impl SendToView {
    pub(super) fn orphans(&self) -> impl Iterator<Item = String> + '_ {
        self.book
            .session_ids()
            .into_iter()
            .filter(|sid| orphan(sid, &self.targets))
    }

    pub(super) fn open_recovery(&mut self, step: Recovery, cx: &mut Context<Self>) {
        self.step = SendStep::Recover(step);
        self.error = None;
        self.recovery_index = 0;
        self.scroll = ScrollHandle::new();
        cx.notify();
    }

    fn recovery_back(&mut self, cx: &mut Context<Self>) {
        match &self.step {
            SendStep::Recover(Recovery::Checking(from, _) | Recovery::Confirm(from, _)) => {
                self.open_recovery(Recovery::Choose(from.clone()), cx);
            }
            SendStep::Recover(Recovery::Choose(_)) => self.open_recovery(Recovery::List, cx),
            _ => {
                self.step = SendStep::Compose;
                self.want_focus = true;
                self.error = None;
                cx.notify();
            }
        }
    }

    pub(super) fn sync_recovery(&mut self, cx: &mut Context<Self>) {
        let (from, target) = match &self.step {
            SendStep::Recover(Recovery::Choose(from)) => (from, None),
            SendStep::Recover(Recovery::Checking(from, dest)) => (from, Some(dest)),
            SendStep::Recover(Recovery::Confirm(from, target)) => (from, Some(&target.dest)),
            _ => {
                cx.notify();
                return;
            }
        };
        if self.book.queue_len(from) == 0 || !orphan(from, &self.targets) {
            self.open_recovery(Recovery::List, cx);
        } else if target
            .is_some_and(|dest| !self.targets.iter().any(|t| &t.dest == dest && available(t)))
        {
            self.open_recovery(Recovery::Choose(from.clone()), cx);
            self.error =
                Some("El destino cambió. Vuelve a elegir una sesión con la cola vacía.".into());
        }
        cx.notify();
    }

    pub(crate) fn recovery_result(
        &mut self,
        result: Result<(), &'static str>,
        moved: bool,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) if moved => self.open_recovery(Recovery::Done("Cola reasignada y en pausa. Abre su cola en el Panel y pulsa «Reanudar» cuando quieras enviar.".into()), cx),
            Ok(()) => self.error = None,
            Err(why) => self.error = Some(why.into()),
        }
        cx.notify();
    }

    /// Se usa la misma verificación de PID, carpeta y panel que al enviar a una sesión.
    pub(super) fn reviewed_destination(
        &mut self,
        result: Result<Vec<VerifiedTarget>, String>,
        cx: &mut Context<Self>,
    ) {
        let SendStep::Recover(Recovery::Checking(from, dest)) = &self.step else {
            return;
        };
        match result {
            Ok(mut v) if v.len() == 1 && v[0].dest == *dest => {
                self.open_recovery(Recovery::Confirm(from.clone(), Box::new(v.remove(0))), cx);
            }
            result => {
                self.open_recovery(Recovery::Choose(from.clone()), cx);
                self.error = Some(
                    result
                        .err()
                        .unwrap_or_else(|| "Cambió el destino seleccionado.".into()),
                );
            }
        }
    }

    fn choose_recovery(&mut self, index: usize, cx: &mut Context<Self>) {
        match &self.step {
            SendStep::Recover(Recovery::List) => {
                let from = self.orphans().nth(index);
                if let Some(from) = from {
                    self.open_recovery(Recovery::Choose(from), cx);
                }
            }
            SendStep::Recover(Recovery::Choose(from)) => {
                if !self
                    .book
                    .queue(from)
                    .is_some_and(|q| !q.in_flight && !reviewable(q))
                {
                    return;
                }
                if let Some(t) = self.targets.iter().filter(|t| available(t)).nth(index) {
                    let dest = t.dest.clone();
                    self.open_recovery(Recovery::Checking(from.clone(), dest.clone()), cx);
                    cx.emit(SendToEvent::Review(vec![dest]));
                }
            }
            _ => {}
        }
    }

    fn confirm_recovery(&self, cx: &mut Context<Self>) {
        if let SendStep::Recover(Recovery::Confirm(from, target)) = &self.step {
            cx.emit(SendToEvent::Reassign(from.clone(), target.clone()));
        }
    }

    pub(super) fn recovery_key(&mut self, ks: &Keystroke, cx: &mut Context<Self>) {
        match ks.key.as_str() {
            "escape" => self.recovery_back(cx),
            "enter" if ks.modifiers.control => self.confirm_recovery(cx),
            "enter" => self.choose_recovery(self.recovery_index, cx),
            "up" | "down" => {
                let len = match self.step {
                    SendStep::Recover(Recovery::List) => self.orphans().count(),
                    SendStep::Recover(Recovery::Choose(_)) => {
                        self.targets.iter().filter(|t| available(t)).count()
                    }
                    _ => return,
                };
                self.recovery_index = if ks.key == "up" {
                    self.recovery_index.saturating_sub(1)
                } else {
                    (self.recovery_index + 1).min(len.saturating_sub(1))
                };
                self.scroll.scroll_to_item(self.recovery_index);
                cx.notify();
            }
            _ => {}
        }
    }

    fn choices(
        &self,
        rows: impl Iterator<Item = String>,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id("cola-opciones")
            .max_h(px(t.heights.menu_max / 2.0))
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .children(rows.enumerate().map(|(i, label)| {
                th::text(div(), t.text.sm)
                    .id(("cola-opcion", i))
                    .flex_none()
                    .p(px(t.space.s2))
                    .rounded(px(t.radii.sm))
                    .text_color(th::color(t.fg.primary))
                    .when(self.recovery_index == i, |d| d.bg(th::color(t.selection)))
                    .cursor_pointer()
                    .hover(|d| d.bg(th::color(t.bg.raised)))
                    .on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| this.choose_recovery(i, cx)),
                    )
                    .child(label)
            }))
    }

    pub(super) fn render_recovery(&self, step: &Recovery, t: &Theme, cx: &Context<Self>) -> Div {
        let c = th::color;
        let note = |s: String| {
            th::text(div(), t.text.sm)
                .text_color(c(t.fg.secondary))
                .child(s)
        };
        let card = div().flex().flex_col().gap(px(t.space.s3)).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    th::text(div(), t.text.lg)
                        .text_color(c(t.fg.primary))
                        .child("Colas sin sesión"),
                )
                .child(
                    th::text(th::control_button("cola-volver", t), t.text.sm)
                        .h(px(t.heights.button))
                        .px(px(t.space.s2))
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.recovery_back(cx)))
                        .child("Volver · Esc"),
                ),
        );
        let card = match step {
            Recovery::List => {
                if self.orphans().next().is_none() {
                    card.child(note(
                        "No hay colas sin sesión en los proyectos abiertos.".into(),
                    ))
                } else {
                    let labels = self.orphans().filter_map(|sid| {
                        let q = self.book.queue(&sid)?;
                        let state = if reviewable(q) {
                            "Sin confirmar"
                        } else {
                            "Pendiente"
                        };
                        Some(format!("{sid} · {} · {state}", q.len()))
                    });
                    card.child(note(
                        "Selecciona una cola para revisarla · ↑ ↓ e Intro".into(),
                    ))
                    .child(self.choices(labels, t, cx))
                }
            }
            Recovery::Choose(from) => {
                let Some(q) = self.book.queue(from) else {
                    return card;
                };
                let card = card.child(note(format!("Origen · {from} · {} prompt(s)", q.len())));
                if let Some(review) = review_prompt(q, t, cx, |this, id, received, cx| {
                    if let SendStep::Recover(Recovery::Choose(from)) = &this.step {
                        cx.emit(SendToEvent::Resolve(from.clone(), id, received));
                    }
                }) {
                    card.child(review)
                } else if q.in_flight {
                    card.child(note(
                        "Esperando el resultado de la escritura en la terminal.".into(),
                    ))
                } else {
                    let labels = self.targets.iter().filter(|t| available(t)).map(|t| {
                        format!(
                            "{} · {} · {}",
                            t.dest.agent.label(),
                            t.display_title(),
                            t.dest.session_id
                        )
                    });
                    card.child(
                        div()
                            .id("cola-textos")
                            .max_h(px(t.heights.menu_max / 2.0))
                            .overflow_y_scroll()
                            .bg(c(t.bg.base))
                            .p(px(t.space.s2))
                            .children(
                                q.items
                                    .iter()
                                    .enumerate()
                                    .map(|(i, item)| note(format!("{}. {}", i + 1, item.text))),
                            ),
                    )
                    .child(note(
                        if self.targets.iter().any(available) {
                            "Elige un destino con la cola vacía · ↑ ↓ e Intro"
                        } else {
                            "Abre una sesión con la cola vacía para reasignar estos prompts."
                        }
                        .into(),
                    ))
                    .child(self.choices(labels, t, cx))
                }
            }
            Recovery::Checking(_, _) => {
                card.child(note("Comprobando agente, conversación y panel…".into()))
            }
            Recovery::Confirm(from, target) => card
                .child(note(format!(
                    "Origen · {from} · {} prompt(s)",
                    self.book.queue_len(from)
                )))
                .child(note(format!(
                    "Destino · {} · {} · panel {} · PID {} · {}",
                    target.dest.agent.label(),
                    target.dest.session_id,
                    target.pane_session,
                    target.pid,
                    target.dest.cwd
                )))
                .child(note(
                    "La cola se moverá en pausa. No se enviará ningún prompt ahora.".into(),
                ))
                .child(
                    th::text(th::control_button("cola-reasignar", t), t.text.sm)
                        .h(px(t.heights.button))
                        .px(px(t.space.s2))
                        .border_color(c(t.accent.base))
                        .on_click(
                            cx.listener(|this, _: &ClickEvent, _, cx| this.confirm_recovery(cx)),
                        )
                        .child("Confirmar reasignación · Ctrl+Intro"),
                ),
            Recovery::Done(message) => card.child(note(message.clone())),
        };
        card.when_some(self.error.as_ref(), |d, e| {
            d.child(
                th::text(div(), t.text.sm)
                    .text_color(c(t.status.error.fg))
                    .child(e.clone()),
            )
        })
    }
}
