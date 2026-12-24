//! PreviewActivity real, confirmada y cancelable; nunca conserva una captura como resultado.
use super::*;
use agm_mobile::{
    apk::Apk,
    compose::{self, Preview},
};
use std::{sync::Mutex, time::Duration};

const OUTPUT_LIMIT: usize = 64 * 1024;

#[derive(Clone)]
struct Request {
    apk: Apk,
    serial: String,
    preview: Preview,
}

#[derive(Default)]
pub(super) struct Previews {
    apk: Option<Apk>,
    rows: Vec<Preview>,
    selected: Option<usize>,
    confirmation: Option<Request>,
    stop: Option<Arc<AtomicBool>>,
    task: Option<Task<()>>,
    output: String,
    error: Option<String>,
    rendered: bool,
}

impl Previews {
    pub(super) fn busy(&self) -> bool {
        self.stop.is_some()
    }
    pub(super) fn invalidate(&mut self) {
        *self = Self::default();
    }
    fn matches(&self, stop: &Arc<AtomicBool>) -> bool {
        self.stop.as_ref().is_some_and(|s| Arc::ptr_eq(s, stop))
    }
}
impl Drop for Previews {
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

fn diagnostic_location(error: &str) -> Option<(String, u32)> {
    for line in error.lines() {
        for (index, _) in line.match_indices(':') {
            let Some((number, _)) = line[index + 1..].split_once(':') else {
                continue;
            };
            if let Ok(number) = number.parse::<u32>() {
                if index > 0 && number > 0 {
                    return Some((line[..index].to_string(), number));
                }
            }
        }
    }
    None
}

#[derive(Default)]
struct Mailbox {
    output: String,
    done: Option<Result<Apk, String>>,
}

fn current(panel: &Panel, request: &Request) -> bool {
    deploy::valid(panel, &request.serial, &request.apk)
        && panel.compose.apk.as_ref() == Some(&request.apk)
        && panel
            .compose
            .selected
            .and_then(|i| panel.compose.rows.get(i))
            == Some(&request.preview)
}

impl WorkspaceView {
    fn compose_discover(&mut self, cx: &mut Context<Self>) {
        self.check_android_project(cx);
        let Some(panel) = self.android.panel.as_ref() else {
            return;
        };
        let (Some(project), Some(apk)) = (panel.project.clone(), panel.apk.clone()) else {
            return;
        };
        if self.android.busy(&project, false) {
            return;
        }
        let panel = self.android.panel.as_mut().unwrap();
        panel.mirror.release(cx);
        panel.compose.invalidate();
        let stop = Arc::new(AtomicBool::new(false));
        panel.compose.stop = Some(stop.clone());
        panel.compose.apk = Some(apk.clone());
        panel.compose.task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    agm_core::diag::catch_task(|| compose::discover(&project.root, &apk))
                })
                .await
                .and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                let Some(panel) = this
                    .android
                    .panel
                    .as_mut()
                    .filter(|p| p.compose.matches(&stop))
                else {
                    return;
                };
                let d = &mut panel.compose;
                d.stop = None;
                if stop.load(Ordering::Acquire) {
                    d.error = Some("Descubrimiento cancelado.".into());
                    cx.notify();
                    return;
                }
                if d.apk != panel.apk {
                    d.invalidate();
                    return;
                }
                match result {
                    Ok(rows) => d.rows = rows,
                    Err(error) => d.error = Some(error),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn compose_propose(&mut self, cx: &mut Context<Self>) {
        self.check_android_project(cx);
        let Some(panel) = self.android.panel.as_ref() else {
            return;
        };
        let Some(project) = &panel.project else {
            return;
        };
        if self.android.busy(project, false) {
            return;
        }
        let Some(preview) = panel
            .compose
            .selected
            .and_then(|i| panel.compose.rows.get(i))
            .cloned()
        else {
            return;
        };
        let (Some(apk), Some(serial)) = (panel.apk.clone(), panel.serial.clone()) else {
            return;
        };
        let request = Request {
            apk,
            serial,
            preview,
        };
        if !current(panel, &request) {
            return;
        }
        self.android.panel.as_mut().unwrap().compose.confirmation = Some(request);
        cx.notify();
    }

    fn compose_render(&mut self, cx: &mut Context<Self>) {
        self.check_android_project(cx);
        let Some(panel) = self.android.panel.as_ref() else {
            return;
        };
        let Some(project) = panel.project.clone() else {
            return;
        };
        if self.android.busy(&project, false) {
            return;
        }
        let dirty = self
            .viewers
            .get(&project.session)
            .is_some_and(|v| v.read(cx).has_unsaved());
        let panel = self.android.panel.as_mut().unwrap();
        let Some(request) = panel.compose.confirmation.take() else {
            return;
        };
        if !current(panel, &request) {
            return;
        }
        if dirty {
            panel.compose.error = Some("Guarda los cambios del editor antes de renderizar; después recompila e instala la preview.".into());
            cx.notify();
            return;
        }
        panel.mirror.release(cx);
        panel.compose.rendered = false;
        panel.compose.output.clear();
        panel.compose.error = None;
        let stop = Arc::new(AtomicBool::new(false));
        panel.compose.stop = Some(stop.clone());
        let mailbox = Arc::new(Mutex::new(Mailbox::default()));
        let (worker_box, worker_stop, worker_request) =
            (mailbox.clone(), stop.clone(), request.clone());
        cx.background_executor()
            .spawn(async move {
                let r = worker_request;
                let result = agm_core::diag::catch_task(|| {
                    compose::render(
                        &project.root,
                        &r.serial,
                        &r.apk,
                        &r.preview,
                        true,
                        &worker_stop,
                        |text| worker_box.lock().unwrap().output = bounded(&text),
                    )
                })
                .and_then(|r| r);
                worker_box.lock().unwrap().done = Some(result);
            })
            .detach();
        panel.compose.task = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            let keep = this.update(cx, |this, cx| {
                let dirty = this.android.panel.as_ref().and_then(|p| p.project.as_ref())
                    .and_then(|p| this.viewers.get(&p.session))
                    .is_some_and(|v| v.read(cx).has_unsaved());
                let Some(panel) = this
                    .android
                    .panel
                    .as_mut()
                    .filter(|p| p.compose.matches(&stop))
                else {
                    return false;
                };
                let mut mail = mailbox.lock().unwrap();
                panel.compose.output.clone_from(&mail.output);
                let mut success = false;
                let keep = if let Some(result) = mail.done.take() {
                    let valid = current(panel, &request) && !stop.load(Ordering::Acquire) && !dirty;
                    panel.compose.stop = None;
                    if valid {
                        match result {
                            Ok(apk) => {
                                if let Some(Ok(report)) = &mut panel.result {
                                    if let Ok(rows) = &mut report.apks {
                                        rows.retain(|a| {
                                            a.module != apk.module || a.variant != apk.variant
                                        });
                                        rows.push(apk.clone());
                                    }
                                }
                                panel.apk = Some(apk.clone());
                                panel.compose.apk = Some(apk);
                                panel.compose.rendered = true;
                                success = true;
                            }
                            Err(error) => panel.compose.error = Some(error),
                        }
                    } else {
                        panel.compose.error = Some(
                            "Render cancelado, editor modificado o selección cambiada; resultado descartado.".into(),
                        );
                    }
                    false
                } else {
                    true
                };
                if success {
                    this.show_mirror(cx);
                }
                cx.notify();
                keep
            });
            if !matches!(keep, Ok(true)) {
                break;
            }
        }));
        cx.notify();
    }

    pub(super) fn compose_view(&self, cx: &mut Context<Self>) -> Div {
        let Some(panel) = self.android.panel.as_ref() else {
            return div();
        };
        let t = cx.theme();
        let d = &panel.compose;
        let available = panel
            .project
            .as_ref()
            .is_some_and(|p| !self.android.busy(p, false));
        let same = d.apk == panel.apk;
        let ready = available
            && same
            && d.selected.is_some()
            && panel
                .serial
                .as_ref()
                .zip(panel.apk.as_ref())
                .is_some_and(|(s, a)| deploy::valid(panel, s, a));
        let mut view = div().flex().flex_col().gap(px(t.space.s2))
            .child(th::text(div(), t.text.md).child("Vista previa Compose · PreviewActivity"))
            .child("Selecciona un APK debug y un AVD en Ejecutar. La imagen es una captura viva del emulador: sus cambios posteriores también aparecen. Se usan los parámetros del AVD; no se aplican automáticamente tema, tamaño ni otros ajustes de @Preview.")
            .child(th::control_button_if("compose-discover",t,available && panel.apk.is_some()).child("Descubrir previews del módulo seleccionado").when(available && panel.apk.is_some(),|b|b.on_click(cx.listener(|this, _: &ClickEvent, _, cx|this.compose_discover(cx)))));
        if let Some(apk) = &panel.apk {
            view = view.child(format!(
                "{} · {} · {}",
                apk.module,
                apk.variant,
                panel.serial.as_deref().unwrap_or("sin destino")
            ));
        }
        if same {
            for (i, preview) in d.rows.iter().enumerate() {
                let path = preview.path.clone();
                let line = preview.line;
                view = view.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(t.space.s2))
                        .child(
                            th::control_button_if(("compose-select", i), t, available)
                                .child(format!(
                                    "{}{} · {} · {}:{}",
                                    if d.selected == Some(i) { "✓ " } else { "" },
                                    preview.name,
                                    preview.function,
                                    preview.path,
                                    line
                                ))
                                .when(available, |b| {
                                    b.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                        if let Some(p) = this.android.panel.as_mut() {
                                            p.mirror.release(cx);
                                            p.compose.selected = Some(i);
                                            p.compose.confirmation = None;
                                            p.compose.rendered = false;
                                            p.compose.error = None;
                                        }
                                        cx.notify();
                                    }))
                                }),
                        )
                        .child(
                            th::control_button(("compose-source", i), t)
                                .child("Ir a fuente")
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.android_goto(&path, line, cx)
                                })),
                        ),
                );
            }
        } else {
            view = view.child("Cambió el APK: vuelve a descubrir las previews.");
        }
        if same && d.apk.is_some() && d.rows.is_empty() && !d.busy() {
            view = view.child("No se encontraron previews compatibles; consulta el diagnóstico.");
        }
        view = view
            .child("La recompilación es obligatoria antes de cada instalación y render.")
            .child(
                th::control_button_if("compose-render", t, ready)
                    .child("Recompilar, instalar y mostrar…")
                    .when(ready, |b| {
                        b.on_click(
                            cx.listener(|this, _: &ClickEvent, _, cx| this.compose_propose(cx)),
                        )
                    }),
            );
        if let Some(r) = &d.confirmation {
            view = view.child(format!("Confirmar recompilar e instalar {} · {} · {} · función {} ({}:{}). Instalará la APK, reiniciará la app seleccionada y abrirá PreviewActivity en este AVD.", r.apk.package,r.apk.module,r.serial,r.preview.function,r.preview.path,r.preview.line))
                .child(th::control_button_if("compose-confirm",t,ready).child("Confirmar instalación y mostrar").when(ready,|b|b.on_click(cx.listener(|this, _: &ClickEvent, _, cx|this.compose_render(cx)))))
                .child(th::control_button("compose-cancel-confirm",t).child("Cancelar confirmación").on_click(cx.listener(|this, _: &ClickEvent, _, cx| { if let Some(p) = this.android.panel.as_mut() { p.compose.confirmation = None; } cx.notify(); })));
        }
        if d.busy() {
            view = view.child("Operación Compose en curso…").child(
                th::control_button("compose-stop", t)
                    .child("Detener")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        if let Some(p) = this.android.panel.as_mut() {
                            if let Some(stop) = &p.compose.stop {
                                stop.store(true, Ordering::Release);
                            }
                            p.mirror.release(cx);
                            p.compose.rendered = false;
                        }
                        cx.notify();
                    })),
            );
        }
        if d.rendered && same {
            view = view.child("PreviewActivity abierta desde la última operación. Guarda y recompila tras editar; la captura viva no certifica la vigencia de los archivos.");
        }
        if let Some(error) = &d.error {
            view = view.child(
                div()
                    .text_color(th::color(t.status.error.fg))
                    .child(error.clone()),
            );
            if let Some((path, line)) = diagnostic_location(error) {
                view = view.child(
                    th::control_button("compose-error-source", t)
                        .child(format!("Ir al diagnóstico · {path}:{line}"))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.android_goto(&path, line, cx)
                        })),
                );
            }
        }
        view.child(
            th::text(div(), t.text.sm)
                .child(format!("Consola Compose (últimos 64 KiB)\n{}", d.output)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{bounded, diagnostic_location, Arc, AtomicBool, Ordering, Previews, OUTPUT_LIMIT};
    #[test]
    fn dropping_generation_cancels_and_old_workers_do_not_match() {
        let stop = Arc::new(AtomicBool::new(false));
        let other = Arc::new(AtomicBool::new(false));
        let mut previews = Previews::default();
        previews.stop = Some(stop.clone());
        assert!(previews.busy());
        assert!(previews.matches(&stop));
        assert!(!previews.matches(&other));
        previews.invalidate();
        assert!(stop.load(Ordering::Acquire));
        assert!(!previews.busy());
        assert!(!previews.matches(&stop));
    }
    #[test]
    fn diagnostics_keep_windows_and_unix_source_positions() {
        assert_eq!(
            diagnostic_location("C:/app/src/Main.kt:12: No compatible"),
            Some(("C:/app/src/Main.kt".into(), 12))
        );
        assert_eq!(
            diagnostic_location("/app/src/Main.kt:7: Parámetros"),
            Some(("/app/src/Main.kt".into(), 7))
        );
        assert!(diagnostic_location("Error: no hay actividad").is_none());
    }
    #[test]
    fn console_is_bounded_without_splitting_utf8() {
        let text = "é".repeat(OUTPUT_LIMIT);
        let output = bounded(&text);
        assert!(output.len() <= OUTPUT_LIMIT);
        assert!(text.ends_with(&output));
    }
}
