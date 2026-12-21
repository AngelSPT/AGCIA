//! Guion de pruebas del arnés de QA (`AGM_TEST_SCRIPT`, feature `test-hooks`).

use super::*;

impl WorkspaceView {
    #[cfg(feature = "test-hooks")]
    pub(super) fn run_script(&mut self, sc: &str, window: &mut Window, cx: &mut Context<Self>) {
        let step_ms = std::env::var("AGM_TEST_STEP_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(2500u64);
        let steps: Vec<String> = sc
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        cx.spawn_in(window, async move |this, cx| {
            let mut step_ms = step_ms;
            for step in steps {
                // QA 105 (solo verificación): `pace=<ms>` cambia la pausa entre pasos desde ese punto (no es un paso).
                if let Some(ms) = step.strip_prefix("pace=").and_then(|v| v.parse().ok()) {
                    step_ms = ms;
                    continue;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(step_ms))
                    .await; // deja arrancar cada sesión
                if this
                    .update_in(cx, |this, window, cx| this.run_step(&step, window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    /// Verificación: decide la primera petición vigente del modelo (equivale al clic). `true` si había una.
    #[cfg(feature = "test-hooks")]
    fn test_decide(&mut self, d: agm_core::panel_driver::Decision) -> bool {
        let first = self.snapshot.as_ref().and_then(|s| {
            s.projects
                .iter()
                .flat_map(|p| p.sessions.iter())
                .chain(s.external.iter())
                .find_map(|x| {
                    x.pending
                        .as_ref()
                        .filter(|p| !p.expired && p.seq != 0)
                        .map(|p| (x.session_id.clone(), p.seq))
                })
        });
        match first {
            Some((sid, seq)) => {
                self.decide_pending(&sid, seq, d);
                true
            }
            None => false,
        }
    }

    #[cfg(feature = "test-hooks")]
    fn run_step(&mut self, step: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (op, arg) = step.split_once(':').unwrap_or((step, ""));
        let idx = |a: &str| a.parse::<usize>().unwrap_or(usize::MAX);
        (self.cfg.log)(format!("script: {step}"));
        match op {
            "activate" => self.activate(idx(arg), cx),
            // QA 100. Mismos nombres y alias que en el archivo de configuración.
            "theme" => {
                let id = agm_core::settings::theme_from_name(arg).unwrap_or(agm_theme::ThemeId::Dark);
                crate::theme::set_theme(id, cx);
            }
            // Story 104 (R86, solo verificación): `themebench:<id>` cambia de tema y registra en el log los ms hasta que el
            // cuadro con el tema nuevo terminó de pintarse (las `on_next_frame` corren al INICIO de cada cuadro: la segunda
            // se ejecuta tras acabar el cuadro que aplicó el tema). Incluye pestañas y terminales abiertos.
            "themebench" => {
                let id = agm_core::settings::theme_from_name(arg).unwrap_or(agm_theme::ThemeId::Dark);
                let log = self.cfg.log.clone();
                let tag = format!(
                    "{arg} pestañas={} terminales={}",
                    self.ws.tabs.len(),
                    self.views.iter().map(|tp| tp.layout.len()).sum::<usize>()
                );
                let t0 = std::time::Instant::now();
                crate::theme::set_theme(id, cx);
                window.on_next_frame(move |w, _| {
                    w.refresh();
                    w.on_next_frame(move |_, _| {
                        log(format!(
                            "script: themebench {tag} {:.1} ms",
                            t0.elapsed().as_secs_f64() * 1000.0
                        ))
                    });
                });
            }
            // Story 104: `settings` abre «Ajustes»; `skey:<tecla>` (`down`, `enter`, `shift+tab`…) y `stext:<texto>` le envían
            // teclado; `settingsstate` vuelca al log el modelo (tema, campos, edición, error, avisos).
            "settings" => {
                let prev = self.focus_kind(window, cx);
                self.open_settings(prev, cx)
            }
            "skey" | "stext" => {
                if let Some(v) = self.settings.clone().filter(|_| self.settings_active) {
                    let mk = |key: String, ch: Option<String>, mods: Modifiers| KeyDownEvent {
                        keystroke: Keystroke {
                            modifiers: mods,
                            key,
                            key_char: ch,
                        },
                        is_held: false,
                        prefer_character_input: false,
                    };
                    if op == "stext" {
                        for ch in arg.chars() {
                            let ev = mk(ch.to_string(), Some(ch.to_string()), Modifiers::default());
                            v.update(cx, |v, cx| v.key(&ev, cx));
                        }
                    } else {
                        let mut mods = Modifiers::default();
                        let mut parts = arg.split('+').collect::<Vec<_>>();
                        let key = parts.pop().unwrap_or("").to_string();
                        for p in parts {
                            match p {
                                "shift" => mods.shift = true,
                                "ctrl" => mods.control = true,
                                "alt" => mods.alt = true,
                                _ => {}
                            }
                        }
                        let ev = mk(key, None, mods);
                        v.update(cx, |v, cx| v.key(&ev, cx));
                    }
                }
            }
            "settingsstate" => {
                let st = self.settings.as_ref().map(|v| {
                    let m = v.read(cx).model();
                    format!(
                        "tema={} cmd={:?} cwd={:?} socket={:?} session={:?} distro={:?} wrap={} dnd={} campo={:?} edicion={:?} error={:?} avisos={} guardado_err={:?}",
                        agm_core::settings::theme_name(m.theme),
                        m.cmd, m.cwd, m.socket, m.session, m.distro, m.wrap, m.dnd, m.field(),
                        m.edit.as_ref().map(|e| e.text.clone()), m.error, m.issues.len(), m.save_error
                    )
                });
                (self.cfg.log)(format!(
                    "script: ajustes activo={} {st:?} tema_activo={}",
                    self.settings_active,
                    agm_core::settings::theme_name(agm_theme::active_id())
                ));
            }
            // Story 52 (solo verificación, AC2): `orphan` filtra un `ModalGuard` sin dueño (simula un diálogo huérfano que retiene el
            // teclado), `gate52` registra guards/epoch del gate y `recover` ejecuta «Recuperar terminal» (lo mismo que Ctrl+Shift+R).
            // Story 110 (solo verificación): `helper_install` = clic en «Instalar/Actualizar», `helper_hooks` = «Instalar hooks»,
            // `helperstate` vuelca el estado de la banda (los destinos y el HOME de prueba los fija la app con variables `AGM_TEST_*`).
            "helper_install" => self.run_helper_install(cx),
            "helper_hooks" => self.run_install_hooks(cx),
            "helperstate" => (self.cfg.log)(format!("script: helper {}", self.helper_state_dump())),
            "orphan" => std::mem::forget(self.gate.block()),
            // Story 87 (R66, solo verificación): pánico inducido en un `Task` de GPUI. `panic_bg`: ejecutor de fondo (la app
            // sigue); `panic_task`: Task del hilo de UI (deja traza en agm.log y luego el pánico sigue su curso normal).
            // Story 87 (R6, solo verificación): `toast:<n>` muestra un toast REAL de Windows cuyo clic debe llevar a la pestaña `n`.
            "toast" => {
                if let (Some(host), Some(t)) = (&self.toasts, self.ws.tabs.get(idx(arg))) {
                    host.show(agm_core::notify::ToastRequest {
                        project: Some(t.session.clone()),
                        session_id: format!("{}-0", t.session),
                        state: SessionState::WaitingPermission,
                        title: "AGCIA prueba 87".into(),
                        body: format!("clic: debe enfocar la pestaña {}", t.project),
                    });
                }
            }
            // Story 112 (solo verificación): `dnd` alterna «No molestar» (como la barra/paleta), `dndstate` lo registra y
            // `toast_click:<n>` ejecuta lo que hace el clic en el toast de la pestaña `n` (ventana al frente + pestaña/panel).
            "dnd" => {
                self.toggle_dnd(cx);
                (self.cfg.log)(format!("script: dnd={}", crate::settings_view::dnd()));
            }
            // Stories 111 y 176 (solo verificación): acciones de «Diagnóstico» (como el menú Ayuda / la paleta).
            "diaglog" => self.diag_open_log(cx),
            "diagfolder" => self.diag_open_folder(cx),
            "diagstate" => self.diag_agents(cx),
            "diagcopy" => self.diag_copy_info(cx),
            "dndstate" => (self.cfg.log)(format!(
                "script: dnd={} panel_activo={} pestana_activa={}",
                crate::settings_view::dnd(),
                self.panel_active,
                self.ws.active
            )),
            "toast_click" => {
                if let Some(t) = self.ws.tabs.get(idx(arg)) {
                    let (p, s) = (t.session.clone(), format!("{}-0", t.session));
                    self.activate_from_toast(Some(p), s, cx);
                }
            }
            "panic_bg" => cx
                .background_spawn(async { panic!("pánico inducido (story 87, fondo)") })
                .detach(),
            "panic_task" => cx
                .spawn(async move |_, _| panic!("pánico inducido (story 87, Task de UI)"))
                .detach(),
            "gate52" => (self.cfg.log)(format!(
                "gate52: bloqueado={} guards={} epoch={}",
                self.gate.blocked(),
                self.gate.holders(),
                self.gate.epoch()
            )),
            "recover" => self.recover_terminal(None, window, cx),
            // `armprobe`: lo que arma la rueda/soltar el ratón sobre el terminal con foco (consulta diferida de modo copia).
            "armprobe" => {
                if let Some(p) = self.views.get(self.ws.active).and_then(|tp| tp.focused()) {
                    p.view.update(cx, |v, cx| v.test_arm_mode_probe(cx));
                }
            }
            // Story 29: `panel` muestra la pestaña fija «Panel»; `panelkey:<tecla>` entrega una tecla al panel (`down`, `up`,
            // `enter`); `focus_session:<n>` = clic en el proyecto `n` (Command::Focus).
            "panel" => self.show_panel(cx),
            // QA 180. Mismo salto que el botón del Panel y recuentos sin contenido de las sesiones.
            "attentionnext" => self.next_attention(cx),
            "attentionstate" => {
                let pane = self.views.get(self.ws.active).and_then(|tp| tp.focused());
                let count = |state| self.snapshot.as_ref().map_or(0, |s| s.count(state));
                (self.cfg.log)(format!(
                    "script: attention tab={} panel={} panel_activo={} foco={} permisos={} errores={} preguntas={} aviso={:?}",
                    self.ws.active,
                    pane.map_or("-", |p| p.session.as_str()),
                    self.panel_active,
                    pane.is_some_and(|p| p.view.read(cx).focus_handle().is_focused(window)),
                    count(SessionState::WaitingPermission),
                    count(SessionState::Error),
                    count(SessionState::WaitingInput),
                    self.notice.as_deref().and_then(|s| s.strip_prefix("Atención · ")),
                ));
            }
            // QA 186. Solo el estado del proyecto y los contadores, sin texto de la terminal.
            "turnstate" => {
                let project = self.snapshot.as_ref().and_then(|s| s.projects.first());
                let count = |state| {
                    project.map_or(0, |p| p.live().filter(|s| s.state == state).count())
                };
                (self.cfg.log)(format!(
                    "script: turno proyecto={:?} trabajando={} terminadas={} permisos={}",
                    project.and_then(|p| p.state),
                    count(SessionState::Working),
                    count(SessionState::Done),
                    count(SessionState::WaitingPermission),
                ));
            }
            "panelkey" => {
                self.panel_key(arg, cx);
            }
            // Story 30 (solo verificación): `decide:allow|deny` hace lo mismo que el clic en Permitir/Denegar sobre la primera petición
            // vigente del modelo. Con la feature `test-hooks` ausente (producción) este camino no existe.
            "decide" => {
                // Reintenta cada 300 ms hasta 90 s: la petición llega cuando `claude` la pide, no cuando toca el paso del guion.
                let d = if arg == "allow" {
                    agm_core::panel_driver::Decision::Allow
                } else {
                    agm_core::panel_driver::Decision::Deny
                };
                cx.spawn(async move |this, cx| {
                    for _ in 0..300 {
                        if this.update(cx, |v, _| v.test_decide(d)).unwrap_or(true) {
                            break;
                        }
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(300))
                            .await;
                    }
                })
                .detach();
            }
            // Story 45 (solo verificación): `openext:<n|texto>` = clic en la fila externa n-ésima (viva y visible) o la primera cuyo cwd contiene el texto; `dismissext:<n|texto>` = «Descartar».
            "openext" | "dismissext" => {
                // `<n>` = fila n-ésima; otro texto = primera fila cuyo `cwd` lo contiene.
                let ext = self.snapshot.as_ref().and_then(|s| {
                    let mut live = s.external.iter().filter(|x| x.is_live());
                    match arg.parse::<usize>() {
                        Ok(n) => live.nth(n),
                        Err(_) => live.find(|x| x.cwd.contains(arg)),
                    }
                    .map(|x| (x.cwd.clone(), x.session_id.clone()))
                });
                match (op, ext) {
                    ("openext", Some((cwd, _))) => self.open_external(&cwd, window, cx),
                    ("dismissext", Some((_, sid))) => self.dismiss_external(&sid),
                    _ => (self.cfg.log)(format!("script: {step}: sin fila externa")),
                }
            }
            "focus_session" => {
                if let Some(t) = self.ws.tabs.get(idx(arg)).map(|t| t.session.clone()) {
                    self.focus_session(&t, None, cx)
                }
            }
            "move" => {
                let (f, t) = arg.split_once(':').unwrap_or(("", ""));
                self.move_tab(idx(f), idx(t), cx)
            }
            "close" | "kill" => self.close_at(idx(arg), cx),
            // Story 23: `closereq` = flujo del `×`/Ctrl+Shift+W (con confirmación); `detach` = Ctrl+Shift+K;
            // `confirm:<tecla>` entrega una tecla al diálogo (`escape`, `tab`, `space`, `enter`).
            "closereq" => self.request_close(idx(arg), cx),
            "detach" => self.request_detach(idx(arg), cx),
            "confirm" => self.confirm_key(arg, false, cx),
            "open" => self.open_folder(arg, window, cx),
            "openfocus" => self.open_or_focus(arg, window, cx),
            // Story 94 (solo verificación): `openstate` registra las aperturas en curso y las pestañas; `closeopening:<n>` cierra
            // la n-ésima pestaña «abriendo…»/fallida (carrera «cerrar mientras abre»).
            "openstate" => {
                let o: Vec<String> = self
                    .openings
                    .iter()
                    .map(|o| format!("{}:{}:{:?}", o.gen, o.path, o.state))
                    .collect();
                (self.cfg.log)(format!(
                    "script: openstate aperturas={o:?} pestañas={} activa={} vista={:?}",
                    self.ws.tabs.len(),
                    self.ws.active,
                    self.opening_view
                ));
            }
            "closeopening" => {
                let g = self.openings.iter().nth(idx(arg)).map(|o| o.gen);
                if let Some(g) = g {
                    self.close_opening(g, cx);
                }
            }
            // Paneles: split:h|v[:bash] · closepane[:id] · focus:<id>|left|right|up|down · ratio:<ruta 0/1 o ->:<0..1>
            // · type:<texto con \r> (al panel con foco) · sizes (log de columnas x filas de cada panel)
            "split" => {
                let (ax, kind) = arg.split_once(':').unwrap_or((arg, ""));
                let axis = if ax == "v" {
                    Axis::Vertical
                } else {
                    Axis::Horizontal
                };
                self.split_pane(
                    axis,
                    match kind {
                        "claude" => PaneKind::Claude,
                        "antigravity" | "agy" => PaneKind::Antigravity,
                        "codex" => PaneKind::Codex,
                        "opencode" => PaneKind::OpenCode,
                        _ => PaneKind::Bash,
                    },
                    window,
                    cx,
                )
            }
            // Story 41: «+» (terminal nuevo equilibrado) y volcado de las etiquetas de la lista al log.
            "plus" => self.add_terminal(window, cx),
            "labels" => {
                if let Some(tp) = self.views.get(self.ws.active) {
                    let l: Vec<String> = crate::term_list::rows(tp)
                        .iter()
                        .map(|r| format!("{}{}", r.label, if r.active { "*" } else { "" }))
                        .collect();
                    (self.cfg.log)(format!("script: etiquetas {}", l.join(" | ")));
                }
            }
            "claude" => self.open_claude_here(window, cx),
            "antigravity" | "agy" => self.open_antigravity_here(window, cx),
            "codex" => self.open_codex_here(window, cx),
            "opencode" => self.open_opencode_here(window, cx),
            // `closereq[:id]` = «×» de la fila (con la confirmación S42); `closepane` cierra directo (sin confirmar).
            "closepanereq" => {
                let id = arg
                    .parse()
                    .ok()
                    .or_else(|| self.views.get(self.ws.active).map(|tp| tp.layout.focus()));
                if let Some(id) = id {
                    self.request_close_pane(id, cx)
                }
            }
            // Story 44: `menu` alterna «Archivo»; `menustate` vuelca al log filas/selección/inexistentes y el foco del terminal;
            // `pin:<ruta>`/`unpin:<ruta>` fijan o quitan una favorita (sin pasar por el menú).
            "menu" => self.toggle_file_menu(window, cx),
            // Story 67: `help` alterna «Ayuda»; `manual` abre el manual; `manualstate` vuelca el estado al log.
            "help" => self.toggle_help_menu(window, cx),
            // Story 115 (FR-91, solo verificación): `tabname:<i>:<texto>` y `tabcolor:<i>:<0..7|none>` aplican como al confirmar
            // la edición; `paneedit:<id>:<texto>` renombra/renumera un terminal de la pestaña activa; `renametab:<i>` y
            // `renamepane:<id>` abren la edición en línea; `renametext:<texto>` la rellena; `tabmenu:<i>` abre el menú contextual
            // de la pestaña; `renamestate` vuelca nombres, colores y etiquetas al log.
            "tabname" => {
                if let Some((i, text)) = arg.split_once(':') {
                    if let Some(s) = self.ws.tabs.get(idx(i)).map(|t| t.session.clone()) {
                        self.apply_tab_name(&s, text);
                        self.save_now();
                        cx.notify();
                    }
                }
            }
            "tabcolor" => {
                if let Some((i, c)) = arg.split_once(':') {
                    self.set_tab_color(idx(i), c.parse::<u8>().ok(), cx);
                }
            }
            "paneedit" => {
                if let Some((id, text)) = arg.split_once(':') {
                    if let Some(s) = self.ws.tabs.get(self.ws.active).map(|t| t.session.clone()) {
                        self.apply_pane_name(&s, id.parse().unwrap_or(u32::MAX), text);
                        self.save_now();
                        cx.notify();
                    }
                }
            }
            "renametab" => self.start_rename_tab(idx(arg), window, cx),
            "renamepane" => self.start_rename_pane(arg.parse().unwrap_or(u32::MAX), window, cx),
            "renametext" => {
                if let Some(r) = &self.rename {
                    let input = r.input.clone();
                    input.update(cx, |i, cx| i.set_text(arg, cx));
                }
            }
            "tabmenu" => {
                let t = cx.theme();
                let at = point(
                    px(t.widths.tab_min),
                    px(t.heights.title_bar + t.heights.tab_bar),
                );
                self.open_tab_menu(idx(arg), at, window, cx)
            }
            "renamestate" => {
                let tabs: Vec<String> = self
                    .ws
                    .tabs
                    .iter()
                    .map(|t| format!("{}|{:?}|{:?}|{}", t.project, t.name, t.color, t.session))
                    .collect();
                let panes: Vec<String> = self
                    .views
                    .get(self.ws.active)
                    .map(|tp| {
                        crate::term_list::rows(tp)
                            .iter()
                            .map(|r| format!("{}", r.label))
                            .collect()
                    })
                    .unwrap_or_default();
                (self.cfg.log)(format!(
                    "script: renamestate tabs=[{}] etiquetas=[{}] edicion={}",
                    tabs.join("; "),
                    panes.join(" | "),
                    self.rename.is_some()
                ));
            }
            "manual" => {
                let prev = self.focus_kind(window, cx);
                self.open_manual(prev, cx)
            }
            "manualstate" => {
                let fh = self
                    .manual
                    .as_ref()
                    .map(|m| m.read(cx).focus_handle(cx).is_focused(window));
                (self.cfg.log)(format!(
                    "script: manual activo={} ayuda={} archivo={} foco_visor={fh:?} gate={}",
                    self.manual_active,
                    self.help_menu.is_some(),
                    self.file_menu.is_some(),
                    self.gate.blocked()
                ));
            }
            // Story 109 (verificación): `manualbuscar:<texto>`, `manualsig`/`manualant` (coincidencia), `manualindice:<n>`
            // (entrada n del índice) y `manualestado` (índice, sección activa, búsqueda y tope al log).
            "manualsig" | "manualant" => {
                if let Some(m) = self.manual.clone() {
                    m.update(cx, |m, cx| m.test_step(op == "manualsig", cx));
                }
            }
            "manualestado" => {
                if let Some(m) = self.manual.clone() {
                    (self.cfg.log)(format!("script: manual {}", m.read(cx).test_state(window, cx)));
                }
            }
            "manualbuscar" => {
                if let Some(m) = self.manual.clone() {
                    let q = arg.to_string();
                    m.update(cx, |m, cx| m.test_search(&q, cx));
                }
            }
            "manualindice" => {
                if let (Some(m), Ok(n)) = (self.manual.clone(), arg.parse::<usize>()) {
                    m.update(cx, |m, cx| m.test_toc(n, window, cx));
                }
            }
            "menustate" => {
                let foco = self
                    .views
                    .get(self.ws.active)
                    .and_then(|tp| tp.focused())
                    .map(|p| p.view.read(cx).focus_handle().is_focused(window));
                match &self.file_menu {
                    Some(m) => (self.cfg.log)(format!("script: menu abierto sel={} inexistentes={} filas={:?} terminal_con_foco={foco:?} gate={}", m.sel, m.missing.len(), m.rows, self.gate.blocked())),
                    None => (self.cfg.log)(format!("script: menu cerrado terminal_con_foco={foco:?} gate={}", self.gate.blocked())),
                }
            }
            "pin" | "unpin" => {
                if let Some(f) = &self.cfg.folders {
                    if op == "pin" {
                        f.pin(arg)
                    } else {
                        f.unpin(arg)
                    };
                }
            }
            "closepane" => {
                let id = arg
                    .parse()
                    .ok()
                    .or_else(|| self.views.get(self.ws.active).map(|tp| tp.layout.focus()));
                if let Some(id) = id {
                    self.close_pane(id, cx)
                }
            }
            "focus" => match arg {
                "left" | "right" | "up" | "down" => {
                    let d = match arg {
                        "left" => Dir::Left,
                        "right" => Dir::Right,
                        "up" => Dir::Up,
                        _ => Dir::Down,
                    };
                    self.focus_dir(d, cx);
                }
                _ => {
                    if let Ok(id) = arg.parse() {
                        self.focus_pane(id, cx);
                        self.focus_pending = true;
                        cx.notify();
                    }
                }
            },
            // Story 56: maximizar/restaurar y navegar sin teclado (los atajos reales se prueban con SendInput).
            "max" => self.toggle_maximize(cx),
            "next" | "prev" => self.cycle_terminal(op == "next", cx),
            "ratio" => {
                let (p, r) = arg.split_once(':').unwrap_or(("-", "0.5"));
                let path: Vec<bool> = p
                    .chars()
                    .filter(|c| *c == '0' || *c == '1')
                    .map(|c| c == '1')
                    .collect();
                if let Some(tp) = self.views.get_mut(self.ws.active) {
                    tp.layout
                        .set_ratio(&path, r.parse().unwrap_or(0.5), 1000., 1000.);
                    self.save_soon(cx);
                    cx.notify();
                }
            }
            // Story 158 (solo verificación, NUNCA el portapapeles del sistema): `fclip:<texto>` fija un portapapeles simulado en
            // el terminal con foco (`\n` = salto de línea; vacío = portapapeles vacío), `fclip_off` lo retira; `fpaste` = Ctrl+Shift+V;
            // `fctrlv` = Ctrl+V; `fdrop:<ruta>|<ruta>[|shift]` suelta rutas POSIX sintéticas; `fpend` anota si hay confirmación.
            "fclip" | "fclip_off" | "fpaste" | "fctrlv" | "fdrop" | "fpend" => {
                let Some(p) = self.views.get(self.ws.active).and_then(|tp| tp.focused()) else {
                    return;
                };
                let arg = arg.to_string();
                let op = op.to_string();
                let log = self.cfg.log.clone();
                p.view.update(cx, |t, cx| match op.as_str() {
                    "fclip" => t.test_fake_clip(Some(arg.replace("\\n", "\n"))),
                    "fclip_off" => t.test_fake_clip(None),
                    "fpaste" => t.test_paste(cx),
                    "fctrlv" => t.test_ctrl_v(cx),
                    "fpend" => log(format!("script: confirmacion de pegado={:?}", t.test_pending_lines())),
                    _ => {
                        let mut parts: Vec<String> = arg.split('|').map(String::from).collect();
                        let shift = parts.last().is_some_and(|l| l == "shift");
                        if shift {
                            parts.pop();
                        }
                        t.test_drop(parts, shift, window, cx);
                    }
                });
            }
            "type" => {
                if let Some(p) = self.views.get(self.ws.active).and_then(|tp| tp.focused()) {
                    p.view.read(cx).send_text(&arg.replace("\\r", "\r"));
                }
            }
            "sizes" => {
                if let Some(tp) = self.views.get(self.ws.active) {
                    let mut ids = tp.layout.panes();
                    ids.sort();
                    for id in ids {
                        if let Some(p) = tp.panes.get(&id) {
                            let (c, r) = p.view.read(cx).grid_size();
                            (self.cfg.log)(format!(
                                "panel {id}: sesion={} tipo={:?} {c}x{r}{}{}",
                                p.session,
                                p.kind,
                                if tp.layout.focus() == id {
                                    " (foco)"
                                } else {
                                    ""
                                },
                                if tp.zoomed() == Some(id) {
                                    " (maximizado)"
                                } else {
                                    ""
                                }
                            ));
                        }
                    }
                }
            }
            "tree" => self.toggle_tree(cx),
            // Story 106 (solo verificación): vuelca la pestaña activa, el nº de pestañas, el árbol visible y si el foco está en el terminal.
            "tabstate" => (self.cfg.log)(format!(
                "script: tabstate activa={} pestañas={} panel={} arbol={} uso={} ayuda={} paneles={} terminal_con_foco={}",
                self.ws.active,
                self.ws.tabs.len(),
                self.panel_active,
                self.tree_visible,
                self.usage_active,
                self.help_menu.is_some(),
                self.views.get(self.ws.active).map_or(0, |tp| tp.layout.len()),
                self.terminal_focused(window, cx)
            )),
            // Story 108: `cpalette:<consulta>` = paleta de comandos (Ctrl+Shift+P) con esa consulta.
            "cpalette" => {
                self.open_palette_mode(true, window, cx);
                if let Some(p) = self.palette.as_ref() {
                    p.view.update(cx, |v, cx| v.set_query(arg, cx));
                }
            }
            "palette" => {
                self.open_palette_mode(false, window, cx);
                if let Some(p) = self.palette.as_ref() {
                    p.view.update(cx, |v, cx| v.set_query(arg, cx));
                }
            }
            // Story 24: `key:<pulsación>` (p. ej. `key:tab`, `key:shift-tab`, `key:enter`) entra por el despacho de teclado de GPUI.
            "key" => {
                if let Ok(k) = Keystroke::parse(Box::leak(arg.to_string().into_boxed_str())) {
                    // Diferido: el despacho vuelve a entrar en esta vista, que ahora está prestada.
                    let log = self.cfg.log.clone();
                    let name = arg.to_string();
                    window.defer(cx, move |window, cx| {
                        let handled = window.dispatch_keystroke(k, cx);
                        log(format!("script: key {name} tratada={handled}"));
                    });
                }
            }
            // Story 105 (solo verificación): zoom actual y rejilla/celda del terminal con foco (para compararla con `stty size`).
            "zoomstate" => {
                let g = self
                    .views
                    .get(self.ws.active)
                    .and_then(|tp| tp.focused())
                    .map(|p| p.view.read(cx).grid_size());
                (self.cfg.log)(format!(
                    "script: zoomstate zoom={} term(cols,filas)={g:?}",
                    crate::zoom::size()
                ));
            }
            "termfocus" => {
                let on = self
                    .views
                    .get(self.ws.active)
                    .and_then(|tp| tp.focused())
                    .map(|p| p.view.read(cx).focus_handle().is_focused(window));
                (self.cfg.log)(format!("script: terminal con foco={on:?}"));
            }
            "palettepick" => {
                if let (Some(p), Ok(k)) = (self.palette.as_ref(), Keystroke::parse("enter")) {
                    p.view.update(cx, |v, cx| {
                        v.key(
                            &KeyDownEvent {
                                keystroke: k,
                                is_held: false,
                                prefer_character_input: false,
                            },
                            cx,
                        )
                    });
                }
            }
            // Story 19: `ime:<texto>` entrega texto por el camino de WM_CHAR/IME (pasa por el InputGate);
            // `palettedrop` destruye la paleta sin pasar por Esc/Enter; `gate` anota el estado del gate en el log.
            "ime" => {
                if let Some(p) = self.views.get(self.ws.active).and_then(|tp| tp.focused()) {
                    p.view
                        .update(cx, |t, cx| t.ime_text(&arg.replace("\\r", "\r"), cx));
                }
            }
            "palettedrop" => {
                self.palette = None;
                cx.notify();
            }
            "gate" => {
                let q = self
                    .palette
                    .as_ref()
                    .map(|p| p.view.read(cx).query().to_string());
                (self.cfg.log)(format!(
                    "gate: bloqueado={} paleta={} consulta={:?} receptor={}",
                    self.gate.blocked(),
                    self.palette.is_some(),
                    q.unwrap_or_default(),
                    self.gate.has_sink()
                ))
            }
            "closefile" => self.close_file(cx),
            // QA 179: desde la paleta del proyecto visible o la tarjeta de la pestaña N en el Panel.
            "gitopen" if arg.is_empty() => self.open_git_review(None, cx),
            "gitopen" => {
                if let Some(id) = self.ws.tabs.get(idx(arg)).map(|t| t.session.clone()) {
                    self.open_git_review(Some(&id), cx);
                }
            }
            "gitnext" | "gitprev" => self.git_key("tab", op == "gitprev", cx),
            "gitrefresh" => self.git_key("f5", false, cx),
            "gitclose" => self.git_key("escape", false, cx),
            "gitstate" => (self.cfg.log)(format!("script: git {}", self.git_state())),
            // QA 140: pasos del panel «Buscar» (ver `SearchView::test_step`); `sopen` = Ctrl+Shift+F, `sclose` = ×/Esc.
            // QA 154: `hopen` = Ctrl+Shift+A; `hstate`, `hq:<texto>`, `htab`, `hresume:<fila>` (ver `HistoryView::test_step`).
            "hopen" => self.open_history(window, cx),
            "hstate" | "hq" | "htab" | "hresume" => {
                if let Some(v) = self.history_view() {
                    if let Some(l) = v.update(cx, |v, cx| v.test_step(op, arg, cx)) {
                        (self.cfg.log)(l);
                    }
                }
            }
            "sopen" => self.open_search(Restore::Terminal, cx),
            "sclose" => self.close_search(true, true, cx),
            "sq" | "sinc" | "sexc" | "sopt" | "srun" | "scancel" | "sclick" | "sstate" => {
                if let Some(v) = self.search.clone() {
                    if let Some(l) = v.update(cx, |v, cx| v.test_step(op, arg, cx)) {
                        (self.cfg.log)(l);
                    }
                }
            }
            // Story 136: `fopen:<ruta>` abre el archivo como un clic en el árbol (ranura nueva o existente)
            "fopen" => self.open_file(arg.to_string(), cx),
            "noticestate" => (self.cfg.log)(format!("script: aviso={:?}", self.notice)),
            // Story 80: `openat:<in|wsl|win>|<ruta>[|línea[|col]]`, `opendir:<in|wsl|win>|<ruta>` y `openurl:<url>` ejercen
            // `open_target` como lo hará la terminal (sin ratón). `in` = raíz de la pestaña; `wsl`/`win` = fuera del proyecto.
            "openat" | "opendir" | "openurl" | "linktext" => {
                let mut it = arg.split('|');
                if op == "linktext" {
                    // `linktext:<texto>`: detecta el enlace al principio del texto y lo abre por el camino real (detect -> variants
                    // -> target_for -> open_target); sin consulta de existencia (la 81): vale la primera variante.
                    let tab = self.active_root();
                    let distro = self
                        .cfg
                        .panel
                        .as_ref()
                        .map(|p| p.distro.clone())
                        .unwrap_or_default();
                    let base = match &tab {
                        Some(Root::Wsl { path, .. }) => Some(path.clone()),
                        Some(Root::Local { path }) => agm_core::model::to_wsl(&distro, path),
                        None => None,
                    };
                    let bases = agm_core::termlink::Bases {
                        home: Some("/home/angel".into()),
                        cwd: base.clone(),
                        root: base,
                        distro: distro.clone(),
                    };
                    let chars: Vec<char> = arg.chars().collect();
                    let t = agm_core::termlink::detect(&chars, 0).and_then(|c| match c.kind {
                        agm_core::termlink::Kind::Url => Some(Target::Url(c.raw)),
                        agm_core::termlink::Kind::Path => {
                            agm_core::termlink::variants(&c, &bases).first().map(|r| {
                                agm_core::termlink::target_for(
                                    r,
                                    arg.trim_end().ends_with('/'),
                                    tab.as_ref(),
                                    &distro,
                                )
                            })
                        }
                    });
                    (self.cfg.log)(format!("script: linktext {arg:?} => {t:?}"));
                    if let Some(t) = t {
                        self.open_target(t, cx);
                    }
                } else if op == "openurl" {
                    self.open_target(Target::Url(arg.to_string()), cx);
                } else {
                    let kind = it.next().unwrap_or("in");
                    let full = it.next().unwrap_or("").to_string();
                    let distro = self
                        .cfg
                        .panel
                        .as_ref()
                        .map(|p| p.distro.clone())
                        .unwrap_or_default();
                    let root = match (kind, self.active_root()) {
                        ("win", _) => Some(Root::Local {
                            path: String::new(),
                        }),
                        ("wsl", _) => Some(Root::Wsl {
                            distro,
                            path: String::new(),
                        }),
                        (_, r) => r,
                    };
                    let (line, col) = (
                        it.next().and_then(|v| v.parse().ok()),
                        it.next().and_then(|v| v.parse().ok()),
                    );
                    match root {
                        Some(root) if op == "openat" => self.open_target(
                            Target::File {
                                root,
                                full,
                                line,
                                col,
                            },
                            cx,
                        ),
                        Some(root) => self.open_target(Target::Dir { root, full }, cx),
                        None => (self.cfg.log)("script: sin raíz".to_string()),
                    }
                }
                let shown = self
                    .ws
                    .tabs
                    .get(self.ws.active)
                    .and_then(|t| self.viewers.get(&t.session))
                    .map(|v| v.read(cx).path().to_string());
                (self.cfg.log)(format!(
                    "script: openlink aviso={:?} visor={shown:?} arbol_visible={}",
                    self.notice, self.tree_visible
                ));
            }
            // Story 34: pasos del editor (ver `CodeView::test_step`) sobre el visor de la pestaña activa.
            "mdfocus" => {
                if let Some(focus) = self.ws.tabs.get(self.ws.active)
                    .and_then(|t| self.viewers.get(&t.session))
                    .and_then(|v| v.read(cx).preview_focus()) {
                    focus.focus(window, cx);
                }
            }
            "edit" | "eexit" | "eclose" | "etype" | "epreedit" | "ekey" | "ecursor" | "esave"
            | "edlg" | "edlgkey" | "estate" | "elat" | "ewrap" | "iz" | "itext" | "istate" | "efind"
            | "ereplace" | "eqry" | "efindopt" | "ereplall" | "erepl1" | "efindstat" | "ecursoradd"
            | "ecolumn" | "etext" | "fslot" | "fclose" | "freopen" | "fback" | "fforward"
            | "fstate" | "mdstate" | "mdtoggle" | "mdsplit" | "ecomparestate" => {
                if let Some(v) = self
                    .ws
                    .tabs
                    .get(self.ws.active)
                    .and_then(|t| self.viewers.get(&t.session))
                    .cloned()
                {
                    if op == "edit" {
                        v.read(cx).focus_handle().focus(window, cx); // como un clic en «Editar»: el visor recibe el teclado
                    }
                    if op == "estate" {
                        let f = v.read(cx).focus_handle().is_focused(window);
                        (self.cfg.log)(format!("editor-foco: visor_enfocado={f}"));
                    }
                    v.update(cx, |v, cx| v.test_step(op, arg, cx));
                }
            }
            // Story 79: selección y lotes del árbol (ver `TreeView::script_sel`).
            "selall" | "selclear" | "selclick" | "selstate" | "seldelete" | "seldrop"
            | "treedlg" => {
                let Some(t) = self
                    .ws
                    .tabs
                    .get(self.ws.active)
                    .and_then(|t| self.trees.get(&t.session))
                    .cloned()
                else {
                    return;
                };
                t.update(cx, |t, cx| t.script_sel(op, arg, window, cx));
            }
            // Story 98: «Abrir con» del menú contextual del árbol (ver `TreeView::script_ow`).
            "owmenu" | "owsub" | "owkey" | "owpick" | "owclose" | "owstate" => {
                let Some(t) = self
                    .ws
                    .tabs
                    .get(self.ws.active)
                    .and_then(|t| self.trees.get(&t.session))
                    .cloned()
                else {
                    return;
                };
                t.update(cx, |t, cx| t.script_ow(op, arg, window, cx));
            }
            // QA 106 (solo verificación): `focustree` da el foco al árbol (fuera del terminal) para probar Ctrl+B y F1.
            "focustree" => {
                if let Some(t) = self
                    .ws
                    .tabs
                    .get(self.ws.active)
                    .and_then(|t| self.trees.get(&t.session))
                {
                    t.read(cx).focus_handle().focus(window, cx);
                }
            }
            "expand" | "treeopen" => {
                let Some(t) = self
                    .ws
                    .tabs
                    .get(self.ws.active)
                    .and_then(|t| self.trees.get(&t.session))
                    .cloned()
                else {
                    return;
                };
                t.update(cx, |t, cx| {
                    if op == "expand" {
                        t.toggle(arg, cx)
                    } else {
                        t.open(arg, cx)
                    }
                });
            }
            // Story 114 (solo verificación): `treefilter:<texto>` escribe en el filtro del árbol (vacío = lo cierra) y
            // `treeignored:show|hide` conmuta «Mostrar/Ocultar ignorados» como el ojo de la cabecera.
            // Story 124 (solo verificación): `projpatterns` = «Patrones ocultos de este proyecto…» (Ajustes con el campo en
            // edición; luego `stext:` y `skey:enter`) y `treemenu` abre el menú contextual del vacío del árbol.
            "projpatterns" => {
                let prev = self.focus_kind(window, cx);
                self.edit_project_patterns(prev, cx)
            }
            "treemenu" => {
                let Some(t) = self
                    .ws
                    .tabs
                    .get(self.ws.active)
                    .and_then(|t| self.trees.get(&t.session))
                    .cloned()
                else {
                    return;
                };
                t.update(cx, |t, cx| t.script_menu(window, cx));
            }
            "treefilter" | "treeignored" => {
                let Some(t) = self
                    .ws
                    .tabs
                    .get(self.ws.active)
                    .and_then(|t| self.trees.get(&t.session))
                    .cloned()
                else {
                    return;
                };
                t.update(cx, |t, cx| t.script_filter(op, arg, cx));
            }
            _ => (self.cfg.log)(format!("script: paso desconocido {step}")),
        }
    }
}
