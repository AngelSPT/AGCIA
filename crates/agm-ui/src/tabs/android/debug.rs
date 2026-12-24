//! Sesión JDWP explícita: estado efímero, comandos tipados y workers cancelables.
use super::*;
use agm_mobile::{
    debug::{self, Action},
    source::{self, Location},
};
use std::sync::{
    mpsc::{self, SyncSender},
    Mutex,
};
use std::time::Duration;

const OUTPUT_LIMIT: usize = 64 * 1024;
const POINT_LIMIT: usize = 100;

#[derive(Clone)]
struct Point {
    location: Location,
    enabled: bool,
}

#[derive(Default)]
struct Mailbox {
    output: String,
    done: Option<Result<String, String>>,
}

#[derive(Default)]
pub(super) struct Debugger {
    stop: Option<Arc<AtomicBool>>,
    task: Option<Task<()>>,
    commands: Option<SyncSender<Action>>,
    pid: Option<String>,
    searching: bool,
    validating: bool,
    output: String,
    error: Option<String>,
    points: Vec<Point>,
    class: Option<String>,
}

impl Drop for Debugger {
    fn drop(&mut self) {
        if let Some(stop) = &self.stop {
            stop.store(true, Ordering::Release);
        }
    }
}

fn bounded(text: &str) -> String {
    let mut start = text.len().saturating_sub(OUTPUT_LIMIT);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    text[start..].to_owned()
}

fn jvm_class(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 512
        && text.split('.').all(|part| {
            let mut chars = part.chars();
            chars
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
                && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
        })
}

impl Debugger {
    fn matches(&self, token: &Arc<AtomicBool>) -> bool {
        self.stop.as_ref().is_some_and(|s| Arc::ptr_eq(s, token)) && !token.load(Ordering::Acquire)
    }

    fn send(&mut self, action: Action) -> bool {
        let result = self
            .commands
            .as_ref()
            .ok_or_else(|| "No hay conexión JDWP activa.".to_owned())
            .and_then(|tx| {
                tx.try_send(action).map_err(|_| {
                    "El depurador está ocupado o desconectado; vuelve a intentarlo.".to_owned()
                })
            });
        match result {
            Ok(()) => true,
            Err(error) => {
                self.error = Some(error);
                false
            }
        }
    }
}

impl WorkspaceView {
    fn debug_probe(&mut self, cx: &mut Context<Self>) {
        self.check_android_project(cx);
        let Some(panel) = self.android.panel.as_mut() else {
            return;
        };
        let (Some(project), Some(serial), Some(apk)) = (
            panel.project.clone(),
            panel.serial.clone(),
            panel.apk.clone(),
        ) else {
            return;
        };
        if !deploy::valid(panel, &serial, &apk)
            || panel.debug.searching
            || panel.debug.commands.is_some()
        {
            return;
        }
        panel.debug = Debugger::default();
        let stop = Arc::new(AtomicBool::new(false));
        panel.debug.stop = Some(stop.clone());
        panel.debug.searching = true;
        panel.debug.task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    agm_core::diag::catch_task(|| debug::probe(&project.root, &serial, &apk))
                })
                .await
                .and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                let Some(panel) = this
                    .android
                    .panel
                    .as_mut()
                    .filter(|p| p.debug.matches(&stop))
                else {
                    return;
                };
                let d = &mut panel.debug;
                d.searching = false;
                match result {
                    Ok(pid) => d.pid = Some(pid),
                    Err(error) => d.error = Some(error),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn debug_connect(&mut self, cx: &mut Context<Self>) {
        self.check_android_project(cx);
        let source = self.android_source(cx).ok();
        let Some(panel) = self.android.panel.as_mut() else {
            return;
        };
        let (Some(project), Some(serial), Some(apk), Some(pid)) = (
            panel.project.clone(),
            panel.serial.clone(),
            panel.apk.clone(),
            panel.debug.pid.clone(),
        ) else {
            return;
        };
        if !deploy::valid(panel, &serial, &apk) || panel.debug.commands.is_some() {
            return;
        }
        let Some(stop) = panel.debug.stop.clone() else {
            return;
        };
        let (tx, rx) = mpsc::sync_channel(24);
        if let Some(loc) = source.clone() {
            let _ = tx.try_send(Action::Observe(loc));
        }
        panel.debug.commands = Some(tx);
        panel.debug.error = None;
        let mailbox = Arc::new(Mutex::new(Mailbox::default()));
        let (worker_box, worker_stop) = (mailbox.clone(), stop.clone());
        cx.background_executor()
            .spawn(async move {
                let result = agm_core::diag::catch_task(|| {
                    if let Some(source) = source {
                        source::validate(&project.root, &apk, &source)?;
                    }
                    debug::run(
                        &project.root,
                        &serial,
                        &apk,
                        &pid,
                        &worker_stop,
                        rx,
                        |text| worker_box.lock().unwrap().output = bounded(&text),
                    )
                })
                .and_then(|r| r);
                worker_box.lock().unwrap().done = Some(result);
            })
            .detach();
        panel.debug.task = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            let keep = this.update(cx, |this, cx| {
                let Some(panel) = this
                    .android
                    .panel
                    .as_mut()
                    .filter(|p| p.debug.matches(&stop))
                else {
                    return false;
                };
                let d = &mut panel.debug;
                let mut mail = mailbox.lock().unwrap();
                let changed = d.output != mail.output || mail.done.is_some();
                d.output.clone_from(&mail.output);
                let keep = if let Some(result) = mail.done.take() {
                    match result {
                        Ok(output) => d.output = bounded(&output),
                        Err(error) => d.error = Some(error),
                    }
                    d.commands = None;
                    d.pid = None;
                    d.validating = false;
                    for point in &mut d.points {
                        point.enabled = false;
                    }
                    false
                } else {
                    true
                };
                if changed {
                    cx.notify();
                }
                keep
            });
            if !matches!(keep, Ok(true)) {
                break;
            }
        }));
        cx.notify();
    }

    fn debug_point(&mut self, mut location: Location, cx: &mut Context<Self>) {
        // A stored breakpoint must also observe edits made since it was disabled.
        if let Ok(active) = self.android_source(cx) {
            if active.path == location.path {
                location.dirty = active.dirty;
            }
        }
        let Some(panel) = self.android.panel.as_mut() else {
            return;
        };
        let (Some(project), Some(apk), Some(stop)) = (
            panel.project.clone(),
            panel.apk.clone(),
            panel.debug.stop.clone(),
        ) else {
            return;
        };
        let d = &mut panel.debug;
        if d.commands.is_none() || d.validating {
            return;
        }
        if d.points.len() >= POINT_LIMIT && !d.points.iter().any(|p| p.location == location) {
            d.error = Some("Límite de 100 puntos de interrupción.".into());
            cx.notify();
            return;
        }
        d.validating = true;
        d.error = None;
        cx.spawn(async move |this, cx| {
            let checked = location.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    agm_core::diag::catch_task(|| source::validate(&project.root, &apk, &checked))
                })
                .await
                .and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                let Some(panel) = this
                    .android
                    .panel
                    .as_mut()
                    .filter(|p| p.debug.matches(&stop))
                else {
                    return;
                };
                let d = &mut panel.debug;
                d.validating = false;
                match result {
                    Err(error) => d.error = Some(error),
                    Ok(()) if d.send(Action::Breakpoint(location.clone())) => {
                        if let Some(point) = d.points.iter_mut().find(|p| p.location == location) {
                            point.enabled = true;
                        } else {
                            d.points.push(Point {
                                location,
                                enabled: true,
                            });
                        }
                    }
                    Ok(()) => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn debug_view(&self, cx: &mut Context<Self>) -> Div {
        let Some(panel) = self.android.panel.as_ref() else {
            return div();
        };
        let t = cx.theme();
        let d = &panel.debug;
        let selected = panel.serial.as_ref().zip(panel.apk.as_ref());
        let ready = selected.is_some_and(|(s, a)| deploy::valid(panel, s, a));
        let connected = d.commands.is_some();
        let mut view = div().flex().flex_col().gap(px(t.space.s2))
            .child(th::text(div(), t.text.md).child("Depuración Android · JDWP"))
            .child("Elige módulo, variante debug y dispositivo en Ejecutar. Compila, instala y abre la aplicación antes de buscar su proceso.");
        if let Some((serial, apk)) = selected {
            view = view.child(format!(
                "{} · {} · {} · {}",
                apk.module, apk.variant, apk.package, serial
            ));
        }
        view = view.child(
            th::control_button_if("debug-probe", t, ready && !connected && !d.searching)
                .child(if d.searching {
                    "Buscando proceso…"
                } else {
                    "Buscar proceso"
                })
                .when(ready && !connected && !d.searching, |b| {
                    b.on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.debug_probe(cx)))
                }),
        );
        if let Some(pid) = &d.pid {
            view = view.child(format!(
                "PID {pid} · {}",
                if connected {
                    "Conexión solicitada; estado en consola"
                } else {
                    "Pendiente de confirmación"
                }
            ));
            if !connected {
                view = view.child(
                    th::control_button_if("debug-confirm", t, ready)
                        .child(format!("Confirmar conexión al PID {pid}"))
                        .when(ready, |b| {
                            b.on_click(
                                cx.listener(|this, _: &ClickEvent, _, cx| this.debug_connect(cx)),
                            )
                        }),
                );
            }
        }
        let mut controls = div().flex().flex_wrap().gap(px(t.space.s2));
        for (i, (label, action)) in [
            ("Pausar", Action::Pause),
            ("Continuar", Action::Continue),
            ("Entrar", Action::Step),
            ("Saltar", Action::Next),
            ("Salir", Action::Out),
            ("Pila", Action::Stack),
            ("Variables", Action::Locals),
        ]
        .into_iter()
        .enumerate()
        {
            controls = controls.child(
                th::control_button_if(("debug-action", i), t, connected)
                    .child(label)
                    .when(connected, |b| {
                        b.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            let active=this.android_source(cx).ok();
                            let changed = this.android_project().and_then(|proj|this.viewers.get(&proj.session)).is_some_and(|v|v.read(cx).has_unsaved());
                            if let Some(p) = this.android.panel.as_mut() {
                                if changed && matches!(action,Action::Continue|Action::Step|Action::Out|Action::Next) {
                                    p.debug.error=Some("Hay cambios en el editor. Guarda y vuelve a compilar o descártalos antes de avanzar.".into());
                                } else {
                                    if matches!(action,Action::Continue|Action::Step|Action::Out|Action::Next) && active.is_some_and(|loc|!p.debug.send(Action::Observe(loc))) {
                                        cx.notify();
                                        return;
                                    }
                                    p.debug.send(action.clone());
                                }
                            }
                            cx.notify();
                        }))
                    }),
            );
        }
        controls = controls.child(
            th::control_button_if("debug-stop", t, d.stop.is_some())
                .child("Desconectar / detener depuración")
                .when(d.stop.is_some(), |b| {
                    b.on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        if let Some(p) = this.android.panel.as_mut() {
                            p.debug = Debugger::default();
                        }
                        cx.notify();
                    }))
                }),
        );
        view = view.child(controls).child("Puntos: se comprueba la fuente guardada y la fecha del APK al activarlos. La consola informa de símbolos o líneas no ejecutables rechazados por jdb.");
        view = view.child(
            th::control_button_if("debug-add", t, connected && !d.validating)
                .child(if d.validating {
                    "Comprobando fuente…"
                } else {
                    "Punto en línea activa del editor"
                })
                .when(connected && !d.validating, |b| {
                    b.on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        match this.android_source(cx) {
                            Ok(mut location) => {
                                if let Some(class) = this
                                    .android
                                    .panel
                                    .as_ref()
                                    .and_then(|p| p.debug.class.clone())
                                {
                                    location.class = class;
                                }
                                this.debug_point(location, cx);
                            }
                            Err(error) => {
                                if let Some(p) = this.android.panel.as_mut() {
                                    p.debug.error = Some(error);
                                }
                            }
                        }
                        cx.notify();
                    }))
                }),
        );
        view = view.child(th::control_button("debug-class",t).child(format!("Clase JVM del portapapeles · {}",d.class.as_deref().unwrap_or("automática")))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                let text = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
                if let Some(p) = this.android.panel.as_mut() {
                    let text = text.trim();
                    if jvm_class(text) { p.debug.class = Some(text.into()); p.debug.error = None; }
                    else { p.debug.error = Some("Copia un nombre JVM, por ejemplo com.example.MainActivity$Companion.".into()); }
                }
                cx.notify();
            })));
        view = view.child(
            th::control_button("debug-auto-class", t)
                .child("Usar clase automática")
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    if let Some(p) = this.android.panel.as_mut() {
                        p.debug.class = None;
                    }
                    cx.notify();
                })),
        );
        for (index, point) in d.points.iter().enumerate() {
            let location = point.location.clone();
            let active = point.enabled;
            let path = location.path.clone();
            let line = location.line;
            let mut row = div().flex().flex_wrap().gap(px(t.space.s2)).child(format!(
                "{}:{} · {} · {}",
                location.path,
                line,
                location.class,
                if active {
                    "enviado a jdb"
                } else {
                    "desactivado"
                }
            ));
            row = row.child(
                th::control_button(("debug-goto", index), t)
                    .child("Ir a fuente")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.android_goto(&path, line, cx)
                    })),
            );
            row = row.child(
                th::control_button_if(("debug-toggle", index), t, connected && !d.validating)
                    .child(if active { "Desactivar" } else { "Activar" })
                    .when(connected && !d.validating, |b| {
                        b.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if active {
                                if let Some(p) = this.android.panel.as_mut() {
                                    if p.debug
                                        .send(Action::Clear(location.class.clone(), location.line))
                                    {
                                        if let Some(point) = p.debug.points.get_mut(index) {
                                            point.enabled = false;
                                        }
                                    }
                                }
                            } else {
                                this.debug_point(location.clone(), cx);
                            }
                            cx.notify();
                        }))
                    }),
            );
            row = row.child(
                th::control_button_if(("debug-remove", index), t, !d.validating)
                    .child("Quitar")
                    .when(!d.validating, |b| {
                        b.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if let Some(p) = this.android.panel.as_mut() {
                                if let Some(point) = p.debug.points.get(index).cloned() {
                                    if !point.enabled
                                        || p.debug.send(Action::Clear(
                                            point.location.class,
                                            point.location.line,
                                        ))
                                    {
                                        p.debug.points.remove(index);
                                    }
                                }
                            }
                            cx.notify();
                        }))
                    }),
            );
            view = view.child(row);
        }
        if let Some(error) = &d.error {
            view = view.child(
                div()
                    .text_color(th::color(t.status.error.fg))
                    .child(error.clone()),
            );
        }
        view.child(th::text(div(), t.text.sm).child(format!(
            "Consola JDWP (últimos 64 KiB) · ubicación, pila y variables\n{}",
            d.output
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        bounded, jvm_class, mpsc, Action, Arc, AtomicBool, Debugger, Ordering, OUTPUT_LIMIT,
    };
    #[test]
    fn bounded_output_preserves_utf8() {
        let value = "á".repeat(OUTPUT_LIMIT);
        let output = bounded(&value);
        assert!(output.len() <= OUTPUT_LIMIT);
        assert!(value.ends_with(&output));
    }
    #[test]
    fn class_names_are_structured() {
        assert!(jvm_class("com.example.MainActivity$Companion"));
        for value in ["", "a..b", "a; quit", "a\nb", "1Bad", "a/Bad"] {
            assert!(!jvm_class(value));
        }
    }
    #[test]
    fn cancel_and_generation_discard_old_workers() {
        let old = Arc::new(AtomicBool::new(false));
        let new = Arc::new(AtomicBool::new(false));
        let mut d = Debugger::default();
        d.stop = Some(old.clone());
        assert!(d.matches(&old));
        assert!(!d.matches(&new));
        drop(d);
        assert!(old.load(Ordering::Acquire));
    }
    #[test]
    fn typed_commands_are_bounded_and_disconnect_is_reported() {
        let (tx, rx) = mpsc::sync_channel(1);
        let mut d = Debugger::default();
        d.commands = Some(tx);
        assert!(d.send(Action::Pause));
        assert!(!d.send(Action::Continue));
        assert_eq!(rx.recv().unwrap(), Action::Pause);
        drop(rx);
        assert!(!d.send(Action::Stack));
        assert!(d.error.is_some());
    }
}
