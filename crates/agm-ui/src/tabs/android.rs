//! Story 189. El panel ocupa la parte inferior del área de trabajo y deja el
//! foco donde lo devolvió la paleta. El motor solo corre tras una orden expresa.
use super::*;
use crate::scrollbar::{scrollbar, ScrollbarState};
use agm_mobile::{gradle, Report};
use agm_theme::Theme;
use std::cell::OnceCell;
use std::sync::atomic::{AtomicBool, Ordering};

mod avd;
mod compose;
mod debug;
mod deploy;
mod mirror;

mod actions;
use actions::{Job, Plan};

#[derive(Clone, PartialEq, Eq)]
struct Project {
    session: String,
    root: Root,
}

#[derive(Copy, Clone, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Run,
    Devices,
    Compose,
    Debug,
    Environment,
}

struct Panel {
    page: Page,
    /// También es la generación. Incluso al reabrir la misma sesión se crea otro Arc.
    project: Option<Arc<Project>>,
    result: Option<Result<Report, String>>,
    scroll: ScrollHandle,
    bar: OnceCell<ScrollbarState>,
    confirmation: Option<(Arc<Plan>, ModalGuard)>,
    avd: avd::Settings,
    compose: compose::Previews,
    debug: debug::Debugger,
    mirror: mirror::Mirror,
    serial: Option<String>,
    apk: Option<agm_mobile::apk::Apk>,
}

#[derive(Default)]
pub(super) struct Android {
    panel: Option<Panel>,
    /// Sigue ocupado si el usuario cierra el panel antes de que el motor termine.
    running: bool,
    /// El panel es efímero. Los procesos y sus resultados pertenecen al proyecto.
    jobs: Vec<Job>,
}

impl Android {
    fn open(&mut self, project: Option<Project>) {
        if self
            .panel
            .as_ref()
            .is_some_and(|p| p.project.as_deref() == project.as_ref() && p.result.is_none())
        {
            return;
        }
        let selection = self
            .panel
            .as_ref()
            .filter(|p| p.project.as_deref() == project.as_ref())
            .map(|p| (p.serial.clone(), p.apk.clone()));
        let page = self
            .panel
            .as_ref()
            .filter(|p| p.project.as_deref() == project.as_ref())
            .map(|p| p.page)
            .unwrap_or_default();
        self.stop_deploy();
        self.panel = Some(Panel {
            page,
            project: project.map(Arc::new),
            result: None,
            scroll: ScrollHandle::new(),
            bar: OnceCell::new(),
            confirmation: None,
            avd: Default::default(),
            compose: Default::default(),
            debug: Default::default(),
            mirror: Default::default(),
            serial: selection.as_ref().and_then(|s| s.0.clone()),
            apk: selection.and_then(|s| s.1),
        });
    }

    fn retain_project(&mut self, visible: Option<&Project>) {
        if self
            .panel
            .as_ref()
            .is_some_and(|p| p.project.as_deref() != visible)
        {
            self.stop_deploy();
            self.panel = None;
        }
    }

    /// Un trabajo en vuelo y, como máximo, el último que siga visible al terminar.
    fn take_request(&mut self) -> Option<Arc<Project>> {
        let panel = self.panel.as_ref()?;
        if self.running || panel.result.is_some() {
            return None;
        }
        let request = panel.project.clone()?;
        self.running = true;
        Some(request)
    }

    fn finish(&mut self, request: &Arc<Project>, result: Result<Report, String>) {
        self.running = false;
        if let Some(panel) = self.panel.as_mut().filter(|p| {
            p.project
                .as_ref()
                .is_some_and(|project| Arc::ptr_eq(project, request))
        }) {
            if let Ok(report) = &result {
                deploy::reconcile(panel, report);
            }
            panel.result = Some(result);
        }
    }
}

impl WorkspaceView {
    fn android_source(&self, cx: &App) -> Result<agm_mobile::source::Location, String> {
        let project = self.android_project().ok_or("Selecciona un proyecto")?;
        let v = self
            .viewers
            .get(&project.session)
            .ok_or("Abre un archivo .java o .kt en el editor")?
            .read(cx);
        if !v.shows(&project.root, v.path()) {
            return Err("El archivo pertenece a otro entorno".into());
        }
        v.android_location()
    }

    fn android_goto(&mut self, path: &str, line: u32, cx: &mut Context<Self>) {
        let Some(p) = self.android_project() else {
            return;
        };
        if self
            .android
            .panel
            .as_ref()
            .and_then(|x| x.project.as_deref())
            != Some(&p)
        {
            return;
        }
        self.open_file(path.to_string(), cx);
        if let Some(view) = self.viewers.get(&p.session) {
            view.update(cx, |v, cx| {
                if v.shows(&p.root, path) {
                    v.goto(line, 1, cx)
                }
            });
        }
    }

    fn android_project(&self) -> Option<Project> {
        if self.special() {
            return None;
        }
        Some(Project {
            session: self.ws.tabs.get(self.ws.active)?.session.clone(),
            root: self.active_root()?,
        })
    }

    fn release_screen(&mut self, cx: &mut Context<Self>) {
        if let Some(panel) = self.android.panel.as_mut() {
            panel.mirror.release(cx);
        }
    }

    pub(super) fn check_android_project(&mut self, cx: &mut Context<Self>) {
        if self.android.panel.is_some() {
            if self.overlay_view() || self.opening_shown().is_some() {
                self.release_screen(cx);
                self.android.stop_deploy();
                self.android.panel = None;
            } else {
                let current = self.android_project();
                if self
                    .android
                    .panel
                    .as_ref()
                    .and_then(|p| p.project.as_deref())
                    != current.as_ref()
                {
                    self.release_screen(cx);
                }
                self.android.retain_project(current.as_ref());
                if self.gate.holders() != 1 {
                    self.android.cancel();
                }
            }
        }
    }

    pub(super) fn open_android(&mut self, cx: &mut Context<Self>) {
        self.release_screen(cx);
        self.android.open(self.android_project());
        self.run_android(cx);
        cx.notify();
    }

    pub(super) fn close_android(&mut self, cx: &mut Context<Self>) -> bool {
        self.release_screen(cx);
        self.android.stop_deploy();
        if self.android.panel.take().is_none() {
            return false;
        }
        cx.notify();
        true
    }

    fn run_android(&mut self, cx: &mut Context<Self>) {
        let Some(request) = self.android.take_request() else {
            return;
        };
        let source = request.clone();
        cx.spawn(async move |this, cx| {
            let result =
                cx.background_executor()
                    .spawn(async move {
                        agm_core::diag::catch_task(|| agm_mobile::diagnose(&source.root))
                    })
                    .await;
            let _ = this.update(cx, |this, cx| {
                this.check_android_project(cx);
                this.android.finish(&request, result);
                this.run_android(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_android(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let panel = self.android.panel.as_ref()?;
        let t = cx.theme();
        let c = th::color;
        let ready = panel.result.is_some() && panel.confirmation.is_none();
        let header = div()
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(t.space.s3))
            .px(px(t.space.s4))
            .py(px(t.space.s2))
            .bg(c(t.bg.surface))
            .child(th::text(div(), t.text.md).flex_none().child("Android"))
            .children(
                [
                    (Page::Run, "Ejecutar"),
                    (Page::Devices, "Emuladores"),
                    (Page::Debug, "Depurar"),
                    (Page::Compose, "Compose"),
                    (Page::Environment, "Entorno"),
                ]
                .into_iter()
                .enumerate()
                .map(|(i, (page, label))| {
                    let selected = page == panel.page;
                    th::text(
                        th::control_button_if(("android-page", i), t, ready),
                        t.text.sm,
                    )
                    .px(px(t.space.s3))
                    .child(label)
                    .when(selected, |d| {
                        d.border_b(px(t.borders.marker))
                            .border_color(c(t.status.working.fg))
                    })
                    .when(ready && !selected, |d| {
                        d.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.release_screen(cx);
                            if let Some(p) = this.android.panel.as_mut() {
                                p.avd = Default::default();
                                p.debug = Default::default();
                                p.compose.invalidate();
                                p.page = page;
                                p.scroll.set_offset(Default::default());
                            }
                            cx.notify();
                        }))
                    })
                }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(c(t.fg.secondary))
                    .when_some(panel.project.as_ref(), |d, p| {
                        d.child(format!("{} · {}", environment(&p.root), p.root.path()))
                    }),
            )
            .child(
                th::text(
                    th::control_button_if("android-refresh", t, ready),
                    t.text.sm,
                )
                .px(px(t.space.s3))
                .child("Actualizar")
                .when(ready, |b| {
                    b.on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.check_android_project(cx);
                        if this.android.panel.is_some() {
                            this.open_android(cx);
                        }
                    }))
                }),
            )
            .child(
                th::text(th::control_button("android-close", t), t.text.sm)
                    .px(px(t.space.s3))
                    .child("Cerrar · Esc")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.close_android(cx);
                    })),
            );

        let mut content = div()
            .id("android-report")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&panel.scroll)
            .flex()
            .flex_col()
            .gap(px(t.space.s3))
            .p(px(t.space.s4));
        if let Some((plan, _)) = &panel.confirmation {
            content = content.child(self.android_confirmation(plan, cx));
        } else if let Some(p) = &panel.project {
            if panel.mirror.active() {
                content = content.child(self.mirror_view(cx));
            }
            if !matches!(panel.page, Page::Compose | Page::Debug) {
                content = content.child(self.android_actions(p, cx));
            }
            content = match &panel.result {
                None => content.child(div().text_color(c(t.status.working.fg)).child(
                    "Comprobando el proyecto y los dispositivos… Puedes seguir trabajando.",
                )),
                Some(Err(e)) => content.child(
                    div()
                        .text_color(c(t.status.error.fg))
                        .child(format!("No se pudo completar el diagnóstico. {e}")),
                ),
                Some(Ok(report)) => {
                    let wide = f32::from(window.viewport_size().width)
                        >= t.widths.card_min * 2.0 + t.space.s4 * 3.0;
                    match panel.page {
                        Page::Run => content
                            .child(self.deploy_view(report, p, cx))
                            .when(!panel.mirror.active(), |d| d.child(self.mirror_view(cx))),
                        Page::Devices => content
                            .child(th::text(div(), t.text.md).child("Perfiles virtuales (AVD)"))
                            .child(self.avd_list(report, p, cx))
                            .child(self.avd_view(report, p, cx)),
                        Page::Debug => content.child(self.debug_view(cx)),
                        Page::Compose => content.child(self.compose_view(cx)),
                        Page::Environment => content.child(report_view(
                            report,
                            wide,
                            t,
                            self.avd_list(report, p, cx),
                        )),
                    }
                }
            };
        } else {
            content = content.child("Selecciona una pestaña de proyecto o ve a Archivo → Abrir carpeta… y elige la raíz de Gradle. Después, vuelve a abrir Android.");
        }
        Some(
            th::text(div(), t.text.base)
                .flex_none()
                .when(!panel.mirror.active(), |d| d.h_2_5())
                .when(panel.mirror.active(), |d| d.h_2_3())
                .w_full()
                .flex()
                .flex_col()
                .border_t(px(t.borders.hairline))
                .border_color(c(t.border.default))
                .bg(c(t.bg.base))
                .child(header)
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .child(content)
                        .child(scrollbar(
                            panel.bar.get_or_init(|| ScrollbarState::new(cx)),
                            panel.scroll.clone(),
                            gpui::Axis::Vertical,
                        )),
                ),
        )
    }
}

fn environment(root: &Root) -> String {
    match root {
        Root::Wsl { distro, .. } => format!("WSL · {distro}"),
        Root::Local { .. } => "Windows".into(),
    }
}

fn report_view(report: &Report, wide: bool, t: &Theme, avds: Div) -> Div {
    let c = th::color;
    let section = |title: &'static str| {
        div()
            .flex()
            .flex_col()
            .gap(px(t.space.s2))
            .child(th::text(div(), t.text.md).child(title))
    };
    let checks = section("Entorno y herramientas").children(report.checks.iter().map(|check| {
        let (status, color) = if check.ok {
            ("Correcto", t.status.ok.fg)
        } else {
            ("Revisar", t.status.warn.fg)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(t.space.s1))
            .border_l(px(t.borders.marker))
            .border_color(c(color))
            .pl(px(t.space.s2))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(t.space.s2))
                    .child(check.label.clone())
                    .child(
                        th::text(div(), t.text.sm)
                            .text_color(c(color))
                            .child(status),
                    ),
            )
            .child(
                th::text(div(), t.text.sm)
                    .text_color(c(t.fg.secondary))
                    .child(check.detail.clone()),
            )
    }));
    let targets = div()
        .flex()
        .flex_col()
        .gap(px(t.space.s4))
        .child(section("Perfiles virtuales (AVD)").child(avds))
        .child(section("Dispositivos ADB").child(list_view(
            &report.devices,
            "No hay dispositivos conectados.",
            |device| format!("{} · {}", device.serial, device.state),
            t,
        )));
    let column = |d: Div| {
        d.min_w_0()
            .when(wide, |d| d.flex_1())
            .bg(c(t.bg.surface))
            .rounded(px(t.radii.md))
            .p(px(t.space.s3))
    };
    div()
        .flex_none()
        .flex()
        .gap(px(t.space.s4))
        .when(!wide, |d| d.flex_col())
        .child(column(checks))
        .child(column(targets))
}

fn list_view<T>(
    items: &Result<Vec<T>, String>,
    empty: &'static str,
    label: impl Fn(&T) -> String,
    t: &Theme,
) -> Div {
    let list = div().flex().flex_col().gap(px(t.space.s1));
    match items {
        Err(e) => list
            .text_color(th::color(t.status.error.fg))
            .child(format!("Error de consulta · {e}")),
        Ok(rows) if rows.is_empty() => list.text_color(th::color(t.fg.secondary)).child(empty),
        // Una salida extensa de la herramienta no debe crear miles de elementos.
        Ok(rows) => list.child(rows.iter().map(label).collect::<Vec<_>>().join("\n")),
    }
}

#[cfg(test)]
mod tests {
    use super::{Android, Arc, Project, Report, Root};
    use agm_mobile::Device;

    fn project(session: &str, distro: &str) -> Project {
        Project {
            session: session.into(),
            root: Root::Wsl {
                distro: distro.into(),
                path: "/proyecto".into(),
            },
        }
    }

    fn devices(rows: &[(&str, &str)]) -> Report {
        Report {
            inventory: Err("sin perfiles".into()),
            checks: vec![],
            avds: Err("Emulador ausente".into()),
            apks: Ok(vec![]),
            devices: Ok(rows
                .iter()
                .map(|(serial, state)| Device {
                    serial: (*serial).into(),
                    state: (*state).into(),
                })
                .collect()),
        }
    }

    #[test]
    fn en_reposo_y_sin_carpeta_no_hay_consultas() {
        let mut android = Android::default();
        android.retain_project(Some(&project("uno", "Ubuntu")));
        assert!(android.take_request().is_none());
        android.open(None);
        assert!(android.panel.is_some());
        assert!(android.take_request().is_none());
        android.retain_project(Some(&project("uno", "Ubuntu")));
        assert!(android.panel.is_none());
        assert!(android.take_request().is_none());
    }

    #[test]
    fn cambiar_sesion_raiz_distro_u_ocultar_proyecto_descarta_la_respuesta() {
        let original = project("uno", "Ubuntu");
        let mut moved = original.clone();
        moved.root = Root::Local {
            path: r"C:\proyecto".into(),
        };
        for visible in [
            None,
            Some(project("dos", "Ubuntu")),
            Some(project("uno", "Debian")),
            Some(moved),
        ] {
            let mut android = Android::default();
            android.open(Some(original.clone()));
            let pending = android.take_request().unwrap();
            android.retain_project(visible.as_ref());
            android.retain_project(Some(&original));
            android.finish(&pending, Ok(devices(&[("ignorado", "device")])));
            assert!(android.panel.is_none());
            assert!(android.take_request().is_none());
        }
    }

    #[test]
    fn cerrar_y_reabrir_agrupa_peticiones_y_rechaza_la_generacion_anterior() {
        let mut android = Android::default();
        let target = project("uno", "Ubuntu");
        android.open(Some(target.clone()));
        let first = android.take_request().unwrap();
        android.panel = None;
        for _ in 0..10 {
            android.open(Some(target.clone()));
            assert!(android.take_request().is_none());
        }
        android.finish(&first, Err("resultado obsoleto".into()));
        assert!(android.panel.as_ref().unwrap().result.is_none());
        let last = android.take_request().unwrap();
        assert!(!Arc::ptr_eq(&first, &last));
        android.open(Some(target));
        android.finish(&last, Ok(devices(&[])));
        assert_eq!(
            android.panel.as_ref().unwrap().result,
            Some(Ok(devices(&[])))
        );
    }

    #[test]
    fn actualizar_retira_las_series_previas_inmediatamente_y_no_sondea() {
        let mut android = Android::default();
        let target = project("uno", "Ubuntu");
        android.open(Some(target.clone()));
        let first = android.take_request().unwrap();
        let both = devices(&[("emulator-5554", "offline"), ("telefono", "unauthorized")]);
        android.finish(&first, Ok(both.clone()));
        assert_eq!(android.panel.as_ref().unwrap().result, Some(Ok(both)));
        assert!(android.take_request().is_none());

        android.open(Some(target));
        assert!(android.panel.as_ref().unwrap().result.is_none());
        let refresh = android.take_request().unwrap();
        assert!(!Arc::ptr_eq(&first, &refresh));
        let one = devices(&[("telefono", "device")]);
        android.finish(&refresh, Ok(one.clone()));
        assert_eq!(android.panel.as_ref().unwrap().result, Some(Ok(one)));
        assert!(android.take_request().is_none());
    }
}
