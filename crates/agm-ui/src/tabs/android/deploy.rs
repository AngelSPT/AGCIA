//! Selección y acciones de despliegue. Los planes capturan el destino antes de confirmar.
use super::*;
use agm_mobile::{apk::Apk, deploy::Action};

pub(super) fn label(action: Action) -> &'static str {
    match action {
        Action::Install => "Instalar…",
        Action::InstallOpen => "Instalar y abrir…",
        Action::Open => "Abrir sin instalar…",
        Action::BuildRun => "Compilar y ejecutar…",
        Action::Logcat => "Logcat en vivo…",
        Action::Errors => "Logcat · solo errores…",
    }
}

pub(super) fn reconcile(panel: &mut Panel, report: &Report) {
    let devices = report.devices.as_ref().ok();
    if !panel.serial.as_ref().is_some_and(|s| {
        devices.is_some_and(|rows| rows.iter().any(|d| d.serial == *s && d.state == "device"))
    }) {
        panel.serial = None;
    }
    panel.apk = panel.apk.as_ref().and_then(|previous| {
        report
            .apks
            .as_ref()
            .ok()?
            .iter()
            .find(|apk| {
                apk.module == previous.module
                    && apk.variant == previous.variant
                    && apk.relative == previous.relative
                    && apk.package == previous.package
            })
            .cloned()
    });
}

pub(super) fn valid(panel: &Panel, serial: &str, apk: &Apk) -> bool {
    panel.serial.as_deref() == Some(serial)
        && panel.apk.as_ref() == Some(apk)
        && matches!(&panel.result, Some(Ok(report)) if
            report.devices.as_ref().is_ok_and(|rows| rows.iter().any(|d| d.serial == serial && d.state == "device"))
            && report.apks.as_ref().is_ok_and(|rows| rows.contains(apk)))
}

impl Android {
    pub(super) fn stop_deploy(&self) {
        for job in &self.jobs {
            if matches!(job.plan.action, actions::Action::Deploy(..)) {
                job.plan.stop.store(true, Ordering::Release);
            }
        }
    }
}

impl Drop for Android {
    fn drop(&mut self) {
        for job in &self.jobs {
            job.plan.stop.store(true, Ordering::Release);
        }
    }
}

impl WorkspaceView {
    pub(super) fn deploy_view(
        &self,
        report: &Report,
        project: &Arc<Project>,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = cx.theme();
        let panel = self.android.panel.as_ref().unwrap();
        let available = !self.android.busy(project, false);
        let mut view = div().flex_none().flex().flex_col().gap(px(t.space.s2))
            .bg(th::color(t.bg.surface)).rounded(px(t.radii.md)).p(px(t.space.s3))
            .child(th::text(div(), t.text.md).child("Ejecutar en Android"))
            .child(th::text(div(), t.text.sm).text_color(th::color(t.fg.secondary)).child("Elige el dispositivo y el APK del proyecto. Cada acción pide confirmar el destino."));
        let mut devices = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(t.space.s2))
            .child("Dispositivo");
        match &report.devices {
            Ok(rows) => {
                for (i, device) in rows.iter().enumerate() {
                    let enabled = available && device.state == "device";
                    let serial = device.serial.clone();
                    let generation = project.clone();
                    let selected = panel.serial.as_deref() == Some(&serial);
                    devices = devices.child(
                        th::control_button_if(("android-device", i), t, enabled)
                            .px(px(t.space.s3))
                            .child(format!(
                                "{}{} · {}",
                                if selected { "✓ " } else { "" },
                                serial,
                                device.state
                            ))
                            .when(enabled, |b| {
                                b.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.check_android_project(cx);
                                    if this.android.busy(&generation, false) {
                                        return;
                                    }
                                    if let Some(panel) = this.android.panel.as_mut().filter(|p| {
                                        p.project
                                            .as_ref()
                                            .is_some_and(|p| Arc::ptr_eq(p, &generation))
                                    }) {
                                        if panel.serial.as_ref() != Some(&serial) {
                                            panel.mirror.release(cx);
                                        }
                                        panel.serial = Some(serial.clone());
                                    }
                                    cx.notify();
                                }))
                            }),
                    );
                }
                if rows.is_empty() {
                    devices = devices.child("Conecta un dispositivo o inicia un AVD y actualiza.");
                }
            }
            Err(e) => devices = devices.child(format!("No disponible · {e}")),
        }
        view = view.child(devices);
        let mut apks = div()
            .flex()
            .flex_col()
            .gap(px(t.space.s1))
            .child("APK del proyecto");
        match &report.apks {
            Ok(rows) => {
                for (i, apk) in rows.iter().enumerate() {
                    let selected = panel.apk.as_ref() == Some(apk);
                    let apk = apk.clone();
                    let generation = project.clone();
                    apks = apks.child(
                        th::control_button_if(("android-apk", i), t, available)
                            .px(px(t.space.s3))
                            .child(format!(
                                "{}{} · {} · {}",
                                if selected { "✓ " } else { "" },
                                apk.module,
                                apk.variant,
                                apk.relative
                            ))
                            .when(available, |b| {
                                b.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.check_android_project(cx);
                                    if this.android.busy(&generation, false) {
                                        return;
                                    }
                                    if let Some(panel) = this.android.panel.as_mut().filter(|p| {
                                        p.project
                                            .as_ref()
                                            .is_some_and(|p| Arc::ptr_eq(p, &generation))
                                    }) {
                                        panel.apk = Some(apk.clone());
                                    }
                                    cx.notify();
                                }))
                            }),
                    );
                }
                if rows.is_empty() {
                    apks = apks.child("Aún no hay APK. Usa «Compilar debug» para generar uno; la lista se actualizará al terminar.");
                }
            }
            Err(e) => apks = apks.child(format!("No se pudieron consultar los APK · {e}")),
        }
        view = view.child(apks);
        let mut buttons = div().flex().flex_wrap().gap(px(t.space.s2));
        if let (Some(serial), Some(apk)) = (&panel.serial, &panel.apk) {
            for (i, action) in [
                Action::Install,
                Action::InstallOpen,
                Action::Open,
                Action::BuildRun,
                Action::Logcat,
                Action::Errors,
            ]
            .into_iter()
            .enumerate()
            {
                buttons = buttons.child(actions::action_button(
                    ("android-deploy", i),
                    label(action).into(),
                    project,
                    actions::Action::Deploy(action, serial.clone(), apk.clone()),
                    available && valid(panel, serial, apk),
                    cx,
                ));
            }
        } else {
            buttons = buttons.child(
                "Selecciona un dispositivo autorizado y un APK para habilitar las acciones.",
            );
        }
        view.child(buttons)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        actions, reconcile, valid, Action, Android, Apk, Arc, AtomicBool, InputGate, Ordering,
        Plan, Project, Report, Root,
    };
    use agm_mobile::Device;

    fn setup() -> (Android, Arc<Project>, Report, Apk) {
        let mut ui = Android::default();
        ui.open(Some(Project {
            session: "app".into(),
            root: Root::Local {
                path: "C:\\app".into(),
            },
        }));
        let project = ui.take_request().unwrap();
        let path = std::env::temp_dir().join(format!(
            "agm-ui-apk-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let output = path.join("app/build/outputs/apk/debug");
        std::fs::create_dir_all(&output).unwrap();
        std::fs::write(
            path.join("settings.gradle.kts"),
            b"rootProject.name = \"test\"",
        )
        .unwrap();
        std::fs::write(output.join("app-debug.apk"), b"apk").unwrap();
        std::fs::write(output.join("output-metadata.json"), r#"{"artifactType":{"type":"APK"},"variantName":"debug","applicationId":"test.app","elements":[{"type":"SINGLE","filters":[],"outputFile":"app-debug.apk"}]}"#).unwrap();
        let apk = agm_mobile::apk::discover(&Root::Local {
            path: path.to_string_lossy().into_owned(),
        })
        .unwrap()
        .remove(0);
        std::fs::remove_dir_all(path).unwrap();
        let report = Report {
            inventory: Err("sin perfiles".into()),
            checks: vec![],
            avds: Ok(vec![]),
            devices: Ok(vec![Device {
                serial: "phone".into(),
                state: "device".into(),
            }]),
            apks: Ok(vec![apk.clone()]),
        };
        ui.finish(&project, Ok(report.clone()));
        (ui, project, report, apk)
    }

    #[test]
    fn requiere_seleccion_explicita_y_la_conserva_si_sigue_vigente() {
        let (mut ui, project, report, apk) = setup();
        let panel = ui.panel.as_mut().unwrap();
        assert!(panel.serial.is_none());
        assert!(panel.apk.is_none());
        panel.serial = Some("phone".into());
        panel.apk = Some(apk.clone());
        assert!(valid(panel, "phone", &apk));
        ui.open(Some((*project).clone()));
        let refresh = ui.take_request().unwrap();
        ui.finish(&refresh, Ok(report));
        assert!(valid(ui.panel.as_ref().unwrap(), "phone", &apk));
    }

    #[test]
    fn refrescar_retira_destino_no_autorizado_y_apk_desaparecida() {
        let (mut ui, _, mut report, apk) = setup();
        let panel = ui.panel.as_mut().unwrap();
        panel.serial = Some("phone".into());
        panel.apk = Some(apk.clone());
        report.devices.as_mut().unwrap()[0].state = "unauthorized".into();
        report.apks = Ok(vec![]);
        reconcile(panel, &report);
        assert!(panel.serial.is_none());
        assert!(panel.apk.is_none());
        assert!(!valid(panel, "phone", &apk));
    }

    #[test]
    fn confirmar_revalida_seleccion_y_cerrar_cancela_trabajo() {
        let (mut ui, project, _, apk) = setup();
        let panel = ui.panel.as_mut().unwrap();
        panel.serial = Some("phone".into());
        panel.apk = Some(apk.clone());
        let plan = Arc::new(Plan {
            project,
            action: actions::Action::Deploy(Action::BuildRun, "phone".into(), apk),
            stop: AtomicBool::new(false),
        });
        let gate = InputGate::new();
        ui.propose(plan.clone(), &gate);
        assert!(gate.blocked());
        ui.panel.as_mut().unwrap().serial = Some("other".into());
        assert!(!ui.confirm(&plan));
        assert!(!gate.blocked());
        ui.panel.as_mut().unwrap().serial = Some("phone".into());
        ui.propose(plan.clone(), &gate);
        assert!(ui.confirm(&plan));
        ui.retain_project(None);
        assert!(plan.stop.load(Ordering::Acquire));
        assert!(ui.panel.is_none());
    }
}
