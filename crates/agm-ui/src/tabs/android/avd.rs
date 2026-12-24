//! Gestión explícita de perfiles. Cada mutación conserva la generación del diagnóstico.
use super::*;
use agm_mobile::avd::{Action, Inventory, PRESETS};

#[derive(Default)]
pub(super) struct Settings {
    image: Option<String>,
    name: String,
    editing: bool,
    preset: usize,
}

fn generated_name(image: &str, profiles: &[String]) -> String {
    let suffix: String = image
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let base = format!("AGCIA_{}", suffix.chars().take(48).collect::<String>());
    (1..)
        .map(|n| format!("{base}_{n}"))
        .find(|n| !profiles.contains(n))
        .unwrap()
}

fn name_valid(name: &str) -> bool {
    name.starts_with("AGCIA_")
        && name.len() <= 64
        && name.len() > 6
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub(super) fn title(action: &Action) -> String {
    match action {
        Action::Create { name, .. } => format!("Crear perfil · {name}"),
        Action::Configure { name, .. } => format!("Aplicar configuración · {name}"),
        Action::Archive { name } => format!("Archivar perfil · {name}"),
        Action::Stop { name, .. } => format!("Detener emulador · {name}"),
        Action::Restart { name, .. } => format!("Reiniciar emulador · {name}"),
    }
}

pub(super) fn description(action: &Action) -> String {
    match action {
        Action::Create { image, name, preset } => format!("Nombre · {name}\nImagen instalada · {image}\nConfiguración · {}\nSe creará un perfil nuevo en Windows.", PRESETS.get(*preset).unwrap_or(&"No válida")),
        Action::Configure { preset, .. } => format!("Configuración · {}\nSe ajustarán RAM, CPU, resolución y orientación del perfil apagado. Se conservarán los demás ajustes.", PRESETS.get(*preset).unwrap_or(&"No válida")),
        Action::Archive { .. } => "Se archivará el perfil apagado sin borrar sus archivos. Dejará de aparecer entre los perfiles disponibles.".into(),
        Action::Stop { serial, .. } => format!("Destino · {serial}\nSe cerrará este emulador. Guarda antes el trabajo de las aplicaciones abiertas."),
        Action::Restart { serial, .. } => format!("Destino · {serial}\nSe cerrará y volverá a iniciar este mismo perfil."),
    }
}

fn valid_inventory(inventory: &Inventory, action: &Action) -> bool {
    match action {
        Action::Create {
            image,
            name,
            preset,
        } => {
            name_valid(name)
                && !inventory.profiles.contains(name)
                && inventory.images.contains(image)
                && *preset < PRESETS.len()
        }
        Action::Configure { name, preset } => {
            inventory.profiles.contains(name)
                && name_valid(name)
                && *preset < PRESETS.len()
                && !inventory.running.iter().any(|(n, _)| n == name)
        }
        Action::Archive { name } => {
            inventory.profiles.contains(name)
                && name_valid(name)
                && !inventory.running.iter().any(|(n, _)| n == name)
        }
        Action::Stop { name, serial } | Action::Restart { name, serial } => {
            inventory.profiles.contains(name)
                && name_valid(name)
                && inventory
                    .running
                    .iter()
                    .any(|(n, s)| n == name && s == serial)
        }
    }
}

pub(super) fn valid(panel: &Panel, action: &Action) -> bool {
    matches!(&panel.result, Some(Ok(report)) if report.inventory.as_ref().is_ok_and(|inventory| valid_inventory(inventory, action)))
}

impl WorkspaceView {
    pub(in crate::tabs) fn avd_key(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        let Some(panel) = self
            .android
            .panel
            .as_mut()
            .filter(|p| p.avd.editing && p.confirmation.is_none())
        else {
            return false;
        };
        match key.key.as_str() {
            "escape" | "enter" => panel.avd.editing = false,
            "backspace" => {
                panel.avd.name.pop();
            }
            _ if !(key.modifiers.control || key.modifiers.alt || key.modifiers.platform) => {
                if let Some(text) = &key.key_char {
                    for c in text
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                    {
                        if panel.avd.name.len() < 64 {
                            panel.avd.name.push(c);
                        }
                    }
                }
            }
            _ => {}
        }
        cx.notify();
        true
    }

    pub(super) fn avd_view(
        &self,
        report: &Report,
        project: &Arc<Project>,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = cx.theme();
        let mut view = div()
            .flex()
            .flex_col()
            .gap(px(t.space.s2))
            .child(th::text(div(), t.text.md).child("Gestionar emuladores"));
        let inventory = match &report.inventory {
            Ok(inventory) => inventory,
            Err(error) => return view.child(format!("Gestión no disponible · {error}")),
        };
        let settings = &self.android.panel.as_ref().unwrap().avd;
        let available = !self.android.busy(project, true);
        let selected = settings
            .image
            .as_ref()
            .filter(|image| inventory.images.contains(image));
        let mut images = div()
            .flex()
            .flex_wrap()
            .gap(px(t.space.s2))
            .child("Imagen de sistema instalada");
        for (i, image) in inventory.images.iter().enumerate() {
            let chosen = selected == Some(image);
            let image = image.clone();
            let generation = project.clone();
            images = images.child(
                th::control_button_if(("avd-image", i), t, available)
                    .px(px(t.space.s2))
                    .child(format!("{}{image}", if chosen { "✓ " } else { "" }))
                    .when(available, |b| {
                        b.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.check_android_project(cx);
                            if let Some(panel) = this.android.panel.as_mut().filter(|p| {
                                p.project
                                    .as_ref()
                                    .is_some_and(|p| Arc::ptr_eq(p, &generation))
                            }) {
                                panel.avd.image = Some(image.clone());
                                panel.avd.editing = false;
                            }
                            cx.notify();
                        }))
                    }),
            );
        }
        if inventory.images.is_empty() {
            images = images.child(
                "No hay imágenes instaladas. Instala una imagen desde Android Studio y actualiza.",
            );
        }
        view = view.child(images);
        let proposed_name = if settings.name.is_empty() {
            selected
                .map(|image| generated_name(image, &inventory.profiles))
                .unwrap_or_else(|| "AGCIA_…".into())
        } else {
            settings.name.clone()
        };
        let generation = project.clone();
        view = view.child(
            th::control_button_if("avd-name", t, available)
                .px(px(t.space.s2))
                .child(format!(
                    "Nombre · {proposed_name}{}",
                    if settings.editing {
                        " ▏ · Enter para terminar"
                    } else {
                        " · clic para editar"
                    }
                ))
                .when(available, |b| {
                    b.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.check_android_project(cx);
                        if let Some(panel) = this.android.panel.as_mut().filter(|p| {
                            p.project
                                .as_ref()
                                .is_some_and(|p| Arc::ptr_eq(p, &generation))
                        }) {
                            if panel.avd.name.is_empty() {
                                panel.avd.name = "AGCIA_".into();
                            }
                            panel.avd.editing = true;
                        }
                        cx.notify();
                    }))
                }),
        );
        view = view.child(th::text(div(), t.text.sm).child(
            "Nombre con prefijo AGCIA_, letras, números, _ o -. Vacío: se genera un nombre único.",
        ));
        let mut presets = div()
            .flex()
            .flex_wrap()
            .gap(px(t.space.s2))
            .child("RAM · CPU · pantalla");
        for (i, preset) in PRESETS.iter().enumerate() {
            let generation = project.clone();
            presets = presets.child(
                th::control_button_if(("avd-preset", i), t, available)
                    .px(px(t.space.s2))
                    .child(format!(
                        "{}{preset}",
                        if settings.preset == i { "✓ " } else { "" }
                    ))
                    .when(available, |b| {
                        b.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.check_android_project(cx);
                            if let Some(panel) = this.android.panel.as_mut().filter(|p| {
                                p.project
                                    .as_ref()
                                    .is_some_and(|p| Arc::ptr_eq(p, &generation))
                            }) {
                                panel.avd.preset = i;
                                panel.avd.editing = false;
                            }
                            cx.notify();
                        }))
                    }),
            );
        }
        view = view.child(presets);
        if let Some(image) = selected {
            let action = Action::Create {
                image: image.clone(),
                name: proposed_name,
                preset: settings.preset,
            };
            let enabled = available && valid_inventory(inventory, &action);
            view = view.child(actions::action_button(
                "avd-create",
                "Crear perfil…".into(),
                project,
                actions::Action::Manage(action),
                enabled,
                cx,
            ));
            if !enabled && available {
                view =
                    view.child("El nombre debe ser válido y no coincidir con un perfil existente.");
            }
        }
        let mut rows = div()
            .flex()
            .flex_col()
            .gap(px(t.space.s2))
            .child("Perfiles gestionados por AGCIA");
        for (i, name) in inventory
            .profiles
            .iter()
            .filter(|n| name_valid(n))
            .enumerate()
        {
            let running = inventory.running.iter().find(|(n, _)| n == name);
            let mut row = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(t.space.s2))
                .child(format!(
                    "{name} · {}",
                    if running.is_some() {
                        "En ejecución"
                    } else {
                        "Apagado"
                    }
                ));
            let actions = if let Some((_, serial)) = running {
                vec![
                    Action::Stop {
                        name: name.clone(),
                        serial: serial.clone(),
                    },
                    Action::Restart {
                        name: name.clone(),
                        serial: serial.clone(),
                    },
                ]
            } else {
                vec![
                    Action::Configure {
                        name: name.clone(),
                        preset: settings.preset,
                    },
                    Action::Archive { name: name.clone() },
                ]
            };
            for (j, action) in actions.into_iter().enumerate() {
                row = row.child(actions::action_button(
                    ("avd-manage", i * 2 + j),
                    title(&action),
                    project,
                    actions::Action::Manage(action),
                    available,
                    cx,
                ));
            }
            rows = rows.child(row);
        }
        if !inventory.profiles.iter().any(|n| name_valid(n)) {
            rows = rows.child("Todavía no hay perfiles gestionados.");
        }
        view.child(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::{generated_name, name_valid, valid_inventory, Action, Inventory};
    fn inventory() -> Inventory {
        Inventory {
            images: vec!["image".into()],
            profiles: vec!["AGCIA_test_1".into(), "Ajeno".into()],
            running: vec![],
        }
    }
    #[test]
    fn nombre_generado_unico_y_validacion_de_creacion() {
        let name = generated_name("test", &inventory().profiles);
        assert_eq!(name, "AGCIA_test_2");
        let mut action = Action::Create {
            image: "image".into(),
            name,
            preset: 0,
        };
        assert!(valid_inventory(&inventory(), &action));
        if let Action::Create { image, .. } = &mut action {
            *image = "ausente".into();
        }
        assert!(!valid_inventory(&inventory(), &action));
        for name in ["Ajeno", "AGCIA_", "AGCIA_../ruta", "AGCIA_con espacio"] {
            assert!(!name_valid(name));
        }
    }
    #[test]
    fn protege_ajenos_activos_y_destino_cambiado() {
        let mut data = inventory();
        let configure = Action::Configure {
            name: "AGCIA_test_1".into(),
            preset: 0,
        };
        assert!(valid_inventory(&data, &configure));
        assert!(!valid_inventory(
            &data,
            &Action::Archive {
                name: "Ajeno".into()
            }
        ));
        data.running
            .push(("AGCIA_test_1".into(), "emulator-5554".into()));
        assert!(!valid_inventory(&data, &configure));
        assert!(!valid_inventory(
            &data,
            &Action::Archive {
                name: "AGCIA_test_1".into()
            }
        ));
        assert!(!valid_inventory(
            &data,
            &Action::Stop {
                name: "AGCIA_test_1".into(),
                serial: "otro".into()
            }
        ));
        assert!(valid_inventory(
            &data,
            &Action::Restart {
                name: "AGCIA_test_1".into(),
                serial: "emulator-5554".into()
            }
        ));
    }
}
