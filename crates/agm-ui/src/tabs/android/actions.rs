//! Story 190. Un clic crea un plan para la generación visible. Solo confirmar
//! ese mismo plan reserva la operación y la entrega al motor.
use super::*;
use agm_mobile::gradle::Task as GradleTask;

pub(super) enum Action {
    Start(String),
    Manage(agm_mobile::avd::Action),
    Gradle(GradleTask),
    Deploy(agm_mobile::deploy::Action, String, agm_mobile::apk::Apk),
}

impl Action {
    fn emulator(&self) -> bool {
        matches!(self, Self::Start(_) | Self::Manage(_))
    }

    fn category(&self) -> usize {
        match self {
            Self::Start(_) => 0,
            Self::Manage(_) => 3,
            Self::Gradle(_) => 1,
            Self::Deploy(..) => 2,
        }
    }

    fn title(&self) -> String {
        match self {
            Self::Deploy(action, ..) => super::deploy::label(*action).into(),
            Self::Start(name) => format!("Emulador · {name}"),
            Self::Manage(action) => super::avd::title(action),
            Self::Gradle(GradleTask::AssembleDebug) => "Compilar debug".into(),
            Self::Gradle(GradleTask::TestDebugUnitTest) => "Pruebas unitarias".into(),
        }
    }
}

pub(super) struct Plan {
    pub(super) project: Arc<Project>,
    pub(super) action: Action,
    pub(super) stop: AtomicBool,
}

impl Plan {
    fn execute(&self, mut progress: impl FnMut(String)) -> Result<String, String> {
        let root = &self.project.root;
        match &self.action {
            Action::Manage(action) => agm_mobile::avd::run(root, action),
            Action::Start(name) => {
                // La solicitud y la espera pueden llegar dentro del mismo fotograma.
                let mut previous = String::new();
                agm_mobile::emulator::start_avd(root, name, |message| {
                    progress(format!("{previous}{message}"));
                    previous = format!("{message}\n");
                })
            }
            Action::Gradle(task) => gradle::run_cancellable(root, *task, &self.stop, progress),
            Action::Deploy(action, serial, apk) => {
                action.run(root, serial, apk, &self.stop, progress)
            }
        }
    }
}

enum Status {
    Running(String),
    Finished(Result<String, String>),
}

pub(super) struct Job {
    pub(super) plan: Arc<Plan>,
    status: Status,
    scroll: ScrollHandle,
}

impl Android {
    pub(in crate::tabs) fn retain_jobs(&mut self, tabs: &[Tab]) {
        self.jobs.retain(|job| {
            matches!(job.status, Status::Running(_))
                || tabs.iter().any(|t| t.session == job.plan.project.session)
        });
    }

    pub(super) fn busy(&self, project: &Project, emulator: bool) -> bool {
        self.panel
            .as_ref()
            .is_some_and(|p| !emulator && p.project.as_deref() == Some(project) && p.compose.busy())
            || self.jobs.iter().any(|job| {
                matches!(job.status, Status::Running(_))
                    && job.plan.action.emulator() == emulator
                    && (emulator || *job.plan.project == *project)
            })
    }

    fn valid(&self, plan: &Plan) -> bool {
        let Some(panel) = &self.panel else {
            return false;
        };
        panel
            .project
            .as_ref()
            .is_some_and(|p| Arc::ptr_eq(p, &plan.project))
            && !self.busy(&plan.project, plan.action.emulator())
            && match &plan.action {
                Action::Deploy(_, serial, apk) => super::deploy::valid(panel, serial, apk),
                Action::Manage(action) => super::avd::valid(panel, action),
                Action::Gradle(_) => true,
                Action::Start(name) => matches!(&panel.result, Some(Ok(report))
                    if report.avds.as_ref().is_ok_and(|avds| avds.contains(name))),
            }
    }

    pub(super) fn propose(&mut self, plan: Arc<Plan>, gate: &InputGate) {
        if !gate.blocked() && self.valid(&plan) {
            if let Some(panel) = &mut self.panel {
                panel.scroll.set_offset(Default::default());
                panel.confirmation = Some((plan, gate.block()));
            }
        }
    }

    pub(in crate::tabs) fn cancel(&mut self) -> bool {
        self.panel
            .as_mut()
            .and_then(|p| p.confirmation.take())
            .is_some()
    }

    pub(super) fn confirm(&mut self, plan: &Arc<Plan>) -> bool {
        let Some((shown, guard)) = self.panel.as_mut().and_then(|p| p.confirmation.take()) else {
            return false;
        };
        drop(guard);
        if !Arc::ptr_eq(&shown, plan) || !self.valid(plan) {
            return false;
        }
        // Mantener el último resultado de cada tipo, por sesión y raíz completa.
        self.jobs.retain(|job| {
            job.plan.project != plan.project || job.plan.action.category() != plan.action.category()
        });
        self.jobs.insert(
            0,
            Job {
                plan: plan.clone(),
                status: Status::Running("Solicitud recibida. Comprobando requisitos…".into()),
                scroll: ScrollHandle::new(),
            },
        );
        true
    }

    fn update_job(&mut self, plan: &Arc<Plan>, status: Status) {
        if let Some(job) = self.jobs.iter_mut().find(|j| Arc::ptr_eq(&j.plan, plan)) {
            job.status = status;
            job.scroll.scroll_to_bottom();
        }
    }
}

impl WorkspaceView {
    pub(in crate::tabs) fn android_key(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        let Some((plan, _)) = self
            .android
            .panel
            .as_ref()
            .and_then(|p| p.confirmation.as_ref())
        else {
            return false;
        };
        let m = key.modifiers;
        if key.key == "enter" && m.control && !(m.shift || m.alt || m.platform) {
            self.confirm_android(plan.clone(), cx);
            return true;
        }
        let navigate = m.control
            && !m.alt
            && !m.platform
            && matches!(
                (key.key.as_str(), m.shift),
                ("tab", _)
                    | ("pageup" | "pagedown", false)
                    | ("k" | "w", true)
                    | ("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9", false)
            );
        if navigate || key.key == "escape" {
            self.android.cancel();
            cx.notify();
        }
        !navigate
    }

    fn confirm_android(&mut self, plan: Arc<Plan>, cx: &mut Context<Self>) {
        self.check_android_project(cx);
        cx.notify();
        if !self.android.confirm(&plan) {
            return;
        }
        cx.spawn(async move |this, cx| {
            // Cada aviso es una instantánea completa. Con la UI ocupada, limitar
            // la cola sin bloquear al lector de stdout/stderr. El final viaja aparte.
            let (mut tx, mut rx) = futures::channel::mpsc::channel(3);
            let source = plan.clone();
            let work = cx.background_executor().spawn(async move {
                agm_core::diag::catch_task(|| {
                    source.execute(|message| {
                        let _ = tx.try_send(message);
                    })
                })
                .and_then(|result| result)
            });
            let publish = |status, cx: &mut AsyncApp| {
                let _ = this.update(cx, |this, cx| {
                    this.android.update_job(&plan, status);
                    this.android.retain_jobs(&this.ws.tabs);
                    if this.android.panel.as_ref().and_then(|p| p.project.as_ref())
                        == Some(&plan.project)
                    {
                        cx.notify();
                    }
                });
            };
            while let Some(message) = rx.next().await {
                publish(Status::Running(message), cx);
            }
            let result = work.await;
            publish(Status::Finished(result), cx);
            let _ = this.update(cx, |this, cx| {
                this.check_android_project(cx);
                if this
                    .android
                    .panel
                    .as_ref()
                    .and_then(|p| p.project.as_ref())
                    .is_some_and(|p| Arc::ptr_eq(p, &plan.project))
                {
                    if let Some(panel) = this.android.panel.as_mut() {
                        panel.result = None;
                    }
                    this.run_android(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn android_confirmation(&self, plan: &Arc<Plan>, cx: &mut Context<Self>) -> Div {
        let t = cx.theme();
        let root = &plan.project.root;
        let description = match &plan.action {
            Action::Manage(action) => super::avd::description(action),
            Action::Start(name) => format!("Se iniciará «{name}» en una ventana de Windows. Si ya está abierto, se comprobará sin iniciarlo de nuevo."),
            Action::Deploy(_, serial, apk) => format!("Dispositivo · {serial}\nAPK · {} · {} · {}\nPaquete · {}\nLa acción usará exactamente esta selección.", apk.module, apk.variant, apk.relative, apk.package),
            Action::Gradle(task) => format!("{}\nEl wrapper y los scripts de Gradle ejecutarán código del proyecto. Confirma solo si confías en esta carpeta.", task.command(root)),
        };
        let plan = plan.clone();
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(t.space.s2))
            .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, _, cx| {
                this.android.cancel();
                cx.notify();
            }))
            .child(th::text(div(), t.text.md).child(plan.action.title()))
            .child(format!("{} · {}", environment(root), root.path()))
            .child(
                div()
                    .text_color(th::color(t.status.warn.fg))
                    .child(description),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(t.space.s2))
                    .child(
                        th::control_button("android-cancel", t)
                            .px(px(t.space.s3))
                            .child("Cancelar · Esc")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.android.cancel();
                                cx.notify();
                            })),
                    )
                    .child(
                        th::control_button("android-confirm", t)
                            .px(px(t.space.s3))
                            .child("Confirmar · Ctrl+Enter")
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.confirm_android(plan.clone(), cx);
                            })),
                    ),
            )
    }

    pub(super) fn android_actions(&self, project: &Arc<Project>, cx: &mut Context<Self>) -> Div {
        let t = cx.theme();
        let mut buttons = div().flex().flex_wrap().items_center().gap(px(t.space.s2));
        for (id, task) in [
            ("android-build", GradleTask::AssembleDebug),
            ("android-test", GradleTask::TestDebugUnitTest),
        ] {
            let action = Action::Gradle(task);
            let title = action.title();
            buttons = buttons.child(action_button(
                id,
                title,
                project,
                action,
                !self.android.busy(project, false),
                cx,
            ));
        }
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(t.space.s2))
            .child(format!("Carpeta de compilación · {}", project.root.path()))
            .child(buttons)
            .children(
                self.android
                    .jobs
                    .iter()
                    .filter(|j| j.plan.project == *project)
                    .map(|job| {
                        let (label, text, color) = match &job.status {
                            Status::Running(s) => ("En curso", s, t.status.working.fg),
                            Status::Finished(Ok(s)) => ("Finalizado", s, t.status.ok.fg),
                            Status::Finished(Err(s)) => ("Error", s, t.status.error.fg),
                        };
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(t.space.s1))
                            .p(px(t.space.s2))
                            .bg(th::color(t.bg.surface))
                            .child(
                                div()
                                    .text_color(th::color(color))
                                    .child(format!("{} · {label}", job.plan.action.title()))
                                    .when(
                                        matches!(job.status, Status::Running(_))
                                            && matches!(
                                                job.plan.action,
                                                Action::Deploy(..) | Action::Gradle(_)
                                            ),
                                        |d| {
                                            let plan = job.plan.clone();
                                            d.child(
                                                th::control_button("android-stop", t)
                                                    .px(px(t.space.s3))
                                                    .child("Detener")
                                                    .on_click(cx.listener(
                                                        move |_, _: &ClickEvent, _, cx| {
                                                            plan.stop
                                                                .store(true, Ordering::Release);
                                                            cx.notify();
                                                        },
                                                    )),
                                            )
                                        },
                                    ),
                            )
                            .child(
                                th::text(div(), t.text.sm)
                                    .id(("android-log", job.plan.action.category()))
                                    .max_h(px(t.text.sm.line * 7.0))
                                    .overflow_y_scroll()
                                    .track_scroll(&job.scroll)
                                    .child(text.clone()),
                            )
                    }),
            )
    }

    pub(super) fn avd_list(
        &self,
        report: &Report,
        project: &Arc<Project>,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = cx.theme();
        let names = match &report.avds {
            Ok(names) if !names.is_empty() => names,
            other => {
                return list_view(
                    other,
                    "No hay perfiles configurados en Windows.",
                    Clone::clone,
                    t,
                )
            }
        };
        let available = !self.android.busy(project, true);
        let project = project.clone();
        let height = t.heights.hit_min + t.space.s2;
        let count = names.len();
        let names = names.clone();
        let rows = uniform_list(
            "android-avds",
            count,
            cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let name = names[i].clone();
                        div()
                            .h(px(height))
                            .flex()
                            .items_center()
                            .gap(px(t.space.s2))
                            .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                            .child(action_button(
                                ("android-start", i),
                                "Iniciar…".into(),
                                &project,
                                Action::Start(name),
                                available,
                                cx,
                            ))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .h(px(height * count.min(5) as f32))
        .w_full();
        div()
            .when(!available, |d| d.child("Hay un arranque en curso."))
            .child(rows)
    }
}

pub(super) fn action_button(
    id: impl Into<ElementId>,
    label: String,
    project: &Arc<Project>,
    action: Action,
    enabled: bool,
    cx: &Context<WorkspaceView>,
) -> Stateful<Div> {
    let t = cx.theme();
    let plan = Arc::new(Plan {
        project: project.clone(),
        action,
        stop: AtomicBool::new(false),
    });
    th::control_button_if(id, t, enabled)
        .px(px(t.space.s3))
        .child(label)
        .when(enabled, |b| {
            b.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.check_android_project(cx);
                this.android.propose(plan.clone(), &this.gate);
                cx.notify();
            }))
        })
}

#[cfg(test)]
mod tests {
    use super::{
        Action, Android, Arc, AtomicBool, GradleTask, InputGate, Plan, Project, Report, Root,
        Status,
    };

    fn open(ui: &mut Android, session: &str, action: Action) -> Arc<Plan> {
        ui.open(Some(Project {
            session: session.into(),
            root: Root::Wsl {
                distro: "Ubuntu".into(),
                path: "/proyecto && otro".into(),
            },
        }));
        let project = ui.take_request().unwrap();
        ui.finish(
            &project,
            Ok(Report {
                checks: vec![],
                apks: Ok(vec![]),
                inventory: Ok(agm_mobile::avd::Inventory {
                    images: vec!["system-images;android-35;google_apis;x86_64".into()],
                    profiles: vec!["Pixel".into(), "Tablet".into()],
                    running: vec![],
                }),
                avds: Ok(vec!["Pixel".into(), "Tablet".into()]),
                devices: Err("Sin ADB".into()),
            }),
        );
        Arc::new(Plan {
            project,
            action,
            stop: AtomicBool::new(false),
        })
    }

    #[test]
    fn cancelar_cerrar_cambiar_o_actualizar_anula_el_plan_y_libera_el_teclado() {
        let gate = InputGate::new();
        for case in 0..4 {
            let mut ui = Android::default();
            let plan = open(&mut ui, "a", Action::Gradle(GradleTask::AssembleDebug));
            ui.propose(plan.clone(), &gate);
            assert!(gate.blocked());
            match case {
                0 => {
                    assert!(ui.cancel());
                }
                1 => ui.panel = None,
                2 => ui.retain_project(Some(&Project {
                    session: "b".into(),
                    root: plan.project.root.clone(),
                })),
                _ => ui.open(Some((*plan.project).clone())),
            }
            assert!(!gate.blocked());
            assert!(!ui.confirm(&plan));
            assert!(ui.jobs.is_empty());
        }
    }

    #[test]
    fn solo_se_confirma_el_avd_mostrado_y_presente_en_esa_generacion() {
        let gate = InputGate::new();
        let mut ui = Android::default();
        let old = open(&mut ui, "a", Action::Start("Tablet".into()));
        let plan = open(&mut ui, "a", Action::Start("Tablet".into()));
        ui.propose(old, &gate);
        assert!(!gate.blocked());
        ui.propose(plan.clone(), &gate);
        assert!(gate.blocked());
        let result = ui
            .panel
            .as_mut()
            .unwrap()
            .result
            .as_mut()
            .unwrap()
            .as_mut()
            .unwrap();
        result.avds = Ok(vec!["Pixel".into()]);
        assert!(!ui.confirm(&plan));
        assert!(!gate.blocked());
        assert!(ui.jobs.is_empty());
    }

    #[test]
    fn un_solo_arranque_entre_proyectos_hasta_que_se_pueda_reintentar() {
        let gate = InputGate::new();
        let mut ui = Android::default();
        let first = open(&mut ui, "a", Action::Start("Pixel".into()));
        ui.propose(first.clone(), &gate);
        assert!(ui.confirm(&first));
        assert!(!ui.confirm(&first));
        assert!(!gate.blocked());
        ui.panel = None;
        let other = open(&mut ui, "b", Action::Start("Tablet".into()));
        ui.propose(other.clone(), &gate);
        assert!(!ui.confirm(&other));
        ui.update_job(&first, Status::Finished(Err("Tiempo agotado".into())));
        ui.propose(other.clone(), &gate);
        assert!(ui.confirm(&other));
    }

    #[test]
    fn gestion_y_arranque_comparten_ocupacion_y_revalidan_el_inventario() {
        let gate = InputGate::new();
        let mut ui = Android::default();
        let create = open(
            &mut ui,
            "a",
            Action::Manage(agm_mobile::avd::Action::Create {
                image: "system-images;android-35;google_apis;x86_64".into(),
                name: "AGCIA_test".into(),
                preset: 0,
            }),
        );
        ui.propose(create.clone(), &gate);
        assert!(gate.blocked());
        ui.panel
            .as_mut()
            .unwrap()
            .result
            .as_mut()
            .unwrap()
            .as_mut()
            .unwrap()
            .inventory
            .as_mut()
            .unwrap()
            .profiles
            .push("AGCIA_test".into());
        assert!(!ui.confirm(&create));
        ui.panel
            .as_mut()
            .unwrap()
            .result
            .as_mut()
            .unwrap()
            .as_mut()
            .unwrap()
            .inventory
            .as_mut()
            .unwrap()
            .profiles
            .pop();
        ui.propose(create.clone(), &gate);
        assert!(ui.confirm(&create));
        let start = open(&mut ui, "b", Action::Start("Pixel".into()));
        ui.propose(start.clone(), &gate);
        assert!(!ui.confirm(&start));
        ui.update_job(&create, Status::Finished(Ok("Creado".into())));
        ui.propose(start.clone(), &gate);
        assert!(ui.confirm(&start));
    }

    #[test]
    fn gradle_sin_adb_separa_resultados_por_proyecto_y_los_conserva_al_reabrir() {
        let gate = InputGate::new();
        let mut ui = Android::default();
        let build = open(&mut ui, "a", Action::Gradle(GradleTask::AssembleDebug));
        ui.propose(build.clone(), &gate);
        assert!(ui.confirm(&build));
        assert!(!gate.blocked());
        ui.panel = None;
        let test = open(&mut ui, "b", Action::Gradle(GradleTask::TestDebugUnitTest));
        ui.propose(test.clone(), &gate);
        assert!(ui.confirm(&test));
        ui.update_job(
            &build,
            Status::Finished(Err("stderr del proyecto a".into())),
        );
        ui.update_job(&test, Status::Finished(Ok("stdout del proyecto b".into())));
        let reopened = open(&mut ui, "a", Action::Gradle(GradleTask::AssembleDebug));
        let job = ui
            .jobs
            .iter()
            .find(|job| job.plan.project == reopened.project)
            .unwrap();
        assert!(matches!(&job.status, Status::Finished(Err(e)) if e == "stderr del proyecto a"));
        assert_eq!(ui.jobs.len(), 2);
    }
}
